//! Single-source WGSL/WESL shader constants, structs, and material bindings.
//!
//! Keeps shared shader declarations (`struct Globe`, `struct VertexOutput`,
//! `@group(3)` bindings, air/wave/rim constants)
//! in one Rust module so `globe_vertex.wesl`, `globe.wgsl`, `atmosphere.wgsl`,
//! and Rust never drift apart.


/// Frames of positions in the shaders, and the only two functions that move between them. Prepended to
/// every shader that converts (`effects.rs`, `aurora.rs`); `effects.rs` tests that the floating origin
/// is added or taken away nowhere else, and that no world-frame position's length is read as a radius.
pub(crate) const FRAMES_WGSL: &str = "\
// Frames. A position's name says what it is measured from:
//   _w   floating-origin world: Bevy's world space, where the camera sits near zero (planet radii).
//        Mesh positions, `in.world_position`, `tile.origin_rel` are in it. Its length is a
//        distance to the camera, never a radius or a height.
//   _pc  planet-centred (planet radii): length is a radius, length - 1 a height. The uniforms'
//        `camera.xyz` and `origin.xyz` (where the floating origin sits) are in it.
//   _up  unit direction from the planet's centre (`sphere_up`).
// Heights: _m true metres; drawn heights carry the relief exaggeration (`g.relief.x`).
// Why: a _w position read as _pc drew a blue circle around the camera (fixed 2026-12-20).
// Move between _w and _pc only with these two functions; `origin_pc` is the uniform's `origin.xyz`.
fn world_from_pc(p_pc: vec3<f32>, origin_pc: vec3<f32>) -> vec3<f32> { return p_pc - origin_pc; }
fn pc_from_world(p_w: vec3<f32>, origin_pc: vec3<f32>) -> vec3<f32> { return p_w + origin_pc; }
";

/// Player effects the globe shader animates at once (`GlobeUniform::impacts`).
pub const IMPACT_SLOTS: usize = 8;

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

/// Shared `struct Globe` matching `effects::GlobeUniform` field-for-field.
pub(crate) fn globe_struct_wgsl() -> String {
    let rungs = crate::render::topo::RUNG_SLOTS;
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
    air: vec4<f32>,
    air_color: vec4<f32>,
    origin: vec4<f32>,
    topo: vec4<f32>,
    rungs: array<vec4<f32>, {rungs}>,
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
    // xyz: world normal; w: share of cells with 3D plant orders (plant_rgb validity).
    @location(1) world_normal: vec4<f32>,
    // Sand, rock, mud; w: ice-coast weight minus volcanic glow.
    @location(2) coast: vec4<f32>,
    // Where two rocks meet: the light one's share, and the step to its colour as stored (`cell_record.rs`).
    @location(3) rocks: vec4<f32>,
    @location(4) lod_info: vec4<f32>,
    @location(5) color: vec4<f32>,
    @location(6) life: vec4<f32>,
    // xyz: unit sphere direction; w: weighted average plant lineage blue (premultiplied by w).
    @location(7) sphere_up: vec4<f32>,
    @location(8) climate: vec4<f32>,
    @location(9) ground_a: vec4<f32>,
    @location(10) ground_b: vec4<f32>,
    @location(11) ground_c: vec4<f32>,
    @location(12) ground_d: vec4<f32>,
    // x: wildfire activity, y: share of the sea that is frozen, zw: weighted plant lineage red, green.
    @location(13) fire_ice: vec4<f32>,
    // x: cells' height floored at sea level, y: what the surface adds to the coast
    // surface (m), z: the cells' height code, w: the cells' coast noise amplitude.
    @location(14) coast_fd: vec4<f32>,
    // x, y: the ground textures' face coordinates (m), z: the drawn height (m).
    @location(15) tex_m: vec3<f32>,
};
"
    .to_string()
}

/// Shared `@group(3)` material bindings for `GlobeMaterial` and `TileMaterial`
/// (tile-only bindings 2, 7, 8, 9, 15, 16, 17 stay guarded by `@if(GLOBE_TILES)` in
/// `globe_vertex.wesl`). `sky_tex`/`sky_samp` (11/12) are declared in `air.wgsl`
/// for fragment shaders and emitted here only when `include_sky` is true
/// (vertex shader).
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

/// `const DEBUG_ID` for both ground shaders: 0 off, 1 colour per cube face, 2 per tile, 3 per adaptive leaf
/// (`PLANETSIM_DEBUG_ID`).
pub(crate) fn debug_id_wgsl() -> String {
    let id = match crate::util::config::AppConfig::get().debug_id.as_deref() {
        None => 0,
        Some("face") => 1,
        Some("tile") => 2,
        Some("leaf") => 3,
        Some(other) => panic!("PLANETSIM_DEBUG_ID={other}: choose face, tile or leaf"),
    };
    format!("const DEBUG_ID: u32 = {id}u;")
}

/// The snow rules of `relief.toml`, as consts.
fn snow_wgsl() -> String {
    let r = crate::input::camera::relief_config();
    format!(
        "const SNOW_COLD_NONE_C: f32 = {};\nconst SNOW_COLD_FULL_C: f32 = {};\nconst SNOW_LINE_LO: f32 = {};\nconst SNOW_LINE_HI: f32 = {};\nconst SNOW_SLOPE_LO: f32 = {};\nconst SNOW_SLOPE_HI: f32 = {};\nconst SNOW_EDGE: f32 = {};",
        wgsl_f32(r.snow_cold_none_c),
        wgsl_f32(r.snow_cold_full_c),
        wgsl_f32(r.snow_line_lo),
        wgsl_f32(r.snow_line_hi),
        wgsl_f32(r.snow_slope_lo),
        wgsl_f32(r.snow_slope_hi),
        wgsl_f32(r.snow_edge),
    )
}

/// The land and sea ice sheen and the plants' muting of `relief.toml`, as consts. Plants are muted toward the
/// palette's `straw` (dead grass and litter), scaled to luminance 1.
fn sheen_wgsl() -> String {
    let r = crate::input::camera::relief_config();
    let litter = plant_litter();
    let lineage_tint = sim_detail::tables::RolesTable::load()
        .map(|t| t.plants.lineage_tint.clamp(0.0, 1.0) as f32)
        .unwrap_or(0.0);
    format!(
        "const SHEEN_PLANT: f32 = {};\nconst SHEEN_DRY: f32 = {};\nconst SHEEN_WET: f32 = {};\nconst SHEEN_WET_FROM: f32 = {};\nconst SHEEN_SNOW: f32 = {};\nconst SHEEN_SEA_ICE: f32 = {};\nconst PLANT_MUTE: f32 = {};\nconst PLANT_MUTE_WET: f32 = {};\nconst PLANT_LITTER: vec3<f32> = vec3<f32>({}, {}, {});\nconst PLANT_LINEAGE_TINT: f32 = {};",
        wgsl_f32(r.sheen_plant),
        wgsl_f32(r.sheen_dry),
        wgsl_f32(r.sheen_wet),
        wgsl_f32(r.sheen_wet_from),
        wgsl_f32(r.sheen_snow),
        wgsl_f32(r.sheen_sea_ice),
        wgsl_f32(r.plant_mute),
        wgsl_f32(r.plant_mute_wet),
        wgsl_f32(litter[0]),
        wgsl_f32(litter[1]),
        wgsl_f32(litter[2]),
        wgsl_f32(lineage_tint),
    )
}

/// What plant cover is muted toward: the palette's `straw` (dead grass and litter) as linear light, scaled to
/// luminance 1. The ground shader's `PLANT_LITTER` and the 3D plants (`plants.rs`) both read it.
pub(crate) fn plant_litter() -> [f32; 3] {
    let litter = palette_linear(sim::palette::get().plants.straw);
    let y = bevy::color::Luminance::luminance(&litter);
    [litter.red / y, litter.green / y, litter.blue / y]
}

/// A palette colour (sRGB, 0-255) as linear light.
fn palette_linear(c: [f64; 3]) -> bevy::prelude::LinearRgba {
    bevy::prelude::Color::srgb(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0).to_linear()
}

/// The sea ice's colour (the palette's `sea_ice`, linear) and its plates' sizes (`relief.toml`).
/// Where it lies comes with the cells (`prep::sea_ice_cover`).
fn sea_ice_wgsl() -> String {
    let r = crate::input::camera::relief_config();
    let lin = palette_linear(sim::palette::get().colour.sea_ice);
    format!(
        "const SEA_ICE_RGB: vec3<f32> = vec3<f32>({}, {}, {});\nconst SEA_ICE_PACK_M: f32 = {};\nconst SEA_ICE_FLOE_M: f32 = {};",
        wgsl_f32(lin.red),
        wgsl_f32(lin.green),
        wgsl_f32(lin.blue),
        wgsl_f32(r.sea_ice_pack_km * 1000.0),
        wgsl_f32(r.sea_ice_floe_km * 1000.0),
    )
}

/// The patches where two rocks meet (`relief.toml`).
fn rock_patch_wgsl() -> String {
    let r = crate::input::camera::relief_config();
    format!(
        "const ROCK_PATCH_M: f32 = {};\nconst ROCK_PATCH_FINE_M: f32 = {};\nconst ROCK_PATCH_CONTRAST: f32 = {};",
        wgsl_f32(r.rock_patch_km * 1000.0),
        wgsl_f32(r.rock_patch_fine_km * 1000.0),
        wgsl_f32(r.rock_patch_contrast),
    )
}

/// Header injected into `globe.wgsl` (`AIR_*` and `sky_tex`/`sky_samp` come
/// from `skylut::wgsl_consts()` + `air.wgsl`).
pub(crate) fn globe_fragment_header() -> String {
    let bump_cap = format!("const BUMP_SLOPE_CAP: f32 = {};", wgsl_f32(crate::input::camera::relief_config().bump_slope_cap));
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        bump_cap,
        rock_patch_wgsl(),
        snow_wgsl(),
        sheen_wgsl(),
        sea_ice_wgsl(),
        debug_id_wgsl(),
        wave_consts_wgsl(),
        vertex_output_wgsl(),
        globe_struct_wgsl(),
        globe_bindings_wgsl(false),
    )
}

/// Header injected into `globe_vertex.wesl` (after its WESL `import` lines).
pub(crate) fn globe_vertex_header() -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        debug_id_wgsl(),
        crate::render::shore::wgsl_consts(),
        crate::render::tiles::wgsl_consts(),
        crate::sim_bridge::cell_record::consts_wgsl(),
        crate::sim_bridge::cell_record::read_wgsl(),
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
