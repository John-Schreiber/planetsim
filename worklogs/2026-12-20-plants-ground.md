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

## Fix pass (2026-12-21)
1. **Tuft cap**: `tuft_is_real_size_finite_and_under_its_cap` failed: 26 blades x 5 triangles > the
   plan's LOD0 cap 120. Cap kept (it is the plan's budget); blades now 8-22 (roles.toml). Test passes.
2. **Plant colour**: new knob `plant_mesh_mute = 0.5` (relief.toml): the share of the ground's
   `plant_mute` the 3D plants take (0 = previous bright pass, 1 = as ground). Shader formula untouched,
   `mute_matches_the_ground_shader` holds.
3. **Invisible litter: cause**: the whole baked ground-texture path is OFF by default
   (`graphics.toml` `ground_textures = false`, "off until the owner has seen them"); `GROUND_TEX` is
   false, so `tw = 0` everywhere and no layer (litter, rock, snow) is drawn. Found by tinting the litter
   share magenta (none appeared) and then writing `tw`, cover and litter share as RGB: `tw` = 0 at
   every pixel. Not a gate, fade or mip bug. Shots with `PLANETSIM_GROUND_TEX=1` show it: fine speckle
   close up and strong soft hummocks (room band, 2 m, 8 cm) at 3-20 m; but no humus/moss colour - it is
   brightness and relief only, still olive. Default NOT flipped (owner-gated).
4. **Rows in the layout** (owner 2026-12-21): level-l sites (the only ones past full_m) were jittered by
   one fine cell `s`, not their level cell `s*2^l`, so they stood in rows. Now jittered over the whole
   level cell (deterministic, planet-fixed, same density). Checked by eye in fix-forest-eye/-10m shots:
   no rows visible there (previous pass shows dotted rows at 10 m). Not checked from other angles.

Numbers (fast, 1600x1000, f43; GPU mean ms on/off): ground tex on, 2 runs min: eye 9.84/8.86,
10m 9.29/9.04, hover 8.10/8.44; ground tex off: eye 9.08/8.57, 10m 9.38/9.17, hover 8.15/8.23. Final
(jitter, tex on, 1 run): eye 9.47/9.23, 10m 9.79/9.60, hover 8.59/8.57. Plants add 1876 ktris at eye
(was 2197), 1465 at 10m, 172 at hover. Ground textures cost within noise (~0-0.3 ms).
Pictures: out/plants/fix-sheet.png (prev | off | on, tex on), out/plants/fix-crop.png.

Open: curved/drooping blades (owner "straight lines", item a); haze and sky light on plants
(StandardMaterial); litter colour (humus/moss tone) - mean-neutral brightness gives no colour; room-band
hummocks may read too lumpy.

### Decisions for review
- `ground_textures` stays false: turning it on changes all near ground (rock, snow, loose), which the
  owner gated. Reverse/accept: `ground_textures = true` in app/assets/graphics.toml.
- Tuft cap 120 kept, blades capped at 22. Reverse: raise cap in plan and test with a GPU measurement.
- `plant_mesh_mute = 0.5`. Tune in relief.toml.
