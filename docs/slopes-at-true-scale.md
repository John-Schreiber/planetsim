# Slopes at true scale: realistic terrain without 15× relief

Why `1×` relief looked flat close up, why the answer is not "more weathering",
and how band 3→0 detail, sim incision, and shading work together to produce
convincing slopes at `1×–3×` relief.

## 1. Diagnosis: why `15×` relief was needed before

Two distinct effects made `1×` terrain read flat at human scale and hover
altitudes:

1. **Coarse planetary slopes are genuinely small on Earth.**
   At `level 6–7` (`36–72 km` leaf spacing), even the Himalayas rising `8 km`
   over `100 km` average only `~4.5°`; most mountain ranges average `1°–3°`.
   Diffusive weathering in the simulation *flattens* slopes further — what
   creates steep local topography on Earth is **incision** (fluvial canyons,
   glacial troughs, fault scarps, mass-wasting cliffs) at the `0.1–3 km` scale,
   which coarse leaves average away.

2. **Band 3→0 detail was crushed by linear `1 / leaf_m` scaling.**
   In `crates/sim-detail/src/height.rs`, `eval_height` previously scaled
   sub-cell roughness linearly by `roughness_m / leaf_m` and multiplied by
   `HEIGHT_AMP_GAIN = 0.08`. On a `72 km` mountain leaf with `roughness_m =
   2,000 m`, `roughness_m / leaf_m` was only `0.028`, yielding:
   - `λ = 1,000 m` hills/valleys: `~2.2 m` amplitude (`~0.25°` slope)
   - `λ = 100 m` ridges: `~0.37 m` amplitude (`~0.4°` slope)
   - `λ = 10 m` bumps: `~0.06 m` amplitude (`~0.7°` slope)

   Cranking `app/assets/relief.toml` to `default = 15.0` compensated for
   sub-degree local noise by stretching the *entire 72 km continental
   elevation* 15× vertically — turning continents into 45 km extruded walls,
   stretching cliff textures, and pushing human-scale cameras into steep
   exaggerated slopes.

## 2. Three-part solution

### Part A — Self-affine Hurst scaling for band 3→0 (landed)

Real topography is approximately self-affine across scales (`R(L) ∝ L^H`,
with Earth Hurst exponent `H ≈ 0.78`): a `3°` regional mountain belt contains
`15°–35°` local valleys and `25°–55°` ridges/outcrops at `10 m–2 km` even when
the coarse sim leaf is `72 km` wide.

In `crates/sim-detail/src/height.rs` and its WGSL twin
`app/assets/shaders/height.wgsl` (sharing constants via
`sim_detail::height::wgsl_consts()`):

- Extrapolate cell roughness from `leaf_m` down to `HEIGHT_REF_WAVELENGTH_M`
  (`1,000 m`) with the local Hurst exponent:
  `rough_ref_m = clamp(roughness_m * (1000 / leaf_m)^hurst, 0, HEIGHT_ROUGH_RATIO_MAX * 1000)`.
- Raise `HEIGHT_AMP_GAIN` from `0.08` to `0.35`.
- Lower `app/assets/relief.toml` `default` from `15.0` to `3.0` (`min = 1.0`
  remains true scale, and `-` / `=` still step freely across `1.0..100.0`).

At `1×` true scale on a `72 km` leaf, this gives:
- Flat plains (`roughness_m ≈ 50 m`): `~0.5°–1.5°` gentle undulations.
- Rolling hills (`roughness_m ≈ 400 m`): `~4°–8°` hills.
- Mountain belts (`roughness_m ≈ 2,000 m`): `~15°–25°` RMS slopes with
  `30°–45°` ridge/rock faces, naturally damped by `erode * acc_slope2` so
  cliffs stay physical.

Because `eval_height_split` feeds analytic gradients directly into
`globe_vertex.wesl`'s `world_normal`, the shader's existing Burley diffuse,
`overhead_slope_contrast`, and slope-gated rock/snow/soil transitions engage
naturally at `1×–3×`.

### Part B — Sim-side incision and adaptive refinement (planned in 0e / Layer 1)

- Adaptive refinement to `~1 km` leaves around mountain belts, coasts, and
  glaciers (`D3` / `G1`) lets the simulation hold real valley-scale relief in
  the base elevation field.
- Fluvial/glacial incision and Layer 1 band-1/0 landforms (`bands.toml`
  `[scarp]`, `[talus]`, `[channel]`) add directional drainage, U-troughs, and
  stratified cliff/talus aprons that isotropic noise alone cannot produce.

### Part C — Terrain self-shadowing (planned in Layer 1 shading)

- Adding heightfield / horizon-map self-shadowing in `globe.wgsl` so ridges
  cast crisp shadows across valleys will let `1×–2×` terrain read with strong
  depth even under mid-elevation sun without any further geometry exaggeration.
