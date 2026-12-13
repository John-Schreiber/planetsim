# Owner feedback from play, 2026-12-12 evening

Relayed by the coordinator. Commit this file with your worklog and answer each point there.

1. "looks good except no land and random rendering holes"
2. `owner-plate-soup-2026-12-12.png`, titled "plate soup": no continents. The globe is
   covered in confetti: thousands of tiny pastel cells (yellow, orange, pink, purple,
   green, blue) mixed cell by cell and arranged in east-west latitude bands.
3. "the rendering holes predate the port, too": they are also in 0.2 and master, so
   the cause is in the app's globe or surface rendering.
4. `owner-holes-2026-12-12.png`, titled "holes": close-up with land. There are several
   solid opaque BLACK polygons, hexagon-like and about one coarse cell in size, mostly
   on land and near snow, with sharp edges. There are also jagged white and bright-blue
   slivers along coasts.
5. "they pop in and out": the black holes are intermittent; they appear and vanish
   over time or as the view changes.

Coordinator notes on 5: intermittent black points to something that changes from frame
to frame or update to update, not to a fixed bad cell. Candidates:
- a detail-level tile or chunk swap that draws before its data or texture is uploaded,
  or with a stale or zeroed buffer;
- a per-cell texture or storage buffer rewritten in part while it is being read;
- a NaN that appears only on some sim ticks (for example a field divided by an ice or
  snow amount that passes through zero);
- depth fighting between the terrain and a water, ice or overlay layer.

Check which of these: whether the holes follow camera moves or sim ticks (pause the sim
and orbit the camera, then hold the camera still and let the sim run), and whether they
stay on the same cells.
