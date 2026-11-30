//! Edit mode's controls (M5.4): the edits a selected junction or road
//! offers, in its panel, and the edit list.

use eframe::egui::{self, Align2};
use rusthour_api::{Edit, EndControl, MAX_LANES, Network, NodeId, RoadId};

use crate::edits::{Edits, control_text, describe};
use crate::inspect::Selection;

/// The values in the edit controls, until applied; reset for each selection.
#[derive(Default)]
pub struct Draft {
    of: Option<Selection>,
    control: EndControl,
    radius_m: f64,
    ring_lanes: u8,
    kmh: f64,
    lanes: u8,
}

impl Draft {
    /// The current values of `s`, unless the draft is already for it.
    fn for_selection(&mut self, s: Selection, network: &Network) {
        if self.of == Some(s) {
            return;
        }
        *self = Self {
            of: Some(s),
            radius_m: 13.0,
            ring_lanes: 1,
            ..Self::default()
        };
        match s {
            Selection::Junction(n) => {
                if let Some(r) = network.roads.iter().find(|r| r.to_node == n) {
                    self.control = r.end_control;
                }
            }
            Selection::Road(r) => {
                let road = &network.roads[r.0 as usize];
                self.kmh = (road.speed_limit_mps * 3.6).round();
                self.lanes = road.lanes;
            }
            Selection::Vehicle(_) => {}
        }
    }
}

/// The edits `s` offers; returns those to add, as one change, when the
/// user applies them.
pub fn controls(
    ui: &mut egui::Ui,
    s: Selection,
    edits: &Edits,
    network: &Network,
    draft: &mut Draft,
) -> Vec<Edit> {
    draft.for_selection(s, network);
    ui.separator();
    match s {
        Selection::Junction(n) => junction(ui, n, edits, network, draft).into_iter().collect(),
        Selection::Road(r) => road(ui, r, edits, network, draft),
        Selection::Vehicle(_) => Vec::new(),
    }
}

/// Why an item can't be edited (ADR-0008 §1).
const NO_KEY: &str = "has no OSM id, so edits can't address it";

fn junction(
    ui: &mut egui::Ui,
    n: NodeId,
    edits: &Edits,
    network: &Network,
    draft: &mut Draft,
) -> Option<Edit> {
    let Some(key) = edits.refs.node_ref(n) else {
        ui.weak(format!("This junction {NO_KEY}."));
        return None;
    };
    let mut edit = None;
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("edit_control")
            .selected_text(control_text(draft.control))
            .show_ui(ui, |ui| {
                for c in [
                    EndControl::None,
                    EndControl::GiveWay,
                    EndControl::Stop,
                    EndControl::Signals,
                ] {
                    ui.selectable_value(&mut draft.control, c, control_text(c));
                }
            });
        if ui
            .button("Set control")
            .on_hover_text("For traffic on every road into this junction")
            .clicked()
        {
            edit = Some(Edit::JunctionControl {
                id: edits.next_id("control"),
                junction: key.clone(),
                control: draft.control,
            });
        }
    });
    match edits.arms(network, n) {
        Ok(arms) => {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::DragValue::new(&mut draft.radius_m)
                        .range(5.0..=50.0)
                        .suffix(" m"),
                )
                .on_hover_text("Radius of the ring's centre line");
                ui.add(
                    egui::DragValue::new(&mut draft.ring_lanes)
                        .range(1..=3)
                        .suffix(" lane(s)"),
                );
                if ui.button("Convert to roundabout").clicked() {
                    edit = Some(Edit::Roundabout {
                        id: edits.next_id("roundabout"),
                        junction: key.clone(),
                        arms,
                        radius_m: Some(draft.radius_m),
                        lanes: Some(draft.ring_lanes),
                    });
                }
            });
        }
        Err(why) => {
            ui.weak(why);
        }
    }
    edit
}

fn road(
    ui: &mut egui::Ui,
    r: RoadId,
    edits: &Edits,
    network: &Network,
    draft: &mut Draft,
) -> Vec<Edit> {
    let Some(key) = edits.refs.road_ref(r) else {
        ui.weak(format!("This road {NO_KEY}."));
        return Vec::new();
    };
    let mut edit = Vec::new();
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::DragValue::new(&mut draft.kmh)
                .range(1.0..=250.0)
                .suffix(" km/h"),
        );
        if ui.button("Set speed limit").clicked() {
            edit.push(Edit::SpeedLimit {
                id: edits.next_id("speed"),
                road: key.clone(),
                kmh: draft.kmh,
            });
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::DragValue::new(&mut draft.lanes)
                .range(1..=MAX_LANES)
                .suffix(" lane(s)"),
        );
        if ui.button("Set lanes").clicked() {
            edit.push(Edit::Lanes {
                id: edits.next_id("lanes"),
                road: key.clone(),
                lanes: draft.lanes,
            });
        }
    });
    let close = !edits.closed(key);
    let (text, tip) = if close {
        (
            "Close",
            "No traffic enters, leaves or starts on this direction",
        )
    } else {
        ("Reopen", "Let traffic use this direction again")
    };
    let twin = crate::inspect::twin(network, r).and_then(|t| edits.refs.road_ref(t));
    ui.horizontal_wrapped(|ui| {
        if ui.button(text).on_hover_text(tip).clicked() {
            edit = edits.set_closed(std::slice::from_ref(key), close);
        }
        // Both ways in one change, when the other way is as this one.
        if let Some(twin) = twin.filter(|t| edits.closed(t) != close) {
            let both = if close {
                "Close both directions"
            } else {
                "Reopen both directions"
            };
            if ui.button(both).clicked() {
                edit = edits.set_closed(&[key.clone(), twin.clone()], close);
            }
        }
    });
    edit
}

/// What the user did in the edit list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListAction {
    Undo,
    Remove(usize),
    DropFailing,
    Save,
    /// Web only: pick a patch file.
    Open,
}

/// The save button's text: native writes a file, the web downloads one.
#[cfg(not(target_arch = "wasm32"))]
const SAVE: (&str, &str) = (
    "Save patch",
    "Write the edits as a patch file next to the map, for `rusthour run --patch`",
);
#[cfg(target_arch = "wasm32")]
const SAVE: (&str, &str) = (
    "Download patch",
    "Download the edits as a patch file, for `rusthour run --patch`",
);

/// The edit list, left `below` the controls (screen y); returns the user's
/// action and the window's bottom.
pub fn list_window(
    ctx: &egui::Context,
    edits: &Edits,
    network: &Network,
    saved: Option<&str>,
    below: f32,
) -> (Option<ListAction>, f32) {
    let mut action = None;
    let width = (ctx.content_rect().width() - 32.0).clamp(100.0, 420.0);
    let bottom = egui::Window::new("Edits")
        .id(egui::Id::unique("edit_list"))
        .anchor(Align2::LEFT_TOP, [8.0, below + 8.0])
        .resizable(false)
        .default_width(width)
        .max_width(width)
        .show(ctx, |ui| {
            let failing = edits.failing();
            if edits.list.is_empty() {
                ui.weak("Tap a junction or road, then choose an edit in its panel.");
            }
            // Errors and warnings can be long: the buttons stay in view, and
            // on a narrow screen above the selection's bottom sheet.
            let room = 0.6 * ctx.content_rect().height() - below - 60.0;
            egui::ScrollArea::vertical()
                .max_height(room.max(120.0))
                .show(ui, |ui| {
                    for (i, edit) in edits.list.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.small_button("✕").on_hover_text("Remove").clicked() {
                                action = Some(ListAction::Remove(i));
                            }
                            let text = describe(edit, network, &edits.refs);
                            let text = if failing.contains(&i) {
                                egui::RichText::new(format!("⚠ {text}"))
                                    .color(ui.visuals().error_fg_color)
                            } else {
                                egui::RichText::new(text)
                            };
                            // A row doesn't wrap by itself, and would widen the window.
                            ui.add(egui::Label::new(text).wrap());
                        });
                    }
                    if !edits.errors.is_empty() {
                        let red = ui.visuals().error_fg_color;
                        ui.colored_label(
                            red,
                            "These edits fail; the map runs as it did before this change until they are fixed or dropped:",
                        );
                        for e in &edits.errors {
                            ui.colored_label(red, format!("error: {e}"));
                        }
                    }
                    if !edits.warnings.is_empty() {
                        // Folded: they explain, and would push the map out of view.
                        let n = edits.warnings.len();
                        let title = egui::RichText::new(format!("{n} warning(s)"))
                            .color(ui.visuals().warn_fg_color);
                        egui::CollapsingHeader::new(title)
                            .id_salt("edit_warnings")
                            .show(ui, |ui| {
                                for w in &edits.warnings {
                                    ui.add(egui::Label::new(warning_job(ui, w)).wrap());
                                }
                            });
                    }
                });
            ui.horizontal_wrapped(|ui| {
                let any = !edits.list.is_empty();
                if ui
                    .add_enabled(edits.can_undo(), egui::Button::new("Undo"))
                    .on_hover_text("Undo the last change to the list")
                    .clicked()
                {
                    action = Some(ListAction::Undo);
                }
                // Out of the scrolled part, so a long error never hides it.
                if !failing.is_empty()
                    && ui
                        .button(format!("Drop the failing edits ({})", failing.len()))
                        .on_hover_text("Take them out of the list; save to keep the change")
                        .clicked()
                {
                    action = Some(ListAction::DropFailing);
                }
                if ui
                    .add_enabled(any && edits.errors.is_empty(), egui::Button::new(SAVE.0))
                    .on_hover_text(SAVE.1)
                    .on_disabled_hover_text(if any {
                        "Fix or drop the failing edits first: they may come from another map"
                    } else {
                        "No edits to save yet"
                    })
                    .clicked()
                {
                    action = Some(ListAction::Save);
                }
                if cfg!(target_arch = "wasm32") && ui.button("Open patch…").clicked() {
                    action = Some(ListAction::Open);
                }
            });
            if let Some(saved) = saved {
                ui.weak(saved);
            }
        })
        .map_or(below, |r| r.response.rect.bottom());
    (action, bottom)
}

/// A warning's text in the warning colour, its OSM keys in the weak one.
fn warning_job(ui: &egui::Ui, parts: &[(String, bool)]) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let font = egui::TextStyle::Body.resolve(ui.style());
    for (text, secondary) in parts {
        let color = if *secondary {
            ui.visuals().weak_text_color()
        } else {
            ui.visuals().warn_fg_color
        };
        job.append(text, 0.0, egui::TextFormat::simple(font.clone(), color));
    }
    job
}
