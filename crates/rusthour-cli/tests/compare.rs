//! `rusthour compare` on synthetic multi-seed results.

use std::path::PathBuf;
use std::process::{Command, Output};

use rusthour_api::{
    Metrics, MovementMetrics, NodeId, NodeRef, OsmWayPart, RoadId, RoadMetrics, RoadRef,
};
use serde_json::{Value, json};

fn osm(way: i64) -> RoadRef {
    RoadRef::Osm(OsmWayPart {
        way,
        from_node: 1,
        to_node: 2,
    })
}

fn created(n: u16) -> RoadRef {
    RoadRef::Created {
        edit: "rb".to_owned(),
        n,
    }
}

fn road(key: RoadRef, flow_per_h: f64) -> RoadMetrics {
    RoadMetrics {
        road: RoadId(0),
        key: Some(key),
        entries: 1,
        exits: 1,
        removed: 0,
        flow_per_h,
        mean_speed_mps: None,
        mean_queue: 0.0,
        max_queue: 0,
        vehicle_hours: 0.0,
    }
}

fn movement(junction: NodeRef, from: RoadRef, passages: u32, delay_s: f64) -> MovementMetrics {
    MovementMetrics {
        junction: NodeId(0),
        junction_key: Some(junction),
        from_road: RoadId(0),
        from_key: Some(from),
        to_road: RoadId(1),
        to_key: None,
        passages,
        mean_delay_s: delay_s,
    }
}

/// A multi-seed result whose mean delay is 60 s plus `delay(seed)`, and
/// whose every run has these roads and movements.
fn result(
    seeds: &[u64],
    delay: impl Fn(u64) -> f64,
    roads: &[RoadMetrics],
    movements: &[MovementMetrics],
    edits: &Value,
) -> Value {
    let runs: Vec<Value> = seeds
        .iter()
        .map(|&s| {
            let metrics = Metrics {
                sim_time_s: 3600.0,
                roads: roads.to_vec(),
                movements: movements.to_vec(),
                ..Metrics::default()
            };
            #[allow(clippy::cast_precision_loss)]
            let spread = (s % 3) as f64;
            json!({
                "seed": s,
                "throughput_per_h": 5000.0 + spread,
                "removed_per_arrival": 0.01,
                "mean_travel_time_s": 300.0 + spread,
                "mean_delay_s": 60.0 + spread + delay(s),
                "vehicle_hours": 900.0 + spread,
                "metrics": metrics,
            })
        })
        .collect();
    json!({
        "format": 2,
        "scenario": {
            "format": 1, "duration": "1h", "dt_ms": 100, "seeds": seeds, "edit": edits,
        },
        "map_hash": "00000000000000aa",
        "runs": runs,
    })
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("rusthour-compare-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, value: &Value) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, value.to_string()).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn compare(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rusthour"))
        .arg("compare")
        .args(args)
        .output()
        .unwrap()
}

fn compare_json(args: &[&str]) -> Value {
    let out = compare(&[args, &["--json"]].concat());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

const SEEDS: [u64; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];

/// A known difference: B's delay is A's plus 12 s ± 0.5 s per seed.
fn twelve_seconds_worse(dir: &Dir) -> (String, String) {
    let a = result(&SEEDS, |_| 0.0, &[], &[], &json!([]));
    #[allow(clippy::cast_precision_loss)]
    let b = result(
        &SEEDS,
        |s| 12.0 + (s % 2) as f64 - 0.5,
        &[],
        &[],
        &json!([]),
    );
    (dir.write("a.json", &a), dir.write("b.json", &b))
}

#[test]
fn a_known_difference_is_reported_with_its_interval_and_effect() {
    let dir = Dir::new("known");
    let (a, b) = twelve_seconds_worse(&dir);
    let out = compare(&[&a, &b]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("paired by seed"), "{text}");
    assert!(
        text.contains("B increases mean delay by 12.0 s (95% CI 11.6 to 12.4 s), large effect"),
        "{text}"
    );
    assert!(
        text.contains("No significant difference in throughput"),
        "{text}"
    );

    let j = compare_json(&[&a, &b]);
    assert_eq!(j["method"], "paired");
    let delay = &j["metrics"]["mean_delay_s"];
    assert!((delay["diff"]["mean"].as_f64().unwrap() - 12.0).abs() < 1e-9);
    assert_eq!(delay["significant"], true);
    assert_eq!(delay["better"], "a");
    assert_eq!(delay["effect"], "large");
    assert_eq!(j["metrics"]["throughput_per_h"]["significant"], false);
}

#[test]
fn different_seeds_use_welch_and_warn() {
    let dir = Dir::new("welch");
    let a = dir.write("a.json", &result(&SEEDS, |_| 0.0, &[], &[], &json!([])));
    let b = dir.write(
        "b.json",
        &result(&[11, 12, 13, 14, 15], |_| 5.0, &[], &[], &json!([])),
    );
    let out = compare(&[&a, &b, "--json"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("warning: A and B ran different seeds"),
        "{err}"
    );
    let j: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["method"], "welch");
    assert_eq!(j["metrics"]["mean_delay_s"]["b"]["n"], 5);
}

#[test]
fn fewer_than_five_seeds_warn() {
    let dir = Dir::new("few");
    let seeds = [1, 2, 3];
    let a = dir.write("a.json", &result(&seeds, |_| 0.0, &[], &[], &json!([])));
    let b = dir.write("b.json", &result(&seeds, |_| 1.0, &[], &[], &json!([])));
    let out = compare(&[&a, &b]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains("warning: only 3 seeds in A and 3 in B"),
        "{err}"
    );
    let (a, b) = twelve_seconds_worse(&dir);
    let err = String::from_utf8_lossy(&compare(&[&a, &b]).stderr).into_owned();
    assert!(!err.contains("seeds"), "{err}");
}

#[test]
fn roads_and_junctions_match_by_key_and_edits_are_listed_apart() {
    let dir = Dir::new("keys");
    let junction = NodeRef::Osm { node: 5 };
    let ring = NodeRef::Created {
        edit: "rb".to_owned(),
        n: 0,
    };
    let a = result(
        &SEEDS,
        |_| 0.0,
        &[road(osm(1), 100.0), road(osm(2), 200.0), road(osm(3), 50.0)],
        &[
            movement(junction.clone(), osm(1), 100, 36.0),
            movement(NodeRef::Osm { node: 9 }, osm(3), 50, 10.0),
        ],
        &json!([]),
    );
    let roundabout = json!([{
        "kind": "roundabout", "id": "rb", "junction": { "node": 5 }, "arms": [],
    }]);
    let b = result(
        &SEEDS,
        |_| 0.0,
        &[
            road(osm(1), 150.0),
            road(created(0), 300.0),
            road(osm(3), 55.0),
        ],
        &[
            // 120 vehicles enter the ring; the ring movement is not an entry.
            movement(ring.clone(), osm(1), 120, 18.0),
            movement(ring, created(0), 120, 3.0),
            movement(NodeRef::Osm { node: 9 }, osm(3), 50, 10.0),
        ],
        &roundabout,
    );
    let (a, b) = (dir.write("a.json", &a), dir.write("b.json", &b));
    let j = compare_json(&[&a, &b]);

    let roads = &j["roads"];
    let top = roads["changed"].as_array().unwrap();
    assert_eq!(top[0]["key"]["way"], 1);
    assert!((top[0]["flow_per_h"]["diff"]["mean"].as_f64().unwrap() - 50.0).abs() < 1e-9);
    assert_eq!(top[1]["key"]["way"], 3);
    assert_eq!(roads["only_in_a"][0]["key"]["way"], 2);
    assert_eq!(roads["only_in_b"][0]["key"]["edit"], "rb");
    assert_eq!(roads["only_in_b"][0]["flow_per_h"], 300.0);
    assert_eq!(j["junctions"]["only_in_a"][0]["key"]["node"], 5);
    assert_eq!(j["junctions"]["only_in_b"][0]["key"]["edit"], "rb");

    let edited = &j["edited_junctions"][0];
    assert_eq!(edited["edit"], "rb");
    let vehicles = &edited["vehicles"];
    assert_eq!(
        (
            vehicles["a"]["mean"].as_f64(),
            vehicles["b"]["mean"].as_f64()
        ),
        (Some(100.0), Some(120.0))
    );
    // A: 100 × 36 s = 1 veh·h, 36 s each; B: 120 × 21 s = 0.7 veh·h, 21 s each.
    let per = &edited["delay_per_vehicle_s"];
    assert!((per["a"]["mean"].as_f64().unwrap() - 36.0).abs() < 1e-9);
    assert!((per["b"]["mean"].as_f64().unwrap() - 21.0).abs() < 1e-9);
    assert!((edited["delay_veh_h"]["b"]["mean"].as_f64().unwrap() - 0.7).abs() < 1e-9);

    let text = String::from_utf8_lossy(&compare(&[&a, &b]).stdout).into_owned();
    assert!(text.contains("Edited junction rb"), "{text}");
    assert!(text.contains("road 0 of edit `rb`"), "{text}");
}

#[test]
fn exit_codes() {
    let dir = Dir::new("exit");
    let (a, b) = twelve_seconds_worse(&dir);
    assert_eq!(compare(&[&a, &b]).status.code(), Some(0));
    let worse = compare(&[&a, &b, "--fail-if-worse", "mean_delay_s"]);
    assert_eq!(worse.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&worse.stderr).contains("B is worse in mean delay"));
    let same = compare(&[&a, &b, "--fail-if-worse", "throughput_per_h"]);
    assert_eq!(same.status.code(), Some(0));
    assert_eq!(
        compare(&[&a, &b, "--fail-if-worse", "speed"]).status.code(),
        Some(2)
    );

    let missing = compare(&[&a, "/nonexistent.json"]);
    assert_eq!(missing.status.code(), Some(1));
    let single = dir.write("single.json", &json!({ "tick": 10, "state_hash": 1 }));
    let out = compare(&[&a, &single]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("is not a multi-seed result"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn fixed_quantities_get_no_effect_size_and_vehicle_hours_no_verdict() {
    let dir = Dir::new("fixed");
    let a = result(&SEEDS, |_| 0.0, &[], &[], &json!([]));
    let mut b = result(&SEEDS, |_| 0.0, &[], &[], &json!([]));
    // Every seed of B removes twice as many: a difference without spread.
    for run in b["runs"].as_array_mut().unwrap() {
        run["removed_per_arrival"] = json!(0.02);
    }
    let (a, b) = (dir.write("a.json", &a), dir.write("b.json", &b));
    let j = compare_json(&[&a, &b]);
    let removed = &j["metrics"]["removed_per_arrival"];
    assert!(
        removed["hedges_g"].is_null() && removed["effect"].is_null(),
        "{removed}"
    );
    // A fixed fleet fixes vehicle-hours, so they are not compared.
    assert!(j["metrics"].get("vehicle_hours").is_none(), "{j}");
    let text = String::from_utf8_lossy(&compare(&[&a, &b]).stdout).into_owned();
    assert!(
        !text.contains("vehicle-hours") && !text.contains("large effect"),
        "{text}"
    );
    assert!(text.contains("n/a"), "{text}");
    assert_eq!(
        compare(&[&a, &b, "--fail-if-worse", "vehicle_hours"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn the_header_shows_both_durations_and_no_minus_zero() {
    let dir = Dir::new("header");
    let a = result(&SEEDS, |_| 0.0, &[], &[], &json!([]));
    let mut b = result(&SEEDS, |_| 0.0, &[], &[], &json!([]));
    b["scenario"]["duration"] = json!("6min");
    for run in b["runs"].as_array_mut().unwrap() {
        let t = run["throughput_per_h"].as_f64().unwrap();
        run["throughput_per_h"] = json!(t - 0.3);
    }
    let (a, b) = (dir.write("a.json", &a), dir.write("b.json", &b));
    let text = String::from_utf8_lossy(&compare(&[&a, &b]).stdout).into_owned();
    assert!(text.contains("A 1h, B 6min;"), "{text}");
    for minus_zero in ["-0 ", "-0)", "(-0 "] {
        assert!(!text.contains(minus_zero), "{minus_zero:?} in {text}");
    }
}

#[test]
fn every_edit_is_listed_and_a_cut_off_warns() {
    let dir = Dir::new("edits");
    let road = json!({ "way": 7, "from_node": 1, "to_node": 2 });
    let edits = json!([
        { "kind": "speed_limit", "id": "speed-1", "road": road, "kmh": 50.0 },
        { "kind": "close", "id": "close-1", "road": road },
        { "kind": "lanes", "id": "lanes-1", "road": road, "lanes": 2 },
        { "kind": "junction_control", "id": "stop-1", "junction": { "node": 5 }, "control": "stop" },
    ]);
    let a = result(&SEEDS, |_| 0.0, &[], &[], &json!([]));
    let mut b = result(&SEEDS, |_| 0.0, &[], &[], &edits);
    b["cut_off"] = json!({ "edits": ["close-1"], "roads": 58 });
    let (a, b) = (dir.write("a.json", &a), dir.write("b.json", &b));
    let out = compare(&[&a, &b]);
    let (text, err) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(text.contains("Edits in A: none"), "{text}");
    for line in [
        "speed-1: speed limit 50 km/h on road way 7 from 1 to 2",
        "close-1: closes road way 7 from 1 to 2",
        "lanes-1: 2 lanes on road way 7 from 1 to 2",
        "stop-1: stop at junction node 5",
    ] {
        assert!(text.contains(line), "{line:?} in {text}");
    }
    assert!(
        err.contains("warning: B cuts off 58 roads") && err.contains("different trips"),
        "{err}"
    );
    let j = compare_json(&[&a, &b]);
    assert_eq!(j["edits"]["b"].as_array().unwrap().len(), 4, "{j}");
    assert!(
        j["warnings"][0].as_str().unwrap().contains("cuts off"),
        "{j}"
    );
}
