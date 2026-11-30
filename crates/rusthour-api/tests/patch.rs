//! Network patches (M5.1, ADR-0008): serialization, resolution by stable
//! keys, and what applying them does to a simulation.

use proptest::prelude::*;
use rusthour_api::{
    Config, Connection, Edit, EndControl, InProcess, MapRef, Network, Node, NodeId, NodeRef,
    OsmWayPart, Patch, PatchError, Point, Road, RoadClass, RoadId, RoadRef, Simulation, Unresolved,
    VehicleSnapshot, apply,
};

/// OSM id of grid node `i`.
fn osm_node(i: usize) -> i64 {
    1000 + i64::try_from(i).unwrap()
}

/// `k`×`k` nodes 200 m apart joined by two-way streets, every movement but
/// U-turns allowed. Row `r` is OSM way `100 + r`, column `c` way `200 + c`,
/// so a way has several roads per direction.
fn grid(k: usize) -> Network {
    #[allow(clippy::cast_precision_loss)]
    let at = |i: usize| Point {
        x: (i % k) as f64 * 200.0,
        y: (i / k) as f64 * 200.0,
    };
    let mut roads = vec![];
    for a in 0..k * k {
        let right = (a % k + 1 < k).then(|| (a + 1, 100 + a / k));
        let up = (a / k + 1 < k).then(|| (a + k, 200 + a % k));
        for (b, way) in right.into_iter().chain(up) {
            for (from, to) in [(a, b), (b, a)] {
                roads.push(Road {
                    from_node: NodeId(u32::try_from(from).unwrap()),
                    to_node: NodeId(u32::try_from(to).unwrap()),
                    geometry: vec![at(from), at(to)],
                    speed_limit_mps: 13.9,
                    lanes: 1,
                    name: None,
                    osm: Some(OsmWayPart {
                        way: i64::try_from(way).unwrap(),
                        from_node: osm_node(from),
                        to_node: osm_node(to),
                    }),
                    roundabout: false,
                    class: RoadClass::Residential,
                    priority_road: false,
                    end_control: EndControl::None,
                    turn_lanes: vec![],
                });
            }
        }
    }
    let id = |i: usize| RoadId(u32::try_from(i).unwrap());
    let mut connections = vec![];
    for (i, a) in roads.iter().enumerate() {
        for (j, b) in roads.iter().enumerate() {
            if a.to_node == b.from_node && b.to_node != a.from_node {
                connections.push(Connection {
                    from_road: id(i),
                    to_road: id(j),
                });
            }
        }
    }
    Network {
        nodes: (0..k * k)
            .map(|i| Node {
                position: at(i),
                osm_node: Some(osm_node(i)),
            })
            .collect(),
        roads,
        connections,
    }
}

/// The same network with its nodes and roads listed in another order.
fn permuted(net: &Network, node_order: &[usize], road_order: &[usize]) -> Network {
    let inverse = |order: &[usize]| {
        let mut inv = vec![0u32; order.len()];
        for (new, &old) in order.iter().enumerate() {
            inv[old] = u32::try_from(new).unwrap();
        }
        inv
    };
    let (node_at, road_at) = (inverse(node_order), inverse(road_order));
    Network {
        nodes: node_order.iter().map(|&i| net.nodes[i].clone()).collect(),
        roads: (road_order.iter())
            .map(|&i| Road {
                from_node: NodeId(node_at[net.roads[i].from_node.0 as usize]),
                to_node: NodeId(node_at[net.roads[i].to_node.0 as usize]),
                ..net.roads[i].clone()
            })
            .collect(),
        connections: (net.connections.iter())
            .map(|c| Connection {
                from_road: RoadId(road_at[c.from_road.0 as usize]),
                to_road: RoadId(road_at[c.to_road.0 as usize]),
            })
            .collect(),
    }
}

fn key(net: &Network, road: usize) -> RoadRef {
    RoadRef::Osm(net.roads[road].osm.unwrap())
}

fn patch(edits: Vec<Edit>) -> Vec<Patch> {
    vec![Patch { map: None, edits }]
}

fn road_ref() -> impl Strategy<Value = RoadRef> {
    prop_oneof![
        (any::<i64>(), any::<i64>(), any::<i64>()).prop_map(|(way, from_node, to_node)| {
            RoadRef::Osm(OsmWayPart {
                way,
                from_node,
                to_node,
            })
        }),
        ("[a-z0-9-]{1,12}", any::<u16>()).prop_map(|(edit, n)| RoadRef::Created { edit, n }),
    ]
}

fn edit() -> impl Strategy<Value = Edit> {
    let id = "\\PC{1,16}";
    let control = prop::sample::select(vec![
        EndControl::None,
        EndControl::GiveWay,
        EndControl::Stop,
        EndControl::Signals,
    ]);
    let node = prop_oneof![
        any::<i64>().prop_map(|node| NodeRef::Osm { node }),
        ("[a-z0-9-]{1,12}", any::<u16>()).prop_map(|(edit, n)| NodeRef::Created { edit, n }),
    ];
    prop_oneof![
        (id, node.clone(), control.clone()).prop_map(|(id, junction, control)| {
            Edit::JunctionControl {
                id,
                junction,
                control,
            }
        }),
        (id, road_ref(), control).prop_map(|(id, road, control)| Edit::ArmControl {
            id,
            road,
            control
        }),
        (id, road_ref(), any::<u8>()).prop_map(|(id, road, lanes)| Edit::Lanes { id, road, lanes }),
        (id, road_ref(), "\\PC*").prop_map(|(id, road, turn_lanes)| Edit::TurnLanes {
            id,
            road,
            turn_lanes
        }),
        (id, road_ref(), -1e300..1e300).prop_map(|(id, road, kmh)| Edit::SpeedLimit {
            id,
            road,
            kmh
        }),
        (id, road_ref()).prop_map(|(id, road)| Edit::Close { id, road }),
        (id, road_ref()).prop_map(|(id, road)| Edit::Reopen { id, road }),
        (
            id,
            node.clone(),
            prop::collection::vec(road_ref(), 0..5),
            proptest::option::of(-1e300..1e300),
            proptest::option::of(any::<u8>()),
        )
            .prop_map(|(id, junction, arms, radius_m, lanes)| Edit::Roundabout {
                id,
                junction,
                arms,
                radius_m,
                lanes,
            }),
    ]
}

proptest! {
    #[test]
    fn patches_round_trip_through_toml_and_json(
        map in proptest::option::of(("\\PC*", "\\PC*")),
        edits in prop::collection::vec(edit(), 0..6),
    ) {
        let patch = Patch {
            map: map.map(|(area, source_date)| MapRef { area, source_date }),
            edits,
        };
        let toml = toml::to_string(&patch).unwrap();
        prop_assert_eq!(&toml::from_str::<Patch>(&toml).unwrap(), &patch, "{}", toml);
        let json = serde_json::to_string(&patch).unwrap();
        prop_assert_eq!(&serde_json::from_str::<Patch>(&json).unwrap(), &patch);
    }

    /// A key either resolves to exactly the road it names, on any listing
    /// order of the network, or the patch fails and changes nothing.
    #[test]
    fn a_patch_edits_exactly_the_addressed_road_or_fails(
        (k, road, target, nodes, roads) in (2usize..5).prop_flat_map(|k| {
            let roads = 4 * k * (k - 1);
            (
                Just(k),
                0..roads,
                proptest::option::of((99i64..=103, 999i64..=1000 + 25, 999i64..=1000 + 25)),
                Just((0..k * k).collect::<Vec<_>>()).prop_shuffle(),
                Just((0..roads).collect::<Vec<_>>()).prop_shuffle(),
            )
        }),
    ) {
        let base = grid(k);
        // An existing key, or one made of plausible but arbitrary ids.
        let target = target.map_or_else(
            || key(&base, road),
            |(way, from_node, to_node)| RoadRef::Osm(OsmWayPart { way, from_node, to_node }),
        );
        let edits = patch(vec![Edit::SpeedLimit { id: "slow".into(), road: target.clone(), kmh: 18.0 }]);
        let exists = (0..base.roads.len()).any(|r| key(&base, r) == target);
        for net in [base.clone(), permuted(&base, &nodes, &roads)] {
            match apply(&net, &MapRef::default(), &edits) {
                Ok((out, _, warnings)) => {
                    prop_assert!(exists && warnings.is_empty());
                    for (r, (a, b)) in net.roads.iter().zip(&out.roads).enumerate() {
                        if key(&net, r) == target {
                            prop_assert!((b.speed_limit_mps - 5.0).abs() < 1e-9);
                        } else {
                            prop_assert_eq!(a, b);
                        }
                    }
                    prop_assert_eq!(&out.connections, &net.connections);
                }
                Err(errors) => {
                    prop_assert!(!exists);
                    let [PatchError::Unresolved { why: Unresolved::NotFound { near }, .. }] =
                        &errors[..]
                    else {
                        panic!("{errors:?}");
                    };
                    prop_assert!(!near.contains(&target));
                }
            }
        }
    }
}

fn sim(net: &Network, patches: &[Patch], seed: u64) -> InProcess {
    let (net, _, _) = apply(net, &MapRef::default(), patches).unwrap();
    let config = Config {
        target_vehicles: 60,
        ..Config::default()
    };
    InProcess::with_network(config, seed, net).unwrap()
}

/// Vehicles seen on `road` in snapshots every 10 s over `steps`, and the
/// highest speed seen on its second half, after entering vehicles braked.
fn watch(sim: &mut InProcess, road: usize, steps: u64) -> (usize, f32) {
    let mut snap = VehicleSnapshot::default();
    let (mut seen, mut top) = (0, 0.0f32);
    for _ in 0..steps / 100 {
        sim.step(100);
        sim.snapshot_into(&mut snap);
        for i in 0..snap.len() {
            if snap.road[i].0 as usize == road {
                seen += 1;
                if snap.offset_m[i] > 100.0 {
                    top = top.max(snap.speed_mps[i]);
                }
            }
        }
    }
    (seen, top)
}

#[test]
fn closing_a_road_routes_traffic_around_it() {
    let net = grid(3);
    let road = 0;
    let close = patch(vec![Edit::Close {
        id: "close-0".into(),
        road: key(&net, road),
    }]);
    let (before, _) = watch(&mut sim(&net, &[], 7), road, 6000);
    let mut closed = sim(&net, &close, 7);
    let (after, _) = watch(&mut closed, road, 6000);
    assert!(before > 0, "the road carries traffic before");
    assert_eq!(after, 0);
    assert!(closed.status().arrived > 50, "{:?}", closed.status());
    assert!(
        closed
            .network()
            .connections
            .iter()
            .all(|c| c.from_road.0 != 0 && c.to_road.0 != 0)
    );
}

#[test]
fn a_speed_limit_changes_the_free_flow_speed() {
    let net = grid(3);
    let road = 0;
    let slow = patch(vec![Edit::SpeedLimit {
        id: "slow".into(),
        road: key(&net, road),
        kmh: 10.0,
    }]);
    let (_, fast_top) = watch(&mut sim(&net, &[], 7), road, 6000);
    let mut slowed = sim(&net, &slow, 7);
    let (_, slow_top) = watch(&mut slowed, road, 6000);
    let limit = 10.0 / 3.6;
    assert!((slowed.network().roads[road].speed_limit_mps - f64::from(limit)).abs() < 1e-6);
    assert!(fast_top > 2.0 * limit, "{fast_top}");
    assert!(
        slow_top > 0.5 * limit && slow_top < 1.25 * limit,
        "{slow_top}"
    );
}

#[test]
fn stop_signs_on_a_junction_change_its_control() {
    let net = grid(3);
    let centre = NodeRef::Osm { node: osm_node(4) };
    let stop = patch(vec![Edit::JunctionControl {
        id: "all-way-stop".into(),
        junction: centre,
        control: EndControl::Stop,
    }]);
    let arms: Vec<usize> = (0..net.roads.len())
        .filter(|&r| net.roads[r].to_node == NodeId(4))
        .collect();
    let prior = |sim: &InProcess| {
        sim.inspect_road(RoadId(u32::try_from(arms[0]).unwrap()))
            .unwrap()
            .movements[0]
            .prior_s
    };
    let (plain, stopped) = (sim(&net, &[], 7), sim(&net, &stop, 7));
    assert_eq!(arms.len(), 4);
    for (r, road) in stopped.network().roads.iter().enumerate() {
        let want = if arms.contains(&r) {
            EndControl::Stop
        } else {
            EndControl::None
        };
        assert_eq!(road.end_control, want);
    }
    assert!(prior(&stopped) > prior(&plain), "routing sees the stop");
}

#[test]
fn an_unresolved_key_fails_with_suggestions_and_applies_nothing() {
    let net = grid(3);
    // Way 100 (row 0) from node 1000 to 1002, as if node 1001 were new.
    let gone = RoadRef::Osm(OsmWayPart {
        way: 100,
        from_node: 1000,
        to_node: 1002,
    });
    let edits = patch(vec![
        Edit::SpeedLimit {
            id: "slow".into(),
            road: key(&net, 0),
            kmh: 30.0,
        },
        Edit::Close {
            id: "close-row".into(),
            road: gone.clone(),
        },
        Edit::JunctionControl {
            id: "stop".into(),
            junction: NodeRef::Osm { node: 5 },
            control: EndControl::Stop,
        },
    ]);
    let errors = apply(&net, &MapRef::default(), &edits).unwrap_err();
    assert_eq!(errors.len(), 2, "all failures, in edit order: {errors:?}");
    let PatchError::Unresolved {
        edit,
        why: Unresolved::NotFound { near },
        ..
    } = &errors[0]
    else {
        panic!("{errors:?}");
    };
    assert_eq!(edit, "close-row");
    let row0 = |from, to| {
        RoadRef::Osm(OsmWayPart {
            way: 100,
            from_node: from,
            to_node: to,
        })
    };
    assert!(near.contains(&row0(1000, 1001)) && near.contains(&row0(1001, 1002)));
    assert!(near.is_sorted());
    let message = errors[0].to_string();
    assert!(
        message.contains("`close-row`") && message.contains("way 100 from 1000 to 1002"),
        "{message}"
    );
    assert!(message.contains("way 100 from 1001 to 1002"), "{message}");
    assert!(errors[1].to_string().contains("node 5"), "{}", errors[1]);
}

#[test]
fn the_same_seed_and_patch_give_the_same_hash() {
    let net = grid(3);
    let edits = patch(vec![
        Edit::Close {
            id: "close".into(),
            road: key(&net, 3),
        },
        Edit::Lanes {
            id: "wide".into(),
            road: key(&net, 5),
            lanes: 2,
        },
    ]);
    let hash = |patches: &[Patch]| {
        let mut s = sim(&net, patches, 42);
        s.step(3000);
        s.state_hash()
    };
    assert_eq!(hash(&edits), hash(&edits));
    assert_ne!(hash(&edits), hash(&[]));
}

#[test]
fn later_edits_win_with_a_warning_and_lanes_drop_stale_turn_lanes() {
    let net = grid(2);
    let edits = patch(vec![
        Edit::TurnLanes {
            id: "turns".into(),
            road: key(&net, 0),
            turn_lanes: "left|through;right".into(),
        },
        Edit::Lanes {
            id: "three".into(),
            road: key(&net, 0),
            lanes: 3,
        },
        Edit::Close {
            id: "close".into(),
            road: key(&net, 1),
        },
        Edit::Reopen {
            id: "reopen".into(),
            road: key(&net, 1),
        },
    ]);
    let (out, _, warnings) = apply(&net, &MapRef::default(), &edits).unwrap();
    assert_eq!((out.roads[0].lanes, out.roads[0].turn_lanes.len()), (3, 0));
    assert_eq!(out.connections, net.connections, "reopened");
    let text: Vec<String> = warnings.iter().map(ToString::to_string).collect();
    assert_eq!(text.len(), 3, "{text:?}");
    assert!(text[0].contains("`three` overrides `turns`"), "{text:?}");
    assert!(text[1].contains("turn lanes"), "{text:?}");
    assert!(text[2].contains("`reopen` overrides `close`"), "{text:?}");
}

#[test]
fn a_closure_that_cuts_off_roads_warns() {
    let net = grid(3);
    // Both roads out of corner node 0: the roads into it become dead ends.
    let out_of_0: Vec<usize> = (0..net.roads.len())
        .filter(|&r| net.roads[r].from_node == NodeId(0))
        .collect();
    // And one direction in the middle, which cuts nothing off.
    let middle = (0..net.roads.len())
        .find(|&r| (net.roads[r].from_node, net.roads[r].to_node) == (NodeId(4), NodeId(5)))
        .unwrap();
    let edits = patch(
        (out_of_0.iter().chain([&middle]))
            .map(|&r| Edit::Close {
                id: format!("close-{r}"),
                road: key(&net, r),
            })
            .collect(),
    );
    let (_, _, warnings) = apply(&net, &MapRef::default(), &edits).unwrap();
    let [warning] = &warnings[..] else {
        panic!("{warnings:?}")
    };
    let text = warning.to_string();
    assert!(text.contains("cuts off 2 roads"), "{text}");
    assert!(text.contains("way 100 from 1001 to 1000"), "{text}");
    for r in &out_of_0 {
        assert!(text.contains(&format!("`close-{r}`")), "{text}");
    }
    assert!(!text.contains(&format!("`close-{middle}`")), "{text}");
}

#[test]
fn a_hand_written_toml_patch_parses_and_typos_are_errors() {
    let text = r#"
        [map]
        area = "bensheim-5km"
        source_date = "2026-11-10"

        [[edit]]
        kind = "speed_limit"
        id = "slow-b47"
        road = { way = 198045888, from_node = 15837308, to_node = 1573379680 }
        kmh = 30

        [[edit]]
        kind = "junction_control"
        id = "stop-1"
        junction = { node = 15837308 }
        control = "stop"
    "#;
    let patch: Patch = toml::from_str(text).unwrap();
    assert_eq!(patch.edits.len(), 2);
    assert_eq!(
        patch.edits[0],
        Edit::SpeedLimit {
            id: "slow-b47".into(),
            road: RoadRef::Osm(OsmWayPart {
                way: 198_045_888,
                from_node: 15_837_308,
                to_node: 1_573_379_680
            }),
            kmh: 30.0,
        }
    );
    let typo = text.replace("kmh = 30", "kmh = 30\nlane = 2");
    let err = toml::from_str::<Patch>(&typo).unwrap_err().to_string();
    assert!(err.contains("lane"), "{err}");
    // At the key's own line, not the table's (M5 trial, finding 7).
    assert!(err.contains("line 11"), "{err}");
    let err = toml::from_str::<Patch>(&text.replace("{ node =", "{ nod ="))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("line 15") && err.contains("{ node = <OSM node id> }"),
        "{err}"
    );
    let err = toml::from_str::<Patch>(&text.replace("kmh = 30", "kmh = 30\ncontrol = \"stop\""))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("`control`") && err.contains("speed_limit"),
        "{err}"
    );
    let no_arms = "[[edit]]\nkind = \"roundabout\"\nid = \"r\"\njunction = { node = 1 }\n";
    let err = toml::from_str::<Patch>(no_arms).unwrap_err().to_string();
    assert!(
        err.contains("needs `arms`") && err.contains("Save patch"),
        "{err}"
    );
}

#[test]
fn a_map_with_a_duplicate_key_cannot_be_patched_or_loaded() {
    let mut net = grid(2);
    net.roads[1].osm = net.roads[0].osm;
    let errors = apply(&net, &MapRef::default(), &[]).unwrap_err();
    assert!(matches!(
        errors[..],
        [PatchError::Map(
            rusthour_api::NetworkError::DuplicateOsmRoad { .. }
        )]
    ));
    assert!(InProcess::with_network(Config::default(), 1, net).is_err());
}

/// The keys of every road at grid node `node`, as a roundabout edit records
/// them.
fn arms(net: &Network, node: usize) -> Vec<RoadRef> {
    let node = NodeId(u32::try_from(node).unwrap());
    let mut arms: Vec<RoadRef> = (0..net.roads.len())
        .filter(|&r| net.roads[r].from_node == node || net.roads[r].to_node == node)
        .map(|r| key(net, r))
        .collect();
    arms.sort_unstable();
    arms
}

/// Grid(3)'s centre crossing, node 4 at (200, 200), as a roundabout.
fn roundabout(net: &Network) -> Edit {
    Edit::Roundabout {
        id: "roundabout-1".into(),
        junction: NodeRef::Osm { node: osm_node(4) },
        arms: arms(net, 4),
        radius_m: None,
        lanes: None,
    }
}

/// The roads a road leads to, by the network's connections.
fn next(net: &Network, road: RoadId) -> impl Iterator<Item = RoadId> + '_ {
    (net.connections.iter())
        .filter(move |c| c.from_road == road)
        .map(|c| c.to_road)
}

#[test]
fn a_cross_converted_to_a_roundabout_keeps_every_movement() {
    let net = grid(3);
    let (out, refs, warnings) =
        apply(&net, &MapRef::default(), &patch(vec![roundabout(&net)])).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    // Untouched and re-attached roads keep their place and key; the old node
    // is gone, four ring nodes and four ring roads are appended.
    assert_eq!((out.nodes.len(), out.roads.len()), (9 - 1 + 4, 24 + 4));
    for r in 0..24 {
        assert_eq!(
            refs.road_ref(RoadId(u32::try_from(r).unwrap())),
            Some(&key(&net, r))
        );
    }
    let ring: Vec<RoadId> = (0..4)
        .map(|n| {
            refs.road(&RoadRef::Created {
                edit: "roundabout-1".into(),
                n,
            })
            .unwrap()
        })
        .collect();
    assert_eq!(ring, (24..28).map(RoadId).collect::<Vec<_>>());
    // Every movement the crossing had, U-turns aside, is a route through the
    // ring now.
    let through: Vec<_> = (net.connections.iter())
        .filter(|c| net.roads[c.from_road.0 as usize].to_node == NodeId(4))
        .collect();
    assert_eq!(through.len(), 12);
    for c in through {
        let mut seen = vec![c.from_road];
        let mut i = 0;
        while i < seen.len() && !seen.contains(&c.to_road) {
            let here = seen[i];
            if here == c.from_road || ring.contains(&here) {
                seen.extend(
                    next(&out, here)
                        .filter(|r| !seen.contains(r))
                        .collect::<Vec<_>>(),
                );
            }
            i += 1;
        }
        assert!(seen.contains(&c.to_road), "no way from {c:?}");
    }
    // The simulation takes it: validation, routing and lane sets.
    let config = Config {
        target_vehicles: 60,
        ..Config::default()
    };
    let mut sim = InProcess::with_network(config, 7, out).unwrap();
    sim.step(3000);
    assert!(sim.status().arrived > 0, "{:?}", sim.status());
}

#[test]
fn the_ring_runs_counter_clockwise_on_a_circle_and_entries_give_way() {
    let net = grid(3);
    let (out, refs, _) = apply(&net, &MapRef::default(), &patch(vec![roundabout(&net)])).unwrap();
    let centre = Point { x: 200.0, y: 200.0 };
    let radius = |p: Point| ((p.x - centre.x).powi(2) + (p.y - centre.y).powi(2)).sqrt();
    let length = |r: &Road| {
        r.geometry
            .windows(2)
            .map(|w| ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2)).sqrt())
            .sum::<f64>()
    };
    let ring_node = |n| {
        refs.node(&NodeRef::Created {
            edit: "roundabout-1".into(),
            n,
        })
        .unwrap()
    };
    for n in 0..4u16 {
        let road = &out.roads[refs
            .road(&RoadRef::Created {
                edit: "roundabout-1".into(),
                n,
            })
            .unwrap()
            .0 as usize];
        assert!(road.roundabout && road.lanes == 1 && road.end_control == EndControl::None);
        assert_eq!(
            (road.from_node, road.to_node),
            (ring_node(n), ring_node((n + 1) % 4))
        );
        // A quarter circle of the default radius (13 m), drawn as a polyline
        // on the circle, counter-clockwise.
        assert!(
            road.geometry
                .iter()
                .all(|&p| (radius(p) - 13.0).abs() < 1e-9)
        );
        assert!((length(road) / (13.0 * std::f64::consts::FRAC_PI_2) - 1.0).abs() < 0.02);
        let (a, b) = (road.geometry[0], road.geometry[1]);
        assert!((a.x - centre.x) * (b.y - centre.y) - (a.y - centre.y) * (b.x - centre.x) > 0.0);
        assert_eq!(out.nodes[road.from_node.0 as usize].position, a);
    }
    // Ring node 0 sits at the arm with the lowest road key, way 101 from the
    // west neighbour; then counter-clockwise: south, east, north.
    let west = out.nodes[ring_node(0).0 as usize].position;
    assert!(
        (west.x - 187.0).abs() < 1e-9 && (west.y - 200.0).abs() < 1e-9,
        "{west:?}"
    );
    assert!(
        out.nodes[ring_node(1).0 as usize].position.y < 190.0,
        "south"
    );
    // Arms end or start on the ring, 13 m shorter, and entries give way.
    for (r, before) in net.roads.iter().enumerate() {
        let after = &out.roads[r];
        if before.to_node == NodeId(4) {
            assert_eq!(after.end_control, EndControl::GiveWay);
            assert!((length(after) - 187.0).abs() < 1e-9);
            assert!((radius(*after.geometry.last().unwrap()) - 13.0).abs() < 1e-9);
        } else if before.from_node == NodeId(4) {
            assert!((length(after) - 187.0).abs() < 1e-9);
        } else {
            assert_eq!(after.geometry, before.geometry);
        }
    }
}

#[test]
fn a_changed_junction_fails_and_names_the_difference() {
    let net = grid(3);
    let Edit::Roundabout {
        id,
        junction,
        mut arms,
        ..
    } = roundabout(&net)
    else {
        unreachable!()
    };
    let gone = arms.pop().unwrap();
    let new = RoadRef::Osm(OsmWayPart {
        way: 999,
        from_node: 1,
        to_node: 2,
    });
    arms.push(new.clone());
    let edit = Edit::Roundabout {
        id,
        junction,
        arms,
        radius_m: None,
        lanes: None,
    };
    let errors = apply(&net, &MapRef::default(), &patch(vec![edit])).unwrap_err();
    let [
        PatchError::ArmsChanged {
            edit,
            gone: g,
            new: n,
            ..
        },
    ] = &errors[..]
    else {
        panic!("{errors:?}");
    };
    assert_eq!(
        (edit.as_str(), g, n),
        ("roundabout-1", &vec![new], &vec![gone])
    );
    let text = errors[0].to_string();
    assert!(text.contains("way 999 from 1 to 2"), "{text}");
}

#[test]
fn edits_after_the_conversion_name_it_and_earlier_controls_are_dropped() {
    let net = grid(3);
    let into_centre = (0..net.roads.len())
        .find(|&r| net.roads[r].to_node == NodeId(4))
        .unwrap();
    let edits = patch(vec![
        Edit::JunctionControl {
            id: "signals".into(),
            junction: NodeRef::Osm { node: osm_node(4) },
            control: EndControl::Signals,
        },
        Edit::TurnLanes {
            id: "pocket".into(),
            road: key(&net, into_centre),
            turn_lanes: "left|through;right".into(),
        },
        roundabout(&net),
        Edit::JunctionControl {
            id: "stop".into(),
            junction: NodeRef::Osm { node: osm_node(4) },
            control: EndControl::Stop,
        },
    ]);
    let errors = apply(&net, &MapRef::default(), &edits).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(matches!(
        &errors[0],
        PatchError::Unresolved { edit, why: Unresolved::Deleted { by }, .. }
            if edit == "stop" && by == "roundabout-1"
    ));
    assert!(
        errors[0].to_string().contains("`roundabout-1` removed"),
        "{}",
        errors[0]
    );

    let valid = patch(edits[0].edits[..3].to_vec());
    let (out, _, warnings) = apply(&net, &MapRef::default(), &valid).unwrap();
    let road = &out.roads[into_centre];
    assert_eq!((road.lanes, road.turn_lanes.len()), (2, 0), "plain lanes");
    let text: Vec<String> = warnings.iter().map(ToString::to_string).collect();
    assert!(text.iter().any(|w| w.contains("signals")), "{text:?}");
    assert!(text.iter().any(|w| w.contains("turn lanes")), "{text:?}");
    assert!(
        text.iter()
            .any(|w| w.contains("`roundabout-1` overrides `signals`")),
        "{text:?}"
    );
}

#[test]
fn arms_too_short_for_the_ring_are_an_error() {
    let net = grid(3);
    let Edit::Roundabout {
        id, junction, arms, ..
    } = roundabout(&net)
    else {
        unreachable!()
    };
    let edit = Edit::Roundabout {
        id,
        junction,
        arms,
        radius_m: Some(195.0),
        lanes: None,
    };
    let errors = apply(&net, &MapRef::default(), &patch(vec![edit])).unwrap_err();
    let text = errors[0].to_string();
    assert!(
        text.contains("`roundabout-1`") && text.contains("radius"),
        "{text}"
    );
}

#[test]
fn a_converted_junction_keeps_traffic_moving() {
    let net = grid(3);
    let (out, refs, _) = apply(&net, &MapRef::default(), &patch(vec![roundabout(&net)])).unwrap();
    let ring: Vec<RoadId> = (0..4)
        .map(|n| {
            refs.road(&RoadRef::Created {
                edit: "roundabout-1".into(),
                n,
            })
            .unwrap()
        })
        .collect();
    let config = Config {
        target_vehicles: 120,
        ..Config::default()
    };
    let mut sim = InProcess::with_network(config, 3, out)
        .unwrap()
        .with_refs(refs);
    let mut snap = VehicleSnapshot::default();
    let mut standing: std::collections::HashMap<_, u32> = std::collections::HashMap::new();
    let (mut circulated, mut arrived) = (0, 0);
    for second in 1..=1200u32 {
        sim.step(10);
        sim.snapshot_into(&mut snap);
        let mut still = std::collections::HashMap::new();
        for i in 0..snap.len() {
            if ring.contains(&snap.road[i]) {
                circulated += 1;
                if snap.speed_mps[i] < 0.1 {
                    let s = standing.get(&snap.id[i]).copied().unwrap_or(0) + 1;
                    assert!(s < 20, "a ring vehicle stood 20 s at {second} s");
                    still.insert(snap.id[i], s);
                }
            }
        }
        standing = still;
        if second % 60 == 0 {
            let now = sim.status().arrived;
            assert!(now > arrived, "no arrival in the minute up to {second} s");
            arrived = now;
        }
    }
    assert!(circulated > 1000, "{circulated}");
    assert_eq!(sim.status().removed_stuck, 0);
    // Metrics name the ring roads by the edit that made them (ADR-0010).
    let metrics = sim.metrics();
    let first = metrics.roads.iter().find(|r| r.road == ring[0]).unwrap();
    let made = RoadRef::Created {
        edit: "roundabout-1".into(),
        n: 0,
    };
    assert_eq!(first.key, Some(made));
}

#[test]
fn a_patch_for_another_area_says_so_before_its_errors() {
    let net = grid(2);
    let made_on = MapRef {
        area: "bensheim-5km".into(),
        source_date: "2026-11-10".into(),
    };
    let here = MapRef {
        area: "bensheim-2km".into(),
        source_date: "2026-11-10".into(),
    };
    let gone = Edit::Close {
        id: "close-1".into(),
        road: RoadRef::Osm(OsmWayPart {
            way: 9,
            from_node: 1,
            to_node: 2,
        }),
    };
    let patch = Patch {
        map: Some(made_on),
        edits: vec![gone],
    };
    let errors = apply(&net, &here, std::slice::from_ref(&patch)).unwrap_err();
    assert_eq!(errors.len(), 2, "{errors:?}");
    let first = errors[0].to_string();
    assert!(
        first.contains("this patch was made for bensheim-5km; the map is bensheim-2km"),
        "{first}"
    );
    // On the right area, only the edit's own error.
    let errors = apply(&net, &MapRef::default(), &[Patch { map: None, ..patch }]).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
}

/// M5 trial, finding 10.
#[test]
fn regression_m5_13_a_junction_on_a_ring_cannot_become_a_roundabout() {
    let net = grid(3);
    let on_ring = Edit::Roundabout {
        id: "roundabout-2".into(),
        junction: NodeRef::Created {
            edit: "roundabout-1".into(),
            n: 0,
        },
        arms: vec![],
        radius_m: Some(5.0),
        lanes: None,
    };
    let errors = apply(
        &net,
        &MapRef::default(),
        &patch(vec![roundabout(&net), on_ring]),
    )
    .unwrap_err();
    let text = errors[0].to_string();
    assert!(
        text.contains("`roundabout-2`") && text.contains("on the ring of a roundabout"),
        "{text}"
    );
}
