# 2026-12-20: crease and saw-toothed shadows on the ground (branch `ground-faults`)

## Cause

Not a tile edge. The round 3 note (`2026-12-19-ground-hidden-tiles.md`, open list item 1) compared pictures of two
places: the soft rock colours (9434f9f) changed the shown colours, so the bench's "greenest country" site moved between
`crease-px6-green-eye` and `dbg-tile-green-eye`. With `bedrock_blend_km = 0` and `bedrock_softness = 0` (temporary) the
old site comes back, and there the crease runs through the inside of one tile.

The crease is a ridge crest the mesh cannot carry. Ridged octaves use `-2 sqrt(n^2 + soft^2)` with `soft` 0.03 and up,
so a crest is about 6 % of its wavelength wide, while octaves are drawn from 4 vertex spacings up: the slope turned
over within a fraction of one quad. Near the eye the quads are 0.3 m at any `tile_px` (the finest level), which is why
tile_px 6, 12 and 24 looked the same. The shadow's saw teeth are the same fault: the slope interpolated along quads that
straddle a crest.

Proof: widening crests by 1 and then 2 vertex spacings, in the shader alone, faded and then removed the crease
and the teeth, with nothing else changed.

## Fix

`HEIGHT_CREST_SPACINGS = 1.5` (`crates/sim-detail/src/height.rs`, injected into `height.wgsl`): a drawn crest is at least
that many vertex spacings in half-width. Both twins changed. The limit surface (walking, picking, eye height) is the same.

Slope error midway along an edge, as a share of the rms slope (ridge 0.85, 150 m roughness):

| spacing | 99th before | after | max before | after | rms slope before | after |
|---|---|---|---|---|---|---|
| 0.3 m | 0.53 | 0.11 | 0.97 | 0.26 | 0.353 | 0.309 |
| 2.4 m | 0.54 | 0.12 | 1.36 | 0.35 | 0.220 | 0.190 |
| 19.2 m | 0.69 | 0.17 | 1.27 | 0.36 | 0.110 | 0.086 |

Tests: `ridge_crests_are_wide_enough_for_the_mesh` (fails without the fix); the tile origin test now checks the slope too,
so two tiles shade a shared edge alike. `octave_fade_converges_smoothly_to_limit_surface` asked for the exact limit at
0.05 m spacing; it now asks for convergence (within the spacing at 0.05 and 0.005 m).

GPU cost: two multiplications and two additions per octave per vertex; expected to be negligible, not timed.

Pictures (not committed): `out/crease/oldsite-green-eye.png` and `oldsite-after-green-eye.png` (the owner's place),
`before-green-eye.png` and `after-green-eye.png` (today's `green-eye`).

## Decisions for review

- 1.5 spacings: 1 left faint teeth, 2 flattened small relief visibly. The ground's rms slope drops 12-22 % at the
  mesh's limit, so small relief is a little softer. Reverse: set `HEIGHT_CREST_SPACINGS` to 0.
- The drawn ground near the eye lies further below the limit surface the eye stands on: median 0.26 m instead of 0.12 m
  on the rough test ground at 0.3 m spacing. Left as is; a per-octave height offset would remove it.

## Open

- `disp_recipe` (planetary relief, wavelengths over 25 km) has the same narrow crests. It matters only from high up, where
  the vertex spacing is kilometres; not looked at, not changed.
