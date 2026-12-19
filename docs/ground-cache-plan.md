# Ground cache (virtual texturing of the ground material)

Status: **replaced** by [Ground textures](ground-textures-plan.md) (2026-12-19): the review found that a cache of pixel-sized pages would store a blurred surface and leave the MSAA and sliver cost in place. Kept for the reasoning. Original status: design, 2026-12-19. Nothing built. Written after the ground-view
bench (worklogs/2026-12-19-ground-hidden-tiles.md) showed that
the ground views are limited by per-pixel shading, not by the simulation or
by the number of tiles.

## Why

At 4K, 1.7 m eye height on steep bare rock (`land-eye`, fast profile) the
opaque pass takes 33–36 ms. With the fragment shader cut to a flat colour
(`land-eye-flat`: the same 5.3 M triangles, vertices and raster only) it
takes 7.9 ms. At 100 m (`land-hover`) it is 24 against 3.5 ms. So three
quarters of the frame is the ground material, evaluated per pixel, every
frame, though the ground does not change from frame to frame. Pieces (one
run each, opaque ms removed, eye / hover): mineral patterns `ground_detail`
−10 / −8, steep-face second read −6 / −7.5, bump noise −1 / −3, coast noise
−1.6 / −3, colour noises −0.6 / −2, haze −0 / −1.4.

Painting the ground material of a tile once into a cached page and sampling
it afterwards turns that into a one-off per page.

## What is cached and what is not

| cached per page (changes only with the cells) | per frame |
|---|---|
| albedo (rock, regolith, snow, plants), RGBA8 sRGB | sun, sky and shadow lighting, BRDF |
| bump normal (the `fbm_recipe` bump plus the patterns' relief), RG8 | haze (aerial perspective), fog |
| roughness and cover (plants, snow share, wetness base), RG8 | sea, waves, glint, coast waterline (it moves with the tide) |
| the height code the coast needs (R8) | fire glow, aurora, anything animated |

The cache holds what `globe.wgsl` computes from the ground state alone
(`ground_detail`, `fbm_recipe`, `fbm_looks`, the colour mix, vegetation
patches) and everything it needs from the cells and the displaced point.
Lighting stays per pixel: the day moves the light, not the ground.

## Pages

- **Key.** A page belongs to a tile of the cube-sphere quadtree: `(face,
  level, ix, iy)`, and so to the ground, not the camera. A page holds the
  texels of that tile's patch of ground in *tile uv*, so the same ground
  looks the same from any camera. Pages have a border (4 texels) filled from
  the neighbours' own evaluation (the page is painted over a patch grown by
  the border), so bilinear and mip filtering never cross a seam.
- **Cached at the displaced point.** Texels are evaluated at the surface
  point (the vertex shader's `up` plus height), with the normal of the
  displaced surface, in the same function the fragment shader uses now. A
  cliff is therefore painted along the cliff (as the per-pixel path does
  with its steep-face read), not projected down from above: no vertical
  streaks. Density on a cliff: a page's texel size is set on the ground's
  plan (uv) scale, so a cliff face 1:1 steep gets fewer texels per metre of
  face. The page resolution is chosen from the *surface* area per uv area
  (steepest slope of the tile, from the bounds the selection has), up to a
  cap of 2x, beyond which the face is blurrier than flat ground; a cliff
  that fills the screen at eye height (as in `land-eye`) is the worst case
  and the one the prototype must show.
- **Resolution.** Texel size follows the on-screen size of the tile's ground:
  a page is `P x P` with `P` a power of two from 32 to 512 so that one
  texel is about one pixel at the tile's nearest distance, clamped by the
  foreshortening (a tile seen at a grazing angle needs far fewer texels
  across the view direction; the page is isotropic, so it takes the finer
  of the two). Mips below the page's size are stored with it.
- **Budget.** A fixed pool with a stated limit. Proposal: 768 MB of the 8 GB
  (a setting in `graphics.toml`). A 256² page with border and mips in the
  three formats above is about 0.5 MB; 512² about 2 MB. 2,500 tiles at 512²
  would be 5 GB: they would not fit, which is why the size follows the
  projected size: at eye height most tiles are far and 64–128². Least
  recently used pages are dropped; a missing page is shown by its nearest
  cached ancestor (a coarser page, sampled with the tile's uv range), which
  is the look the ground has at a coarser level, never a hole.
- **Morphing and level changes.** Pages exist per tile, but the look of a
  tile and its parent must agree where they overlap: a child page is the
  parent's ground at four times the resolution, painted by the same function
  of the ground point, so the two differ only by resolution. While a tile
  morphs towards its parent (the vertex morph) its pixels sample the child
  page and the parent page and mix with the morph factor.

## Updating when the cells change

The ground changes when the keyframes do (the smoother blends between them).
Pages carry the keyframe generation they were painted for. A page that is out
of date is repainted in the background, a capped number of texels per frame
(a time budget, e.g. 1.5 ms of GPU, a setting), nearest and most visible
first, into a second copy of the page, and shown by blending the old and the
new copy over a few frames (the page stores both while it blends): no beat, no
hitch, no pop. While the sim runs, the cells change at keyframe period; the
cost is bounded by the budget and a page may lag a keyframe period, which the
smoother already does for the globe.

## Prototype (not started)

One tile level only, albedo and bump normal, `land-eye` and `land-hover`
views, a setting `ground_cache` off by default. The honest number to get:
opaque ms with the page sampled (floor: 7.9 / 3.5 ms flat), with the pages
already painted (the steady state), and the paint cost per page. Screenshots
beside the current look. Success is eye height at or under 16.7 ms steady.
If it falls short the alternatives are a visibility buffer (shade each pixel
once, after depth) and optional upscaling.

## Open

- Steepness cap and how blurry cliffs look at the limit.
- Page format packing (can bump and roughness share one RGBA8).
- Whether the sea and the pixel coast need the height code per texel.
- Interaction with the focus patch (retired; none expected).
