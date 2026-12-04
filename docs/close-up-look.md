# The close-up look below ~64 km (plan)

Status: 2026-12-04. Steps 1–2 done (see "Results"); steps 3–5 open.
Owner decisions: hold ~3×, more dramatic lighting, go on steps 1–2.

## The problem

Zooming in, the terrain looks best at about 0.01 globe radii (~64 km).
Below that it gets worse: the relief flattens, the colours go milky and
the texture smears. The owner does not want a zoom stop. The look below
64 km should be fixed instead.

## What was measured

`PLANETSIM_DEMO=descend` (added with the altimeter) shoots the most rugged
land at 0.04, 0.02, 0.012, 0.008, 0.006 and 0.004 radii. It was run twice
over tropical rock (`PLANETSIM_DEMO_SITE=tropics`): as shipped, and with
relief exaggeration held at its 0.03 value by a temporary switch. Numbers
are taken over the lower half of each frame (the ground). Contrast is the
grey-level standard deviation; detail is the mean edge strength.

| altitude (radii) | km | relief shown | contrast, as shipped | contrast, relief held | detail, as shipped | detail, held |
|---|---|---|---|---|---|---|
| 0.04  | 255 | ~13× | 42.7 | 20.0 | 5.4 | 5.9 |
| 0.02  | 127 | ~11× | 31.8 | 23.6 | 6.0 | 6.8 |
| 0.012 |  76 | ~4.6× | 12.3 | 28.6 | 4.8 | 6.2 |
| 0.008 |  51 | ~2.3× |  8.5 | 29.7 | 4.3 | 5.5 |
| 0.006 |  38 | ~1.3× |  8.4 | 35.8 | 4.0 | 6.6 |
| 0.004 |  25 | 1×    |  9.0 | 37.3 | 3.6 | 6.9 |

The two runs landed on different sites (the sim had moved on), so compare
the trends down each column, not values across columns. As shipped,
contrast falls almost five times on the way down. With the relief held, it
rises.

## Causes, most important first

1. **Relief decays to true scale.** `shown_exaggeration` (`camera.rs`)
   eases from the full knob at 0.03 to 1× at the floor (commit 3bc6077, so
   the focus patch would match the globe and heights would "read by their
   surroundings"). At 1×, slopes on a 6371 km planet are a few degrees.
   Lambert shading barely changes across them, so the lighting goes flat.
   This drives most of the loss in both lighting and texture.
2. **Light balance.** In lit mode (day/night off) the ambient term is 0.3
   (`effects.rs`, `camera.w`) and the close-up sun sits 25° above the
   horizon (`LOW_SUN_DEG`). On nearly flat ground, sunlit and shaded
   slopes differ little against that ambient, and there are no cast
   shadows. Together these give the milky look.
3. **Bump halved on the near field.** Below 0.06 the near-field rings take
   over and the pixel bump drops to 40 % (`globe.wgsl`, `select(1.0, 0.4,
   g.near.w < 0.0)`), on the grounds that geometry carries the relief. At
   1× it doesn't, so fine shading goes too.
4. **Colour has no structure under one cell.** Ground colour comes from
   per-cell attributes blended across cells hundreds of km wide. Only the
   `ground_detail` bands (to ~100 m) add pattern, at low amplitude, so at
   25 km one cell fills the view as one beige wash.
5. **The patch seam.** Below 0.015 the focus patch shows as a faintly
   different square. With relief held, its edge stands off the globe with
   a dark gap, and a dark straight line shows at 0.012–0.006 in the
   snow-covered run. The patch's own fine relief also looks spiky once
   exaggerated (its erosion is simulated at true scale).

## The plan

Each step is small, viewer-only and checked with the descend demo plus the
contrast table above (run as shipped, then with the change).

### Step 1: keep exaggeration close up, split by scale

- Stop the decay to 1×. Close up, hold a floor at about the value at
  0.01 (~3× at the default knob). That's the look the owner picked.
- Make exaggeration depend on scale: cell-scale relief (the sim's
  heights) gets the full shown value; sub-cell detail (near-field fractal,
  patch relief) gets less, easing toward 1× for wavelengths under a few km.
  Big shapes stay readable and small ones stay natural. This also fixes
  the spiky patch.
- Where: `shown_exaggeration` (one more output: the detail scale),
  `nearfield.rs` detail height, `patch.wesl` relief (already takes `w`;
  add the detail share), and the camera's ground clearance (already uses
  `shown_exaggeration`).
- Check: contrast at 0.004 within ~20 % of 0.01; no change above 0.03.

### Step 2: light for low, close views

- Close up in lit mode, ease the ambient from 0.3 down to ~0.12 and the sun
  from 25° to ~15–18°, with `closeness`. Long, low light reads relief.
- Undo the 40 % bump cut on the near field once step 1 gives geometry real
  slope, or scale it by the detail share from step 1.
- Add a cheap cavity / ambient-occlusion term from the near-field
  heights (it's in the fractal-LOD plan under "Directional detail and
  cavity"; this is the first use).
- Later, optional: horizon-map shadows on the near field (march the sun
  direction across the ring heights once per publish).
- Check: shaded slopes at least ~2× darker than lit ones at 0.004.

### Step 3: texture below one cell

- Raise the amplitude of the `near`, `close` and `poly` bands in
  `ground_detail` as the footprint shrinks, so contrast in the pattern
  holds as colour per pixel loses its cell variation.
- Tie colour to the detail relief: rock on steep near-field slopes, finer
  sediment in hollows (the `steep` term exists; drive it from the
  near-field slope, not only the pixel bump).
- Check: detail (edge strength) at 0.004 at least the 0.02 value.

### Step 4: hide the patch seam

- Fade the patch in from the near-field heights and blend its outer ~8 %
  into the ring detail, as `fractal-lod-and-landforms.md` ("The focus
  patch takes over") already plans; drop the skirts and dark gap.
- Match its albedo contrast to the globe's at the rim.
- The patch is planetsim-24's code: coordinate first.

### Step 5: keep it from regressing

- Make the descend demo print the contrast and detail numbers into
  `out/viewer.jsonl` with each shot, so a later change that flattens the
  close-up shows up as numbers, not only by eye.

## Not in this plan

The long-term answer is the fractal LOD tiles with banded detail
(`fractal-lod-and-landforms.md`). These steps make today's near field and
patch look right and carry over to the tiles: scale-split exaggeration,
the light balance and the band contrast apply unchanged there.

## Results of steps 1–2

As built: relief held from 0.01 down; sub-cell detail eased to
`shown^0.8` at the floor (0.5 left 25 km soft; 0.8 isn't spiky); lit-mode
ambient eases 0.3 → 0.1 with closeness; close-up sun 25° → 16°; near-field
pixel bump 40 % → 70 %. Same descend demo, tropics, ground half:

| altitude | contrast before | after | detail before | after |
|---|---|---|---|---|
| 0.04  | 42.7 | 37.6 | 5.4 | 17.2 |
| 0.02  | 31.8 | 41.4 | 6.0 | 23.7 |
| 0.012 | 12.3 | 35.9 | 4.8 | 23.3 |
| 0.008 |  8.5 | 34.1 | 4.3 | 19.3 |
| 0.006 |  8.4 | 32.2 | 4.0 | 14.9 |
| 0.004 |  9.0 | 24.4 | 3.6 |  9.1 |

Still to do at 25 km: the patch square shows as a crisper block, and the
foreground beyond it is soft (steps 3 and 4).

## Owner decisions (asked)

1. Close-up exaggeration floor: hold the ~3× look from 64 km (recommended),
   or another value, or a knob?
2. Lit mode close up: lower ambient and lower sun (darker shadows, more
   drama), or keep today's brightness?
3. Order: steps 1–2 first (biggest change, small code), then 3, then 4
   with planetsim-24.
