# ADR-0010: Run metrics (M5.6)

- **Status:** proposed
- **Date:** 2026-11-30
- **Roadmap:** M5.6; M5.8 (`compare`) and M7 (CSV/Parquet, live overlay)
  build on it
- **Builds on:** ADR-0004 (step pipeline, no allocations in the step,
  determinism), ADR-0005 §2 (routing's stop-line delay), ADR-0008 (stable
  keys)

## Context

M5's acceptance is a statistical before/after report: replace a junction,
run both networks, compare. That needs numbers per run that mean the same
on both networks: per trip, per road and per junction movement, plus
network totals. Collecting them runs inside the step loop, whose budget is
≤ 5.2 M instructions per `step_multilane/5000` step (ADR-0004 addendum
M5.10), and must not change any result.

## Decision

### 1. Where and how

- `rusthour-core::stats::Stats`, owned by the `Engine` and written by the
  phases through a few calls: `spawn` (phase 1 and `Engine::spawn*`),
  `transfer` (phase 6), `finish` (phase 7: arrival or stuck removal),
  `stop` (phase 7's stuck check, when a vehicle's standing count starts)
  and `sample` (after phase 7). Nothing reads it back: it is not hashed,
  and the golden hash is unchanged.
- Per road and per movement, arrays sized at construction; per vehicle
  slot, one small record (`Trip`) that grows with the vehicle store, as its
  columns do. Trips are summed, not listed. The allocation test stays green
  with metrics on.
- `Config::metrics` (default `true`) turns collection off; every call then
  returns at once.

### 2. Definitions

Times are in simulated seconds; an event in phases 6 and 7 counts at the
end of its step (`tick + 1`), a spawn at its start.

- **Trip** (arrived, and separately removed as stuck):
  - *travel time*: leaving the network minus entering it (`depart_tick`).
    Time waiting to enter (the origin's queue) is not included.
  - *free-flow time*: each road driven at the driver's desired speed,
    `min(desired factor × limit, vehicle cap)` (IDM `v0`): road length over
    it, summed; the last road up to where a removed vehicle stood.
  - *delay*: travel time minus free-flow time. Acceleration from the entry
    speed and to `v0` after a stop counts as delay. Erratic noise can make
    a free-flowing trip's delay slightly negative.
  - *stops*: times the speed fell below 0.1 m/s (the stuck threshold), from
    moving; a vehicle that enters standing counts one.
  - *distance*: road lengths driven, up to where a removed vehicle stood.
- **Road** (`entries`, `exits` exact; the rest sampled):
  - *entries*: spawned on it or moved onto it; *exits*: moved off it or
    arrived at its end. `entries = exits + removed as stuck + on it now`.
    Roads crossed within one step count an entry and an exit each.
  - *flow*: exits per hour of simulated time.
  - Sampled once per simulated second (`SAMPLE_MS`; every step for steps
    of 1 s or more), each sample standing for that second:
    *occupancy* (vehicles on it, integrated: vehicle-hours), *mean speed*
    (mean speed of the vehicles on it over the samples, so the
    time-weighted space mean), *queue* (vehicles below 5 km/h; mean per
    sample and max in one sample).
- **Movement** (a `Network::connections` entry): *passages* and *mean
  approach delay*: per passage, the time from entering the approach road
  to crossing its end, minus the free-flow time of that road. It holds the
  queue, the hold at the line and the braking; the start-up after the line
  falls on the next road and so into the trip's delay, not the movement's.
  Routing's `held_ticks` (ADR-0005 §2) counts only the time a lane head is
  held at the line, not the time queued behind it, so it is not reused.
  A vehicle that crosses several roads in one step gives a passage only for
  the first movement.
- **Network:** vehicles spawned and still active, throughput (arrivals per
  hour), vehicle-hours and vehicle-km (from the samples), and the trip
  means above.

### 3. API and output

- `Simulation::metrics() -> Metrics`, built on demand (it allocates; call
  it at the end of a run or a few times per second). `Metrics` holds
  `sim_time_s`, `network`, `arrived` and `removed` (`TripMetrics`: count
  and means, `null` without trips), `roads` and `movements`. Only roads
  and movements with traffic are listed.
- Each road carries its id and its stable key (`RoadRef`, ADR-0008); each
  movement its junction, approach and exit roads, each with id and key. So
  M5.8 can match items across differently patched networks by key, and
  fall back to ids for items without one.
  Keys come from `InProcess::with_refs(refs)`, the `Refs` that `apply`
  returned, so roads and junctions an edit created (a roundabout's ring,
  ADR-0008 addendum M5.3) keep their `{ edit, n }` keys; without it, only
  items with OSM ids have one. `rusthour run` passes them.
- `rusthour run --metrics`, or `metrics = true` in a scenario file (M5.5),
  adds `metrics` to the JSON. It is an option,
  not always on: on bensheim-5km the roads and movements make 2.6 MB.

### 4. Cost

Callgrind, instructions per `step_multilane/5000` step (200 steps after
3,000; `main` at 71b55fb):

| Build | Instructions per step |
| --- | ---: |
| `main` | 5.162 M |
| M5.6, metrics off | 5.191 M |
| M5.6, metrics on, sampled every second | 5.227 M (+1.3%) |
| M5.6, metrics on, sampled every step (first try) | 5.522 M (+7.0%) |

Sampling every road every step cost 7%, mostly walking every lane; once a
second costs a tenth of that. With metrics on the step is 0.5% over the
5.2 M target, so the criterion benches run with metrics off and the target
stays the model's. bensheim-5km, 5,000 vehicles, 2 simulated hours,
release: same state hash, 81 s with `--metrics` against 83 s for `main`
run at the same time (noise).

## Alternatives considered

- **A list of trips:** grows with the run (16,000 trips in 2 h on
  bensheim-5km) and needs its own output format; M7.2 can add a capped
  list if distributions are wanted. Sums give the means `compare` needs.
- **Occupancy and speed from entry and exit times** (exact, no sampling):
  needs the live vehicles' partial times at every snapshot; sampling is
  simpler and exact enough at one second.
- **Metrics always on, no switch:** the "metrics change nothing" property
  then has nothing to compare against, and benches would measure them.

## Consequences

- M5.8 compares runs by these definitions; a change to them is a change to
  every comparison and needs an addendum here.
- Mean speed is `null` for a road no sample saw a vehicle on, even if
  vehicles crossed it between samples (short roads).
