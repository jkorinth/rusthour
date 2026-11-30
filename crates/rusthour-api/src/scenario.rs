//! The scenario file (M5.5): everything a run needs, in one TOML file;
//! see [`Scenario`].

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use rusthour_core::behavior::profile::Profile;

use crate::{Config, DriverMix, DriverProfile, DriverTuning, Edit, FleetMix, NetworkError, tuning};

/// The scenario format this build reads; a file says it with `format = 1`.
pub const SCENARIO_FORMAT: u32 = 1;

/// Most seeds one scenario may list, so a typo in a range can't ask for
/// billions of runs.
const MAX_SEEDS: u64 = 10_000;

/// A run's settings: map, traffic, length, seeds and edits. In TOML:
///
/// ```toml
/// format = 1
/// vehicles = 5000
/// duration = "2h"
/// seeds = { from = 1, to = 10 }
/// patches = ["roundabout.toml"]
///
/// [map]
/// path = "bensheim-5km.rhnet"
/// area = "bensheim-5km"
/// source_date = "2026-11-10"
///
/// [drivers]
/// normal = 70
/// cautious = 30
///
/// [tuning.cautious]
/// time_headway_s = 2.0
///
/// [[edit]]
/// kind = "speed_limit"
/// id = "slow-b47"
/// road = { way = 198045888, from_node = 15837308, to_node = 1573379680 }
/// kmh = 30
/// ```
///
/// Only `format` is required. Unknown fields are errors; values are checked
/// by [`check`](Self::check), which lists every problem at once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// File format version, [`SCENARIO_FORMAT`].
    pub format: u32,
    /// Vehicles random demand keeps on the network; needs a map.
    #[serde(default)]
    pub vehicles: u32,
    /// Simulated time, e.g. `2h`, `90min`, `1h30min`, `100s` or `500ms`; a
    /// whole number of steps. Default `100s`.
    #[serde(default = "default_duration")]
    pub duration: String,
    /// Step length in milliseconds, 1 to 1000; the driver model is tuned for
    /// the default, 100.
    #[serde(default = "default_dt_ms")]
    pub dt_ms: u32,
    /// The seeds to run; default `[42]`.
    #[serde(default)]
    pub seeds: Seeds,
    /// Patch files ([`Patch`](crate::Patch)), applied in order after the
    /// inline edits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<PathBuf>,
    /// The road network; none runs an empty map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<ScenarioMap>,
    /// The driver mix; names left out get 0.
    #[serde(default)]
    pub drivers: DriverMix,
    /// The fleet mix; names left out get 0.
    #[serde(default)]
    pub fleet: FleetMix,
    /// Per-profile driver parameters that differ from the defaults.
    #[serde(default, skip_serializing_if = "Tunings::is_empty")]
    pub tuning: Tunings,
    /// Whether `rusthour run` adds the run's metrics (ADR-0010) to its
    /// output, as `--metrics` does. Changes nothing in the run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub metrics: bool,
    /// Edits applied to the map before the patch files, as in a patch.
    #[serde(rename = "edit", default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Edit>,
}

fn default_duration() -> String {
    "100s".to_owned()
}

fn default_dt_ms() -> u32 {
    Config::default().dt_ms
}

impl Default for Scenario {
    /// What `rusthour run` ran without options before M5.5: no map, seed
    /// 42, 1,000 steps of 100 ms.
    fn default() -> Self {
        Self {
            format: SCENARIO_FORMAT,
            vehicles: 0,
            duration: default_duration(),
            dt_ms: default_dt_ms(),
            seeds: Seeds::default(),
            patches: Vec::new(),
            map: None,
            drivers: DriverMix::default(),
            fleet: FleetMix::default(),
            tuning: Tunings::default(),
            metrics: false,
            edits: Vec::new(),
        }
    }
}

/// The map of a scenario. `area` and `source_date`, if given, are checked
/// against the `.rhnet` metadata; a mismatch is a warning, as for patches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioMap {
    /// The `.rhnet` file, relative to the scenario file.
    pub path: PathBuf,
    /// Expected area name, e.g. `bensheim-5km`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    /// Expected date of the OSM extract, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_date: Option<String>,
}

/// The seeds of a scenario: `[1, 2, 3]` or `{ from = 1, to = 10 }`
/// (inclusive).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Seeds {
    /// These seeds, in this order.
    List(Vec<u64>),
    /// `from` to `to`, both included.
    Range {
        /// First seed.
        from: u64,
        /// Last seed.
        to: u64,
    },
}

impl Seeds {
    /// The seeds in run order, or every problem with them.
    fn checked(&self) -> Result<Vec<u64>, Vec<String>> {
        match *self {
            Self::List(ref list) => {
                let mut seen = HashSet::new();
                let mut problems: Vec<String> = (list.iter())
                    .filter(|&&s| !seen.insert(s))
                    .map(|s| format!("{s} is listed twice"))
                    .collect();
                if list.is_empty() {
                    problems.push("must list at least one seed".to_owned());
                }
                if problems.is_empty() {
                    Ok(list.clone())
                } else {
                    Err(problems)
                }
            }
            Self::Range { from, to } if from > to => {
                Err(vec![format!("from {from} is above to {to}")])
            }
            Self::Range { from, to } if to - from >= MAX_SEEDS => Err(vec![format!(
                "at most {MAX_SEEDS} seeds, got {}",
                u128::from(to - from) + 1
            )]),
            Self::Range { from, to } => Ok((from..=to).collect()),
        }
    }
}

impl Default for Seeds {
    fn default() -> Self {
        Self::List(vec![42])
    }
}

/// Per-profile parameter overrides, `[tuning.<profile>]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tunings {
    /// Aggressive drivers.
    #[serde(default, skip_serializing_if = "ProfileTuning::is_empty")]
    pub aggressive: ProfileTuning,
    /// Normal drivers.
    #[serde(default, skip_serializing_if = "ProfileTuning::is_empty")]
    pub normal: ProfileTuning,
    /// Cautious drivers.
    #[serde(default, skip_serializing_if = "ProfileTuning::is_empty")]
    pub cautious: ProfileTuning,
    /// Erratic drivers.
    #[serde(default, skip_serializing_if = "ProfileTuning::is_empty")]
    pub erratic: ProfileTuning,
}

impl Tunings {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The [`DriverTuning`] fields a scenario sets; the rest keep the profile's
/// defaults. Ranges as in [`TUNING_FIELDS`](crate::TUNING_FIELDS).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(clippy::struct_field_names)]
pub struct ProfileTuning {
    /// Desired speed as a factor of the limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desired_speed_factor: Option<f64>,
    /// Time headway (s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_headway_s: Option<f64>,
    /// Maximum acceleration (m/s²).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_accel_mps2: Option<f64>,
    /// Comfortable deceleration (m/s²).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comfort_decel_mps2: Option<f64>,
    /// Minimum gap (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_gap_m: Option<f64>,
    /// MOBIL politeness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub politeness: Option<f64>,
}

impl ProfileTuning {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn apply(&self, t: &mut DriverTuning) {
        let fields = [
            (self.desired_speed_factor, &mut t.desired_speed_factor),
            (self.time_headway_s, &mut t.time_headway_s),
            (self.max_accel_mps2, &mut t.max_accel_mps2),
            (self.comfort_decel_mps2, &mut t.comfort_decel_mps2),
            (self.min_gap_m, &mut t.min_gap_m),
            (self.politeness, &mut t.politeness),
        ];
        for (value, field) in fields {
            if let Some(v) = value {
                *field = v;
            }
        }
    }
}

/// What a valid scenario runs.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioRun {
    /// The simulation settings.
    pub config: Config,
    /// Steps per run, the duration over the step length.
    pub steps: u64,
    /// One run per seed, in order.
    pub seeds: Vec<u64>,
}

/// A problem with one field of a scenario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioError {
    /// The field, e.g. `duration` or `tuning.cautious`.
    pub field: String,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

impl std::error::Error for ScenarioError {}

impl Scenario {
    /// Makes the map and patch paths relative to `dir`, the scenario file's
    /// directory; absolute paths stay as they are.
    pub fn resolve_paths(&mut self, dir: &Path) {
        if let Some(map) = &mut self.map {
            map.path = dir.join(&map.path);
        }
        for patch in &mut self.patches {
            *patch = dir.join(&*patch);
        }
    }

    /// The settings to run, after checking every value. Files are not read:
    /// the map and patches are the frontend's to load, and their edits are
    /// checked by [`apply`](crate::apply).
    ///
    /// # Errors
    ///
    /// Every problem found, in field order.
    pub fn check(&self) -> Result<ScenarioRun, Vec<ScenarioError>> {
        let mut errors = Vec::new();
        let mut error = |field: &str, message: String| {
            errors.push(ScenarioError {
                field: field.to_owned(),
                message,
            });
        };
        if self.format != SCENARIO_FORMAT {
            error(
                "format",
                format!(
                    "this build reads format {SCENARIO_FORMAT}, got {}",
                    self.format
                ),
            );
        }
        let needs_map = self.vehicles > 0 || !self.edits.is_empty() || !self.patches.is_empty();
        if needs_map && self.map.is_none() {
            error(
                "map",
                "missing; `vehicles`, `edit` and `patches` need a [map] with a path".to_owned(),
            );
        }
        let dt_ok = (1..=1000).contains(&self.dt_ms);
        let mut steps = 0;
        match parse_duration(&self.duration) {
            Err(message) => error("duration", message),
            Ok(ms) if dt_ok && ms % u64::from(self.dt_ms) != 0 => error(
                "duration",
                format!(
                    "{} is not a whole number of {} ms steps",
                    self.duration, self.dt_ms
                ),
            ),
            Ok(0) => error("duration", "must be longer than 0".to_owned()),
            Ok(ms) if dt_ok => steps = ms / u64::from(self.dt_ms),
            Ok(_) => {}
        }
        if !dt_ok {
            error("dt_ms", format!("must be 1 to 1000, got {}", self.dt_ms));
        }
        let seeds = self.seeds.checked().unwrap_or_else(|problems| {
            for message in problems {
                error("seeds", message);
            }
            Vec::new()
        });
        let mut config = Config {
            dt_ms: self.dt_ms,
            target_vehicles: self.vehicles,
            ..Config::default()
        };
        match self.drivers.weights() {
            Ok(w) => config.profile_mix = w,
            Err(e) => error("drivers", e.to_string()),
        }
        match self.fleet.weights() {
            Ok(w) => config.class_mix = w,
            Err(e) => error("fleet", e.to_string()),
        }
        let t = &self.tuning;
        let tunings = [t.aggressive, t.normal, t.cautious, t.erratic];
        for ((name, tuned), (profile, t)) in DriverMix::NAMES
            .iter()
            .zip(tunings)
            .zip(Profile::ALL.into_iter().zip(&mut config.tuning))
        {
            tuned.apply(t);
            if let Some((parameter, value)) = tuning::out_of_range(t) {
                let bad = NetworkError::BadTuning {
                    profile: DriverProfile::from_core(profile),
                    parameter,
                    value,
                };
                error(&format!("tuning.{name}"), bad.to_string());
            }
        }
        if errors.is_empty() {
            Ok(ScenarioRun {
                config,
                steps,
                seeds,
            })
        } else {
            Err(errors)
        }
    }
}

/// Milliseconds in `text`, a sequence of `<number><unit>` with units `h`,
/// `min` (or `m`), `s` and `ms`, e.g. `1h30min`.
fn parse_duration(text: &str) -> Result<u64, String> {
    let bad = || format!("“{text}” is not a duration; use e.g. “2h”, “90min”, “1h30min” or “100s”");
    let mut rest = text.trim();
    if rest.is_empty() {
        return Err(bad());
    }
    let mut total: u64 = 0;
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let (number, tail) = rest.split_at(digits);
        let unit_len = tail
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(tail.len());
        let (unit, tail) = tail.split_at(unit_len);
        let unit_ms: u64 = match unit.trim() {
            "h" => 3_600_000,
            "min" | "m" => 60_000,
            "s" => 1000,
            "ms" => 1,
            _ => return Err(bad()),
        };
        let n: u64 = number.parse().map_err(|_| bad())?;
        total = n
            .checked_mul(unit_ms)
            .and_then(|ms| total.checked_add(ms))
            .ok_or_else(|| format!("“{text}” is too long"))?;
        rest = tail;
    }
    Ok(total)
}

/// `ms` in the largest unit that divides it, for echoing a duration set by
/// a step count.
#[must_use]
pub fn format_duration(ms: u64) -> String {
    match ms {
        0 => "0s".to_owned(),
        ms if ms % 3_600_000 == 0 => format!("{}h", ms / 3_600_000),
        ms if ms % 60_000 == 0 => format!("{}min", ms / 60_000),
        ms if ms % 1000 == 0 => format!("{}s", ms / 1000),
        ms => format!("{ms}ms"),
    }
}
