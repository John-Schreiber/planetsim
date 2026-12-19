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

## Update: after the cache was dropped (later 2026-12-19)

What was done, in commit order after the antialiasing setting:

- `adffc22` Remove `ground_detail` (dunes, cracks, salt, pits, lava, provinces, iron bands, clasts, second read), `crests`,
  `DUNE_TRAINS`, `worley`/`worley8`, the mineral colour constants and the bench's no-ground/no-crests cuts
  (about 320 lines out of the shaders, no sim change). Cell words nothing reads any more in the fragment: `ground_b.z`
  (fe), `ground_b.w` (ox), `ground_c.x` (corg), `ground_c.w` (grain).
- `924b52a` Snow by climate (cell temperature below about -2 C, full at -8 C) or height, on the drawn slope's own
  steepness (gone by about 42 degrees), noise only roughening the edge.
- `0a8596e` WIP step 1: nine baked layers (`ground_textures.toml`, `render/groundtex.rs`), tile texture coordinates
  (`TileGpu::tex_origin`, vertex varying `tex_m`), textured fragment path, off by default (`ground_textures` in
  graphics.toml or `PLANETSIM_GROUND_TEX=1`).
- Bump slope cap (`bump_slope_cap` in relief.toml), crag by real slope, plants fade the bands, paused ground-cache
  settings removed, no-bump bench views, dry and green bench sites (`dry-*`, `green-*` views).
- Recipes reworked after the coordinator's review of the sheet; f64 means (262k f32 terms drifted by 1e-3).

Findings:

- Stripes on snowfields came from the bump normal (low sun flips whole stripes) and `steep`, not ground_detail; with the
  bump capped at slope 0.25 the 38 km and hover pictures show the real mountain forms (compare `bumpcap-*` with
  `snow-after-*` and the `-no-bump` pictures).
- Saw-toothed shadow edges and the thin crease (owner's picture, same site and camera as `green-eye`): both are still
  there with the bump off (`green-eye-no-bump`) and at tile_px 6, 12 and 24 (`crease-px6/24-green-eye`), so neither is
  the fragment bump, nor tile edges, nor triangle size. The crease is straight and long: a boundary in the data the
  vertex stage gathers (adaptive leaf or cell edge, or a cube face edge), not fixed. Next step to pin it: colour the
  pixels by leaf id and by cube face. The saw teeth sit on the terminator of `n0` (interpolated vertex normal): a
  smoother normal needs a per-pixel gradient from the cells, a larger change.
- Textures on: visible gain at the dry site (gravel and sand where there was a smear) and the green site (soft, plants
  fade the bands); no visible gain at the snow sites, because the sim's rock walls and snow carry nearly no
  slope in the bands (eye: the face is a plain grey wall). Frame cost: no measurable change at 4K (land-eye opaque
  22.6 on, 23.4 off; hover 16.0 / 15.2, one run each, noise about 1 ms).

## Decisions for review (update)

- Ground textures stay off by default until the owner has seen them. Reverse: `ground_textures = true`.
- `bump_slope_cap = 0.25` (about 14 degrees) in relief.toml; raise it for a rougher low-sun look.
- Snow rule thresholds (-2 / -8 C, 0.62 height, 25-42 degrees) are literals in globe.wgsl; they belong in a TOML once
  climate-based snow is the sim's (plan step "Extend up").
- Removed the paused ground-cache settings (`ground_cache*`); the design is replaced by `docs/ground-textures-plan.md`.
- Not done: same-ground paused vs running comparison, fragments per pixel, `PLANETSIM_DEMO=ground` not reaching the
  ground (item 4), step 1's two-site two-sun-angle picture matrix and slow-pan shimmer check.

## Round 3 (after the merge of af62acf)

Commits: ea40af4 (fbm_looks, mottle and cover patches removed at every distance), 3128018 (PLANETSIM_DEBUG_ID),
9434f9f (soft rock shares and km-radius blend of the drawn bedrock colour), f7e4af6 (sea ice from temperature),
then the snow knobs commit.

- Colour match: textures on vs off, mean colour in four screen bands from far (untextured) to near (textured), 4K:
  dry-hover agrees to within 0.5/255 in every band; green-hover to within 2.7/255 at the far band and within 1 at the
  rest. So the colour no longer jumps where textures begin.
- Crease and saw-toothed shadows (green-eye coloured by id, `dbg-leaf/tile/face-green-eye`): the foreground is ONE leaf
  (uniform colour), so it is not leaf or cell data; the tile colouring shows a long straight vertical tile boundary
  exactly where the crease is. Cause: a tile edge (the two tiles' shading disagrees along their shared edge). Not fixed
  (a fix needs the vertex normals of both tiles to come from one gradient at the edge), open.
- Rock colour blend: `ground_cells_blended` (sim, drawn colour only; sim state, fertility, climate and `describe` keep
  one rock). Knobs `bedrock_blend_km = 300`, `bedrock_softness = 0.1` in relief.toml. Cost: +1.7 ms per world frame on
  the sim thread at level 6 (0.9 -> 2.6 ms, fast profile), none on the GPU. Pictures: `blend-before/after-*`. Teal
  spots in the owner's picture are lakes (render/colors.rs tints the whole cell), not rock.
- Sea ice: `SEA_ICE_RGB` and `SEA_ICE_TEMP_C` injected into the shader. KNOWN GAP: the threshold is
  `Params::default().climate.ice_temp_c`; a changed knob in a running world does not move the drawn ice (the map and
  `ice_covered` follow it). Fix: pass the live value through a uniform; no free slot looked at yet.
- Snow thresholds are now `snow_*` in relief.toml.

Not done (open): rock colours part 2 (patchy edges), the bands (design reported, stages 1-3 approved by the
coordinator), dotted lines on green ground (item 2), rock contrast at eye (item 4), the bump variant (cover-scaled,
no long waves) and the speckle cause, the 1500 km bump on/off comparison reading.

## Decisions for review (round 3)

- Blend radius 300 km and softness 0.1: chosen from the 350 km and 1500 km pictures; reverse in relief.toml
  (`bedrock_blend_km = 0` and `bedrock_softness = 0` give today's single rock).
- Sea ice edge is 2 degrees wide and its threshold is the default knob value (see known gap).

## Open list, to start cold from (round 3 hand-over)

1. Crease and saw-toothed shadows: tile edge. In `dbg-tile-green-eye.png` a long straight tile boundary runs through the
   foreground exactly where the crease is; `dbg-leaf-green-eye.png` shows the whole foreground is one leaf, so it is not
   cell data. The normal is made in `app/assets/shaders/globe_vertex.wesl` around line 603 (`out.world_normal =
   normalize(up - k_n * along)`, the radial normal tilted by the height gradient at the tile's relief scale). Suggested
   fix: take the gradient across a tile edge from one shared sample (the height gradient computed with central
   differences that reach into the neighbour tile's heights, or from the same global function of position, not the
   tile's own vertex grid), so both tiles agree on the edge. Reproduce: `PLANETSIM_DEBUG_ID=tile`, bench view `green-eye`.
2. Dotted/beaded lines on green ground with textures on (`tex1-green-eye`): not looked at. Suspects: the rock-joint band
   read on the wall plane, or the switch between the gravity and wall planes (`wall_t`).
3. Rock contrast at eye level with textures on (land-eye shows a plain grey wall): not done; raise joint and stain
   brightness contrast in the rock recipes (`rock_hand`, `rock_room` in `groundtex.rs`), keeping the owner's bar: only
   recognisable features with real sizes, plain ground between, no speckle.
4. Bump variant behind a switch: strength scaled by plant cover and no bump with wavelength over a few hundred metres;
   pictures off / today / variant at 1500 km, 38 km, green-hover, dry-hover, land-hover. Not done. The no-bump views
   exist (`land-1500km-no-bump`, `dry-hover-no-bump`, `green-hover-no-bump`, `land-hover-no-bump`, `land-38km-no-bump`);
   the `blend-before-*` pictures include off and today.
5. Sand speckle along the dark edges (green-hover-like picture): cause not found. Suspects: finest bump octaves, the
   noise texture's texel precision, the slope cap's knee.
6. Live ice knob: `sea_ice_wgsl()` (shader_defs.rs) uses `Params::default().climate.ice_temp_c`.
7. Rock colours part 2 (patchy edges inside the soft zone): approved at one extra cell word (second rock colour plus
   share); design with the bands' words together.
8. Bands (Painted Desert): approved in three stages with the coordinator's design changes (key the strip by the material
   sequence from the basement up; datum = height above basement; 16-bit height; fade to blended colour where
   neighbouring strips differ); stage 1 is a sim example of sequence counts, neighbour agreement and how often drawn
   relief crosses a boundary.
9. `PLANETSIM_DEMO=ground` was not rerun this round.
