# Ground textures: faster, and with a sense of scale

Status: design from an independent review, 2026-12-19 (code at `0207670`). It replaces [the ground cache plan](ground-cache-plan.md). Step 0 and step 1 are being built on branch `ground-hidden-tiles`; measurements that differ from the review are in "Measured since" at the end.

## 1. Summary

1. **Nearly all of today's material cost at eye height draws nothing you can see.** The finest pattern in
   `ground_detail` is 106 m across. I compared the existing ablation screenshots (lower 58 % of the frame):

   | part removed | ms saved, eye / hover | pixels that change by more than 8/255, eye / hover |
   |---|---|---|
   | mineral patterns | 10 / 8.4 | 0.0 % / 0.1 % (a uniform shift of about 3/255) |
   | colour noises | 0.6 / 1.9 | 0.0 % / 0.0 % |
   | steep-face second read | 6 / 7.5 | 0.0 % / 39 % |
   | bump noise | 1.2 / 3.1 | 0.0 % (the pictures are identical) / 89 % |

2. **The scale problem has one main cause.** At 100 m and at 38 km the picture is drawn almost entirely by one
   octave sum, the bump (`fbm_recipe_split`). It always fills the sizes between about 3 pixels and 4 vertex
   spacings (about 48 pixels). So the pattern has a size in *pixels*, not in metres.
3. **Recommendation.** Replace per-pixel noise with baked textures whose tiles have fixed sizes in metres
   (2 m, 32 m, 512 m, 8 km). Each size shows different things: grains, then joints, then ledges, then gullies.
   Bake the slow, cell-driven part once per ground tile on a small 65x65 grid. This is what `band0-spec.md` §4.5
   already decided ("at most 8 texture reads, no noise"). Then shade each pixel once.
4. **The prototype should change.** A cache of pixel-sized pages would store a blurred surface, because there
   is nothing finer than about 1.2 m to store. It also leaves the 4x MSAA and small-triangle cost in place.
5. **16.7 ms at eye height looks reachable, but not with the cache alone.**

## 2. Corrections to the brief

| Brief | Code |
|---|---|
| (not mentioned) | The camera uses **4x MSAA** (`globe.rs`, `Msaa::Sample4`). A pixel crossed by several triangles is shaded once per triangle. No worklog prices this. |
| Granite blocks and pits | Feldspar is only a speckle with a 1.2 km lattice ("joints are too fine to draw"). The pits belong to carbonate, in 1 km cells. |
| The steep-face read is at the displaced point | It is at `up * (1 + code_m * relief)`, where `code_m` is the *cells'* smooth height. It ignores sub-cell relief, so two pixels on one vertical line of a small cliff still read the same point. The vertical streaks are still visible in the hover picture. |
| Blend by slope 0.62–0.72 | Correct, but above 0.72 the first read is computed and then multiplied by zero. An earlier test of skipping it found no gain, but that was with the old wide blend and at 38 km. |
| Keyframes arrive every 100 ms | *Frames* do. A *keyframe* is the first frame past each burst period (1 Myr). The blend weights change on every display frame, so while the sim runs the blended cell values change continuously, but slowly. |
| Bands fade octaves below a pixel | True. But `close_up()` also raises contrast by pixel footprint, so the look does depend on the camera there. |
| Cost removed piece by piece leaves 8–12 ms | See §3.3. |

## 3. What the fragment shader spends

### 3.1 Counts per shaded fragment (read; arithmetic is hand-counted, about ±30 %)

Assumed cell: quartz, feldspar, clay and mafic each above 5 %, some iron, coarse grain, no plants.

| Part | Texture reads | Arithmetic | Notes |
|---|---|---|---|
| `ground_detail`, one call | 11 (3D, RGBA16F) | ~300 | provinces 2, quartz 2, feldspar 1, clay 1, mafic 3, iron 1, grain 1 |
| its `crests` (dunes) | 0 | ~1,300 + ~110 sin/cos/pow/sqrt **per call, 2 calls** | 16 wave trains in a loop. Runs if quartz > 5 %, wind > ~0.5 m/s and the ground is not saturated. Wavelengths 16 km and 1.6 km |
| its `worley8` | 0 | ~400 each, up to 3 | dry flat clay, carbonate, dry flat salt |
| `fbm_looks` | up to 16 | ~1,300 | all 16 octaves run while the pixel is under ~0.5 m. Uses x (snow line) and y (mottle); z is paid for and unused |
| `fbm_recipe_split` at eye | 0 | ~900 | all 16 octaves are already in the vertices. The loop still multiplies a 3x3 matrix per octave |
| `fbm_recipe_split` at hover | 1–4 | ~1,100 | |
| coast | 0 | up to ~4,500 | only where the cells' height is under about 720 m plus the noise amplitude. The warp is 12 hashed noises whose smallest wavelength is ~54 km |
| light, sky, BRDF | 2 | ~500 | always |
| haze | 1 | ~800 | always 6 steps, even for a pixel 2 m away |
| effects, setup | 0 | ~250 | 8 impact slots tested per pixel |
| interpolated inputs | – | 51 floats, 15 locations | always |

Totals for one fragment: **steep face about 57 reads** (2 x 27 + 3); **gentle ground about 30**. Arithmetic is
roughly 6,000–12,000 operations on a steep face, depending on whether `crests` runs.

### 3.2 What is really skipped

- Real branches: each mineral below 5 %, the coast test, plants, glow, fire and lights.
- Not skipped: `crests` at any zoom where its waves are many screens wide; fine bands that are fully "on" but
  far larger than the screen; haze at 2 m; the first read on full walls.
- **Likely largest single item inside `ground_detail`: `crests`.** `fbm_looks` makes more reads than
  `ground_detail` yet costs at most 2 ms, so reads are not the bottleneck. This is inference; a bench switch settles it.
- Divergence: mineral branches follow cells over a kilometre wide, so it is small. The wall blend and the coast
  early stop diverge more. Register pressure is a real risk (51 inputs live across long loops), but I could not measure it.
- Bevy compiles shaders with `ShaderRuntimeChecks::unchecked()`, so there is no hidden loop or bounds check cost.

### 3.3 The missing 8–12 ms: every term is multiplied

At eye height 22 % of 5.31 M triangles are visible. That is about 1.2 M for 8.3 M pixels, or **7 pixels each**.
The GPU shades in 2x2 blocks, and MSAA widens each triangle's reach. For a triangle of area A and extents wx, wy,
the blocks touched are about `A/4 + k(wx+wy)/4 + k²/4`, with k ≈ 1 without MSAA and ≈ 1.75 with 4x.

| triangle | shaded fragments per pixel, no MSAA | with 4x MSAA |
|---|---|---|
| 7 px, compact (12 px tiles) | 2.2 | 3.3 |
| 7 px, sliver 12 x 1.2 | 3.0 | 4.6 |
| 20 px, compact (24 px tiles) | 1.7 | 2.2 |

Check: the model predicts that going from 12 to 24 px cuts shading to 0.67. Measured: 28 → 16.4 ms (0.59) at eye.
So one full shading per pixel would cost about **8–13 ms** at eye, not 28. The always-on part (inputs, light, haze,
setup) costs perhaps 2.5–3.5 ms once, so about 8–11 ms when multiplied. That is the unexplained remainder.

## 4. Why the textures give no sense of scale

### 4.1 Real sizes of today's patterns (read)

Wavelength = 6371 km / (frequency x 0.733) for texture noise, 6371 km / frequency for the others.

| Pattern | Kind | Real size |
|---|---|---|
| provinces | fixed | 395 km and 51 km |
| iron bands | fixed | 720 km |
| basalt warp, lobes | fixed | 97 km; 58 km and 7 km |
| clay swells | fixed | 43 km |
| sand grain; "dunes" | fixed | 14.5 and 1.45 km; 16 and 1.6 km |
| salt and limestone base | fixed | 12 km; 22 km |
| feldspar speckle | fixed | 1.2 km |
| karst pits | fixed | 1.06 km cells |
| scree "clasts" | fixed | 290 m |
| mud cracks, salt polygons | fixed | **106 m cells** (real ones are 0.1–2 m, and 1–3 m) |
| `fbm_looks` (snow line, mottle) | **octave sum** | 98 km down to 2.4 m |
| bump `fbm_recipe_split` | **octave sum** | 145 km down to 3.5 m, equal slope in every octave |
| relief in the vertices | octave sum | 8 km down to 0.5 m, but faded below 4–8 vertex spacings. Finest spacing is ~0.3 m, so nothing below 1.2–2.4 m |

So the patterns with a fixed size are all 100 m or larger, and some have the wrong size by 100 to 1000 times.
Everything smaller is an octave sum.

### 4.2 Which of them you see

| View | Pixel on the ground | What is active | Result |
|---|---|---|---|
| 1.7 m | 1–50 mm | Every `ground_detail` band is on, but the smallest is 106 m: one tint over the screen. Bump contributes exactly zero. Relief stops at ~1.2 m. | Between 1 mm and 1.2 m there is **nothing**. Contrast in blocks of 2 to 16 px is 0.05–0.13 grey levels of 255. The face is also in shade, so even normals would barely show. |
| 100 m | 0.05–1 m | The same tint. Bump draws its last 1–4 octaves. | Bump is the picture |
| 38 km | 20–50 m | All bands on, polygons near their fade-out. Bump draws its 4–5 octaves between 3 and 48 px. | Bump is the picture again |

The bump tilts the normal. That sets `steep`, and `steep` switches between white snow and dark crag through
smoothsteps. A threshold on an octave sum gives the same blotches at any zoom.

**Measured:** the strongest contrast sits in blocks of 8 px at 100 m and 4 px at 38 km, with nearly equal strength
(14.5 and 16.5 grey levels). On the ground that is metres against a few hundred metres. A surface with real features
would keep its peak at fixed *metres*.

## 5. The scheme

Three parts. Each works without the next.

### 5.1 Part A: textures with a fixed size in metres

Four size bands, 16 times apart. Each is one layer per surface in a 2D texture array.

| Band | Tile | Texel (1024²) | 1 texel = 1 px at | Holds features of |
|---|---|---|---|---|
| **hand** | 2 m | 2 mm | 4 m | 4 mm – 0.3 m |
| **room** | 32 m | 3 cm | 60 m | 0.1 – 5 m |
| **field** | 512 m | 0.5 m | 1 km | 2 – 80 m |
| **slope** | 8,192 m | 8 m | 16 km | 30 m – 1.5 km |

(One pixel is about 0.5 mm per metre of distance at 4K with the 1.0 rad close-up view.)
Above 1.5 km the relief, the cells and the provinces take over.

**Format.** One RGBA8 texel: R, G = surface slope along u and v (true slope, since the size is real); B = height;
A = brightness factor, average exactly 1. One read gives colour change, normal, hollow darkening and blend height.
Full mips, anisotropic filtering 4x.
**Memory:** 8 surfaces x 4 bands x 1024² x 4 B x 1.33 = 179 MB. BC7 would make it 45 MB (later; needs a check of slope error).

**Colour stays with the simulation.** The texture only multiplies the cell colour, so far views keep the albedo
the climate uses.

**Coordinates.**
- Level ground: cube-face (u, v) in metres. Steep ground: (u, height) or (v, height). These follow gravity, so
  stains run down and joints hang the right way. Beds are *not* in these textures: a projected texture on a gravity
  plane always comes out level, and real beds are tilted (see step 2).
- Computed from `tile_m_int` / `tile_m_frac`-style exact offsets: the CPU sends the tile's origin modulo 8,192 m.
  `sphere_up` cannot be used: its last bit is about 0.4 m.
- The cube projection varies size by up to about ±17 % and shears near the 8 cube corners. Accepted.
- Height for the side planes is a fixed, band-limited height `h_tex` (relief of 8 m and longer), not the drawn height.
  Otherwise the texture slides while a tile morphs, which the owner has already rejected.
- Projection choice: the two best-aligned planes ([biplanar](https://iquilezles.org/articles/biplanar/): two reads
  instead of three, gradients taken before choosing). Sharpened, so most pixels need only one.
  This replaces the second full read and fixes the streaks that remain today.

**Repetition.** The next band up covers 16 tiles in each direction and changes both brightness and which surface
wins, so it hides most of the repeat. If a repeat still shows, use
[hex tiling](https://jcgt.org/published/0011/03/05/) on that one layer. It costs up to three reads, so it is not the default.

### 5.2 What each surface shows at each distance

Sizes marked * come from `materials.toml` / `patterns.toml`. [Ripple](https://arxiv.org/pdf/2505.00154),
[mud-crack](https://link.springer.com/referenceworkentry/10.1007/978-1-4614-9213-9_111-1) and
[joint](https://cambridge.org/core/journals/geological-magazine/article/fracture-spacing-and-its-relation-to-bed-thickness/2425575CEE23417AFA039EDCEEFA91A3)
ranges were checked against sources. The rest is general field knowledge and should be tuned from photographs.

| Surface | hand, seen at 1–10 m | room, at 10–150 m | field, at 150 m – 3 km | slope, at 3–40 km |
|---|---|---|---|---|
| **Granite, gneiss** | crystals 3–10 mm; lichen discs 2–15 cm with crisp rims; hairline cracks | two joint sets about 2 m* apart, 1–5 cm dark gaps; stains 0.1–0.5 m wide running 2–10 m down; stepped slab edges | joint-bounded blocks and benches 5–20 m; soil and plants in hollows; long fractures 20–60 m apart | gullies and debris chutes 100–500 m apart, running downhill |
| **Bedded rock** (sandstone, limestone, shale) | sand grain, thin laminae 2–20 mm; flutes 2 cm* on limestone | beds 0.1–1 m; joints at right angles, spaced 0.3–2.5 m*, roughly with bed thickness | groups of beds 5–30 m as pale and dark bands, hard ones standing out | level banding with the true dip; scarps |
| **Basalt** | bubbles 1–10 mm; ropes 6 cm* | cooling polygons 0.35 m*, columns 0.3–1 m | flow lobes 10–50 m; flow fronts | flow units 3–20 m thick as steps |
| **Sand** | ripples 5–15 cm, crests across the wind, forked; grain only as tone | ripple fields fading to a mean; coarse ripples 0.5–3 m | dunes 30–150 m apart, one steep side | dune trains 0.3–1.5 km, star or linear by wind |
| **Soil** | crumbs 2–20 mm, small stones; mud cracks 0.1–0.5 m where dry | rills 0.1–0.5 m wide, 1–5 m apart, downhill; tufts as dabs | patches 10–50 m, moist hollows darker | branching drainage, 100–600 m apart |
| **Gravel, till** | pebbles 4–64 mm, *several sizes mixed*, rounded for rivers, angular for scree | cobbles and drawn blocks 0.1–1 m; frost-sorted rings 1–3 m | frost polygons 5–30 m; bars, stripes down the slope | fans and aprons below cliffs |
| **Snow, ice** | wind crust 1–5 cm; blue ice with bubbles | wind ridges 0.5–3 m along the wind; melt cups 0.3–0.8 m | drifts behind bumps 10–60 m; crevasses 20–80 m apart | snow lying in gullies and on the lee side |
| **Salt** | crystals 2–5 mm | polygons 1–3 m, raised rims 5–20 cm | brine stains, old shorelines | pans and concentric rings |

Two rules make this read as size:
- **Show something familiar.** Pebbles, ripples, lichen and joints have a size people know. Blotches don't.
- **Put contrast in brightness and hollows, not only in normals.** The eye-height face is in shade.

### 5.3 How bands differ, not only in frequency

| Band | Shapes | Direction | Edges |
|---|---|---|---|
| hand | separate closed shapes: grains, discs, stones | none, or across the wind | sharp, small |
| room | straight lines and nets: joints, beds, cracks | rock's own axes; gravity on walls | thin dark gaps |
| field | patches and steps that fill ground | along contour or fall line | one sharp side, one soft |
| slope | branching lines that join downhill | fall line only | V-shaped, linked |
| relief, cells | ranges, plateaus, plates | from tectonics | |

**What the smooth noise is reduced to:**
- The bump octave sum goes away wherever the textures cover it. The relief in the vertices stays.
- The thresholded octave sum for the snow line goes. Snow is decided by height, the true slope of the relief, and the
  *height channel* of the room and field textures, so it fills hollows and joints of a known size.
- One or two single-octave reads remain, at fixed sizes (about 100 m and 1 km), only to vary which surface wins, joint
  spacing (±30 %) and lichen cover.
- `close_up()` goes: contrast must not depend on the camera.

### 5.4 Handing over while zooming

1. The ground's appearance is *defined* as the product of all bands, at fixed places.
2. A band disappears only because its mips average it to 1. Nothing else fades it, so no shape changes or moves.
   It is an ordinary texture going out of focus.
3. Each band's average is exactly neutral, so its going leaves no colour shift. A test checks the top mip is 1.0.
4. The spread of slopes lost in the mips goes into roughness, as the current Toksvig term does.
5. Coarse bands are always present. Close up, where they are smooth over many pixels, the tile bake carries them (§5.5),
   so a pixel reads at most two bands.
6. Where a coarse band draws the same thing (a joint group in "field"), it is made from the same layout as the fine one,
   so lines stay lines. The shared joint and bed directions do this without storing anything.

Relief exaggeration is 3x. Beds on walls are measured in *drawn* metres, so they look their stated size. Decision for the owner.

### 5.5 Part B: a small bake per ground tile

A compute pass fills a slot for each selected tile, in the same frame and before drawing. There is no feedback, no
missing page and no ancestor fallback, because each tile has one fixed-size slot.

| Data | Grid | Format | Size for 3,072 tiles |
|---|---|---|---|
| height and normal, at both ends of the morph | 33 x 33 | f32 + packed normal | 2 x 8 B x 2 times = 107 MB |
| weights of the tile's 4 surfaces | 65 x 65 + border | RGBA8 | 55 MB x 2 times |
| colour tint, snow; with cover and wetness packed | 65 x 65 + border | RGBA8 | 55 MB x 2 times |

Total about **330 MB**, plus 179 MB of textures: ~0.5 GB, against 768 MB for the cache.

- **It holds** the cell gather, the provinces and other patterns over 100 m, the field and slope bands when magnified,
  snow potential, the coast warp, and `h_tex`.
- **Surfaces.** Each tile lists up to 4 surface ids; weights are blended by height with the textures' B channel, so sand
  fills joints and edges stay crisp. If a tile needs more than 4, the weakest drops out, which can leave a faint step at a
  tile edge. Count how often before choosing 4 or 6.
- **LOD.** The vertex shader mixes the two stored ends by the morph. A child's far end is computed exactly like the
  parent's near end, so edges still meet.
- **Changing cells ("2 times").** Every tile stores two moments, T0 and T1, about 250 ms apart, and the shader blends
  them. While that happens the next moment is baked, a fifteenth of the tiles per frame. All tiles use the *same* moments, so
  edges agree, and the blend never jumps. The smoother already plays a full burst period behind, so the next moment
  is known. Paused: no baking at all.
- **Cost (estimate):** height is about 14 octaves of hashed noise, ~6,000 operations a vertex, two ends: 13 M a tile,
  about 2 µs; materials about 1 µs. All 2,600 tiles: ~8 ms, so **~0.5 ms a frame** while running, and a one-off 8 ms on a
  teleport (cap it and keep the old view a few frames). Uncertain by a factor of 3.

### 5.6 Part C: shade each pixel once

Draw the tiles into a thin buffer (tile slot, position in the tile, depth), then run one full-screen pass that reads the
tile bake and the textures ([Burns and Hunt 2013](https://jcgt.org/published/0002/02/04/)). Part B makes this simple: the
position in the tile is enough to fetch everything, so no triangle ids are needed.

- Format: `Rgba16Uint` (slot, u, v, spare). In wgpu 30 it supports 4x MSAA; `Rg32Uint` does not.
- Gradients come from distance, normal and neighbouring pixels of the same tile, not from slivers.
- Edges: shade one sample; shade more only where the 4 samples hold different surfaces at different depths, or use SMAA.
- Sea, rivers, aurora and effects stay forward, drawn after. Sea tiles could keep today's shader at first.

### 5.7 The pixel's work at the end

1 tile-bake position + 2 bake reads; 2 bands x ~1.6 surfaces x ~1.2 planes = ~4 texture reads (cap 8); sky 2–3; light;
haze from a small table instead of 6 steps. About 10 reads and 800 operations, against 57 reads and 6,000–12,000.

### 5.8 Where the other features go

| Feature | Place |
|---|---|
| Steep faces | side planes; `steep` from the relief's slope, not the bump |
| Snow | cells and height in the bake; final edge per pixel from texture height |
| Plants | cover in the bake; crown tile stays a texture read; patches move to the bake |
| Coast | warp and cell code in the bake; only the last fine octaves per pixel, only in the band |
| Wind ripples and dunes | laid along wind as `wave_plane` does: 16 directions, two blended, so they never shear |
| Constants | generators in Rust; sizes, contrast and surface bindings in `patterns.toml` and `materials.toml` (loaded and checked today, but not used for drawing). Band table generated into WGSL from one Rust table |

## 6. Which fields drive it

| Field | Status |
|---|---|
| mineral shares, regolith cover, wetness, grain (0–1), ridge, rockiness, age, erosion | on the GPU (words 9–12) |
| wind (mean), rain, temperature, plant cover, canopy | on the GPU (words 7–8) |
| slope | from the relief |
| top and lower rock, regolith depth, bedding dip, exposure age | **in the app, not on the GPU.** Two more words per cell |
| joint spacing per rock | in `materials.toml`, unused by drawing |
| layer thickness | in `strata.toml` and the sim columns, not passed per cell; take bed spacing per material first |
| bedding and joint direction (strike) | in the sim (`crates/sim/src/columns.rs`), not passed to the app |
| freeze–thaw, seasonal range | missing; approximate from temperature and height |
| ice flow direction, till source, last glaciated | planned in G2; gives scratches, till and erratics |
| real grain sizes | missing; one 0–1 number stands in |
| drainage inside a cell | missing; "slope" gullies follow the relief's fall line only, so they will not join into true rivers |

None of the missing fields blocks the first step.

**Later complement (not the answer):** instanced pebbles near the feet, boulders and erratics of 0.5–5 m, talus. The
room textures leave the largest stones sparse so meshes can replace them.

## 7. Alternatives

Opaque pass in ms, eye / hover. Today 34 / 24; frame adds ~2. All are estimates unless marked. Basis: flat 7.9 / 3.5
measured, always-on shading 8–11 / 5–8 with MSAA and slivers, reads 3–5 / 2–3 multiplied.

| Option | Eye / hover | Memory | Look | Sim running | Effort | Verdict |
|---|---|---|---|---|---|---|
| 1. Drop invisible work (fine patterns and looks) | 22 / 15 (no-ground measured 22.7 / 15.9) | 0 | unchanged | same | small | do, inside step 1 |
| 2. Page cache as prototyped | 17–21 / 10–14 | 768 MB | same blur; softer cliffs | repaints constantly | large | no |
| 2b. Cache of material weights, not colour | 18–22 / 11–14 | 300–768 MB | same | better | large | becomes part B, at 65² |
| 2c. Clipmap round the camera | as 2 | ~200 MB | poor on cliffs (seen from above) | full repaint | medium | no |
| 3. Textures only, today's pass (A) | 20–24 / 13–16 | 0.2 GB | **real sizes** | fine | medium | **step 1** |
| 4. A + tile bake (B) | 15–20 / 10–13 | 0.5 GB | same as 3 | ~0.5 ms | medium–large | yes |
| 5. A + B, MSAA off, SMAA | 12–16 / 8–11 | 0.4 GB | edges slightly rougher | same | small extra | likely enough |
| 6. A + B + shade once (C) | **8–12 / 6–9** | 0.6 GB | same as 3 | same | large | if 5 misses |
| 7. Shade once, today's shader | 14–20 / 9–12 | 0.1 GB | unchanged | same | large | no, not alone |
| 8. Depth prepass | 31–37 / 23–26 | 0 | same | same | small | no: repeats the vertex stage; tiles are already sorted |
| 9. Variable-rate shading | – | – | – | – | – | no support found in wgpu 30 source |
| 10. 24 px tiles | 19 / 14.5 (measured) | 0 | coarser | same | none | no; but try 16 px after A |
| 11. DLSS at 2/3 size | 20–24 / 14–17 | 0.1 GB | softer, possible trails | fine | medium | fallback only |

**Engine support (checked in local source: Bevy 0.20.1, wgpu 30.0.2).** Compute into storage textures and buffers: yes.
Bevy's TAA needs MSAA off; SMAA, FXAA and DLSS modules are present (DLSS behind a feature). No sparse textures and no
shading-rate API found, so virtual texturing means a hand-made page table. The [0.20 notes](https://bevy.org/news/bevy-0-20/)
list neither virtual texturing nor a terrain system. Meshlets target fixed meshes, not this terrain.
Not checked: whether the tile material needs its own draw path to use the thin buffer, and motion vectors for it.

**Published practice.** [Far Cry 4](https://gdcvault.com/play/1021761/Adaptive-Virtual-Texture-Rendering-in) caches blended
terrain materials, but to hold real texel detail (about 10 texels per cm) from authored textures. Unreal users report the
same two worries as ours: [texel density](https://forums.unrealengine.com/t/virtual-texturing-feedback/126095/94) and
stretching on steep ground. I found no independent timing for visibility buffers on sliver terrain; one
[small test](https://app.cinevva.com/blog/2026-05-06-open-world-browser-part-21-visibility-buffer) went either way.

## 8. Speed against scale

They mostly agree: fixed-size textures are cheaper than the noise they replace. They conflict in three places.

| Conflict | Choice |
|---|---|
| Hover needs two bands with strong contrast plus anisotropic filtering: +1–2 ms over a plain surface | Pay it. Hover has room and is where scale fails worst |
| Larger triangles save the most, but relief of 1–5 m gives scale at eye height | Keep 12 px until C is measured |
| True depth in joints (parallax) costs 2–4 ms | Not now. Dark gaps and height blending first |

Frame at eye, end state (estimate): geometry 4–5, ground 3–5, edges 0.5–1, bake 0.5, rest 2 = **10–13.5 ms**.

## 9. Build order

Each step ships alone and has a setting to turn it off.

**Step 0. One bench session (small).** Add three switches and run eye and hover:
- `lit-plain`: no material at all (patterns, second read, looks, bump, coast noise) but full light and haze;
- MSAA off, for the full shader and `lit-plain`;
- no `crests`.

**Step 1. Real-size textures (the first visible change).**
- Bake 9 layers: bare rock, loose stony ground and snow, in hand, room and field. 50 MB.
  - Rock: crystals and lichen; joints at 2 m with stains; joint-bounded blocks at 5–20 m (no horizontal ledges: beds come in step 2).
  - Loose: mixed pebbles 4–64 mm; cobbles with rills; frost polygons and stripes.
  - Snow: wind crust; wind ridges 0.5–3 m; drifts 10–60 m.
- In `globe.wgsl`, where the pixel is under about 0.5 m: read these (two planes at most), and skip `ground_detail`,
  `fbm_looks`, the second read and the bump. Blend back to today's shader between 0.5 and 2 m (about 1–4 km away).
- Choose the surface from regolith, grain, wetness, relief slope and height. No sim change.
- Expected: 20–24 / 13–16 ms.
- **Checks:** (a) *picture test*: shots at 1.7 m, 100 m, 10 km and 200 km, at two sites, cropped to remove the horizon
  and shuffled; someone who has not seen them must sort them. For step 1 the 1.7 m and 100 m shots must be picked out;
  all four by step 5. (b) the contrast peak stays at the same *metres* between two heights. (c) no shimmer in a slow pan,
  no streaks on cliffs. (d) bench.
- **No:** if the two shots can't be told from the far ones, or the repeat shows at 100 m, stop and fix the textures
  before any engine work.

**Step 2. Exposed beds (owner, 2026-12-19: rock layers need dip; exposed stratigraphy on steep slopes gives scale).**
Beds are not a projected texture. They are a 1D pattern along the bed's normal (from dip and strike), so one read
serves any face and needs no triplanar: cliffs show lines, dip slopes show broad planes.
- **Two scales.** Formations (which rock) come from the sim's column layers, tens to hundreds of metres thick, placed by
  the sim's own height so they match the relief. Beds inside them (0.1–1 m, in groups of 5–30 m) take spacing per
  material from a TOML table, sized in *drawn* metres. Dip is defined in drawn space too, since 3x relief steepens it.
  Both are proposals for decision 2 below.
- **Look.** Hard beds stand out pale or dark with a shaded underside; weak ones recess; soil and scree sit on ledges.
  Only on bare steep rock and only for bedded materials; granite keeps joints.
- **Data.** The app already receives `top_material`, `sub_material` and `bedding_dip_deg` on the CPU (`runner.rs`,
  `prep.rs`); strike is not sent. Never interpolate strike as an angle: send or blend the bed normal. A varying normal
  times position stretches beds, so use a few fixed directions with two blended, as `wave_plane` does.
- **Known sim flaw (separate change, own branch):** strike is random per ~900 km province (`strata.rs`
  `generate_particle`) and orogeny raises dip (`columns.rs`, up to ~60 degrees) without turning strike. It should turn
  to run along the mountain belt.
- **Check:** pictures of one tilted and one near-level site at 1.7 m, 100 m and 10 km; bands keep their size in metres,
  don't swim with zoom or tile morph, don't break at cell edges.

**Step 3. Extend up.** Slope band and field band to 40 km; remove the bump sum, `close_up` and the noise snow line everywhere.
Full picture test.

**Step 4. Tile bake (part B).** First vertices, then materials, then the two-moment blend. Check paused, running and flying
down: no pulse, p99.

**Step 5. Surfaces from the rock record.** Two new cell words (rock ids, dip, strike, exposure age); all 8 surfaces; beds with
dip; joint spacing from `materials.toml`.

**Step 6. MSAA off with SMAA, then part C only if eye is still over ~14 ms opaque.**

**Later:** pebble and boulder meshes; scratches and erratics once G2 lands.

## 10. Verdict on the prototype

**Change it.** Stop work on pixel-density pages, GPU feedback and the page table. Keep whatever exists of the tile pool,
the compute paint pass and the "same function, same point" rule: they become part B at 65x65.

**The measurement that decides it:** `land-eye` with `lit-plain` at 4x MSAA. It is the best the cache can reach, since
the cache still lights, hazes and multi-shades every pixel.
- Over 14 ms: the cache alone cannot meet the target. I expect 16–20. (About 80 % sure.)
- Under 11 ms: the cache could hit the frame time, and part C is unnecessary. It would still give no scale.

**Is 16.7 ms reachable at eye height?** For the mean frame, likely (about 75 %) with A + B and one of MSAA off or C.
For the 99th percentile, about 55 %: today p99 is 12 ms above the mean and nobody has explained why. Without giving up MSAA
or building C, expect about 17–22 ms.

## 11. What would prove this wrong

| Finding | Then |
|---|---|
| MSAA off saves under 3 ms at eye | The multiplier model is wrong; skip 5 and C, look at input and register cost |
| `lit-plain` is under 11 ms | The cache was a sound speed fix; B matters less |
| Step 1 costs more than today at hover | Filtering dominates; drop to one band plus the bake |
| Step 1 looks tiled, or like "a texture pasted on" | Fixed-size tiles need hex tiling or more variants, at 1–2 ms |
| Viewers still can't sort the pictures after step 2 | Textures are not enough; landforms and meshes must come sooner |
| Over 4 surfaces are common within a near tile | Use 6 weights, or accept a palette per 150 m context tile |
| Baking all tiles takes over 25 ms | Split height from materials and re-bake height only when it changes |

Other cautions:
- The ablation timings are single runs with 2–4 ms of noise.
- The picture comparisons cover one site and one light: the eye-height face is in shade. A sunlit face might show the mineral
  patterns slightly more. Their sizes would still be 100 m and up.
- The four screenshots I used for "eye" and "hover" ablations are from the same code state as their references as far as the
  file names show (`c1-*`, `d1-*`).

## 12. Decisions for the owner

1. MSAA off with a post-process edge filter: acceptable if edges look alike side by side?
2. **Decided for now (owner, 2026-12-19):** thin beds and joints on walls are sized in drawn metres; thick formations stretch with the relief. Provisional: the relief scale will be tuned as terrain improves, so wall texture coordinates and dip read the live relief setting (`g.relief.x`), never a literal 3.
3. `patterns.toml` becomes the live source of texture sizes, so the sizes in §5.2 are yours to tune.

## 13. Measured since (2026-12-19, branch `ground-hidden-tiles`)

Opaque pass, ms, 4K, fast profile, paused (msaa4 two runs, msaa off three):

| view, cut | MSAA 4x | MSAA off |
|---|---|---|
| eye, normal | 34.2 | 33.5 |
| eye, lit-plain (no material, full light and haze) | 14.7 | 14.6 |
| eye, flat (vertex and raster only) | 8.0 | 8.1 |
| eye, no `crests` | 28.5 | 27.8 |
| hover, normal | 24.7 | 21.5 |
| hover, lit-plain | 8.5 | 7.9 |
| hover, flat | 3.6 | 3.8 |
| hover, no `crests` | 19.8 | 17.3 |

- **The multiplier model is wrong at eye height**: MSAA off saves 0.7 ms at eye (the review's limit was 3 ms) and 3.2 ms
  at hover. The missing 8–12 ms is not MSAA.
- **A material cache could not reach 16.7 ms at eye**: with all material removed and full light and haze the pass is
  14.7 ms.
- **`crests` is the largest single item**: 5.7 ms at eye, 4.9 ms at hover.
- **Dunes, cracks, salt polygons, karst pits, lava lobes, provinces, iron bands, clasts and the second read of
  `ground_detail` are removed** (owner, 2026-12-19: a relic of the patch era). They return only as features with real
  sizes (dunes 50–500 m, largest 1–3 km; mud cracks 0.1–0.5 m; salt polygons 1–10 m), placed by loose cover and
  climate, not by the minerals of the rock.
