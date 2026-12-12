# 4K at 60 fps, the sky, and the close-up: status and plans

> **Now (2026-12-05):** Partly done: the 4K work is in master (c566a45). Its "Open" list feeds DESIGN 32 and the optimization track. See the [roadmap](roadmap.md) for order and open decisions.

planetsim-70, 2026-12-04, branch `frame`. The owner asked for 60 fps at
full screen, the pop-in fixed, a bigger focus patch, and an idea of how
many triangles there are to spend on terrain and 3D life. During the work
they added: remove the clouds, a sky that isn't space by day, haze and
softer atmospheric light, the patch-edge crack, dust in the air, and a plan
for dust and smoke coloured by their sources.

## Where the frame time went

Measured with the frame bench (`scripts/bench-frame.ps1`, below) on the
owner's machine: RTX 3070, Vulkan, 3840×2160, vsync off, `fast` profile.
GPU pass times don't depend on the profile.

- **Triangles are not the limit.** The globe mesh is 2.95 M triangles; the
  close-up adds the near field (133 k) and the patch overlay (520 k), 3.6 M
  in all. Drawn with flat colour, the whole close-up took **0.8 ms** of GPU.
  There is room for several million more triangles (terrain, 3D plants and
  animals) before geometry matters. What costs is per-pixel shading, and
  every new surface pays it per pixel, so 3D life should use simple shaders
  or the baked textures below.
- **Per-pixel noise was almost all of it.** Ablations at land 38 km (opaque
  pass 27.6 ms): bump relief 6.4 ms, ground layers 6.5, coastline 5.5,
  mottle + crowns + snow line 9.4. At sea, the 48-train waves were 23 ms of
  45. On the whole-globe view the clouds were 63 ms of 77.

## What changed (commits on `frame`)

| Commit | Change |
|---|---|
| 44ac300 | Bench finished and run; clouds removed (owner); gradient noise baked into a tileable 3D texture (`noisetex.rs`, one read per octave instead of eight hashes); coast noise skipped where a pixel can't reach the shore (exact bound); wind waves baked into a looping tile laid along the local wind (16 direction bins, cube-face planes); `PLANETSIM_FULLSCREEN=1` and F11 |
| 88dec7a | Daytime sky from the ground (the atmosphere shell was culled from inside); aerial perspective on the ground (`air.wgsl`, shared with the sky); the sim's dust column thickens and tints the haze |
| f284499 | The black crack along the focus patch's edge (the line of sight passed through the patch's fading rim into the square the near field and globe left empty) |
| b5b41ce | Near field and patch morph instead of popping; near field rebuilds only on real data changes, in a background-priority pool |

Frame time, mean ms (p99 in brackets), 4K:

| View | Before | After |
|---|---|---|
| globe | 77.5 | 10.2 |
| 150 km over land | 81.4 | 7.9 |
| land 38 km | 32.0 | 13.0 (14.7) |
| land, lowest camera | 33.7 | 13.5 (15.5) |
| sea 38 km | 53.8 | ~12 |
| sea, lowest camera | 61.3 | 13.5 (15.6) |

All views are now under 16.7 ms (60 Hz) at 4K, with 1–3 ms to spare.
**Not yet measured:** a `--release` run (D: was too full for a release
build of the app, at 0.1–5 GB free).

**Fullscreen** (`-Fullscreen -Fast`, 2026-12-05 00:23): the GPU passes
match the windowed run (opaque 5.3–12.7 ms across the views), so the
GPU fits 60 Hz in fullscreen too. The frame times of that run are not
valid: another session was compiling on every core at the time, and
frames waited on the CPU (p99 up to 180 ms). Re-run with nothing else
building.

## The bench

- `cargo ex bench_world -- 6 1 400` makes `out/bench/world-L6-S1-400.psnap`
  (rebuild it after sim changes).
- `pwsh scripts/bench-frame.ps1 [-Fast] [-Label x] [-Size WxH] [-Fullscreen]`
  prints frame ms, GPU passes and triangles by part.
- `PLANETSIM_BENCH_VIEWS=globe,land-38km` picks views. Each view saves a
  screenshot to `out/bench/shots/<label>-<view>.png`, for before/after
  looks.
- Two runs agree within about 1 %. Windows paces the window to 60 Hz
  while another window has focus (frames come in at exactly 16.67 ms), so
  don't type elsewhere during a run.

## Pop-in: what morphs now

- **Near field:** each vertex carries what the previous mesh showed at its
  place; the shader blends over 0.6 s. Jumps it hides, from the bench logs:
  the patch arriving (the near field sinks under it, 768 m rms), zoom
  octave steps (55–114 m), new data (10–30 m).
- **Patch updates:** the previous relief stays bound and the overlay blends
  to the new one over 0.4 s while it spins up, 1.5 s after.
- **Not yet verified by measurement:** a frame-difference series over a
  zoom sweep and a patch spin-up (the owner's motion checks,
  `out/viewer.jsonl`). Next step: a bench view that descends from 0.02 to
  the lowest camera, logging per-frame change.

## Bigger focus patch (documented, not built; owner 2026-12-04)

*Decided 2026-12-05 (owner): build it with the LoD plan's phase 6 patch
hand-over, using option 1 seeded from the LoD twin; see
[fractal-lod](deprecated/fractal-lod-and-landforms.md#phases).*

Wanted: 102 km instead of 51 km at the same 200 m detail (512² cells).
Measured patch step (all cores, `cargo ex patch_bench`): 256² 14 ms,
512² 66 ms (4.7×). The 6 Myr spin-up is 3000 steps; in the app the patch
thread has a quarter of the cores at low priority, so about 1.5 min today
becomes about 6 min. GPU cost is not a concern (the overlay goes from 0.5 M
to about 2 M triangles; shading cost follows the screen area, not the
patch's size).

Options:
1. **Coarse-to-fine spin-up (recommended):** spin up at 256² × 400 m
   (the same cost as today), then refine to 512² × 200 m (bilinear heights,
   layers by nearest) and run the last ~1 Myr at full detail to carve the
   fine valleys. Same wait as today. Needs a `Patch::refine` in
   `sim::patch` (viewer-only, nothing feeds back). About a day.
2. 512² with a longer spin-up: two constants (`PATCH_N`, `TEX_FULL` →
   2048).
3. 384² (77 km): constants only, about 3.5 min.
4. 512² with a 2 Myr spin-up: same wait, a less carved landscape at the
   start.

Whichever is chosen, the near field's `NEAR_UNDER_PATCH` (0.45) and the
patch's rim widths are shares of the half width and scale with it.

## Distance blur

Not built. A camera depth-of-field blur on landscapes reads as a miniature
(tilt-shift): the eye and real cameras focus far scenery sharply, and what
softens distance is the air. The haze above does that physically: it
thickens with distance, pressure and dust. If a blur is still wanted, two
cheap kinds fit:

- a slight blur only on what the haze has mostly hidden (blur radius ×
  (1 − transmittance)), which reads as heat shimmer and humidity;
- Bevy's `DepthOfField`, which needs a depth prepass. The globe materials
  turn the prepass off and use their own vertex shader, so the prepass
  would need a variant of `globe_vertex.wesl`, plus a few ms at 4K.

Owner's call after seeing the haze.

## Plan: dust and smoke coloured by their source

Today the air has one global dust column (`Climate::dust_column_g_m2`,
g/m²), which the haze shows as an ochre Mie term, the same colour
everywhere.

1. **Per-cell aerosol load with a composition.** The climate already
   carries dust per cell internally (`dust_load`, advected on the wind
   stencil). Carry a small composition with it: the source cell's ground
   minerals (the `sim::ground` words A–B: quartz, feldspar, clay,
   carbonate, mafic, evaporite, plus iron oxidation), mixed by mass as
   dust moves. Add smoke as its own load: from wildfire activity (word 13)
   with the burning cover's type, and volcanic ash and sulphate from
   eruptions and flood basalts.
2. **Colours from the sources,** using the mineral colours the ground
   already uses (`COL_QUARTZ` …), with iron oxidation reddening:
   - Sahara-like: quartz and iron, ochre;
   - clay: grey-brown;
   - evaporite and carbonate: pale, near white;
   - basaltic ash: dark grey;
   - smoke from forest fires: brown-grey, bluish when thin (small
     particles scatter blue);
   - volcanic sulphate: white haze and red sunsets.

   Each kind gets a scattering colour, an absorption colour and a particle
   size, which sets the Mie phase g: dust coarse, around 0.7–0.8; smoke and
   sulphate fine, around 0.6, which scatters more blue.
3. **Into the viewer:** pack the aerosol per cell into the cell record
   (one more word: load, and an index or colour), blend it per vertex like
   the other words, and let `air.wgsl` take a local Mie colour and depth
   instead of the global one. The haze then varies by region: plumes
   downwind of deserts, smoke over burning forests, ash under eruptions.
4. **Sim side:** dust already feeds the energy balance through albedo. If
   the composition changes absorption (dark ash and smoke warm the air,
   sulphate cools), that is a model change, and per the determinism rules
   it is a regression-run change and the owner's call. The viewer side
   (colour only) can come first.

Steps 1 and 4 are in the sim crate (climate), so coordinate with whoever
holds it.

## Open

- Release-build numbers and a fullscreen run, once D: has room
  (`scripts/cache-check.ps1`).
- The frame-difference check of the morphs (above).
- Headroom: spending more (3D life, a bigger patch, blur) should start
  from the bench. Done (2026-12-05): mottle, crowns and the snow line
  share one octave loop over a texture of four independent noises
  (`noisetex.rs` `noise4_image`, globe.wgsl `fbm3`). The sea's depth warp
  and its bloom swirls' warp share one too, and the swirl runs only where
  there is a bloom. Opaque pass at 4K, interleaved runs against master:
  land 38 km 10.3 to 9.8 ms, lowest camera 11.4 to 10.8, sea 38 km 9.15
  to 8.3, sea lowest 10.2 to 9.3; the overlay rim (transparent pass) 1.44
  to 1.22. Frame time down about 0.6 ms on land and 1 ms at sea. The looks
  match (crowns about 7 % finer, the swirl warp at 37 instead of 40).
- Haze samples: measured, kept at 6 (2026-12-05). Each sample costs about
  0.14 ms of GPU at 4K (bench with 32 against 6), so 4 would save 0.3 ms
  and 3 about 0.45. Against a 256-sample reference of the same march
  (camera 25–150 km, sun from 60° to just below the horizon, ground 20–600
  km away), the worst colour error is 4–5 % at 6 samples, 7–11 % at 4, and
  12–17 % at 3, all at the far horizon with a low sun, where the haze
  matters most. The median case is off by under 1 % even at 3. The error
  comes from the sunlight and shadow changing along long low-sun paths:
  integrating each step's in-scattering exactly against its extinction
  (Hillaire's energy-conserving form) barely helps (16 % at 3 samples).
  Fewer samples would need non-uniform steps placed by where the sun
  column changes; not worth it for 0.3–0.45 ms.
- A sharp-edged dark pit in the near distance at the lowest camera, on
  master (the bench's `land-lowest` shot): shaded ground through a cut,
  likely the sunk near field showing where the patch overlay doesn't cover
  it.
- **Humidity in the haze (todo).** The air has a fixed background haze
  plus the global dust; water vapour plays no part. Humid air swells haze
  droplets: larger, greyer, more forward-scattering than dust (Mie g ~0.8,
  near-neutral colour), so humid sunsets are soft, pale and glowing where
  dusty ones are deep red. Feed the climate's humidity (global first,
  then per cell with the aerosol word in the plan above) into `air_make`
  as a third Mie term. Viewer only; no sim change.
- Twilight check on screen after the banding fix: the sky's sun column is
  now analytic (`air_sun_column`, within 2% of a numeric integral) where
  the old 4-step march undercounted it, so low suns read warmer and the
  day sky a little less blue. Retune `SUN` (atmosphere.wgsl) or the
  twilight knob only if the owner finds it too dark.
- planetsim-d5's sea work: the waves are now a baked tile (`wave_image`
  in `noisetex.rs`); the old train bank is gone from `wind_waves`
  (`crests` for dunes still uses trains).
- Frame times on master after `life` merged (2026-12-05, same bench, a
  busier machine): land 38 km 14.4 ms, lowest camera 16.8 ms, against 13.0
  and 13.5 before. The opaque pass is about the same (10.3, 11.2), so the
  difference is mostly CPU. Re-measure with nothing else running before
  blaming `life`.
- A thin black line on the horizon at the lowest camera (on master; seen
  in the bench's `land-lowest` shot). Probably the far edge of the near
  field or of the sky shell.
- The empty square while the patch overlay was being built is fixed on
  branch `overlay-ground` (docs/deprecated/patch-overlay.md).
