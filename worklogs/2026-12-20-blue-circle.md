# Blue step in a circle (branch `blue-circle`, 2026-12-20)

**Cause.** `globe.wgsl` gave the sunlight's air column the height
`length(p)`. `p` counts from the floating origin, which is the camera, so that
is the distance to the camera, not to the planet's centre. Within one planet
radius it clamps to sea level (gold sunlight at a low sun); farther away it
reads as high above the air (white, unreddened sunlight). The step is where
the distance passes one radius.

**Evidence.** New script `PLANETSIM_DEMO=lowsun`: polar ice, sun about 4° up
at the camera, nine heights.
- The arc shows at 0.70, 0.85 and 1.0 radii, not at 0.5 (all the ground is
  nearer than a radius) nor from 1.3 up (all of it is farther). It follows the
  camera when that moves.
- One run with a temporary switch between the old height, the true shown
  height and sea level: both replacements remove it, with the haze, sky shell,
  aurora and level of detail untouched. Those suspects were therefore not
  switched off one by one.
- At 0.85 radii, going out across the arc, the old code is (2, 5, 9) of 255
  bluer than the new; inside the arc they agree within 1. The owner's
  screenshot had (2, 5, 8).

**Fix.** `sun_light(up, s)`: sea level everywhere. A test fails if
`length(p)` comes back in `globe.wgsl`.

**Colours elsewhere** (old against new, same run, mean of the frame): 0.14 or
less of 255 in every view below 0.5 radii, 99% of pixels within 3 (noon at
0.055 radii, where the sea's waves and other motion differ between shots) or
within 1. Ground farther than a radius changes where the sun is low: that is
the fault itself. The whole planet at 2.9 radii: mean (1.1, 1.5, 2.3) over the
polar view, (1.0, 1.3, 1.8) over a noon site, all toward gold near the
terminator.

## Open

- The roadmap says the circle grows with height. This one does the opposite:
  it appears at the limb at 0.41 radii and shrinks to a point at 1.0. Size and
  colour match the report, and no other ring showed after the fix from 0.03 to
  2.9 radii, but the owner's own view was not repeated.
- Not checked at 4K, nor timed (the change removes a square root).

## Decisions for review

- **True shown height, not sea level** (owner's choice, 2026-12-20, from
  `compare3.png`). The first fix (beb59db) lit everything as at sea level;
  the merged one uses `sun_light(p + g.origin.xyz, s)`, so peaks keep the sun
  a little after the valleys. Against sea level it shifts the low-sun views by
  about 1 of 255 or less on average. Both remove most of the white specks far into
  the night side, which came from the fault. To reverse: `sun_light(up, s)`.
