//! The map view: the network mesh, the vehicles, the camera and its input
//! (ADR-0003).
//!
//! All world drawing lives here, so moving it to a wgpu pipeline later
//! (ADR-0003 Decision §3) stays a local change.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, FontId, Galley, Key, Mesh, Pos2, Rect, Sense, Shape, Ui, Vec2, epaint,
    pos2,
};
use rusthour_api::{Network, NodeId, Placement, Point, RoadId, VehicleSnapshot};

use crate::camera::{Camera, LANE_WIDTH_M};
use crate::colors::{self, ColorBy};
use crate::inspect::{Inspector, View};
use crate::labels::{self, Candidate};
use crate::marks;
use crate::traffic::{self, Traffic};

/// Road and intersection fill: at least 3:1 against both egui themes' panel
/// backgrounds (ADR-0003 accessibility minimum).
pub(crate) const ROAD_COLOR: Color32 = Color32::from_gray(0x8a);
/// Roads with stuck removals are drawn over in this red.
const HOT_ROAD_COLOR: Color32 = Color32::from_rgb(0xe0, 0x20, 0x20);
/// Width of the hot-road overlay, in screen points.
const HOT_ROAD_WIDTH_PT: f32 = 4.0;
/// Edited roads and junctions are marked in this green, dashed, apart from
/// the solid red of stuck removals and the outline of the selection.
const EDITED_COLOR: Color32 = Color32::from_rgb(0x22, 0xc5, 0x5e);
/// Drawn width of a car, in meters; other classes have their own.
pub const VEHICLE_WIDTH_M: f32 = 1.8;
/// Smallest drawn vehicle, in screen points, so traffic stays visible when
/// zoomed out.
pub const MIN_VEHICLE_PT: Vec2 = Vec2::new(4.0, 3.0);
/// Widest a lane gets at full zoom, in screen points, so a vehicle never
/// fills the screen (ADR-0005 §9).
const MAX_LANE_PT: f32 = 100.0;
/// Lane dividers show from this zoom, in screen points per meter.
const DIVIDERS_FROM_SCALE: f32 = 2.0;
/// Keyboard pan speed, in screen points per second.
const KEY_PAN_SPEED: f32 = 600.0;
/// Zoom per `+`/`-` press.
const KEY_ZOOM_STEP: f32 = 1.5;
/// Zoom per screen point of scrolling: ×1.2 per native wheel notch (40
/// points), fine enough not to overshoot; trackpads scroll in smaller steps.
const SCROLL_ZOOM_PER_POINT: f32 = 0.004_558; // ln(1.2) / 40
/// Room left around the map by "fit": keeps it clear of the overlays at the
/// top and bottom corners.
const FIT_PADDING: Vec2 = Vec2::new(8.0, 40.0);
/// A focused road is shown with this much around it (m).
const FOCUS_MARGIN_M: f32 = 100.0;

/// Keys bound in the map view, for the `?` help: (keys, action).
pub const SHORTCUTS: &[(&str, &str)] = &[
    (
        "Drag (left, Shift + left or middle button), arrow keys, WASD",
        "Pan",
    ),
    ("Scroll, pinch, + / -", "Zoom"),
    (
        "Click, tap",
        "Select a vehicle or road (in edit mode a junction or road); again on the spot for \
         the next one",
    ),
    ("C", "Follow the selected vehicle"),
    ("Home, F, 0", "Fit the map"),
    ("Space", "Play or pause"),
    (".", "Step once (pauses)"),
    ("F3", "Show or hide frame times"),
    ("?", "Show or close this list"),
    ("Esc", "Close this list, else clear the selection"),
];

/// The network mesh and vehicles, plus the camera looking at them.
pub struct World {
    /// Places snapshot vehicles on the drawn roads.
    placement: Placement,
    /// Roads and intersections in world meters, `y` negated so that
    /// [`Camera::mesh_transform`] (scale + translation) maps it to the screen.
    mesh: Mesh,
    /// World bounds of the drawn network plus a margin, `y` north.
    bounds: Rect,
    /// `None` until the first frame, and after "fit": then fit to the viewport.
    camera: Option<Camera>,
    /// World area to show instead of the whole map when the camera is next set.
    focus: Option<Rect>,
    /// Street-name label candidates, found once per map.
    pub labels: Vec<Candidate>,
    /// Laid-out label text, per candidate, made when first needed; valid for
    /// `galleys_ppp` pixels per point.
    galleys: Vec<Option<Arc<Galley>>>,
    galleys_ppp: f32,
    /// Each road's drawn center line (world), twins shifted, for picking.
    lines: Vec<Vec<Point>>,
    /// Whether the pointer is a finger: taps pick with a wider radius.
    touch: bool,
    /// Lane dividers, in the same space as `mesh`.
    dividers: Mesh,
    /// Signs at road ends, drawn when zoomed in.
    signs: Vec<marks::Sign>,
    /// What the vehicle colour shows.
    pub color_by: ColorBy,
    /// Roads and junctions the running edits touch.
    pub edited: (Vec<RoadId>, Vec<NodeId>),
}

impl World {
    /// Tessellates `network` once.
    pub fn new(network: &Network) -> Self {
        let placement = Placement::new(network);
        let mesh = build_mesh(network, &placement);
        let b = mesh.calc_bounds();
        let bounds = if b.is_finite() {
            Rect::from_min_max(pos2(b.min.x, -b.max.y), pos2(b.max.x, -b.min.y))
                .expand(2.0 * LANE_WIDTH_M)
        } else {
            // Empty network: any non-degenerate view will do.
            Rect::from_center_size(Pos2::ZERO, Vec2::splat(100.0))
        };
        let labels = labels::candidates(network);
        let lines: Vec<_> = (0..network.roads.len())
            .map(|i| drawn_line(&placement, i))
            .collect();
        Self {
            dividers: marks::build_dividers(network, &lines),
            signs: marks::signs(network),
            lines,
            touch: false,
            placement,
            mesh,
            bounds,
            camera: None,
            focus: None,
            galleys: vec![None; labels.len()],
            galleys_ppp: 0.0,
            labels,
            color_by: ColorBy::default(),
            edited: (Vec::new(), Vec::new()),
        }
    }

    /// Tessellates an edited `network`, keeping the view.
    pub fn rebuild(&mut self, network: &Network) {
        let old = std::mem::replace(self, Self::new(network));
        (self.camera, self.touch, self.color_by) = (old.camera, old.touch, old.color_by);
    }

    /// Resets the view to show the whole map.
    pub fn fit(&mut self) {
        self.camera = None;
        self.focus = None;
    }

    /// Shows `road` and about [`FOCUS_MARGIN_M`] around it on the next frame.
    pub fn focus_road(&mut self, road: RoadId) {
        let points: Vec<_> = self.lines[road.0 as usize]
            .iter()
            .map(|&p| to_mesh(p))
            .map(|m| pos2(m.x, -m.y))
            .collect();
        self.focus = Some(Rect::from_points(&points).expand(FOCUS_MARGIN_M));
        self.camera = None;
    }

    /// The world point at the view center, once shown.
    #[cfg(test)]
    pub fn camera_center(&self) -> Option<Pos2> {
        self.camera.map(|c| c.center)
    }

    /// Draws the map and `traffic`'s vehicles, signals and roads with stuck
    /// removals into the remaining space of `ui` and handles pan/zoom.
    pub fn show(&mut self, ui: &mut Ui, traffic: &Traffic, inspect: &mut Inspector) {
        let (vehicles, ahead_s) = (&traffic.snapshot, traffic.ahead_s());
        // A click is a release without movement, so a pan never selects.
        let (viewport, response) =
            ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if viewport.width() < 1.0 || viewport.height() < 1.0 {
            return; // e.g. a minimized window: a zero scale would poison the camera
        }
        let padded = viewport.shrink2(FIT_PADDING);
        let padded = if padded.is_positive() {
            padded
        } else {
            viewport
        };
        let fit = Camera::fit(self.bounds, padded);
        let camera = self
            .camera
            .get_or_insert_with(|| self.focus.map_or(fit, |f| Camera::fit(f, padded)));
        // Zoom out to "whole map fits", in to a lane MAX_LANE_PT wide.
        let max_scale = MAX_LANE_PT / LANE_WIDTH_M;

        let keyboard = !ui.ctx().egui_wants_keyboard_input();
        // Left drag (also with Shift) and middle drag pan; right drag is kept
        // free for later tools. Read outside `ui.input`: `drag_delta` locks
        // the context too, and nesting the locks deadlocks.
        let drag = if response.dragged_by(egui::PointerButton::Primary)
            || response.dragged_by(egui::PointerButton::Middle)
        {
            response.drag_delta()
        } else {
            Vec2::ZERO
        };
        let (pan, zoom, anchor, keys_held, fit_key) = ui.input(|i| {
            self.touch = is_touch(i, self.touch);
            // Ctrl/Cmd/Alt combinations belong to egui and the browser (UI zoom).
            let keyboard =
                keyboard && !(i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt);
            let mut pan = Vec2::ZERO;
            let mut zoom = 1.0;
            let mut anchor = viewport.center();
            if let Some(touch) = i.multi_touch() {
                pan += touch.translation_delta;
                zoom *= touch.zoom_delta;
                anchor = touch.center_pos;
            } else {
                pan += drag;
                if response.hovered() {
                    // Ctrl/Cmd+scroll and trackpad pinch arrive as zoom_delta,
                    // plain scrolling (mouse wheel or two fingers) as scroll.
                    zoom *=
                        i.zoom_delta() * (i.smooth_scroll_delta.y * SCROLL_ZOOM_PER_POINT).exp();
                    anchor = i.pointer.hover_pos().unwrap_or(anchor);
                }
            }
            let (keys_held, fit_key) = if keyboard {
                view_keys(i, &mut pan, &mut zoom, &mut anchor, viewport.center())
            } else {
                (false, false)
            };
            (pan, zoom, anchor, keys_held, fit_key)
        });
        if fit_key {
            *camera = fit;
        }
        let mut view = View {
            placement: &self.placement,
            network: traffic.network(),
            lines: &self.lines,
            vehicles,
            ahead_s,
            camera: *camera,
            viewport,
        };
        if let Some(target) = inspect.follow(pan, fit_key, inspect.target(&view)) {
            // Zoom around the vehicle, then keep it centered.
            let anchor = camera.world_to_screen(viewport, target);
            camera.zoom_around(viewport, anchor, zoom, fit.scale, max_scale);
            camera.center = target;
        } else {
            camera.pan(pan);
            // Also re-applies the clamp after a window resize.
            camera.zoom_around(viewport, anchor, zoom, fit.scale, max_scale);
        }
        view.camera = *camera;
        if response.clicked()
            && let Some(click) = response.interact_pointer_pos()
        {
            inspect.tap(&view, click, self.touch);
        }
        if keys_held {
            ui.ctx().request_repaint();
        }

        let painter = ui.painter_at(viewport);
        let camera = *camera;
        let hovered = self.draw_roads(&painter, traffic, (camera, viewport), response.hover_pos());
        let (by, dark, network) = (self.color_by, ui.visuals().dark_mode, traffic.network());
        let color = |i| by.color(dark, vehicles, i, network);
        painter.add(Shape::mesh(
            self.vehicle_mesh(vehicles, ahead_s, camera, viewport, color),
        ));
        inspect.draw(&painter, &view, ui.visuals());
        self.draw_labels(&painter, camera, viewport, ui.visuals());
        marks::draw_scale_bar(&painter, camera.scale, viewport, ui.visuals());
        colors::draw_legend(&painter, viewport, ui.visuals(), &by.legend(dark));
        if let Some(text) = hovered.and_then(|r| marks::signal_text(&traffic.signals, r)) {
            response.on_hover_text_at_pointer(format!("Signal: {text}"));
        }
    }

    /// Roads, lane dividers, hot roads, signal bars and signs; returns the
    /// road whose signal is under `hover`.
    fn draw_roads(
        &self,
        painter: &egui::Painter,
        traffic: &Traffic,
        (camera, viewport): (Camera, Rect),
        hover: Option<Pos2>,
    ) -> Option<RoadId> {
        // egui copies every mesh it paints and re-uploads the vertex buffer each
        // frame anyway; only ADR-0003's custom-pipeline fallback (static vertex
        // buffer, camera uniform) avoids that. Frame times on bensheim-5km
        // are measured in M1.8.
        let mut mesh = self.mesh.clone();
        mesh.transform(camera.mesh_transform(viewport));
        painter.add(Shape::mesh(mesh));
        if camera.scale >= DIVIDERS_FROM_SCALE {
            let mut dividers = self.dividers.clone();
            dividers.transform(camera.mesh_transform(viewport));
            painter.add(Shape::mesh(dividers));
        }
        draw_hot_roads(painter, camera, viewport, &self.lines, &traffic.stuck_roads);
        self.draw_edited(painter, traffic.network(), camera, viewport);
        let marks = marks::Marks {
            placement: &self.placement,
            network: traffic.network(),
            camera,
            viewport,
        };
        marks.signs(painter, &self.signs);
        let time_scale = marks::signal_time_scale(
            traffic.pacer.scale(),
            traffic.pacer.achieved_scale(),
            traffic.pacer.is_paused(),
        );
        marks.signals(painter, &traffic.signals, time_scale, hover)
    }

    /// Dashes along the edited roads and circles round the edited junctions.
    fn draw_edited(
        &self,
        painter: &egui::Painter,
        network: &Network,
        camera: Camera,
        viewport: Rect,
    ) {
        let to_screen = camera.mesh_transform(viewport);
        let stroke = egui::Stroke::new(3.0, EDITED_COLOR);
        for road in &self.edited.0 {
            let line: Vec<Pos2> = (self.lines[road.0 as usize].iter())
                .map(|&p| to_screen * to_mesh(p))
                .collect();
            painter.extend(Shape::dashed_line(&line, stroke, 8.0, 5.0));
        }
        for node in &self.edited.1 {
            let at = to_screen * to_mesh(network.nodes[node.0 as usize].position);
            let radius = (2.0 * LANE_WIDTH_M * camera.scale).max(8.0);
            painter.circle_stroke(at, radius, stroke);
        }
    }

    /// One mesh for all vehicles on screen, in screen points.
    fn vehicle_mesh(
        &self,
        vehicles: &VehicleSnapshot,
        ahead_s: f32,
        camera: Camera,
        viewport: Rect,
        color: impl Fn(usize) -> Color32,
    ) -> Mesh {
        let to_screen = camera.mesh_transform(viewport);
        let mut mesh = Mesh::default();
        mesh.reserve_vertices(4 * vehicles.len());
        mesh.reserve_triangles(2 * vehicles.len());
        for i in 0..vehicles.len() {
            let (front, dir) = vehicle_pose(&self.placement, vehicles, i, ahead_s);
            let front = to_screen * front;
            let length = (vehicles.length_m[i] * camera.scale).max(MIN_VEHICLE_PT.x);
            if !viewport.expand(length).contains(front) {
                continue;
            }
            // Snapshots without classes (older servers) draw cars.
            let width_m = vehicles
                .class
                .get(i)
                .map_or(VEHICLE_WIDTH_M, |c| c.width_m());
            let width = (width_m * camera.scale).max(MIN_VEHICLE_PT.y);
            #[expect(clippy::cast_possible_truncation, reason = "far below u32::MAX")]
            let base = mesh.vertices.len() as u32;
            let color = color(i);
            for corner in vehicle_quad(front, dir, length, width) {
                mesh.colored_vertex(corner, color);
            }
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        }
        mesh
    }

    /// Street names, with a halo for contrast over roads (ADR-0003).
    fn draw_labels(
        &mut self,
        painter: &egui::Painter,
        camera: Camera,
        viewport: Rect,
        visuals: &egui::Visuals,
    ) {
        let ppp = painter.pixels_per_point();
        #[expect(clippy::float_cmp, reason = "any change invalidates the layout")]
        if ppp != self.galleys_ppp {
            self.galleys.fill(None);
            self.galleys_ppp = ppp;
        }
        let font = FontId::proportional(labels::FONT_SIZE);
        let (labels, galleys) = (&self.labels, &mut self.galleys);
        let placed = labels::place(labels, &camera, viewport, |i| {
            galleys[i]
                .get_or_insert_with(|| {
                    painter.layout_no_wrap(
                        labels[i].text.clone(),
                        font.clone(),
                        Color32::PLACEHOLDER,
                    )
                })
                .size()
        });
        let (text, halo) = (visuals.strong_text_color(), visuals.extreme_bg_color);
        for p in placed {
            let (galley, angle) = (
                galleys[p.index].clone().expect("laid out by place"),
                labels[p.index].angle,
            );
            // `pos` is the unrotated text's top-left corner; it turns about its center.
            let shape = |center: Pos2, color| {
                epaint::TextShape::new(center - galley.size() / 2.0, galley.clone(), color)
                    .with_angle_and_anchor(angle, Align2::CENTER_CENTER)
            };
            for offset in HALO_OFFSETS {
                painter.add(shape(p.center + offset, halo));
            }
            painter.add(shape(p.center, text));
        }
    }
}

/// Whether the pointer is a finger: a touch event says yes, a mouse move without one no.
fn is_touch(i: &egui::InputState, was: bool) -> bool {
    if i.events
        .iter()
        .any(|e| matches!(e, egui::Event::Touch { .. }))
    {
        true
    } else if i
        .events
        .iter()
        .any(|e| matches!(e, egui::Event::PointerMoved(_)))
    {
        false
    } else {
        was
    }
}

/// Adds the keyboard's pan and zoom; returns whether pan keys are held and
/// whether "fit" was pressed.
fn view_keys(
    i: &egui::InputState,
    pan: &mut Vec2,
    zoom: &mut f32,
    anchor: &mut Pos2,
    center: Pos2,
) -> (bool, bool) {
    let fit_key = [Key::Home, Key::F, Key::Num0]
        .iter()
        .any(|&k| i.key_pressed(k));
    let mut keys_held = false;
    for (keys, dir) in [
        ([Key::ArrowLeft, Key::A], egui::vec2(1.0, 0.0)),
        ([Key::ArrowRight, Key::D], egui::vec2(-1.0, 0.0)),
        ([Key::ArrowUp, Key::W], egui::vec2(0.0, 1.0)),
        ([Key::ArrowDown, Key::S], egui::vec2(0.0, -1.0)),
    ] {
        if keys.iter().any(|&k| i.key_down(k)) {
            *pan += dir * KEY_PAN_SPEED * i.stable_dt;
            keys_held = true;
        }
    }
    if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
        *zoom *= KEY_ZOOM_STEP;
        *anchor = center;
    }
    if i.key_pressed(Key::Minus) {
        *zoom /= KEY_ZOOM_STEP;
        *anchor = center;
    }
    (keys_held, fit_key)
}

/// Tints the roads with stuck removals, redder the more they have.
fn draw_hot_roads(
    painter: &egui::Painter,
    camera: Camera,
    viewport: Rect,
    lines: &[Vec<Point>],
    hot: &[(RoadId, u32)],
) {
    let to_screen = camera.mesh_transform(viewport);
    let max = hot.iter().map(|&(_, n)| n).max().unwrap_or(0);
    let [r, g, b, _] = HOT_ROAD_COLOR.to_array();
    for &(road, n) in hot {
        // The line the road is drawn on, so a twin's jam shows on its own direction.
        let line = lines[road.0 as usize]
            .iter()
            .map(|&p| to_screen * to_mesh(p))
            .collect();
        let color = Color32::from_rgba_unmultiplied(r, g, b, traffic::hot_road_alpha(n, max));
        painter.add(Shape::line(
            line,
            egui::Stroke::new(HOT_ROAD_WIDTH_PT, color),
        ));
    }
}

/// Road `i`'s points and how far right of each the middle of its lanes lies,
/// as `placement` puts them: right of a twin's shared line, around pockets.
fn center_line(placement: &Placement, i: usize) -> (Vec<Point>, Vec<f64>) {
    let id = RoadId(u32::try_from(i).expect("road ids are u32"));
    placement.center_line(id, LANE_WIDTH_M).into_iter().unzip()
}

/// Road `i`'s drawn center line (world), the middle of its lanes.
fn drawn_line(placement: &Placement, i: usize) -> Vec<Point> {
    let (points, right) = center_line(placement, i);
    shifted_by(&points, &right)
}

/// A one-point outline around label text, drawn under it.
const HALO_OFFSETS: [Vec2; 8] = [
    Vec2::new(-1.0, -1.0),
    Vec2::new(0.0, -1.0),
    Vec2::new(1.0, -1.0),
    Vec2::new(-1.0, 0.0),
    Vec2::new(1.0, 0.0),
    Vec2::new(-1.0, 1.0),
    Vec2::new(0.0, 1.0),
    Vec2::new(1.0, 1.0),
];

/// Front bumper position and unit heading of vehicle `i` in mesh space (`y`
/// down), moved `ahead_s` seconds along its road and clamped to it.
pub fn vehicle_pose(
    placement: &Placement,
    vehicles: &VehicleSnapshot,
    i: usize,
    ahead_s: f32,
) -> (Pos2, Vec2) {
    let offset = vehicles.offset_m[i] + vehicles.speed_mps[i] * ahead_s;
    let (front, [hx, hy]) = placement.place(
        vehicles.road[i],
        // Slides during a lane change; at speed the 2 s fade is just short.
        f32::from(vehicles.lane[i]) + vehicles.lane_shift[i],
        offset,
        LANE_WIDTH_M,
    );
    (to_mesh(front), Vec2::new(hx, -hy))
}

/// Corners of a vehicle `length` long behind `front` along the unit `dir`
/// and `width` wide, in drawing order, in any space where `dir` is unit.
// shortcut: the body is straight, so on a sharp bend its rear leaves the lane
// by a few decimeters; place the rear bumper too if that shows.
pub fn vehicle_quad(front: Pos2, dir: Vec2, length: f32, width: f32) -> [Pos2; 4] {
    let side = dir.rot90() * (width / 2.0);
    let rear = front - dir * length;
    [front + side, front - side, rear - side, rear + side]
}

/// `points` moved `dist` meters to the right of their direction, keeping that
/// distance from each segment at corners (`y` north).
pub fn shifted(points: &[Point], dist: f64) -> Vec<Point> {
    shifted_by(points, &vec![dist; points.len()])
}

/// As [`shifted`], each point by its own distance in `dists`.
pub fn shifted_by(points: &[Point], dists: &[f64]) -> Vec<Point> {
    let right = |p0: Point, p1: Point| {
        let len = (p1.x - p0.x).hypot(p1.y - p0.y);
        ((p1.y - p0.y) / len, -(p1.x - p0.x) / len)
    };
    let segments: Vec<_> = points.windows(2).map(|w| right(w[0], w[1])).collect();
    points
        .iter()
        .enumerate()
        .zip(dists)
        .map(|((i, p), &dist)| {
            let before = segments[i.saturating_sub(1)];
            let after = segments[i.min(segments.len() - 1)];
            let (mx, my) = (before.0 + after.0, before.1 + after.1);
            let sum = mx.hypot(my);
            if sum < 1e-6 {
                // A full reversal: no corner direction; keep the first side.
                return Point {
                    x: p.x + before.0 * dist,
                    y: p.y + before.1 * dist,
                };
            }
            // Miter length dist / cos(half the turn), limited at hairpins.
            let k = dist / sum * (2.0 / sum.max(1.0));
            Point {
                x: p.x + mx * k,
                y: p.y + my * k,
            }
        })
        .collect()
}

/// Mesh position of a world point: `y` negated (see [`World::mesh`]).
// f32 keeps millimeter precision across a few kilometers of local frame.
#[expect(clippy::cast_possible_truncation, reason = "local frame, meters")]
pub fn to_mesh(p: Point) -> Pos2 {
    pos2(p.x as f32, -p.y as f32)
}

/// Tessellates roads as bands with round ends, one lane width per lane, in
/// world meters. Roads with a twin are drawn right of their shared line, as
/// `placement` puts their lanes (ADR-0004 §3), with any median between.
pub fn build_mesh(network: &Network, placement: &Placement) -> Mesh {
    let options = epaint::TessellationOptions {
        // Feathering and pixel rounding work in screen pixels, but this mesh
        // is in meters. shortcut: edges are not anti-aliased; enable MSAA or
        // tessellate per zoom level if that looks too rough.
        feathering: false,
        prerasterized_discs: false,
        round_line_segments_to_pixels: false,
        round_rects_to_pixels: false,
        ..Default::default()
    };
    // "Pixels per point" here means per meter; 4 makes discs round enough.
    let mut tessellator = epaint::Tessellator::new(4.0, options, [1, 1], vec![]);
    let mut mesh = Mesh::default();

    for (i, road) in network.roads.iter().enumerate() {
        let width = f32::from(road.lanes) * LANE_WIDTH_M;
        let (points, right) = center_line(placement, i);
        let half = f64::from(width) / 2.0;
        // The lanes, and a twin's median up to the shared line, if any.
        let inner: Vec<_> = right.iter().map(|r| (r - half).min(0.0)).collect();
        let outer: Vec<_> = right.iter().map(|r| r + half).collect();
        strip(
            &shifted_by(&points, &inner),
            &shifted_by(&points, &outer),
            &mut mesh,
        );
        let line: Vec<_> = shifted_by(&points, &right)
            .into_iter()
            .map(to_mesh)
            .collect();
        // Round ends, each as wide as its own road, fill the corners at
        // junctions; a disc per node as wide as its widest road bulged past
        // narrower ones and one-way roads (M2 trial).
        for end in [line[0], line[line.len() - 1]] {
            tessellator.tessellate_shape(
                Shape::circle_filled(end, width / 2.0, ROAD_COLOR),
                &mut mesh,
            );
        }
    }
    mesh
}

/// Fills the band between the polylines `left` and `right` (world, same
/// length) in road color.
fn strip(left: &[Point], right: &[Point], mesh: &mut Mesh) {
    #[expect(clippy::cast_possible_truncation, reason = "far below u32::MAX")]
    let base = mesh.vertices.len() as u32;
    for (&l, &r) in left.iter().zip(right) {
        mesh.colored_vertex(to_mesh(l), ROAD_COLOR);
        mesh.colored_vertex(to_mesh(r), ROAD_COLOR);
    }
    for k in (0u32..).step_by(2).take(left.len() - 1) {
        let b = base + k;
        mesh.add_triangle(b, b + 1, b + 2);
        mesh.add_triangle(b + 1, b + 3, b + 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton};
    use rusthour_api::RoadId;

    /// Runs one frame of `world` with `events`.
    fn frame(ctx: &egui::Context, world: &mut World, events: Vec<Event>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        let traffic = Traffic::new(crate::demo::map().network).expect("valid");
        let mut out = ctx.run_ui(input, |ui| {
            world.show(ui, &traffic, &mut Inspector::default());
        });
        out.textures_delta.clear();
    }

    /// World meters the view center moves when dragging 80 points right.
    fn drag(button: PointerButton, modifiers: Modifiers) -> f32 {
        let ctx = egui::Context::default();
        let mut world = World::new(&crate::demo::map().network);
        let p = pos2(400.0, 300.0);
        frame(&ctx, &mut world, vec![Event::PointerMoved(p)]);
        let before = world.camera.expect("set on the first frame").center;
        let press = Event::PointerButton {
            pos: p,
            button,
            pressed: true,
            modifiers,
        };
        frame(&ctx, &mut world, vec![press]);
        for dx in [40.0, 80.0] {
            let moved = Event::PointerMoved(p + egui::vec2(dx, 0.0));
            frame(&ctx, &mut world, vec![moved]);
        }
        world.camera.expect("still set").center.x - before.x
    }

    /// Dragging used to deadlock: `drag_delta` was read inside `ui.input`.
    #[test]
    fn regression_drag_deadlock() {
        // Dragging right moves the view west.
        assert!(drag(PointerButton::Primary, Modifiers::NONE) < -1.0);
    }

    #[test]
    fn shift_left_and_middle_drag_pan_but_right_does_not() {
        for (button, modifiers) in [
            (PointerButton::Primary, Modifiers::SHIFT),
            (PointerButton::Middle, Modifiers::NONE),
        ] {
            // Dragging right moves the view west.
            assert!(drag(button, modifiers) < -1.0, "{button:?} {modifiers:?}");
        }
        assert!(drag(PointerButton::Secondary, Modifiers::NONE).abs() < f32::EPSILON);
    }

    fn east_west(lanes: u8, twin: bool) -> Network {
        let p = |x| Point { x, y: 0.0 };
        let node = |x| rusthour_api::Node {
            position: p(x),
            osm_node: None,
        };
        let road = |from, to, geometry| rusthour_api::Road {
            from_node: rusthour_api::NodeId(from),
            to_node: rusthour_api::NodeId(to),
            geometry,
            speed_limit_mps: 13.9,
            lanes,
            name: None,
            osm: None,
            roundabout: false,
            class: rusthour_api::RoadClass::Unknown,
            priority_road: false,
            end_control: rusthour_api::EndControl::None,
            turn_lanes: vec![],
        };
        let mut roads = vec![road(0, 1, vec![p(0.0), p(100.0)])];
        if twin {
            roads.push(road(1, 0, vec![p(100.0), p(0.0)]));
        }
        Network {
            nodes: vec![node(0.0), node(100.0)],
            roads,
            connections: vec![],
        }
    }

    /// The vehicle body (mesh space, `y` down) for one vehicle on road 0.
    fn body(net: &Network, lane: u8, offset_m: f32, ahead_s: f32) -> [Pos2; 4] {
        shifted_body(net, lane, 0.0, offset_m, ahead_s)
    }

    /// As [`body`], `shift` lanes into a lane change.
    fn shifted_body(net: &Network, lane: u8, shift: f32, offset_m: f32, ahead_s: f32) -> [Pos2; 4] {
        let snap = VehicleSnapshot {
            id: vec![rusthour_api::VehicleId(0)],
            road: vec![RoadId(0)],
            lane: vec![lane],
            lane_shift: vec![shift],
            offset_m: vec![offset_m],
            speed_mps: vec![10.0],
            length_m: vec![4.5],
            ..VehicleSnapshot::default()
        };
        let (front, dir) = vehicle_pose(&Placement::new(net), &snap, 0, ahead_s);
        vehicle_quad(front, dir, 4.5, VEHICLE_WIDTH_M)
    }

    #[test]
    fn vehicles_stay_on_their_lane_of_the_drawn_road() {
        // East-bound, so the drawn road and lane are bands in y (mesh `y` = south).
        // (lanes, twin, lane, band of the lane in mesh y)
        for (lanes, twin, lane, band) in [
            (1, false, 0, -1.75..=1.75),
            (2, false, 0, 0.0..=3.5), // rightmost = south
            (2, false, 1, -3.5..=0.0),
            (1, true, 0, 0.0..=3.5), // twin: right of the shared line
            (2, true, 1, 0.0..=3.5),
            (2, true, 0, 3.5..=7.0),
        ] {
            let net = east_west(lanes, twin);
            for (offset, ahead) in [(4.5, 0.0), (50.0, 0.05), (99.0, 0.09), (100.0, 0.09)] {
                for c in body(&net, lane, offset, ahead) {
                    let what =
                        format!("{lanes} lanes, twin {twin}, lane {lane}, {offset} m: {c:?}");
                    assert!(band.contains(&c.y), "{what}");
                    // Extrapolation is clamped to the road end.
                    assert!((0.0..=100.0 + 1e-3).contains(&c.x), "{what}");
                }
            }
        }
        // The front bumper leads, east.
        let [front, ..] = body(&east_west(1, false), 0, 50.0, 0.0);
        assert!((front.x - 50.0).abs() < 1e-3);
    }

    #[test]
    fn a_lane_change_slides_from_the_old_lane() {
        let net = east_west(2, false);
        // Just moved to lane 1 from lane 0: drawn on lane 0, then halfway.
        assert_eq!(
            shifted_body(&net, 1, -1.0, 50.0, 0.0),
            body(&net, 0, 50.0, 0.0)
        );
        let [front, ..] = shifted_body(&net, 1, -0.5, 50.0, 0.0);
        assert!(front.y.abs() < 1.0, "between the lanes: {front:?}");
    }

    #[test]
    fn zoom_stops_at_100_points_per_lane_and_at_the_whole_map() {
        let ctx = egui::Context::default();
        let mut world = World::new(&crate::demo::map().network);
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut world, vec![]);
        let fit = world.camera.expect("set on the first frame").scale;
        for _ in 0..40 {
            frame(&ctx, &mut world, vec![key(Key::Plus)]);
        }
        let lane_pt = world.camera.expect("set").scale * LANE_WIDTH_M;
        assert!((95.0..=100.0).contains(&lane_pt), "{lane_pt}");
        for _ in 0..40 {
            frame(&ctx, &mut world, vec![key(Key::Minus)]);
        }
        assert!((world.camera.expect("set").scale - fit).abs() < 1e-4);
    }

    #[test]
    fn one_wheel_notch_zooms_by_about_a_fifth() {
        let ctx = egui::Context::default();
        let mut world = World::new(&crate::demo::map().network);
        frame(&ctx, &mut world, vec![]);
        let fit = world.camera.expect("set on the first frame").scale;
        let notch = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        };
        frame(
            &ctx,
            &mut world,
            vec![Event::PointerMoved(Pos2::new(400.0, 300.0)), notch],
        );
        // egui spreads a notch over a few frames.
        for _ in 0..30 {
            frame(&ctx, &mut world, vec![]);
        }
        let step = world.camera.expect("set").scale / fit;
        assert!((1.15..=1.25).contains(&step), "{step}");
    }

    #[test]
    fn road_ends_are_no_wider_than_their_roads() {
        // A one-way road is centered on its line, so are its round ends.
        let net = east_west(1, false);
        let b = build_mesh(&net, &Placement::new(&net)).calc_bounds();
        assert!(b.min.y >= -1.76 && b.max.y <= 1.76, "{b:?}");
        // A twin pair spans both sides of the shared line, each on its own.
        let net = east_west(1, true);
        let b = build_mesh(&net, &Placement::new(&net)).calc_bounds();
        assert!(b.min.y >= -3.51 && b.max.y <= 3.51, "{b:?}");
    }

    #[test]
    fn twin_roads_are_drawn_right_of_their_shared_line() {
        let p = |x, y| Point { x, y };
        // East then north: the shifted line keeps its distance at the corner.
        let s = shifted(&[p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0)], 1.0);
        let close = |a: Point, b: Point| (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9;
        assert!(close(s[0], p(0.0, -1.0)), "{s:?}");
        assert!(close(s[1], p(11.0, -1.0)), "{s:?}");
        assert!(close(s[2], p(11.0, 10.0)), "{s:?}");
    }

    #[test]
    fn demo_mesh_is_plausible() {
        use rusthour_api::{Config, InProcess, Simulation};
        let sim = InProcess::with_network(Config::default(), 0, crate::demo::map().network)
            .expect("the demo network is valid");
        let network = sim.network();
        let mesh = build_mesh(network, &Placement::new(network));
        assert!(mesh.is_valid(), "indices in range");
        let segments: usize = network.roads.iter().map(|r| r.geometry.len() - 1).sum();
        // At least a quad per road segment and a few triangles per round end.
        assert!(mesh.indices.len() / 3 >= 2 * segments + 6 * network.roads.len());
        assert!(mesh.vertices.iter().all(|v| v.pos.is_finite()));

        // Every node lies inside the mesh's bounds (with y flipped back).
        let b = mesh.calc_bounds();
        for n in &network.nodes {
            assert!(b.contains(to_mesh(n.position)));
        }
    }
}
