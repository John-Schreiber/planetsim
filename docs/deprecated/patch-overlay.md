# Focus patch as an overlay on the near field

> **Now (2026-12-06, `arch-cleanup`):** Done: steps 1–2 are in master (5651515, 711dda9), and step 3 (retiring `PLANETSIM_PATCH_OLD`, `patch.wesl`, `PatchMaterial`, and unused RGBA patch texture baking) landed on `arch-cleanup`. See the [roadmap](../roadmap.md) for order and open decisions.

Status (2026-12-05): approved by the owner 2026-12-03.

| Step | State |
|---|---|
| 1, relief | Built (5651515; opaque inside, blended rim f250383). The relief morphs between publishes (b5b41ce). |
| 2, the patch's ground | Built on branch `overlay-ground` from planetsim-24's unfinished patch (`docs/patches/overlay-step2-wip.patch`, kept for reference), with a fix for the empty square while the overlay builds. See "Step 2 as built" below. |
| 3, retire the old patch mesh | Built on `arch-cleanup`: removed `PLANETSIM_PATCH_OLD`, `patch.wesl`, `PatchMaterial`, `PatchMesh`, and unused RGBA `tex`/`surf` baking in `patchtex::amplify`. |
| Naming the ground in the inspect panel | Done another way (5958fba): `sim::ground::describe(world, cell)` names the ground of any land cell ("red laterite over basalt") from the same derivation the globe colours it by, so it works everywhere, not only inside the patch. The `Patch::describe` interface below wasn't needed. |

## Step 2 as built

- `patchtex::amplify` bakes `Surface::ground`: per mesh node, words A, B
  and C (the table below) worked out from the rock at that depth
  (`Composition::of_rock`) under its regolith (`Composition::of_regolith`,
  weathered by the climate where the patch was cut). They are stored as
  differences from the patch's mean, plus 0.5. A fourth word holds the
  node's colour relative to the patch's mean, and its plant cover.
- **The globe's cells stay right on average; the patch adds only its own
  variation.** Absolute words showed the square as a darker blob, because
  the patch's geology and the globe's estimate of the cell's rock differ.
  That blob was what planetsim-24 was tracking down when they stopped.
- `globe_vertex.wesl` adds the patch's words to the cells' words. The
  effect fades out over the same rim as the relief. Word D's age and erosion
  go to 0 inside, because the patch's real heights already carry them. Bare
  ground takes the colour ratio, and the patch's plant cover replaces the
  cells'.
- The ground texture is an Rgba32Uint with averaged mips, at bindings 8 and
  9. A copy of the previous publish stays bound, and the shader blends from
  it as it does for the relief, so ground colours don't pop either.
- The opaque interior runs one row of quads under the rim's first row.
  Where the two meet edge to edge, pixels on the shared edge went to the
  blended draw and showed as a dotted line.

- **The holes follow the overlay on screen** (`patchview::on_screen`), not
  the latest publish (`SHOWN`). The globe and near field cut their holes,
  and the near field sank under the patch, as soon as the patch thread
  published. The overlay is built on a worker thread and arrived later, so
  for that time the square was empty: a black square at 38 km, and
  slivers on master at the lowest camera. When the patch moved, the holes
  jumped ahead of the overlay. The bench now waits for the overlay too.

Checked with the frame bench (`-Fast`, 4K, `land-38km` and `land-lowest`,
2026-12-05). The square doesn't show at either height. Frame time and the
opaque pass match master's in the same session (10.3 against 10.3 ms
opaque at 38 km, 11.6 against 11.2 at the lowest camera), so the ground
texture costs nothing measurable. Screenshots:
`out/bench/shots/overlay-{before,fixed}-land-*.png`.

Seen on master too, not from this step: a thin black line on the horizon
at the lowest camera (the far edge of the near field or of the sky shell).

## Why

The focus patch is drawn as its own mesh with its own material
(`patchview.rs`, `patchtex.rs`, `patch.wesl`), covering a 51 km square
cut out of the near field. Around it, the globe and near field get their
look from shader noise: a bump normal, rock where that bump is steep, a
noisy snow line, mottle, and fractal near-field relief. Inside it, the
look comes from simulation: erosion at 200 m, rock types, regolith,
rivers.

Two generators for the same ground never share their statistics, so the
square shows. Each fix so far matched one more property and exposed the
next:

| Fix | Matched | Showed next |
|---|---|---|
| Cut from the shown frame | where the coast is | colour |
| Colour relative to the patch mean | average colour | snow |
| Snow by cell slope | snow cover | blank white |
| Rock by slope quantile | how much rock shows | shape of the relief |

The next fixes would be relief character, then bump frequency, then
lighting. This doesn't converge.

## What changes

One surface is drawn everywhere: the near field. Inside its square, the
patch changes that surface, fading to nothing at the edge.

- **Height:** near-field height plus the patch's change since it was cut
  (`h − h_start`). Valleys the patch carves and fans it builds sit on the
  same ridged ground as the land around them.
- **Look:** the globe's shading (lighting, bump, snow, rock on steep
  ground, mottle), adjusted by what the patch knows:
  - rock type and its colour, relative to the patch mean (as now);
  - regolith cover and kind;
  - rivers and wet ground;
  - plant cover.
- **Seam:** none by construction, because both sides follow the same
  rules. Only real differences show, which is what the close-up is for.

## How

1. **Patch textures.** `patchtex` bakes, per texel:
   - height change (R32F);
   - a colour multiplier (RGB) and how much of it applies;
   - river and wet fraction;
   - cover;
   - material id.

   These are mostly the fields it computes today, without the absolute
   colour stack.
2. **Near-field shader.** The `NEAR_FIELD` variant of the globe shaders
   samples them inside the patch square (centre and size in
   `GlobeUniform`):
   - in the vertex stage, it adds the height change;
   - in the fragment stage, it applies the multipliers after the globe's
     own colour.

   The weight fades over the outer part of the square.

   **Resolution.** The near field's finest ring isn't fine enough to carry
   the patch's relief. Its spacing is 2% of the camera's altitude
   (`SPACING_PER_ALTITUDE`), about 760 m at 38 km and 510 m at the lowest
   camera (25 km). The patch's mesh is at 100 m, so on the existing rings
   its valleys would blur away. Two consequences:

   - **One extra near-field level, limited to the patch square,** at the
     patch's spacing (511² vertices, the same count as today's patch
     mesh), drawn with the near-field material. Its outer band blends
     the patch height change out to zero, so it meets the ring around it
     without a step.
   - **Normals inside the square from the patch's slope texture** (as
     `patch.wesl` does now), mixed with the globe's bump by the same
     weight, so the lighting carries detail finer than the vertices.

   The square's mesh is what today's patch mesh already is. What changes
   is its material and what it adds to: the near field's surface rather
   than a surface of its own.
3. **Retire the separate patch mesh and material.** Remove `patch.wesl`,
   the hole the near field leaves for the patch, the skirt, and the
   matching code that only existed to hide the seam:
   - colour relative to the globe;
   - the snow rules;
   - the coastline port in `shader_noise` (now `shore::noise`, also used by
     the near field), which is still needed to cut the
     patch's starting coast.

## Who else is affected

- **planetsim-4f** (globe surface texture plan, phases 2–4) edits
  `globe_vertex.wesl`, `prep.rs` and `patch.wesl`. The patch's multipliers
  should feed their composition inputs rather than add a second
  vocabulary. Agree those inputs before building.
  4f agreed on 2026-12-03 (channels from §2 of
  `docs/deprecated/globe-surface-texture.md`, a draft that isn't built). The patch
  bakes the same channels the globe packs as unorm8x4 words:

  | Word | Channels |
  |---|---|
  | A, minerals (fractions, sum ≈ 1) | quartz, feldspar, clay, carbonate |
  | B | mafic, evaporite, fe (iron), ox (oxidation) |
  | C | corg (organic carbon), regolith cover `1 − exp(−reg/0.1 m)`, wetness, grain coarseness (clay 0, sand ~0.35, grit ~0.65, scree 1) |
  | D, terrain controls `[ridge, rockiness, age, erosion]` | the patch bakes `[ridge, rockiness, 0, 0]`: ridge and rockiness shape crests and grit below its grid. Age and erosion fake valleys in the pixel bump, which the patch's real heights already carry, so they would count twice |

  The patch's current outputs map onto them like this:
  - A rock id maps to its `comp` in rocks.toml.
  - Regolith maps to its parent mix plus grain.
  - Salt maps to evaporite 1.
  - River and wet ground map to wetness. Open water stays the water
    mask.
  - Plant cover stays separate, like the globe's life channels, and draws
    over the layers.
  - The colour multiplier is replaced by an albedo anchor: the globe's
    mean colour stays the anchor, and the layers add zero-mean detail
    around it.

  So A–C come straight from `Patch::surface` and the regolith mix, with no
  new sim fields. Composition blends linearly: bake fractions where they
  are known, not top-1 ids.
- **planetsim-dd:** no change to the sim side. `Patch` stays as it is,
  and only its drawing moves.

## Naming the ground in the inspect panel (for planetsim-dd)

`docs/deprecated/rock-to-ground.md` asks to agree this before building. Proposed
interface:

- **dd adds** `Patch::describe(i) -> Ground`, where:

  ```rust
  pub struct Ground {
      pub regolith: Option<(String, f64)>, // ("red sandy soil", thickness m)
      pub rock: String,                    // "cross-bedded sandstone"
      pub cover: Option<String>,           // plants or snow, if any
  }
  ```

  The panel joins the parts as "red sandy soil on cross-bedded sandstone,
  0.4 m".
- **planetsim-24 adds** the panel side:
  - When the inspected point lies inside the shown patch, the patch thread
    calls `describe` for the nearest patch cell, on the same state that is
    shown.
  - It publishes the result beside `patchview::SHOWN`.
  - The inspect panel shows a "ground" line under the place heading.
  - Outside a patch there is no line, because the globe's cells know too
    little to name.
- The Geology map layer and regolith in the cross-section tool come later,
  as separate steps.
