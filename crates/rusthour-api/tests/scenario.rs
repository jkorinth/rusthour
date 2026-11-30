//! The scenario file (M5.5): format, validation and what a default
//! scenario runs.

use std::path::{Path, PathBuf};

use proptest::prelude::*;
use rusthour_api::{
    Config, Connection, DriverMix, Edit, EndControl, FleetMix, InProcess, Network, Node, NodeId,
    OsmWayPart, Point, Road, RoadClass, RoadId, RoadRef, Scenario, Seeds, Simulation,
};

/// Three one-lane 200 m roads in a ring.
fn ring() -> Network {
    let p = |x, y| Point { x, y };
    let pts = [p(0.0, 0.0), p(200.0, 0.0), p(100.0, 150.0)];
    let road = |i: usize| Road {
        from_node: NodeId(u32::try_from(i).unwrap()),
        to_node: NodeId(u32::try_from((i + 1) % 3).unwrap()),
        geometry: vec![pts[i], pts[(i + 1) % 3]],
        speed_limit_mps: 13.9,
        lanes: 1,
        name: None,
        osm: None,
        roundabout: false,
        class: RoadClass::Unknown,
        priority_road: false,
        end_control: EndControl::None,
        turn_lanes: vec![],
    };
    Network {
        nodes: pts
            .iter()
            .map(|&position| Node {
                position,
                osm_node: None,
            })
            .collect(),
        roads: (0..3).map(road).collect(),
        connections: (0..3)
            .map(|i| Connection {
                from_road: RoadId(i),
                to_road: RoadId((i + 1) % 3),
            })
            .collect(),
    }
}

fn parse(text: &str) -> Result<Scenario, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

#[test]
fn the_readme_example_parses_and_resolves() {
    let text = r#"
        format = 1
        vehicles = 5000
        duration = "2h"
        seeds = { from = 1, to = 10 }

        [map]
        path = "bensheim-5km.rhnet"
        area = "bensheim-5km"

        [drivers]
        normal = 70
        cautious = 30

        [tuning.cautious]
        time_headway_s = 2.0

        [[edit]]
        kind = "speed_limit"
        id = "slow-b47"
        road = { way = 198045888, from_node = 15837308, to_node = 1573379680 }
        kmh = 30
    "#;
    let mut scenario = parse(text).unwrap();
    scenario.resolve_paths(Path::new("/studies"));
    let map = scenario.map.as_ref().unwrap();
    assert_eq!(map.path, PathBuf::from("/studies/bensheim-5km.rhnet"));
    let run = scenario.check().unwrap();
    assert_eq!(run.steps, 72_000);
    assert_eq!(run.seeds, (1..=10).collect::<Vec<u64>>());
    assert_eq!(run.config.target_vehicles, 5000);
    assert_eq!(run.config.profile_mix, [0, 700_000, 300_000, 0]);
    assert!((run.config.tuning[2].time_headway_s - 2.0).abs() < 1e-12);
    assert_eq!(run.config.tuning[1], Config::default().tuning[1]);
    assert_eq!(scenario.edits.len(), 1);
}

#[test]
fn unknown_fields_and_a_missing_format_are_rejected() {
    let err = parse("format = 1\nvehicle_count = 10\n").unwrap_err();
    assert!(err.contains("unknown field `vehicle_count`"), "{err}");
    let err = parse("format = 1\n[map]\npath = \"a.rhnet\"\narea_name = \"x\"\n").unwrap_err();
    assert!(err.contains("unknown field `area_name`"), "{err}");
    let err = parse("format = 1\n[tuning.normal]\nheadway = 2.0\n").unwrap_err();
    assert!(err.contains("unknown field `headway`"), "{err}");
    let err = parse("format = 1\nseeds = { from = 1, too = 3 }\n").unwrap_err();
    assert!(err.contains("seeds"), "{err}");
    let err = parse("vehicles = 10\n").unwrap_err();
    assert!(err.contains("missing field `format`"), "{err}");
}

#[test]
fn every_problem_is_listed_together() {
    let scenario = parse(
        r#"
        format = 2
        vehicles = 10
        duration = "2 hours"
        dt_ms = 0
        seeds = [3, 3]

        [fleet]
        car = -1

        [tuning.erratic]
        politeness = 2.0

        [[edit]]
        kind = "close"
        id = "c"
        road = { way = 1, from_node = 2, to_node = 3 }
        "#,
    )
    .unwrap();
    let errors: Vec<String> = scenario
        .check()
        .unwrap_err()
        .iter()
        .map(ToString::to_string)
        .collect();
    let all = errors.join("\n");
    for needle in [
        "format: this build reads format 1, got 2",
        "map: missing; `vehicles`, `edit` and `patches` need a [map] with a path",
        "duration: “2 hours” is not a duration",
        "dt_ms: must be 1 to 1000, got 0",
        "seeds: 3 is listed twice",
        "fleet: car must be a number ≥ 0, got -1",
        "tuning.erratic: the erratic drivers' politeness must be 0 to 1, got 2",
    ] {
        assert!(all.contains(needle), "missing “{needle}” in:\n{all}");
    }
    assert_eq!(errors.len(), 7, "{all}");
}

#[test]
fn durations_must_be_whole_steps() {
    let check = |duration: &str, dt: u32| {
        parse(&format!(
            "format = 1\nduration = \"{duration}\"\ndt_ms = {dt}\n"
        ))
        .unwrap()
        .check()
        .map(|r| r.steps)
        .map_err(|e| e[0].to_string())
    };
    assert_eq!(check("1h30min", 100), Ok(54_000));
    assert_eq!(check("90m", 100), Ok(54_000));
    assert_eq!(check("1h 30m 5s", 1000), Ok(5405));
    assert_eq!(check("250ms", 50), Ok(5));
    let err = check("250ms", 100).unwrap_err();
    assert!(err.contains("not a whole number of 100 ms steps"), "{err}");
    let err = check("0s", 100).unwrap_err();
    assert!(err.contains("duration: must be longer than 0"), "{err}");
    let err = parse("format = 1\nseeds = { from = 5, to = 1 }\n")
        .unwrap()
        .check()
        .unwrap_err();
    assert!(
        err[0].to_string().contains("from 5 is above to 1"),
        "{err:?}"
    );
}

/// A scenario with random values in every field.
fn scenario() -> impl Strategy<Value = Scenario> {
    let mix = || prop::array::uniform4(0.0..100.0f64);
    let seeds = prop_oneof![
        prop::collection::vec(any::<u32>().prop_map(u64::from), 0..4).prop_map(Seeds::List),
        (0..100u64, 0..100u64).prop_map(|(from, to)| Seeds::Range { from, to }),
    ];
    let edit = (any::<u16>(), 1.0..250.0f64).prop_map(|(way, kmh)| Edit::SpeedLimit {
        id: format!("e{way}"),
        road: RoadRef::Osm(OsmWayPart {
            way: i64::from(way),
            from_node: 1,
            to_node: 2,
        }),
        kmh,
    });
    (
        any::<u32>(),
        "[0-9]{1,4}(h|min|s|ms)",
        1..=1000u32,
        seeds,
        (mix(), mix()),
        prop::option::of(0.5..3.0f64),
        prop::collection::vec("[a-z]{1,8}\\.toml", 0..3),
        prop::collection::vec(edit, 0..3),
    )
        .prop_map(
            |(vehicles, duration, dt_ms, seeds, (d, f), headway, patches, edits)| {
                let mut s = Scenario {
                    vehicles,
                    duration,
                    dt_ms,
                    seeds,
                    drivers: DriverMix::from_shares(d),
                    fleet: FleetMix::from_shares(f),
                    patches: patches.into_iter().map(PathBuf::from).collect(),
                    edits,
                    ..Scenario::default()
                };
                s.tuning.normal.time_headway_s = headway;
                s
            },
        )
}

proptest! {
    #[test]
    fn scenarios_round_trip_through_toml(s in scenario()) {
        let text = toml::to_string(&s).unwrap();
        prop_assert_eq!(parse(&text).unwrap(), s, "{}", text);
    }

    /// A scenario that only sets what `rusthour run` took as flags before
    /// M5.5 runs exactly what those flags ran.
    #[test]
    fn defaults_reproduce_the_flag_run(
        seed in any::<u32>(),
        vehicles in 0..12u32,
        steps in 1..400u64,
    ) {
        let text = format!(
            "format = 1\nvehicles = {vehicles}\nduration = \"{}ms\"\nseeds = [{seed}]\n\
             [map]\npath = \"ring.rhnet\"\n",
            steps * 100
        );
        let run = parse(&text).unwrap().check().unwrap();
        prop_assert_eq!((run.steps, &run.seeds[..]), (steps, &[u64::from(seed)][..]));
        // What the CLI built from flags before M5.5.
        let flags = Config {
            target_vehicles: vehicles,
            profile_mix: DriverMix::default().weights().unwrap(),
            class_mix: FleetMix::default().weights().unwrap(),
            ..Config::default()
        };
        let hash = |config| {
            let mut sim = InProcess::with_network(config, u64::from(seed), ring()).unwrap();
            sim.step(steps);
            sim.state_hash()
        };
        prop_assert_eq!(hash(run.config), hash(flags));
    }
}
