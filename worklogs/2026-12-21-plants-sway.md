# 2026-12-21 plants-sway: wind sway draws, blades arch

## Done
- **Why the plants vanished:** `plant_sway.wgsl` used a naga_oil `#import` of Bevy modules. Bevy 0.20's modules are
  WESL, so the import never resolved and the pipeline waited for ever. Not the per-frame material write, which stays.
  Now `plant_sway.wesl`, with a test that validates it against stubs.
- Sway: own system `sway_plants` (no clippy allow); tip bend saturates with wind; plants read the gusts up to 2 m
  off their place; bench views `forest-eye-wind-a/b/c` hold the sway clock 0.5 s apart.
- Blades: 4 segments, arch growing to the tip, sideways turn, roll, taper; per-blade draws; 6 seeds per variant.
  91–119 triangles a tuft, cap still 120 (at most 17 blades, was 22).

## Measured (fast, 1600x1000, two runs; opaque GPU ms, plants on / off)
- eye 8.51/8.14, 8.65/8.19; 10 m 8.49/8.23, 8.63/8.32; hover 7.24/7.24, 7.43/7.41.
- Motion frames: only plants differ. Block matching saw no shift, but it is dominated by still ground, so it says nothing
  about the plants. The shader's formula re-run in Python (4 m/s, 60 s), spread over time of the mean of all plants
  against one plant: 1 m radius 0.080/0.137, 3 m 0.072, 6 m 0.053, 12 m 0.022. So close neighbours share part of the
  gust; a wide patch does not move in step.

## Checks
- fast-build OK; app tests 134 passed. Lint: warnings in sim and plate_soup, files not touched here; only the end of
  the lint output was read.
- Workspace minus app: all passed but `pulse`. Rerun alone: test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; . Not compared with master.

## Open
- Dark, near-black patches on drooping blades, more visible than on the straight ones. Likely `double_sided: true`
  flipping the normal on back faces; try `double_sided: false` with `cull_mode: None`. Not tried.
- The tufts look lower and thinner than before. Raise `height_m` or lower the herb `curl` if unwanted.
- Not watched live: judder and the feel of the gusts are unjudged.

## Decisions for review
- Tip bend 0.45 · v / (v + 5): 0.20 of height at 4 m/s, 0.30 at 10, replacing D6's 3 %. Chosen by judgement, not fitted
  to data. Reverse: `sway_max`.
- Real time, so grass moves while the world is paused: pause is a flag in the sim thread, and the aurora also runs on
  real time. Reverse: stop `sway_plants` on that flag.
- Fewer, wider-bodied blades rather than a higher triangle cap. Reverse: herb `count` and `BLADE_SEGMENTS`.
