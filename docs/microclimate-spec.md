# Microclimate spec: local climate from the leaves down to a metre

*Status: spec, build-free (2026-12-12, branch `microclimate-spec`). Layer 1,
step 3 of [the replan](replan-human-scale.md#layer-1-human-scale-first).
Nothing here is built. It builds on
[growth §3](growth-directions.md#3-amplified-consequences-and-local-weather),
[band 0 §2.6 and §3.5](band0-spec.md#35-microclimate-l1-step-3) and
[band 1 §2.6 and §3.7](band1-spec.md#26-microclimate-µ). Every choice made
without the owner is in §12 with how to reverse it; the worklog is
`worklogs/2026-12-12-microclimate-spec.md`. The constants are a draft in
`crates/sim/data/microclimate.toml`, read by no code yet, and pulled into
this page, never copied.*

**In short.**
- The sim's climate is solved on a coarse level of the tree (the knob
  `numerics.climate_level`) and published onto the leaves (the knob
  `numerics.leaf_level` in 0c; down to `refinement.toml`'s `max_level`
  once 0d refines; sizes in [port plan decisions 1 and 3](port-plan-0c.md#93-decisions-for-review)
  and the refinement file's comments). Bands 0
  and 1 need the climate at 1–100 m. **µ**, the microclimate function, is
  the bridge: a pure function of the sampled leaf climate, the terrain of
  the outer bands at fixed physical scales, the planet constants and, for
  what is *shown*, the view clock.
- It has no sim state and never feeds the sim in layer 1. Its only state
  is the app's view clock (hour, day, season setting) and per-tile caches.
- It splits its outputs in two. **Climatological** outputs (annual mean
  temperature, frost days, moisture, exposure, snow persistence, fog
  frequency, spray, floor light) depend on sim state and terrain only.
  They place life and are computed once per context tile in Rust, the one
  copy the GPU then reads. **Shown** outputs (snow depth in the season
  shown, temperature and fog now) also read the view clock and only
  change the look.
- Every term reads terrain at its own fixed physical scale from the
  camera-independent limit surface, never the drawn mesh, so µ is the
  same at every band and nothing pops as bands hand over. Far bands read
  a leaf-scale aggregate of the same formulas.
- The terms: lapse to the local height, slope and aspect insolation with
  horizon shading, the diurnal and seasonal cycle, cold-air pools and
  the thermal belt, frost hollows and growing season, wind exposure and
  foehn, fog (radiation, cloud immersion, sea fog), snow (fraction, pack,
  melt, drift), soil moisture by topographic position, coastal spray and
  the canopy's floor climate.
- Constants are data (`microclimate.toml`), patched per section by mods.
  Mods can also add **modifiers** (a field of theirs warms or wets a µ
  output) and **life responses** (an order tolerance limited by a µ
  output) without Rust. A new term needs Rust.

## 1. What µ is

### 1.1 The scale gap

| Scale | What holds it | Size on Earth |
|---|---|---|
| Climate solve | coarse view, `numerics.climate_level` 5 ([port plan §3.6](port-plan-0c.md#36-climate-and-its-grid)) | ~290 km |
| Leaf fields | leaves, level 7 in 0c, adaptive to ~level 13 from 0d (`refinement.toml`) | ~72 km → ~1.2 km |
| Band 3–2 terrain | stateless detail functions (D) | 1 km → 100 m |
| Context tile | one sampled input set shared by bands 0 and 1 (`bands.toml` `context_tile_m`) | ~150 m |
| µ grid | nodes of µ's climatology per context tile (`[terrain] grid`) | ~4.7 m |
| Band 0 | baked ground at 65×65 per tile, features below | ~1 m |

The climate a leaf carries is a mean over terrain µ cannot see in the
sim. Everything µ adds is a *difference from the leaf* that the terrain
explains: height above or below the leaf's mean, a slope facing the sun,
a hollow that pools cold air.

### 1.2 Three rules

1. **Relative to the leaf.** µ starts from the leaf climate sampled at the
   point (`Space::sample`, smooth across leaves) and the leaf's sampled
   `core:elevation`, and adds terms. Terms that the sim's climate already
   resolves are not added again (the coastal temperature gradient is the
   climate's job, decision 6).
2. **Fixed physical scales.** Each term reads terrain filtered at the
   scale its physics acts on (`[terrain]`): air temperature feels slopes
   over ~20 m, cold air pools in hollows of 300 m–2 km, drift shelter
   looks 100 m upwind, horizons reach 1 km near and 30 km far. These are
   read from the limit surface (every band octave at full weight,
   [band 1 §4.2](band1-spec.md#42-geometry-octave-fade)) low-passed at
   that scale, so the camera never changes µ.
3. **Climatological vs shown.** An output used to place life (or read by
   a sim rule, later) must not depend on the view clock, the season
   setting or the camera. Toggling winter must not move a tree. Outputs
   that do depend on them are *shown* outputs and only reach the look.

### 1.3 Outputs

Ids are namespaced; they are a **Rust vocabulary** (declared beside the µ
function in `sim-detail`), readable by look bindings (`looks.toml`),
`weather.toml`'s `needs`, modifiers and life responses by id. Until Rust
declares them, this table is their one description; band 0 §2.6 and band
1 §2.6 point here.

| Output | Unit | Kind | Used by | Term |
|---|---|---|---|---|
| `core:local_temperature` | °C | climatological | placement (thermal), look | §3.1–3.4, 3.6 |
| `core:growing_temperature` | °C | climatological | placement (treelines) | §3.5 |
| `core:frost_frequency` | days/yr | climatological | placement (frost) | §3.5 |
| `core:insolation` | W/m² (annual daily mean, shaded) | climatological | placement, look | §3.2 |
| `core:wind_exposure` | multiplier, `[wind] exposure_range` | climatological | placement (wind), motion, drift | §3.6 |
| `core:fog_frequency` | share of days | climatological | placement (fog-fed orders), look | §3.7 |
| `core:snow_persistence` | share of the year | climatological | placement (snow), far bands | §3.8 |
| `core:local_moisture` | 0–1 | climatological | placement (water), wetness | §3.9 |
| `core:wetland` | 0–1 | climatological | materials (peat, mats), placement | §3.9 |
| `core:spray` | 0–1 | climatological | placement (salt), salt crust | §3.10 |
| `core:floor_light` | share of open light | climatological, floor stratum | placement (shade) | §3.11 |
| `core:snow_depth` | m | shown (season) | look, walking (sinks in) | §3.8 |
| `core:temperature_now` | °C | shown (season, hour) | look (frost rime, steam, shimmer) | §3.3 |
| `core:fog` | density 0–1 | shown (hour, weather) | fog in the sky pass | §3.7 |
| `core:snow_fraction` | 0–1 | shown (season, hour) | `weather.toml` rain or snow | §3.8 |

**Strata.** µ is evaluated for two strata: *open* (above or without a
canopy, at `air_height_m`) and *floor* (under the canopy, at
`floor_height_m`, §3.11). Every climatological output exists for both;
the floor stratum differs only where cover is above zero.

### 1.4 Inputs

| Input | Provider | Read |
|---|---|---|
| `core:temperature` (annual mean, 2 m, at the leaf's mean elevation), `core:temperature_amplitude` | F (0c) | per context tile, linear model |
| `core:elevation` | F | per context tile, linear model |
| `core:precipitation`, `core:precipitation_seasonality`, `core:precipitation_phase` (new) | F (0c) | per context tile |
| `core:humidity`, `core:cloud_fraction` | F (0c derived, 0e air shells) | per context tile |
| `core:wind` (10 m, vector), `core:wind_gust` | F (0c) | per context tile |
| `core:soil_moisture`, `core:runoff` | F (0c derived) | per context tile |
| `core:water_temperature`, `core:upwelling`, `core:wave_energy` | F (0c) | per context tile |
| `core:ice` | F (0c cryosphere) | per context tile |
| `core:relief` | refinement signal read as a field | aggregate µ (§5.2) |
| height of the limit surface; shoreline; HAND; upslope area | D (bands 1–3; [band 1 §2.1](band1-spec.md#21-terrain-detail-from-the-outer-bands-d)) | at µ's fixed scales (§2) |
| stand cover, height, openness per layer | O, downscaled ([band 1 §3.5](band1-spec.md#35-life-l1-placeholders-l4)) | floor stratum only (§3.11) |
| solar constant, obliquity, rotation (day length), surface pressure, gravity, star temperature | G (knobs; gravity derived) | per world |
| `atmosphere.lapse_rate` | G (knob, read by name) | per world |
| hour, day index, season setting | the view clock (app) | shown outputs only |
| weather of the day (`weather.toml`) | the weather function | shown outputs only |

The context tile's **linear model** (value and gradient at its centre,
[band 1 §4.5](band1-spec.md#45-inputs-one-tile-context-for-both-bands))
is what µ reads. With leaves ≥ ~1 km and context tiles of 150 m, the
error of the linear model at a tile's edge is below ~0.01 K for a 2 K
change across a leaf, so neighbouring context tiles meet within that
(§5.1).

## 2. Terrain inputs at fixed scales

Computed once per context tile, in Rust, from the limit surface of bands
1–3 with an apron, and cached by context tile key. They depend on terrain
only, so they are recomputed only when the terrain under the tile
changes (the sim's elevation moving by tendencies), at a low rate and
eased.

| Input | Scale | How | Grid |
|---|---|---|---|
| slope, aspect | `insolation_scale_m` (20 m) | gradient of the surface low-passed at 20 m (band 0 octaves excluded) | µ grid |
| horizon angles | near: `horizon_near_m`; far: `horizon_far_m` | march along `horizon_azimuths` directions; near from band 1–3 height, far from band 3+ height on a coarser horizon tile (~2.4 km); max of the two | `horizon_grid` |
| sky view factor (openness) | from the horizon angles | mean of cos² of the horizon elevation over azimuths | `horizon_grid` |
| Sx (shelter), per prevailing direction and averaged over 8 | `sx_dmax_m` (100 m) | largest upwind horizon angle within reach (Winstral et al. 2002) | µ grid |
| depth below surroundings | `tpi_radii_m` (300 m, 2 km) | mean height in a ring minus the point's height; positive in hollows | µ grid |
| closure | 2 km | depth to the spill point of the local depression (priority flood in the apron) over the ring depth: 0 open valley, 1 closed basin | µ grid |
| TWI | band 1 | ln(upslope area / tan β), upslope area as band 1 delivers it | µ grid |
| HAND | band 1 | height above nearest drainage (band 1 `core:hand`) | µ grid |
| shoreline distance, height above sea | `shore_reach_m` | from band 2's shoreline (`core:shoreline`) | µ grid |
| crest drop upwind (foehn) | `foehn_fetch_m` | highest point upwind minus the point's height, along the prevailing wind | horizon tile |

## 3. The terms

Each term lists its inputs, its model with the constants it reads,
whether its result is stored or derived, its cost, how it stays
continuous, and what makes it deterministic. Constants are named by
section and key in `microclimate.toml` (§8).

### 3.1 Lapse to the local height

- **Inputs:** leaf temperature T_leaf and elevation z_leaf (both sampled
  with the same kernel), local height z of the 20 m low-passed surface.
- **Model:** T = T_leaf − Γ · (z − z_leaf), Γ = `atmosphere.lapse_rate`.
  Because T_leaf and z_leaf are sampled with the same kernel, the
  correction is zero where the terrain equals the leaf mean, and band 2–3
  terrain whose detail has zero mean over the leaf leaves the leaf mean
  unchanged.
- **Stored / derived:** derived. **Cost:** one multiply per node.
- **Continuity:** as smooth as `sample` and the limit surface.
- **Determinism:** pure; f32 in a fixed order (§6).

### 3.2 Slope and aspect insolation, shading

- **Inputs:** slope and aspect at 20 m, horizon angles, sky view factor,
  cloud fraction N, surface pressure, solar constant, obliquity, day
  length, star temperature (colour only), latitude.
- **Model:** for each of `[diurnal] year_samples` days and 24 hours (an
  analytic integral over the day where the horizon allows), the direct
  beam on the slope S₀ · τ^m · cos i, where cos i = cos β cos z + sin β
  sin z cos(φ_sun − aspect), zero when the sun is below the horizon angle
  in its azimuth; τ = `clear_transmissivity`, air mass m = (p/p₀) / cos z.
  Diffuse = `diffuse_coeff` · (1 − τ^m) · S₀ cos z, times the sky view
  factor. Clouds: global × (1 − a · N^b), diffuse share `base + gain ·
  N²` (Kasten & Czeplak). `core:insolation` is the annual mean of the
  daily total. The air temperature gain against flat, open ground of the
  same leaf is ΔT_sun = `air_k_per_w_m2` · (1 − albedo) · (Q − Q_flat) /
  (1 + u / `wind_mixing_m_s`).
- **Stored / derived:** derived; horizon angles cached per context tile.
- **Cost:** the horizon march dominates µ: 17² nodes × 16 azimuths × ~24
  steps ≈ 110k height evaluations per context tile near, and a few
  thousand per far horizon tile (§7).
- **Continuity:** horizon and slope come from the surface at fixed
  scales; the sun's path is a smooth function of latitude.
- **Shown counterpart:** the instantaneous sun is the renderer's lighting.
  Within the shadow cascades (to ~1 km) terrain shadows come from shadow
  maps; beyond them, the horizon angles give the shadow of far ridges on
  the bake (a mountain's shadow on a valley at dusk), one texel read.

### 3.3 The diurnal and seasonal cycle

- **Inputs:** T (after 3.1, 3.2, 3.4, 3.6), `temperature_amplitude` A,
  cloud fraction, soil moisture, day length, latitude.
- **Model:** the year loop runs `year_samples` (12) evaluations. Monthly
  mean T_m = T + A · cos(2π (m − m_warm)/12), m_warm the warmest month
  from latitude and hemisphere (the leaf's own phase when 0c provides
  one). The daily range DTR = `dtr_clear_k` · (1 − `dtr_cloud_damp` · N)
  · (1 − `dtr_moist_damp` · w) · (day/24 h)^`dtr_day_exp`. Within a day,
  the Parton–Logan shape: a sine from sunrise to the maximum at
  `tmax_solar_h`, an exponential decay with `night_decay_h` after sunset.
  Day-to-day weather spreads daily means with sd = `base + per_amplitude
  · A`.
- **Stored / derived:** derived. The month means, the DTR and the night
  pool deficit are stored in the context tile's climatology (§7) so the
  GPU can form `temperature_now` for any hour and season.
- **Cost:** 12 iterations per node, ~1.5k flops per node with §3.4–3.8.
- **Continuity:** smooth in every input; in time, see §4.

### 3.4 Cold-air pooling, inversions and the thermal belt

- **Inputs:** depth below surroundings d (300 m and 2 km rings),
  closure c, height above the local floor, wind (10 m) mean and gust
  spread, cloud fraction.
- **Model:** on a clear, calm night the floor of a hollow runs
  `pool_k` · min(d / `inversion_max_m`, 1) · (1 + (`closed_gain` − 1) · c)
  below the slopes, capped at `pool_max_k`. The pool fills to the
  inversion depth min(d, `inversion_max_m`); above the floor the deficit
  falls linearly to zero at the top, and a band at the top is warmer by
  `thermal_belt_k` (the thermal belt). Clear and calm are probabilities:
  P(clear) = 1 − N; P(calm) from a Rayleigh distribution of wind speed
  (Weibull shape 2, Justus et al. 1978) with the leaf's mean speed
  (|wind| plus the gust spread), P(U < `calm_wind_m_s`) = 1 − exp(−π/4 ·
  (u₀/Ū)²). The climatological effect on the daily minimum is deficit ×
  P(clear) × P(calm); on the daily mean, half of that times
  `night_mean_share`.
- **Shown:** at night, with the day's weather clear and calm, the full
  deficit grows from sunset to dawn and decays after sunrise: frost in
  the hollow at dawn while the slopes are clear.
- **Stored / derived:** derived. **Cost:** a few flops per node; d and c
  are terrain inputs (§2).
- **Continuity:** d, c and the wind statistics are smooth; every ramp has
  width `ramp_k`.

### 3.5 Frost hollows, frost days and the growing season

- **Inputs:** the year loop's monthly means, DTR, the pool deficit, the
  synoptic sd.
- **Model:** per month, the expected share of days with T_min below
  `frost_c` is Φ((`frost_c` − T_min,m) / sd), with T_min,m = T_m − DTR/2 −
  pool deficit; summed over the year, `core:frost_frequency`. Frost
  hollows are where pooling, low sky view and calm wind stack. Growing
  days are those with daily mean above `growing_c`, by the same normal
  share; `core:growing_temperature` is the mean temperature over them
  (Körner & Paulsen's treeline variable).
- **Stored / derived:** derived. **Cost:** 12 normal CDFs per node.
- **Continuity:** Φ is smooth; frost days change continuously with every
  input.

### 3.6 Wind exposure, shelter, speed-up and foehn

- **Inputs:** Sx for the prevailing direction and averaged over 8
  directions, curvature and height over the 300 m ring (H/L), the
  enclosure of the valley, wind vector and gusts, roughness (from
  cover, snow, water).
- **Model:** shelter s = clamp(Sx / `sx_full_deg`, 0, 1); exposure =
  (1 − s · (1 − `shelter_min`)) · (1 + ΔS), with crest speed-up ΔS =
  coeff · H/L (`speedup` ridge or escarpment by the profile shape, capped).
  The prevailing direction weighs |v| / (|v| + `variable_wind_m_s`), the
  all-direction mean the rest. In enclosed valleys the wind turns along
  the axis by `valley_steering` × closure. Clamped to `exposure_range`.
  The wind at a height h above roughness z₀ follows the log law from
  `wind_height_m`; z₀ from `[wind] z0`. **Foehn:** on lee slopes with a
  crest drop D > `foehn_min_drop_m` upwind, the annual mean warms by
  `foehn_share` · (g/c_p − Γ) · D, where g/c_p is the dry adiabatic rate
  from the planet's gravity and `cp_air_j_kg_k`.
- **Stored / derived:** derived. **Cost:** Sx is a march of ~10 steps in
  9 directions per node (§7).
- **Continuity:** Sx and H/L are on fixed scales; the direction blend is
  smooth in |v|, so a wind that weakens to variable does not flip the
  sheltered side.

### 3.7 Fog

Three kinds, each a probability per day (climatological) and a density
now (shown):

- **Radiation fog:** on a clear, calm night, fog forms where the night's
  cooling (DTR/2 plus the pool deficit) exceeds the dusk dewpoint
  depression (T − T_d, from humidity by the Magnus form, `magnus`), with a
  ramp of `radiation_ramp_k`. It fills pools first (it is the pool,
  saturated) and lifts `burn_off_h` after sunrise.
- **Cloud immersion:** the cloud base is `lcl_m_per_k` · (T − T_d) above
  the leaf's mean ground; ground up to `immersion_band_m` above it is in
  cloud on days with upslope wind (wind against the slope) and cloud.
  This is the cloud forest's and the misty ridge's fog.
- **Sea fog:** where the leaf's air is warmer than nearby water
  (`water_temperature`; upwelling coasts most) by more than `sea`
  `contrast_k` and humid, fog lies over the sea and reaches inland with
  e-folding `inland_m`, below `top_m`.
- **Output:** `core:fog_frequency` is the share of days with any of them
  (an Earth desert coast like the Namib reaches ~0.3); `core:fog` now is
  the maximum of the three densities (`density`) for the hour and the
  day's weather, and the weather's own `fog` look channel. Under a canopy
  the floor stratum's fog is held longer (lower wind, higher humidity).
- **Stored / derived:** derived. **Cost:** a few flops per node; the
  shown density is recomputed in the "now" pass (§7).
- **Continuity:** all ramps; the "now" layer cross-fades (§4).

### 3.8 Snow: fraction, pack, melt and drift

- **Inputs:** the year loop's monthly temperatures, precipitation with
  its seasonality and phase, insolation on the slope, Sx and crest
  exposure, slope, canopy cover, the leaf's `ice`.
- **Model:**
  - *Fraction:* the share of precipitation falling as snow is a logistic
    in T around `rain_snow_c` with 10–90 % width `rain_snow_width_k`
    (`core:snow_fraction`). The sim's cryosphere uses the same function
    and constants for accumulation (decision 9), so a leaf with ice and
    µ's snow agree on what falls as snow.
  - *Pack:* a hydrological year starting after the warmest month: each
    month adds precipitation × fraction × (1 − `interception` · cover) as
    water, and melts (`ddf_mm_k_day` + `rad_melt_mm_k_day_w` · (1 −
    `snow_albedo`) · I) · degree-days, the degree-days from the month's
    normal spread (Hock's enhanced temperature index). The pack never
    carries more than `carryover_years` of a positive balance: a point
    whose balance stays positive shows a perennial patch (a névé in a
    lee hollow), not a growing glacier; glaciers are the sim's `ice`.
  - *Drift and scour:* above `transport_wind`, the share of the season's
    wind over the threshold (from the Rayleigh distribution) moves snow:
    depth × (1 + `drift_gain` · s) in the lee (Sx > 0) and × (1 − (1 −
    `scour`) · e) on exposed crests. The redistribution is renormalised
    over the context tile's apron so it moves snow rather than making it.
  - *Shedding:* full depth below `shed_slope`[0], none above [1].
  - *Depth:* water / `density_kg_m3`.
- **Outputs:** `core:snow_persistence` (share of the year with a pack),
  climatological; `core:snow_depth` for the season shown. "Median" (the
  default season setting) shows each point's median day: snow where
  persistence is above one half, at the median depth of its snow days.
- **Stored / derived:** derived. The 12 monthly depths are kept in the
  context tile's climatology, so any season (and "running") is an
  interpolation on the GPU.
- **Cost:** part of the year loop.
- **Continuity:** smooth in every input; the season setting cross-fades
  over `[mosaic] blend_s` (bands.toml). Avalanche paths remain band 1's
  feature and mosaic; their start zones read `avalanche_slope`.

### 3.9 Soil moisture by topographic position

- **Inputs:** leaf `soil_moisture`, TWI, HAND, slope, the insolation
  difference, the floor stratum's evaporation.
- **Model:** local = leaf + `twi_gain` · (TWI − `twi_ref`) − 
  `sun_dry_per_w_m2` · (Q − Q_flat), plus a waterlogged ramp toward 1
  below `hand_wet_m` (width `hand_width_m`), clamped 0–1.
  `core:wetland` is the share where local moisture is near 1 on slopes
  below `wetland_slope` (bogs, fens, mat flats). The leaf's value is read
  as the value at a typical point (`twi_ref`), a fixed constant, not a
  per-tile mean: a mean over each context tile would differ between
  neighbours and show as a seam. The cost is that µ's moisture does not
  average exactly to the leaf's; life placement renormalises biomass to
  the region anyway.
- **Stored / derived:** derived. **Cost:** a few flops.
- **Continuity:** TWI and HAND at band 1 resolution, fixed per context
  tile key.

### 3.10 Coastal spray

- **Inputs:** distance to the shoreline d, height above the sea h, wave
  power, the onshore share of the wind.
- **Model:** spray = min(1, sqrt(P / `wave_ref_w_m`)) · onshore ·
  e^(−d/`distance_m`) · e^(−h/`height_m`), zero below `onshore_min`.
  Drives salt-tolerant placement, wind-pruned crowns (with exposure) and
  a salt crust look on rock.
- **Stored / derived:** derived. **Cost:** trivial.
- **Continuity:** a coast flip is a timestamped discrete change, eased
  ([replan pacing rule 4](replan-human-scale.md)); band 2's shoreline
  moves smoothly between flips.

### 3.11 The canopy's floor climate

- **Inputs:** cover c, height h and openness o of the canopy layer, from
  the downscaled stand density (the expected cover, never the drawn
  instances), the open-stratum outputs.
- **Model:** LAI = `lai_closed` · c · (1 − o); `floor_light` =
  e^(−`extinction` · LAI) (a share of the open insolation). Daily maximum
  + `tmax_offset_k` · c, minimum + `tmin_offset_k` · c (De Frenne et al.
  2019); wind at `floor_height_m` from the canopy profile with
  `wind_attenuation`; snowfall less `interception` · c; radiation fog and
  pools held longer. The floor stratum's frost days, moisture and snow
  follow from those through the same terms.
- **Order of evaluation:** open-stratum µ places the canopy layer (the
  tallest layer of each place); its cover gives the floor stratum, which
  places understory and floor orders. One pass, no iteration, so there is
  no loop between life and µ (decision 5).
- **Stored / derived:** derived, per placement cell after canopy
  placement. **Cost:** a few flops per node.
- **Continuity:** cover changes by tendencies and the band 1 grow margin;
  the floor follows smoothly.

### 3.12 Modifiers

A `[[modifier]]` row names a field (Rust or data, a mod's included), a
climatological output, an operation and a ramp, and changes that output
per context tile. A mod's `hot_springs:heat` can warm and fog the ground
around its springs with no Rust; at most `[settings] max_modifiers` per
context tile. This is the µ counterpart of band 0's look bindings
(band 0 decision 18). Modifiers apply before life responses, so they
reach placement.

```toml
{{#include ../crates/sim/data/microclimate.toml:modifier_example}}
```

## 4. Time: sim time and the view clock

Two clocks, as in [band 1 §5.4](band1-spec.md#54-time):

- **Presentation time** (sim time, one tick behind and interpolated)
  drives every leaf field µ reads. Climatological outputs depend on it
  and on terrain only. As fields move by tendencies, a context tile's
  climatology is recomputed when its inputs have moved more than
  `[view] rebake_tolerance`, at most `rebake_per_s` tiles a wall second
  (nearest first), and cross-faded over `[mosaic] blend_s`. At play speed
  a climate shift therefore reads as snowlines and treelines easing, not
  stepping.
- **The view clock** is wall time: the app's `DayNight` resource
  (`app/src/input/camera.rs`), which already sweeps the sun once per
  `day_seconds` and the seasons once per `year_days`. Hour, day index and
  season for every shown output come from it, at every band, so the
  globe's terminator and band 0's dawn fog agree. The season setting
  (band 0 decision 3) is a mode of the same clock: "median" (default),
  "summer", "winter" or "running" (follow `DayNight`'s year). The day
  index keys the weather function's daily draw, so the weather changes
  per view day, not per sim tick.
- **The "now" layer** (temperature now, fog now, snow fraction now) is
  updated every `now_update_s` wall seconds and cross-faded, so dawn fog
  lifts smoothly. The season's snow depth interpolates the stored
  monthly depths.
- **Pinned by events.** A storm or eruption event in progress overrides
  the day's weather ([band 0 §2.7](band0-spec.md#27-events-e)); a burn
  or blowdown mark changes cover, so the floor stratum follows it.

The view clock is app state: saved with the view, not with the world,
never read by the sim. Benches and scene presets set it explicitly.

## 5. Continuity across bands

### 5.1 Bands 0–3: one function, filtered

- µ is evaluated on its own grid keyed to the context tile, not to
  render tiles, and from terrain at fixed scales, so band 0 and band 1
  tiles read the same values at the same place.
- Shared edge nodes of neighbouring context tiles are the same world
  positions and the same terrain, so they agree up to the linear-model
  difference of the leaf fields (§1.4, below ~0.01 K on ≥ 1 km leaves).
  A test walks long paths across context tiles and checks it.
- Bakes read µ by bilinear interpolation. Coarser bakes (band 2's
  ~10–20 m texels) take the filtered (area-mean) value, as feature
  functions do ([band 1 §4.3](band1-spec.md#43-the-bake-prefiltered-so-it-doesnt-alias)).
- Nothing in µ has a hard threshold: every switch is a ramp with a width
  in the file, so a small input change makes a small output change.
- Small features below µ's scales (snow in a grike, frost on one boulder's
  shaded side) are band 0's feature functions, reading µ's outputs as
  inputs; they fade with the octaves they belong to.

### 5.2 Band 4 and out: the aggregate µ

The globe at band 4+ draws leaves, not context tiles. If it coloured snow
by the leaf's mean temperature while band 2–3 showed µ's snow, the snow
cover would change as the camera rises. So the far bands read an
**aggregate µ** per leaf: the same terms applied to the leaf's height
distribution, taken as normal with mean `core:elevation` and sd
`core:relief` / 4. Snow cover is then the share of the leaf above the
local snowline, Φ((z̄ − z_snow) / σ); a tree cover limit is the share
below the treeline, likewise. Band 3 → 4 cross-fades the filtered
pointwise µ into the aggregate over the band handover, as instances
pass cover to the canopy texture. The aggregate is a derived render
field (`core:snow_cover`, `core:treeline_share`) computed per leaf by
the app's reader (§10).

## 6. Determinism and the twin

- **No sim feedback in layer 1.** The sim never reads µ, so µ cannot
  change the sim's results or its cross-platform hash.
- **One copy of the climatology.** Climatological outputs are computed
  in Rust on worker threads per context tile and uploaded to the GPU as
  a small texture; the GPU never recomputes them. So placement (CPU,
  band 0 decision 5) and the drawn look use bit-identical values, and
  there is no GPU/CPU threshold mismatch to flip a tree.
- **Platform independence:** f32 in a fixed operation order, and
  transcendental functions from the deterministic math the sim uses for
  its cross-platform hash (DESIGN 17), so placement is the same on
  Windows and Linux. A test hashes the climatology of the reference
  scene presets.
- **The shown outputs** run on the GPU (WGSL, with constants from the
  loaded tables as buffers, band 0 §4.6) with a Rust twin for the few
  places that need them on the CPU (the walker sinking into snow,
  picking "frost" in the field guide). They are compared within a
  tolerance, not exactly.
- **No randomness.** µ draws no random numbers. The weather of the day
  is the weather function's seeded draw (region key, view day index).
- **No camera input.** Only which context tiles exist depends on the
  camera.

## 7. Cost

Per context tile (150 m, Earth), measured by estimate, to be priced by
the band 0 bench:

| Part | Work | Where | When |
|---|---|---|---|
| Terrain inputs (§2) | horizon: 17² × 16 × ~24 ≈ 110k height evaluations (~150 flops each, ~17 MFLOP); Sx, rings, TWI, HAND: ~5 MFLOP | Rust, workers | on creation; on terrain change |
| Far horizon | 9² × 16 × ~40 per ~2.4 km horizon tile (~250 context tiles share one) | Rust, workers | on creation |
| Climatology (§3) | 33² nodes × ~1.5k flops ≈ 1.6 MFLOP | Rust, workers | on creation; on `rebake_tolerance` |
| Upload | 33² × ~24 channels × f16 ≈ 52 KB + horizon 17² × 16 × u8 ≈ 4.6 KB | GPU | on change |
| "Now" layer | 17² per context tile, a few dozen flops | GPU compute | every `now_update_s` |

- **Steady state:** walking makes a new context tile every ~100 s; the
  hover view flying at 50 m/s makes a row of ~14 every 3 s, ~0.3 s of
  worker time per 3 s. A full rebake at a climate shift is capped by
  `rebake_per_s`.
- **Start-up:** ~200 context tiles ≈ 2–4 s of worker time on 8 workers;
  the aggregate µ (§5.2) draws until they arrive, eased in.
- **Memory:** ~200 × 57 KB ≈ 11 MB on the GPU; the terrain cache on the
  CPU is about the same.
- **Frame:** the GPU work per frame is the "now" pass (well under 0.1 ms)
  and the bake's reads of the µ texture (inside band 0's 2.5 ms ground
  shading line).

## 8. Data: `microclimate.toml`

The schema:

```toml
{{#include ../crates/sim/data/microclimate.toml:schema}}
```

The values, each with its Earth source:

```toml
{{#include ../crates/sim/data/microclimate.toml:values}}
```

`[snow]`'s drift keys moved here from `detail.toml` (band 1 §7 proposed
it). `weather.toml`'s rain and snow rows now read `snow_fraction` instead
of a copy of the 1 °C threshold.

## 9. Rust, TOML and Luau

The owner's rules ([band 0 §5](band0-spec.md#5-rust-data-and-luau)): Rust
for what runs per sample, node or pixel and for vocabularies; TOML for
coefficients and tables; Luau once per order, event or era; everything a
mod might change loads in release builds.

| Part | Rust | Data (TOML) | Luau | A mod can add without Rust |
|---|---|---|---|---|
| Terms (§3) | each term, the year loop, the terrain inputs at fixed scales, the WGSL "now" pass, the twin | `microclimate.toml` sections | — | retuned constants (a `[[patch]]` per section) |
| Outputs | the output vocabulary (§1.3), strata | — | — | — (a new output is a new term: "needs Rust") |
| Modifiers | applying them per context tile | `[[modifier]]` rows | writing the data fields they read (per event or era) | a field of theirs that warms, cools, wets, dries or fogs |
| Life responses | the curves (`gaussian`, `limit`), the downscaling | `[[life_response]]` rows | per-order tolerances (frost, salt, wind, shade, snow), once at order birth, from traits (`looks.luau` or a life rule) | an order tolerance of theirs limited by an existing output |
| Look | bake channels | `looks.toml` bindings on µ outputs | — | a look on any µ output (moss glowing where fog is frequent) |
| Weather | the weather function | `weather.toml` `needs` on µ outputs | — | a weather type keyed to µ outputs |
| View clock | `DayNight`, season modes | `[view]` | — | — |

**Placement:** the µ function, its twin and the terrain inputs go in
`sim-detail` with the band 0 and band 1 functions (band 0 decision 6).
The rain–snow partition is one function in `sim-core`, used by the
cryosphere and µ, reading `[snow]` (decision 9).

**Checker:** every section has all its keys; every modifier and life
response names an existing output (climatological only) and field or
stat; `rain_snow_c` is read by both the cryosphere and µ (no copy
elsewhere: `weather.toml` may not compare `local_temperature` against a
number within `rain_snow_width_k` of it).

## 10. What µ forces on 0c, 0d, 0e and on life placement

**0c (the port):**
- **Definitions, written in each field's declaration:** `core:temperature`
  is the annual mean air temperature at `air_height_m`, at the leaf's
  mean `core:elevation`; `core:wind` is the mean vector at
  `wind_height_m` over open ground. µ's lapse correction relies on the
  first.
- **Fields already planned** ([port plan §3.6](port-plan-0c.md#36-climate-and-its-grid),
  band 0 §3.1, band 1 §3.3): `temperature_amplitude`, `humidity`,
  `cloud_fraction`, `soil_moisture`, `precipitation_seasonality`,
  `wave_energy`, `wind_gust`. µ needs all of them; none needs new stored
  state.
- **New, derived:** `core:precipitation_phase` (the month of the wettest
  season relative to the warmest: summer monsoon vs Mediterranean winter
  rain), beside `precipitation_seasonality`. Until it exists µ takes
  precipitation as even through the year.
- **The cryosphere's snow fraction** uses µ's partition and `[snow]`
  constants (decision 9), so the sim's ice and µ's snow agree.
- **Render fields** `core:snow_cover` and `core:treeline_share` (the
  aggregate µ, §5.2) replace the temperature threshold the globe uses for
  seasonal snow. They are app-side derived readers; the sim doesn't
  read them.

**0d (refinement):**
- Finer leaves resolve more of the terrain, and µ's terms are relative to
  the sampled leaf, so they shrink as leaves resolve the relief: nothing
  is counted twice. A refinement is an eased discrete change, so µ moves
  smoothly when a leaf splits.
- The pulse test should include a µ series (a context tile's snow and
  frost days under a running climate) to check the rebake rule doesn't
  pulse.

**0e (shells):**
- The air shells give `cloud_fraction` and `humidity` for real, and a
  near-surface **stability** (the lowest shell's lapse rate) per leaf.
  µ's pooling then scales by stability instead of using `pool_k` alone.
  Until 0e, the constant stands.
- Rock columns give surface albedo by material; µ's `surface_albedo`
  default then gives way to the material's.

**Life placement** ([band 0 §3.3](band0-spec.md#33-life-order-statistics-and-roles-l1-placeholders-l4-for-real),
[band 1 §3.5](band1-spec.md#35-life-l1-placeholders-l4)):
- Suitability reads **climatological outputs only**, through the
  `[[life_response]]` rows. The season setting and the hour never move a
  plant.
- Orders need **tolerances** besides the thermal and water statistics:
  frost, salt, wind, shade, snow. In layer 1 they are written once per
  order by Luau from traits (e.g. a waxy, succulent order tolerates salt
  and drought); layer 4 may make them stored order statistics with a
  spread.
- **Strata in order:** canopy from the open stratum, then understory and
  floor from the floor stratum (§3.11).
- The thinning at a limit uses `detail.toml`'s `limit_spreads`, so
  treelines, frost-hollow edges and salt fringes are gradients.

## 11. What this changes elsewhere

- **Band 0 spec:** §2.6 and §3.5 now point here (applied on this branch
  with band 1's accepted changes).
- **Band 1 spec:** §2.6's `snow_depth` and its `[snow]` knobs are here.
- **`detail.toml`:** `[snow]` removed (moved here).
- **`weather.toml`:** rain and snow rows read `snow_fraction`.
- **`data-schemas.md`:** a row for `microclimate.toml` in the table of
  new files.
- **Hand-kept copy found:** `DayNight::default()` in
  `app/src/input/camera.rs` holds `obliquity_deg: 23.44`, overwritten at
  load from `planet.obliquity` (`render/globe.rs`), so it is a harmless
  start value; it should read the knob's default when P2 puts knob
  defaults in TOML.

## 12. Decisions for review

Made unattended from Earth and the design notes. *Reverse* says how to
undo each.

1. **µ is stateless; the view clock is its only state, kept in the app.**
   *Reverse:* store a snowpack or soil moisture per leaf (band 1 decision
   14's reverse) and read it.
2. **Climatological vs shown outputs; placement reads only the first.**
   *Reverse:* let placement read the season (trees would move with the
   season toggle).
3. **Each term reads terrain at its own fixed physical scale from the
   limit surface**, never the drawn mesh. *Reverse:* read the drawn mesh
   (µ would drift with distance).
4. **The climatology is computed once in Rust per context tile and
   uploaded; the GPU computes only the "now" layer.** *Reverse:* compute
   on the GPU with a readback for placement.
5. **Canopy first, floor after, one pass.** *Reverse:* iterate life and
   µ to a fixed point (costly, not stateless-cheap).
6. **No coastal temperature term in µ**: the coastal gradient
   (continentality) is the climate's, through `temperature_amplitude`.
   µ adds only spray and sea fog at the coast. *Reverse:* add a coastal
   pull toward the water temperature with an "unresolved" weight from the
   climate level.
7. **Moisture reads the leaf value at a fixed typical TWI**, not a per-tile
   mean, to avoid seams. *Reverse:* compute a per-leaf mean TWI from the
   band 2–3 terrain (exact average, costlier).
8. **Far bands use an aggregate µ** from the leaf's height distribution
   (normal, sd = relief / 4). *Reverse:* sample pointwise µ coarsely
   for the globe (costly, aliasing).
9. **One rain–snow partition for the sim and µ**: a function in
   `sim-core` with `[snow] rain_snow_c` and `rain_snow_width_k`, and
   `microclimate.toml` stays in `crates/sim/data` because the cryosphere
   reads it. *Reverse:* separate thresholds with a checker test that they
   agree.
10. **The view clock is `DayNight`**, for every band; the season setting
    is a mode of it, default "median". *Reverse:* a separate band 0 clock.
11. **Median-day snow by default:** snow where persistence passes one
    half, at the median depth. *Reverse:* annual-mean depth (thin snow
    everywhere snowy) or winter by default.
12. **Perennial snow patches capped at one year's carryover;** glaciers
    are the sim's `ice`. *Reverse:* let µ grow patches into glacierets
    (stateful).
13. **Wind distribution taken as Rayleigh** (Weibull shape 2) around the
    leaf's mean speed, for calm and transport probabilities. *Reverse:*
    a Weibull shape field from 0c's climate.
14. **Pool strength is a constant until 0e's stability.** *Reverse:*
    derive stability from the leaf's lapse rate now.
15. **The dry adiabatic rate is g/c_p** from the planet's gravity and a
    `cp_air_j_kg_k` constant, not 9.8 K/km. *Reverse:* a fixed knob.
16. **Diurnal range scales with √(day length).** A physical guess, not an
    Earth measurement. *Reverse:* `dtr_day_exp = 0`.
17. **Modifiers and life responses are mod rows;** a new µ term or output
    needs Rust. *Reverse:* Luau per node (too slow per sample).
18. **Horizon near and far (1 km, 30 km), 16 azimuths, on a 17² grid.**
    *Reverse:* one reach, or more azimuths (cost ∝).
19. **Rebake on input change, capped per second, cross-faded.**
    *Reverse:* rebake on a fixed timer.
20. **Fog frequency counts radiation fog, cloud immersion and sea fog
    only;** frontal fog is the weather's. *Reverse:* add frontal fog to
    the climatology.

## 13. Open questions

1. **Feedback to the sim.** Should the sim's life model see sub-leaf
   statistics from the aggregate µ (the share of a leaf above treeline,
   in frost hollows, in spray)? It would make order ranges respond to
   relief. It needs the aggregate in Rust f64 on the sim side and the
   plates rule unaffected. Default: no feedback in layer 1.
2. **Tolerances as order statistics.** Frost, salt, wind, shade and snow
   tolerances are per-order Luau values in layer 1. Layer 4 may store
   them per region with a spread, like the thermal optimum.
3. **`precipitation_phase` in 0c.** Today's climate has no seasons of
   precipitation; a placeholder from latitude and coast side is possible
   but is a heuristic. Default: even precipitation until a seasonal
   climate exists.
4. **Weird worlds.** µ's constants are Earth's. A thin or thick
   atmosphere, a long day, a dim star: transmissivity and the radiation
   gain should follow pressure and composition. Which constants should
   become functions of the planet knobs is open; pressure (air mass),
   gravity (dry rate) and day length (range) already do.
5. **Night and starlight.** Fog and frost at night are in; the light they
   are seen by (moon, aurora, living light) is band 0's night pass.
