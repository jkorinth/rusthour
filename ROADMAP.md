# Rust Hour — Project Brief & Roadmap

*A traffic simulator where every hour is rush hour.*

> **This is the central planning document.** Agents claim, update and complete
> items here. Process rules live in [AGENTS.md](AGENTS.md).

## 1. Vision

A microscopic traffic simulator built on real OpenStreetMap road networks,
with two faces:

- **Interactive ("anthill") mode** — watch thousands of vehicles move through a
  city in the browser or natively; speed time up or down, change parameters
  live, edit intersections and see the effect immediately.
- **Analysis mode (CLI)** — run deterministic, multi-seed batch simulations of
  full days and compare scenarios statistically, e.g. *"replacing this
  crossroads with a roundabout changes mean travel time by X ± Y"*.

What makes it different from existing tools (e.g. A/B Street, which uses a
discrete-event model): **continuous car-following physics with heterogeneous
driver personalities**, explicit time-of-day/weekday demand, and rigorous A/B
statistics.

## 2. Core concepts

| Concept | Approach |
| --- | --- |
| Map | OSM → `osm2streets` → simplified lane-level network in our own compact format |
| Car-following | Intelligent Driver Model (IDM) |
| Lane changing | MOBIL (politeness factor per driver) |
| Drivers | Parameter profiles: aggressive, normal, cautious, erratic (noise on parameters) |
| Vehicles | Classes: car, van, truck, bus, (bike later) — length, accel, braking, top speed |
| Demand | Agents with activity chains (home → work → shop → home); departure times from time-of-day × weekday profiles; through-traffic via boundary/highway nodes |
| Routing | A* first, contraction hierarchies (`fast_paths`) when needed; periodic rerouting on observed travel times |
| Intersections | Pluggable controllers: priority/yield, stop, traffic signal, roundabout (gap acceptance) |
| Time | Fixed timestep (default 0.1 s, configurable), seeded RNG → fully deterministic |
| Stats | Travel time, delay, throughput (vehicles/day), queue lengths, per-edge flows |

## 3. Architecture

Cargo workspace, five crates:

```text
rusthour-core          pure simulation; no I/O, no rendering, no async;
   ▲                   compiles to wasm32
   │
rusthour-api           the standard interface: protocol types (serde),
   ▲                   `Simulation` facade, in-process client;
   │                   `server` feature runs core as a remote service
   │
   ├── rusthour-import map assets: `.rhnet` format read/write (all targets);
   │      ▲            `osm` feature + `rusthour-import` binary: OSM →
   │      │            network via osm2streets (native, offline)
   │      │ (format only)
   ├── rusthour-viz    interactive frontend (native + wasm)
   └── rusthour-cli    headless batch runs, statistics, scenario comparison
```

- `rusthour-viz` and `rusthour-cli` talk **only** to `rusthour-api`, never to `rusthour-core`
  directly. This guarantees anything the frontends can do, a remote client can
  do too. They may use `rusthour-import` to read map assets, but never its
  `osm` feature.
- Map data flow (ADR-0002): fetch an OSM extract for a named area in
  `data/areas.toml` → `rusthour-import` writes a compressed `.rhnet` asset →
  frontends load the bytes (file on native, HTTP in the browser, cached by
  content-hashed name) and pass them through `rusthour-api` to the core. The
  core never does I/O.
- The `server` feature of `rusthour-api` (HTTP + WebSocket) is native-only so the
  wasm build stays lean.
- `rusthour-core` modules are organised so features can be built in parallel:
  `network`, `routing`, `vehicle` (IDM kinematics), `behavior` (MOBIL, driver
  profiles), `control` (intersection controllers), `demand`, `scenario`,
  `stats`.

Architectural decisions are recorded as ADRs in `docs/adr/`.

## 4. Releases

Each milestone ships as one release via **release-please** (pre-1.0, minor
bump per milestone: M0 → `v0.1.0`, M1 → `v0.2.0`, …). The release PR is merged
only when the milestone's acceptance criteria and user trial are done.

## 5. How to use this roadmap

- Each item has an ID (`M<milestone>.<n>`), a status and an owner.
- Status: `todo` · `claimed` · `in-review` · `done` · `blocked`.
- Claim an item by setting status `claimed` and owner to your branch name in
  your first commit/PR. Edit **only your own item's line** to avoid merge
  conflicts.
- New work discovered along the way goes into **Backlog** (§7), not into an
  active milestone, unless the architect agrees.

## 6. Milestones

### M0 — Scaffolding → `v0.1.0`

Goal: an empty but fully wired project. Commits go straight to `main` during
M0; PRs are mandatory from the M0 release onward.

| ID | Item | Status | Owner |
| --- | --- | --- | --- |
| M0.1 | Cargo workspace with `rusthour-core`, `rusthour-api`, `rusthour-viz`, `rusthour-cli`; `rust-toolchain.toml`; workspace lints in root `Cargo.toml` | done | main |
| M0.2 | Lint tooling configured (see AGENTS.md §4): rustfmt, clippy, cargo-deny, cargo-shear, typos, taplo, markdownlint, actionlint, zizmor | done | main |
| M0.3 | Local hooks via lefthook (fmt, clippy, typos, commit-msg check) | done | main |
| M0.4 | CI: lint, test (cargo-nextest), wasm32 check for `rusthour-core` + `rusthour-viz`, dependency-direction check | done | main |
| M0.5 | Conventional commits enforced: PR-title and per-commit checks (rebase merge) + commit-msg hook | done | main |
| M0.6 | release-please (Rust, cargo-workspace plugin, pre-major settings) | done | main |
| M0.7 | PR template, issue templates (feature, bug/regression), CODEOWNERS-style role notes | done | main |
| M0.8 | Determinism harness: helper that runs N steps and returns a state hash | done | main |
| M0.9 | README: build, run, test; ADR-0001 (crate split & dependency rules) | done | main |

**Acceptance:** `main` is green; `cargo build` native and wasm32 succeed; a
test PR with a non-conventional title is rejected; release-please opens a
release PR.

### M1 — Map → `v0.2.0`

| ID | Item | Status | Owner |
| --- | --- | --- | --- |
| M1.1 | ADR: viz framework choice (Bevy vs macroquad vs eframe), decided by architect + UX | done | docs/M1.1-viz-framework |
| M1.2 | `rusthour-import` crate: OSM extract → network via our own `osmpbf`-based importer (lanes, intersections, speed limits; ADR-0002), behind the `osm` feature, with a `rusthour-import` binary taking an area name from `data/areas.toml`. Carry OSM source ids into the network types and asset (OSM node id for intersections; way id plus endpoint node ids for roads, since the importer splits ways) so M5.0 needs no format bump or re-import | done | feat/M1.2-osm-importer |
| M1.3 | `.rhnet` asset format in `rusthour-import` (header, versioning, pure-Rust compression), readable on wasm32 without OSM parsing | done | feat/M1.3-rhnet-format |
| M1.4 | `rusthour-api`: network data types, load a validated network into the simulation (bytes are decoded by `rusthour-import`, ADR-0002), query geometry for rendering | done | feat/M1.4-network-types |
| M1.5 | `rusthour-viz`: render network, pan/zoom, native + browser | done | feat/M1.5-map-viewer |
| M1.6 | Sample maps (see below): `assets` workflow publishes OSM extracts per area in `assets-*` pre-releases, recorded in `data/assets.toml` | done | feat/M1.6-asset-workflow |
| M1.7 | `assets` workflow builds `.rhnet` files with `rusthour-import` (after M1.2), and a deploy job publishes the web viewer plus assets to GitHub Pages (needed for the M1 user trial; release assets can't be fetched cross-origin) | done | feat/M1.7-rhnet-assets |
| M1.8 | `rusthour-viz` loads a Bensheim `.rhnet` map: loading progress, in-page errors for wasm/map load failures, OSM attribution text, startup-time check (3 s native / 5 s browser on bensheim-5km per ADR-0003), frame-time measurement per ADR-0003, street-name labels incl. ä/ö/ü/ß | done | feat/M1.8-load-real-maps |
| M1.9 | M1 user trial (AGENTS.md §8): measure startup (3 s native / 5 s browser) and frame time (ADR-0003 as amended) on bensheim-5km, touch on a real device, middle-click autoscroll suppression, wasm/JS load-failure and panic messages, WebGL2 on Firefox and Safari; results in docs/trials/M1.md | done | docs/M1.9-user-trial |
| M1.10 | `rusthour-viz`: map selector in the browser listing the site's maps (`maps/manifest.json`), switching via a shareable `?map=`; the Pages version frame passes `?map=` through to the viewer and back | done | feat/M1.10-map-selector |
| M1.11 | `rusthour-import`: drop islands, keeping only the part connected to the road nearest the area center; report dropped roads and km, warn above 5%, fail above 50% unless `--allow-drop`. Then rebuild the sample maps. One-way traps inside the kept part are left to routing (M2.4) | done | feat/M1.11-drop-islands |
| M1.12 | M1 trial on real hardware (rest of M1.9, see docs/trials/M1.md "Not tested"): browser load-failure and panic messages, middle-click autoscroll suppression, touch gestures on a device, frame interval on real hardware, browser controls incl. map selector, native on a real GPU (thin minor roads at fit zoom?); results appended to docs/trials/M1.md; everything under "Not tested" there is carried to the M2 trial | done | docs/M1.9-user-trial |

**Sample areas (M1.6):** named, square boxes in
[`data/areas.toml`](data/areas.toml), selected by name in the importer
(e.g. `--area bensheim-5km`). All three are centered on the Bensheim
Marktplatz (49.6810 N, 8.6230 E): `bensheim-1km` for quick tests,
`bensheim-2km`, and `bensheim-5km` as the default sample map. New areas are
added there, not here. Extracts and assets are built by the `assets`
workflow and published as `assets-*` GitHub pre-releases, not committed; the
release notes record the source, its date and the exact commands, and
[`data/assets.toml`](data/assets.toml) records each build (tag, source
timestamp, file hashes) so the import is reproducible. `.rhnet` assets and
their deployment next to the web viewer follow in M1.7. OSM data is ODbL:
keep the attribution "© OpenStreetMap contributors" with the data and in the
viewer.

**Acceptance:** sample map renders natively and in the browser; import is
reproducible from the OSM extract.

### M2 — First traffic → `v0.3.0`

| ID | Item | Status | Owner |
| --- | --- | --- | --- |
| M2.0 | ADR-0004: vehicle state layout, step pipeline, module interfaces for M2 | done | docs/M2.0-adr-vehicles |
| M2.1 | Fixed-timestep simulation loop, seeded RNG, sim clock: step pipeline per ADR-0004 (leaders across road ends, ballistic integration, transfers, arrivals), one RNG stream per subsystem, determinism test on wasm32 in CI. The stop-line phase stays a hook until M2.5b wires it | done | feat/M2.1b-step-pipeline |
| M2.2 | Vehicle state as structure-of-arrays; per-lane sorted vehicle lists | done | feat/M2.2-vehicle-store |
| M2.3 | IDM car-following | done | feat/M2.3-idm |
| M2.4 | Simple routing (A*) and random origin–destination spawning, origins and destinations within the largest strongly connected component | done | feat/M2.4-routing-demand |
| M2.5 | Basic intersection passage (priority rule only, incl. circulating priority at roundabouts); first a road-attributes PR: road directions and a `roundabout` flag, network schema 3 (ADR-0004) | done | feat/M2.5b-priority |
| M2.6 | `rusthour-api`: step, run/pause, time-scale, vehicle snapshot stream; `Placement` (road offset → world position), `state_hash` moves out of `Status` (ADR-0004) | done | feat/M2.6b-facade |
| M2.7 | `rusthour-viz`: animated vehicles, play/pause, single step, speed slider (0.1×–100×+, log scale) showing the achieved speed, reset with the same seed, sim clock, active and waiting vehicle counts | done | feat/M2.7-animated-vehicles |
| M2.8 | Benchmark (criterion): vehicles × steps/s, tracked in CI (non-gating) | done | feat/M2.8-bench |
| M2.9 | Congestion-aware routing: current travel times, staggered rerouting (perfect information; pulled from M6.4) | done | feat/M2.9-congestion-routing |
| M2.10 | Stuck-vehicle safety net: remove vehicles stuck > 300 s and count them (minimal part of M3.5) | done | feat/M2.10-stuck-removal |
| M2.11 | M2 user trial (docs/trials/M2.md): two rounds native/CLI, browser on iPad; gridlock fixed (#49, M2.9, M2.10, #54) | done | docs/M2-user-trial |

**Acceptance:** thousands of vehicles run in real time in the browser; same
seed ⇒ identical state hash.

> After M2 the core loop exists and M3–M6 workstreams can proceed **in
> parallel**.

### M3 — Lanes & intersections → `v0.4.0`

| ID | Item | Status | Owner |
| --- | --- | --- | --- |
| M3.0 | ADR-0005: movements and turn costs, right of way from the map (schema 4), signals, lanes and MOBIL, gridlock follow-ups, work split for M3 | done | docs/M3.0-adr-lanes-intersections |
| M3.1 | Turn costs in routing: static penalty per movement by turn type, plus observed stop-line delay per movement in the congestion costs, decaying from a yield/stop/signal prior; A* stays exact (first in M3) | done | feat/M3.1-turn-costs |
| M3.2 | Right of way from the map, network schema 4: road class, `priority_road`, give-way/stop/signal at road ends (from OSM node tags, direction-aware), `turn:lanes`; inconsistent tags dropped and reported, never failing a map; no signals on short links of split junctions; importer report of applied and ignored signs, signals and turn lanes; merged with or after the asset rebuild | done | feat/M3.2-schema4-right-of-way |
| M3.3 | Right of way v2: rank from signs, `priority_road`, class, speed, lanes, then right before left; per-lane approaches; only conflicting movements yield; left turns yield to oncoming traffic; stop signs (the controller trait exists since M2.5) | done | feat/M3.3-right-of-way |
| M3.4 | Traffic signal controller: default fixed-time plans from geometry, permissive turns, signal states with seconds to the next change for the viewer | done | feat/M3.4-signals |
| M3.5 | Multi-lane roads: mid-lane insertion in the vehicle store, lane sets per movement (default rule, `turn:lanes`), entry lanes on transfer, zipper at lane drops (M3.5a store, M3.5b lane sets) | done | feat/M3.5b-lane-sets |
| M3.6 | MOBIL lane changing, European asymmetric: keep-right bias, no overtaking on the right outside towns above 60 km/h, politeness; lane-change animation; multi-lane benchmark | done | feat/M3.6-mobil |
| M3.7 | Lane choice ahead of intersections: route incentive, lane sets enforced at the line, fallback re-plan (capped per step) | done | feat/M3.7-lane-choice |
| M3.8 | Gridlock follow-ups: exempt circulating heads from "no room", expose arrivals, stuck removals and removals per arrival in `Status`, the CLI and the viewer; per-road removals through the facade and in the CLI JSON (road id, name, OSM way); re-measure bensheim-5km and Berliner Ring after M3.7 (gate at 5,000: ≤ 5% removals per arrival and ≥ 4,545 arrivals/h) | done | feat/M3.8b-remeasure |
| M3.9 | `rusthour-viz`: lane dividers, lane-change animation, signal states at stop lines (distinct shapes, neutral above ~30×), stop/give-way marks when zoomed in, capped node discs, min/max zoom and a scale bar, arrived and removed counters, roads with removals marked | done | feat/M3.9-viewer-lanes-signals |
| M3.11 | Select a vehicle or road to inspect it (speed, lane, trip time, route ahead, why it waits; road class, mean speed, removals, movement delays) and follow a vehicle with the camera; core diagnostics and api queries, then the viewer (ADR-0005, addendum M3.11) | done | feat/M3.11b-select-follow |
| M3.10 | M3 user trial (docs/trials/M3.md), including what M2 left untested and M3.11; runs after M3.11 | done | docs/M3.10-trial |
| M3.12 | M3 trial fixes (core, CLI): wrong-lane heads at the line, A5 motorway, `--dt-ms` validation; explain trial findings 11, 12, 15, 16 | done | fix/M3.12-wrong-lane |
| M3.13 | M3 trial fixes (viewer, README): README for M3, road id and OSM way in the road panel, selection panel height, labels, neutral signals by achieved speed, stable controls width, shortcut list placement, finer zoom steps | done | fix/M3.13-trial-ux |
| M3.14 | Viewer: build version and hash; continuous through lanes at turn pockets | done | fix/M3.14-version-lanes |
| M3.15 | M3 milestone review fixes: symmetric conflict at a shared exit road, stale docs and shortcuts, `Config` validation in the api, M4 backlog for deferred items | done | fix/M3.15-review |

### M4 — Drivers & vehicles → `v0.5.0`

| ID | Item | Status | Owner |
| --- | --- | --- | --- |
| M4.1 | Driver profiles: aggressive, normal, cautious, erratic (IDM + MOBIL parameters, noise) | done | feat/M4.1-driver-profiles |
| M4.2 | Vehicle classes: car, van, truck, bus | done | feat/M4.2-vehicle-classes |
| M4.3 | Fleet/driver mix configurable per run (CLI and viewer); it moves into the scenario file with M5.5 | done | feat/M4.3-fleet-mix |
| M4.4 | `rusthour-viz`: live parameter panel, color by driver/vehicle type, inspect a vehicle | done | feat/M4.4-viewer-drivers |
| M4.5 | Routing: tighter admissible A* bound from ALT landmarks (about 8, farthest-first) on free-flow travel time plus static turn cost, precomputed at load; precompute `Turn::of` per (arm, exit) in `Priority::new`; target `step_multilane/5000` ≤ 0.7 ms (M3 architect review); target missed: about 1.15 ms, deviations in the ADR-0005 addendum M4.5, follow-up M5.10 | done | perf/M4.5-alt-routing |
| M4.6 | Move `holds_at_red` and `holds_at_stop_sign` into the `Controller` trait (default `false`), so a new controller touches no shared match blocks; with the next new controller (M3 architect review) | done | refactor/M4.6-controller-holds |
| M4.7 | Calibrate turn costs (`routing::turn_s`) and right-of-way patience (`PATIENCE_MS`) against measured junction delays (M3 architect review) | done | feat/M4.7-calibration |
| M4.8 | Viewer fixes from the M3 UX review, candidates for a 0.4.x patch: draw the route line through `Placement::center_line` like the lanes (N2); the follow hint compares the speed reached, not the speed set (N3) | done | fix/M4.8-route-line-follow-hint |
| M4.9 | Viewer and CLI polish from the M3 UX review: `rusthour-viz --road <id>` and `?road=<id>` select and centre a road (N1); build label falls back to the git commit, shows on the map-error screen, README says where it is (N4); controls wrap into two rows below about 600 pt (N5); CLI usage line without `--map` doesn't suggest `--steps` is required (N6); bolder outline for the selected road (N7) | done | feat/M4.9-viewer-cli-polish |
| M4.10 | Flaky `no_allocations_in_steady_state`: libtest's "running for over 60 seconds" warning allocated on its own thread and dhat counted it; the test now runs without the libtest harness | done | fix/M4.10-alloc-test-flake |
| M4.11 | M4 user trial (docs/trials/M4.md) | done | docs/M4.11-trial |
| M4.12 | M4 trial fixes (core): truck gridlock and arrival rate | done | fix/M4.12-truck-gridlock |
| M4.13 | M4 trial fixes (viewer, CLI, README) | done | fix/M4.13-trial-ux |
| M4.14 | M4 milestone review fixes | done | fix/M4.14-review |

### M5 — Network editing & A/B studies → `v0.6.0`

Pulled ahead of demand and statistics (decided after the M3 release). It brings
the scenario file, metrics, multi-seed runs and `compare` it needs; M6 and M7
extend them.

| ID | Item | Status | Owner |
| --- | --- | --- | --- |
| M5.0 | ADR: stable ids for edits — patches must keep pointing at the same road/intersection after re-import or other edits, which list-position ids (`NodeId`, `RoadId`, road pairs) don't guarantee; likely derived from the OSM source ids carried since M1.2, mapped to dense indices at load time; an id that no longer resolves after a re-import must fail loudly, never match a nearby item (ADR-0008) | done | docs/M5.0-stable-ids |
| M5.1 | Network edit model (change controller, lanes, speed limits, close roads) as serializable patches, addressed by the stable ids from M5.0 | done | feat/M5.1-edit-model |
| M5.2 | Roundabout controller with gap acceptance (driver-dependent); first moves `holds_at_red` and `holds_at_stop_sign` into the `Controller` trait (M4.6); ADR-0009, entry capacity below the HCM curve above about 300 veh/h circulating (queue discharge from standstill, a proposed follow-up) | done | feat/M5.2-roundabout |
| M5.3 | Convert crossroads → roundabout edit, incl. geometry; ADR-0008 addendum M5.3 | done | feat/M5.3-roundabout-edit |
| M5.4 | `rusthour-viz`: click-to-edit intersections, save edits as patch; edit mode, edit list, patches saved and loaded (native and web); ADR-0008 addendum M5.4 | done | feat/M5.4-viewer-edits |
| M5.5 | Scenario file format (TOML): map, vehicle count, duration, seed(s) and network patches; demand and fleet-mix sections come with M6 and M4.3; fleet and driver mix, tuning and edits in now (ADR-0008 addendum M5.5); the viewer reads scenario files with M5.4/M6.5 | done | feat/M5.5-scenario-file |
| M5.6 | Metrics collection in `stats` (travel time, delay, throughput, queues, edge flows) with minimal hot-loop overhead; definitions and cost in ADR-0010 (+1.3% instructions per step with metrics on, so the benches run with them off) | done | feat/M5.6-metrics |
| M5.7 | `rusthour-cli run`: headless, multi-seed (parallel runs follow in M7.1) | done | feat/M5.7-multi-seed |
| M5.8 | `rusthour-cli compare A B`: means, confidence intervals, effect sizes | done | feat/M5.8-compare |
| M5.9 | Scenario + patch → CLI comparison end-to-end: worked example `examples/ab-roundabout` (Berliner Ring roundabout at 1,000 vehicles), an end-to-end test on a grid, `run --duration`, `compare` warns below 5 seeds; delay checked against demand (34 s at 50 vehicles to 1,004 s at 5,000, free-flow time correct; 5,000 is past capacity, 500–1,000 is town traffic; ADR-0010 addendum M5.9) | done | feat/M5.9-ab-study |
| M5.10 | Core step performance: `step_multilane/5000` is about 1.15 ms on the 2-core dev container (routing about 8% of it); profile the vehicle update, lane changes and lane-queue access, and reach ≤ 0.7 ms or re-set the target with evidence; multi-seed `compare` runs are where step cost starts to matter (M4 architect review); target re-set: 0.7 ms not reached, instructions per step 6.38 M → 5.16 M (−19%), new target ≤ 5.2 M, evidence and the next levers in the ADR-0004 addendum M5.10 | done | perf/M5.10-step |
| M5.11 | M5 user trial (docs/trials/M5.md) | done | docs/M5.11-trial |
| M5.13 | M5 trial fixes (CLI, compare, patches, docs): findings 1–3, 5–8, 10–12, 16, 17 and 20 of docs/trials/M5.md | done | fix/M5.13-trial-cli |
| M5.14 | Viewer polish from the M5 trial: findings 4, 9, 13, 14, 15 and 19 of docs/trials/M5.md, and finding 5 (a patch saved with edits that failed on another map is stamped with the loaded map; the stamp is decided in the viewer) | claimed | fix/M5.14-viewer-polish |

**Acceptance:** a user can replace an intersection with a roundabout in the
viewer, save it, and get a statistical before/after report from the CLI.

### M6 — Demand & scenarios → `v0.7.0`

| ID | Item | Status | Owner |
| --- | --- | --- | --- |
| M6.1 | Agents with activity chains (home, work, shop, school, leisure); demand configured in the scenario file (M5.5) | todo | |
| M6.2 | Time-of-day × weekday departure profiles | todo | |
| M6.3 | Boundary/highway through-traffic and network exits | todo | |
| M6.4 | Imperfect route knowledge: share of drivers with navigation, information delay, local-only observation | todo | |
| M6.5 | `rusthour-viz`: clock & day display, jump to time, scenario picker | todo | |
| M6.6 | Coordinated signal plans (offsets, several plans per node by time of day) in scenarios; today every signal runs one plan at offset 0 (M3 architect review) | todo | |

### M7 — Statistics & batch CLI → `v0.8.0`

| ID | Item | Status | Owner |
| --- | --- | --- | --- |
| M7.1 | `rusthour-cli run`: parallel multi-seed runs (rayon) | todo | |
| M7.2 | Output: CSV and Parquet, plus summary JSON | todo | |
| M7.3 | `rusthour-viz`: live stats overlay (heatmap of delay/flow) | todo | |

### M8 — Remote service → `v0.9.0`

| ID | Item | Status | Owner |
| --- | --- | --- | --- |
| M8.1 | `rusthour-api` `server` feature: HTTP control + WebSocket snapshot stream | todo | |
| M8.2 | Remote client implementing the same `Simulation` facade | todo | |
| M8.3 | `rusthour-viz` can connect to a remote simulation | todo | |
| M8.4 | API versioning and compatibility test | todo | |

## 7. Backlog (unscheduled)

Longer ideas, such as a detailed maneuvering submodel (turning around in
congestion, lateral positions), are in [docs/ideas.md](docs/ideas.md).

From M5 (ADR-0008, confirmed by the maintainer):

- assets workflow: compare each new map with the previous build and report
  the OSM road and junction keys that appeared or disappeared, so we learn how
  often saved edits break as OSM changes. Edits whose target was split or
  merged keep failing loudly (ADR-0008); they are never re-pointed
  automatically.

From M5.2 (ADR-0009, Consequences):

- core: queue discharge from standstill. A car that stood at the line
  crosses it at 2–4 m/s, so IDM's headway there is about 3.7 s per vehicle
  against the field's 2–3 s. That caps roundabout entry capacity below the
  HCM curve above about 300 veh/h circulating (half of it at moderate flow)
  and slows every give-way and signal queue. Candidates: stop heads at the
  line instead of `s0` before it, a start-up acceleration, a lower `T` at
  low speed; re-run the M4.7 calibration afterwards.

From M4 (ADR-0005 addenda M4.5 and M4.7, ADR-0007 addendum M4.12):

- core: a give-way right turn starves at about 900 veh/h of conflicting flow,
  where the HCM predicts about 13 s of delay; a car pulling out makes the
  main stream brake and the queue leaves no gaps.
- core routing: trucks avoid living streets and access roads (often signed
  against heavy goods vehicles; `hgv=no` isn't imported yet), and plan with
  their class's speed cap on maps with motorways; both cheap and exact with
  the landmark bound (ADR-0007, addendum M4.12).
- core: the per-movement delay that routing observes runs about 1.5× the
  control delay at signals and stop signs, because it is counted from about
  150 m before the line; the priors compensate, the measurement doesn't.
- core: erratic noise (+0.5 m/s² while standing) lets erratic drivers creep
  until the integration clamp, so a gap can reach 0 (the condition of the
  `shortcut:` in `vehicle/idm.rs`); apply the noise only while moving, or
  clamp the follower at `s0` behind its leader (M4 architect review, N9).

From the M4 UX milestone review:

- `rusthour-viz` palettes: neighbouring speed steps differ by only about
  1.2:1 in contrast and van and bus look alike at overview zoom; widen the
  lightness span or shift the hue, keep "stopped" the most visible, and test
  a minimum contrast between neighbours (N1).
- `rusthour-viz` tuning table: say that vehicle classes scale or cap the
  values (also in the README), and show each field's range from
  `TUNING_FIELDS` on hover instead of clamping silently (N2, N3);
  `--road` without an id prints the usage line and exits 2, with the
  viewer-arguments item (trial finding 15) below (N5).
- `rusthour-cli` echoes the mixes in alphabetical order; use the order of
  `--help` and the viewer (N4). `rusthour-api`: `NetworkError::EmptyMix`
  should say which mix is empty, at the next protocol change (N6).

From the M4 user trial (docs/trials/M4.md):

- `rusthour-viz`: draw turning long vehicles (trucks, buses) along their
  path through the junction instead of as straight rectangles that poke
  across it (finding 8).
- `rusthour-viz`: native flags `--vehicles`, `--drivers`, `--fleet` (as in
  the CLI, so a CLI run can be reproduced in the viewer) and `--version`,
  and a plain error instead of a debug dump when there is no display
  (finding 15).
- `rusthour-viz`: find a street by name, e.g. a search box or `--road`
  taking a name (finding 16).

From the M2 user trial (docs/trials/M2.md):

- `rusthour-import`: check how the OSM ways of roundabout approaches that
  split into two lanes (e.g. Berliner Ring, Bensheim) become roads; a short,
  wide approach slows traffic where the real road is straight.
- `rusthour-viz`: a schema mismatch shouldn't open with "not a Rust Hour map,
  or damaged".
- Faster start-up fill of large maps (currently at most 8 new trips per
  step).

- Crashes and near misses (reaction delay, perception error, distraction,
  time-to-collision metrics) — explicitly deferred.
- Pedestrians, bikes, public transit.
- Parking search.
- Actuated/adaptive traffic signals.
- Multi-threaded core (spatial partitioning) and wasm threads.
- Calibration against real counts.
- core: flat route pool, so `step` stops allocating right after spawn ramp-up
  (M2.8 alloc test needs a 20k-step warm-up).
- **Outlook: import in the browser.** Pick any area on a map in the viewer and
  simulate it, running the `osm` pipeline of `rusthour-import` compiled to
  wasm (osm2streets already runs in the browser for its own demo). Needs OSM
  data fetched client-side, e.g. from the Overpass API, within its usage
  policy. Not planned yet; the offline preparation step stays the default.
- Pin GitHub Actions by commit SHA (currently pinned by version tag).
- `rusthour-viz`: `--map` without a value should print the usage, not open
  the demo grid (M1 trial).
- `rusthour-import`: warn when the extract doesn't cover the area's bbox,
  e.g. a 1 km extract imported for a 5 km area (M1 trial).
