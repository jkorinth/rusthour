# Rust Hour

*A traffic simulator where every hour is rush hour.*

Rust Hour simulates individual vehicles on real OpenStreetMap road networks,
with different vehicle types and driver personalities. Watch it interactively
in the browser or natively, or run deterministic batch simulations from the
command line and compare scenarios statistically.

> **Status:** in development, one milestone at a time. What each release
> brings is in its [release notes](https://github.com/jkorinth/rusthour/releases)
> and in [CHANGELOG.md](CHANGELOG.md); [ROADMAP.md](ROADMAP.md) shows the
> current milestone and what's planned, and [AGENTS.md](AGENTS.md) how work
> is done.

## Quick start

Requires [rustup](https://rustup.rs). The toolchain version and the wasm
target are pinned in `rust-toolchain.toml` and installed automatically. The
first build takes several minutes and a few GB of disk.

Maps aren't in the repository: download a `.rhnet` file from the newest
`assets-<date>` pre-release on the
[Releases](https://github.com/jkorinth/rusthour/releases) page (named
`<area>.<sha256>.rhnet`), or import one yourself (see "Map data" below).

```sh
# Run 1,000 vehicles on a map for 6,000 steps (10 simulated minutes) and print
# the status as JSON, including the state hash: same seed, same hash
cargo run -p rusthour-cli --release -- run --map bensheim-5km.rhnet \
  --vehicles 1000 --steps 6000 --seed 42

# The same, also listing the ten roads with the most stuck removals
cargo run -p rusthour-cli --release -- run --map bensheim-5km.rhnet \
  --vehicles 1000 --steps 6000 --seed 42 --report-stuck

# Open the viewer on a downloaded or imported map (without --map: a demo town
# grid)
cargo run -p rusthour-viz --release -- --map bensheim-5km.rhnet

# Import a map, from the repository root (see "Importing an area yourself")
cargo run -p rusthour-import --features osm -- bensheim-5km \
    --input bensheim-5km.osm.pbf --output bensheim-5km.rhnet

# Tests
cargo nextest run --workspace --all-features   # or: cargo test --workspace --all-features
```

## Command line

`rusthour run` prints the status after the last step as JSON: simulated
time, vehicles driving and waiting to enter, `arrived`, `removed_stuck`
(vehicles the gridlock safety net removed after 5 minutes standing),
`removed_per_arrival` (`null` before the first arrival) and the
`state_hash`. With `--report-stuck` it adds `stuck_roads`, the ten roads with
the most removals, each with its `road` id, street `name` (`null` if
unnamed), `osm_way`, whether it is a `roundabout` and how many vehicles
were `removed` there, and
`stuck_roads_total`, the number of roads with any. The viewer's road panel
shows the same road id and OSM way; `rusthour-viz --road <id>` opens the
viewer on that road. `rusthour run --help` lists all options.

`--drivers` and `--fleet` set the mix of driver profiles and vehicle
classes, as `name=share` pairs: e.g.
`--drivers aggressive=15,normal=60,cautious=20,erratic=5` and
`--fleet car=85,van=8,truck=5,bus=2` (the defaults). Shares are numbers
≥ 0, a name left out gets 0, and only the ratios matter, so `car=3,truck=1`
is 75% cars and 25% trucks. The output echoes both mixes as `drivers` and
`fleet`, normalised to sum to 1. The same seed gives the same trips with any
mix; only who drives them changes.

`--metrics` adds `metrics`: trip means for `arrived` and `removed` trips
(travel time, free-flow time, delay, stops, distance), `network` totals
(throughput per hour, vehicle-hours, vehicle-km), and per road (entries,
exits, flow per hour, mean speed, mean and max queue, vehicle-hours) and
per junction movement (passages, mean approach delay), each with its OSM
key. ADR-0010 defines them. `metrics = true` in a scenario file (below)
does the same. With metrics the JSON is compact, on one line (`jq .` prints
it readably): about 1.5 MB per seed on
bensheim-5km, half the pretty-printed size (15 MB for the 10 one-hour
seeds of `examples/ab-roundabout`).

`rusthour run` exits with 1 if a file can't be read or written, and with 2
if an option, the scenario or a patch is wrong, listing every problem it
finds. `--steps 0` runs no step: it checks the scenario and patches and
prints the hashes. In a scenario file, `duration` must be above 0.

### Scenario files

A scenario file holds a run's settings, so a study can be repeated and
shared. `rusthour run --scenario study.toml` runs it; options given as well
override its values (`--steps` or `--duration 10min` its duration, `--seed`
its seeds, and `--patch` files apply after its edits). Paths are relative to
the file.

```toml
format = 1
vehicles = 5000
duration = "2h"                  # or "90min", "1h30min", "100s"
seeds = [42]                     # or { from = 1, to = 10 }
patches = ["slow-b47.toml"]      # patch files, applied after the edits below

[map]
path = "bensheim-5km.rhnet"
area = "bensheim-5km"            # optional: a different map gets a warning

[drivers]                        # as --drivers; names left out get 0
normal = 70
cautious = 30

[fleet]                          # as --fleet
car = 90
truck = 10

[tuning.cautious]                # per-profile driver parameters
time_headway_s = 2.0             # also desired_speed_factor, max_accel_mps2,
                                 # comfort_decel_mps2, min_gap_m, politeness

[[edit]]                         # network edits, as in a patch file
kind = "junction_control"
id = "signals-markt"
junction = { node = 15837308 }
control = "signals"
```

Only `format` is required; the rest default to what `rusthour run` does
without options (`dt_ms = 100`, `duration = "100s"`, seed 42, the default
mixes, no map). Every value is checked before the run, and all problems are
listed together. The output echoes the scenario as run (`scenario`) and a
hash of the map with its edits applied (`network_hash`), so a result can be
traced to its inputs; the patch files' edits are listed inline, so the
echo runs as it is. If closures cut roads off the rest of the map, it also
says so in `cut_off` (the edits and the number of roads), for `compare`.
The viewer doesn't read scenario files yet.

### Patch files

A patch lists network edits, as `[[edit]]` tables in TOML (or an `edit`
array in JSON), with the map it was made on:

```toml
[map]
area = "bensheim-5km"
source_date = "2026-11-10"

[[edit]]
kind = "speed_limit"
id = "speed-1"                   # unique across all patches of a run
road = { way = 5207821, from_node = 36429410, to_node = 11324171 }  # Hagenstraße
kmh = 50
```

| `kind` | Fields | What it does |
| --- | --- | --- |
| `junction_control` | `junction`, `control` | Sets the control of every road into the junction: `none` (by road class), `give_way`, `stop` or `signals` |
| `arm_control` | `road`, `control` | The same for one road's end |
| `lanes` | `road`, `lanes` (1–16) | Sets the lane count; changing it drops the road's turn lanes |
| `turn_lanes` | `road`, `turn_lanes` | Sets the turn lanes, as OSM `turn:lanes`, e.g. `"left\|through;right"`, and so the lane count |
| `speed_limit` | `road`, `kmh` (1–250) | Sets the speed limit |
| `close`, `reopen` | `road` | Closes a road, or reopens one an earlier edit closed |
| `roundabout` | `junction`, `arms`, `radius_m` (5–50, default 13), `lanes` (1–3, default 1) | Replaces the junction with a roundabout; `arms` lists every road into or out of it, both directions |

Roads and junctions are named by OSM ids, so a patch keeps working on a
newer import of the area (ADR-0008):

- `junction = { node = <OSM node id> }`;
- `road = { way = <OSM way id>, from_node = <OSM node id>, to_node = <OSM
  node id> }`: one direction of the part of the way between those nodes;
- `{ edit = "roundabout-1", n = 0 }`: the junction or road `n` that edit
  created, e.g. a roundabout's ring.

The easiest way to get the keys is to make the edits in the viewer and
"Save patch" (see "Editing the network"); the road panel shows a road's
OSM way. Every problem is listed with its line, and the run exits with 2.

### Several seeds

`rusthour run` runs every seed of the scenario, one after another, with a
line per seed on stderr; `--seeds 1..10` (both included) or
`--seeds 1,4,7` overrides them, `--seed` runs one. One seed prints that
run as above. Several print format 2:

```json
{
  "format": 2,
  "scenario": { "seeds": [1, 2, 3], "...": "the scenario as run" },
  "map_hash": "…", "network_hash": "…", "drivers": {}, "fleet": {},
  "runs": [{ "seed": 1, "tick": 36000, "arrived": 5620, "...": "…" }],
  "summary": {
    "mean_delay_s": { "n": 3, "mean": 61.2, "sd": 1.4, "ci95": [57.7, 64.7] }
  }
}
```

Each run is what that seed prints alone, without the shared fields:
status, `removed_per_arrival`, `state_hash`, and the headline values
`throughput_per_h`, `mean_travel_time_s`, `mean_delay_s` (arrived trips)
and `vehicle_hours`; with `--metrics`, also its full `metrics`, which on a
large map are megabytes per seed. `summary` gives, for each headline value,
the seeds' mean, sample standard deviation, `n` and the 95% confidence
interval of the mean (Student's t); a seed without arrivals leaves its
`removed_per_arrival` and trip means out, and `sd` and `ci95` are `null`
below two values. `map_hash` hashes the map before the edits and
`network_hash` after them. `--out result.json` writes the JSON to a file
instead of standard output. Seeds run in parallel with M7.1.

### Comparing two results

`rusthour compare base.json roundabout.json` compares two multi-seed
results (A and B). It first checks that they ran on the same map (before
edits), the same seeds, the same duration and the same vehicle count; if
not, it warns. It also warns below 5 seeds on either side: the intervals are
then wide, and the effect sizes unreliable.

It lists each side's edits. For throughput, stuck removals, mean travel
time and mean delay it prints:

- each side's mean ± half its 95% confidence interval;
- the difference B − A with its interval: paired by seed when both ran the
  same seeds, otherwise Welch's t test;
- Hedges' g, a measure of effect size, or "n/a" for a value that doesn't
  vary between seeds;
- a verdict per value, such as "B reduces mean delay by 12.0 s (95% CI 5.0
  to 19.0 s), large effect: better." or "No significant difference in
  throughput".

Vehicle-hours are not compared: with a fixed number of vehicles they are
about vehicles × duration whatever the network does. If a side's closures
cut roads off, `compare` warns that the trips there are not made, so the
two sides compare different trips.

When both results were run with `--metrics`, it also compares:

- each edited junction (from `junction_control` and `roundabout` edits):
  vehicles entering it and their approach delay, including the junctions
  the edit created, such as a roundabout's ring;
- the ten roads with the largest change in flow;
- the ten junctions with the largest change in approach delay.

Roads and junctions are matched by their OSM key, and named from the map
if it can still be read. Those with traffic on only one side are listed
separately, such as a roundabout's ring or the junction it replaced.

`--json` prints the same as JSON. `--fail-if-worse mean_delay_s` (or any of
`throughput_per_h`, `removed_per_arrival`, `mean_travel_time_s`;
repeatable) exits with 3 if B is significantly worse in
that value, for use in scripts. ADR-0010 (addenda M5.8 and M5.13) explains the
statistics.

### Compare two networks

[`examples/ab-roundabout`](examples/ab-roundabout/README.md) is a complete
study: a base scenario, the same with a crossing patched into a roundabout,
and the commands to run both and compare them, with the report to expect.
To study your own edit, copy it and change the patch. `--duration 10min
--seeds 1..5` gives a quick first look before the full runs.

## Viewer

Natively, `cargo run -p rusthour-viz --release -- --map <file.rhnet>` opens a
window showing that map (see "Importing an area yourself" below); without
`--map` it shows a demo town grid. `--road <id>` selects and centres a road,
e.g. one from `stuck_roads`; `--patch <file>` loads network edits (see
"Editing the network"). On Linux it needs a running X11 or Wayland
session; no extra system packages are needed to build it.

In the browser, build with [Trunk](https://trunkrs.dev)
(`cargo install --locked trunk`):

```sh
cd crates/rusthour-viz
trunk serve --release   # then open http://127.0.0.1:8080
trunk build --release   # static site in crates/rusthour-viz/dist/
```

The browser needs WebGPU or WebGL2 (any current Firefox, Chrome, Edge or
Safari). It loads the maps listed in `maps/manifest.json` next to the page:
`bensheim-5km` by default; pick another in the map selector at the top
left, or link to one with `?map=<area>` (e.g. `?map=bensheim-1km`, also on
the site's version page). Without that list (as with a plain `trunk serve`), or for
an unknown area, it shows the demo town grid and says why. `?road=<id>`
selects and centres a road, e.g. `?map=bensheim-5km&road=820`.

Controls: drag to pan (left button, Shift + left or middle button; one finger on
touch screens), scroll or pinch to zoom, arrow keys or WASD to pan,
`+`/`-` to zoom, `Home`, `F` or `0` to fit the map, `?` for the list of
shortcuts. `F3` shows frame times (median and 95th percentile over the last
10 s), the startup time, the cost of a simulation step and the map's size.

Traffic runs as soon as a map is shown, about one vehicle per 60 m of directed
road, where a two-way street counts twice (change the number in the controls; that
starts over). `Space` plays or pauses, `.` (or "Step") advances one 0.1 s
step. The speed slider goes from 0.1× to 1000× real time; when the computer
can't keep up, the readout shows the speed reached, e.g. "100× (running at
37×)". "Reset" starts over with the same seed, so the same traffic plays
again. Below are the simulated time, the vehicles driving and waiting to
enter the network, and how many arrived and were removed as stuck (orange
once there are any).

"Drivers and vehicles", below the controls, opens the mix of driver
profiles and vehicle classes, as for `--drivers` and `--fleet`: a share per
name, with the percentage it makes. Below it, a table holds each profile's
parameters: desired speed (as a factor of the limit), headway,
acceleration, braking, minimum gap and lane-change politeness. "Reset" (or a
new vehicle count) starts over with the edited mix and parameters; while a
column's shares are all 0, both are off until one is above 0.

"colour" at the top colours the vehicles by speed (against the road's
limit; the most visible shade is "stopped"), by driver profile or by
vehicle class, with a legend at the bottom left. Each has its own colours,
none of them red, amber or green like the signals.

On the map:

- **Signals:** a bar across the end of each signalled approach: red a solid
  bar, amber a short one, green an outline. When the simulation runs faster
  than 30× (the speed reached, not the one set), they turn grey, as
  the phases would flash; paused, they show their state again. Hover a bar
  for its state and the seconds to the next change.
- **Lanes and signs:** zoomed in, multi-lane roads show lane dividers, and
  road ends show stop (octagon), give-way (triangle) and priority-road
  (diamond) signs.
- **Red roads:** roads where the safety net removed vehicles, redder the more.

Click or tap a vehicle or road to select it (again on the same spot for the
next one nearby). A vehicle's panel shows its speed and why it drives as it
does (e.g. "at the signal: red, green in 7 s", "giving way"), its road and
lane, destination, trip time, its class with its length and width, its
driver profile, and the
car-following and lane-change parameters it drives with, and its route ahead is
drawn dashed. A road's panel shows its id and OSM way, class, lanes, limit,
vehicles and mean speed, removals, the delay of each movement against the
expected one, and its signal. "Follow" or `C` keeps the camera on the
selected vehicle (best below 30×); a pan stops following, and `Esc` closes
the shortcut list, else clears the selection.

### Editing the network

"✏ Edit" at the top turns on edit mode: a click or tap then selects a
junction or road (not a vehicle), and its panel offers the edits:

- **Junction:** its control (none, give way, stop or signals, for every road
  into it), or a roundabout in its place (ring radius 5–50 m, 1–3 lanes).
- **Road (one direction):** speed limit, lane count, close or reopen, and
  "Close both directions" for a two-way street (a second click on the same
  spot selects the other direction).

Each edit gets an id such as `speed-1` or `roundabout-1` and goes into the
"Edits" list. Every change to the list restarts the simulation on the map
with all the listed edits applied, as "Reset" does; edited roads and
junctions are marked in dashed green. "Undo" takes back the last change to
the list, ✕ removes any one edit. If the edits fail, for example a
roundabout whose arms would be too short, the list says which and why, the
simulation keeps running the last edits that worked, and "Drop the failing
edits" takes them out of the list.

"Save patch" writes the list as a patch file next to the map, named
`<area>-edits-<date>-<time>.toml` (in UTC), with a comment naming the
streets of each edit; it is off while edits fail. `rusthour run --map <map>
--patch <file>` runs exactly that network. `rusthour-viz --patch <file>`
(repeatable, applied in order, as for `rusthour run`) opens the viewer with
a patch's edits listed. A patch keeps the map it was made on; on a newer
import of the area its edits find their roads and junctions by OSM id, and
an edit whose target is gone fails until you drop or fix it. The demo town
has made-up ids, so it can be edited too.

In the browser, "Download patch" saves the file, "Open patch…" loads one,
and `?patch=<url>` loads one from the web (e.g.
`?map=bensheim-5km&patch=edits.toml`, relative to the page).

For bug reports: the version, build kind and commit (e.g. "v0.4.0 · dev ·
1a2b3c4") are at the bottom of the shortcut list (`?`), and on the
loading and "map could not be loaded" screens.

The viewer embeds egui's default fonts. Their licenses (SIL OFL 1.1, Ubuntu
Font Licence 1.0, MIT, Bitstream Vera) are in
[`crates/rusthour-viz/licenses/`](crates/rusthour-viz/licenses/) and must
accompany every copy of the viewer; the web build copies them into `dist/`.

### Web viewer

The viewer is online at <https://jkorinth.github.io/rusthour/>, with a
dropdown to switch versions: `main (development)`, the unreleased build redeployed on every push to
`main`, and every milestone release after v0.1.0 (each release attaches its
build as `rusthour-web-<tag>.zip`). Links are shareable (`?v=v0.2.0`), and each
version also works on its own, e.g.
<https://jkorinth.github.io/rusthour/main/> or `…/rusthour/v0.2.0/`.
One-time repository setting: Settings → Pages → Source: "GitHub Actions".

If a release's web build fails, re-run the `web-build` job of its
release-please run (or build it and `gh release upload <tag> <zip> --clobber`
by hand), then Actions → Pages → Run workflow. Every deploy unpacks all
releases; GitHub Pages caps a site at 1 GB.

To try a pull request's web build before it merges, download the
`rusthour-web-<sha>` artifact from the PR's CI run (kept 7 days), unzip it
and serve the folder: `python3 -m http.server`, then open
<http://localhost:8000>. Opening `index.html` directly does not work, as
browsers won't load WebAssembly from `file://`.

## Map data

Sample maps (the areas in [`data/areas.toml`](data/areas.toml)) are not
committed. They are built by the **assets** workflow: on GitHub, open
*Actions → assets → Run workflow* and optionally list area names
(comma-separated; empty builds all). It cuts each area from Geofabrik's Hesse
extract, imports each as a `.rhnet` map and publishes both as an
`assets-<date>` pre-release on the
[Releases](https://github.com/jkorinth/rusthour/releases) page, then opens a
PR that records the build in [`data/assets.toml`](data/assets.toml). PRs
opened by a workflow don't start CI: close and reopen that PR to run the
checks.

The browser viewer gets its maps from the GitHub Pages site: every deploy
bundles, per area, the newest recorded map into each version's `maps/`
folder (so a run for some areas keeps the others), and each release's web
build keeps the maps of its own commit. Maps are rebuilt
by running the assets workflow again (merge its PR, then rerun the Pages
workflow). That is needed after a `NETWORK_SCHEMA_VERSION` bump: the Pages
deploy skips maps of another schema, and the viewer then shows its demo grid.
A map whose release was deleted is skipped with a warning; a map whose
SHA-256 doesn't match fails the deploy.

Map data © OpenStreetMap contributors, available under the
[ODbL](https://www.openstreetmap.org/copyright); see
[`data/LICENSE`](data/LICENSE).

### Importing an area yourself

Most users won't need this: the assets workflow above publishes ready-cut
extracts and `.rhnet` maps. To import an area from
`data/areas.toml` yourself, use one of those extracts or cut it from a regional
[Geofabrik](https://download.geofabrik.de) extract with
[osmium](https://osmcode.org/osmium-tool/). `areas.toml` stores the bbox as
`[south, west, north, east]`; osmium wants `west,south,east,north`:

```sh
# bensheim-5km: bbox = [49.6585, 8.5883, 49.7035, 8.6577]
osmium extract -b 8.5883,49.6585,8.6577,49.7035 --strategy complete_ways \
    hessen-latest.osm.pbf -o bensheim-5km.osm.pbf
cargo run -p rusthour-import --features osm -- bensheim-5km \
    --input bensheim-5km.osm.pbf --output bensheim-5km.rhnet
```

The importer keeps only the part of the network connected to the road
nearest the area's center, and reports what it dropped: streets whose links
lie outside the area form islands no trip can reach. Dropping more than 5% of
the roads gives a warning; more than half is an error (the center may lie on
an island) unless you pass `--allow-drop`.

The importer stores the OpenStreetMap attribution in every `.rhnet` file;
anything that shows the map must display it.

## Crates

| Crate | Role |
| --- | --- |
| `rusthour-core` | Deterministic simulation engine; no I/O; builds for wasm32 |
| `rusthour-api` | The standard interface (`Simulation` facade, protocol types); later also a remote service |
| `rusthour-viz` | Interactive viewer, native and browser |
| `rusthour-cli` | `rusthour` binary: headless runs, statistics, comparisons |
| `rusthour-import` | Map assets: the `.rhnet` format (all targets, including wasm32); with feature `osm`, the native-only OSM importer and its `rusthour-import` binary ([ADR-0002](docs/adr/0002-map-asset-pipeline.md)) |

Frontends depend only on `rusthour-api`, never on `rusthour-core` directly
(see [ADR-0001](docs/adr/0001-crate-split.md)).

## Development

Install the local tools once:

```sh
cargo install --locked cargo-nextest cargo-deny cargo-shear typos-cli taplo-cli
# plus lefthook (https://lefthook.dev), then:
lefthook install
```

Hooks check formatting, clippy, spelling, TOML formatting and the
Conventional Commit message format. CI additionally runs cargo-deny,
cargo-shear, markdownlint, actionlint, zizmor and a wasm32 build.

All commits follow [Conventional Commits](https://www.conventionalcommits.org);
releases are cut per milestone by
[release-please](https://github.com/googleapis/release-please).

## License

[GPL-3.0](LICENSE)
