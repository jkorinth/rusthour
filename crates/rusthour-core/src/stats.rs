//! Metrics of a run (M5.6, ADR-0010): trips, roads and movements, summed
//! into arrays sized at construction, so the step loop doesn't allocate
//! (per-slot columns grow only with the vehicle store). Nothing here feeds
//! back into the simulation, and none of it is hashed.

use crate::network::Network;
use crate::vehicle::Vehicles;
use crate::vehicle::idm::IdmParams;

/// Roads are sampled once per this much simulated time (or every step, for
/// longer steps): every step cost about 7% of the step.
pub const SAMPLE_MS: u32 = 1000;

/// Below this speed a vehicle counts as queued: 5 km/h.
pub const QUEUE_SPEED_MPS: f64 = 5.0 / 3.6;

/// Sums over finished trips (arrived, or removed as stuck).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TripTotals {
    /// Trips.
    pub count: u64,
    /// Time from entering the network to leaving it (s).
    pub travel_s: f64,
    /// Time the same distance takes at each road's desired speed of the
    /// driver and vehicle, `min(factor × limit, vehicle cap)` (s).
    pub free_flow_s: f64,
    /// Times the vehicle came to a stand, below 0.1 m/s.
    pub stops: u64,
    /// Distance driven (m).
    pub distance_m: f64,
}

impl TripTotals {
    /// Total delay, travel time minus free-flow time (s).
    #[must_use]
    pub fn delay_s(&self) -> f64 {
        self.travel_s - self.free_flow_s
    }

    fn add(&mut self, travel_s: f64, trip: &Trip) {
        self.count += 1;
        self.travel_s += travel_s;
        self.free_flow_s += trip.free_flow_s;
        self.stops += u64::from(trip.stops);
        self.distance_m += trip.distance_m;
    }
}

/// Per road, indexed by road id.
#[derive(Debug, Clone, Default)]
pub struct RoadTotals {
    /// Vehicles that entered: spawned on it or moved onto it.
    pub entries: Vec<u32>,
    /// Vehicles that left: onto the next road or arrived at its end.
    pub exits: Vec<u32>,
    /// Vehicles on it, summed over the samples: its occupancy integrated
    /// over time, in units of [`Stats::sample_s`].
    pub vehicle_samples: Vec<u64>,
    /// Sum of the speeds of those vehicles (m/s).
    pub speed_sum_mps: Vec<f64>,
    /// Vehicles on it below [`QUEUE_SPEED_MPS`], summed over the samples.
    pub queue_samples: Vec<u64>,
    /// Most vehicles below [`QUEUE_SPEED_MPS`] on it in one sample.
    pub queue_max: Vec<u32>,
}

/// Per movement (a `Network::connections` entry), indexed as there.
#[derive(Debug, Clone, Default)]
pub struct MovementTotals {
    /// Vehicles that made it.
    pub passages: Vec<u32>,
    /// Sum of their approach delays: time on the road before the movement
    /// minus its free-flow time (s).
    pub delay_s: Vec<f64>,
}

/// One vehicle's trip so far, per slot.
#[derive(Debug, Clone, Copy, Default)]
struct Trip {
    /// Tick it entered its current road.
    entered_tick: u64,
    free_flow_s: f64,
    distance_m: f64,
    stops: u32,
}

/// The metrics of a run; see the module doc.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    on: bool,
    dt_s: f64,
    /// Steps between samples.
    period: u64,
    /// Steps since the last sample.
    since_sample: u64,
    /// Road samples taken, one per [`Self::sample_s`].
    pub samples: u64,
    /// Simulated time each sample stands for (s).
    pub sample_s: f64,
    /// Vehicles that entered the network.
    pub spawned: u64,
    /// Trips that reached their destination.
    pub arrived: TripTotals,
    /// Trips removed as stuck, up to where they stood.
    pub removed: TripTotals,
    /// Per road.
    pub roads: RoadTotals,
    /// Per movement.
    pub movements: MovementTotals,
    /// Movements by from road: `connection[first[r]..first[r + 1]]`.
    first: Vec<u32>,
    connection: Vec<u32>,
    /// Per movement, its to road.
    to: Vec<u32>,
    trips: Vec<Trip>,
}

/// The trip in `slot`, growing the column with the vehicle store; a
/// vehicle placed without [`Stats::spawn`] (engine unit tests) starts empty.
fn trip(trips: &mut Vec<Trip>, slot: usize) -> &mut Trip {
    if slot >= trips.len() {
        trips.resize(slot + 1, Trip::default());
    }
    &mut trips[slot]
}

/// The free-flow time of `p` over `length_m` of `road`.
fn free_flow_s(net: &Network, road: u32, p: &IdmParams, length_m: f64) -> f64 {
    length_m / p.v0(net.roads[road as usize].speed_limit_mps)
}

impl Stats {
    /// Empty metrics for `net`; `on = false` counts nothing.
    #[must_use]
    pub fn new(net: &Network, dt_ms: u32, on: bool) -> Self {
        let n = if on { net.roads.len() } else { 0 };
        let m = if on { net.connections.len() } else { 0 };
        let mut first = vec![0u32; n + 1];
        for &(from, _) in net.connections.iter().take(m) {
            first[from as usize + 1] += 1;
        }
        for i in 0..n {
            first[i + 1] += first[i];
        }
        let mut fill = first.clone();
        let mut connection = vec![0; m];
        for (c, &(from, _)) in (0u32..).zip(net.connections.iter().take(m)) {
            connection[fill[from as usize] as usize] = c;
            fill[from as usize] += 1;
        }
        Self {
            on,
            dt_s: f64::from(dt_ms) / 1000.0,
            period: u64::from((SAMPLE_MS / dt_ms.max(1)).max(1)),
            sample_s: f64::from((SAMPLE_MS / dt_ms.max(1)).max(1) * dt_ms) / 1000.0,
            roads: RoadTotals {
                entries: vec![0; n],
                exits: vec![0; n],
                vehicle_samples: vec![0; n],
                speed_sum_mps: vec![0.0; n],
                queue_samples: vec![0; n],
                queue_max: vec![0; n],
            },
            movements: MovementTotals {
                passages: vec![0; m],
                delay_s: vec![0.0; m],
            },
            first,
            connection,
            to: net.connections.iter().take(m).map(|&(_, to)| to).collect(),
            ..Self::default()
        }
    }

    /// The index of movement `from → to` in [`Self::movements`], if counted.
    #[must_use]
    pub fn movement(&self, from: u32, to: u32) -> Option<usize> {
        let r = from as usize;
        let range = *self.first.get(r)? as usize..*self.first.get(r + 1)? as usize;
        self.connection[range]
            .iter()
            .map(|&c| c as usize)
            .find(|&c| self.to[c] == to)
    }

    /// A vehicle entered `road` in `slot` at the start of step `tick`.
    pub(crate) fn spawn(&mut self, slot: u32, road: u32, tick: u64) {
        if !self.on {
            return;
        }
        *trip(&mut self.trips, slot as usize) = Trip {
            entered_tick: tick,
            ..Trip::default()
        };
        self.spawned += 1;
        self.roads.entries[road as usize] += 1;
    }

    /// The vehicle in `slot` left `passed[0]` at the end of step `tick` and
    /// drove through `passed[1..]` onto `to`.
    pub(crate) fn transfer(
        &mut self,
        net: &Network,
        slot: u32,
        p: &IdmParams,
        passed: &[u32],
        to: u32,
        tick: u64,
    ) {
        if !self.on {
            return;
        }
        let now = tick + 1;
        let movement = self.movement(passed[0], passed.get(1).copied().unwrap_or(to));
        let trip = trip(&mut self.trips, slot as usize);
        #[allow(clippy::cast_precision_loss)] // ticks stay far below 2^52
        let on_road_s = (now - trip.entered_tick) as f64 * self.dt_s;
        trip.entered_tick = now;
        let onto = passed[1..].iter().chain([&to]);
        for (i, (&r, &n)) in passed.iter().zip(onto).enumerate() {
            let length_m = net.roads[r as usize].length_m;
            let free_s = free_flow_s(net, r, p, length_m);
            trip.free_flow_s += free_s;
            trip.distance_m += length_m;
            self.roads.exits[r as usize] += 1;
            self.roads.entries[n as usize] += 1;
            // Roads crossed within the step have no time of their own.
            if i == 0
                && let Some(c) = movement
            {
                self.movements.passages[c] += 1;
                self.movements.delay_s[c] += on_road_s - free_s;
            }
        }
    }

    /// The vehicle in `slot` left the network at the end of step `tick`:
    /// arrived at the end of `road`, or removed `pos_m` into it.
    pub(crate) fn finish(
        &mut self,
        net: &Network,
        slot: u32,
        p: &IdmParams,
        (road, pos_m): (u32, f64),
        (depart_tick, tick): (u64, u64),
        arrived: bool,
    ) {
        if !self.on {
            return;
        }
        let trip = trip(&mut self.trips, slot as usize);
        let length_m = net.roads[road as usize].length_m;
        let driven_m = if arrived {
            length_m
        } else {
            pos_m.min(length_m)
        };
        trip.free_flow_s += free_flow_s(net, road, p, driven_m);
        trip.distance_m += driven_m;
        #[allow(clippy::cast_precision_loss)] // ticks stay far below 2^52
        let travel_s = (tick + 1 - depart_tick) as f64 * self.dt_s;
        if arrived {
            self.roads.exits[road as usize] += 1;
            self.arrived.add(travel_s, trip);
        } else {
            self.removed.add(travel_s, trip);
        }
    }

    /// The vehicle in `slot` came to a stand.
    pub(crate) fn stop(&mut self, slot: usize) {
        if self.on {
            trip(&mut self.trips, slot).stops += 1;
        }
    }

    /// Adds every road's vehicles, speeds and queue at the end of every
    /// [`SAMPLE_MS`] of steps.
    pub(crate) fn sample(&mut self, net: &Network, vs: &Vehicles) {
        if !self.on {
            return;
        }
        self.since_sample += 1;
        if self.since_sample < self.period {
            return;
        }
        self.since_sample = 0;
        self.samples += 1;
        let t = &mut self.roads;
        for (r, road) in (0u32..).zip(&net.roads) {
            let (mut n, mut queue, mut speeds) = (0u32, 0u32, 0.0);
            for lane in 0..road.lanes {
                for &s in vs.lane(vs.lane_id(r, lane)) {
                    let v = vs.speed_mps[s as usize];
                    n += 1;
                    speeds += v;
                    queue += u32::from(v < QUEUE_SPEED_MPS);
                }
            }
            let r = r as usize;
            t.vehicle_samples[r] += u64::from(n);
            t.speed_sum_mps[r] += speeds;
            t.queue_samples[r] += u64::from(queue);
            t.queue_max[r] = t.queue_max[r].max(queue);
        }
    }
}
