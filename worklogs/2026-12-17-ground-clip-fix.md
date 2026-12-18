# Human-scale camera ground clearance & true-scale slopes (`ground-clip-fix`)

Branch: `ground-clip-fix` (branched from `0.2` at `fc867d9`).

## What landed

1. **Human-scale camera ground-clipping fix (`8a15d44`)**
   - Added `safe_eye_radius` in `app/src/input/camera.rs`: evaluates the max of
     limit surface, finest CDLOD spacing, and active-altitude CDLOD spacing,
     then probes a 4-point ring (`±north`, `±east`) and a forward near-plane
     point along `ahead` to enforce perpendicular slope clearance
     `>= max(0.5 * altitude, 3 * near_corner_r)` while keeping exact `1.7 m` /
     `0.4 m` eye height on flat and moderate ground.
   - Moved `globe::reshape_globe` from `AppSet::Render` to `AppSet::SimSync`
     (after `globe::apply_frame`, before `AppSet::Camera`) so `orbit_camera`
     reads this frame's `shown_exaggeration`, `shown_cells`, and `blend` with
     zero frame lag.
   - Carried `topology: Arc<Topology>` on `GpuSpaceData` into
     `Globe::gpu_topology` so `Globe::surface_height_m_at_f64` always evaluates
     against the exact tree and `shown_cells` uploaded to the GPU, even while
     `smooth.rs` lags behind `apply_frame` across adaptive tree refinement.

2. **Realistic 1×–3× slopes via self-affine band 3→0 scaling**
   - Updated `crates/sim-detail/src/height.rs` and
     `app/assets/shaders/height.wgsl` to extrapolate sub-cell roughness from
     `leaf_spacing_m` down to `HEIGHT_REF_WAVELENGTH_M` (1 km) with self-affine
     Hurst scaling (`(1000 / leaf_m)^hurst`) instead of linear `1 / leaf_m`,
     and raised `HEIGHT_AMP_GAIN` from `0.08` to `0.35`.
   - Lowered `app/assets/relief.toml` `default` from `15.0` to `3.0`.
   - Documented the diagnosis and three-part plan in
     [docs/slopes-at-true-scale.md](../docs/slopes-at-true-scale.md) (added to
     `docs/SUMMARY.md`).

## Decisions for review

1. **Self-affine band 3→0 gain (`HEIGHT_AMP_GAIN = 0.35`) & `relief.toml` `default = 3.0`**:
   Chosen so `1×` true scale produces ~15°–25° RMS mountain slopes (30°–45°
   peaks) on 72 km coarse leaves while keeping flat plains gentle (~1°) and
   preserving smooth octave fade / refinement continuity. `default = 3.0` keeps
   orbit/regional relief readable without turning continents into 45 km cliffs.
   *Reverse:* adjust `HEIGHT_AMP_GAIN` in `crates/sim-detail/src/height.rs`
   (propagates automatically to WGSL via `wgsl_consts()`) and `default` in
   `app/assets/relief.toml`.
2. **Slope-lift threshold (`min_perp = max(0.5 * altitude, 3 * near_corner_r)`)**:
   Preserves exact `1.7 m` standing / `0.4 m` crouch eye height up to ~60°
   shown slopes and smoothly lifts on steeper walls so the near-clip plane
   corners never slice into the ground.
   *Reverse:* edit `safe_eye_radius` in `app/src/input/camera.rs`.
