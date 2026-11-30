//! Network edits as serializable patches (M5.1, ADR-0008); see [`apply`].

use std::collections::{HashMap, HashSet};
use std::fmt;

mod roundabout;

use serde::{Deserialize, Serialize};

use crate::refs::{EditId, NodeRef, Refs, RoadRef, Unresolved};
use crate::{EndControl, MAX_LANES, Network, NetworkError, NodeId, RoadId, Turns};

/// The map a patch was made on: the `.rhnet` metadata's `area` and
/// `source_date`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapRef {
    /// Area name, e.g. `bensheim-5km`.
    pub area: String,
    /// Date of the OSM extract, `YYYY-MM-DD`.
    pub source_date: String,
}

/// A list of edits, applied in order. In TOML:
///
/// ```toml
/// [map]
/// area = "bensheim-5km"
/// source_date = "2026-11-10"
///
/// [[edit]]
/// kind = "speed_limit"
/// id = "slow-b47"
/// road = { way = 198045888, from_node = 15837308, to_node = 1573379680 }
/// kmh = 30
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    /// The map the patch was made on; a different one gets a warning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<MapRef>,
    /// The edits, in order.
    #[serde(rename = "edit", default)]
    pub edits: Vec<Edit>,
}

/// One change to the network. Each has an `id`, unique across all patches
/// of a run, and addresses its target by stable key (ADR-0008).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// Read through `RawEdit`, which denies unknown fields.
#[serde(tag = "kind", rename_all = "snake_case", try_from = "RawEdit")]
#[non_exhaustive]
pub enum Edit {
    /// Sets the control at the end of every road into a junction: all-way
    /// stop or give-way, signals, or none (right of way by road class).
    JunctionControl {
        /// Edit id.
        id: EditId,
        /// The junction.
        junction: NodeRef,
        /// The new control.
        control: EndControl,
    },
    /// Sets the control at a road's end, for traffic on that road.
    ArmControl {
        /// Edit id.
        id: EditId,
        /// The road.
        road: RoadRef,
        /// The new control.
        control: EndControl,
    },
    /// Sets a road's lane count. Its turn lanes are kept if the count stays
    /// the same, else dropped (with a warning).
    Lanes {
        /// Edit id.
        id: EditId,
        /// The road.
        road: RoadRef,
        /// Lanes, 1 to [`MAX_LANES`].
        lanes: u8,
    },
    /// Sets a road's turn lanes and, from their number, its lane count.
    TurnLanes {
        /// Edit id.
        id: EditId,
        /// The road.
        road: RoadRef,
        /// As OSM `turn:lanes`, lanes left to right: `left|through;right`
        /// ([`Turns::parse_osm_lanes`]).
        turn_lanes: String,
    },
    /// Sets a road's speed limit.
    SpeedLimit {
        /// Edit id.
        id: EditId,
        /// The road.
        road: RoadRef,
        /// The limit in km/h, 1 to 250.
        kmh: f64,
    },
    /// Closes a road: no traffic enters, leaves or starts on it.
    Close {
        /// Edit id.
        id: EditId,
        /// The road (one direction).
        road: RoadRef,
    },
    /// Reopens a road an earlier edit closed.
    Reopen {
        /// Edit id.
        id: EditId,
        /// The road (one direction).
        road: RoadRef,
    },
    /// Replaces a junction with a single-lane roundabout: one ring node per
    /// arm on a circle around it, ring roads between them counter-clockwise,
    /// the arms shortened to the ring and their entries giving way. The ring
    /// nodes are keyed `{ edit = id, n }` from the arm with the lowest road
    /// key, counter-clockwise; ring road `n` runs from ring node `n` to
    /// `n + 1`. The junction itself is removed.
    Roundabout {
        /// Edit id.
        id: EditId,
        /// The junction.
        junction: NodeRef,
        /// The keys of every road into or out of the junction. If the map
        /// has others, the edit fails rather than number the ring anew.
        arms: Vec<RoadRef>,
        /// Radius of the ring's centre line, 5 to 50 m; 13 m if not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radius_m: Option<f64>,
        /// Ring lanes, 1 to 3; 1 if not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lanes: Option<u8>,
    },
}

/// The edit kinds, as patch files name them.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    JunctionControl,
    ArmControl,
    Lanes,
    TurnLanes,
    SpeedLimit,
    Close,
    Reopen,
    Roundabout,
}

/// An edit as read, every field optional: read as a plain table, unlike
/// an internally tagged enum, so a parse error keeps the line of the key
/// it is about (M5 trial, finding 7).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEdit {
    kind: Kind,
    id: EditId,
    junction: Option<NodeRef>,
    road: Option<RoadRef>,
    control: Option<EndControl>,
    lanes: Option<u8>,
    turn_lanes: Option<String>,
    kmh: Option<f64>,
    arms: Option<Vec<RoadRef>>,
    radius_m: Option<f64>,
}

impl TryFrom<RawEdit> for Edit {
    type Error = String;

    fn try_from(mut r: RawEdit) -> Result<Self, String> {
        let name = match r.kind {
            Kind::JunctionControl => "junction_control",
            Kind::ArmControl => "arm_control",
            Kind::Lanes => "lanes",
            Kind::TurnLanes => "turn_lanes",
            Kind::SpeedLimit => "speed_limit",
            Kind::Close => "close",
            Kind::Reopen => "reopen",
            Kind::Roundabout => "roundabout",
        };
        let need = |field: &str| format!("a `{name}` edit needs `{field}`");
        let id = r.id;
        let edit = match r.kind {
            Kind::JunctionControl => Self::JunctionControl {
                id,
                junction: r.junction.take().ok_or_else(|| need("junction"))?,
                control: r.control.take().ok_or_else(|| need("control"))?,
            },
            Kind::ArmControl => Self::ArmControl {
                id,
                road: r.road.take().ok_or_else(|| need("road"))?,
                control: r.control.take().ok_or_else(|| need("control"))?,
            },
            Kind::Lanes => Self::Lanes {
                id,
                road: r.road.take().ok_or_else(|| need("road"))?,
                lanes: r.lanes.take().ok_or_else(|| need("lanes"))?,
            },
            Kind::TurnLanes => Self::TurnLanes {
                id,
                road: r.road.take().ok_or_else(|| need("road"))?,
                turn_lanes: r.turn_lanes.take().ok_or_else(|| need("turn_lanes"))?,
            },
            Kind::SpeedLimit => Self::SpeedLimit {
                id,
                road: r.road.take().ok_or_else(|| need("road"))?,
                kmh: r.kmh.take().ok_or_else(|| need("kmh"))?,
            },
            Kind::Close => Self::Close {
                id,
                road: r.road.take().ok_or_else(|| need("road"))?,
            },
            Kind::Reopen => Self::Reopen {
                id,
                road: r.road.take().ok_or_else(|| need("road"))?,
            },
            Kind::Roundabout => Self::Roundabout {
                id,
                junction: r.junction.take().ok_or_else(|| need("junction"))?,
                arms: r.arms.take().ok_or_else(|| {
                    need("arms")
                        + ": the keys of every road into or out of the junction; the viewer's \
                           \"Save patch\" writes them"
                })?,
                radius_m: r.radius_m.take(),
                lanes: r.lanes.take(),
            },
        };
        let left = [
            ("junction", r.junction.is_some()),
            ("road", r.road.is_some()),
            ("control", r.control.is_some()),
            ("lanes", r.lanes.is_some()),
            ("turn_lanes", r.turn_lanes.is_some()),
            ("kmh", r.kmh.is_some()),
            ("arms", r.arms.is_some()),
            ("radius_m", r.radius_m.is_some()),
        ];
        match left.iter().find(|(_, set)| *set) {
            Some((field, _)) => Err(format!("`{field}` is not a field of a `{name}` edit")),
            None => Ok(edit),
        }
    }
}

impl Edit {
    /// The edit's id.
    #[must_use]
    pub fn id(&self) -> &EditId {
        match self {
            Self::JunctionControl { id, .. }
            | Self::ArmControl { id, .. }
            | Self::Lanes { id, .. }
            | Self::TurnLanes { id, .. }
            | Self::SpeedLimit { id, .. }
            | Self::Close { id, .. }
            | Self::Reopen { id, .. }
            | Self::Roundabout { id, .. } => id,
        }
    }
}

/// What an edit targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A road.
    Road(RoadRef),
    /// A junction.
    Node(NodeRef),
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Road(key) => write!(f, "road {key}"),
            Self::Node(key) => write!(f, "junction {key}"),
        }
    }
}

/// Why patches could not be applied. [`apply`] reports all of them.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum PatchError {
    /// An edit's target is not on this map.
    Unresolved {
        /// The edit.
        edit: EditId,
        /// Its target.
        target: Target,
        /// Why the key did not resolve.
        why: Unresolved,
    },
    /// Two edits have the same id.
    DuplicateEditId {
        /// The id.
        edit: EditId,
    },
    /// An edit's value is out of range, or its target can't take it.
    Invalid {
        /// The edit.
        edit: EditId,
        /// What is wrong.
        reason: String,
    },
    /// The map itself can't be patched: two items share a key.
    Map(NetworkError),
    /// A roundabout edit's junction has other roads than the edit recorded.
    ArmsChanged {
        /// The edit.
        edit: EditId,
        /// The junction.
        junction: NodeRef,
        /// Recorded roads the junction no longer has, in key order.
        gone: Vec<RoadRef>,
        /// Roads at the junction the edit didn't record, in key order.
        new: Vec<RoadRef>,
    },
    /// A patch with failing edits was made for another area; listed first,
    /// as it likely explains the rest.
    OtherArea {
        /// The map the patch names.
        patch: MapRef,
        /// The map it was applied to.
        map: MapRef,
    },
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unresolved {
                edit,
                target,
                why: Unresolved::Deleted { by },
            } => write!(
                f,
                "edit `{edit}` targets {target}, which edit `{by}` removed"
            ),
            Self::Unresolved { edit, target, why } => {
                write!(
                    f,
                    "edit `{edit}` targets {target}, which this map doesn't have"
                )?;
                let near = match why {
                    Unresolved::NotFound { near } if !near.is_empty() => near,
                    _ => return Ok(()),
                };
                let list: Vec<String> = near.iter().map(ToString::to_string).collect();
                let (which, why) = match target {
                    Target::Road(_) => (
                        "of the same way or ending at its nodes",
                        "way split or redrawn",
                    ),
                    Target::Node(_) => (
                        "whose OSM way part ends at it",
                        "junction merged or redrawn",
                    ),
                };
                write!(
                    f,
                    "; roads here {which}: {} (was the {why} since the patch was made? Nothing is \
                     applied until the key is fixed)",
                    list.join(", ")
                )
            }
            Self::DuplicateEditId { edit } => write!(
                f,
                "edit id `{edit}` is used more than once; ids must be unique across all patches"
            ),
            Self::Invalid { edit, reason } => write!(f, "edit `{edit}`: {reason}"),
            Self::Map(e) => write!(f, "the map can't be patched: {e}"),
            Self::ArmsChanged {
                edit,
                junction,
                gone,
                new,
            } => {
                let list = |keys: &[RoadRef]| {
                    let keys: Vec<String> = keys.iter().map(ToString::to_string).collect();
                    if keys.is_empty() {
                        "none".to_owned()
                    } else {
                        keys.join(", ")
                    }
                };
                write!(
                    f,
                    "edit `{edit}` converts junction {junction}, whose roads changed since the \
                     patch was made; gone: {}; new: {}. The ring is numbered by its arms, so \
                     check the junction and update the edit's `arms`",
                    list(gone),
                    list(new)
                )
            }
            Self::OtherArea { patch, map } => write!(
                f,
                "this patch was made for {}; the map is {}, so the roads and junctions its edits \
                 name may not be on it",
                patch.area, map.area
            ),
        }
    }
}

impl std::error::Error for PatchError {}

/// Something [`apply`] did that the user may not expect.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PatchWarning {
    /// A patch was made on another map (area or extract date); targets were
    /// still matched by key.
    OtherMap {
        /// The map the patch names.
        patch: MapRef,
        /// The map it was applied to.
        map: MapRef,
    },
    /// A later edit set the same attribute of the same road; it wins.
    Overrides {
        /// The later edit.
        edit: EditId,
        /// The edit it overrides.
        earlier: EditId,
        /// The attribute, e.g. `speed limit`.
        attribute: &'static str,
        /// The road.
        road: RoadId,
        /// Its key, if it has one.
        key: Option<RoadRef>,
    },
    /// A lane count change dropped a road's turn lanes.
    TurnLanesDropped {
        /// The edit.
        edit: EditId,
        /// The road.
        road: RoadId,
        /// Its key, if it has one.
        key: Option<RoadRef>,
    },
    /// A roundabout replaced the signals or stop signs at a junction with
    /// give-way at its entries.
    ControlDropped {
        /// The roundabout edit.
        edit: EditId,
        /// The junction.
        junction: NodeRef,
        /// What was dropped: [`EndControl::Signals`] if any arm had signals,
        /// else [`EndControl::Stop`].
        control: EndControl,
    },
    /// A roundabout made a road with turn lanes one of its entries; its
    /// lanes are plain lanes now.
    TurnLanesReset {
        /// The roundabout edit.
        edit: EditId,
        /// The road.
        road: RoadId,
        /// Its key, if it has one.
        key: Option<RoadRef>,
    },
    /// Closures cut roads off the part of the map trips use.
    CutOff {
        /// The closing edits that cut them off: those reaching them through
        /// their nodes, directly or over other closed roads.
        edits: Vec<EditId>,
        /// How many roads are cut off.
        count: usize,
        /// Their keys (those that have one), in key order.
        roads: Vec<RoadRef>,
    },
}

impl fmt::Display for PatchWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherMap { patch, map } => write!(
                f,
                "patch made on {} of {}, applied to {} of {}; targets matched by OSM ids",
                patch.area, patch.source_date, map.area, map.source_date
            ),
            Self::Overrides {
                edit,
                earlier,
                attribute,
                road,
                key,
            } => write!(
                f,
                "edit `{edit}` overrides `{earlier}` on the {attribute} of {}",
                Named(*road, key.as_ref())
            ),
            Self::TurnLanesDropped { edit, road, key } => write!(
                f,
                "edit `{edit}` changes the lane count of {}, so its turn lanes are dropped (add \
                 a turn_lanes edit to set new ones)",
                Named(*road, key.as_ref())
            ),
            Self::ControlDropped {
                edit,
                junction,
                control,
            } => {
                let what = if *control == EndControl::Signals {
                    "signals"
                } else {
                    "stop signs"
                };
                write!(
                    f,
                    "edit `{edit}` replaces the {what} at junction {junction} with a roundabout \
                     whose entries give way"
                )
            }
            Self::TurnLanesReset { edit, road, key } => write!(
                f,
                "edit `{edit}` makes {} an entry of a roundabout, so its turn lanes are now \
                 plain lanes",
                Named(*road, key.as_ref())
            ),
            Self::CutOff {
                edits,
                count,
                roads,
            } => {
                const SHOWN: usize = 5;
                let ids: Vec<String> = edits.iter().map(|e| format!("`{e}`")).collect();
                let shown: Vec<String> =
                    roads.iter().take(SHOWN).map(ToString::to_string).collect();
                write!(
                    f,
                    "closing roads ({}) cuts off {count} roads from the rest of the map, so no \
                     trips start, end or pass there: {}",
                    ids.join(", "),
                    shown.join(", ")
                )?;
                if roads.len() > SHOWN {
                    write!(f, " and {} more", roads.len() - SHOWN)?;
                }
                Ok(())
            }
        }
    }
}

/// A road by key, or by id where it has none.
struct Named<'a>(RoadId, Option<&'a RoadRef>);

impl fmt::Display for Named<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.1 {
            Some(key) => write!(f, "road {key}"),
            None => write!(f, "road {} (no OSM key)", self.0.0),
        }
    }
}

/// The attributes edits set, for conflict warnings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Attribute {
    Control,
    Lanes,
    SpeedLimit,
    Open,
}

impl Attribute {
    fn name(self) -> &'static str {
        match self {
            Self::Control => "control",
            Self::Lanes => "lanes",
            Self::SpeedLimit => "speed limit",
            Self::Open => "closure",
        }
    }
}

/// The network being patched and what [`apply`] has seen so far.
struct Work<'a> {
    net: Network,
    refs: Refs,
    closed: Vec<Option<&'a EditId>>,
    /// Nodes edits removed, dropped from `net` once all edits are applied.
    removed: Vec<NodeId>,
    set_by: HashMap<(Attribute, RoadId), &'a EditId>,
    warnings: Vec<PatchWarning>,
    errors: Vec<PatchError>,
}

impl<'a> Work<'a> {
    fn road(&mut self, edit: &EditId, key: &RoadRef) -> Option<RoadId> {
        self.refs
            .road(key)
            .map_err(|why| {
                self.errors.push(PatchError::Unresolved {
                    edit: edit.clone(),
                    target: Target::Road(key.clone()),
                    why,
                });
            })
            .ok()
    }

    fn node(&mut self, edit: &EditId, key: &NodeRef) -> Option<NodeId> {
        self.refs
            .node(key)
            .map_err(|why| {
                self.errors.push(PatchError::Unresolved {
                    edit: edit.clone(),
                    target: Target::Node(key.clone()),
                    why,
                });
            })
            .ok()
    }

    fn invalid(&mut self, edit: &EditId, reason: String) {
        self.errors.push(PatchError::Invalid {
            edit: edit.clone(),
            reason,
        });
    }

    /// Records that `edit` sets `attribute` of `road`, warning if an earlier
    /// edit did.
    fn set(&mut self, edit: &'a EditId, attribute: Attribute, road: RoadId) {
        if let Some(earlier) = self.set_by.insert((attribute, road), edit) {
            self.warnings.push(PatchWarning::Overrides {
                edit: edit.clone(),
                earlier: earlier.clone(),
                attribute: attribute.name(),
                road,
                key: self.refs.road_ref(road).cloned(),
            });
        }
    }

    fn edit(&mut self, edit: &'a Edit) {
        let id = edit.id();
        match edit {
            Edit::JunctionControl {
                junction, control, ..
            } => {
                let Some(node) = self.node(id, junction) else {
                    return;
                };
                let arms: Vec<RoadId> = (0u32..)
                    .zip(&self.net.roads)
                    .filter(|(_, r)| r.to_node == node)
                    .map(|(i, _)| RoadId(i))
                    .collect();
                if arms.is_empty() {
                    return self.invalid(id, format!("no road ends at junction {junction}"));
                }
                for road in arms {
                    self.set(id, Attribute::Control, road);
                    self.net.roads[road.0 as usize].end_control = *control;
                }
            }
            Edit::ArmControl { road, control, .. } => {
                if let Some(road) = self.road(id, road) {
                    self.set(id, Attribute::Control, road);
                    self.net.roads[road.0 as usize].end_control = *control;
                }
            }
            Edit::Lanes { road, lanes, .. } => {
                let road = self.road(id, road);
                if !(1..=MAX_LANES).contains(lanes) {
                    return self
                        .invalid(id, format!("lanes must be 1 to {MAX_LANES}, got {lanes}"));
                }
                if let Some(road) = road {
                    self.set(id, Attribute::Lanes, road);
                    let r = &mut self.net.roads[road.0 as usize];
                    if r.lanes != *lanes && !r.turn_lanes.is_empty() {
                        r.turn_lanes.clear();
                        self.warnings.push(PatchWarning::TurnLanesDropped {
                            edit: id.clone(),
                            road,
                            key: self.refs.road_ref(road).cloned(),
                        });
                    }
                    self.net.roads[road.0 as usize].lanes = *lanes;
                }
            }
            Edit::TurnLanes {
                road, turn_lanes, ..
            } => {
                let road = self.road(id, road);
                let turns = Turns::parse_osm_lanes(turn_lanes)
                    .filter(|t| t.len() <= usize::from(MAX_LANES));
                let Some(turns) = turns else {
                    return self.invalid(
                        id,
                        format!(
                            "turn_lanes `{turn_lanes}` must list 1 to {MAX_LANES} lanes left to \
                             right, separated by `|`, each made of left, through, right or \
                             reverse joined by `;` (as OSM turn:lanes)"
                        ),
                    );
                };
                if let Some(road) = road {
                    self.set(id, Attribute::Lanes, road);
                    let r = &mut self.net.roads[road.0 as usize];
                    r.lanes = u8::try_from(turns.len()).expect("at most MAX_LANES");
                    r.turn_lanes = turns;
                }
            }
            Edit::SpeedLimit { road, kmh, .. } => {
                let road = self.road(id, road);
                if !(1.0..=250.0).contains(kmh) {
                    return self.invalid(id, format!("kmh must be 1 to 250, got {kmh}"));
                }
                if let Some(road) = road {
                    self.set(id, Attribute::SpeedLimit, road);
                    self.net.roads[road.0 as usize].speed_limit_mps = kmh / 3.6;
                }
            }
            Edit::Close { road, .. } | Edit::Reopen { road, .. } => {
                if let Some(road) = self.road(id, road) {
                    self.set(id, Attribute::Open, road);
                    self.closed[road.0 as usize] = matches!(edit, Edit::Close { .. }).then_some(id);
                }
            }
            Edit::Roundabout {
                junction,
                arms,
                radius_m,
                lanes,
                ..
            } => self.roundabout(id, junction, arms, *radius_m, *lanes),
        }
    }

    /// Drops the nodes edits removed from the network, renumbering the rest.
    fn drop_removed_nodes(&mut self) {
        if self.removed.is_empty() {
            return;
        }
        let mut keep = vec![true; self.net.nodes.len()];
        for n in &self.removed {
            keep[n.0 as usize] = false;
        }
        let mut new_id = Vec::with_capacity(keep.len());
        let mut next = 0;
        for &k in &keep {
            new_id.push(NodeId(next));
            next += u32::from(k);
        }
        let mut k = keep.iter();
        self.net.nodes.retain(|_| *k.next().unwrap_or(&true));
        for r in &mut self.net.roads {
            r.from_node = new_id[r.from_node.0 as usize];
            r.to_node = new_id[r.to_node.0 as usize];
        }
        self.refs.retain_nodes(&keep);
    }

    /// Takes closed roads out of traffic: no movements into or out of them,
    /// and no signal phase for them. Warns about roads that leaves without
    /// routes.
    fn close_roads(&mut self, base: &Network) {
        let is_closed = |r: RoadId| self.closed[r.0 as usize].is_some();
        if self.closed.iter().all(Option::is_none) {
            return;
        }
        let closed = &self.closed;
        self.net.connections.retain(|c| {
            closed[c.from_road.0 as usize].is_none() && closed[c.to_road.0 as usize].is_none()
        });
        for (r, by) in self.net.roads.iter_mut().zip(closed) {
            if by.is_some() {
                r.end_control = EndControl::None;
            }
        }
        let (Ok(before), Ok(after)) = (routable(base), routable(&self.net)) else {
            return; // invalid edits; building the simulation reports them
        };
        let cut: Vec<RoadId> = (before.difference(&after).copied())
            .filter(|&r| !is_closed(r))
            .collect();
        if cut.is_empty() {
            return;
        }
        // The closures that cut: those reaching the cut-off roads through
        // their nodes, directly or over other closed roads.
        // shortcut: a closure inside the cut-off part is named too, though it
        // only cuts with the others; reroute per closure if that misleads.
        let mut at: HashSet<NodeId> = (cut.iter())
            .flat_map(|&r| {
                let r = &self.net.roads[r.0 as usize];
                [r.from_node, r.to_node]
            })
            .collect();
        let mut cutting = vec![false; self.net.roads.len()];
        loop {
            let before = at.len();
            for (i, r) in self.net.roads.iter().enumerate() {
                if self.closed[i].is_some()
                    && (at.contains(&r.from_node) || at.contains(&r.to_node))
                {
                    cutting[i] = true;
                    at.extend([r.from_node, r.to_node]);
                }
            }
            if at.len() == before {
                break;
            }
        }
        let mut edits: Vec<EditId> = Vec::new();
        for (by, _) in self.closed.iter().zip(&cutting).filter(|(_, c)| **c) {
            let by = by.expect("closed");
            if !edits.contains(by) {
                edits.push(by.clone());
            }
        }
        let mut roads: Vec<RoadRef> = cut
            .iter()
            .filter_map(|&r| self.refs.road_ref(r).cloned())
            .collect();
        roads.sort_unstable();
        self.warnings.push(PatchWarning::CutOff {
            edits,
            count: cut.len(),
            roads,
        });
    }
}

/// The roads trips can use: the router's largest strongly connected part.
fn routable(net: &Network) -> Result<HashSet<RoadId>, NetworkError> {
    let router = rusthour_core::routing::Router::new(&net.to_core()?);
    Ok(router.routable().iter().map(|&r| RoadId(r)).collect())
}

/// Applies `patches` in order, each one's edits in file order, to `base`,
/// the network of map `map` (ADR-0008 §4).
///
/// Every edit resolves its targets on the network as the edits before it
/// left it. Nothing is applied unless everything resolves and is valid: all
/// failures are reported together, in edit order. Items keep their ids, so
/// the returned [`Refs`] also serves the patched network.
///
/// # Errors
///
/// Every [`PatchError`] found, in edit order.
pub fn apply(
    base: &Network,
    map: &MapRef,
    patches: &[Patch],
) -> Result<(Network, Refs, Vec<PatchWarning>), Vec<PatchError>> {
    base.check_keys().map_err(|e| vec![PatchError::Map(e)])?;
    let mut work = Work {
        net: base.clone(),
        refs: Refs::new(base),
        closed: vec![None; base.roads.len()],
        removed: Vec::new(),
        set_by: HashMap::new(),
        warnings: Vec::new(),
        errors: Vec::new(),
    };
    let mut ids = HashSet::new();
    let mut other_maps: Vec<MapRef> = Vec::new();
    for patch in patches {
        if let Some(made_on) = &patch.map
            && made_on != map
            && !other_maps.contains(made_on)
        {
            other_maps.push(made_on.clone());
            work.warnings.push(PatchWarning::OtherMap {
                patch: made_on.clone(),
                map: map.clone(),
            });
        }
        for edit in &patch.edits {
            if !ids.insert(edit.id()) {
                work.errors.push(PatchError::DuplicateEditId {
                    edit: edit.id().clone(),
                });
            }
            work.edit(edit);
        }
    }
    if !work.errors.is_empty() {
        let other_areas = other_maps.into_iter().filter(|m| m.area != map.area);
        let first = other_areas.map(|patch| PatchError::OtherArea {
            patch,
            map: map.clone(),
        });
        return Err(first.chain(work.errors).collect());
    }
    work.close_roads(base);
    work.drop_removed_nodes();
    Ok((work.net, work.refs, work.warnings))
}
