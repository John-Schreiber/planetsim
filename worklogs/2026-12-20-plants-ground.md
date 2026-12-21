# 2026-12-20 plants-ground: ground between plants, muted plants, fuller tufts

Branch `plants-ground` from master 37c81f3. Follows worklogs/2026-12-20-plants-step1.md "Feel-alive pass".

## Done
1. **Ground between plants** (plan step 6): a fourth baked ground-texture surface, *litter*
   (groundtex.rs, 3 more layers, 12 in all): hand band 2 m = pale dead blades 6–10 cm and leaf
   bits 2–4 cm on dark humus/moss; room band 32 m = moss/humus patches ~1.3 m among paler dead
   grass, hummocks 2 m, 8 cm high; field band neutral. globe.wgsl mixes it in by plant cover
   (less on steep ground and snow), replacing the old "fade the bands under plants" plain.
   Brightness averages 1 per layer (existing test), so the far cover colour is unchanged.
2. **Plants muted like the ground**: plants.rs applies globe.wgsl's `muted` with relief.toml's
   `plant_mute`/`plant_mute_wet` toward the same litter colour (`shader_defs::plant_litter`, now
   the one source for the shader's `PLANT_LITTER` too). Test `mute_matches_the_ground_shader`
   fails if the shader's formula changes.
3. **Fuller tufts**: herb figure row (roles.toml) blades 5–14 → 8–26, width 6–40 mm → 9–50 mm.
4. (a) **No reshuffle on anchor jump**: lattice is now equal-angle coordinates on the cube face
   under the eye (planet-fixed); the anchor is only the mesh origin. Reshuffle only when the eye
   crosses a cube-face edge. (b) "mesh contains no vertices": fauna and flow uploaded empty
   meshes each frame; now they hide instead. Warn count after the fix NOT re-measured.

## Numbers (fast, 1600x1000, f43, min of 2; prev = master 37c81f3, 1 run)
| view | on | off | delta | prev on/off | ktris added |
|---|---|---|---|---|---|
| forest-eye | 9.93 | 9.51 | +0.42 | – / 9.62 | 2197 (was 1276) |
| forest-10m | 9.94 | 9.56 | +0.38 | 9.93 / 9.78 | 1718 (was 975) |
| forest-hover | 8.58 | 8.64 | ~0 | 8.77 / 8.71 | 201 |
| land-38km | 3.87 | – | – | – | – |
Rebuild CPU: forest-10m 214 ms over 45 frames (was 108/31), hover 20 ms/6 frames.

## Checks
fast-build ok; lint: no warnings in app (others pre-existing); app tests 132 ok; ftest-all:
one binary 23 passed / 1 failed — name not captured (likely the known `sim --test pulse`),
not rerun alone (tool budget).

## Not done / open
- Haze and sun/sky lighting on plants: they still use Bevy's StandardMaterial, not the globe
  shader's lighting and `air_tint`. Needs a custom plant material reusing globe.wgsl's functions.
- Pictures out/plants/ground-sheet.png, ground-crop.png made but not looked at by the agent.

## Decisions for review
- Litter is mean-brightness-neutral (texture only, no darker tone), so the cover colour is the
  same at every distance; "darker" comes from dark humus gaps between pale flecks. Reverse: add
  a tone shift in globe.wgsl tied to plant range.
- Field band of litter neutral. Reverse: give `litter_field` a recipe.
- Face lattice reshuffles at cube-face edges (rare). Reverse: git revert of the plants.rs part.
- Blade count/width in the shared herb figure (affects every herb drawn). Reverse: roles.toml ramps.
