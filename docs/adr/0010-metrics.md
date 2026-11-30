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

## Addendum (M5.8): comparing two results

`rusthour compare A B` reads two multi-seed results of `rusthour run`
(`"format": 2`, M5.7) and compares them.

### Headline values

Five values are compared: throughput, stuck removals per arrival, mean
travel time, mean delay (both for arrived trips) and vehicle-hours. Each
side gets its mean and a 95% confidence interval (Student's t, n − 1
degrees of freedom). The difference B − A also gets a 95% interval:

- **Paired by seed** when both results ran the same seeds, which is the
  usual case: the interval comes from the per-seed differences
  `B(s) − A(s)`. The seed fixes the demand stream and the driver draws, so
  part of the variation between seeds is common to A and B, and pairing
  removes it. Pairing never biases the estimate: when the seeds' results
  are not correlated, it only costs a degree of freedom.
- **Welch's t test** otherwise. It does not assume the two sides have equal
  variances or equal numbers of seeds, and its degrees of freedom come from
  Welch–Satterthwaite.
- A difference is **significant** when its interval excludes 0, which is a
  two-sided test at the 5% level.

There are no p-values: the interval says the same thing and also gives the
size of the difference. The t quantiles come from a table (df 1–30, 40, 60,
120, ∞), with `ln t` interpolated linearly in `1/df` for the fractional df
of Welch's test. This is within 0.004 of the exact value from df 3 up, so
it needs no dependency.

**Measured pairing gain.** On the demo below (10 seeds), the per-seed
results of A and B correlate with r = 0.19 (throughput) to 0.56
(vehicle-hours). The paired intervals are 3% to 28% narrower than Welch's.
The gain is modest because `RandomOd` (M2) draws origins and destinations
by index into the list of routable roads. An edit that adds roads (a
roundabout's ring) shifts those indices, so the same seed gives a
different set of trips. If origins and destinations were drawn by stable
key, the correlation would be much higher. That is a candidate for the
M6.1 demand model, not a change to make here.

### Effect size

The effect size is **Hedges' g**: the difference of the means divided by
the pooled standard deviation of the two sides, multiplied by
`1 − 3 / (4 (nA + nB) − 9)`. Its size words follow Cohen: below 0.2
negligible, below 0.5 small, below 0.8 medium, otherwise large.

- g is not d_z, the mean difference divided by the SD of the differences.
  g measures the change against the variation between seeds, so it means
  the same for a paired comparison and for Welch's, and it does not grow
  just because pairing removed noise.
- The correction matters at the seed counts used here: 0.96 for 10 seeds
  per side.

The verdict combines the interval and the effect size, for example:

> B increases mean delay by 12.0 s (95% CI 11.6 to 12.4 s), large effect:
> worse.

For the five values, "better" means more throughput and less of everything
else. The five tests are not corrected for multiple comparisons. When
nothing changed, there is about a 23% chance (1 − 0.95⁵) that at least one
of them looks significant. Read a single significant value next to its
effect size.

### Roads and junctions

This part needs per-run metrics on both sides (`run --metrics`).

**Matching.** Roads and junctions are matched by their stable key
(ADR-0008); items without a key are matched by their id. A road missing
from a run's metrics had no traffic in that run and counts as 0 there.
Items with traffic on only one side are listed separately ("only in A",
"only in B"): these are the roads and junctions an edit created or
removed, or that had no traffic on the other side.

**Edited junctions.** Each `junction_control` or `roundabout` edit in
either scenario echo defines a group: its target junction plus the
junctions it created (`{ edit, n }` keys). For each run the group reports:

- *vehicles entering*: passages of movements at the group's junctions
  whose approach road was not created by the edit, so ring → ring and
  ring → exit movements are not counted;
- *approach delay in total*: passages × mean approach delay, summed over
  every movement at the group's junctions. This includes the time on
  roads the edit created, such as the ring;
- *approach delay per vehicle*: the total divided by the vehicles entering.

On the target junction before the edit and on the ring after it, these
measure the same vehicles over the same arms, so they can be compared.

**Rankings.** Roads are ranked by the size of their mean change in flow,
and junctions by the size of their mean change in total approach delay
(veh·h). Each line carries the interval of its difference. With hundreds
of items, about 5% look significant by chance, so these intervals describe
the changes; they are not tests.

### Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Normal run. |
| 1 | A file can't be read or is not a multi-seed result. |
| 2 | Usage error. |
| 3 | `--fail-if-worse <value>` was given and B is significantly worse in that value. |

### Demo

Setup: bensheim-5km, the crossing at node 11324171 (Berliner Ring,
Robert-Bosch-Straße and Hagenstraße, signalled) against the M5.3 roundabout
edit; 5,000 vehicles, 1 h, seeds 1–10, default mixes, release build.

| | A (signals) | B (roundabout) | B − A (95% CI) | g |
| --- | ---: | ---: | --- | ---: |
| throughput (veh/h) | 5,567 | 5,529 | −38 (−152 to 76) | −0.30 |
| stuck removals (per 1000 arrivals) | 4.2 | 3.7 | −0.5 (−1.3 to 0.4) | −0.40 |
| mean delay (s) | 992.1 | 993.9 | +1.9 (−13.7 to 17.4) | +0.09 |
| edited junction: vehicles entering | 986 | 1,111 | +126 (83 to 168) | |
| edited junction: delay per vehicle (s) | 63.7 | 97.7 | +33.9 (24.5 to 43.3) | |

- **Network:** there is no significant difference in any of the headline
  values.
- **The junction itself:** 13% more vehicles pass it, and each waits about
  half as long again. This repeats the M5.3 sanity check, now with
  intervals. The likely cause is the same as there: the entry capacity of
  this engine's roundabouts (ADR-0009, now in the backlog).
- **Roads:** Berliner Ring gains about 75 veh/h on each side of the
  junction, and the B 47 loses about 60 veh/h. Routing no longer expects a
  red light at the junction, so traffic moves onto it.

## Addendum (M5.9): delay against demand

M5.8 measured a mean delay of about 990 s against about 1,380 s of travel
time at 5,000 vehicles. That is a plausible result for a jammed network,
or a free-flow time that is too short. This check separates the two:
delay must go to about the junctions' own cost at very low demand and grow
smoothly with demand.

Setup: bensheim-5km, 1 simulated hour, seeds 1 and 2 (means shown),
default mixes, release build, `main` at 9a1eeba. *TTI* is the travel time
index, travel time over free-flow time.

| Vehicles | Throughput (veh/h) | Travel time (s) | Free-flow (s) | Delay (s) | TTI | Stops per trip | Removed per 1000 arrivals |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 50 | 602 | 286 | 252 | 34 | 1.14 | 1.0 | 0 |
| 500 | 4,092 | 402 | 314 | 89 | 1.28 | 2.6 | 0 |
| 1,000 | 5,738 | 542 | 354 | 188 | 1.53 | 5.9 | 0 |
| 2,000 | 6,210 | 826 | 402 | 424 | 2.05 | 13.9 | 0 |
| 5,000 | 5,530 | 1,392 | 388 | 1,004 | 3.59 | 32.2 | 4.5 |

**The free-flow time is right.** Delay grows smoothly with demand. At 50
vehicles, the remaining 34 s is what the junctions cost a lone driver, and
the movement delays account for all of it (35 s per trip):

- signals: 2.4 per trip, 7.2 s each, so 17 s per trip;
- stop signs and give-way signs: about 1 s per trip;
- the other passages, 35 per trip at 0.5 s each, so 17 s: mostly the
  start-up after a stop at a signal (it falls on the next road, §2), and
  yielding by rank at unsigned junctions.

The free-flow time cannot hide a delay of this size. It uses each
driver's own desired speed (`min(desired factor × limit, cap)`), the
speed the driver would actually reach. It covers the whole length the
vehicle drives, because there is no extra path through junctions, and a
vehicle that enters an empty lane enters at that speed. The free-flow time
grows from 252 s to about 400 s with demand because routing sends trips
around jams, so they drive farther (2.5 km to 3.5 km). It does not change
the delay.

**5,000 vehicles is a jammed network.** Throughput peaks at about 6,200
trips/h near 2,000 vehicles and falls beyond that. At 5,000, trips take
3.6 times their free-flow time, with about 32 stops each. M2 chose 5,000
as a performance target and a gridlock stress test (the M2 acceptance
check, ADR-0004), not as a realistic level of traffic. For ordinary town
traffic in this area, use 500 to 1,000 vehicles (TTI 1.3 to 1.5, about what
a busy town sees at rush hour); 2,000 is a peak at capacity. The worked example
(`examples/ab-roundabout`) uses 1,000.

At 1,000 vehicles, the M5.8 demo's roundabout looks different. 595
vehicles enter it instead of 298, and each waits 1.6 s instead of 13.3 s.
The headline values still show no significant change (10 seeds). At 5,000,
the roundabout's entry capacity (ADR-0009) is the limit. At 1,000 it is
not.

## Addendum (M5.13): fixed quantities, cut-off roads

The M5 trial found two ways `compare` misleads.

**Vehicle-hours are not compared.** The demand model keeps a fixed number
of vehicles on the network (M2), so vehicle-hours are about vehicles ×
duration whatever the network does: 994 ± 0 veh·h at 1,000 vehicles for an
hour. A difference of 1 veh·h (0.1%) then had a near-zero spread and was
called a "large effect", and between runs of different durations g reached
+524. `compare` now compares throughput, stuck removals, mean travel time
and mean delay only, and `--fail-if-worse` takes those four. `run` still
reports vehicle-hours per seed and in its summary. They return to `compare`
when demand stops being a fixed fleet (M6.1).

**No effect size without spread.** Hedges' g is `null` ("n/a" in the text)
when the pooled standard deviation is below 0.1% of the larger mean, not
only when it is zero. Such a value doesn't vary between seeds, and g would
divide by rounding noise. The verdict then gives the difference and its
interval without an effect size word. The threshold is far below the
spread of the compared values in the M5.8 and M5.9 runs (1–3% of the mean).

**Cut-off roads.** If closures cut roads off the rest of the map, no trips
start, end or pass there. B can then look better in travel time and delay
only because it makes fewer, shorter trips. `run` records the cut-off in
its result (`cut_off`: the closing edits and the number of roads), and
`compare` warns per side that the two compare different trips.

**Edits.** The report lists each side's edits (speed limits, closures,
lanes, controls and roundabouts, with road and street names where the map
can be read), not only the edited junctions it measures.
