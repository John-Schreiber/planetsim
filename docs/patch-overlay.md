# Focus patch as an overlay on the near field (proposal)

Status: proposed 2026-12-03 by planetsim-24, waiting on the owner's yes.
Nothing here is built yet.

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

   The weight fades over the outer part of the square. The near field's
   finest ring must be at least as fine as the patch's texels where the
   square lies, or the height change can't show.
3. **Retire the separate patch mesh and material.** Remove `patch.wesl`,
   the hole the near field leaves for the patch, the skirt, and the
   matching code that only existed to hide the seam:
   - colour relative to the globe;
   - the snow rules;
   - the coastline port in `shader_noise`, which is still needed to cut the
     patch's starting coast.

## Who else is affected

- **planetsim-4f** (globe surface texture plan, phases 2–4) edits
  `globe_vertex.wesl`, `prep.rs` and `patch.wesl`. The patch's multipliers
  should feed their composition inputs rather than add a second
  vocabulary. Agree those inputs before building.
- **planetsim-dd:** no change to the sim side. `Patch` stays as it is,
  and only its drawing moves.

## Naming the ground in the inspect panel (for planetsim-dd)

`docs/rock-to-ground.md` asks to agree this before building. Proposed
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
