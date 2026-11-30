//! A/B study end to end (M5.9): two scenario files, one with a roundabout
//! patch, run over several seeds and compared, as in
//! `examples/ab-roundabout`.

use std::path::Path;
use std::process::Command;

use rusthour_api::{
    Connection, EndControl, Network, Node, NodeId, OsmWayPart, Point, Road, RoadClass, RoadId,
};
use serde_json::Value;

/// OSM id of grid node `i`.
fn osm_node(i: usize) -> i64 {
    1000 + i64::try_from(i).unwrap()
}

/// 3×3 nodes 200 m apart joined by two-way streets, every movement but
/// U-turns allowed; row `r` is OSM way `100 + r`, column `c` way `200 + c`.
/// The centre crossing, node 4 (OSM 1004), has traffic signals.
fn grid() -> Network {
    const K: usize = 3;
    #[allow(clippy::cast_precision_loss)]
    let at = |i: usize| Point {
        x: (i % K) as f64 * 200.0,
        y: (i / K) as f64 * 200.0,
    };
    let node = |i: usize| NodeId(u32::try_from(i).unwrap());
    let mut roads = vec![];
    for a in 0..K * K {
        let right = (a % K + 1 < K).then(|| (a + 1, 100 + a / K));
        let up = (a / K + 1 < K).then(|| (a + K, 200 + a % K));
        for (b, way) in right.into_iter().chain(up) {
            for (from, to) in [(a, b), (b, a)] {
                roads.push(Road {
                    from_node: node(from),
                    to_node: node(to),
                    geometry: vec![at(from), at(to)],
                    speed_limit_mps: 13.9,
                    lanes: 1,
                    name: Some(format!("Way {way}")),
                    osm: Some(OsmWayPart {
                        way: i64::try_from(way).unwrap(),
                        from_node: osm_node(from),
                        to_node: osm_node(to),
                    }),
                    roundabout: false,
                    class: RoadClass::Residential,
                    priority_road: false,
                    end_control: if to == 4 {
                        EndControl::Signals
                    } else {
                        EndControl::None
                    },
                    turn_lanes: vec![],
                });
            }
        }
    }
    let mut connections = vec![];
    for (i, a) in roads.iter().enumerate() {
        for (j, b) in roads.iter().enumerate() {
            if a.to_node == b.from_node && b.to_node != a.from_node {
                connections.push(Connection {
                    from_road: RoadId(u32::try_from(i).unwrap()),
                    to_road: RoadId(u32::try_from(j).unwrap()),
                });
            }
        }
    }
    Network {
        nodes: (0..K * K)
            .map(|i| Node {
                position: at(i),
                osm_node: Some(osm_node(i)),
            })
            .collect(),
        roads,
        connections,
    }
}

const SCENARIO: &str = r#"
format = 1
vehicles = 30
duration = "10min"
seeds = { from = 1, to = 5 }
metrics = true

[map]
path = "grid.rhnet"
"#;

const PATCH: &str = r#"
# The signalled centre crossing as a roundabout.
[[edit]]
kind = "roundabout"
id = "roundabout-1"
junction = { node = 1004 }
arms = [
  { way = 101, from_node = 1003, to_node = 1004 },
  { way = 101, from_node = 1004, to_node = 1003 },
  { way = 101, from_node = 1004, to_node = 1005 },
  { way = 101, from_node = 1005, to_node = 1004 },
  { way = 201, from_node = 1001, to_node = 1004 },
  { way = 201, from_node = 1004, to_node = 1001 },
  { way = 201, from_node = 1004, to_node = 1007 },
  { way = 201, from_node = 1007, to_node = 1004 },
]
"#;

fn rusthour(args: &[&str]) -> Vec<u8> {
    let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
        .args(args)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {err}");
    out.stdout
}

fn run(dir: &Path, scenario: &str) -> String {
    let out = dir.join(scenario.replace(".toml", ".json"));
    let (scenario, out_str) = (dir.join(scenario), out.to_str().unwrap().to_owned());
    rusthour(&[
        "run",
        "--scenario",
        scenario.to_str().unwrap(),
        "--out",
        &out_str,
    ]);
    out_str
}

#[test]
fn a_roundabout_patch_runs_and_compares_end_to_end() {
    let dir = std::env::temp_dir().join(format!("rusthour-ab-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let meta = rusthour_import::rhnet::Metadata::default();
    std::fs::write(
        dir.join("grid.rhnet"),
        rusthour_import::rhnet::encode(&meta, &grid()),
    )
    .unwrap();
    std::fs::write(dir.join("base.toml"), SCENARIO).unwrap();
    std::fs::write(
        dir.join("roundabout.toml"),
        format!("patches = [\"roundabout.patch.toml\"]\n{SCENARIO}"),
    )
    .unwrap();
    std::fs::write(dir.join("roundabout.patch.toml"), PATCH).unwrap();

    let (a, b) = (run(&dir, "base.toml"), run(&dir, "roundabout.toml"));
    let j: Value = serde_json::from_slice(&rusthour(&["compare", &a, &b, "--json"])).unwrap();

    assert_eq!(j["method"], "paired", "{j}");
    assert_eq!(j["warnings"], serde_json::json!([]), "{j}");
    for (key, m) in j["metrics"].as_object().unwrap() {
        assert_eq!(m["a"]["n"], 5, "{key}: {m}");
        assert!(!m["verdict"].as_str().unwrap().contains("Too few"), "{m}");
    }
    // The report finds the edited junction: the signals before, the ring
    // after, with traffic on both sides.
    let edited = &j["edited_junctions"].as_array().unwrap()[..];
    assert_eq!(edited.len(), 1, "{j}");
    assert_eq!(edited[0]["edit"], "roundabout-1");
    assert_eq!(edited[0]["junction"]["node"], 1004);
    let vehicles = &edited[0]["vehicles"];
    for side in ["a", "b"] {
        assert!(
            vehicles[side]["mean"].as_f64().unwrap() > 50.0,
            "{vehicles}"
        );
    }
    let only = |side: &str| j["junctions"][side].as_array().unwrap().clone();
    assert!(only("only_in_a").iter().any(|k| k["key"]["node"] == 1004));
    assert!(
        only("only_in_b")
            .iter()
            .any(|k| k["key"]["edit"] == "roundabout-1")
    );
    // Sane verdict: at this light load, a roundabout's entries wait less
    // than a red light does.
    let per = &edited[0]["delay_per_vehicle_s"];
    assert_eq!(per["significant"], true, "{per}");
    assert!(per["diff"]["mean"].as_f64().unwrap() < 0.0, "{per}");

    let text = String::from_utf8(rusthour(&["compare", &a, &b])).unwrap();
    assert!(
        text.contains("Edited junction roundabout-1: node 1004 (Way 101 / Way 201)"),
        "{text}"
    );
    std::fs::remove_dir_all(dir).ok();
}
