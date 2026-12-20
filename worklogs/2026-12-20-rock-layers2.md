# Rock layers that hold together (2026-12-20)

Branch `rock-layers2`, from master `37957e9`. Follows
[2026-12-20-rock-bands.md](2026-12-20-rock-bands.md).

**Result: films are fewer and no column is thicker than its crust, but
neighbouring cells agree no more often than before. Colour bands are still
not possible.**

## Part A: sediment to rock

Measured before changing anything (seed 1, level 7, 300 Myr, 0.5 Myr steps,
temporary code, not committed):

- Neighbouring cells that both turn sediment to rock choose different rocks in
  7.8 % of pairs; with nearly equal conditions (1 C, 0.1 m rain, 100 m height,
  same side of the sea) in 0.6 %. Hard cut-offs do not scramble neighbours.
- A particle gets two or more rocks within one step in 8.1 % of its deposits,
  and a rock other than its last sediment in 8.7 %. So the flicker in time is
  real, and it does leave films.

Change: `columns::deposit_layer` (sediment and lava). A deposit joins a layer
of its own rock lying under less than `formation_m` = 100 m of other rock. The
cut-offs of `lithify_material` moved to `[sediment]` in `strata.toml`.
Chosen because it handles flicker within a step, between steps, and lava taking
turns with sediment, with one rule in metres. No sideways smoothing: the 0.6 %
above leaves nothing for it to mend.

It removed films but did not raise agreement, so films are not the main cause.

## Part B: the column's base

Nothing told the columns about lost crust (confirmed in the code): 1.9-2.3 % of
continental area had columns thicker than the crust at 300 Myr.
`columns::trim_column_base` runs after each plate tick: what exceeds the
particle's crust thickness goes from the lowest layers, counted as
`base_lost_m3`. The implicit basement goes first, so a column with basement left
loses nothing. Crust that flows sideways is treated as lost at the base; its
layers are not moved to neighbours.

## Before and after

`rock_bands`, level 7; seeds 1, 2, 3. Layers of 10 m or more unless noted.

| | 300 Myr before | 300 after | 600 before | 600 after |
|---|---|---|---|---|
| Same sequence, % | 32.3, 31.2, 31.7 | 31.3, 32.2, 31.9 | 28.1, 27.6, 30.9 | 28.1, 28.8, 30.1 |
| Same, without pairs of bare basement, % | 22.1, 22.4, 22.5 | 20.9, 23.2, 22.4 | 18.9, 19.5, 18.9 | 18.9, 20.3, 19.1 |
| Patch, median km | 115, 118, 115 | 114, 119, 115 | 111, 110, 112 | 110, 110, 111 |
| Distinct sequences | 3936, 3669, 3876 | 4566, 3901, 4351 | 3988, 3929, 3657 | 4382, 3996, 3851 |
| Layers per column (all), 90th percentile | 24, 23, 24 | 19, 18, 19 | 24, 23, 23 | 18, 18, 17 |
| Thickest column, km | 568, 832, 575 | 72, 75, 75 | 2910, 1274, 824 | 75, 75, 71 |
| Area over 20 km, % | 6.7, 7.5, 7.7 | 6.1, 6.8, 6.9 | 8.7, 11.3, 9.4 | 7.2, 8.9, 7.9 |
| Thicker than its crust, % | 1.9, 1.9, 2.3 | 0, 0, 0 | 2.9, 3.7, 3.3 | 0, 0, 0 |
| Land that could show level bands, % | 0.9, 1.4, 0.8 | 0.9, 1.4, 1.1 | 0.6, 0.6, 0.5 | 0.5, 0.7, 0.5 |

The last row: two or more colours, dip <= 10 degrees, half the neighbours alike.
"Without bare basement" is (same - both bare) / (100 - both bare).

With `formation_m = 1000` (and part B) at 300 Myr: same 34.2, 34.6, 34.5 %;
without basement 24.1, 25.9, 25.0 %; bands 0.9, 1.5, 1.1 %. Not adopted.

## Worlds and speed

`baseline check 6 300`, means over seeds 1-3, before -> after: land 19.9 ->
19.9 %, ice 7.9 -> 7.5 %, land height 99th percentile 3268 -> 3283 m, land
biomass 0.44 -> 0.28 (one run each; cause not looked into). Temperature fields
at the end: before end.climate.temp_mean_c 11.6656; after end.climate.temp_mean_c 11.9879.
Per-seed values were not read out.

Speed, release, queue held, `bench_world 7 1 100` (whole run, world creation
included), alternating: 161.4, 157.2, 169.6 s before; 166.1, 164.5, 175.3 s
after: about 4 % slower. Not profiled by part.

### Land biomass, checked again by the coordinator

Level 6, seeds 1-6, to 500 Myr (`baseline check`, fast profile, values per
seed printed by a temporary edit).

| Land biomass, seeds 1-6 | before | after |
|---|---|---|
| 300 Myr | 0.29 0.40 0.62 0.33 0.22 0.59 (mean 0.41) | 0.21 0.19 0.44 0.37 0.30 0.54 (0.34) |
| 500 Myr | 0.29 0.65 0.81 0.58 0.24 0.69 (mean 0.54) | 0.20 0.56 0.61 0.60 0.28 0.70 (0.49) |

Seeds 1-3 end lower, 4-6 slightly higher: the fall by a third was mostly the
choice of seeds. The mean change at 500 Myr (-0.05) is about 1.4 standard
errors, so a small real loss is neither shown nor ruled out.

## Checks

`lint` exit 0; `ftest-all` exit 0, pulse included, first run. New unit
tests in `sim`'s `columns` module cover flicker, lasting change at half the
step (within 1 %), base loss, and column within crust with the budget closed.

## Open

- What still scrambles the sequences. Not tested here: the earlier worklog's
  switch-off runs point to where and when sediment and lava are laid, and
  collision stacking.
- Columns over 20 km remain (lava piles inside thick crust). Real rock that
  deep is metamorphosed; turning it into basement below some depth would fit.
- Beds dip over 10 degrees on most land, which alone rules out level bands there.
- Other callers of `push_rock_layer` (craters, collision stacking) are unchanged.

## Decisions for review

- **`formation_m = 100`** in `strata.toml`; 0 gives a new layer each time.
- **Lava follows the same rule as sediment**, so basalt can join a bed under
  up to 100 m of sediment. The fine order of beds inside that is lost.
- **Flowed crust counts as lost at the base**, not moved to neighbours.
