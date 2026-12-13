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
