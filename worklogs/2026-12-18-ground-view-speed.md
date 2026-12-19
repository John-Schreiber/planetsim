# Ground view speed (`ground-view-speed`)

Branch `ground-view-speed` = master (with `ground-clip-fix`) + the commits below.
Machine: RTX 3070, Windows 11, two 3840x2160 screens, world
`out/bench/world-L7-S1-400.psnap`. All numbers: `fast` profile, 3840x2160
borderless fullscreen on the second screen (`window` field `3840x2160` in every
row compared), GPU time of `main_opaque_pass_3d` ("opaque") unless noted.
Single runs; repeat noise is about 1-2 ms at eye height (same code gave 60.2,
62.3 and 61.8 ms in three runs).

## What was done (commits, oldest first)

| commit | change |
|---|---|
| `2766478`, `1158f48` | **Windows**: automated runs (bench, demos, named runs) open on the non-primary screen, fitted and centred, bench fullscreen there (`util::placement`, `PLANETSIM_SCREEN`); plus bench-only knob `PLANETSIM_TILE_PX` and eye/hover ablation views |
| `b91dfe9` | tiles drawn nearest first |
| `9f857cc` | local coast band, early-stop coast noise, interpolated cell code, narrow wall blend; `Exp*` prototypes removed |
| `fef4bb6`, `f970018` | hairline cracks: anchor-based sample direction + GPU test |
| `d2ba8cc` | pops and hitches: paused world re-uploaded the keyframe buffer every 100 ms |

## Cost split (before any change)

Land-eye (1.7 m), land-hover (100 m), land-38km; opaque ms; every row one run
of the baseline code (`s2base` in out/bench.jsonl).

| | land-eye | land-hover | land-38km |
|---|---|---|---|
| full shader | 72.4 | 52.2 | 16.5 |
| triangles / tiles | 10.0 M / 4872 | 5.8 M / 2850 | 1.05 M / 511 |
| **vertices + raster** (flat shader) | **15.4** | **7.6** | **0.8** |
| shading (full minus flat) | 57.0 | 44.6 | 15.7 |
| of which pixel-proportional (see half resolution) | ~38 | ~31 | ~11 |
| of which per triangle (2x2 quads of tiny triangles) | ~19 | ~14 | ~5 |
| overdraw: tiles nearest first | -8.7 | -6.7 | 0 |
| pixel coast, all of it (vertex coast twin) | -20.1 | -17.0 | -6.6 |
| pixel coast, its noise only | -10.9 | -11.2 | -4.1 |
| steep-face second read (no-wall) | -16.2 | -13.9 | +0.2 |
| mineral patterns, both reads (no-ground) | -17.5 | -14.6 | -2.4 |
| colour noises (no-looks) | -2.4 | -3.4 | +0.2 |
| haze (no-haze)* | -5.4 | n/a | n/a |
| bump (no-bump)* | -6.9 | n/a | n/a |
| tile edge target 8 -> 12 px | 45.7 (5.3 M tris) | 33.7 (2.9 M) | 13.3 (0.5 M) |
| tile edge target 8 -> 16 px | 35.2 (3.4 M tris) | 28.0 (1.9 M) | 11.0 (0.35 M) |

* Rows marked * are from the first, windowed run (`split1`, eye full shader 73.9).
* The cuts overlap (they share the wall read's second call), so they do not add up.
* **Half resolution at the same tiles** (1920x1080 windowed, `window` field
  differs on purpose, tile counts identical, so selection is pinned): eye 43.7
  (flat 15.2), hover 29.0 (flat 7.6), 38 km 8.2. Selection is resolution
  independent anyway (target pixels and projection both scale with height), so
  there was nothing to pin. Shading = a + b * pixels gives the "pixel-proportional"
  and "per triangle" rows above (two points, so approximate).
* Overdraw: the early-Z pass works (no discard, no depth write in the fragment);
  the draw is one instanced draw in pool-slot order, so ordering the pool front
  to back is enough. A depth prepass was not built: it would repeat the whole
  15 ms vertex stage at eye height to save at most the ~9 ms measured as overdraw.
* Not separable: vertex cost from raster cost (the flat shader's 15 ms is both),
  and the share of the pixel-proportional shading that is pixels hidden behind
  nearer ground but passing early-Z (sorting is approximate by tile centre).
* The 12 and 16 px rows are an owner choice (coarser ground), listed as options.

## Before / after per commit

Opaque ms (frame mean / p99 ms in brackets where measured), 3840x2160 fullscreen.

| step | land-eye | land-hover | land-38km | tris at eye |
|---|---|---|---|---|
| baseline `7e6fb14`+knobs | 72.4 (75.1 / 95.7) | 52.2 (55.9 / 63.6) | 16.5 (19.7 / 33.2) | 9.98 M |
| tiles nearest first | 63.7 (66.2 / 87.3) | 45.5 (48.9 / 63.2) | 16.5 (19.5 / 23.1) | 9.98 M |
| coast band + early stop + interpolated code + narrow wall | 53.7 (56.0 / 73.8) | 37.4 (40.0 / 43.8) | 11.3 (14.2 / 31.3) | 9.98 M |
| crack fix with `tan` | 60.2 (61.8 / 83.5) | 36.5 (38.4 / 43.0) | 11.6 (13.7 / 16.2) | 9.98 M |
| crack fix, series (final) | 57.6 (59.0 / 73.2) | 36.3 (38.2 / 44.0) | 11.6 (13.7 / 16.2) | 9.98 M |

* The "coast" row's p99 at 38 km (31.3) still contained the 30 ms stalls that
  the keyframe fix removed; after it the 38 km p99 is 16.2.
* The crack fix costs 2.8 ms at eye height (54.8 with the old direction, 57.6
  with the series, 60.2 with `tan`) and 1.6 ms at 100 m.
* Globe view (frame mean / p99): 7.2 / 33.1 before (windowed, ground-clip-fix
  worklog; fullscreen 7.2 / 33.1 for `fly1`'s first frames) -> 4.2 / 6.9 after.
* `fly-in-eye`: 25 pops / 104 hitches -> 0 pops / 1 hitch (windowed baseline
  from the ground-clip-fix worklog: 11-15 pops, 30-43 hitches).

## Release headline (commit `f970018`, 3840x2160 fullscreen, release build)

| view | frame mean | p99 | opaque | triangles |
|---|---|---|---|---|
| globe | 4.0 | 6.0 | 2.5 | 247 k |
| land-38km | 14.0 | 17.7 | 11.8 | 1.05 M |
| land-lowest | 16.1 | 17.8 | 14.0 | 1.12 M |
| sea-lowest | 12.3 | 13.9 | 10.4 | 1.19 M |
| coast-38km | 13.9 | 16.1 | 12.0 | 1.03 M |
| land-hover | 39.2 | 41.7 | 37.3 | 5.84 M |
| land-eye | 60.9 | 72.2 | 59.5 | 9.98 M |
| fly-in-eye | 19.0 | 68.9 | 16.9 | 0 pops, hitches see run |

(`fly-in-eye` p99 is the eye-height end of the sweep.) The release 38 km p99 of
17.7 is above 16.7 (fast run: 16.2); no release baseline was measured, the
before column above is the fast profile.


## Cracks: cause and fix

Cause (verified with a GPU test): the vertex shader sampled the cell gather and
the coarse relief at `normalize(p0 + delta)` from its own tile centre `p0`
(f32). Two tiles sharing an edge got a direction that differs in the last
bits: **up to 0.57 m apart** at shared vertices of neighbouring level-17 and
level-20 tiles (90 pairs: same level, 2:1, mid-morph), and the coarse relief
and gather are sensitive to that. The L1-2 worklog's diagnosis (f32 rounding of
`up` in coarse `disp_recipe`) was right. Fix: each tile carries its level-6
ancestor's centre; `tile_sample_up` computes the direction from the anchor from
operands that are exact multiples of 2^-(level+5), so neighbours under one anchor
compute a shared vertex identically (bit-identical direction, hence height).
Test `dev::parity::tile_edge_heights_agree` (GPU compute shader running the
shader's own function and `disp_recipe`) asserts bit-equal directions and
heights; it prints the old formula's gap for comparison and would fail with the
old formula (not run that way: the old path is only kept as the printed
reference). Remaining seams: where two anchors meet (every 2^-6 of a face, about
150 km): not covered.
Screenshot pair, same camera (`PLANETSIM_DEMO=ground`): before
`C:\Users\bzbb4\planetsim\.claude\worktrees\ground-clip-fix\out\demo-00-8.5s.png`
(dark hairlines on the near ground), after
`C:\Users\bzbb4\planetsim\.claude\worktrees\ground-view-speed\out\crack-after-ground-demo.png`
(none).

## Pops and hitches at 10 000-18 000 km: cause and fix

Not tile switches, not the detector. Every ~0.11 s the frame time jumps by
~30 ms (4 ms -> 33 ms) at the same wall-clock period at every altitude, and
the "pop" is the frame after it: the camera follows the clock, so a 30 ms frame
moves it ~8x further (diff block 0.07-0.10 against a trend of 0.012), a real
visible jerk. The period matches the sim thread's publish interval (100 ms,
`runner.rs`): a paused world (the bench) republishes its frame every 100 ms,
`smooth.rs::push` treats a paused frame as "start over" and rebuilt and
re-uploaded the whole 5-slot keyframe buffer (tens of MB). Fix: a paused frame
with identical cells on the same tree is ignored. It also removed the globe
view's p99 of 33 ms (-> 6.9 ms) and every still view's p99 tail. Not fixed:
when the sim runs, each keyframe still re-uploads the whole buffer (the owner's
"pulses"); a per-slot partial upload is the follow-up.

## Windows (coordinator request)

`util::placement`: PLANETSIM_SCREEN=primary|other|N, default `other` for demos,
benches and any run with PLANETSIM_RUN, else primary. Fullscreen covers the
chosen monitor exactly; windowed sizes that do not fit are shrunk (98 % x 90 %
of the screen, aspect kept: Bevy has no work-area query) and centred with the
real frame (re-centred once winit reports it, main thread). Rectangles read with
GetWindowRect: bench fullscreen on screen 2 (3840,0)-(7680,2160); demo
1280x720: (5112,700)-(6408,1459) = 1296x759 with client 1280x720, centre
(5760, 1079.5) = the monitor's centre; `-Size 3840x2160` on the primary: shrunk
to 3456x1944 (client) and centred, script warns. Tests: `util::placement::tests`
(one monitor, a second monitor to the left with negative x, different sizes).
The window first opens on the primary for a moment before being moved (monitors
are only known after startup).

## Decisions for review

0. **Ground triangles 12 px instead of 8** (`tile_px` in
   `app/assets/graphics.toml`; chosen by the coordinator, 2026-12-19, owner
   asleep). Side by side at full 4K size, 8 and 12 look equally detailed;
   16 is coarser. Saves 16 ms at eye height and 10 ms at 100 m. Reverse:
   set it back to 8.

1. **Tiles nearest first by tile centre** (always on). Reverse: delete the sort in `tiles.rs::update_tiles`.
2. **Wall blend 0.62-0.72 of sin(slope)** (was 0.5-0.85) and its height lift from the interpolated cell code. Visible difference only on slopes between about 38 and 46 degrees (6.5 % of pixels differ by more than 8/255 in the hover view; none visible at 38 km or eye in side-by-side). Reverse: `WALL_LO`/`WALL_HI` in `globe.wgsl`.
3. **Interpolated cell code and amplitude replace the per-pixel leaf lookup** (`coast_tiles.wgsl` deleted; bindings 15 and 17 are vertex-only). The cells' blend is smooth over leaves; the coast noise still runs per pixel. Reverse: git revert `9f857cc`.
4. **Early-stop coast noise** drops octaves worth less than the remaining bound (exact where it changes land vs sea, within tens of metres elsewhere).
5. **Anchor level 6** for sample directions (`ANCHOR_LEVEL`).
6. **Paused identical frames are ignored** by the smoother.
7. **Window placement default** (above) and the 98 %/90 % fit margin instead of the work area.
8. The relief bound in `tiles.rs` tile selection already uses the real exaggeration in production (`globe.shown_exaggeration`); the 15/6/3.5 guess is in the test helper only (`test_camera_input`). Left as is; not a cost.
9. Left in the bench: `PLANETSIM_TILE_PX`, ablation `NoCoastNoise`, eye/hover views.

## What is left to 16.7 ms at 4K (target p99)

Met (fast profile, p99): globe 6.9, orbit-150km 15.1, land-100km 14.9,
land-38km 16.2-16.9, sea-lowest 15.2; not met: land-lowest 18.3, dusk/afterglow
lowest 19.4/18.9, forest-lowest 20.1, land-hover 44.0, land-eye 73.2.
Remaining at eye height (57.6 opaque): vertices+raster ~15 + 2.8 (crack fix),
mineral patterns ~13, steep-face read ~9, per-triangle quad cost ~19 (overlaps),
coast ~3.3 (noise), bump 2.7.

Options (owner choices marked *), with estimated gain at eye height:

* **Tile edge target 8 -> 12 px***: measured -27 ms opaque at eye (72.4 -> 45.7 on baseline code), -18 at hover; **-> 16 px**: -37 / -24. Visible: coarser ground and silhouettes.
* **Anisotropic tile selection** (coarser along the view direction at grazing angles, because triangles are ~8 px wide and ~1 px tall): est. -30 to -40 % triangles at eye; silhouettes lose vertical resolution. A cousin of the above.
* **Hidden-tile culling** (horizon/occlusion by a per-tile height bound): est. -20 to -30 % of vertex work (-4 ms) and per-triangle shading; a day or two, needs a conservative per-tile max height.
* **Baked mineral patterns** (item 5): est. -8 to -10 ms at eye (cellular noise, dune crests into tileable textures); look drift small; a day.
* **Baked coast warp** (item 1b): est. -1.5 ms; needs the Rust twins.
* **Vertex gather once per tile, not per vertex** (compute pass writing a 9x9 per-tile grid of blended cell data): est. -8 ms vertex at eye; a few days, touches every tile consumer.
* **Wall read for the bump only** (colours from the sphere direction): est. -6 ms; brings back vertical colour streaks on cliffs (owner refused).

## Tile edge setting (`app/assets/graphics.toml`, `tile_px`, default 8)

`PLANETSIM_TILE_PX` overrides it. Fast profile, 3840x2160 fullscreen, same
camera. Screenshots: `out/tilepx-<px>-<view>.png`.

| tile_px | land-eye mean/p99/opaque, tris | land-hover | land-38km |
|---|---|---|---|
| 8 | 57.8 / 74.1 / 56.4, 9.98 M | 35.7 / 40.7 / 33.9, 5.84 M | 13.1 / 19.0 / 10.9, 1.05 M |
| 12 | 41.2 / 50.0 / 39.7, 5.26 M | 25.9 / 30.0 / 24.0, 2.95 M | 10.9 / 17.9 / 8.7, 0.50 M |
| 16 | 35.7 / 41.1 / 34.4, 3.37 M | 21.4 / 23.9 / 19.5, 1.88 M | 10.0 / 11.5 / 7.9, 0.35 M |

Even 16 px does not reach 16.7 ms at the eye or hover views.
