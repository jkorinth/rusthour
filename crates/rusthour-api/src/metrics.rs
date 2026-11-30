//! A run's metrics (M5.6, ADR-0010) as plain data; see [`Metrics`].

use serde::{Deserialize, Serialize};

use crate::{Network, NodeId, NodeRef, Refs, RoadId, RoadRef};

/// Metrics of a run so far, from tick 0. Roads and movements carry their
/// stable keys (ADR-0008) beside their ids, so runs on differently patched
/// networks can be matched; only those with traffic are listed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    /// Simulated time covered (s).
    pub sim_time_s: f64,
    /// Network totals.
    pub network: NetworkMetrics,
    /// Trips that reached their destination.
    pub arrived: TripMetrics,
    /// Trips removed as stuck, up to where they stood.
    pub removed: TripMetrics,
    /// Roads any vehicle entered, by id.
    pub roads: Vec<RoadMetrics>,
    /// Movements any vehicle made, in the network's connection order.
    pub movements: Vec<MovementMetrics>,
}

/// Network totals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct NetworkMetrics {
    /// Vehicles that entered the network.
    pub spawned: u64,
    /// Vehicles on the network now; `spawned` is `arrived.trips +
    /// removed.trips + active`.
    pub active: u64,
    /// Arrivals per hour of simulated time.
    pub throughput_per_h: f64,
    /// Time vehicles spent on the network (h).
    pub vehicle_hours: f64,
    /// Distance they drove (km).
    pub vehicle_km: f64,
}

/// Means over finished trips; `None` without any.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TripMetrics {
    /// Trips.
    pub trips: u64,
    /// Mean time from entering the network to leaving it (s).
    pub mean_travel_time_s: Option<f64>,
    /// Mean time at each road's desired speed of driver and vehicle (s).
    pub mean_free_flow_s: Option<f64>,
    /// Mean delay, travel time minus free-flow time (s).
    pub mean_delay_s: Option<f64>,
    /// Mean times a vehicle came to a stand.
    pub mean_stops: Option<f64>,
    /// Mean distance (m).
    pub mean_distance_m: Option<f64>,
}

/// One road.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadMetrics {
    /// Its id on this network.
    pub road: RoadId,
    /// Its stable key, if it has one.
    pub key: Option<RoadRef>,
    /// Vehicles that entered it; `exits + removed` plus those still on it.
    pub entries: u32,
    /// Vehicles that left it onto the next road or arrived at its end.
    pub exits: u32,
    /// Vehicles removed on it as stuck.
    pub removed: u32,
    /// Exits per hour of simulated time.
    pub flow_per_h: f64,
    /// Mean speed of the vehicles on it, over time; `None` if never used.
    /// This and the queue and occupancy below are sampled once per
    /// simulated second.
    pub mean_speed_mps: Option<f64>,
    /// Mean vehicles on it below 5 km/h.
    pub mean_queue: f64,
    /// Most vehicles on it below 5 km/h at once.
    pub max_queue: u32,
    /// Time vehicles spent on it (h): occupancy integrated over time.
    pub vehicle_hours: f64,
}

/// One movement through a junction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MovementMetrics {
    /// The junction.
    pub junction: NodeId,
    /// Its stable key, if it has one.
    pub junction_key: Option<NodeRef>,
    /// The approach road.
    pub from_road: RoadId,
    /// Its stable key, if it has one.
    pub from_key: Option<RoadRef>,
    /// The exit road.
    pub to_road: RoadId,
    /// Its stable key, if it has one.
    pub to_key: Option<RoadRef>,
    /// Vehicles that made it.
    pub passages: u32,
    /// Mean approach delay: time on the approach road minus its free-flow
    /// time (s).
    pub mean_delay_s: f64,
}

/// `sum / n`, `None` for `n = 0`.
#[allow(clippy::cast_precision_loss)] // counts stay far below 2^52
fn mean(sum: f64, n: u64) -> Option<f64> {
    (n > 0).then(|| sum / n as f64)
}

fn trips(t: &rusthour_core::stats::TripTotals) -> TripMetrics {
    #[allow(clippy::cast_precision_loss)] // counts stay far below 2^52
    let stops = t.stops as f64;
    TripMetrics {
        trips: t.count,
        mean_travel_time_s: mean(t.travel_s, t.count),
        mean_free_flow_s: mean(t.free_flow_s, t.count),
        mean_delay_s: mean(t.delay_s(), t.count),
        mean_stops: mean(stops, t.count),
        mean_distance_m: mean(t.distance_m, t.count),
    }
}

/// The metrics of `engine`, running on `net` with keys `refs`.
#[allow(clippy::cast_precision_loss)] // counts stay far below 2^52
pub(crate) fn of(engine: &rusthour_core::Engine, net: &Network, refs: &Refs) -> Metrics {
    let s = engine.stats();
    let sim_time_s = engine.sim_time_ms() as f64 / 1000.0;
    let hours = sim_time_s / 3600.0;
    let sample_h = s.sample_s / 3600.0;
    let per_h = |n: u32| {
        if hours > 0.0 {
            f64::from(n) / hours
        } else {
            0.0
        }
    };
    let t = &s.roads;
    let roads: Vec<RoadMetrics> = (0..t.entries.len())
        .filter(|&r| t.entries[r] > 0)
        .map(|r| {
            let id = RoadId(u32::try_from(r).expect("road ids fit u32"));
            RoadMetrics {
                road: id,
                key: refs.road_ref(id).cloned(),
                entries: t.entries[r],
                exits: t.exits[r],
                removed: engine.stuck_by_road()[r],
                flow_per_h: per_h(t.exits[r]),
                mean_speed_mps: mean(t.speed_sum_mps[r], t.vehicle_samples[r]),
                mean_queue: mean(t.queue_samples[r] as f64, s.samples).unwrap_or(0.0),
                max_queue: t.queue_max[r],
                vehicle_hours: t.vehicle_samples[r] as f64 * sample_h,
            }
        })
        .collect();
    let m = &s.movements;
    let movements = (net.connections.iter().enumerate())
        .filter(|&(c, _)| m.passages.get(c).is_some_and(|&n| n > 0))
        .map(|(c, conn)| {
            let junction = net.roads[conn.from_road.0 as usize].to_node;
            MovementMetrics {
                junction,
                junction_key: refs.node_ref(junction).cloned(),
                from_road: conn.from_road,
                from_key: refs.road_ref(conn.from_road).cloned(),
                to_road: conn.to_road,
                to_key: refs.road_ref(conn.to_road).cloned(),
                passages: m.passages[c],
                mean_delay_s: m.delay_s[c] / f64::from(m.passages[c]),
            }
        })
        .collect();
    let vehicle_samples: u64 = t.vehicle_samples.iter().sum();
    let metres: f64 = t.speed_sum_mps.iter().sum::<f64>() * s.sample_s;
    Metrics {
        sim_time_s,
        network: NetworkMetrics {
            spawned: s.spawned,
            active: s.spawned - s.arrived.count - s.removed.count,
            throughput_per_h: if hours > 0.0 {
                s.arrived.count as f64 / hours
            } else {
                0.0
            },
            vehicle_hours: vehicle_samples as f64 * sample_h,
            vehicle_km: metres / 1000.0,
        },
        arrived: trips(&s.arrived),
        removed: trips(&s.removed),
        roads,
        movements,
    }
}
