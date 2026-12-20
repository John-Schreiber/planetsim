# Matte ground (branch `matte-ground`, 2026-12-20)

Owner: the green hills in the frame bench have too much specular; the look is
matte, realistic, muted.

## Cause

The white GGX term ran at full strength on all land, plants included. Each
lighting term was switched off in turn in the same bench views (temporary
switch, not committed). Mean luminance of the brightest 1 % of land pixels,
0-255:

| view | all on | no specular | no Burley | no haze | no sky fill and bounce |
|---|---|---|---|---|---|
| green-eye | 186 | 140 | 187 | 186 | 184 |
| green-hover | 192 | 146 | 193 | 192 | 190 |
| dry-hover | 208 | 173 | 210 | 208 | 205 |

Only the specular makes the sheen. The Burley diffuse does not glow here, so
it is unchanged.

## Change

`sheen_*` in `app/assets/relief.toml`, injected into `globe.wgsl` by
`shader_defs.rs`. The land's specular is multiplied by the sheen of its cover
and by `cavity` (less in hollows), and skipped where the sheen is 0. Ground
colours are untouched. The baked-texture path uses the same line.

## Measured

Fast build, 1280x720, world L7 S1 400 Myr. Land pixels: mean RGB, and
luminance of the brightest 1 %.

| view | mean before | mean after | top 1 % before | after |
|---|---|---|---|---|
| green-eye | 78 104 71 | 62 94 55 | 186 | 140 |
| green-hover | 99 128 87 | 74 114 61 | 192 | 146 |
| dry-hover | 194 174 145 | 185 161 127 | 208 | 173 |
| land-hover (snow) | 144 148 153 | 142 147 151 | 236 | 233 |
| land-38km (snow) | 186 188 189 | 184 187 188 | 227 | 225 |
| forest-38km (coast) | 131 151 132 | 119 144 126 | 197 | 186 |

Water (coast-lowest, coast-38km): before and after differ no more than two
runs of the new build do (the waves move).

App tests: 127 passed, 1 ignored. Lint: exit 0. `fast-build`: fine. Frame
times were not measured.

## Open

- The greens look more saturated without the white film over them (mean
  saturation 0.33 to 0.41 in green-eye, 0.34 to 0.46 in green-hover). Not
  changed: the owner's call.
- Bare wet ground and tidal silt: no bench view shows them, so `sheen_wet` is
  not checked by eye.
- The `Coast` bench site shows almost only open sea in coast-lowest,
  coast-38km and surf_coast-hover. forest-38km was used for a shore.

## Decisions for review

- `sheen_plant = 0.0`, `sheen_dry = 0.05`: leaves and loose soil are close to
  purely diffuse. Raise them for more sheen; all four at 1 is nearly the old
  look (hollows stay dimmer).
- `sheen_wet = 0.5` from `sheen_wet_from = 0.5`: the simulation's wetness means
  a rainy climate or a lake, not standing water, so wet bare ground gets half.
- `sheen_snow = 1.0`, times `cavity` like all land, so level snow loses about
  15 % of its sheen. The snow and mica glints are unchanged.
