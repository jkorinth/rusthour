//! A small hand-built town grid, shown when no `.rhnet` map is given or found.

use rusthour_api::{Connection, Network, Node, NodeId, OsmWayPart, Point, Road, RoadId};

use crate::camera::LANE_WIDTH_M;
use crate::map::MapSource;

/// Block size in meters.
const BLOCK_M: f64 = 120.0;
const COLUMNS: u32 = 5;
const ROWS: u32 = 4;
/// Urban speed limit, 50 km/h.
const SPEED_MPS: f64 = 50.0 / 3.6;

/// A 5 × 4 grid of two-way streets; the middle east–west street has two
/// lanes per direction, all others one. Every turn but a U-turn is allowed.
/// Nodes and streets carry negative OSM ids, the OSM convention for objects
/// not in the database, so edits can address them (ADR-0008 §1).
pub fn map() -> MapSource {
    let id = |col: u32, row: u32| NodeId(row * COLUMNS + col);
    let pos = |n: NodeId| Point {
        x: f64::from(n.0 % COLUMNS) * BLOCK_M,
        y: f64::from(n.0 / COLUMNS) * BLOCK_M,
    };
    let nodes = (0..COLUMNS * ROWS)
        .map(|i| Node {
            position: pos(NodeId(i)),
            osm_node: Some(osm_node(NodeId(i))),
        })
        .collect();

    let mut roads = Vec::new();
    let mut street = |a: NodeId, b: NodeId, lanes: u8| {
        let way = -1 - i64::try_from(roads.len() / 2).expect("a small grid");
        for (from, to) in [(a, b), (b, a)] {
            let mut road = one_way(from, to, pos(from), pos(to), lanes);
            road.osm = Some(OsmWayPart {
                way,
                from_node: osm_node(from),
                to_node: osm_node(to),
            });
            roads.push(road);
        }
    };
    for row in 0..ROWS {
        for col in 0..COLUMNS {
            if col + 1 < COLUMNS {
                street(
                    id(col, row),
                    id(col + 1, row),
                    if row == ROWS / 2 { 2 } else { 1 },
                );
            }
            if row + 1 < ROWS {
                street(id(col, row), id(col, row + 1), 1);
            }
        }
    }

    // Every turn at every node, except U-turns.
    let mut connections = Vec::new();
    for (i, from) in roads.iter().enumerate() {
        for (j, to) in roads.iter().enumerate() {
            if to.from_node == from.to_node && to.to_node != from.from_node {
                let id = |k: usize| RoadId(u32::try_from(k).expect("a small grid"));
                connections.push(Connection {
                    from_road: id(i),
                    to_road: id(j),
                });
            }
        }
    }

    MapSource {
        name: "demo".to_owned(),
        network: Network {
            nodes,
            roads,
            connections,
        },
        attribution: "Demo network".to_owned(),
        attribution_url: None,
        source_date: None,
    }
}

/// Node `n`'s made-up OSM id.
fn osm_node(n: NodeId) -> i64 {
    -1 - i64::from(n.0)
}

/// One direction of a street: its centerline sits right of the street's
/// center line, as with right-hand traffic.
fn one_way(from: NodeId, to: NodeId, a: Point, b: Point, lanes: u8) -> Road {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len = dx.hypot(dy);
    let offset = f64::from(lanes) * f64::from(LANE_WIDTH_M) / 2.0;
    let (ox, oy) = (dy / len * offset, -dx / len * offset);
    Road {
        from_node: from,
        to_node: to,
        geometry: vec![
            Point {
                x: a.x + ox,
                y: a.y + oy,
            },
            Point {
                x: b.x + ox,
                y: b.y + oy,
            },
        ],
        speed_limit_mps: SPEED_MPS,
        lanes,
        name: None,
        osm: None,
        roundabout: false,
        class: rusthour_api::RoadClass::Unknown,
        priority_road: false,
        end_control: rusthour_api::EndControl::None,
        turn_lanes: vec![],
    }
}
