# Step 10: owner play feedback on a84b2242916b (2026-12-13, ~00:15–00:35)

Relayed by the coordinator. Copy this file and the screenshot into the port-0c worktree's
`worklogs/img/`, commit them, and answer each point in the worklog.

## A. Smooth, stable coastlines

The water-land line wiggles as the camera moves and as the land moves. It is a series
of angles instead of a smooth curve. The owner likes that the coasts are no longer
hex-shaped; keep that.

Likely causes:
- Land or water is decided per vertex, with elevation interpolated linearly across mesh
  triangles, so the line follows triangle edges.
- The mesh or detail level changes with the camera.

Fix:
- Decide land or water per pixel, either from a smoothly filtered (bicubic or similar)
  elevation or from a baked signed-distance coast texture. Sample it the same way at
  every detail level, so the line is a smooth curve that stays put.
- Temporal smoothing of elevation in the app (`sim_bridge/smooth.rs`) may stop the
  wiggle when the land moves.
- Prefer baked textures over expensive per-pixel noise (owner preference).
- Do the same for the ice and snow edges' stair-steps if it falls out cheaply.

## B. Cliff texture stretch

Screenshot: `owner-cliff-stretch-2026-12-13.png`, next to this file. It is a close-up of
a tall, steep coastal cliff. The rock texture is smeared into long vertical streaks down
the face: top-down projected texture coordinates stretch on steep slopes. The waterline
at its foot is jagged (see A).

Fix:
- Use triplanar (or slope-aware) sampling of the baked ground textures, blended by the
  surface normal, so steep faces get unstretched texture.
- Also check whether the cliff is physically too tall or too sheer for one cell step: a
  height jump between neighbouring cells drawn as a wall. If so, note it for the tuning
  step. Do not tune here.

## C. Relief exaggeration close up

"We need to bump relief exaggeration at low elevation. That was max, and it was about
right; less looks way off."

Meaning: close to the ground (low camera altitude), the owner pushed the relief key (=)
to the maximum, `Exaggeration` 200 (app/src/input/mod.rs). That looked about right; the
default (15) and anything lower look far too flat close up.

How the code shapes it today (app/src/input/camera.rs):
- `shown_exaggeration` decays geometrically from the regional value toward true scale
  between `CLOSE_ALTITUDE` (0.03) and the floor, and holds below `RELIEF_HOLD_ALTITUDE`
  (0.01).
- At the default knob it holds at about 3×, the look picked before the port in
  docs/deprecated/close-up-look.md.
- After the port the terrain is smoother (finer cells, particle crust, smoothing), so 3×
  now reads flat. At the 200 maximum it holds at roughly 8× (200^0.4).

Fix:
- Make the close-up relief its own setting, separate from the globe and regional value,
  and default it to what the owner saw at max (measure the actual shown value at the
  hold altitude with base 200).
- Raise the key's range so the owner can go higher still.
- Keep the globe view near true scale.
- Settings go in data (TOML) per the repo's rules. Keep `detail_share` and
  `DETAIL_EXPONENT` in step so fine detail doesn't turn spiky.
- Record the old and new values in the worklog as a decision for review.

## Checks

Confirm A, B and C with screenshots at two zoom levels and while orbiting. Then publish
the play build first and report the id.

## C, refined (owner, 2026-12-13 ~00:55): the relief curve is wrong at both ends

Two screenshots of the same spot at the same sim time, from different camera altitudes:
- `owner-relief-129km-2026-12-13.png` (altitude 129 km): FAR TOO MUCH relief. The
  mountains are thin, spiky needles hundreds of km tall-looking, with vertical streaky
  walls (also see B).
- `owner-relief-25km-2026-12-13.png` (altitude 25.5 km, the camera floor): boring. The
  ground is almost flat with faint texture ripples, and the distant mountains are tiny
  bumps on the horizon.

Owner: "too much relief at elevation, boring at minimum."

So the peak of `shown_exaggeration` at regional and mid zoom is too high, and the decay
toward the floor is too strong. Make the curve much flatter:
- Lower the mid and regional value.
- Raise the close-up value (part C above: about what base 200 gave at the floor).
- Keep the globe view near true scale.

Measure the shown exaggeration across the altitude range before and after, and put a
small table in the worklog. Confirm with screenshots of one spot at 25, 60, 130 and
500 km altitude.

Owner, a few minutes later: "it seems best around 100 km." Use the shown exaggeration at
about 100 km altitude (with the owner's current knob) as the target. Hold roughly that
value from ~100 km down to the 25 km floor, instead of decaying, and ease down toward
true scale above it, toward the globe view. Record the value you picked.

Owner, on why the floor view is boring: "I think part of it is shrinking relief making the
horizon closing in feel more dramatic, but it's also the loss of detail in the closer,
rolling terrain." Two causes:
1. The relief scale shrinks as the camera descends, so the closing horizon feels like
   losing height. Holding the ~100 km value down to the floor (above) fixes this.
2. The near-field rolling terrain lacks detail: the 25 km shot is smooth with only faint
   ripples. Check:
   - `detail_share` and `DETAIL_EXPONENT` (camera.rs), which shrink sub-cell detail below
     `RELIEF_HOLD_ALTITUDE`; relax them so near detail keeps its share.
   - Whether the near-field fractal and rock- and landform-gated detail still get
     their inputs after the port (crates/sim/src/detail.rs; rock, landform, regolith and
     roughness fields reaching the app). A missing or zeroed input would flatten it.
   - Whether the detail octaves reach a fine enough scale at 25 km.
   Rolling hills, valleys and ridgelets should read in the near field. Keep using baked
   textures, not costly per-pixel noise. Compare screenshots at 25 km before and after.
