//! `rusthour compare A B`: two multi-seed results, metric by metric, road
//! by road and junction by junction (ADR-0010 addendum M5.8).

use std::collections::{BTreeSet, HashMap};
use std::fmt::{self, Write as _};
use std::hash::Hash;
use std::path::Path;

use rusthour_api::{Edit, EndControl, Metrics, NodeRef, RoadRef};
use serde::Serialize;
use serde_json::{Value, json};

use crate::fail;
use crate::stats::{Diff, Summary, effect_label, hedges_g};

/// The headline values compared. Not vehicle-hours: with a fixed fleet
/// they are about vehicles × duration whatever the network does
/// (ADR-0010 addendum M5.13).
pub const COMPARED: [&str; 4] = [
    "throughput_per_h",
    "removed_per_arrival",
    "mean_travel_time_s",
    "mean_delay_s",
];

/// How the [`COMPARED`] values read, in the same order: label, unit, the
/// factor to that unit, decimals, and whether more is better.
const SPEC: [(&str, &str, f64, usize, bool); 4] = [
    ("throughput", "veh/h", 1.0, 0, true),
    ("stuck removals", "per 1000 arrivals", 1000.0, 1, false),
    ("mean travel time", "s", 1.0, 1, false),
    ("mean delay", "s", 1.0, 1, false),
];

/// The label of headline value `key`.
pub fn label(key: &str) -> &'static str {
    COMPARED
        .iter()
        .position(|&k| k == key)
        .map_or("?", |i| SPEC[i].0)
}

/// Items listed per ranking in the text report.
const TOP: usize = 10;

/// A road or junction: its stable key, or its id where it has none.
type Key<T> = Result<T, u32>;

fn key_json<T: Serialize>(key: &Key<T>) -> Value {
    match key {
        Ok(k) => serde_json::to_value(k).expect("plain data"),
        Err(id) => json!({ "id": id }),
    }
}

fn key_text<T: fmt::Display>(key: &Key<T>, what: &str) -> String {
    match key {
        Ok(k) => k.to_string(),
        Err(id) => format!("{what} id {id}"),
    }
}

/// One side of the comparison: its runs, sorted by seed.
struct Side {
    result: Value,
    runs: Vec<Value>,
    seeds: Vec<u64>,
    /// Each run's metrics; empty unless every run has them.
    metrics: Vec<Metrics>,
}

impl Side {
    fn read(path: &Path) -> Self {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|e| fail(&format!("cannot read {}: {e}", path.display())));
        let result: Value = serde_json::from_str(&text)
            .unwrap_or_else(|e| fail(&format!("{} is not JSON: {e}", path.display())));
        if result["format"] != 2 {
            fail(&format!(
                "{} is not a multi-seed result (`\"format\": 2`); run several seeds",
                path.display()
            ));
        }
        let mut runs = result["runs"].as_array().cloned().unwrap_or_default();
        runs.sort_by_key(|r| r["seed"].as_u64());
        let seeds = runs.iter().filter_map(|r| r["seed"].as_u64()).collect();
        let metrics = runs
            .iter()
            .map(|r| serde_json::from_value(r.get("metrics")?.clone()).ok())
            .collect::<Option<Vec<Metrics>>>()
            .unwrap_or_default();
        Self {
            result,
            runs,
            seeds,
            metrics,
        }
    }

    fn values(&self, key: &str) -> Vec<Option<f64>> {
        self.runs.iter().map(|r| r[key].as_f64()).collect()
    }

    fn edits(&self) -> Vec<Edit> {
        serde_json::from_value(self.result["scenario"]["edit"].clone()).unwrap_or_default()
    }
}

/// A and B's values of one quantity, and their difference.
struct Cmp {
    a: Summary,
    b: Summary,
    diff: Option<Diff>,
    g: Option<f64>,
}

impl Cmp {
    /// Paired by index (runs sorted by seed) where `paired`, dropping pairs
    /// with a missing value; else Welch's test on what each side has.
    fn new(a: &[Option<f64>], b: &[Option<f64>], paired: bool) -> Self {
        let all = |v: &[Option<f64>]| v.iter().flatten().copied().collect::<Vec<_>>();
        let (xa, xb) = (all(a), all(b));
        let diff = if paired {
            let (pa, pb): (Vec<f64>, Vec<f64>) =
                a.iter().zip(b).filter_map(|(x, y)| x.zip(*y)).unzip();
            Diff::paired(&pa, &pb)
        } else {
            Diff::welch(&xa, &xb)
        };
        Self {
            a: Summary::of(&xa),
            b: Summary::of(&xb),
            diff,
            g: hedges_g(&xa, &xb),
        }
    }

    fn significant(&self) -> bool {
        self.diff.is_some_and(|d| d.significant())
    }

    fn change(&self) -> f64 {
        self.diff.map_or(0.0, |d| d.mean.abs())
    }

    fn to_json(&self) -> Value {
        json!({
            "a": self.a.to_json(),
            "b": self.b.to_json(),
            "diff": self.diff.map(|d| json!({ "mean": d.mean, "ci95": d.ci95 })),
            "hedges_g": self.g,
            "effect": self.g.map(effect_label),
            "significant": self.significant(),
        })
    }
}

/// `x` to `dp` decimals, with a `+` if `sign` and it is positive; a value
/// that rounds to zero prints as `0`, never `-0` or `+0`.
fn num(x: f64, dp: usize, sign: bool) -> String {
    let s = format!("{x:.dp$}");
    let digits = s.trim_start_matches('-');
    if digits.bytes().all(|b| b == b'0' || b == b'.') {
        digits.to_owned()
    } else if sign && x > 0.0 {
        format!("+{s}")
    } else {
        s
    }
}

/// `mean ± half the CI`, or the mean alone.
fn mean_ci(s: &Summary, scale: f64, dp: usize) -> String {
    match (s.mean, s.ci95) {
        (Some(m), Some([lo, hi])) => format!(
            "{} ± {}",
            num(m * scale, dp, false),
            num((hi - lo) / 2.0 * scale, dp, false)
        ),
        (Some(m), None) => num(m * scale, dp, false),
        _ => "–".to_owned(),
    }
}

fn diff_ci(d: Option<Diff>, scale: f64, dp: usize) -> String {
    d.map_or_else(
        || "–".to_owned(),
        |d| {
            let [lo, hi] = d.ci95.map(|x| num(x * scale, dp, false));
            format!("{} ({lo} to {hi})", num(d.mean * scale, dp, true))
        },
    )
}

/// The plain-language verdict on one headline value.
fn verdict(c: &Cmp, i: usize) -> (String, Option<&'static str>) {
    let (label, unit, scale, dp, more_is_better) = SPEC[i];
    let Some(d) = c.diff else {
        return (format!("Too few seeds to compare {label}."), None);
    };
    let [lo, hi] = d.ci95.map(|x| x * scale);
    if !d.significant() {
        let (lo, hi) = (num(lo, dp, false), num(hi, dp, false));
        return (
            format!("No significant difference in {label} (95% CI {lo} to {hi} {unit})."),
            None,
        );
    }
    let up = d.mean > 0.0;
    let (verb, by, lo, hi) = if up {
        ("increases", d.mean * scale, lo, hi)
    } else {
        ("reduces", -d.mean * scale, -hi, -lo)
    };
    let better = if up == more_is_better { "b" } else { "a" };
    let effect =
        c.g.map_or(String::new(), |g| format!(", {} effect", effect_label(g)));
    let word = if better == "b" { "better" } else { "worse" };
    let [by, lo, hi] = [by, lo, hi].map(|x| num(x, dp, false));
    (
        format!("B {verb} {label} by {by} {unit} (95% CI {lo} to {hi} {unit}){effect}: {word}."),
        Some(better),
    )
}

/// Per run, a value per item; items missing in a run count 0.
fn per_item<K: Hash + Eq + Ord + Clone>(
    runs: &[HashMap<K, f64>],
) -> (BTreeSet<K>, impl Fn(&K) -> Vec<Option<f64>> + '_) {
    let keys = runs.iter().flat_map(HashMap::keys).cloned().collect();
    (keys, move |k: &K| {
        runs.iter()
            .map(|r| Some(r.get(k).copied().unwrap_or(0.0)))
            .collect()
    })
}

/// Roads or junctions of A and B, matched by key.
struct Items<K> {
    /// In both, ranked by the change of their value.
    changed: Vec<(K, Cmp)>,
    /// Only in A, and only in B, ranked by their mean value.
    only: [Vec<(K, f64)>; 2],
}

/// `f` of each run's metrics.
fn per_run<K>(s: &Side, f: fn(&Metrics) -> HashMap<K, f64>) -> Vec<HashMap<K, f64>> {
    s.metrics.iter().map(f).collect()
}

/// Items of A and B by key.
fn items<K: Hash + Eq + Ord + Clone>(
    a: &[HashMap<K, f64>],
    b: &[HashMap<K, f64>],
    paired: bool,
) -> Items<K> {
    let ((ka, va), (kb, vb)) = (per_item(a), per_item(b));
    let mut both: Vec<(K, Cmp)> = ka
        .intersection(&kb)
        .map(|k| (k.clone(), Cmp::new(&va(k), &vb(k), paired)))
        .collect();
    both.sort_by(|x, y| y.1.change().total_cmp(&x.1.change()));
    let only = |keys: &BTreeSet<K>, other: &BTreeSet<K>, v: &dyn Fn(&K) -> Vec<Option<f64>>| {
        let mut list: Vec<(K, f64)> = keys
            .difference(other)
            .map(|k| {
                (
                    k.clone(),
                    Summary::of(&v(k).into_iter().flatten().collect::<Vec<_>>())
                        .mean
                        .unwrap_or(0.0),
                )
            })
            .collect();
        list.sort_by(|x, y| y.1.total_cmp(&x.1));
        list
    };
    Items {
        changed: both,
        only: [only(&ka, &kb, &va), only(&kb, &ka, &vb)],
    }
}

fn road_flows(m: &Metrics) -> HashMap<Key<RoadRef>, f64> {
    m.roads
        .iter()
        .map(|r| (r.key.clone().ok_or(r.road.0), r.flow_per_h))
        .collect()
}

/// Approach delay at each junction (veh·h): passages × mean delay, summed
/// over its movements.
fn junction_delays(m: &Metrics) -> HashMap<Key<NodeRef>, f64> {
    let mut out = HashMap::new();
    for mv in &m.movements {
        let key = mv.junction_key.clone().ok_or(mv.junction.0);
        *out.entry(key).or_default() += f64::from(mv.passages) * mv.mean_delay_s / 3600.0;
    }
    out
}

/// The junction an edit changed, and the junctions it created.
struct Edited {
    id: String,
    target: NodeRef,
}

impl Edited {
    fn of(edit: &Edit) -> Option<Self> {
        match edit {
            Edit::JunctionControl { id, junction, .. } | Edit::Roundabout { id, junction, .. } => {
                Some(Self {
                    id: id.clone(),
                    target: junction.clone(),
                })
            }
            _ => None,
        }
    }

    fn has(&self, key: Option<&NodeRef>) -> bool {
        matches!(key, Some(k) if *k == self.target
            || matches!(k, NodeRef::Created { edit, .. } if *edit == self.id))
    }

    fn created_road(&self, key: Option<&RoadRef>) -> bool {
        matches!(key, Some(RoadRef::Created { edit, .. }) if *edit == self.id)
    }

    /// Vehicles that entered the junction from outside it, and their
    /// approach delay there in total (veh·h), including the time on roads
    /// the edit created (a roundabout's ring).
    fn totals(&self, m: &Metrics) -> (f64, f64) {
        let mut vehicles = 0.0;
        let mut delay_h = 0.0;
        for mv in m
            .movements
            .iter()
            .filter(|mv| self.has(mv.junction_key.as_ref()))
        {
            let n = f64::from(mv.passages);
            if !self.created_road(mv.from_key.as_ref()) {
                vehicles += n;
            }
            delay_h += n * mv.mean_delay_s / 3600.0;
        }
        (vehicles, delay_h)
    }
}

/// Road names by key, from the map A ran on if it can still be read and
/// is unchanged (`map_hash`).
fn road_names(a: &Side) -> HashMap<RoadRef, String> {
    let Some(path) = a.result["scenario"]["map"]["path"].as_str() else {
        return HashMap::new();
    };
    let Ok((meta, network)) = crate::load(Path::new(path)) else {
        return HashMap::new();
    };
    let hash = crate::fnv1a(&rusthour_import::rhnet::encode(&meta, &network));
    if a.result["map_hash"] != format!("{hash:016x}") {
        return HashMap::new();
    }
    network
        .roads
        .into_iter()
        .filter_map(|r| Some((RoadRef::Osm(r.osm?), r.name?)))
        .collect()
}

/// What makes A and B less comparable than they should be.
fn warnings(sa: &Side, sb: &Side, paired: bool) -> Vec<String> {
    let mut warnings = Vec::new();
    if sa.result["map_hash"] != sb.result["map_hash"] {
        warnings.push("A and B ran on different maps (`map_hash`)".to_owned());
    }
    if !paired {
        warnings.push(
            "A and B ran different seeds; comparing by Welch's t test, not paired".to_owned(),
        );
    }
    let (na, nb) = (sa.seeds.len(), sb.seeds.len());
    if na.min(nb) < 5 {
        warnings.push(format!(
            "only {na} seeds in A and {nb} in B; with fewer than 5 the intervals are wide and \
             effect sizes unreliable"
        ));
    }
    for field in ["duration", "dt_ms", "vehicles"] {
        let (x, y) = (&sa.result["scenario"][field], &sb.result["scenario"][field]);
        if x != y {
            warnings.push(format!("A and B differ in `{field}`: {x} and {y}"));
        }
    }
    for (side, s) in [("A", sa), ("B", sb)] {
        let cut = &s.result["cut_off"];
        if let Some(roads) = cut["roads"].as_u64() {
            let edits: Vec<String> = (cut["edits"].as_array().into_iter().flatten())
                .filter_map(|e| Some(format!("`{}`", e.as_str()?)))
                .collect();
            warnings.push(format!(
                "{side} cuts off {roads} roads from the rest of the map ({}): no trips start, \
                 end or pass there in {side}, so throughput, travel time and delay compare \
                 different trips",
                edits.join(", ")
            ));
        }
    }
    warnings
}

/// Compares the results at `a` and `b`. Returns the report (text, or JSON
/// if `as_json`) and the headline values where B is significantly worse.
pub fn compare(a: &Path, b: &Path, as_json: bool) -> (String, Vec<&'static str>) {
    let (sa, sb) = (Side::read(a), Side::read(b));
    let paired = sa.seeds == sb.seeds;
    let warnings = warnings(&sa, &sb, paired);
    for w in &warnings {
        eprintln!("warning: {w}");
    }

    let headline: Vec<Cmp> = COMPARED
        .iter()
        .map(|k| Cmp::new(&sa.values(k), &sb.values(k), paired))
        .collect();
    let verdicts: Vec<_> = (0..COMPARED.len())
        .map(|i| verdict(&headline[i], i))
        .collect();
    let worse = (0..COMPARED.len())
        .filter(|&i| verdicts[i].1 == Some("a"))
        .map(|i| COMPARED[i])
        .collect();

    let detail = !sa.metrics.is_empty() && !sb.metrics.is_empty();
    let mut edited: Vec<Edited> = Vec::new();
    for e in sa.edits().iter().chain(&sb.edits()).filter_map(Edited::of) {
        if !edited.iter().any(|x| x.id == e.id) {
            edited.push(e);
        }
    }
    let edited: Vec<(Edited, [Cmp; 3])> = if detail {
        edited
            .into_iter()
            .map(|e| {
                let totals = |s: &Side| s.metrics.iter().map(|m| e.totals(m)).collect::<Vec<_>>();
                let (ta, tb) = (totals(&sa), totals(&sb));
                let col = |t: &[(f64, f64)], f: fn(&(f64, f64)) -> Option<f64>| {
                    t.iter().map(f).collect::<Vec<_>>()
                };
                let cmp = |f: fn(&(f64, f64)) -> Option<f64>| {
                    Cmp::new(&col(&ta, f), &col(&tb, f), paired)
                };
                let c = [
                    cmp(|t| Some(t.0)),
                    cmp(|t| (t.0 > 0.0).then(|| t.1 * 3600.0 / t.0)),
                    cmp(|t| Some(t.1)),
                ];
                (e, c)
            })
            .collect()
    } else {
        Vec::new()
    };
    let roads = items(&per_run(&sa, road_flows), &per_run(&sb, road_flows), paired);
    let junctions = items(
        &per_run(&sa, junction_delays),
        &per_run(&sb, junction_delays),
        paired,
    );
    let names = road_names(&sa);

    let report = Report {
        a,
        b,
        sa: &sa,
        sb: &sb,
        paired,
        warnings: &warnings,
        headline: &headline,
        verdicts: &verdicts,
        detail,
        edited: &edited,
        roads: &roads,
        junctions: &junctions,
        names: &names,
        junction_names: junction_names(&sa, &sb, &names),
    };
    let out = if as_json {
        report.json()
    } else {
        report.text()
    };
    (out, worse)
}

/// Each junction's name: the names of the roads into it, from either run.
fn junction_names(
    sa: &Side,
    sb: &Side,
    names: &HashMap<RoadRef, String>,
) -> HashMap<Key<NodeRef>, String> {
    let mut sets: HashMap<Key<NodeRef>, BTreeSet<&str>> = HashMap::new();
    for mv in sa
        .metrics
        .iter()
        .chain(&sb.metrics)
        .flat_map(|m| &m.movements)
    {
        if let Some(name) = mv.from_key.as_ref().and_then(|k| names.get(k)) {
            let key = mv.junction_key.clone().ok_or(mv.junction.0);
            sets.entry(key).or_default().insert(name);
        }
    }
    sets.into_iter()
        .map(|(k, s)| (k, s.into_iter().collect::<Vec<_>>().join(" / ")))
        .collect()
}

struct Report<'a> {
    a: &'a Path,
    b: &'a Path,
    sa: &'a Side,
    sb: &'a Side,
    paired: bool,
    warnings: &'a [String],
    headline: &'a [Cmp],
    verdicts: &'a [(String, Option<&'static str>)],
    detail: bool,
    edited: &'a [(Edited, [Cmp; 3])],
    roads: &'a Items<Key<RoadRef>>,
    junctions: &'a Items<Key<NodeRef>>,
    names: &'a HashMap<RoadRef, String>,
    junction_names: HashMap<Key<NodeRef>, String>,
}

impl Report<'_> {
    fn road(&self, k: &Key<RoadRef>) -> String {
        let name = k.as_ref().ok().and_then(|k| self.names.get(k));
        let key = key_text(k, "road");
        name.map_or(key.clone(), |n| format!("{key} ({n})"))
    }

    fn junction(&self, k: &Key<NodeRef>) -> String {
        let key = key_text(k, "junction");
        self.junction_names
            .get(k)
            .map_or(key.clone(), |n| format!("{key} ({n})"))
    }

    /// What `edit` does, naming its road or junction.
    fn describe(&self, edit: &Edit) -> String {
        let road = |k: &RoadRef| format!("road {}", self.road(&Ok(k.clone())));
        let junction = |k: &NodeRef| format!("junction {}", self.junction(&Ok(k.clone())));
        let control = |c: &EndControl| {
            let c = serde_json::to_value(c).expect("plain data");
            c.as_str().unwrap_or("?").replace('_', " ")
        };
        match edit {
            Edit::JunctionControl {
                junction: j,
                control: c,
                ..
            } => format!("{} at {}", control(c), junction(j)),
            Edit::ArmControl {
                road: r,
                control: c,
                ..
            } => format!("{} at the end of {}", control(c), road(r)),
            Edit::Lanes { road: r, lanes, .. } => format!("{lanes} lanes on {}", road(r)),
            Edit::TurnLanes {
                road: r,
                turn_lanes,
                ..
            } => format!("turn lanes `{turn_lanes}` on {}", road(r)),
            Edit::SpeedLimit { road: r, kmh, .. } => {
                format!("speed limit {kmh} km/h on {}", road(r))
            }
            Edit::Close { road: r, .. } => format!("closes {}", road(r)),
            Edit::Reopen { road: r, .. } => format!("reopens {}", road(r)),
            Edit::Roundabout { junction: j, .. } => format!("roundabout at {}", junction(j)),
            _ => "another edit".to_owned(),
        }
    }

    fn json(&self) -> String {
        let metrics: serde_json::Map<String, Value> = (COMPARED.iter().enumerate())
            .map(|(i, &k)| {
                let mut v = self.headline[i].to_json();
                v["verdict"] = self.verdicts[i].0.clone().into();
                v["better"] = self.verdicts[i].1.into();
                (k.to_owned(), v)
            })
            .collect();
        let out = json!({
            "a": self.a, "b": self.b,
            "seeds": { "a": self.sa.seeds, "b": self.sb.seeds },
            "method": if self.paired { "paired" } else { "welch" },
            "warnings": self.warnings,
            "edits": { "a": self.sa.edits(), "b": self.sb.edits() },
            "metrics": metrics,
            "edited_junctions": self.edited.iter().map(|(e, [v, per, total])| json!({
                "edit": e.id, "junction": e.target,
                "vehicles": v.to_json(), "delay_per_vehicle_s": per.to_json(), "delay_veh_h": total.to_json(),
            })).collect::<Vec<_>>(),
            "roads": items_json(self.roads, "flow_per_h", |k| {
                k.as_ref().ok().and_then(|k| self.names.get(k)).cloned()
            }),
            "junctions": items_json(self.junctions, "delay_veh_h", |k| {
                self.junction_names.get(k).cloned()
            }),
        });
        serde_json::to_string_pretty(&out).expect("plain data")
    }

    fn text(&self) -> String {
        let mut t = String::new();
        let n = |s: &Side| s.seeds.len();
        let _ = writeln!(t, "A: {} ({} seeds)", self.a.display(), n(self.sa));
        let _ = writeln!(t, "B: {} ({} seeds)", self.b.display(), n(self.sb));
        let duration = |s: &Side| {
            s.result["scenario"]["duration"]
                .as_str()
                .unwrap_or("?")
                .to_owned()
        };
        let (da, db) = (duration(self.sa), duration(self.sb));
        let duration = if da == db {
            format!("{da} each")
        } else {
            format!("A {da}, B {db}")
        };
        let method = if self.paired {
            "paired by seed"
        } else {
            "Welch's t test (different seeds)"
        };
        let _ = writeln!(
            t,
            "{duration}; {method}. Values are means ± half their 95% confidence \
             interval; g is Hedges' g.\n"
        );
        for (side, s) in [("A", self.sa), ("B", self.sb)] {
            let edits = s.edits();
            if edits.is_empty() {
                let _ = writeln!(t, "Edits in {side}: none");
            } else {
                let _ = writeln!(t, "Edits in {side}:");
                for e in &edits {
                    let _ = writeln!(t, "  {}: {}", e.id(), self.describe(e));
                }
            }
        }
        t.push('\n');
        let _ = writeln!(
            t,
            "{:<34} {:>16} {:>16} {:>26} {:>6}",
            "", "A", "B", "B − A (95% CI)", "g"
        );
        for (i, c) in self.headline.iter().enumerate() {
            let (label, unit, scale, dp, _) = SPEC[i];
            let g = c.g.map_or("n/a".to_owned(), |g| format!("{g:+.2}"));
            let _ = writeln!(
                t,
                "{:<34} {:>16} {:>16} {:>26} {g:>6}",
                format!("{label} ({unit})"),
                mean_ci(&c.a, scale, dp),
                mean_ci(&c.b, scale, dp),
                diff_ci(c.diff, scale, dp)
            );
        }
        t.push('\n');
        for (v, _) in self.verdicts {
            let _ = writeln!(t, "- {v}");
        }
        if !self.detail {
            t.push_str("\nRun both with --metrics for the road and junction comparison.\n");
            return t;
        }
        for (e, [v, per, total]) in self.edited {
            let _ = writeln!(
                t,
                "\nEdited junction {}: {} and the junctions it created",
                e.id,
                self.junction(&Ok(e.target.clone()))
            );
            for (label, c, dp) in [
                ("vehicles entering", v, 0),
                ("approach delay per vehicle (s)", per, 1),
                ("approach delay in total (veh·h)", total, 1),
            ] {
                let _ = writeln!(
                    t,
                    "  {label:<32} {:>16} {:>16} {:>26}",
                    mean_ci(&c.a, 1.0, dp),
                    mean_ci(&c.b, 1.0, dp),
                    diff_ci(c.diff, 1.0, dp)
                );
            }
        }
        items_text(
            &mut t,
            self.roads,
            "Roads with the largest change in flow (veh/h)",
            0,
            |k| self.road(k),
        );
        items_text(
            &mut t,
            self.junctions,
            "Junctions with the largest change in approach delay (veh·h)",
            1,
            |k| self.junction(k),
        );
        t
    }
}

/// `items` as JSON: the [`TOP`] changes, then every item only in A or B,
/// with their `value` and, where known, their name.
fn items_json<K: Serialize>(
    items: &Items<Key<K>>,
    value: &str,
    name: impl Fn(&Key<K>) -> Option<String>,
) -> Value {
    let only = |list: &[(Key<K>, f64)]| -> Vec<Value> {
        list.iter()
            .map(|(k, v)| json!({ "key": key_json(k), "name": name(k), value: v }))
            .collect()
    };
    json!({
        "changed": items.changed.iter().take(TOP).map(|(k, c)| {
            json!({ "key": key_json(k), "name": name(k), value: c.to_json() })
        }).collect::<Vec<_>>(),
        "only_in_a": only(&items.only[0]),
        "only_in_b": only(&items.only[1]),
    })
}

/// `items` as text: the [`TOP`] changes under `title`, then the first of
/// those only in A or B.
fn items_text<K>(
    t: &mut String,
    items: &Items<K>,
    title: &str,
    dp: usize,
    name: impl Fn(&K) -> String,
) {
    let _ = writeln!(t, "\n{title}, A → B:");
    for (k, c) in items.changed.iter().take(TOP) {
        let _ = writeln!(
            t,
            "  {:>7} → {:<7} {:>22}  {}",
            mean_ci(&Summary { ci95: None, ..c.a }, 1.0, dp),
            mean_ci(&Summary { ci95: None, ..c.b }, 1.0, dp),
            diff_ci(c.diff, 1.0, dp),
            name(k)
        );
    }
    for (side, list) in ["A", "B"].iter().zip(&items.only) {
        let _ = writeln!(
            t,
            "Only in {side} ({}; created or removed by an edit, or without traffic in the \
             other):",
            list.len()
        );
        for (k, v) in list.iter().take(TOP) {
            let _ = writeln!(t, "  {:>7}  {}", num(*v, dp, false), name(k));
        }
    }
}
