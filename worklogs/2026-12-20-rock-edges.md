# 2026-12-20: patchy rock boundaries (branch rock-edges)

## Done

- Where rocks meet, each spot of the drawn ground is the dark or the light rock, by a baked pattern
  (`noisetex.rs` `rock_tile`, the life texture's alpha), compared with the light rock's share: bays, tongues and
  outliers, large ones (60 km) whose edges break into small ones (6 km). Fixed to the ground; fades to the blend when
  patches are smaller than a pixel. Knobs `rock_patch_km`, `rock_patch_fine_km`, `rock_patch_contrast` in relief.toml
  (contrast 0 is the old look, and how the "before" pictures were made).
- `sim::ground::ground_cells_drawn` splits the rocks in the blend's reach into those darker and those lighter than
  their mean; `cell_colors_drawn` gives the share and the colour step between them. Drawn only; no sim state.
- Cell record: share in the 16 spare bits, colour step (3 x 8 bits) in one new word (15 to 16 words). Free: 8 bits at
  the end, and the 8 of precipitation that no shader reads.
- Speed: mineral colours turned to linear light once instead of per call; the neighbour search marks cells instead of
  searching a list, with reused buffers; squared distances without an arc cosine.
- Bench views `rocks-*` (site: bare land halfway between dark and light country).

## Measured

Sim thread per world frame, best of 20, second (quieter) round, fast profile, no queue hold, ms:

| | blend before | after (with pairs) | cell colours before | after |
|---|---|---|---|---|
| level 6 | 2.64 | 2.09 | 2.90 | 0.42 |
| level 7 | 26.9 | 12.4 | 8.9 | 2.1 |

"Cell colours after" leaves out the pair colours that the app now also works out. Plain `ground_cells` (no blend) got
slower: 0.94 to 1.18 ms at level 6, 2.4 to 3.6 at level 7.

GPU, opaque pass, 1600x1000, fast profile, not held: +0.15 ms at 350 km, +0.2 at 38 km, hover within noise.

Mean colour (frame middle, of 255), after minus before: globe 0, 1500 km 0.1, 350 km 0.2, 100 km 1.1, 38 km 1.0,
hover 0.2, `green-hover` +3 to +4.

## Open

- `green-hover` stands on one light patch, so it shows that rock and not the mean. Any view smaller than a patch can.
- No picture shows a patch edge from hover height; the closest is 38 km.
- Dark outliers can look like lakes from 100 to 350 km.
- Soil, salt and lake differences between cells are still smooth, cell-sized blobs: they are not rock.
- The sea ice's soft edges do not keep the mean exactly (few floes turn fewer); `patches(.., exact)` would fix it.

## Decisions for review

- Two groups (darker and lighter than the mean), not the two commonest rocks: it keeps the mean for any number of
  rocks. Reverse in `mix_near`.
- The beds' stretch (two to one) is baked into the tile, bent in folds. The cells' strike is not used: turning a tiled
  pattern by a direction that varies over the ground shears it.
- One new word in the cell record, because lightness alone (which would have fitted) loses the rocks' hue.
