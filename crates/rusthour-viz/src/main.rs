//! Rust Hour interactive viewer, native and in the browser (ADR-0003).

mod camera;
mod colors;
mod demo;
mod edit_ui;
mod edits;
mod frame_stats;
mod inspect;
mod labels;
#[cfg_attr(
    not(target_arch = "wasm32"),
    allow(dead_code, reason = "used by the browser's loader, tested natively")
)]
mod manifest;
mod map;
mod marks;
mod traffic;
#[cfg(target_arch = "wasm32")]
mod web;
mod world;

use std::sync::{Arc, Mutex};

use eframe::egui::{self, Align2, Key};

use frame_stats::FrameTimes;
use map::MapSource;
use rusthour_api::Target;
use traffic::Traffic;
use world::World;

/// Which build this is, e.g. "v0.4.0 · dev · 1a2b3c4", for bug reports:
/// the Pages workflows set `RUSTHOUR_BUILD=release` for releases, GitHub
/// Actions sets `GITHUB_SHA`, and `build.rs` the commit of a local checkout.
fn build_label(version: &str, kind: Option<&str>, sha: Option<&str>) -> String {
    let kind = kind.filter(|&k| k == "release").unwrap_or("dev");
    let sha = sha.map_or("unknown", |s| s.get(..7).unwrap_or(s));
    format!("v{version} · {kind} · {sha}")
}

/// [`build_label`] of this build.
fn this_build() -> String {
    build_label(
        env!("CARGO_PKG_VERSION"),
        option_env!("RUSTHOUR_BUILD"),
        option_env!("GITHUB_SHA").or(option_env!("RUSTHOUR_GIT_COMMIT")),
    )
}

/// What a loader hands to the app.
pub enum Loaded {
    /// `.rhnet` bytes.
    Map(Vec<u8>),
    /// Show the demo network, with a note for the user saying why, if any.
    Demo(Option<String>),
    /// Loading failed; the message is for the user.
    Failed(String),
}

/// Download state, shared between the browser's fetch and the app.
#[derive(Default)]
pub struct Progress {
    /// Area being downloaded, once known.
    pub area: String,
    /// Bytes received so far.
    pub received: u64,
    /// Expected size, `0` if unknown.
    pub total: u64,
    /// Areas on this site the user can switch to, from `maps/manifest.json`.
    pub maps: Vec<String>,
    /// Set when the loader is done.
    pub result: Option<Loaded>,
    /// Patch files to apply once the map is shown (`?patch=`).
    pub patches: Vec<PatchFile>,
    /// "Preparing map…" has been shown: decoding blocks the (browser's only)
    /// thread, so the text goes up one frame before it starts.
    pub preparing: bool,
}

/// A patch file's name and text, or why it couldn't be read.
pub type PatchFile = (String, Result<String, String>);

/// ADR-0003 §5: Loading → Ready | Failed.
enum State {
    #[cfg_attr(
        not(target_arch = "wasm32"),
        allow(dead_code, reason = "only the browser loads asynchronously")
    )]
    Loading(Arc<Mutex<Progress>>),
    Ready(Box<Viewer>),
    Failed(String),
}

impl State {
    fn from_loaded(loaded: Loaded) -> Self {
        let viewer = match loaded {
            Loaded::Map(bytes) => map::from_rhnet(&bytes).and_then(|m| Viewer::new(m, None)),
            Loaded::Demo(note) => Viewer::new(demo::map(), note),
            Loaded::Failed(message) => Err(message),
        };
        match viewer {
            Ok(v) => Self::Ready(Box::new(v)),
            Err(message) => Self::Failed(message),
        }
    }

    /// Takes the loader's result, keeping the map list for the selector.
    fn finish(p: &mut Progress) -> Self {
        let mut state = Self::from_loaded(p.result.take().unwrap_or(Loaded::Demo(None)));
        if let Self::Ready(v) = &mut state {
            v.maps = std::mem::take(&mut p.maps);
            v.load_patches(&std::mem::take(&mut p.patches));
        }
        state
    }
}

/// A loaded map, its traffic and its view.
struct Viewer {
    world: World,
    traffic: Traffic,
    /// The population field's value, applied once editing ends.
    vehicles_edit: u32,
    attribution: String,
    attribution_url: Option<&'static str>,
    source_date: Option<String>,
    /// Why the demo network is shown, until dismissed.
    note: Option<String>,
    /// For the debug overlay: area name, nodes, roads.
    stats: (String, usize, usize),
    /// Areas the map selector offers; empty hides it.
    maps: Vec<String>,
    inspect: inspect::Inspector,
    /// The network edits, applied to the map as loaded.
    edits: edits::Edits,
    draft: edit_ui::Draft,
    /// Where the last save went, or why it failed.
    saved: Option<String>,
    /// Native: where "Save patch" writes, next to the map.
    #[cfg(not(target_arch = "wasm32"))]
    patch_dir: std::path::PathBuf,
    /// Web: the patch file the user picked, once read.
    #[cfg(target_arch = "wasm32")]
    picked: Arc<Mutex<Option<PatchFile>>>,
}

impl Viewer {
    fn new(map: MapSource, note: Option<String>) -> Result<Self, String> {
        let made_on = rusthour_api::MapRef {
            area: map.name.clone(),
            // As the importer writes it, so the CLI sees the same map.
            source_date: map
                .source_date
                .clone()
                .unwrap_or_else(|| "unknown".to_owned()),
        };
        let edits = edits::Edits::new(map.network.clone(), made_on);
        let traffic = Traffic::new(map.network)
            .map_err(|e| format!("The map “{}” is not a valid network: {e}.", map.name))?;
        let net = traffic.network();
        Ok(Self {
            stats: (map.name, net.nodes.len(), net.roads.len()),
            world: World::new(net),
            vehicles_edit: traffic.target_vehicles(),
            traffic,
            attribution: map.attribution,
            attribution_url: map.attribution_url,
            source_date: map.source_date,
            note,
            maps: Vec::new(),
            inspect: inspect::Inspector::default(),
            edits,
            draft: edit_ui::Draft::default(),
            saved: None,
            #[cfg(not(target_arch = "wasm32"))]
            patch_dir: std::path::PathBuf::from("."),
            #[cfg(target_arch = "wasm32")]
            picked: Arc::default(),
        })
    }

    /// Restarts on the map with the edit list applied, as `patches` (the
    /// list as loaded) or as one patch; if it fails, keeps running and lists
    /// the errors.
    fn rerun(&mut self, patches: Option<&[rusthour_api::Patch]>) {
        // The list changed since a save.
        self.saved = None;
        let patches = patches.map_or_else(|| vec![self.edits.patch()], <[_]>::to_vec);
        let (network, refs, warnings) = match self.edits.apply(&patches) {
            Ok(applied) => applied,
            Err(errors) => {
                self.edits.errors = errors;
                return;
            }
        };
        // The selection by key, to find it again on the new network.
        let old = &self.edits.refs;
        let key = match self.inspect.selected {
            Some(inspect::Selection::Road(r)) => old.road_ref(r).cloned().map(Target::Road),
            Some(inspect::Selection::Junction(n)) => old.node_ref(n).cloned().map(Target::Node),
            _ => None,
        };
        if let Err(e) = self.traffic.restart_on(network) {
            self.edits.errors = vec![rusthour_api::PatchError::Map(e)];
            return;
        }
        self.edits.ran(self.traffic.network(), refs, &warnings);
        let net = self.traffic.network();
        self.stats = (
            std::mem::take(&mut self.stats.0),
            net.nodes.len(),
            net.roads.len(),
        );
        self.world.rebuild(net);
        self.world.edited = self.edits.marked.clone();
        let new = &self.edits.refs;
        let selected = match key {
            Some(Target::Road(k)) => new.road(&k).ok().map(inspect::Selection::Road),
            Some(Target::Node(k)) => new.node(&k).ok().map(inspect::Selection::Junction),
            _ => None,
        };
        self.inspect.carry_over(selected, self.traffic.epoch);
    }

    /// Replaces the edit list with `files`' edits, in order, and turns on
    /// edit mode to show them; a file that can't be read loads nothing.
    fn load_patches(&mut self, files: &[PatchFile]) {
        if files.is_empty() {
            return;
        }
        let mut patches = Vec::new();
        for (name, text) in files {
            let json = std::path::Path::new(name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"));
            match text
                .as_deref()
                .map_err(Clone::clone)
                .and_then(|t| edits::parse(t, json))
            {
                Ok(p) => patches.push(p),
                Err(e) => {
                    self.note = Some(format!(
                        "{name} is not a usable patch, so no edits were loaded: {e}"
                    ));
                    return;
                }
            }
        }
        self.edits.keep_for_undo();
        self.edits.list = patches.iter().flat_map(|p| p.edits.clone()).collect();
        self.inspect.editing = true;
        // As loaded, so a patch made on another map says so.
        self.rerun(Some(&patches));
    }

    /// In edit mode, the edit list `below` the controls (screen y); returns
    /// its bottom, or `below` outside edit mode.
    fn show_edit_list(&mut self, ctx: &egui::Context, below: f32) -> f32 {
        #[cfg(target_arch = "wasm32")]
        {
            let picked = self.picked.lock().expect("not poisoned").take();
            if let Some(file) = picked {
                self.load_patches(&[file]);
            }
        }
        if !self.inspect.editing {
            return below;
        }
        let (action, bottom) = edit_ui::list_window(
            ctx,
            &self.edits,
            self.traffic.network(),
            self.saved.as_deref(),
            below,
        );
        if let Some(action) = action {
            self.on_list(action);
        }
        bottom
    }

    /// The selection's panel, with the edits it offers in edit mode.
    fn show_panel(&mut self, ctx: &egui::Context, time_scale: f64) {
        let mut new_edits = Vec::new();
        let (editing, edits, draft) = (self.inspect.editing, &self.edits, &mut self.draft);
        let network = self.traffic.network();
        self.inspect.show_panel(
            ctx,
            network,
            &self.traffic.signals,
            time_scale,
            &mut |ui, s| {
                if editing {
                    new_edits = edit_ui::controls(ui, s, edits, network, draft);
                }
            },
        );
        if !new_edits.is_empty() {
            self.push_edits(new_edits);
        }
    }

    /// Adds `edits`, one change for "Undo", and restarts with them.
    fn push_edits(&mut self, edits: Vec<rusthour_api::Edit>) {
        self.edits.keep_for_undo();
        self.edits.list.extend(edits);
        self.rerun(None);
    }

    /// Carries out the edit list's `action`.
    fn on_list(&mut self, action: edit_ui::ListAction) {
        use edit_ui::ListAction;
        match action {
            ListAction::Undo => self.edits.undo(),
            ListAction::Remove(i) => {
                self.edits.keep_for_undo();
                self.edits.list.remove(i);
            }
            ListAction::DropFailing => {
                self.edits.keep_for_undo();
                self.edits.drop_failing();
            }
            ListAction::Save => return self.save(),
            ListAction::Open => {
                #[cfg(target_arch = "wasm32")]
                web::pick_patch(Arc::clone(&self.picked));
                return;
            }
        }
        self.rerun(None);
    }

    /// Writes the edit list next to the map, with the time in its name.
    #[cfg(not(target_arch = "wasm32"))]
    fn save(&mut self) {
        let path = self
            .patch_dir
            .join(edits::file_name(&self.stats.0, unix_now()));
        let text = match self.edits.to_toml(self.traffic.network()) {
            Ok(text) => text,
            Err(why) => {
                self.saved = Some(why);
                return;
            }
        };
        self.saved = Some(match std::fs::write(&path, text) {
            // In full, so the file can be found.
            Ok(()) => format!(
                "Saved to {}",
                std::fs::canonicalize(&path).unwrap_or(path).display()
            ),
            Err(e) => format!("Could not save {}: {e}", path.display()),
        });
    }

    /// Downloads the edit list, with the time in its name.
    #[cfg(target_arch = "wasm32")]
    fn save(&mut self) {
        let name = edits::file_name(&self.stats.0, unix_now());
        let text = match self.edits.to_toml(self.traffic.network()) {
            Ok(text) => text,
            Err(why) => {
                self.saved = Some(why);
                return;
            }
        };
        self.saved = Some(match web::download(&name, &text) {
            Ok(()) => format!("Downloaded {name}"),
            Err(e) => format!("Could not download {name}: {e}"),
        });
    }

    /// Selects and centres the road with id `text` (`--road`, `?road=`), or
    /// says in the note why not.
    fn show_road(&mut self, text: &str) {
        let roads = self.traffic.network().roads.len();
        match text.parse::<u32>() {
            Ok(id) if (id as usize) < roads => {
                let road = rusthour_api::RoadId(id);
                self.inspect.select(Some(inspect::Selection::Road(road)));
                self.world.focus_road(road);
            }
            _ => {
                let why = format!(
                    "There is no road “{text}” on this map; road ids go from 0 to {}.",
                    roads.saturating_sub(1)
                );
                // Keep a note already there, e.g. why the demo map is shown.
                self.note = Some(
                    self.note
                        .take()
                        .map_or(why.clone(), |n| format!("{n} {why}")),
                );
            }
        }
    }
}

/// The viewer's changes to egui's style, in both themes.
fn style(ctx: &egui::Context) {
    // At egui's 0.5, an off "Undo" looked like an on one (M5 trial).
    ctx.all_styles_mut(|s| s.visuals.disabled_alpha = 0.3);
}

/// Seconds since 1970 (UTC), for the name of a saved patch.
fn unix_now() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Starts loading the map, again on "Retry".
type Load = Box<dyn Fn() -> State>;

/// The `F3` overlay: frame times and startup time, checked against
/// ADR-0003's thresholds in the M1 trial.
#[derive(Default)]
struct Debug {
    shown: bool,
    /// Time between frames (egui's `unstable_dt`), capped by vsync.
    interval: FrameTimes,
    /// CPU time per frame (UI and rendering, without waiting for vsync).
    cpu: FrameTimes,
    /// Seconds from start to the first frame with a map.
    startup_s: Option<f64>,
}

impl Debug {
    /// Shows or hides the overlay, with fresh samples: the first interval
    /// would include the idle time before.
    fn toggle(&mut self) {
        *self = Self {
            shown: !self.shown,
            startup_s: self.startup_s,
            ..Self::default()
        };
    }
}

struct App {
    state: State,
    load: Load,
    /// The road to select once a map is shown (`--road`, `?road=`).
    road: Option<String>,
    /// Patch files to apply once a map is shown (`--patch`).
    patches: Vec<PatchFile>,
    show_help: bool,
    debug: Debug,
}

impl App {
    fn new(state: State, load: Load, road: Option<String>, patches: Vec<PatchFile>) -> Self {
        Self {
            state,
            load,
            road,
            patches,
            show_help: false,
            debug: Debug::default(),
        }
    }
}

/// What the user chose on the Failed screen.
enum FailedAction {
    Retry,
    Demo,
}

/// Native: since `main` started.
#[cfg(not(target_arch = "wasm32"))]
static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Seconds since `main` started.
#[cfg(not(target_arch = "wasm32"))]
fn seconds_since_start(_ctx: &egui::Context) -> f64 {
    START.get().map_or(0.0, |t| t.elapsed().as_secs_f64())
}

/// Seconds since the page started loading: egui's time is
/// `performance.now()` in the browser.
#[cfg(target_arch = "wasm32")]
fn seconds_since_start(ctx: &egui::Context) -> f64 {
    ctx.input(|i| i.time)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let State::Loading(progress) = &self.state {
            let mut p = progress.lock().expect("not poisoned");
            if p.result.is_some() && !p.preparing {
                p.preparing = true;
            } else if p.result.is_some() {
                let state = State::finish(&mut p);
                drop(p);
                self.state = state;
            }
        }
        if let State::Ready(v) = &mut self.state
            && let Some(road) = self.road.take()
        {
            v.show_road(&road);
        }
        if let State::Ready(v) = &mut self.state
            && !self.patches.is_empty()
        {
            v.load_patches(&std::mem::take(&mut self.patches));
        }
        match &mut self.state {
            State::Loading(progress) => {
                let p = progress.lock().expect("not poisoned");
                show_loading(ui, &p);
                // The fetch can't wake egui up.
                ctx.request_repaint();
            }
            State::Failed(message) => match show_failed(ui, message) {
                Some(FailedAction::Retry) => self.state = (self.load)(),
                Some(FailedAction::Demo) => {
                    // The road id and the patches belong to the map that failed.
                    self.road = None;
                    self.patches.clear();
                    self.state = State::from_loaded(Loaded::Demo(None));
                }
                None => {}
            },
            State::Ready(viewer) => {
                let d = &mut self.debug;
                d.startup_s.get_or_insert_with(|| seconds_since_start(&ctx));
                if !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(Key::F3)) {
                    d.toggle();
                }
                if d.shown {
                    d.interval.push(ctx.input(|i| i.unstable_dt));
                    d.cpu.extend(frame.info().cpu_usage);
                    // Measure every frame, not only frames with input.
                    ctx.request_repaint();
                }
                viewer
                    .traffic
                    .frame(f64::from(ctx.input(|i| i.unstable_dt)));
                if !viewer.traffic.pacer.is_paused() {
                    ctx.request_repaint();
                }
                let chosen = show_ready(ui, viewer, &mut self.show_help, d);
                #[cfg(target_arch = "wasm32")]
                if let Some(area) = chosen {
                    web::open_map(&area);
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = chosen; // Native has no map list (yet).
                if d.shown {
                    show_debug(&ctx, d, viewer);
                }
            }
        }
    }
}

fn show_debug(ctx: &egui::Context, d: &Debug, v: &Viewer) {
    let ms = |t: &FrameTimes| match t.median_p95() {
        Some((median, p95)) => format!(
            "median {:.1} ms, p95 {:.1} ms ({} frames)",
            median * 1e3,
            p95 * 1e3,
            t.len()
        ),
        None => "no frames yet".to_owned(),
    };
    egui::Area::new(egui::Id::unique("debug"))
        .anchor(Align2::LEFT_BOTTOM, [8.0, -44.0])
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                egui::Grid::new("debug_grid").show(ui, |ui| {
                    let (name, nodes, roads) = &v.stats;
                    let rows = [
                        ("Frame interval", ms(&d.interval)),
                        ("CPU per frame", ms(&d.cpu)),
                        (
                            "Startup",
                            d.startup_s.map_or_else(String::new, |s| {
                                format!("{s:.2} s to first map frame")
                            }),
                        ),
                        (
                            "Simulation",
                            format!(
                                "{} steps last frame, {:.3} ms per step",
                                v.traffic.last_steps,
                                v.traffic.step_cost_s * 1e3
                            ),
                        ),
                        (
                            "Map",
                            format!(
                                "{name}: {nodes} nodes, {roads} roads, {} named",
                                v.world.labels.len()
                            ),
                        ),
                    ];
                    for (what, value) in rows {
                        ui.label(what);
                        ui.label(value);
                        ui.end_row();
                    }
                });
                ui.small(format!(
                    "Last {} s at 60 Hz. ADR-0003: CPU per frame median ≤ 8 ms, p95 ≤ 16 ms; \
                     frame interval p95 ≤ 1.5× refresh period.",
                    frame_stats::WINDOW / 60
                ));
            });
        });
}

/// A centered column about 60 characters wide, a third down the window.
fn centered(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::CentralPanel::default().show(ui, |ui| {
        let full = ui.available_rect_before_wrap();
        let width = full.width().min(480.0);
        let column = egui::Rect::from_x_y_ranges(
            full.center().x - width / 2.0..=full.center().x + width / 2.0,
            full.top() + full.height() / 3.0..=full.bottom(),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
            ui.vertical_centered(add);
        });
    });
}

fn show_loading(ui: &mut egui::Ui, p: &Progress) {
    centered(ui, |ui| {
        let what = if p.area.is_empty() {
            "map".to_owned()
        } else {
            format!("map “{}”", p.area)
        };
        if p.preparing || (p.total > 0 && p.received >= p.total) {
            ui.label(format!("Preparing {what}…"));
            ui.spinner();
        } else if p.total > 0 {
            #[expect(clippy::cast_precision_loss, reason = "a progress bar")]
            let fraction = (p.received as f32 / p.total as f32).min(1.0);
            ui.label(format!("Loading {what}… {:.0}%", fraction * 100.0));
            ui.add(egui::ProgressBar::new(fraction).desired_width(240.0));
        } else {
            ui.label(format!("Loading {what}…"));
            ui.spinner();
        }
        ui.add_space(12.0);
        ui.weak(this_build());
    });
}

/// The Failed screen; returns the button clicked, if any.
fn show_failed(ui: &mut egui::Ui, message: &str) -> Option<FailedAction> {
    let mut action = None;
    centered(ui, |ui| {
        let strong = ui.visuals().strong_text_color();
        ui.label(
            egui::RichText::new("The map could not be loaded")
                .size(22.0)
                .color(strong),
        );
        ui.add_space(8.0);
        ui.label(egui::RichText::new(message).size(16.0).color(strong));
        ui.add_space(12.0);
        if ui.button("Retry").clicked() {
            action = Some(FailedAction::Retry);
        }
        if ui.button("Show demo map").clicked() {
            action = Some(FailedAction::Demo);
        }
        ui.add_space(12.0);
        ui.weak(this_build());
    });
    action
}

/// Space plays or pauses, `.` steps once.
fn sim_keys(ctx: &egui::Context, t: &mut Traffic) {
    // A focused button takes Space itself.
    if ctx.egui_wants_keyboard_input() || ctx.memory(|m| m.focused().is_some()) {
        return;
    }
    if ctx.input(|i| i.key_pressed(Key::Space)) {
        t.toggle_pause();
    }
    if ctx.input(|i| i.key_pressed(Key::Period)) {
        t.step_once();
    }
}

/// "Reset" and the vehicle count, both off while the mix is invalid.
fn reset_and_population(ui: &mut egui::Ui, v: &mut Viewer) {
    let t = &mut v.traffic;
    let valid = t.mix_valid();
    if ui
        .add_enabled(valid, egui::Button::new("Reset"))
        .on_hover_text("Start over with the same seed: the same traffic again, with any edited mix")
        .on_disabled_hover_text(MIX_INVALID)
        .clicked()
    {
        t.reset();
    }
    // One group, so the wrap never splits the number from its unit.
    let field = ui
        .horizontal(|ui| {
            let field = ui
                .add_enabled(
                    valid,
                    egui::DragValue::new(&mut v.vehicles_edit).range(0..=100_000),
                )
                .on_hover_text("Vehicles on the map; changing it restarts the simulation")
                .on_disabled_hover_text(MIX_INVALID);
            ui.label("vehicles (restarts)");
            field
        })
        .inner;
    if !valid {
        v.vehicles_edit = t.target_vehicles();
    } else if v.vehicles_edit != t.target_vehicles() && !field.dragged() && !field.has_focus() {
        t.set_target_vehicles(v.vehicles_edit);
    }
}

/// The width of a button wide enough for each of `labels`, so a button that
/// switches between them doesn't move what follows (M3 and M4 trials).
fn widest_button(ui: &egui::Ui, labels: &[&str]) -> f32 {
    labels
        .iter()
        .map(|&s| {
            egui::WidgetText::from(s)
                .into_galley(ui, None, f32::INFINITY, egui::TextStyle::Button)
                .size()
                .x
        })
        .fold(0.0, f32::max)
        + 2.0 * ui.spacing().button_padding.x
}

/// Room for the longest speed readout, "1000× (running at 999×)", in points.
const SPEED_READOUT_PT: f32 = 170.0;
/// Below this screen width (points) the controls take two rows of buttons.
const TWO_ROWS_BELOW_PT: f32 = 600.0;

/// Play/pause, step, speed, reset, population and the readouts.
fn show_sim_controls(ui: &mut egui::Ui, v: &mut Viewer) {
    let paused = v.traffic.pacer.is_paused();
    let narrow = ui.ctx().content_rect().width() < TWO_ROWS_BELOW_PT;
    ui.horizontal_wrapped(|ui| {
        let t = &mut v.traffic;
        let (icon, tip) = if paused {
            ("▶ Play", "Run the simulation (Space)")
        } else {
            ("⏸ Pause", "Pause the simulation (Space)")
        };
        let width = widest_button(ui, &["▶ Play", "⏸ Pause"]);
        let play = egui::Button::new(icon).min_size(egui::vec2(width, 0.0));
        if ui.add(play).on_hover_text(tip).clicked() {
            t.toggle_pause();
        }
        if ui
            .button("Step")
            .on_hover_text("Pause and advance one step, 0.1 s (.)")
            .clicked()
        {
            t.step_once();
        }
        let mut exp = rusthour_api::slider_from_scale(t.pacer.scale());
        let speed = ui
            .add(
                egui::Slider::new(&mut exp, traffic::SLIDER_RANGE)
                    .show_value(false)
                    .text("speed"),
            )
            .on_hover_text("Simulated time per real second, 0.1× to 1000×");
        if speed.changed() {
            t.pacer.set_scale(traffic::scale_at(exp));
        }
        let readout = traffic::speed_label(t.pacer.scale(), t.pacer.achieved_scale(), paused);
        if narrow {
            ui.label(readout);
            ui.end_row();
        } else {
            // A fixed width, so the buttons after it don't move as the readout changes.
            ui.scope(|ui| {
                ui.set_min_width(SPEED_READOUT_PT);
                ui.label(readout);
            });
        }
        reset_and_population(ui, v);
    });
    let t = &mut v.traffic;
    let status = t.status();
    ui.horizontal_wrapped(|ui| {
        ui.monospace(traffic::format_clock(status.sim_time_ms))
            .on_hover_text("Simulated time since the start");
        if paused {
            ui.strong("paused");
        }
        ui.label(format!(
            "· {} driving · {} waiting to enter",
            status.vehicles, status.waiting
        ));
        // egui moves a group to the next row only after it overflows: break by hand.
        if narrow {
            ui.end_row();
        }
        // One group, so a wrapped line never ends in a dangling separator.
        ui.horizontal(|ui| {
            // A new row starts without a separator.
            let lead = if narrow { "" } else { "· " };
            ui.label(format!("{lead}{} arrived ·", status.arrived));
            let (text, tinted) = traffic::stuck_counter(&status);
            if tinted {
                ui.colored_label(ui.visuals().warn_fg_color, text)
                    .on_hover_text(
                        "Gridlocked vehicles removed by the safety net; red roads show where",
                    );
            } else {
                ui.label(text);
            }
        });
    });
    show_mix(ui, t);
}

/// Why "Reset" and the vehicle count are off.
const MIX_INVALID: &str = "each column needs a share above 0; until then “Reset” is off";

/// The driver and fleet mix, folded away; "Reset" applies an edit.
fn show_mix(ui: &mut egui::Ui, t: &mut Traffic) {
    egui::CollapsingHeader::new("Drivers and vehicles")
        .show(ui, |ui| {
            let mut ok = true;
            ui.horizontal_top(|ui| {
                let mut drivers = t.drivers.shares();
                ok &= mix_column(ui, "drivers", &rusthour_api::DriverMix::NAMES, &mut drivers);
                t.drivers = rusthour_api::DriverMix::from_shares(drivers);
                ui.add_space(12.0);
                let mut fleet = t.fleet.shares();
                ok &= mix_column(ui, "fleet", &rusthour_api::FleetMix::NAMES, &mut fleet);
                t.fleet = rusthour_api::FleetMix::from_shares(fleet);
            });
            if !ok {
                ui.colored_label(ui.visuals().warn_fg_color, MIX_INVALID);
            }
            ui.add_space(6.0);
            show_tuning(ui, t);
            if ok && t.edits_pending() {
                ui.label("“Reset” starts over with these settings");
            }
        })
        .header_response
        .on_hover_text(
            "Shares of driver profiles and vehicle classes (only the ratios matter), \
             and each profile's driver parameters",
        );
}

/// Each profile's driver parameters, one column per profile.
fn show_tuning(ui: &mut egui::Ui, t: &mut Traffic) {
    egui::Grid::new("tuning").num_columns(5).show(ui, |ui| {
        ui.label("");
        for name in rusthour_api::DriverMix::NAMES {
            ui.weak(name);
        }
        ui.end_row();
        for f in &rusthour_api::TUNING_FIELDS {
            let label = if f.unit.is_empty() {
                f.name.to_owned()
            } else {
                format!("{} ({})", f.name, f.unit)
            };
            ui.label(label);
            for tuning in &mut t.tuning {
                let mut v = (f.get)(tuning);
                let field = egui::DragValue::new(&mut v)
                    .range(f.range.clone())
                    .speed(0.01)
                    .max_decimals(2);
                if ui.add(field).changed() {
                    (f.set)(tuning, v);
                }
            }
            ui.end_row();
        }
    });
    ui.weak("erratic drivers vary ±20% around these, politeness from 0 to twice it");
    if ui
        .button("Default parameters")
        .on_hover_text("The profiles' parameters from ADR-0006")
        .clicked()
    {
        t.tuning = rusthour_api::Config::default().tuning;
    }
}

/// One mix as a grid of share fields, each with its normalised percentage;
/// false if every share is 0.
fn mix_column(ui: &mut egui::Ui, id: &str, names: &[&str; 4], shares: &mut [f64; 4]) -> bool {
    let sum: f64 = shares.iter().sum();
    egui::Grid::new(id).num_columns(3).show(ui, |ui| {
        for (name, share) in names.iter().zip(shares.iter_mut()) {
            ui.label(*name);
            ui.add(
                egui::DragValue::new(share)
                    .range(0.0..=100.0)
                    .speed(0.5)
                    .max_decimals(1),
            );
            let pct = if sum > 0.0 { *share / sum * 100.0 } else { 0.0 };
            ui.weak(format!("{pct:.0}%"));
            ui.end_row();
        }
    });
    sum > 0.0
}

/// The map with its vehicles and the roads that had stuck removals.
fn show_world(ui: &mut egui::Ui, v: &mut Viewer) {
    v.world.show(ui, &v.traffic, &mut v.inspect);
}

/// The map view and its controls; returns the area picked in the map
/// selector, if the user switched maps.
fn show_ready(
    ui: &mut egui::Ui,
    v: &mut Viewer,
    show_help: &mut bool,
    debug: &mut Debug,
) -> Option<String> {
    let mut chosen = None;
    let ctx = ui.ctx().clone();
    if !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(Key::Questionmark)) {
        *show_help = !*show_help;
    }
    v.inspect.keys(&ctx, show_help);
    sim_keys(&ctx, &mut v.traffic);

    egui::CentralPanel::default()
        .frame(egui::Frame::central_panel(ui.style()).inner_margin(0.0))
        .show(ui, |ui| show_world(ui, v));

    let controls = egui::Area::new(egui::Id::unique("view_controls"))
        .anchor(Align2::LEFT_TOP, [8.0, 8.0])
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                // Wrap within the screen, less the margins and the frame.
                ui.set_max_width((ctx.content_rect().width() - 32.0).max(100.0));
                ui.horizontal(|ui| {
                    if !v.maps.is_empty() {
                        let current = &v.stats.0;
                        let shown = if v.maps.contains(current) {
                            current.as_str()
                        } else {
                            "Choose a map"
                        };
                        egui::ComboBox::from_id_salt("map")
                            .selected_text(shown)
                            .show_ui(ui, |ui| {
                                for area in &v.maps {
                                    if ui.selectable_label(area == current, area).clicked()
                                        && area != current
                                    {
                                        chosen = Some(area.clone());
                                    }
                                }
                            })
                            .response
                            .on_hover_text("Switch to another map of this site");
                    }
                    if ui.button("Fit map").clicked() {
                        v.world.fit();
                        v.inspect.following = false;
                    }
                    if ui.button("Shortcuts (?)").clicked() {
                        *show_help = !*show_help;
                    }
                    let editing = v.inspect.editing;
                    if ui
                        .selectable_label(editing, "✏ Edit")
                        .on_hover_text(
                            "Edit mode: tap a junction or road to change it; the edits \
                             restart the simulation and save as a patch",
                        )
                        .clicked()
                    {
                        v.inspect.editing = !editing;
                        // Vehicles can't be edited; a junction only shows in edit mode.
                        if !matches!(v.inspect.selected, Some(inspect::Selection::Road(_))) {
                            v.inspect.select(None);
                        }
                    }
                    let by = &mut v.world.color_by;
                    egui::ComboBox::from_id_salt("color_by")
                        .selected_text(format!("colour: {}", by.label()))
                        .show_ui(ui, |ui| {
                            for mode in colors::ColorBy::ALL {
                                ui.selectable_value(by, mode, mode.label());
                            }
                        })
                        .response
                        .on_hover_text("Colour vehicles by speed, driver profile or vehicle class");
                });
                show_sim_controls(ui, v);
            });
        })
        .response
        .rect;

    let below = show_note(&ctx, &mut v.note, controls.bottom());
    let below = v.show_edit_list(&ctx, below);

    egui::Area::new(egui::Id::unique("attribution"))
        .anchor(Align2::RIGHT_BOTTOM, [-4.0, -4.0])
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    match v.attribution_url {
                        Some(url) => ui.hyperlink_to(&v.attribution, url),
                        None => ui.label(&v.attribution),
                    };
                    if let Some(date) = &v.source_date {
                        ui.label(format!("· data of {date}"));
                    }
                });
            });
        });

    // After the controls, so a reset in them clears the selection at once.
    v.inspect.update(&v.traffic, ctx.input(|i| i.time));
    let pacer = &v.traffic.pacer;
    let shown = marks::signal_time_scale(pacer.scale(), pacer.achieved_scale(), pacer.is_paused());
    v.show_panel(&ctx, shown);

    show_shortcuts(&ctx, show_help, debug, below);
    chosen
}

/// A note such as an unknown `--road`, with OK, below the controls (`top`,
/// screen y) so it never covers "Reset" (M4 trial); returns its bottom, or
/// `top` without a note.
fn show_note(ctx: &egui::Context, note: &mut Option<String>, top: f32) -> f32 {
    let Some(text) = note else {
        return top;
    };
    let mut close = false;
    let bottom = egui::Area::new(egui::Id::unique("note"))
        .anchor(Align2::LEFT_TOP, [8.0, top + 8.0])
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width((ctx.content_rect().width() - 32.0).max(100.0));
                ui.horizontal_wrapped(|ui| {
                    ui.label(text.as_str());
                    close = ui.button("OK").clicked();
                });
            });
        })
        .response
        .rect
        .bottom();
    if close {
        *note = None;
    }
    bottom
}

/// The `?` list of shortcuts, `below` the controls and any note (screen y), clear of the
/// selection panel at the top right.
fn show_shortcuts(ctx: &egui::Context, show_help: &mut bool, debug: &mut Debug, below: f32) {
    egui::Window::new("Keyboard shortcuts")
        .anchor(Align2::LEFT_TOP, [8.0, below + 8.0])
        .open(show_help)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            egui::Grid::new("shortcuts").striped(true).show(ui, |ui| {
                for (keys, action) in world::SHORTCUTS {
                    ui.label(*keys);
                    ui.label(*action);
                    ui.end_row();
                }
            });
            // Also reachable without a keyboard, e.g. on touch screens.
            let mut shown = debug.shown;
            if ui.checkbox(&mut shown, "Show frame times (F3)").changed() {
                debug.toggle();
            }
            ui.weak(format!("Rust Hour {}", this_build()));
        });
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    const USAGE: &str = "Usage: rusthour-viz [--map <file.rhnet>] [--road <id>] [--patch <file>]...\n\n\
                         Without --map, shows a demo network. --road selects and centres \
                         a road, e.g. one from `rusthour run --report-stuck`. --patch applies \
                         a patch file's edits (TOML, or JSON if it ends in .json), as \
                         `rusthour run --patch` does; repeat it for several, applied in order.";
    START.get_or_init(std::time::Instant::now);
    let mut args = std::env::args_os().skip(1);
    let (mut path, mut road, mut patches) = (None, None, Vec::new());
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--patch") => {
                let Some(file) = args.next().map(std::path::PathBuf::from) else {
                    eprintln!("--patch needs a file\n\n{USAGE}");
                    std::process::exit(2);
                };
                let text = std::fs::read_to_string(&file).map_err(|e| e.to_string());
                patches.push((file.display().to_string(), text));
            }
            Some("--map") if path.is_none() => path = args.next().map(std::path::PathBuf::from),
            Some("--road") if road.is_none() => {
                road = args.next().map(|a| a.to_string_lossy().into_owned());
            }
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return Ok(());
            }
            _ => {
                eprintln!("unexpected argument {}\n\n{USAGE}", arg.display());
                std::process::exit(2);
            }
        }
    }
    let load = move || {
        let loaded = match &path {
            Some(path) => std::fs::read(path).map_or_else(
                |e| Loaded::Failed(format!("Could not read {}: {e}.", path.display())),
                Loaded::Map,
            ),
            None => Loaded::Demo(None),
        };
        let mut state = State::from_loaded(loaded);
        match &mut state {
            State::Failed(message) => eprintln!("{message}"),
            State::Ready(v) => {
                if let Some(dir) = path.as_deref().and_then(std::path::Path::parent) {
                    dir.clone_into(&mut v.patch_dir);
                }
            }
            State::Loading(_) => {}
        }
        state
    };
    let state = load();
    eframe::run_native(
        "Rust Hour",
        eframe::NativeOptions::default(),
        Box::new(|cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(App::new(state, Box::new(load), road, patches)))
        }),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast as _;

    // First, so panics anywhere below reach the page (eframe's hook chains to it).
    web::install_panic_hook();
    let load = || {
        let progress = Arc::new(Mutex::new(Progress::default()));
        wasm_bindgen_futures::spawn_local(web::load(Arc::clone(&progress)));
        State::Loading(progress)
    };
    // Before the GPU starts up, so both happen at once.
    let state = load();
    let road = web::requested_road();
    wasm_bindgen_futures::spawn_local(async move {
        let canvas = eframe::web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("rusthour_canvas"))
            .and_then(|e| e.dyn_into::<eframe::web_sys::HtmlCanvasElement>().ok())
            .expect("index.html has the canvas");
        let started = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                // `move`: `load` is `Copy`, so without it the closure would only
                // borrow it, and the web runner needs `'static`.
                Box::new(move |cc| {
                    style(&cc.egui_ctx);
                    Ok(Box::new(App::new(state, Box::new(load), road, Vec::new())))
                }),
            )
            .await;
        match started {
            Ok(()) => web::hide_status(),
            // Mostly: neither WebGPU nor WebGL2 is available.
            Err(e) => web::show_status(&format!(
                "Rust Hour could not start. Most likely this browser offers neither WebGPU \
                 nor WebGL2: try a current Firefox, Chrome, Edge or Safari with hardware \
                 acceleration on.\n\nDetails: {e:?}"
            )),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusthour_api::{Network, Node, Point, Road};
    use rusthour_import::rhnet::{self, Metadata, OSM_ATTRIBUTION};

    /// A two-node map with a German street name, as the importer writes it.
    fn rhnet_bytes() -> Vec<u8> {
        let p = |x| Point { x, y: 0.0 };
        let network = Network {
            nodes: vec![
                Node {
                    position: p(0.0),
                    osm_node: None,
                },
                Node {
                    position: p(200.0),
                    osm_node: None,
                },
            ],
            roads: vec![Road {
                from_node: rusthour_api::NodeId(0),
                to_node: rusthour_api::NodeId(1),
                geometry: vec![p(0.0), p(200.0)],
                speed_limit_mps: 13.9,
                lanes: 1,
                name: Some("Schulgäßchen".into()),
                osm: None,
                roundabout: false,
                class: rusthour_api::RoadClass::Unknown,
                priority_road: false,
                end_control: rusthour_api::EndControl::None,
                turn_lanes: vec![],
            }],
            connections: vec![],
        };
        let metadata = Metadata {
            area: "test".into(),
            source_date: "2026-10-01".into(),
            attribution: OSM_ATTRIBUTION.into(),
            ..Metadata::default()
        };
        rhnet::encode(&metadata, &network)
    }

    #[test]
    fn rhnet_map_loads_with_osm_attribution() {
        let State::Ready(v) = State::from_loaded(Loaded::Map(rhnet_bytes())) else {
            panic!("not ready");
        };
        assert_eq!(v.attribution, "© OpenStreetMap contributors");
        assert_eq!(v.attribution_url, Some(map::OSM_COPYRIGHT_URL));
        assert_eq!(v.source_date.as_deref(), Some("2026-10-01"));
        assert!(v.note.is_none());
        let names: Vec<&str> = v.world.labels.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(names, ["Schulgäßchen"]);
    }

    #[test]
    fn loaded_map_offers_the_other_maps() {
        let mut p = Progress {
            maps: vec!["bensheim-1km".into(), "bensheim-5km".into()],
            result: Some(Loaded::Map(rhnet_bytes())),
            ..Progress::default()
        };
        let State::Ready(v) = State::finish(&mut p) else {
            panic!("not ready");
        };
        assert_eq!(v.maps, ["bensheim-1km", "bensheim-5km"]);
        // The demo shown for an unknown `?map=` still offers the list.
        p.result = Some(Loaded::Demo(Some("no such map".into())));
        p.maps = vec!["bensheim-1km".into()];
        let State::Ready(v) = State::finish(&mut p) else {
            panic!("not ready");
        };
        assert_eq!(v.maps, ["bensheim-1km"]);
    }

    #[test]
    fn build_label_names_version_kind_and_short_hash() {
        let sha = "1a2b3c4d5e6f";
        assert_eq!(
            build_label("0.4.0", Some("release"), Some(sha)),
            "v0.4.0 · release · 1a2b3c4"
        );
        assert_eq!(build_label("0.4.0", None, None), "v0.4.0 · dev · unknown");
        assert_eq!(
            build_label("0.4.0", Some(""), Some("abc")),
            "v0.4.0 · dev · abc"
        );
    }

    #[test]
    fn a_road_id_is_selected_and_centred_and_an_unknown_one_explained() {
        let mut v = Viewer::new(demo::map(), None).expect("valid");
        v.show_road("3");
        let road = rusthour_api::RoadId(3);
        assert_eq!(v.inspect.selected, Some(inspect::Selection::Road(road)));
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| v.world.show(ui, &v.traffic, &mut v.inspect));
        out.textures_delta.clear();
        let geometry = &v.traffic.network().roads[3].geometry;
        let (a, b) = (geometry[0], geometry[geometry.len() - 1]);
        #[expect(clippy::cast_possible_truncation, reason = "test geometry")]
        let middle = egui::pos2(
            f64::midpoint(a.x, b.x) as f32,
            f64::midpoint(a.y, b.y) as f32,
        );
        let center = v.world.camera_center().expect("shown");
        assert!(center.distance(middle) < 10.0, "{center:?} vs {middle:?}");

        for bad in ["99999", "abc", "-1"] {
            let mut v = Viewer::new(demo::map(), None).expect("valid");
            v.show_road(bad);
            assert_eq!(v.inspect.selected, None);
            let note = v.note.expect("explained");
            assert!(note.contains(&format!("“{bad}”")), "{note}");
        }
    }

    /// The controls' screen rect after a few frames `width` points wide.
    fn controls_rect(width: f32) -> egui::Rect {
        let State::Ready(mut v) = State::from_loaded(Loaded::Map(rhnet_bytes())) else {
            panic!("not ready");
        };
        let (mut help, mut debug) = (false, Debug::default());
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 800.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                show_ready(ui, &mut v, &mut help, &mut debug);
            });
            out.textures_delta.clear();
        }
        ctx.memory(|m| m.area_rect(egui::Id::unique("view_controls")))
            .expect("shown")
    }

    #[test]
    fn the_controls_wrap_on_a_narrow_screen() {
        let narrow = controls_rect(420.0);
        assert!(narrow.right() <= 420.0, "{narrow:?}");
        // Wide, they stay in one row of buttons, so fewer rows in all.
        let wide = controls_rect(1200.0);
        assert!(wide.height() < narrow.height(), "{wide:?} vs {narrow:?}");
    }

    /// A roundabout edit on the demo map's junction `node`, as the panel makes it.
    fn roundabout(v: &Viewer, node: u32) -> rusthour_api::Edit {
        let n = rusthour_api::NodeId(node);
        rusthour_api::Edit::Roundabout {
            id: v.edits.next_id("roundabout"),
            junction: v.edits.refs.node_ref(n).unwrap().clone(),
            arms: v.edits.arms(v.traffic.network(), n).unwrap(),
            radius_m: Some(13.0),
            lanes: Some(1),
        }
    }

    #[test]
    fn an_edit_restarts_on_the_edited_map_and_undo_restores_it() {
        let mut v = Viewer::new(demo::map(), None).expect("valid");
        let base = v.traffic.network().clone();
        let road = rusthour_api::RoadId(3);
        v.inspect.select(Some(inspect::Selection::Road(road)));
        let epoch = v.traffic.epoch;
        v.saved = Some("Saved to …".into());
        v.push_edits(vec![roundabout(&v, 7)]);
        assert_eq!(v.saved, None, "a save before the edit doesn't hold it");
        assert!(v.edits.errors.is_empty(), "{:?}", v.edits.errors);
        assert_eq!(v.traffic.epoch, epoch + 1);
        assert!(v.traffic.network().roads.iter().any(|r| r.roundabout));
        assert!(!v.world.edited.0.is_empty());
        // The selected road stays selected, found again by its key.
        v.inspect.update(&v.traffic, 0.0);
        assert_eq!(v.inspect.selected, Some(inspect::Selection::Road(road)));
        v.on_list(edit_ui::ListAction::Undo);
        assert!(v.edits.list.is_empty());
        assert_eq!(v.traffic.network(), &base);
        assert_eq!(v.world.edited, (vec![], vec![]));
    }

    #[test]
    fn a_patch_that_doesnt_match_doesnt_run_until_its_failing_edits_are_dropped() {
        let mut v = Viewer::new(demo::map(), None).expect("valid");
        let base = v.traffic.network().clone();
        let text = "[map]\narea = \"demo\"\nsource_date = \"unknown\"\n\n\
                    [[edit]]\nkind = \"speed_limit\"\nid = \"slow\"\n\
                    road = { way = -1, from_node = -1, to_node = -2 }\nkmh = 30\n\n\
                    [[edit]]\nkind = \"close\"\nid = \"gone\"\n\
                    road = { way = 42, from_node = 1, to_node = 2 }\n";
        v.load_patches(&[("old.toml".into(), Ok(text.into()))]);
        assert!(v.inspect.editing, "the list shows");
        assert_eq!(v.edits.list.len(), 2);
        assert_eq!(v.edits.failing(), [1]);
        assert_eq!(v.traffic.network(), &base, "nothing runs");
        v.on_list(edit_ui::ListAction::DropFailing);
        let ids: Vec<&str> = v.edits.list.iter().map(|e| e.id().as_str()).collect();
        assert_eq!(ids, ["slow"]);
        assert!(v.edits.errors.is_empty());
        assert_ne!(v.traffic.network(), &base, "the rest runs");
        // A drop can be undone, and done again.
        v.on_list(edit_ui::ListAction::Undo);
        assert_eq!((v.edits.list.len(), v.edits.failing()), (2, vec![1]));
        v.on_list(edit_ui::ListAction::DropFailing);
        // An unreadable file loads nothing and says so.
        v.load_patches(&[("bad.toml".into(), Ok("[[edit]]\nkind = 3".into()))]);
        assert_eq!(v.edits.list.len(), 1);
        assert!(v.note.as_deref().unwrap_or("").contains("bad.toml"));
    }

    #[test]
    fn the_edit_list_fits_a_narrow_screen() {
        let mut v = Viewer::new(demo::map(), None).expect("valid");
        v.push_edits(vec![roundabout(&v, 7)]);
        v.inspect.editing = true;
        let (mut help, mut debug) = (false, Debug::default());
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(420.0, 800.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                show_ready(ui, &mut v, &mut help, &mut debug);
            });
            out.textures_delta.clear();
        }
        let list = ctx
            .memory(|m| m.area_rect(egui::Id::unique("edit_list")))
            .expect("shown");
        assert!(list.right() <= 420.0, "{list:?}");
    }

    #[test]
    fn a_local_build_names_its_commit() {
        // Without GITHUB_SHA, build.rs takes the commit from git.
        assert!(!this_build().ends_with("unknown"), "{}", this_build());
    }

    #[test]
    fn corrupt_map_fails_with_a_message() {
        let mut bytes = rhnet_bytes();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        let State::Failed(message) = State::from_loaded(Loaded::Map(bytes)) else {
            panic!("a corrupt map must fail");
        };
        assert!(message.contains("corrupt"), "{message}");
    }
}
