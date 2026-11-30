//! The roundabout edit (M5.3, ADR-0008 §8): a junction becomes a ring.
//!
//! Geometry uses basic IEEE operations and `sqrt` only, like the core
//! (ADR-0005), so a patched network is the same on every platform.

use std::collections::BTreeSet;

use super::{Attribute, PatchError, PatchWarning, Work};
use crate::refs::{EditId, NodeRef, RoadRef, id as index};
use crate::{Connection, EndControl, Node, NodeId, Point, Road, RoadId};

/// Ring centre-line radius when the edit gives none: a single-lane urban
/// roundabout has an outer diameter of 26–35 m (FGSV Merkblatt für die
/// Anlage von Kreisverkehren 2006; FHWA, NCHRP Report 672), its centre line
/// half a lane inside.
const DEFAULT_RADIUS_M: f64 = 13.0;
/// Radii an edit may ask for, from a mini-roundabout to a large one.
const RADII_M: std::ops::RangeInclusive<f64> = 5.0..=50.0;
/// Most ring lanes; ADR-0009 gates multi-lane rings conservatively.
const MAX_RING_LANES: u8 = 3;
/// Speed limit on the ring: about the design speed of a single-lane
/// roundabout's circulating lane.
const RING_MPS: f64 = 30.0 / 3.6;
/// Shortest an arm may be once shortened to the ring, or a ring road.
const MIN_ROAD_M: f64 = 5.0;
/// Longest chord of the ring's polyline, as a share of the radius (about 23°).
const MAX_CHORD: f64 = 0.4;

/// The roads to or from one neighbour of the junction.
struct Arm {
    /// Roads into the junction, with their geometry cut at the ring.
    entries: Vec<(RoadId, Vec<Point>)>,
    /// Roads out of the junction, likewise.
    exits: Vec<(RoadId, Vec<Point>)>,
    /// Unit vector from the junction to where the arm meets the ring.
    dir: (f64, f64),
    /// The arm's lowest road key, for numbering.
    key: RoadRef,
}

impl<'a> Work<'a> {
    pub(super) fn roundabout(
        &mut self,
        id: &'a EditId,
        junction: &NodeRef,
        recorded: &[RoadRef],
        radius_m: Option<f64>,
        lanes: Option<u8>,
    ) {
        let node = self.node(id, junction);
        let (radius, lanes) = (radius_m.unwrap_or(DEFAULT_RADIUS_M), lanes.unwrap_or(1));
        if !RADII_M.contains(&radius) {
            return self.invalid(id, format!("radius_m must be 5 to 50, got {radius}"));
        }
        if !(1..=MAX_RING_LANES).contains(&lanes) {
            return self.invalid(
                id,
                format!("lanes must be 1 to {MAX_RING_LANES}, got {lanes}"),
            );
        }
        let Some(node) = node else { return };
        let net = &self.net;
        if (net.roads.iter()).any(|r| r.roundabout && (r.from_node == node || r.to_node == node)) {
            return self.invalid(
                id,
                format!(
                    "junction {junction} is on the ring of a roundabout, so it can't become one"
                ),
            );
        }
        let Some(mut arms) = self.arms(id, junction, node, recorded, radius) else {
            return;
        };
        if arms.len() < 3 {
            return self.invalid(
                id,
                format!(
                    "junction {junction} has {} arms; a roundabout needs at least 3",
                    arms.len()
                ),
            );
        }
        // Counter-clockwise from the arm with the lowest key (ADR-0008 §8).
        arms.sort_by(|a, b| pseudo_angle(a.dir).total_cmp(&pseudo_angle(b.dir)));
        let first = (0..arms.len()).min_by_key(|&i| &arms[i].key).unwrap_or(0);
        arms.rotate_left(first);

        let centre = self.net.nodes[node.0 as usize].position;
        let Some((ring_node, ring_road)) = self.add_ring(id, centre, radius, lanes, &arms) else {
            return;
        };
        self.attach(id, junction, node, arms, &ring_node, &ring_road);
        self.refs.delete_node(node, id);
        self.removed.push(node);
    }

    /// Appends the ring's nodes and roads, in order of `n`, and returns
    /// them; `None` after reporting why it can't be built.
    fn add_ring(
        &mut self,
        id: &EditId,
        centre: Point,
        radius: f64,
        lanes: u8,
        arms: &[Arm],
    ) -> Option<(Vec<NodeId>, Vec<RoadId>)> {
        let on_ring = |d: (f64, f64)| Point {
            x: centre.x + radius * d.0,
            y: centre.y + radius * d.1,
        };
        let k = arms.len();
        let rings: Vec<Vec<Point>> = (0..k)
            .map(|i| {
                let (a, b) = (arms[i].dir, arms[(i + 1) % k].dir);
                let mut points = vec![on_ring(a)];
                arc(a, b, &mut |d| points.push(on_ring(d)));
                points
            })
            .collect();
        if let Some(i) = (0..k).find(|&i| length(&rings[i]) < MIN_ROAD_M) {
            self.invalid(
                id,
                format!(
                    "the arms of {} and {} meet the ring {:.1} m apart, less than {MIN_ROAD_M} \
                     m; choose a larger radius_m",
                    arms[i].key,
                    arms[(i + 1) % k].key,
                    length(&rings[i])
                ),
            );
            return None;
        }
        let ring_node = |i: usize| NodeId(index(self.net.nodes.len() + i));
        let ring_road = |i: usize| RoadId(index(self.net.roads.len() + i));
        let (ring_node, ring_road): (Vec<_>, Vec<_>) =
            (0..k).map(|i| (ring_node(i), ring_road(i))).unzip();
        let class = (arms.iter().flat_map(|a| a.entries.iter().chain(&a.exits)))
            .map(|(road, _)| self.net.roads[road.0 as usize].class)
            .max_by_key(|c| c.rank())
            .unwrap_or_default();
        for (i, (arm, geometry)) in arms.iter().zip(rings).enumerate() {
            let n = u16::try_from(i).expect("fewer arms than u16::MAX");
            self.net.nodes.push(Node {
                position: on_ring(arm.dir),
                osm_node: None,
            });
            self.refs.add_node(NodeRef::Created {
                edit: id.clone(),
                n,
            });
            self.net.roads.push(Road {
                from_node: ring_node[i],
                to_node: ring_node[(i + 1) % k],
                geometry,
                speed_limit_mps: RING_MPS,
                lanes,
                name: None,
                osm: None,
                roundabout: true,
                class,
                priority_road: false,
                end_control: EndControl::None,
                turn_lanes: vec![],
            });
            self.refs.add_road(RoadRef::Created {
                edit: id.clone(),
                n,
            });
            self.closed.push(None);
        }
        Some((ring_node, ring_road))
    }

    /// Re-attaches the arms to their ring nodes, entries giving way, and
    /// replaces the movements through `node` by those through the ring.
    fn attach(
        &mut self,
        id: &'a EditId,
        junction: &NodeRef,
        node: NodeId,
        arms: Vec<Arm>,
        ring_node: &[NodeId],
        ring_road: &[RoadId],
    ) {
        let k = arms.len();
        self.net
            .connections
            .retain(|c| self.net.roads[c.from_road.0 as usize].to_node != node);
        let mut dropped = None;
        for (i, arm) in arms.into_iter().enumerate() {
            let (here, into, out_of) = (ring_node[i], ring_road[(i + k - 1) % k], ring_road[i]);
            self.net.connections.push(Connection {
                from_road: into,
                to_road: out_of,
            });
            for (road, geometry) in arm.entries {
                let rd = &mut self.net.roads[road.0 as usize];
                (rd.to_node, rd.geometry) = (here, geometry);
                if matches!(rd.end_control, EndControl::Signals | EndControl::Stop) {
                    dropped = dropped.max(Some(rd.end_control == EndControl::Signals));
                }
                rd.end_control = EndControl::GiveWay;
                if !rd.turn_lanes.is_empty() {
                    rd.turn_lanes.clear();
                    self.warnings.push(PatchWarning::TurnLanesReset {
                        edit: id.clone(),
                        road,
                        key: self.refs.road_ref(road).cloned(),
                    });
                }
                self.set(id, Attribute::Control, road);
                self.net.connections.push(Connection {
                    from_road: road,
                    to_road: out_of,
                });
            }
            for (road, geometry) in arm.exits {
                let rd = &mut self.net.roads[road.0 as usize];
                (rd.from_node, rd.geometry) = (here, geometry);
                self.net.connections.push(Connection {
                    from_road: into,
                    to_road: road,
                });
            }
        }
        if let Some(signals) = dropped {
            self.warnings.push(PatchWarning::ControlDropped {
                edit: id.clone(),
                junction: junction.clone(),
                control: if signals {
                    EndControl::Signals
                } else {
                    EndControl::Stop
                },
            });
        }
    }

    /// The junction's arms with their roads cut at the ring, in no
    /// particular order; `None` after reporting why there are none.
    fn arms(
        &mut self,
        id: &EditId,
        junction: &NodeRef,
        node: NodeId,
        recorded: &[RoadRef],
        radius: f64,
    ) -> Option<Vec<Arm>> {
        let at: Vec<RoadId> = (0u32..)
            .zip(&self.net.roads)
            .filter(|(_, rd)| rd.from_node == node || rd.to_node == node)
            .map(|(i, _)| RoadId(i))
            .collect();
        let mut keys = BTreeSet::new();
        for &road in &at {
            let rd = &self.net.roads[road.0 as usize];
            let Some(key) = self.refs.road_ref(road) else {
                self.invalid(
                    id,
                    format!("road {} at junction {junction} has no OSM key", road.0),
                );
                return None;
            };
            if rd.from_node == rd.to_node {
                self.invalid(id, format!("road {key} loops back to junction {junction}"));
                return None;
            }
            keys.insert(key.clone());
        }
        let recorded: BTreeSet<RoadRef> = recorded.iter().cloned().collect();
        if keys != recorded {
            self.errors.push(PatchError::ArmsChanged {
                edit: id.clone(),
                junction: junction.clone(),
                gone: recorded.difference(&keys).cloned().collect(),
                new: keys.difference(&recorded).cloned().collect(),
            });
            return None;
        }

        let centre = self.net.nodes[node.0 as usize].position;
        let mut arms: Vec<(NodeId, Arm)> = Vec::new();
        for road in at {
            let rd = &self.net.roads[road.0 as usize];
            let entry = rd.to_node == node;
            let neighbour = if entry { rd.from_node } else { rd.to_node };
            let mut points = rd.geometry.clone();
            if !entry {
                points.reverse();
            }
            let key = self.refs.road_ref(road).expect("checked above").clone();
            let i = match arms.iter().position(|(n, _)| *n == neighbour) {
                Some(i) => Some(i),
                None => cut(&points, centre, radius).map(|(_, cut)| {
                    let d = (cut.x - centre.x, cut.y - centre.y);
                    let norm = (d.0 * d.0 + d.1 * d.1).sqrt();
                    arms.push((
                        neighbour,
                        Arm {
                            entries: vec![],
                            exits: vec![],
                            dir: (d.0 / norm, d.1 / norm),
                            key: key.clone(),
                        },
                    ));
                    arms.len() - 1
                }),
            };
            // The arm's first road decides where it meets the ring; the
            // others end there too.
            let kept = i.and_then(|i| {
                let dir = arms[i].1.dir;
                let (mut kept, _) = cut(&points, centre, radius)?;
                let end = Point {
                    x: centre.x + radius * dir.0,
                    y: centre.y + radius * dir.1,
                };
                if kept.last() != Some(&end) {
                    kept.push(end);
                }
                (length(&kept) >= MIN_ROAD_M).then_some((i, kept))
            });
            let Some((i, mut kept)) = kept else {
                self.invalid(
                    id,
                    format!(
                        "road {key} is {:.1} m long; a ring of radius_m {radius} needs the arms to \
                         run at least {:.1} m from the junction",
                        length(&points),
                        radius + MIN_ROAD_M
                    ),
                );
                return None;
            };
            let arm = &mut arms[i].1;
            if !entry {
                kept.reverse();
            }
            if key < arm.key {
                arm.key = key;
            }
            if entry {
                arm.entries.push((road, kept));
            } else {
                arm.exits.push((road, kept));
            }
        }
        Some(arms.into_iter().map(|(_, arm)| arm).collect())
    }
}

/// `points` up to where they first come within `r` of `c`: the points
/// before, and the point on the circle. `None` if they start within `r` or
/// never come that close.
fn cut(points: &[Point], centre: Point, radius: f64) -> Option<(Vec<Point>, Point)> {
    let r2 = radius * radius;
    let inside =
        |p: &Point| (p.x - centre.x) * (p.x - centre.x) + (p.y - centre.y) * (p.y - centre.y) < r2;
    let first_in = points.iter().position(inside).filter(|&i| i > 0)?;
    let (from, to) = (points[first_in - 1], points[first_in]);
    // |from + t·(to − from) − centre| = radius: the smaller root, in [0, 1]
    // as `from` is outside.
    let (fx, fy) = (from.x - centre.x, from.y - centre.y);
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let (qa, qb, qc) = (dx * dx + dy * dy, fx * dx + fy * dy, fx * fx + fy * fy - r2);
    let t = (-qb - (qb * qb - qa * qc).max(0.0).sqrt()) / qa;
    let mut kept = points[..first_in].to_vec();
    if t <= 0.0 {
        kept.pop();
    }
    let at = Point {
        x: from.x + t * dx,
        y: from.y + t * dy,
    };
    Some((kept, at))
}

/// Polyline length.
fn length(points: &[Point]) -> f64 {
    (points.windows(2))
        .map(|w| {
            ((w[1].x - w[0].x) * (w[1].x - w[0].x) + (w[1].y - w[0].y) * (w[1].y - w[0].y)).sqrt()
        })
        .sum()
}

/// Sorts unit vectors counter-clockwise from east, in `[0, 4)`, without
/// trigonometry (ADR-0005 §1).
fn pseudo_angle((x, y): (f64, f64)) -> f64 {
    let p = x / (x.abs() + y.abs());
    if y >= 0.0 { 1.0 - p } else { 3.0 + p }
}

/// Calls `push` with unit vectors along the circle counter-clockwise from
/// `a` (excluded) to `b` (included), at most [`MAX_CHORD`] apart, by
/// halving the arc.
fn arc(a: (f64, f64), b: (f64, f64), push: &mut impl FnMut((f64, f64))) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    if dx * dx + dy * dy <= MAX_CHORD * MAX_CHORD {
        return push(b);
    }
    let (sx, sy) = (a.0 + b.0, a.1 + b.1);
    let norm = (sx * sx + sy * sy).sqrt();
    let mid = if a.0 * b.1 - a.1 * b.0 > 0.0 {
        (sx / norm, sy / norm) // less than half a turn
    } else if norm < 1e-9 {
        (-a.1, a.0) // half a turn
    } else {
        (-sx / norm, -sy / norm) // more than half a turn
    };
    arc(a, mid, push);
    arc(mid, b, push);
}
