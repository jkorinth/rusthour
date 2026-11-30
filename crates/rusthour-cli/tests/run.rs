//! The `run` command's output, as the M1 trial and scripts consume it.

use std::process::Command;

fn run(args: &[&str]) -> serde_json::Value {
    let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
        .arg("run")
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn run_prints_the_state_hash_and_the_counts() {
    let a = run(&["--steps", "20"]);
    assert_eq!(a["protocol_version"], 3);
    assert_eq!(a["tick"], 20);
    assert!(a["state_hash"].is_u64());
    assert_eq!(a["vehicles"], 0);
    assert_eq!(a["waiting"], 0);
    assert_eq!(
        (a["arrived"].as_u64(), a["removed_stuck"].as_u64()),
        (Some(0), Some(0))
    );
    assert!(a["removed_per_arrival"].is_null(), "no arrivals is not 0%");
    assert!(a.get("stuck_roads").is_none(), "only with --report-stuck");
    assert_eq!(a, run(&["--steps", "20"]), "same seed, same output");
}

#[test]
fn a_missing_map_is_a_clear_error() {
    let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
        .args(["run", "--map", "/nonexistent.rhnet"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot read /nonexistent.rhnet"));
}

#[test]
fn vehicles_without_a_map_is_an_error() {
    let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
        .args(["run", "--steps", "20", "--vehicles", "5"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--map"), "{err}");
    // The usage line must not make --steps look required (M3 UX review N6).
    let usage = err.lines().find(|l| l.starts_with("Usage:")).unwrap_or("");
    assert!(!usage.contains("--steps"), "{err}");
}

/// A map of four 15 m roads in a ring, which gridlocks under load.
fn ring_map(dir: &std::path::Path) -> std::path::PathBuf {
    use rusthour_api::{Connection, Network, Node, NodeId, OsmWayPart, Point, Road, RoadId};
    let p = |i: f64| Point {
        x: 15.0 * i,
        y: 0.0,
    };
    let road = |i: u32| Road {
        from_node: NodeId(i),
        to_node: NodeId((i + 1) % 4),
        geometry: vec![p(f64::from(i)), p(f64::from(i + 1))],
        speed_limit_mps: 10.0,
        lanes: 1,
        name: Some(format!("Ring {i}")),
        osm: Some(OsmWayPart {
            way: 700 + i64::from(i),
            from_node: 1,
            to_node: 2,
        }),
        // Not a roundabout: circulating heads would skip the room check.
        roundabout: false,
        class: rusthour_api::RoadClass::Unknown,
        priority_road: false,
        end_control: rusthour_api::EndControl::None,
        turn_lanes: vec![],
    };
    let network = Network {
        nodes: (0..4)
            .map(|i| Node {
                position: p(f64::from(i)),
                osm_node: None,
            })
            .collect(),
        roads: (0..4).map(road).collect(),
        connections: (0..4)
            .map(|i| Connection {
                from_road: RoadId(i),
                to_road: RoadId((i + 1) % 4),
            })
            .collect(),
    };
    let meta = rusthour_import::rhnet::Metadata::default();
    let path = dir.join("ring.rhnet");
    std::fs::write(&path, rusthour_import::rhnet::encode(&meta, &network)).unwrap();
    path
}

#[test]
fn report_stuck_lists_the_roads_with_removals() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = ring_map(&dir);
    let out = run(&[
        "--map",
        map.to_str().unwrap(),
        "--vehicles",
        "40",
        // Trips yield to traffic when they enter (M4.12); trucks need a whole
        // 15 m road, so a truck and car mix still locks the ring.
        "--fleet",
        "truck=1,car=1",
        "--steps",
        "30000",
        "--report-stuck",
    ]);
    let removed = out["removed_stuck"].as_u64().unwrap();
    assert!(removed > 0, "the ring should gridlock: {out}");
    assert!(out["removed_per_arrival"].is_f64());
    let roads = out["stuck_roads"].as_array().unwrap();
    assert_eq!(out["stuck_roads_total"], roads.len());
    assert!((1..=4).contains(&roads.len()));
    let sum: u64 = roads.iter().map(|r| r["removed"].as_u64().unwrap()).sum();
    assert_eq!(sum, removed, "at most four roads, all listed");
    let first = &roads[0];
    assert!(first["name"].as_str().unwrap().starts_with("Ring "));
    assert!(first["osm_way"].as_i64().unwrap() >= 700);
    assert_eq!(first["roundabout"], false);
    std::fs::remove_dir_all(dir).ok();
}

/// M3 trial finding 2: `--dt-ms 0` panicked, and 100 s steps ran silently.
#[test]
fn regression_m3_12_dt_ms_outside_1_to_1000_is_a_clear_error() {
    for dt in ["0", "1001", "100000"] {
        let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
            .args(["run", "--steps", "1", "--dt-ms", dt])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "--dt-ms {dt}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("--dt-ms") && err.contains("1..=1000"), "{err}");
    }
    for dt in ["1", "1000"] {
        assert_eq!(run(&["--steps", "2", "--dt-ms", dt])["tick"], 2);
    }
}

#[test]
fn the_driver_and_fleet_mix_are_options_and_in_the_output() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-mix-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = ring_map(&dir);
    let base = [
        "--map",
        map.to_str().unwrap(),
        "--vehicles",
        "8",
        "--steps",
        "300",
    ];
    let default = run(&base);
    assert_eq!(default["drivers"]["aggressive"], 0.15);
    assert_eq!(default["fleet"]["bus"], 0.02);
    let mixed = run(&[
        &base[..],
        &["--drivers", "cautious=1", "--fleet", "car=3,truck=1"],
    ]
    .concat());
    assert_eq!(mixed["drivers"]["cautious"], 1.0);
    assert_eq!(mixed["drivers"]["normal"], 0.0);
    assert_eq!(mixed["fleet"]["truck"], 0.25);
    assert_ne!(mixed["state_hash"], default["state_hash"]);
    std::fs::remove_dir_all(dir).ok();

    let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
        .args(["run", "--fleet", "car=85,lorry=5"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("--fleet") && err.contains("unknown vehicle class “lorry”"),
        "{err}"
    );
}

#[test]
fn patches_apply_with_warnings_and_unresolved_targets_exit_2() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-patch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = ring_map(&dir);
    let patch = |name: &str, text: &str| {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let slow = patch(
        "slow.toml",
        r#"
        map = { area = "bensheim-1km", source_date = "2026-10-20" }
        [[edit]]
        kind = "speed_limit"
        id = "slow-ring"
        road = { way = 700, from_node = 1, to_node = 2 }
        kmh = 20
        "#,
    );
    let close = patch(
        "close.json",
        r#"{ "edit": [{ "kind": "close", "id": "close-ring", "road": { "way": 701, "from_node": 1, "to_node": 2 } }] }"#,
    );
    let args = |patches: &[&str]| {
        let mut args = vec!["run", "--map", map.to_str().unwrap(), "--steps", "50"];
        for p in patches {
            args.extend(["--patch", p]);
        }
        Command::new(env!("CARGO_BIN_EXE_rusthour"))
            .args(args)
            .output()
            .unwrap()
    };

    let out = args(&[&slow, &close]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains("warning: patch made on bensheim-1km of 2026-10-20"),
        "{err}"
    );
    assert!(
        err.contains("warning: closing roads (`close-ring`) cuts off"),
        "{err}"
    );
    // compare reads it from the result (M5 trial, finding 3).
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        result["cut_off"]["edits"],
        serde_json::json!(["close-ring"])
    );
    assert!(result["cut_off"]["roads"].as_u64() > Some(0), "{result}");

    let gone = patch(
        "gone.toml",
        r#"
        [[edit]]
        kind = "close"
        id = "close-gone"
        road = { way = 700, from_node = 1, to_node = 3 }
        [[edit]]
        kind = "lanes"
        id = "slow-ring"
        road = { way = 702, from_node = 1, to_node = 2 }
        lanes = 2
        "#,
    );
    let out = args(&[&slow, &gone]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(out.stdout.is_empty());
    assert!(
        err.contains("error: edit `close-gone` targets road way 700 from 1 to 3")
            && err.contains("way 700 from 1 to 2"),
        "{err}"
    );
    assert!(
        err.contains("error: edit id `slow-ring` is used more than once"),
        "{err}"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_scenario_file_runs_like_its_flags_and_flags_override_it() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-scenario-{}", std::process::id()));
    let maps = dir.join("maps");
    std::fs::create_dir_all(&maps).unwrap();
    let map = ring_map(&maps);
    std::fs::write(
        maps.join("slow.toml"),
        "[[edit]]\nkind = \"speed_limit\"\nid = \"slow\"\n\
         road = { way = 700, from_node = 1, to_node = 2 }\nkmh = 20\n",
    )
    .unwrap();
    let scenario = dir.join("s.toml");
    std::fs::write(
        &scenario,
        r#"
        format = 1
        vehicles = 6
        duration = "30s"
        seeds = [7]
        patches = ["maps/slow.toml"]
        [map]
        path = "maps/ring.rhnet"
        area = "elsewhere"
        [fleet]
        car = 1
        "#,
    )
    .unwrap();
    let s = scenario.to_str().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
        .args(["run", "--scenario", s])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    // Only what the scenario set: an area, no date (M5 trial, finding 16).
    assert!(
        err.contains("warning: the scenario expects map elsewhere, but"),
        "{err}"
    );
    let a: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(a["tick"], 300);
    let echo = &a["scenario"];
    assert_eq!(echo["map"]["path"], map.to_str().unwrap());
    assert_eq!(echo["seeds"], serde_json::json!([7]));
    // The patch files' edits are inline, so the echo runs as it is.
    assert!(echo.get("patches").is_none(), "{echo}");
    assert_eq!(echo["edit"][0]["id"], "slow");
    assert!(a["network_hash"].as_str().unwrap().len() == 16, "{a}");

    let slow = maps.join("slow.toml");
    let flags = [
        "--map",
        map.to_str().unwrap(),
        "--vehicles",
        "6",
        "--steps",
        "300",
        "--seed",
        "7",
        "--fleet",
        "car=1",
        "--patch",
        slow.to_str().unwrap(),
    ];
    let b = run(&flags);
    assert_eq!(a["state_hash"], b["state_hash"]);
    assert_eq!(a["network_hash"], b["network_hash"]);

    let c = run(&["--scenario", s, "--seed", "8", "--steps", "50"]);
    assert_eq!(
        (c["tick"].as_u64(), c["scenario"]["duration"].as_str()),
        (Some(50), Some("5s"))
    );
    assert_eq!(c["scenario"]["seeds"], serde_json::json!([8]));
    assert_ne!(c["state_hash"], a["state_hash"]);

    // `--duration` overrides the scenario's duration, as `--steps` does.
    let timed = run(&["--scenario", s, "--duration", "5s"]);
    assert_eq!(
        (
            timed["tick"].as_u64(),
            timed["scenario"]["duration"].as_str()
        ),
        (Some(50), Some("5s"))
    );
    let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
        .args(["run", "--scenario", s, "--duration", "soon"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(err.contains("“soon” is not a duration"), "{err}");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_minimal_scenario_runs_what_no_options_ran() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-min-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("min.toml");
    std::fs::write(&path, "format = 1\n").unwrap();
    assert_eq!(run(&["--scenario", path.to_str().unwrap()]), run(&[]));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn bad_scenario_files_say_what_is_wrong() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let try_run = |text: &str| {
        let path = dir.join("bad.toml");
        std::fs::write(&path, text).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
            .args(["run", "--scenario", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.stdout.is_empty());
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (code, err) = try_run("format = 1\nvehicle_count = 10\n");
    assert_eq!(code, Some(2), "{err}");
    assert!(
        err.contains("bad.toml is not a usable scenario") && err.contains("vehicle_count"),
        "{err}"
    );
    let (code, err) = try_run("format = 1\nvehicles = 10\nduration = \"2 hours\"\n");
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("error: map: missing"), "{err}");
    assert!(
        err.contains("error: duration: “2 hours” is not a duration"),
        "{err}"
    );
    let (code, err) = try_run("format = 1\n[map]\npath = \"nowhere.rhnet\"\n");
    assert_eq!(code, Some(1));
    assert!(
        err.contains("cannot read") && err.contains("nowhere.rhnet"),
        "{err}"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn metrics_list_trips_roads_and_movements_by_key() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-metrics-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = ring_map(&dir);
    let args = [
        "--map",
        map.to_str().unwrap(),
        "--vehicles",
        "3",
        "--steps",
        "3000",
    ];
    let plain = run(&args);
    assert!(plain.get("metrics").is_none(), "only with --metrics");
    let out = run(&[&args[..], &["--metrics"]].concat());
    assert_eq!(out["state_hash"], plain["state_hash"]);
    let m = &out["metrics"];
    assert_eq!(m["arrived"]["trips"], out["arrived"]);
    assert!(m["arrived"]["mean_delay_s"].is_f64(), "{m}");
    let road = &m["roads"][0];
    assert_eq!(road["key"]["way"], 700);
    assert!(road["flow_per_h"].as_f64().unwrap() > 0.0);
    assert!(m["movements"][0]["from_key"]["way"].is_i64());

    // A scenario asks for them with `metrics = true`.
    let scenario = dir.join("s.toml");
    std::fs::write(
        &scenario,
        "format = 1\nvehicles = 3\nduration = \"300s\"\nmetrics = true\n\
         [map]\npath = \"ring.rhnet\"\n",
    )
    .unwrap();
    let from_file = run(&["--scenario", scenario.to_str().unwrap(), "--seed", "42"]);
    assert_eq!(from_file["metrics"], out["metrics"]);
    std::fs::remove_dir_all(dir).ok();
}

/// The fields a multi-seed result holds once, not per run.
const SHARED: [&str; 5] = ["scenario", "network_hash", "map_hash", "drivers", "fleet"];

#[test]
fn every_seed_runs_and_each_run_equals_that_seed_alone() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-seeds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    ring_map(&dir);
    let scenario = dir.join("s.toml");
    std::fs::write(
        &scenario,
        "format = 1\nvehicles = 4\nduration = \"200s\"\nseeds = { from = 1, to = 3 }\n\
         [map]\npath = \"ring.rhnet\"\n",
    )
    .unwrap();
    let s = scenario.to_str().unwrap();
    let out_file = dir.join("out.json");
    let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
        .args(["run", "--scenario", s, "--metrics", "--out"])
        .arg(&out_file)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(out.stdout.is_empty(), "--out writes the file only");
    assert_eq!(
        err.lines().filter(|l| l.starts_with("seed ")).count(),
        3,
        "{err}"
    );
    let all: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&out_file).unwrap()).unwrap();
    assert_eq!(all["format"], 2);
    assert_eq!(all["scenario"]["seeds"], serde_json::json!([1, 2, 3]));
    let runs = all["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 3);
    for (seed, multi) in (1..=3).zip(runs) {
        let mut alone = run(&["--scenario", s, "--metrics", "--seed", &seed.to_string()]);
        alone["scenario"]["seeds"] = all["scenario"]["seeds"].clone();
        for field in SHARED {
            assert_eq!(alone[field], all[field], "{field}");
            alone.as_object_mut().unwrap().remove(field);
        }
        assert_eq!(&alone, multi, "seed {seed}");
        assert!(multi["metrics"]["roads"].is_array());
    }
    // The summary holds the per-seed values' statistics.
    let delays: Vec<f64> = runs
        .iter()
        .map(|r| r["mean_delay_s"].as_f64().unwrap())
        .collect();
    let d = &all["summary"]["mean_delay_s"];
    assert_eq!(d["n"], 3);
    let mean = delays.iter().sum::<f64>() / 3.0;
    assert!((d["mean"].as_f64().unwrap() - mean).abs() < 1e-9, "{d}");
    let [lo, hi] = [0, 1].map(|i| d["ci95"][i].as_f64().unwrap());
    assert!(lo <= mean && mean <= hi, "{d}");
    for key in [
        "throughput_per_h",
        "removed_per_arrival",
        "mean_travel_time_s",
        "vehicle_hours",
    ] {
        assert!(all["summary"][key]["n"].is_u64(), "{key}");
    }

    // `--seeds` lists them on the command line; without --metrics only
    // the headline values are kept per seed.
    let flags = run(&["--scenario", s, "--seeds", "1..3"]);
    assert_eq!(flags["summary"], all["summary"]);
    assert!(flags["runs"][0].get("metrics").is_none());
    let listed = run(&["--scenario", s, "--seeds", "3,1"]);
    assert_eq!(listed["runs"][1]["state_hash"], runs[0]["state_hash"]);

    // A bad --out path fails before any run.
    let bad = Command::new(env!("CARGO_BIN_EXE_rusthour"))
        .args(["run", "--scenario", s, "--out", "/nonexistent/out.json"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&bad.stderr);
    assert_eq!(bad.status.code(), Some(1), "{err}");
    assert!(err.contains("cannot write /nonexistent/out.json") && !err.contains("seed 1 done"));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn steps_0_checks_without_running() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-zero-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = ring_map(&dir);
    let map = map.to_str().unwrap();
    // `--steps 0` stays allowed: it checks the patches and prints the hashes.
    let zero = run(&["--map", map, "--steps", "0"]);
    assert_eq!(
        (zero["tick"].as_u64(), zero["scenario"]["duration"].as_str()),
        (Some(0), Some("0s"))
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn patch_errors_point_at_their_line_and_exit_2() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-typo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = ring_map(&dir);
    let map = map.to_str().unwrap();
    let patch = dir.join("typo.toml");
    let try_patch = |text: &str| {
        std::fs::write(&patch, text).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
            .args(["run", "--map", map, "--patch", patch.to_str().unwrap()])
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    // The error points at the mistyped key's own line, and exits 2 like
    // every other patch error (M5 trial, finding 7).
    let (code, err) = try_patch(
        "[[edit]]\nkind = \"speed_limit\"\nid = \"s\"\n\
         road = { way = 700, from_node = 1, to_node = 2 }\nkph = 50\n",
    );
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("line 5") && err.contains("kph"), "{err}");
    let (code, err) = try_patch(
        "[[edit]]\nkind = \"junction_control\"\nid = \"j\"\njunction = { nod = 1 }\n\
         control = \"stop\"\n",
    );
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("line 4") && err.contains("{ node = "), "{err}");
    assert!(!err.contains("untagged"), "{err}");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn metrics_output_is_compact() {
    let dir = std::env::temp_dir().join(format!("rusthour-cli-compact-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = ring_map(&dir);
    let lines = |metrics: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_rusthour"))
            .args(["run", "--map", map.to_str().unwrap(), "--vehicles", "4"])
            .args(["--steps", "100"])
            .args(metrics)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).lines().count()
    };
    // One line: pretty-printing doubled the size (M5 trial, finding 20).
    assert_eq!(lines(&["--metrics"]), 1);
    assert!(lines(&[]) > 1);
    std::fs::remove_dir_all(dir).ok();
}
