# Ground view speed, round 2 (`ground-hidden-tiles`)

Machine: RTX 3070, fast profile, 3840x2160 fullscreen on the second screen,
paused world, world `out/bench/world-L7-S1-400-f43.psnap` (format 43, made
2026-12-19; **new world: do not compare with the 2026-12-18 tables**).
Noise between runs at eye height: 2-4 ms. Single runs unless said.

## Valid baseline (committed code, culling as it was)

| view | frame mean / p99 | opaque | tiles | triangles |
|---|---|---|---|---|
| globe | 3.7 / 6.2 | 1.7 | 48 | 133 k |
| land-38km | 12.2 / 14.8 | 9.4 | 245 | 535 k |
| land-hover | 26.9 / 30.7 | 24.2 | 1443 | 2.99 M |
| land-eye | 38.2 / 50.2 | 36.3 | 2574 | 5.31 M |

(Coordinator's run of master: land-eye 33.7 opaque.) Pictures in
`out/bench/shots/b1-nocull-*.png`: land-eye is a steep bare rock face.

**Lost hours, my bug:** my first benches showed open ocean everywhere. A panic
in my new bounds code killed the smoother thread, the cell buffer never reached
the GPU, every view drew blue. All numbers from before the fix were thrown away.
Guards added: the bench exits 3 when a land view has no land under the camera or no cells on the
GPU; `util::watch` logs an error naming a dead pipeline thread (smoother, prep)
and makes bench and demo runs exit 4.

## Sim or graphics? (step 0b)

GPU-bound. Paused vs `PLANETSIM_BENCH_LIVE` (sim advancing 1 Myr in the run; the
world changes, so the same view shows different ground: compare globe only):
globe 3.7 -> 5.3 ms mean, p99 6.2 -> 12.1 (keyframe buffer re-uploads); land-eye
live 25.1 (opaque 23.6) on different ground from the paused 38.2. The simulation
costs about 1.5 ms mean and doubles the globe p99; the ground views are the
opaque pass: 36 of 38 ms at eye height. A same-ground live/paused comparison is
still to do (idea: alternate pause and run in one session).

## Where the time goes (step 0d and shading)

Opaque ms at eye / hover, single runs:

| | eye | hover |
|---|---|---|
| full | 33-36 | 24.2 |
| flat colour (vertices + raster, same triangles) | 7.9 | 3.5 |
| no mineral patterns (`ground_detail`) | -10 (22.7) | -8.4 (15.9) |
| no steep-face second read | -6 (26.7) | -7.5 (16.8) |
| no bump noise | -1.2 | -3.1 |
| no coast noise | -1.6 | -3.2 |
| no colour noises | -0.6 | -1.9 |
| no haze | 0 | -1.4 |
| tile_px 24 instead of 12 (1.86 M / 1.0 M triangles) | 19.1 (flat 2.7) | 14.5 |

- Three quarters is pixel shading of the ground material.
- **Triangle count is worth a third even so:** halving the edge count at the
  same camera (12 -> 24 px) cuts opaque 33-36 -> 19 at eye and 24 -> 14.5 at hover;
  the flat part only 7.9 -> 2.7. The shaded part falls 28 -> 16: 2x2-quad waste
  of the thin grazing triangles. This is step 2's lever; it was not built.
- Visible share of the drawn tiles (`PLANETSIM_BENCH_VISIBLE=1`, 5x5 surface
  points per tile against the CPU height twin, upper bound): eye 555 of 2574
  (22 %), hover 494 of 1443 (34 %). At eye, all 1,000+ tiles beyond 1 km are
  hidden (the camera sits at a rock wall), and about 60 % of the nearer ones.
  Hidden tiles cost only vertex and raster (~8 ms of 36 at eye in total), so even
  perfect occlusion culling gains under ~6 ms at eye.

## Height bounds for culling (step 1): built, tested, reverted

Per-patch height bounds (`app/src/render/bounds.rs`, `sim_detail::bound`: bounds on
the cell blend, keyframe overshoot, coast easing, and both relief generators,
proven against the evaluators in tests) replacing the planet-wide 28 km in the
horizon and frustum tests. Commits `6a4daf6`, `a4c9d50`; reverted in `1ab021c`
(kept in the history).

- Gain: land-eye 5305 -> 5234 k triangles (1.3 %), 38 km 535 -> 507 k (5 %),
  hover 2989 -> 2915 k (2.5 %); frame time differences are inside the noise
  (38.2 -> 33.9 / 12.2 -> 11.7 / 26.9 -> 26.2).
- With the strictly provable floor (relief can pull inland ground below sea
  level) it was **worse**: +13 % tiles (the relief bound is 2-5x the realized
  relief: disp 3.06 against 1.27 seen, height stack 5x). Default had to assume
  the sea-level floor, as the old selection did.
- Pictures identical to the pixel bound of the run-to-run noise: culled vs
  unculled differ by at most 1/255 in a 14x10 px patch (hover), 4/255 (eye),
  13/255 (38 km); two unculled runs differ by up to 133/255 (waves).
- Hill-behind-hill culling (1c) not built: the bounds' lower side is too weak
  to occlude, and the gain is capped at a few ms (above).

## Done and kept

- `bench-frame.ps1`: default world name carries the snapshot format (read from
  `crates/sim/src/snapshot.rs`), `-Live`, non-zero exit when the app fails.
- Bench lines carry `sim_myr` (start, end of the measurement), world land share,
  land-view guard, `PLANETSIM_BENCH_VISIBLE` report (`out/bench-visible.jsonl`).
- `util::watch` (dead thread notice), `docs/ground-cache-plan.md` (design only).
- Fly-in-eye (culled and not): p99 47.8 / 44.0, 0 pops, 0 / 2 hitches.

## Open and next

1. Pixel shading is the work: ground cache (design in `docs/ground-cache-plan.md`),
   prototype not started.
2. Triangle count at grazing angles (tile_px 24 equivalent): visible-error LOD.
3. Same-ground live vs paused comparison; world-L7-S2-200-f43.psnap exists as a second world.

## Decisions for review

- Reverted the culling bounds (no gain in the ground views). Reverse: `git revert 1ab021c`.
- Tile bounds, if brought back, assume a sea-level floor (not provable).
- Dead pipeline threads end bench and demo runs (exit 4).
