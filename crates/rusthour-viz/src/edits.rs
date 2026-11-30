//! The viewer's network edits (M5.4): a list of [`Edit`]s, saved and loaded
//! as a patch (ADR-0008), always applied to the map as loaded.

use rusthour_api::{
    Edit, EditId, EndControl, MapRef, Network, NodeId, NodeRef, Patch, PatchError, PatchWarning,
    Refs, RoadId, RoadRef, apply,
};

/// What [`Edits::apply`] gives when the edits apply.
pub type Applied = (Network, Refs, Vec<PatchWarning>);

/// The edit list, and what applying it gave.
pub struct Edits {
    /// The map as loaded; edits always apply to it from scratch.
    base: Network,
    map: MapRef,
    pub list: Vec<Edit>,
    /// The list before each change, for "Undo".
    history: Vec<Vec<Edit>>,
    /// Why `list` doesn't run; empty when it does.
    pub errors: Vec<PatchError>,
    /// What the running edits did that the user may not expect, as text
    /// parts; secondary parts are OSM keys beside the street names.
    pub warnings: Vec<Vec<(String, bool)>>,
    /// Keys of the running network.
    pub refs: Refs,
    /// Roads and junctions the running edits touch, for the map.
    pub marked: (Vec<RoadId>, Vec<NodeId>),
}

impl Edits {
    /// No edits yet on `base`, the network of map `map`.
    pub fn new(base: Network, map: MapRef) -> Self {
        Self {
            refs: Refs::new(&base),
            base,
            map,
            list: Vec::new(),
            history: Vec::new(),
            errors: Vec::new(),
            warnings: Vec::new(),
            marked: (Vec::new(), Vec::new()),
        }
    }

    /// The list as one patch, made on this map.
    pub fn patch(&self) -> Patch {
        Patch {
            map: Some(self.map.clone()),
            edits: self.list.clone(),
        }
    }

    /// The list as a patch file, as `rusthour run --patch` reads it, each
    /// edit under a comment naming its streets on `network` (the running
    /// one). Refused while edits fail: they may come from another map, and
    /// the file would say they were made on this one.
    pub fn to_toml(&self, network: &Network) -> Result<String, String> {
        if !self.errors.is_empty() {
            return Err("Fix or drop the failing edits before saving.".to_owned());
        }
        let text = toml::to_string(&self.patch()).expect("patches serialize");
        let mut comments = (self.list.iter()).map(|e| describe(e, network, &self.refs));
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            if line == "[[edit]]\n"
                && let Some(c) = comments.next()
            {
                out.push_str("# ");
                out.push_str(&c);
                out.push('\n');
            }
            out.push_str(line);
        }
        Ok(out)
    }

    /// Applies `patches` to the map, or says which edits fail.
    pub fn apply(&self, patches: &[Patch]) -> Result<Applied, Vec<PatchError>> {
        apply(&self.base, &self.map, patches)
    }

    /// The list now runs, on `network` keyed by `refs`.
    pub fn ran(&mut self, network: &Network, refs: Refs, warnings: &[PatchWarning]) {
        self.errors.clear();
        self.warnings = (warnings.iter())
            .map(|w| named(w, network, &refs))
            .collect();
        self.refs = refs;
        self.marked = marked(&self.list, &self.refs);
    }

    /// Positions in `list` of the edits that [`Self::errors`] name.
    pub fn failing(&self) -> Vec<usize> {
        let mut at: Vec<usize> = (self.errors.iter())
            .filter_map(|e| {
                let (id, last) = match e {
                    PatchError::DuplicateEditId { edit } => (edit, true),
                    PatchError::Unresolved { edit, .. }
                    | PatchError::Invalid { edit, .. }
                    | PatchError::ArmsChanged { edit, .. } => (edit, false),
                    _ => return None,
                };
                let mut with_id = (0..self.list.len()).filter(|&i| self.list[i].id() == id);
                if last {
                    with_id.next_back()
                } else {
                    with_id.next()
                }
            })
            .collect();
        at.sort_unstable();
        at.dedup();
        at
    }

    /// Keeps the list as it is for [`Self::undo`], before a change.
    pub fn keep_for_undo(&mut self) {
        self.history.push(self.list.clone());
    }

    /// Whether there is a change to undo.
    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    /// Puts the list back as it was before the last change.
    pub fn undo(&mut self) {
        if let Some(list) = self.history.pop() {
            self.list = list;
        }
    }

    /// Takes the failing edits out of the list.
    pub fn drop_failing(&mut self) {
        for i in self.failing().into_iter().rev() {
            self.list.remove(i);
        }
    }

    /// `<prefix>-<n>` with the smallest `n` from 1 that no edit uses.
    pub fn next_id(&self, prefix: &str) -> EditId {
        self.next_ids(prefix, 1).remove(0)
    }

    /// The `count` smallest free ids, as [`Self::next_id`].
    fn next_ids(&self, prefix: &str, count: usize) -> Vec<EditId> {
        // `count` of the first `len + count` numbers are free.
        (1..=self.list.len() + count)
            .map(|n| format!("{prefix}-{n}"))
            .filter(|id| self.list.iter().all(|e| e.id() != id))
            .take(count)
            .collect()
    }

    /// Edits that close (or reopen) those of `roads` that aren't yet.
    pub fn set_closed(&self, roads: &[RoadRef], close: bool) -> Vec<Edit> {
        let roads: Vec<&RoadRef> = roads.iter().filter(|r| self.closed(r) != close).collect();
        let prefix = if close { "close" } else { "reopen" };
        (self.next_ids(prefix, roads.len()).into_iter())
            .zip(roads)
            .map(|(id, road)| {
                let road = road.clone();
                if close {
                    Edit::Close { id, road }
                } else {
                    Edit::Reopen { id, road }
                }
            })
            .collect()
    }

    /// Whether the last close or reopen of `road` in the list closes it.
    pub fn closed(&self, road: &RoadRef) -> bool {
        self.list
            .iter()
            .rev()
            .find_map(|e| match e {
                Edit::Close { road: r, .. } if r == road => Some(true),
                Edit::Reopen { road: r, .. } if r == road => Some(false),
                _ => None,
            })
            .unwrap_or(false)
    }

    /// The keys of every road at `node`, for a roundabout edit, or why it
    /// can't have one.
    pub fn arms(&self, network: &Network, node: NodeId) -> Result<Vec<RoadRef>, String> {
        let mut arms = Vec::new();
        for (i, r) in network.roads.iter().enumerate() {
            if r.from_node == node || r.to_node == node {
                let road = RoadId(u32::try_from(i).expect("road ids are u32"));
                let key = self.refs.road_ref(road).ok_or_else(|| {
                    format!("road {i} at this junction has no OSM id, so it can't be converted")
                })?;
                arms.push(key.clone());
            }
        }
        Ok(arms)
    }
}

/// `w`'s text with each road it names by key as "street (key)", the key
/// secondary; roads without a name keep their key alone.
fn named(w: &PatchWarning, network: &Network, refs: &Refs) -> Vec<(String, bool)> {
    let keys: Vec<&RoadRef> = match w {
        PatchWarning::Overrides { key, .. }
        | PatchWarning::TurnLanesDropped { key, .. }
        | PatchWarning::TurnLanesReset { key, .. } => key.iter().collect(),
        PatchWarning::CutOff { roads, .. } => roads.iter().collect(),
        _ => Vec::new(),
    };
    let mut keys: Vec<(String, &str)> = (keys.into_iter())
        .filter_map(|k| {
            let r = refs.road(k).ok()?;
            Some((k.to_string(), network.roads[r.0 as usize].name.as_deref()?))
        })
        .collect();
    // Longest first: a key can be the start of another ("… to 12", "… to 123").
    keys.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    let mut parts = vec![(w.to_string(), false)];
    for (key, name) in keys {
        parts = (parts.into_iter())
            .flat_map(|(text, secondary)| {
                if secondary {
                    return vec![(text, true)];
                }
                let text = text.replace(&format!("road {key}"), &key);
                let mut pieces = text.split(key.as_str());
                let mut out = vec![(pieces.next().unwrap_or_default().to_owned(), false)];
                for rest in pieces {
                    out.push((format!("{name} ("), false));
                    out.push((key.clone(), true));
                    out.push((format!("){rest}"), false));
                }
                out
            })
            .collect();
    }
    parts
}

/// The roads and junctions `list` targets on the network `refs` keys, in
/// id order: roundabouts by their ring roads.
fn marked(list: &[Edit], refs: &Refs) -> (Vec<RoadId>, Vec<NodeId>) {
    let (mut roads, mut nodes) = (Vec::new(), Vec::new());
    for edit in list {
        match edit {
            Edit::JunctionControl { junction, .. } => nodes.extend(refs.node(junction).ok()),
            Edit::ArmControl { road, .. }
            | Edit::Lanes { road, .. }
            | Edit::TurnLanes { road, .. }
            | Edit::SpeedLimit { road, .. }
            | Edit::Close { road, .. }
            | Edit::Reopen { road, .. } => roads.extend(refs.road(road).ok()),
            Edit::Roundabout { id, .. } => roads.extend((0..).map_while(|n| {
                refs.road(&RoadRef::Created {
                    edit: id.clone(),
                    n,
                })
                .ok()
            })),
            _ => {}
        }
    }
    roads.sort_unstable_by_key(|r| r.0);
    roads.dedup();
    nodes.sort_unstable_by_key(|n| n.0);
    nodes.dedup();
    (roads, nodes)
}

/// Reads a patch file: TOML, or JSON if `json`, as the CLI does.
pub fn parse(text: &str, json: bool) -> Result<Patch, String> {
    if json {
        serde_json::from_str(text).map_err(|e| e.to_string())
    } else {
        toml::from_str(text).map_err(|e| e.to_string())
    }
}

/// The control's name in the panel.
pub fn control_text(c: EndControl) -> &'static str {
    match c {
        EndControl::None => "none (by road class)",
        EndControl::GiveWay => "give way",
        EndControl::Stop => "stop",
        EndControl::Signals => "signals",
    }
}

/// One line for `edit` in the list: what it does, where.
pub fn describe(edit: &Edit, network: &Network, refs: &Refs) -> String {
    let road = |key: &RoadRef| {
        refs.road(key)
            .ok()
            .and_then(|r| network.roads[r.0 as usize].name.clone())
            .unwrap_or_else(|| format!("road {key}"))
    };
    let junction = |key: &NodeRef| {
        refs.node(key)
            .ok()
            .and_then(|n| junction_name(network, n))
            .unwrap_or_else(|| format!("junction {key}"))
    };
    let what = match edit {
        Edit::JunctionControl {
            junction: j,
            control,
            ..
        } => format!("{} at {}", control_text(*control), junction(j)),
        Edit::ArmControl {
            road: r, control, ..
        } => {
            format!("{} at the end of {}", control_text(*control), road(r))
        }
        Edit::Lanes { road: r, lanes, .. } => format!("{lanes} lanes on {}", road(r)),
        Edit::TurnLanes {
            road: r,
            turn_lanes,
            ..
        } => format!("turn lanes {turn_lanes} on {}", road(r)),
        Edit::SpeedLimit { road: r, kmh, .. } => format!("{kmh} km/h on {}", road(r)),
        Edit::Close { road: r, .. } => format!("close {}", road(r)),
        Edit::Reopen { road: r, .. } => format!("reopen {}", road(r)),
        Edit::Roundabout {
            junction: j,
            arms,
            radius_m,
            lanes,
            ..
        } => {
            // The junction is gone once converted; its arms keep their names.
            let mut names: Vec<String> = Vec::new();
            for arm in arms {
                let name = refs
                    .road(arm)
                    .ok()
                    .and_then(|r| network.roads[r.0 as usize].name.clone());
                if let Some(name) = name.filter(|n| !names.contains(n)) {
                    names.push(name);
                }
            }
            let at = if names.is_empty() {
                junction(j)
            } else {
                names.join(" / ")
            };
            format!(
                "roundabout, {} m, {} lane(s), at {at}",
                radius_m.unwrap_or(13.0),
                lanes.unwrap_or(1),
            )
        }
        _ => "another kind of edit".to_owned(),
    };
    format!("{}: {what}", edit.id())
}

/// The names of the roads at `node`, e.g. "Berliner Ring / Hagenstraße";
/// `None` if none is named.
pub fn junction_name(network: &Network, node: NodeId) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    for r in &network.roads {
        if (r.from_node == node || r.to_node == node)
            && let Some(name) = r.name.as_deref()
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    (!names.is_empty()).then(|| names.join(" / "))
}

/// `<area>-edits-<YYYYMMDD-HHMMSS>.toml` for a save at `unix_s` (UTC).
pub fn file_name(area: &str, unix_s: u64) -> String {
    let (days, secs) = (unix_s / 86_400, unix_s % 86_400);
    // Civil from days (H. Hinnant), for days since 1970-01-01.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{area}-edits-{year:04}{month:02}{day:02}-{:02}{:02}{:02}.toml",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edits() -> Edits {
        let map = MapRef {
            area: "demo".into(),
            source_date: "unknown".into(),
        };
        Edits::new(crate::demo::map().network, map)
    }

    fn speed(e: &Edits, road: u32, kmh: f64) -> Edit {
        Edit::SpeedLimit {
            id: e.next_id("speed"),
            road: e.refs.road_ref(RoadId(road)).unwrap().clone(),
            kmh,
        }
    }

    /// Applies the list; panics if it fails.
    fn run(e: &mut Edits) -> Network {
        let (net, refs, warnings) = e.apply(&[e.patch()]).expect("applies");
        e.ran(&net, refs, &warnings);
        net
    }

    fn roundabout(e: &Edits, node: u32) -> Edit {
        let net = &crate::demo::map().network;
        Edit::Roundabout {
            id: e.next_id("roundabout"),
            junction: e.refs.node_ref(NodeId(node)).unwrap().clone(),
            arms: e.arms(net, NodeId(node)).unwrap(),
            radius_m: Some(15.0),
            lanes: None,
        }
    }

    #[test]
    fn the_saved_patch_reads_back_and_gives_the_same_network() {
        let mut e = edits();
        e.list.push(speed(&e, 3, 30.0));
        e.list.push(roundabout(&e, 7));
        let shown = run(&mut e);
        let text = e.to_toml(&shown).unwrap();
        // As `rusthour run --patch` reads it.
        let patch: Patch = toml::from_str(&text).unwrap();
        assert_eq!(patch, e.patch());
        assert_eq!(patch.map.as_ref().unwrap().area, "demo");
        let base = crate::demo::map().network;
        let (net, ..) = apply(&base, &e.map, &[patch]).unwrap();
        assert_eq!(net, shown);
        assert!(text.contains("id = \"roundabout-1\""), "{text}");
    }

    #[test]
    fn ids_are_readable_and_unique_and_undo_takes_the_last_edit() {
        let mut e = edits();
        e.list.push(speed(&e, 3, 30.0));
        e.list.push(speed(&e, 4, 20.0));
        assert_eq!(e.list[1].id(), "speed-2");
        e.list.remove(0);
        // A free number is reused, never a taken one.
        assert_eq!(e.next_id("speed"), "speed-1");
        e.list.pop();
        let net = run(&mut e);
        assert_eq!(net, crate::demo::map().network);
    }

    #[test]
    fn failing_edits_are_listed_and_dropped_visibly() {
        let mut e = edits();
        let ok = speed(&e, 3, 30.0);
        e.list.push(ok.clone());
        let gone = RoadRef::Osm(rusthour_api::OsmWayPart {
            way: 1,
            from_node: 2,
            to_node: 3,
        });
        e.list.push(Edit::Close {
            id: "close-1".into(),
            road: gone,
        });
        e.list.push(Edit::SpeedLimit {
            id: "speed-1".into(), // a duplicate id: the later one fails
            road: e.refs.road_ref(RoadId(5)).unwrap().clone(),
            kmh: 40.0,
        });
        let errors = e.apply(&[e.patch()]).unwrap_err();
        e.errors = errors;
        assert_eq!(e.failing(), [1, 2]);
        e.drop_failing();
        assert_eq!(e.list, [ok]);
        run(&mut e);
        assert!(e.errors.is_empty());
    }

    #[test]
    fn edited_roads_and_junctions_are_marked() {
        let mut e = edits();
        e.list.push(speed(&e, 3, 30.0));
        e.list.push(Edit::JunctionControl {
            id: e.next_id("control"),
            junction: e.refs.node_ref(NodeId(6)).unwrap().clone(),
            control: EndControl::Stop,
        });
        e.list.push(roundabout(&e, 12));
        let net = run(&mut e);
        let (roads, nodes) = &e.marked;
        // Road 3, then the four ring roads appended after the map's roads.
        let base = crate::demo::map().network.roads.len();
        let ring: Vec<u32> = (base..base + 4)
            .map(|i| u32::try_from(i).unwrap())
            .collect();
        assert_eq!(roads.iter().map(|r| r.0).collect::<Vec<_>>()[1..], ring);
        assert_eq!(roads[0], RoadId(3));
        assert!(net.roads[ring[0] as usize].roundabout);
        assert_eq!(nodes, &[NodeId(6)]);
    }

    #[test]
    fn warnings_name_roads_by_street_with_the_key_beside_it() {
        let mut net = crate::demo::map().network;
        net.roads[3].name = Some("Hauptstraße".into());
        let map = MapRef {
            area: "demo".into(),
            source_date: "unknown".into(),
        };
        let mut e = Edits::new(net, map);
        e.list.push(speed(&e, 3, 30.0));
        e.list.push(speed(&e, 3, 40.0));
        run(&mut e);
        let [warning] = &e.warnings[..] else {
            panic!("{:?}", e.warnings)
        };
        let key = e.refs.road_ref(RoadId(3)).unwrap().to_string();
        let text: String = warning.iter().map(|(t, _)| t.as_str()).collect();
        assert!(text.contains("speed limit of Hauptstraße"), "{text}");
        assert!(warning.contains(&(key, true)), "{warning:?}");
    }

    #[test]
    fn a_saved_patch_names_the_streets_of_each_edit_in_a_comment() {
        let mut net = crate::demo::map().network;
        net.roads[3].name = Some("Hauptstraße".into());
        let mut e = Edits::new(net, edits().map);
        e.list.push(speed(&e, 3, 30.0));
        e.list.push(speed(&e, 4, 20.0));
        let net = run(&mut e);
        let text = e.to_toml(&net).unwrap();
        let at = text.find("# speed-1: 30 km/h on Hauptstraße\n[[edit]]\n");
        let second = text.find("# speed-2: 20 km/h on road ");
        assert!(at.is_some() && second > at, "{text}");
        assert_eq!(toml::from_str::<Patch>(&text).unwrap(), e.patch());
    }

    #[test]
    fn regression_m5_14_failing_edits_are_not_saved_as_made_on_this_map() {
        let mut e = edits();
        e.list.push(Edit::Close {
            id: "close-1".into(),
            road: RoadRef::Osm(rusthour_api::OsmWayPart {
                way: 1,
                from_node: 2,
                to_node: 3,
            }),
        });
        e.errors = e.apply(&[e.patch()]).unwrap_err();
        let why = e.to_toml(&crate::demo::map().network).unwrap_err();
        assert!(why.contains("drop the failing edits"), "{why}");
    }

    #[test]
    fn both_directions_close_in_one_change_with_their_own_ids() {
        let mut e = edits();
        let net = crate::demo::map().network;
        let there = crate::inspect::twin(&net, RoadId(3)).expect("a two-way street");
        let keys = [RoadId(3), there].map(|r| e.refs.road_ref(r).unwrap().clone());
        e.list.push(Edit::Close {
            id: "close-1".into(),
            road: keys[0].clone(),
        });
        // One is closed already: it isn't closed again.
        let both = e.set_closed(&keys, true);
        assert_eq!(both.len(), 1);
        e.list.clear();
        let both = e.set_closed(&keys, true);
        let ids: Vec<&str> = both.iter().map(|b| b.id().as_str()).collect();
        assert_eq!(ids, ["close-1", "close-2"]);
        e.list.extend(both);
        assert!(keys.iter().all(|k| e.closed(k)));
        run(&mut e);
        let reopen = e.set_closed(&keys, false);
        assert!(matches!(
            reopen[..],
            [Edit::Reopen { .. }, Edit::Reopen { .. }]
        ));
    }

    #[test]
    fn a_save_is_named_after_the_map_and_the_time() {
        // 2026-11-30 12:34:56 UTC
        assert_eq!(
            file_name("bensheim-5km", 1_796_042_096),
            "bensheim-5km-edits-20261130-123456.toml"
        );
        assert_eq!(file_name("x", 0), "x-edits-19700101-000000.toml");
    }
}
