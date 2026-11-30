//! `rusthour` — the Rust Hour command line.

mod compare;
mod stats;

use std::path::{Path, PathBuf};
use std::time::Instant;

use clap::{Args, CommandFactory as _, Parser, Subcommand, error::ErrorKind};
use rusthour_api::{
    Config, DriverMix, FleetMix, InProcess, MapRef, Network, Patch, PatchWarning, Refs, Scenario,
    ScenarioMap, Seeds, Simulation,
};
use rusthour_import::rhnet::Metadata;

/// Rust Hour traffic simulator, headless mode.
#[derive(Debug, Parser)]
#[command(name = "rusthour", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run a simulation for each seed and print the results as JSON.
    ///
    /// One seed prints that run's status; several print `"format": 2`, with
    /// each run under `runs` and their mean, standard deviation and 95%
    /// confidence interval under `summary`. `removed_per_arrival` is null
    /// when no vehicle arrived. The output echoes the scenario as run
    /// (`scenario`, with the patch files' edits inline) and, with a map,
    /// hashes of the map before and after its edits (`map_hash`,
    /// `network_hash`).
    Run(RunArgs),
    /// Compare two multi-seed results of `run`, A and B.
    ///
    /// For throughput, stuck removals, travel time and delay it gives each
    /// side's mean with its 95% confidence interval, the difference B − A
    /// with its interval (paired by seed if both ran the same seeds, else
    /// Welch's t test), Hedges' g and a verdict. It lists both sides' edits.
    /// With per-run metrics (`run --metrics`) it also compares the
    /// edited junctions, roads (by flow) and junctions (by approach delay),
    /// matched by stable key.
    Compare(CompareArgs),
}

/// The options of `compare`.
#[derive(Debug, Args)]
struct CompareArgs {
    /// The baseline result, a `run` output with several seeds.
    a: PathBuf,
    /// The result to compare with it.
    b: PathBuf,
    /// Print JSON instead of the text report.
    #[arg(long)]
    json: bool,
    /// Exit with 3 if B is significantly worse in this value; repeat for
    /// several.
    #[arg(long, value_name = "VALUE", value_parser = clap::builder::PossibleValuesParser::new(compare::COMPARED))]
    fail_if_worse: Vec<String>,
}

/// The options of `run`.
#[derive(Debug, Args)]
struct RunArgs {
    /// Scenario file (TOML): map, vehicles, duration, seeds, mixes,
    /// tuning and edits. Options given as well override its values;
    /// `--steps` or `--duration` overrides its duration, `--seed` its seeds, and
    /// `--patch` files apply after its edits.
    #[arg(long, value_name = "FILE")]
    scenario: Option<PathBuf>,
    /// Random seed; the same seed always gives the same result
    /// [default: 42].
    #[arg(long, conflicts_with = "seeds")]
    seed: Option<u64>,
    /// Seeds to run one after another, as a range `1..10` (both
    /// included) or a list `1,4,7`; overrides the scenario's seeds.
    #[arg(long, value_name = "FROM..TO|A,B,...", value_parser = parse_seeds)]
    seeds: Option<Seeds>,
    /// Number of fixed timesteps to simulate; overrides the scenario's
    /// duration [default: 100 s of simulated time, 1000 steps of 100 ms].
    #[arg(long)]
    steps: Option<u64>,
    /// Simulated time to run, e.g. `10min`, `1h30min` or `100s`;
    /// overrides the scenario's duration.
    #[arg(long, value_name = "TIME", conflicts_with = "steps")]
    duration: Option<String>,
    /// Timestep length in milliseconds, 1 to 1000; the driver model is
    /// tuned for 100 [default: 100].
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=1000))]
    dt_ms: Option<u32>,
    /// Vehicles to keep on the network (needs --map) [default: 0].
    #[arg(long)]
    vehicles: Option<u32>,
    /// Road network to run on, a `.rhnet` file; default is an empty map.
    #[arg(long)]
    map: Option<PathBuf>,
    /// Add `stuck_roads` (the ten roads with the most stuck removals) and
    /// `stuck_roads_total` (how many roads had any).
    #[arg(long)]
    report_stuck: bool,
    /// Add `metrics`: trip means, network totals, and per road and
    /// movement flows, speeds, queues and delays (ADR-0010); also on
    /// with `metrics = true` in the scenario. Several seeds: per run.
    #[arg(long)]
    metrics: bool,
    /// Write the JSON to this file instead of standard output.
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
    /// Share of each driver profile; names left out get 0 and only the
    /// ratios matter [default: aggressive=15,normal=60,cautious=20,erratic=5]
    #[arg(long, value_name = "NAME=SHARE,...")]
    drivers: Option<DriverMix>,
    /// Share of each vehicle class, as for --drivers
    /// [default: car=85,van=8,truck=5,bus=2]
    #[arg(long, value_name = "NAME=SHARE,...")]
    fleet: Option<FleetMix>,
    /// Network edits to apply to the map, a TOML file (JSON if it ends
    /// in `.json`); repeat for several, applied in order. Exits with 2
    /// if an edit's target is not on the map (needs --map).
    #[arg(long, value_name = "FILE")]
    patch: Vec<PathBuf>,
}

/// The options that override a scenario's values.
struct Overrides {
    seeds: Option<Seeds>,
    dt_ms: Option<u32>,
    vehicles: Option<u32>,
    map: Option<PathBuf>,
    drivers: Option<DriverMix>,
    fleet: Option<FleetMix>,
    patch: Vec<PathBuf>,
}

impl Overrides {
    fn apply(self, s: &mut Scenario) {
        s.seeds = self.seeds.unwrap_or_else(|| s.seeds.clone());
        s.dt_ms = self.dt_ms.unwrap_or(s.dt_ms);
        s.vehicles = self.vehicles.unwrap_or(s.vehicles);
        if let Some(path) = self.map {
            s.map.get_or_insert_default().path = path;
        }
        s.drivers = self.drivers.unwrap_or(s.drivers);
        s.fleet = self.fleet.unwrap_or(s.fleet);
        s.patches.extend(self.patch);
    }
}

fn main() {
    match Cli::parse().command {
        Command::Run(args) => run(args),
        Command::Compare(args) => {
            let (report, worse) = compare::compare(&args.a, &args.b, args.json);
            print!("{report}");
            let failed: Vec<_> = (args.fail_if_worse.iter())
                .filter(|v| worse.contains(&v.as_str()))
                .collect();
            if !failed.is_empty() {
                let labels: Vec<_> = failed.iter().map(|v| compare::label(v)).collect();
                eprintln!("B is worse in {}", labels.join(", "));
                std::process::exit(3);
            }
        }
    }
}

/// Runs every seed and prints or writes the result.
fn run(args: RunArgs) {
    let RunArgs {
        scenario,
        seed,
        seeds,
        steps,
        duration,
        dt_ms,
        vehicles,
        map,
        report_stuck,
        metrics,
        out,
        drivers,
        fleet,
        patch,
    } = args;
    let mut scenario = scenario.map_or_else(Scenario::default, |path| read_scenario(&path));
    // Not clap's `requires`: its usage line lists every option given,
    // which made `--steps` look required.
    for (needs_map, option) in [
        (vehicles.is_some_and(|v| v > 0), "--vehicles"),
        (!patch.is_empty(), "--patch"),
    ] {
        if needs_map && map.is_none() && scenario.map.is_none() {
            let mut cmd = Cli::command();
            cmd.build();
            cmd.find_subcommand_mut("run")
                .expect("defined above")
                .error(
                    ErrorKind::MissingRequiredArgument,
                    format!("{option} needs a road network: add --map <file.rhnet>"),
                )
                .exit();
        }
    }
    Overrides {
        seeds: seed.map(|s| Seeds::List(vec![s])).or(seeds),
        dt_ms,
        vehicles,
        map,
        drivers,
        fleet,
        patch,
    }
    .apply(&mut scenario);
    scenario.duration = duration.unwrap_or(scenario.duration);
    // `--steps 0` is allowed, unlike `duration = "0s"`: it checks the
    // scenario and patches and prints the hashes without running.
    if let Some(steps) = steps.filter(|&s| s > 0) {
        let ms = steps.saturating_mul(u64::from(scenario.dt_ms));
        scenario.duration = rusthour_api::format_duration(ms);
    }
    let run = scenario.check().unwrap_or_else(|errors| {
        for e in errors {
            eprintln!("error: {e}");
        }
        std::process::exit(2);
    });
    if steps == Some(0) {
        scenario.duration = rusthour_api::format_duration(0);
    }
    // `--steps` stays exact even where the duration saturated.
    let steps = steps.unwrap_or(run.steps);
    // Opened first, so a bad path fails before the runs, not after.
    let out = out.map(|path| {
        let file = std::fs::File::create(&path)
            .unwrap_or_else(|e| fail(&format!("cannot write {}: {e}", path.display())));
        (path, file)
    });
    let map = prepare(&mut scenario);
    let n = run.seeds.len();
    // shortcut: every run's JSON stays in memory (about 20 MB a seed
    // with --metrics on bensheim-5km); stream runs to the output if
    // --metrics runs go beyond a hundred seeds.
    let mut runs = Vec::with_capacity(n);
    for (i, &seed) in run.seeds.iter().enumerate() {
        let started = Instant::now();
        let mut sim = map.simulation(run.config, seed);
        sim.step(steps);
        runs.push(seed_result(
            &sim,
            seed,
            report_stuck,
            metrics || scenario.metrics,
        ));
        if n > 1 {
            let s = started.elapsed().as_secs_f64();
            eprintln!("seed {seed} done ({}/{n}, {s:.1} s)", i + 1);
        }
    }
    let mut result = if n == 1 {
        runs.pop().expect("one run")
    } else {
        serde_json::json!({ "format": 2, "summary": summary(&runs), "runs": runs })
    };
    // Checked above, so they normalise.
    let drivers = scenario.drivers.normalised().expect("checked");
    let fleet = scenario.fleet.normalised().expect("checked");
    result["drivers"] = serde_json::to_value(drivers).expect("plain data");
    result["fleet"] = serde_json::to_value(fleet).expect("plain data");
    scenario.seeds = Seeds::List(run.seeds);
    result["scenario"] = serde_json::to_value(&scenario)
        .unwrap_or_else(|e| fail(&format!("could not echo the scenario: {e}")));
    result["map_hash"] = map.map_hash.into();
    result["network_hash"] = map.network_hash.into();
    if let Some(cut_off) = map.cut_off {
        result["cut_off"] = cut_off;
    }
    emit(&result, out, metrics || scenario.metrics);
}

/// Prints `result`, or writes it to `out`; on one line if `compact`.
fn emit(result: &serde_json::Value, out: Option<(PathBuf, std::fs::File)>, compact: bool) {
    let json = if compact {
        serde_json::to_string(result)
    } else {
        serde_json::to_string_pretty(result)
    }
    .unwrap_or_else(|err| fail(&format!("could not serialize the result: {err}")));
    match out {
        Some((path, mut file)) => {
            use std::io::Write as _;
            writeln!(file, "{json}")
                .unwrap_or_else(|e| fail(&format!("cannot write {}: {e}", path.display())));
        }
        None => println!("{json}"),
    }
}

/// The values summarised across seeds, each a field of every run.
const HEADLINE: [&str; 5] = [
    "throughput_per_h",
    "removed_per_arrival",
    "mean_travel_time_s",
    "mean_delay_s",
    "vehicle_hours",
];

/// One run's result: its status, the headline values, the state hash and,
/// as asked, the stuck roads and the full metrics.
fn seed_result(sim: &InProcess, seed: u64, report_stuck: bool, metrics: bool) -> serde_json::Value {
    let status = sim.status();
    // The hash is on demand, not part of `Status`; keep it in the output.
    let mut out = serde_json::to_value(status).expect("status is plain data");
    out["seed"] = seed.into();
    // null, not 0, when nothing arrived: a full gridlock must not look healthy.
    out["removed_per_arrival"] = (status.arrived > 0)
        .then(|| f64::from(status.removed_stuck) / f64::from(status.arrived))
        .into();
    if report_stuck {
        let (top, total) = stuck_roads(sim);
        out["stuck_roads"] = top.into();
        out["stuck_roads_total"] = total.into();
    }
    let m = sim.metrics();
    out["throughput_per_h"] = m.network.throughput_per_h.into();
    out["vehicle_hours"] = m.network.vehicle_hours.into();
    out["mean_travel_time_s"] = m.arrived.mean_travel_time_s.into();
    out["mean_delay_s"] = m.arrived.mean_delay_s.into();
    if metrics {
        out["metrics"] = serde_json::to_value(m).expect("plain data");
    }
    out["state_hash"] = sim.state_hash().into();
    out
}

/// The [`HEADLINE`] values' statistics across `runs`; a run where one is
/// null (no arrivals) leaves it out.
fn summary(runs: &[serde_json::Value]) -> serde_json::Value {
    HEADLINE
        .iter()
        .map(|&key| {
            let xs: Vec<f64> = runs.iter().filter_map(|r| r[key].as_f64()).collect();
            (key.to_owned(), stats::Summary::of(&xs).to_json())
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// `1..10` (or `1..=10`), both included, or `1,4,7`.
fn parse_seeds(text: &str) -> Result<Seeds, String> {
    let num = |s: &str| {
        s.trim()
            .parse::<u64>()
            .map_err(|_| format!("“{s}” is not a seed; use e.g. 1..10 or 1,4,7"))
    };
    match text.split_once("..") {
        Some((from, to)) => Ok(Seeds::Range {
            from: num(from)?,
            to: num(to.strip_prefix('=').unwrap_or(to))?,
        }),
        None => text
            .split(',')
            .map(num)
            .collect::<Result<_, _>>()
            .map(Seeds::List),
    }
}

/// The map with the scenario's edits applied, to run any seed on.
struct Prepared {
    network: Option<(Network, Option<Refs>)>,
    /// Hashes of the map before and after its edits.
    map_hash: Option<String>,
    network_hash: Option<String>,
    /// `{ "edits", "roads" }` if closures cut roads off, for `compare`.
    cut_off: Option<serde_json::Value>,
}

impl Prepared {
    fn simulation(&self, config: Config, seed: u64) -> InProcess {
        let Some((network, refs)) = &self.network else {
            return InProcess::new(config, seed);
        };
        let sim = InProcess::with_network(config, seed, network.clone())
            .unwrap_or_else(|err| fail(&format!("invalid map: {err}")));
        match refs {
            Some(refs) => sim.with_refs(refs.clone()),
            None => sim,
        }
    }
}

/// Loads and patches the scenario's map. Fills in the map's area and date
/// where `scenario` left them out, and moves the patch files' edits into
/// its inline edits, so the echo is complete and runs as it is.
fn prepare(scenario: &mut Scenario) -> Prepared {
    let Some(map) = &mut scenario.map else {
        return Prepared {
            network: None,
            map_hash: None,
            network_hash: None,
            cut_off: None,
        };
    };
    let (meta, network) = load(&map.path).unwrap_or_else(|msg| fail(&msg));
    check_map(map, &meta);
    let map_hash = fnv1a(&rusthour_import::rhnet::encode(&meta, &network));
    let inline = Patch {
        map: None,
        edits: scenario.edits.clone(),
    };
    let mut patches: Vec<Patch> = (!inline.edits.is_empty())
        .then_some(inline)
        .into_iter()
        .collect();
    patches.extend(scenario.patches.iter().map(|p| read_patch(p)));
    let (network, refs, cut_off) = patched(network, &meta, &patches);
    let hash = fnv1a(&rusthour_import::rhnet::encode(&meta, &network));
    scenario.edits = patches.into_iter().flat_map(|p| p.edits).collect();
    scenario.patches.clear();
    Prepared {
        network: Some((network, refs)),
        map_hash: Some(format!("{map_hash:016x}")),
        network_hash: Some(format!("{hash:016x}")),
        cut_off,
    }
}

/// Reads a scenario file and makes its paths relative to its directory.
fn read_scenario(path: &Path) -> Scenario {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| fail(&format!("cannot read {}: {e}", path.display())));
    let mut scenario: Scenario = toml::from_str(&text)
        .unwrap_or_else(|e| invalid(&format!("{} is not a usable scenario: {e}", path.display())));
    scenario.resolve_paths(path.parent().unwrap_or(Path::new("")));
    scenario
}

/// Warns if the map is not the one the scenario expects; fills in what it
/// left out, for the echo.
fn check_map(expected: &mut ScenarioMap, loaded: &Metadata) {
    let (area, date) = (&expected.area, &expected.source_date);
    if area.as_ref().is_some_and(|a| *a != loaded.area)
        || date.as_ref().is_some_and(|d| *d != loaded.source_date)
    {
        // Only what the scenario set.
        let wanted: Vec<String> = [area.clone(), date.as_ref().map(|d| format!("of {d}"))]
            .into_iter()
            .flatten()
            .collect();
        eprintln!(
            "warning: the scenario expects map {}, but {} is {} of {}",
            wanted.join(" "),
            expected.path.display(),
            loaded.area,
            loaded.source_date
        );
    }
    expected.area.get_or_insert_with(|| loaded.area.clone());
    expected
        .source_date
        .get_or_insert_with(|| loaded.source_date.clone());
}

/// FNV-1a, stable across builds, unlike `std`'s hasher.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The ten roads with the most stuck removals. Name and OSM way tell roads
/// apart where many have no name or share one.
fn stuck_roads(sim: &impl Simulation) -> (Vec<serde_json::Value>, usize) {
    let mut counts = Vec::new();
    sim.stuck_by_road_into(&mut counts);
    counts.sort_by_key(|&(road, n)| (std::cmp::Reverse(n), road.0));
    let top = counts
        .iter()
        .take(10)
        .map(|&(id, removed)| {
            let road = &sim.network().roads[id.0 as usize];
            serde_json::json!({
                "road": id.0,
                "name": road.name,
                "osm_way": road.osm.map(|o| o.way),
                "roundabout": road.roundabout,
                "removed": removed,
            })
        })
        .collect();
    (top, counts.len())
}

fn load(path: &Path) -> Result<(Metadata, Network), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    rusthour_import::rhnet::decode(&bytes)
        .map_err(|e| format!("{} is not a usable map: {e}", path.display()))
}

/// Reads a patch file: TOML, or JSON if it ends in `.json`.
fn read_patch(path: &Path) -> Patch {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| fail(&format!("cannot read {}: {e}", path.display())));
    let parsed = if path.extension().is_some_and(|e| e == "json") {
        serde_json::from_str(&text).map_err(|e| e.to_string())
    } else {
        toml::from_str(&text).map_err(|e| e.to_string())
    };
    parsed.unwrap_or_else(|e| invalid(&format!("{} is not a usable patch: {e}", path.display())))
}

/// `network` with `patches` applied, its keys, and what closures cut off.
/// Prints warnings; exits with 2, listing every failure, if a target
/// doesn't resolve.
fn patched(
    network: Network,
    meta: &Metadata,
    patches: &[Patch],
) -> (Network, Option<Refs>, Option<serde_json::Value>) {
    if patches.is_empty() {
        return (network, None, None);
    }
    let map = MapRef {
        area: meta.area.clone(),
        source_date: meta.source_date.clone(),
    };
    match rusthour_api::apply(&network, &map, patches) {
        Ok((network, refs, warnings)) => {
            let mut cut_off = None;
            for w in warnings {
                eprintln!("warning: {w}");
                if let PatchWarning::CutOff { edits, count, .. } = w {
                    cut_off = Some(serde_json::json!({ "edits": edits, "roads": count }));
                }
            }
            (network, Some(refs), cut_off)
        }
        Err(errors) => {
            for e in errors {
                eprintln!("error: {e}");
            }
            std::process::exit(2);
        }
    }
}

/// A file can't be read or written, or a result is unusable: exit 1.
fn fail(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1);
}

/// A scenario or patch says something wrong: exit 2, as for options.
fn invalid(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(2);
}
