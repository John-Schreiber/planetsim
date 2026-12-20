# 2026-12-20 cleanup-names (cleanup item 3)

Name positions in the shaders by what they are measured from, convert with one
pair of functions, and guard it with tests. Pictures unchanged (see below).

## Inventory (positions; planet radii unless noted)

| Shader | Name | Frame |
|---|---|---|
| all globe/atmo/aurora uniforms | `camera.xyz` | planet-centred (`_pc`) |
| same | `origin.xyz` | planet-centred position of the floating origin |
| globe_vertex.wesl | `origin.w` | surface radius offset (not a position) |
| globe_vertex.wesl | `tile.origin_rel`, `tile_origin_rel`, `local` | floating-origin world (`_w`) |
| globe.wgsl / globe_vertex | `in.world_position` | `_w` (Bevy world) |
| globe.wgsl | `p` -> `p_w`, `cam_world` -> `cam_w` | `_w` |
| globe.wgsl | `sun_light(pos)` -> `pos_pc` | `_pc` |
| globe.wgsl | `up`, `in.sphere_up` | unit direction from centre |
| globe_vertex.wesl | `cam_world` -> `cam_w` | `_w` |
| atmosphere.wgsl | `cam` -> `cam_pc`, `cam_world` -> `cam_w` | `_pc` / `_w` |
| aurora.wesl | `p` -> `p_pc` | `_pc`; **`out.world` varying is planet-centred despite its name** |
| moon.wgsl | `m.camera`, `in.world_position` | both world (camera Transform), not checked further |
| heights | `in.tex_m` (true metres), `g.topo.y`, `g.relief.x` (exaggeration) | not renamed |

## Scheme

Documented once in `FRAMES_WGSL` (app/src/render/shader_defs.rs), prepended to
globe.wgsl, globe_vertex.wesl, atmosphere.wgsl and aurora.wesl:
`_w` floating-origin world (length = distance to camera), `_pc` planet-centred
(length = radius), `_up` unit direction, `_m` true metres, drawn heights carry
`g.relief.x`. Suffixes, because WGSL has no types for frames and the suffix
shows at every use. Conversions: `world_from_pc(p_pc, origin_pc)`,
`pc_from_world(p_w, origin_pc)`; used at all 5 sites that converted
(globe.wgsl x2, globe_vertex x1, atmosphere x1, aurora x1).

## Tests (app/src/render/effects.rs)

- `shaders_change_frames_only_through_the_frame_functions` (replaces
  `globe_never_takes_camera_distance_for_height`, keeps its `length(p)` check):
  in every file in assets/shaders, `origin.xyz` appears only as the second
  argument of the conversion functions; no `length(` of a `_w` name or of
  `in.world_position`.
- `no_world_position_for_a_planet_centred_parameter`: finds functions with a
  `_pc` parameter and fails if a call passes a `_w` name / `in.world_position`
  there.
- Checked by mutation: `sun_light(p_w, s)` (the blue-circle bug) fails the
  second test; `cam_w = g.camera.xyz - g.origin.xyz` fails the first.
- Not caught: unsuffixed names (`p`, `to`), positions in Rust code (generated
  shader text from other modules is not scanned, except FRAMES_WGSL), heights
  in the wrong unit, a `_w` value passed through an intermediate unsuffixed
  local.

## Comparison (bench, -Fast 1600x1000, world-L7-S1-400-f43)

Changed pixels / max channel difference:

| view | master1 vs master2 | master1 vs after | master2 vs after |
|---|---|---|---|
| globe | 254910 / 152 | 207592 / 141 | 121522 / 95 |
| orbit-150km | 8096 / 100 | 6254 / 84 | 3629 / 59 |
| land-38km | 30 / 1 | 30 / 1 | 15 / 1 |
| land-hover | 4 / 1 | 61 / 1 | 61 / 1 |
| land-eye | 87 / 2 | 75 / 3 | 47 / 2 |

All within master's own run-to-run noise except land-hover: 61 px at 1 level
(master-master 4 px). Likely float rounding from the call; not visible.
Frame times the same within noise (globe 3.09 ms after vs 3.33/3.16 master).

Checks: fast-build ok, lint ok (only existing sim warnings), app tests 130
passed, 1 ignored.

## Decisions for review

- Suffix scheme `_w`/`_pc`/`_up`/`_m` (reverse: rename back; one commit).
- Uniform fields `camera`, `origin` (Rust `GlobeUniform`, atmosphere, aurora)
  were not renamed; their frames are documented in FRAMES_WGSL instead, to
  avoid touching three Rust structs and their bind layouts.
- Heights (`tex_m`, `g.topo.y`, `g.relief.x`) documented, not renamed: no
  conversion between drawn and true heights exists as a single expression to
  pull out; left for later.

## Open

- aurora.wesl `out.world` is planet-centred; rename to `world_pc` (struct local to aurora.wesl).
- moon.wgsl frames not verified beyond a glance.
