//! Single-source WGSL/WESL shader constants, structs, and material bindings.
//!
//! Keeps shared shader declarations (`struct Globe`, `struct VertexOutput`,
//! `@group(3)` bindings, air/wave/rim constants, `CELL_WORDS`, and linear
//! mineral colours derived from `sim::patch::geology::Composition::colour`)
//! in one Rust module so `globe_vertex.wesl`, `globe.wgsl`, `atmosphere.wgsl`,
//! and Rust never drift apart.

use std::fmt::Write as _;

use sim::patch::geology::Composition;

/// Player effects the globe shader animates at once (`GlobeUniform::impacts`).
pub const IMPACT_SLOTS: usize = 8;

/// Share of the focus patch's width, from each edge, where amplified heights
/// ease back to the starting surface (`patchtex.rs`).
pub const RIM_FLAT: f64 = 0.07;

/// Share of the focus patch's half width the globe leaves to it (`1 - 2 * RIM_FLAT`).
pub const HOLE: f64 = 1.0 - 2.0 * RIM_FLAT;

/// Share of the focus patch's half width inside which the overlay is opaque
/// and where the rim cross-fade begins (`patchview.rs`, `globe_vertex.wesl`,
/// `globe.wgsl`).
pub const OVERLAY_INNER: f32 = 0.87;

/// Share of the focus patch's half width where the overlay rim fades to zero
/// (`globe.wgsl`).
pub const OVERLAY_OUTER: f32 = 0.99;

fn wgsl_f32(v: f32) -> String {
    debug_assert!(v.is_finite(), "non-finite WGSL constant: {v}");
    format!("{v:?}")
}

/// Wind-wave tile constants from `noisetex.rs` for `globe.wgsl`.
pub(crate) fn wave_consts_wgsl() -> String {
    format!(
        "const WAVE_TILE_WAVES: f32 = {};\nconst WAVE_LOOP_CYCLES: f32 = {};\n",
        wgsl_f32(crate::render::noisetex::TILE_WAVES as f32),
        wgsl_f32(crate::render::noisetex::LOOP_CYCLES as f32),
    )
}

/// Focus-patch rim and hole thresholds shared between Rust, `globe_vertex.wesl`,
/// and `globe.wgsl`.
pub(crate) fn rim_consts_wgsl() -> String {
    format!(
        "const PATCH_HOLE: f32 = {};\nconst OVERLAY_INNER: f32 = {};\nconst OVERLAY_OUTER: f32 = {};\nconst RIM_FLAT: f32 = {};\n",
        wgsl_f32(HOLE as f32),
        wgsl_f32(OVERLAY_INNER),
        wgsl_f32(OVERLAY_OUTER),
        wgsl_f32(RIM_FLAT as f32),
    )
}

/// Packed cell record word stride from `prep::CELL_WORDS` for `globe_vertex.wesl`.
pub(crate) fn cell_words_wgsl() -> String {
    format!("const CELL_WORDS: u32 = {}u;\n", crate::sim_bridge::prep::CELL_WORDS)
}

/// Linear mineral colours derived from `sim::patch::geology::Composition::colour()`.
pub(crate) fn mineral_colors_wgsl() -> String {
    let pure = [
        ("COL_QUARTZ", Composition { quartz: 1.0, ..Default::default() }),
        ("COL_FELDSPAR", Composition { feldspar: 1.0, ..Default::default() }),
        ("COL_CLAY", Composition { clay: 1.0, ..Default::default() }),
        ("COL_CARBONATE", Composition { carbonate: 1.0, ..Default::default() }),
        ("COL_MAFIC", Composition { mafic: 1.0, ..Default::default() }),
        ("COL_EVAPORITE", Composition { evaporite: 1.0, ..Default::default() }),
    ];
    let mut out = String::from("// Mineral colours, linear (derived from sim::patch::geology::Composition::colour).\n");
    for (name, comp) in pure {
        let [r, g, b] = crate::util::math::srgb8_to_linear_rgb(comp.colour());
        let _ = writeln!(out, "const {name}: vec3<f32> = vec3<f32>({}, {}, {});", wgsl_f32(r), wgsl_f32(g), wgsl_f32(b));
    }
    out
}

/// Shared `struct Globe` matching `effects::GlobeUniform` field-for-field.
pub(crate) fn globe_struct_wgsl() -> String {
    format!(
        "\
const IMPACT_SLOTS: i32 = {IMPACT_SLOTS};

struct Globe {{
    sun: vec4<f32>,
    camera: vec4<f32>,
    params: vec4<f32>,
    detail: vec4<f32>,
    slots: vec4<u32>,
    weights: vec4<f32>,
    relief: vec4<f32>,
    cells: vec4<u32>,
    impacts: array<vec4<f32>, {IMPACT_SLOTS}>,
    impact_info: array<vec4<f32>, {IMPACT_SLOTS}>,
    cursor: vec4<f32>,
    cursor_params: vec4<f32>,
    focus: vec4<f32>,
    patch_lod: vec4<f32>,
    air: vec4<f32>,
    air_color: vec4<f32>,
}};
"
    )
}

/// Shared `struct VertexOutput` connecting `globe_vertex.wesl` to `globe.wgsl`.
pub(crate) fn vertex_output_wgsl() -> String {
    "\
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) coast_a: vec2<f32>,
    @location(3) coast_b: vec2<f32>,
    @location(4) lod_info: vec4<f32>,
    @location(5) color: vec4<f32>,
    @location(6) life: vec4<f32>,
    @location(7) sphere_up: vec3<f32>,
    @location(8) climate: vec4<f32>,
    @location(9) ground_a: vec4<f32>,
    @location(10) ground_b: vec4<f32>,
    @location(11) ground_c: vec4<f32>,
    @location(12) ground_d: vec4<f32>,
    @location(13) fire: f32,
};
"
    .to_string()
}

/// Shared `@group(3)` material bindings for `GlobeMaterial`, `TileMaterial`,
/// and `OverlayMaterial` (overlay-only bindings 2, 7, 8, 9 stay guarded by
/// `@if(PATCH_OVERLAY)` in `globe_vertex.wesl`). `sky_tex`/`sky_samp` (11/12)
/// are declared in `air.wgsl` for fragment shaders and emitted here only when
/// `include_sky` is true (vertex shader).
pub(crate) fn globe_bindings_wgsl(include_sky: bool) -> String {
    let sky = if include_sky {
        "@group(3) @binding(11) var sky_tex: texture_3d<f32>;\n@group(3) @binding(12) var sky_samp: sampler;\n"
    } else {
        ""
    };
    format!(
        "\
@group(3) @binding(0) var<uniform> g: Globe;
@group(3) @binding(1) var<storage, read> cell_data: array<u32>;
@group(3) @binding(3) var noise_tex: texture_3d<f32>;
@group(3) @binding(4) var noise_samp: sampler;
@group(3) @binding(5) var wave_tex: texture_3d<f32>;
@group(3) @binding(6) var wave_samp: sampler;
@group(3) @binding(10) var noise4_tex: texture_3d<f32>;
{sky}@group(3) @binding(13) var life_tex: texture_2d<f32>;
@group(3) @binding(14) var life_samp: sampler;
"
    )
}

/// Header injected into `globe.wgsl` (`AIR_*` and `sky_tex`/`sky_samp` come
/// from `skylut::wgsl_consts()` + `air.wgsl`).
pub(crate) fn globe_fragment_header() -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        wave_consts_wgsl(),
        rim_consts_wgsl(),
        mineral_colors_wgsl(),
        vertex_output_wgsl(),
        globe_struct_wgsl(),
        globe_bindings_wgsl(false),
    )
}

/// Header injected into `globe_vertex.wesl` (after its WESL `import` lines).
pub(crate) fn globe_vertex_header() -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}",
        crate::render::shore::wgsl_consts(),
        crate::render::tiles::wgsl_consts(),
        cell_words_wgsl(),
        rim_consts_wgsl(),
        globe_struct_wgsl(),
        globe_bindings_wgsl(true),
        vertex_output_wgsl(),
    )
}

/// Shared `struct Moon` matching `moon::MoonUniform` field-for-field.
pub(crate) fn moon_struct_wgsl() -> String {
    "\
struct Moon {
    sun: vec4<f32>,
    camera: vec4<f32>,
    center: vec4<f32>,
    basis_x: vec4<f32>,
    basis_y: vec4<f32>,
    basis_z: vec4<f32>,
    earthshine: vec4<f32>,
    planet_dir: vec4<f32>,
};
"
    .to_string()
}
