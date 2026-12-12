# Plan: a globe surface textured by what the ground is made of

> **Now (2026-12-05):** Done for phases 1–4, all in master (phase 4 a283e95). Phase 5 (tuning) and "Later" are open. See the [roadmap](../roadmap.md) for order and open decisions.

Status (2026-12-03): phase 1 (gradient noise) merged into `interact`.
Phase 2 (composition per cell) merged: `sim::ground`, the 13-word cell
record, the Terrain colour from composition. Phase 3 (material layers)
built on branch `surface3`: `ground_detail` and `fbm_recipe` in
`globe.wgsl`, `worley` in `noise.wgsl`. Not in it yet:
- roughness per material waits for the BRDF (phase 4);
- the materials change colour only, not the normal; the bump comes from
  the recipe (word D);
- GPU cost unmeasured.

Phase 4 (lighting) started on branch `surface4`: `brdf.wgsl`, shared code
prepended to the globe shader like `noise.wgsl`. It brings:
- GGX, Smith and Schlick specular;
- Burley diffuse on land;
- the opposition surge on dry regolith;
- hemisphere ambient plus a little daytime skylight, shaded by cavity;
- a Toksvig term for unresolved bumps;
- per-material roughness, never below 0.5;
- faint glints hashed per ~100 m cell, on snow and on schist;
- GGX water glint.

Not yet: the patch shader on the same module (planetsim-24's, and the
overlay may replace it).

Owner decisions (2026-12-03):
- **Q1, noise flavour:** don't choose up front. Evaluate the candidates
  side by side first (`cargo ex noise_eval`; results in "Noise
  evaluation" below, recommending Perlin with per-octave rotation).
- **Q2, opposition surge:** in.
- **Q3, glints:** keep the faint hashed sparkle on snow and mica schist.
- **Q4, bedding and strike:** fake strike from plate motion now, labelled
  as a proxy.
- **Q5, phase 1 before the branch question:** not answered yet.

The owner's complaint: the default globe texture looks poor. This plan
replaces it with gradient (Perlin-style) noise at several scales. The
noise is blended by each cell's composition and lit with a physically
based (PBR) model.

It builds on and must stay consistent with:
- `docs/deprecated/rock-to-ground.md`: the `Composition` record in `rocks.toml`, §4a
  (rocks drive PBR) and phase 6 (the globe);
- `docs/deprecated/fractal-lod-and-landforms.md`: footprint-banded detail, and the
  GPU shader with a Rust twin;
- `docs/deprecated/procedural-vegetation.md`: plants own the vegetated ground's look;
  this plan covers what is under and between them.

## Noise evaluation (2026-12-03)

`crates/sim/examples/noise_eval.rs` (`cargo ex noise_eval`) renders six
candidates side by side. Each one mirrors what the WGSL would do, in f32,
on the shader's own `pcg3` hash, with analytic gradients. Each is
calibrated to Perlin's feature size and spread, so the sheet compares
texture rather than scale.

Output is in `out/noise_eval/`: `sheet.png` plus one PNG per panel. The
sheet's rows are the candidates below, top to bottom. Its columns are fBm,
ridged, eroded, and a low-sun hillshade of fBm and of ridged.

| Candidate | ns/eval* | ns/fBm8* | Kurtosis | Anisotropy | Gradient error | Look |
|---|---|---|---|---|---|---|
| value (today) | 48 | 399 | 2.35 | 1.015 | 2e-3 | **Grid artefacts:** horizontal and vertical streaks, boxy ridges, square steps in the shaded ridged panel |
| perlin (12 edge gradients) | 45 | 379 | 2.55 | 1.022 | 3e-3 | Organic; clean ridges |
| perlin + per-octave rotation | 45 | 386 | 2.55 | 1.022 | 3e-3 | As above; octaves no longer share axes, at no cost |
| perlin, sphere gradients + rotation | 207 | 1666 | 2.53 | 1.006 | 2e-3 | Marginally the most isotropic; 4.6× the cost (trig per corner) |
| simplex (r² = 0.5) | 82 | 659 | 2.67 | 1.021 | 9e-4 | Good, but ridged shows evenly spaced, cell-like blobs |
| simplex + rotation | 81 | 663 | 2.67 | 1.021 | 9e-4 | As above |

\* CPU, release, single-threaded. These are relative only: on the GPU,
simplex hashes 4 corners against Perlin's 8, so the ratio can flip. Phase 1
measures it in the app.

Notes from the run:
- **Classic simplex has seams.** Its usual kernel radius (r² = 0.6) reaches
  past the four corners it sums, so the noise is not smooth across the
  simplices. The first run measured this as a 33% gradient error. Use
  r² = 0.5 if simplex is chosen.
- **The flaw in today's noise is visible, not statistical.** Anisotropy of
  one octave is near 1 for every candidate. Value noise's problem is its
  axis-aligned structure in fBm and ridged sums: its features sit on the
  lattice, and every octave shares the same axes.

**Recommendation:** Perlin with 12 edge gradients and per-octave rotation.
It is as cheap as today's noise, removes the grid look and gives analytic
gradients. Keep simplex as a drop-in behind the same `gnoise` signature,
in case the GPU timing in phase 1 favours it. Skip sphere gradients.

### Terrain recipes: spectral shaping per kind of ground

The owner asked (2026-12-03) to shape frequency and amplitude per terrain
type: rolling vs ridged, flat vs rocky, young and jagged vs old and eroded.
The same example renders this (`out/noise_eval/terrain.html`). It uses one
noise (Perlin + rotation) and one seed. Only the per-octave weights
change, and they are set by a few continuous controls:

| Control | Effect | Low → high |
|---|---|---|
| relief | amplitude of the first octave | flat → tall |
| H (Hurst) | each octave 2.03^−H of the last | rough, jagged (0.35–0.8) → smooth (≥ 1) |
| low-pass cut-off | removes fine octaves | smooth plains |
| high-pass cut-off | removes broad octaves | flat at large scale, rough up close (stony flats, lava fields) |
| both | band-pass | hills of one characteristic size (rolling) |
| ridge, crest softness | 1 − 2·|n| with a rounded crest | rounded → knife-edge ridges |
| erosion | damps later octaves under steep ground | smooth valley floors between rough slopes |
| age κt | hillslope diffusion: octave × exp(−c·κt·f²); crests round by a fixed distance; relief lowers | fresh and jagged → worn |

Starting recipes:

| Recipe | Relief | H | Ridge | Erosion | Filters | Age |
|---|---|---|---|---|---|---|
| plains | 0.03 | 1.0 | 0 | 0 | low-pass 3 | 0 |
| stony flat | 0.04 | 0.35 | 0.6 | 0 | high-pass 8 | 0 |
| rolling hills | 0.32 | 1.0 | 0 | 0.3 | band 1.5–8 | 0 |
| young range | 0.22 | 0.8 | 1 | 0.15 | none | 0 |
| old range | 0.22 | 0.8 | 1 | 0.6 | none | 0.01 |

Units are arbitrary and shared, so slopes compare across recipes.

**They blend smoothly across a surface.** Every control is continuous and
only sets octave weights. The vertex shader can interpolate the controls
per cell, like colour and climate, and each pixel runs one noise
evaluation with its own weights. There is no cross-fade of two textures,
so no ghosting and no doubled cost. The low-pass cut-off blends as
1/cut-off, so "none" is an ordinary value. The blend strip in the example
(stony flat → plains → rolling → old → young) shows no seams.

**Where the controls come from on the globe** (§2 adds them to the cell
record):
- relief and steepness: the sim's elevation gradient;
- age: time since the last uplift, from `tectonic_m` history and the
  boundary type, and κ from the rock's `d` in `rocks.toml`, so limestone
  and shale age faster than granite;
- ridge: orogen setting;
- high-pass rockiness: bare rock fraction and grain;
- erosion: rain × slope.

This adds about one word per cell. Age as diffusion is the physics, not
just a look: it is the same low-pass the patch's hillslope model applies,
so globe and patch age alike.

## Why it looks poor today

From `app/assets/shaders/globe.wgsl` and `noise.wgsl`:

1. **Value noise.** `vnoise` interpolates random values on a lattice. Summed
   into fBm, it gives blobby, grid-aligned lumps with no sense of
   direction. Every texture on the globe (bumps, mottle, canopy, snow line,
   clouds) comes from it, so everything has the same "cotton wool" look.
2. **One recipe for all land.** Land detail is the same ridged fBm
   everywhere, scaled only by height and the coast's rock weight. A basalt
   province, a limestone plateau, a dune sea and a salt pan differ only in
   their vertex colour, which is one flat colour per sim cell
   (~tens of km) from `render::cell_colors` (`DESERT`/`LAND` height ramps
   mixed with plant colour).
3. **Multiplicative mottle on a flat colour.** `base *= 1 + 0.35 * mottle`
   brightens and darkens the cell colour. It does not change hue or
   material, so up close the ground reads as noisy paint, not as rock,
   sand or soil.
4. **Ad hoc lighting.** Lambert diffuse plus a wrap term. Land has no
   specular and no roughness, and gets no ambient from the sky. The water
   glint is a hand-tuned `pow`. Nothing ties the look to material
   properties, so a wet floodplain, dry sand and bare granite all respond to
   the sun the same way.
5. **Costly bumps.** The bump normal evaluates the full fBm three times
   (finite differences), about 3 × 10 octaves of 8-corner hashes per land
   pixel, before any colour work.

## The idea

Per cell, the sim exports **what the surface is made of** (the
`Composition` mineral fractions from `rocks.toml`, plus regolith cover and
wetness). It is interpolated across the globe like every other cell field.
In the shader, each component brings its own **texture signature**:
- a noise type, scale band and pattern;
- an albedo response;
- a roughness.

The shader blends the signatures by the composition and lights the result
with one PBR model, shared with the patch shader.

```
sim cell ─► Composition (quartz, feldspar, clay, carbonate, mafic, evaporite,
            fe, ox, corg) + regolith + wetness + grain
                     │  3 more words per cell, keyframe-blended as now
                     ▼
fragment ─► per-component layers: gradient / cellular noise in scale bands
            (continental … 100 m), faded by the pixel footprint
                     │  height-based blend, mean-preserving
                     ▼
            albedo · roughness · F0 · normal (from analytic noise gradients)
                     │
                     ▼
            GGX + Fresnel + diffuse for regolith, sky ambient, cavity
```

Two rules carry over from the existing plans and the owner's notes:
- **Detail never moves the average.** Each layer's noise is zero-mean
  around the material's colour, and the cell's mean albedo stays the sim's
  albedo (which rock-to-ground §4a also feeds into the climate). The far
  view therefore matches the near view, LOD changes don't pop, and the
  colour you see is the albedo the climate uses.
- **No shimmer, no pulses** (memory note on motion feel). Detail below the
  pixel turns into roughness (it is filtered), not aliasing. Material
  weights change only when the keyframes do, so the blend between keyframes
  stays smooth.

## Design

### 1. Noise library (`noise.wgsl` and a Rust twin)

Replace value noise as the default with:

- **`gnoise(p) -> vec4(value, gradient)`**: 3D gradient (Perlin) noise with
  quintic fade and analytic derivatives. It keeps the existing `pcg3` hash,
  so it stays deterministic and seedable through `g.params.w`. It returns
  the gradient for free, so bump normals need one evaluation instead of
  three.
- **`fbm_d(p, base, footprint, ridged, lacunarity, gain)`**: fBm that sums
  values and gradients. It keeps today's footprint fade (octaves fade out as
  they approach the pixel) and uses a per-octave rotation, so octaves don't
  line up on the lattice axes. The ridged variant also carries its gradient
  (sign × gradient).
- **Erosion-flavoured fBm** (the gradient-damped "Quilez erosion" trick):
  later octaves are suppressed where earlier ones are steep. This gives
  gullied slopes and smooth valley floors for the cost of the derivatives
  already computed. Used for orogen and bare-rock relief.
- **`worley(p) -> (F1, F2, cell id)`**: cellular noise for crack polygons
  (dry clay, salt), joint blocks (granite, basalt columns), karst pits
  (limestone) and scree clasts. 27-cell search at the near bands only.
- **Domain warp** helpers, used sparingly: flow lobes on basalt, swirls
  in sea blooms and clouds as now.
- **Anisotropic stretch**: squash the noise along a direction. Sand
  ripples and dune grain follow the cell's wind (`climate.xy` is already per
  vertex). Bedding follows the strike from the fractal-LOD landform record,
  once that exists; until then, latitude-free noise.

Value noise stays for what it does well and cheaply: hashed sparkle and
the town lights.

**Rust twin.** `crates/sim/src/noise.rs` gains the same `gnoise` and
`fbm_d`. The fractal-LOD plan already needs a twin for picking and
heights. A wgpu parity test checks GPU against CPU at fixed points
(tolerance ~1e-5), as that plan proposes. This plan only needs the noise
twin. The material blending is visual and has no CPU twin.

### 2. Composition per cell (sim side)

This is rock-to-ground phase 6, "colour first". The globe has no stored
geology yet, so it is derived per cell:

1. **Bedrock** from `setting_at` (platform / orogen / volcanic, now on
   `interact` in `patch/landscape.rs`). Each setting maps to a weighted mix
   of `rocks.toml` entries:
   - platform: limestone, sandstone and shale by depth, with accumulated
     erosion picking the exposed layer as §5 describes;
   - orogen: schist and granite;
   - volcanic: basalt.

   Plus two additions:
   - carbonate platforms on warm, shallow, long-submerged shelves;
   - ophiolite or mafic rock along sutures.
2. **Regolith over it** from climate and slope:
   - weathering intensity (temperature × rain) turns feldspar and mafic
     minerals into clay and iron oxides; humid tropics go red, laterite
     (ox ↑, clay ↑);
   - arid, low-slope cells keep sand (quartz ↑) or a gravel lag;
   - steep orogens keep thin cover (bare rock shows);
   - glaciated ground gets till (a grey, mixed grain).
3. **Closed dry basins** (`flow.filled > elevation`, low rain): evaporite
   ↑, as the `SALT` colour does today.
4. **Organic carbon** from plant cover and wetness: darker soils under
   forest and in wetlands, peat in cold wet lowlands.
5. **Wetness** from rain and the lake fraction, and the floodplain flag
   where rivers run.

Output per cell: a `Composition` (the six mineral fractions plus fe, ox
and corg), plus regolith cover 0–1, wetness 0–1 and grain (clay, sand,
grit or scree as a 0–1 coarseness). That is 12 numbers, stored as
`unorm8x4` × 3 (words A–C). Word D carries the terrain recipe's controls:
ridge, rockiness, age and erosion (see "Where the controls come from").

- `prep::pack_cells`: `CELL_WORDS` 9 → 13, and `WORDS` in
  `globe_vertex.wesl` to match. The cost is +44% storage: 2.6 MB more
  per keyframe slot at level 7 (164k cells), 10.5 MB across the four
  slots. Deriving it costs 2.3 ms per frame on the sim thread at level 7
  (land cells only; 5.8 ms for all cells).
- The vertex shader blends the extra words across keyframes and cells, as
  it does colour, and passes four more `vec4`s (locations 9–12) to the
  fragment.
- `render::cell_colors` (Terrain) swaps the `DESERT` ramp for
  `Composition::colour` weathered by the regolith. The vertex colour stays
  the **mean albedo**, the anchor that the detail must not move (§3), and
  also what the flat map and `equirect` show.

The plates must not read any of this (`tests/predictable_plates.rs`). It
is derived, not stored, so the snapshot format doesn't change.

### 3. Material layers (shader)

Each component contributes a layer: a zero-mean pattern in the bands where
it is visible, a hue shift, a roughness and a normal contribution. The
starting points below get tuned by eye.

| Component | Look | Noise | Bands | Roughness |
|---|---|---|---|---|
| quartz (sand, sandstone) | pale, warm; wind-aligned ripples and dune grain in arid cells | anisotropic gradient along the wind; low-gain fBm | regional → 100 m | 0.9 |
| feldspar (granite, arkose) | pink-grey speckle; joint blocks | Worley F1 blocks + fine speckle | local → 100 m | 0.75 |
| clay (shale, soils) | smooth, darker; polygonal cracks when dry | soft fBm; Worley F2−F1 cracks × aridity | local → 100 m | 0.85 |
| carbonate (limestone) | pale cream-grey; pitted, karst dimples | Worley pits; ridged fBm | regional → 100 m | 0.65 |
| mafic (basalt) | near-black; flow lobes, vesicular | domain-warped ridged fBm; Worley columns up close | continental → 100 m | 0.7 (fresh 0.6) |
| evaporite (salt) | bright white; polygon crust | Worley F2−F1 ridges | local → 100 m | 0.7, very bright |
| fe × ox (tint) | ochre to rust red, in bands and patches | low-frequency fBm, 2 octaves | continental → regional | — |
| corg (tint) | darkens toward umber | follows the clay and wetness patterns | — | — |
| wetness | darker (×0.6–0.8), slightly smoother (≥ 0.5) | — | — | −0.15 |
| grain coarseness | scree clasts and gravel lag | Worley clasts, scaled by grain | 100 m | +0.1 |

The bands are footprint-gated as now: continental (~1000 km), regional
(~100 km), local (~10 km), near (~1 km), close (~100 m, where the patch takes
over). A component shows only in the bands where its features exist, so
zooming reveals new structure instead of the same pattern smaller.

**Blending.** The layers are not cross-faded linearly, which gives mud.
They use a **height blend**: each layer's weight is its composition
fraction times its own pattern height, then sharpened (e.g.
`w_i ∝ max(h_i + f_i − max_j(h_j + f_j) + δ, 0)`). This way sand fills the
hollows between basalt lobes and salt crusts the low ground, with crisp,
natural boundaries. Composition weights below ~0.05 are skipped to save
work, and at most the top three layers are evaluated per pixel.

**Mean preservation.** Each layer's albedo is `material_mean × (1 +
pattern)` with a zero-mean pattern. The blended result is then rescaled so
that its low-frequency mean matches the vertex albedo. This uses the
pattern's known mean (zero) analytically, not a texture fetch, and it is
what keeps the far view equal to the sim colour.

**Existing features kept:** the fractal coastlines, shore types, snow line,
rock on steep slopes and canopy crowns all remain. Steep-slope rock now
takes the cell's bedrock component instead of a fixed grey. The snow line
uses the new noise. The ocean, waves, clouds and lightning are untouched
except for the shared BRDF (§4).

### 4. Lighting: one PBR model for globe and patch

A shared module `app/assets/shaders/brdf.wesl`, imported by `globe.wgsl`
and `patch.wesl`, so the globe and the focus patch match at the
hand-over:

- **Specular:** GGX distribution, Smith height-correlated visibility and
  Schlick Fresnel. F0 = 0.04 for rock and soil (dielectric), 0.02 for
  water, about 0.018 for ice. Metallic is always 0.
- **Diffuse:**
  - Lambert for rock, blended toward a rough-surface model (Oren–Nayar,
    or Burley/Disney diffuse) as roughness rises, so sand and regolith
    flatten under a high sun and don't look like plastic;
  - an optional **opposition surge** (dry, rough regolith brightens a
    little when the sun is behind the viewer), as on real planetary
    surfaces. It is subtle, and it gives the "seen from orbit" feel for
    almost no cost.
- **Ambient:** a hemisphere sky term (blue from above, a ground bounce
  tinted by the local albedo) replaces the flat `g.camera.w`, with a
  **cavity** term from the noise (pits, cracks and the spaces between
  clasts darken the ambient). It never darkens below today's night
  ambient.
- **Filtered normals.** The variance of octaves faded out by the footprint
  is added to roughness (a LEAN/Toksvig-style term). Zoomed out, the bumps
  become a rougher, softer surface rather than sparkling noise. The water
  already does this informally (`rough`, `choppy`); it moves onto the same
  formula, with the GGX lobe replacing the two `pow` lobes.
- **Owner constraint, low sheen (2026-12-02):** roughness is clamped to
  ≥ 0.5 on land except ice. Wet ground darkens more than it shines. Glints
  (mica in schist, snow) are rare, faint and hashed per 100 m cell, never
  frame-dependent, so they cannot flicker.
- **The terminator wrap stays** (it stands in for atmospheric scattering),
  applied to both diffuse and specular so the day–night line stays soft.
- **The flat map** keeps its north-west shaded-relief light, with the
  specular off, as now.
- **Bloom and tonemapping:** the output stays in the same linear range, so
  the volcanic glow, lights and impact effects keep their HDR highlights.

### 5. Cost

Target: land pixels no more expensive than today on the owner's screens
(4K at 100%, 60 Hz; detected, not hardcoded).

- **Saved:** bumps go from three fBm evaluations to one `fbm_d`. That is
  roughly −2/3 of today's largest land cost.
- **Added:** up to three material layers, each 2–6 octaves within its
  bands, plus Worley at the near bands only. Gradient noise costs about
  1.3× value noise per octave.
- **Measured** with the GPU timings in telemetry, at fixed camera views
  (whole globe, a continent, a 50 km view), before and after each phase.
  Performance numbers come from release builds; everything else uses the
  `fast` profile (see `.claude/skills/build/SKILL.md`).
- **Fallback:** the `g.params.z` colour-detail strength becomes a quality
  level. Low quality keeps one layer and no Worley.

## Phases

Each phase ships on its own and looks better than the one before.

**0. Baseline.** Screenshots at six fixed views (globe at day, at the
terminator and at night; a desert, a mountain belt and a volcanic province
up close), plus GPU frame times. Stored in `out/surface/` for before/after
comparisons.

**1. Gradient noise.** `gnoise`, `fbm_d`, `worley` and the Rust twin with
its parity test. Swap them into the existing call sites (bumps, mottle,
snow line, coast, clouds) with the look otherwise unchanged. The bump uses
analytic gradients. This alone should remove the blobby look and pay for
later phases.

**2. Composition per cell.** Sim derivation (§2), the 13-word record and
the vertex pass-through. The Terrain colour uses `Composition::colour`
instead of `DESERT`. Tests:
- composition sums to ~1;
- deterministic;
- plates unaffected;
- a regression run shows the climate unchanged until rock albedo is
  switched on (rock-to-ground phase 6's own step).

**3. Material layers.** §3, one component at a time:
1. mafic and quartz first (the biggest visual contrast: black provinces,
   sand seas);
2. then carbonate and evaporite;
3. then clay and feldspar;
4. then the tints.

A play build for the owner after the first two.

**4. PBR.** `brdf.wesl`; globe land, then water, then the patch shader
moved onto the same module (coordinate with planetsim-24, who owns
`patch.wesl`). Filtered normals. Before/after shots at a low sun, where
the change shows most.

**5. Tuning and naming.** Owner pass on colours and strengths. The inspect
panel names the surface from the same composition ("red laterite on
basalt"). The legend gains material swatches.

## Where it touches other work

- **Branches.** `rocks.toml`, `Composition` and `setting_at` exist only on
  `interact`/`rock`, not on master. `globe.wgsl` and `globe_vertex.wesl`
  also differ on `interact`. Build on a branch off `interact`, after
  asking planetsim-24, who owns it and the patch shader.
- **Rock-to-ground phase 6** is the sim half of phase 2 here. Do it once,
  in a way that serves both.
- **Fractal LOD:** the same `fbm_d` drives displaced octaves there and
  normal-only octaves here. Band edges must agree, so detail hands over
  between tiles and the bump without a pop.
- **Patch overlay** (planetsim-24's proposal, `docs/deprecated/patch-overlay.md`,
  awaiting the owner; agreed between the sessions 2026-12-03):
  - if adopted, the focus patch draws through the globe's near-field shader
    and `patch.wesl` goes away;
  - the patch bakes the same inputs as §2: words A–C (minerals, fe/ox,
    corg, regolith cover, wetness, grain) as fractions, not top-1 ids,
    plus ridge and rockiness from word D, with age 0 since real heights
    carry the rest;
  - the globe colour is the albedo anchor, and plants stay separate.

  One vocabulary for globe and patch; neither side changes it alone.
- **Procedural vegetation:** on vegetated cells, this plan's layers are the
  ground under the plants. Canopy and grass own the visible colour by
  cover, as `life.x/y` do now.

## Later (owner, 2026-12-03)

- **Leaching and oxidation from climate, on colour.** Phase 2 has
  weathering (warmth × rain) raise iron oxidation and turn feldspar and
  mafic minerals to clay. Not yet modelled: leaching, where heavy rain
  strips base cations and silica, leaving kaolinite and iron/aluminium
  oxides (pale bleached horizons in podzols, deep red laterite) or
  waterlogged ground reducing iron (grey-green gley).
- **Mineral composition feeding fertility and nutrient cycles.** Today
  `soil_fertility` doesn't read the ground. Rock phosphorus (`p` in
  `rocks.toml`), weatherable minerals (mafic, feldspar, carbonate) and
  leaching could set soil nutrients, so basalt and young volcanic soils
  are rich and old leached laterite is poor. That feeds life and the
  carbon cycle, so it is a sim change: it needs its own regression check.

## Questions for the owner

1. **Noise flavour:** Perlin gradient noise (as asked; simple, and
   derivatives are cheap) or simplex (fewer directional artefacts, cheaper
   in 3D)? Proposed: Perlin gradient noise with per-octave rotation, which
   hides its axis bias. Simplex can be tried later behind the same function.
2. **Opposition surge** on dry regolith: in or out? It is physically
   real, but it makes the point opposite the sun noticeably brighter.
3. **Glints:** keep the faint hashed sparkle on snow and mica schist, or
   none at all?
4. **Bedding and strike:** wait for the fractal-LOD landform record, or
   fake strike from plate motion now (labelled as a proxy, as decided for
   landforms)?
5. **Order:** phase 1 alone is a quick visible win. Should it go ahead
   before the branch question (master vs `interact`) is settled, given it
   touches only `noise.wgsl`, `globe.wgsl` and `sim/noise.rs`?
