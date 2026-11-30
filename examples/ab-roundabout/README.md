# A/B study: a roundabout on Berliner Ring

Does replacing a signalled crossing with a roundabout help? This example
runs Bensheim twice, as it is and with one crossing rebuilt, and compares
the two statistically.

The crossing is Berliner Ring / Robert-Bosch-Straße / Hagenstraße (OSM node
11324171), with traffic signals. The files:

| File | What it is |
| --- | --- |
| `base.toml` | Scenario A: bensheim-5km, 1,000 vehicles, 1 simulated hour, seeds 1–10, metrics on |
| `roundabout.toml` | Scenario B: the same, plus the patch below |
| `roundabout.patch.toml` | The edit: the crossing as a roundabout, its eight arms listed by OSM way and nodes |

1,000 vehicles is ordinary town traffic: trips take about 1.5 times their
free-flow time. ADR-0010 (addendum M5.9) shows how delay grows with demand.

## Run it

From the repository root, download the map the patch was made on (the
`assets-2026-11-11` build) next to the scenarios:

```sh
curl -L -o examples/ab-roundabout/bensheim-5km.rhnet \
  https://github.com/jkorinth/rusthour/releases/download/assets-2026-11-11/bensheim-5km.e9d8f9f4ece79ee200f2f4f48fcff6be72a5441f38731e376944d1473e7431e9.rhnet
```

A map you already have works too: add `--map <file.rhnet>` to both `run`
commands. Then run both scenarios and compare them:

```sh
cargo run --release -p rusthour-cli -- run \
  --scenario examples/ab-roundabout/base.toml --out base.json
cargo run --release -p rusthour-cli -- run \
  --scenario examples/ab-roundabout/roundabout.toml --out roundabout.json
cargo run --release -p rusthour-cli -- compare base.json roundabout.json
```

This works in scripts and wherever `CARGO_TARGET_DIR` puts the build. The
binary itself is `target/release/rusthour` (or
`$CARGO_TARGET_DIR/release/rusthour`), if you'd rather call it directly.

Each run takes about 10 s per seed in a release build, so under 2 minutes
each. B warns that the edit replaces the signals and that three entries
lose their turn lanes; that is expected. For a quicker first look, add
`--duration 10min --seeds 1..5` to both runs.

## What you get

The numbers vary a little with the build, but the picture should be this
(abridged):

```text
Edits in A: none
Edits in B:
  roundabout-1: roundabout at junction node 11324171 (Berliner Ring / Hagenstraße / Robert-Bosch-Straße)

                                                  A                B             B − A (95% CI)      g
throughput (veh/h)                        5659 ± 83        5657 ± 69             -2 (-72 to 68)  -0.02
mean delay (s)                          187.6 ± 3.4      190.3 ± 5.0         +2.7 (-1.5 to 6.9)  +0.43
...
- No significant difference in throughput (95% CI -72 to 68 veh/h).
- No significant difference in mean delay (95% CI -1.5 to 6.9 s).
...
Edited junction roundabout-1: node 11324171 (Berliner Ring / Hagenstraße / Robert-Bosch-Straße) and the junctions it created
  vehicles entering                        298 ± 15         595 ± 12          +297 (278 to 317)
  approach delay per vehicle (s)         13.3 ± 0.7        1.6 ± 0.3     -11.7 (-12.6 to -10.9)
  approach delay in total (veh·h)         1.1 ± 0.1        0.3 ± 0.1        -0.8 (-1.0 to -0.7)

Roads with the largest change in flow (veh/h), A → B:
       98 → 244          +146 (134 to 158)  way 334194312 from 3412880141 to 11324171 (Berliner Ring)
...
Only in B (4; created or removed by an edit, or without traffic in the other):
      322  road 0 of edit `roundabout-1`
...
```

How to read it:

- **Network:** no headline value changes significantly. One junction in a
  town of a few thousand trips an hour rarely moves the totals.
- **The junction:** vehicles wait 1.6 s instead of 13.3 s to get through,
  and twice as many use it. Routing no longer expects a red light there,
  so traffic moves onto Berliner Ring (the road ranking), which is why the
  network's totals stay flat.
- **Only in B:** the four ring roads the edit created; the junction it
  replaced is matched to its ring by the edit's id.

`rusthour compare --help` and the README's "Comparing two results" section
explain the columns; ADR-0010 (addendum M5.8) the statistics. At 5,000
vehicles, the gridlock stress test, the same edit shows the roundabout's
limit instead: more vehicles still enter, but each waits longer (ADR-0010,
addendum M5.8).

To study your own edit, copy the three files and change the patch: by
hand, as here, or saved from the viewer's edit mode (M5.4). Keep
everything else the same in both scenarios, so the comparison stays paired
by seed.
