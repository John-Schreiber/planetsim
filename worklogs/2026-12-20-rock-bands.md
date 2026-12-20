# Can the rock layers carry colour bands? (2026-12-20)

Branch `rock-bands`, from master `5035650`. A measurement only: one new
example, `crates/sim/examples/rock_bands.rs`; no library, app or shader change.

**Answer: not yet.** The design fits the layers a world starts with, but
within 100 Myr the sim breaks up the sequences. Even the starting layers are
too thick for the relief to cut.

## Tables

Level 7 (cells about 72 km), seeds 1, 2, 3 (given in that order), steps of
0.5 Myr, shares of land area. "Layers" below are 10 m or thicker unless noted.

| | 0 Myr | 100 Myr | 300 Myr | 600 Myr |
|---|---|---|---|---|
| Neighbours with the same sequence, % | 85, 85, 84 | 39, 38, 42 | 32, 31, 32 | 28, 28, 31 |
| Same but for missing top layers, % | 2, 2, 3 | 11, 14, 12 | 11, 12, 10 | 10, 10, 9 |
| Same but for missing bottom layers, % | 1, 2, 1 | 7, 6, 6 | 7, 8, 8 | 8, 8, 7 |
| One of the two is bare basement, % | 2, 1, 2 | 22, 21, 21 | 24, 23, 24 | 25, 24, 27 |
| Different, % | 10, 11, 11 | 20, 21, 18 | 26, 26, 26 | 29, 30, 26 |
| Patch of one sequence, median km across | 928, 892, 893 | 136, 141, 171 | 115, 118, 115 | 111, 110, 112 |
| Distinct sequences | 95, 106, 102 | 2816, 2636, 2331 | 3936, 3669, 3876 | 3988, 3929, 3657 |
| Sequences covering 90 % of the land | 54, 55, 56 | 896, 686, 474 | 1483, 1302, 1569 | 1756, 1916, 1524 |

With every layer counted, however thin, 300 and 600 Myr have 23-27 % same and
5600-6600 sequences. Keyed by the top three layers only, 44-70 sequences cover
90 % of the land, but just 33-38 % of neighbours agree. At 300-600 Myr, 10-15 %
of neighbour pairs agree only because both are bare basement, and 7-8 % because
both read one crust particle.

Colours showing inside a cell (at least 5 % of its area each, colours at least
10 apart in Lab), ranges over the three seeds at 300 and 600 Myr:

| How the beds lie | Land | 1 colour | 2 | 3 or more |
|---|---|---|---|---|
| Follow the cells' ground | all | 80-82 % | 17-18 % | 1.0-1.5 % |
| | dry (< 0.25 m/yr) | 77-80 % | 18-21 % | 1.4-2.0 % |
| | bare (plants < 10 %, loose cover < 50 %) | 86-89 % | 11-13 % | 0.3-0.5 % |
| Level across the cell | all | 79-81 % | 18-19 % | 1.2-1.7 % |
| 3x relief, beds not stretched with it | all | 76-79 % | 20-22 % | 1.2-2.0 % |
| Follow the ground, layers >= 10 m | all | 92-93 % | 7-8 % | 0.3-0.4 % |
| | dry | 91-92 % | 8-9 % | 0.4-0.6 % |
| | bare | 94 % | 5-6 % | 0.2-0.3 % |

Most of the second colours are films: the top layer is under 1 m thick on
12-17 % of the land. Two or more colours from layers >= 10 m, dip of 10 degrees
or less, and at least half the neighbours sharing the sequence (or missing only
its top): **0.5-1.4 % of the land** (bare land 0.4-0.6 %).

| Median, true m | 0 Myr | 300 Myr | 600 Myr |
|---|---|---|---|
| Relief drawn inside a cell (5-95 %) | 25, 47, 26 | 169, 181, 209 | 252, 294, 218 |
| Layers starting in the top 100 m, thickness (all layers) | 165, 163, 156 | 1, 8, 2 | 3, 7, 4 |
| Boundary height above the basement, jump between neighbours | 3, 3, 3 | 390, 12, 276 | 411, 229, 465 |
| Relief inside those same cells | 25, 46, 26 | 56, 65, 107 | 247, 306, 274 |

The jump is between neighbours with one sequence that read different particles;
its 75th percentile is 400-2500 m. The median is 5-30 % of the bands' thickness.

Other findings at 300-600 Myr:

- Beds dip more than 10 degrees on 59-76 % of the land (14 % at 0 Myr, seed 1).
- 19-26 % of the land has no layers. Cover is 1300-2800 m at the median but
  20-26 km at the 90th percentile.
- Colour: materials do differ (dark basalt and schist L 23-27, red shale and
  interbeds L 45-52 with a 32, mudstone 57, limestones 62-79, sandstone 82,
  evaporite 92). The median step between touching layers is 6-27 Lab units, but
  over a quarter of them are below 6: basalt on schist, both dark grey.
- The red ones are nearly gone: red shale and interbeds are 26 % of the cover
  volume at 0 Myr and under 1 % from 300 Myr (seed 1), and at the top of at
  most 1 % of the land.

## Why the sequences break up (read in the code, not tested)

- `Tectonics::merge` (`crates/sim/src/tectonics/particles.rs`) joins two
  particles by thinning A's column and stacking B's thinned column on top: ABC
  and ABC become ABCABC. Collisions stack the loser's layers the same way. A
  material comes back higher up in the sequence on 34-42 % of the land (none at
  0 Myr); alternating deposits can add to that.
- Each step's lithified sediment is one material chosen per particle, so thin
  alternating films build up, and neighbours differ.
- `keep_top_m = 100` protects the top ~100 m from merging, so films stay there.
  It doesn't lose near-surface beds. Columns hold 24 layers at most.

## How measured

- Column of a cell: `World::column_layers_at`, the mapping the drawn bedrock
  uses (dominant particle of the crust node, less what the cell is cut down).
  Neighbouring layers of one material are merged.
- Relief: the sub-cell height the globe draws (`disp_recipe` and `eval_height`
  from `sim-detail`, as in `Globe::surface_height_m_at_f64`), 10 x 10 points a
  cell, without the coast shaping or the blend between cells' roughness.
- The 3x drawing scales heights only. If a band is looked up by true height it
  stretches with the hills, and 3x shows no more layers. The table's "not
  stretched" rows give the other case.
- The basement is taken as schist (continent) or basalt (ocean); granite and
  quartzite bodies are left out.
- Checked: hand-worked cases run at every start (merging, relations, patches,
  colours, quantiles). `ex column -- 5 1 100` and this example print the same
  ten layers for particle 891. Sampled cells' particles lie within one cell
  width of them.

`cargo lint` passes; it has no warnings from the new file.

## Open

- What a fixed particle merge would give is not measured.
- Level 7 only, with 0.5 Myr steps; not the app's own stepping or finer grids.
- Columns of 20 km and more look wrong in their own right.

## Decisions for review

- **Thresholds**: colours count as different from 10 Lab units, a colour shows
  from 5 % of a cell, layers under 10 m count as films. They are constants at
  the top of the example.
- **Recommended order** (nothing built):
  1. Merge particles layer by layer (same material, same place in the sequence:
     thicknesses average) instead of stacking, and gather alternating films into
     one layer or an "interbeds" one. Then rerun this example.
  2. Give thick layers beds of their own for drawing: at 0 Myr, where sequences
     do agree, layers are about 160 m thick against 25-47 m of relief, so only
     0.2-0.6 % of the land shows two colours.
  Reverse by ignoring; the example stays useful either way.
