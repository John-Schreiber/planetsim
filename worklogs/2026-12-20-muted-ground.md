# Muted greens, less shine on snow and ice (branch `muted-ground`, 2026-12-20)

Owner: matte, realistic, muted land; snow and ice may shine too much as well.

## Change

All values are in `app/assets/relief.toml`.

- **Greens.** `plant_mute` moves the drawn plant colour toward the palette's
  `straw` (dead leaves and litter) at the same lightness, after the pigment
  and the shader's tint by wetness and wood. `plant_mute_wet` is the share of
  it on wet or wooded ground. `palette.toml` is untouched, so the map image,
  the field guide's plants and the palette tests keep their colours.
- **Snow.** `sheen_snow` goes from 1.0 to 0.1. The glints are kept.
- **Sea ice.** It did take the water's shine: the sun glint and the sky's
  reflection, on the wave normals. Both now fade out with the share of ice,
  and the ice gets `sheen_sea_ice` on the level surface with snow's roughness.
  Where there is no ice, every factor is 1, so open water is unchanged.
- Two bench views that run only when named: `sea-ice-orbit`, `sea-ice-38km`.

## Options

| | today | option 1 | option 2 |
|---|---|---|---|
| `plant_mute` | 0 | 0.4 (mild) | **0.65 (clear)** |
| `sheen_snow` | 1.0 | 0.3 | **0.1** |
| `sheen_sea_ice` | water's shine | **0.15** | **0.15** |

Bold is committed. To switch, edit the number and restart the app.

## Measured

Fast build, 1280x720, world L7 S1 400 Myr, a fixed box of ground per view.
Saturation is the mean HSV saturation, top 1 % the luminance (0-255) of the
brightest pixels. The sheets are `out/muted/greens.png` and
`out/muted/snow-ice.png` (not committed).

| view | | mean RGB | saturation | top 1 % |
|---|---|---|---|---|
| green-eye | today | 73 109 61 | 0.44 | 141 |
| | mild | 83 107 65 | 0.39 | 143 |
| | clear | 89 106 68 | 0.36 | 144 |
| green-hover | today | 75 116 61 | 0.47 | 146 |
| | mild | 88 113 66 | 0.42 | 148 |
| | clear | 96 112 69 | 0.38 | 149 |
| forest-38km | today | 107 139 113 | 0.25 | 155 |
| | mild | 118 138 116 | 0.18 | 155 |
| | clear | 124 136 117 | 0.16 | 156 |
| land-hover (snow) | today | 145 150 155 | 0.08 | 235 |
| | snow 0.3 | 143 147 151 | 0.08 | 218 |
| | snow 0.1 | 141 146 151 | 0.08 | 214 |
| land-38km (snow) | today | 179 184 189 | 0.07 | 225 |
| | snow 0.3 | 175 180 186 | 0.07 | 213 |
| | snow 0.1 | 173 179 186 | 0.07 | 211 |
| sea-ice-orbit | today | 177 185 186 | 0.07 | 216 |
| | sea ice 0.15 | 173 182 185 | 0.07 | 199 |
| sea-ice-38km (ice and snow) | today | 167 165 153 | 0.09 | 210 |
| | snow 0.3 | 158 158 150 | 0.07 | 187 |
| | snow 0.1 | 156 157 149 | 0.07 | 178 |

The `globe` view hardly changes (top 1 % 222 to 221): little green shows.

Colour distance (CIE Lab, worked out from the palette, not from pictures)
between wet and dry herbs: 11 today, about 10 in both options. Forest to wet
herbs: 46 today, 41 mild, 39 clear.

Tried and dropped: muting toward neutral grey turned the greens cold and
bluish; greying the shader's wet and dry tint as well brought wet and dry
herbs down to a distance of 2 to 5.

## Checks

With the committed values: `fast-build` and `lint` exit 0; app tests 127 passed, 1 ignored;
`ftest-all` 377 passed, 1 ignored. Nothing failed.

## Open

- Other pigments were only worked out from the palette (a dark-pigment plant
  is 45 from green wet herbs today, 38 mild and 34 clear), not seen in a world.
- Frame times were not measured. The change adds a few multiplications, and
  one specular term where there is sea ice.
- Sea ice is still shaded by the moving water waves and can get whitecaps in
  strong wind (seen in the shader, not changed).
- Shore ice uses `sheen_snow`.

## Decisions for review

The owner chose the first and third from the pictures, 2026-12-20.

- `plant_mute = 0.65`: the clear option looks closest to temperate land from
  the air. Use 0.4 for a greener look, 0 for the old one.
- `plant_mute_wet = 0.75`: dry ground shows more litter, which keeps dry grass
  apart from green. 1 mutes all alike.
- `sheen_snow = 0.1`: fresh snow is mostly diffuse. 0.3 keeps a light gloss
  toward the sun, 1 is the old look.
- `sheen_sea_ice = 0.15`: a little glossier than snow.
