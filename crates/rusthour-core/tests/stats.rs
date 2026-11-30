//! Metrics (M5.6, ADR-0010): what `stats` counts, and that counting changes
//! nothing.

use proptest::prelude::*;
use rusthour_core::network::{EndControl, Network, Road};
use rusthour_core::vehicle::idm::IdmParams;
use rusthour_core::{Config, Engine};

#[allow(dead_code)] // `multilane_grid` is for the benches
#[path = "../benches/grid.rs"]
mod grid;

const LENGTH_M: f64 = 300.0;

fn road(from: u32, to: u32, dir: [f64; 2]) -> Road {
    Road {
        from,
        to,
        length_m: LENGTH_M,
        speed_limit_mps: 14.0,
        lanes: 1,
        start_dir: dir,
        end_dir: dir,
        roundabout: false,
        class: 0,
        priority_road: false,
        end_control: EndControl::None,
        turn_lanes: vec![],
    }
}

/// Road 0 west of node 1 and road 1 east of it, in a line; road 2 joins
/// from the south, so signals at node 1 run two phases.
fn tee(control: EndControl) -> Network {
    let mut roads = vec![
        road(0, 1, [1.0, 0.0]),
        road(1, 2, [1.0, 0.0]),
        road(3, 1, [0.0, 1.0]),
    ];
    roads[0].end_control = control;
    roads[2].end_control = control;
    Network {
        nodes: vec![
            [-LENGTH_M, 0.0],
            [0.0, 0.0],
            [LENGTH_M, 0.0],
            [0.0, -LENGTH_M],
        ],
        roads,
        connections: vec![(0, 1), (2, 1)],
    }
}

fn car() -> IdmParams {
    let (a, b) = (1.5, 2.0);
    IdmParams {
        desired_speed_factor: 1.0,
        time_headway_s: 1.5,
        max_accel_mps2: a,
        comfort_decel_mps2: b,
        min_gap_m: 2.0,
        length_m: 4.5,
        max_speed_mps: f64::INFINITY,
        sqrt_ab: f64::sqrt(a * b),
    }
}

/// Runs one car over roads 0 and 1 from tick `start`; returns its trip
/// delay and the delay of movement 0 → 1, in seconds, and its stops.
fn one_trip(control: EndControl, start: u64) -> (f64, f64, u64) {
    let mut e = Engine::with_network(Config::default(), 1, tee(control));
    e.step(start);
    e.spawn(&[0, 1], car()).unwrap();
    e.step(1200);
    let s = e.stats();
    assert_eq!((s.spawned, s.arrived.count, s.removed.count), (1, 1, 0));
    assert!((s.arrived.distance_m - 2.0 * LENGTH_M).abs() < 1e-9);
    let m = s.movement(0, 1).unwrap();
    assert_eq!(s.movements.passages[m], 1);
    (s.arrived.delay_s(), s.movements.delay_s[m], s.arrived.stops)
}

#[test]
fn free_flow_trips_have_about_zero_delay() {
    let (trip, movement, stops) = one_trip(EndControl::None, 0);
    assert_eq!(stops, 0);
    // Events count at the end of the step that crosses the line: < 0.1 s late.
    assert!((0.0..0.11).contains(&trip), "{trip}");
    assert!((0.0..0.11).contains(&movement), "{movement}");
}

#[test]
fn a_red_light_delays_by_the_rest_of_the_red_and_a_stop() {
    // The car would cross the line after 300 m / 14 m/s ≈ 21.5 s; start it
    // so that it meets the line with 25 s of red left.
    let cross_ticks = 215;
    let mut probe = Engine::with_network(Config::default(), 1, tee(EndControl::Signals));
    let (start, red_left_s) = (0..600u64)
        .find_map(|start| {
            probe.step(1);
            let (_, light, next_s) = probe.signals().find(|&(r, ..)| r == 0).unwrap();
            let red = light == rusthour_core::control::signal::Light::Red;
            (red && next_s <= 25.0).then(|| (start + 1 - cross_ticks, next_s))
        })
        .unwrap();
    let (trip, movement, stops) = one_trip(EndControl::Signals, start);
    assert_eq!(stops, 1);
    // It waits out the red, plus the time lost braking from and accelerating
    // to 14 m/s at b = 2 and a = 1.5 m/s² (v/2b + v/2a), plus up to 4 s for
    // IDM's slow approach to v0.
    let lost_s = 14.0 / 4.0 + 14.0 / 3.0;
    assert!(
        (red_left_s + lost_s..red_left_s + lost_s + 4.0).contains(&trip),
        "delay {trip} s, red left {red_left_s} s"
    );
    // The movement's delay ends at the line: it has the red and the
    // braking, not the start-up after it.
    assert!(
        (red_left_s..trip - 14.0 / 3.0 + 1.0).contains(&movement),
        "{movement} vs {trip}"
    );
}

fn busy(seed: u64, vehicles: u32, metrics: bool) -> Engine {
    let config = Config {
        target_vehicles: vehicles,
        stuck_timeout_s: 20,
        metrics,
        ..Config::default()
    };
    let mut e = Engine::with_network(config, seed, grid::grid(4));
    e.step(1000);
    e
}

proptest! {
    #[test]
    fn trips_and_road_counts_balance(seed in any::<u64>(), vehicles in 1..80u32) {
        let e = busy(seed, vehicles, true);
        let s = e.stats();
        let live = e.vehicles().live_count() as u64;
        prop_assert_eq!(s.spawned, s.arrived.count + s.removed.count + live);
        prop_assert_eq!(s.removed.count, u64::from(e.removed_stuck()));
        let vs = e.vehicles();
        for (r, road) in grid::grid(4).roads.iter().enumerate() {
            let r32 = u32::try_from(r).unwrap();
            let on_road: usize = (0..road.lanes).map(|l| vs.lane(vs.lane_id(r32, l)).len()).sum();
            prop_assert_eq!(
                u64::from(s.roads.entries[r]),
                u64::from(s.roads.exits[r]) + u64::from(e.stuck_by_road()[r]) + on_road as u64,
                "road {}", r
            );
        }
    }

    #[test]
    fn metrics_do_not_change_the_state(seed in any::<u64>(), vehicles in 1..80u32) {
        prop_assert_eq!(busy(seed, vehicles, true).state_hash(), busy(seed, vehicles, false).state_hash());
    }
}
