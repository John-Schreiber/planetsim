//! CDLOD cube-sphere globe tiles (DESIGN 31, LoD Phase 1).
//!
//! Replaces the static 1.5 M-vertex icosphere in globe view with a 6-face
//! cube-sphere quadtree of instanced 33×33 (32×32 quads = 2048 tris) tiles:
//!
//! - **Projection:** tangent (equiangular) cube projection
//!   `s = tan((2u - 1) * π/4), t = tan((2v - 1) * π/4)` onto 6 right-handed
//!   cube faces, reducing corner edge-ratio distortion from 2× to √2 and area
//!   distortion from 5.2× to ~1.5× while keeping exact edge continuity across
//!   all 12 cube seams.
//! - **Adaptive tree lookup (H1 / L1-2b):** two compact storage buffers
//!   (`space_tree` at binding 15 and `space_samples` at binding 17) carry the
//!   sim's real adaptive quadtree (level-6 coarse buckets + sorted 32-bit
//!   Morton keys + 2-hop candidate lists) and per-leaf Wendland C2 sample
//!   positions/radii, updated atomically with `cell_data` on refinement. Both
//!   the vertex shader and per-pixel coast shader evaluate `locate_leaf` and
//!   Wendland weights directly on the GPU with zero lookup texture.
//! - **Selection & culling:** CPU top-down quadtree per frame with exact
//!   spherical-cap distance bounds, frustum + horizon/backface culling,
//!   near-field/patch cutout skipping, screen-space pixel error scaled by
//!   actual runtime viewport height (`LD3`: 8 px at 4K = 2160 px), and smooth
//!   limb/horizon refinement (`DESIGN 24`) so silhouette chord sag stays well
//!   below `LIMB_SLACK`.
//! - **Continuous morphing:** the outer 30 % of each LOD level's effective
//!   distance range morphs odd grid vertices smoothly onto parent grid
//!   vertices in `globe_vertex.wesl`, with deterministic seam collapse
//!   directions across the 4 reversed cube edges so all 12 seams are crack-free
//!   for every `morph ∈ [0, 1]`.
//! - **Flat map (`LD4`):** tiles render only in globe view (`map.t == 0`); the
//!   existing refined mesh (`refine.rs`) renders during the globe↔map blend,
//!   on the flat map, or when `PLANETSIM_LEGACY_GLOBE=1` is set.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
use std::time::Instant;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, MeshTag, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
};
use bevy::render::storage::ShaderBuffer;
use bevy::window::PrimaryWindow;

use crate::input::mapview::MapView;
use crate::render::effects::{GLOBE_TILE_SHADER, GLOBE_VERTEX_SHADER, GlobeMaterial, GlobeUniform};
use crate::render::globe::{Globe, LegacyGlobeMesh};
use crate::util::math::to_bevy;

// ---------------------------------------------------------------- constants

/// Quads per tile side (33×33 vertices, 2048 triangles per tile).
pub(crate) const TILE_QUADS: u32 = 32;

/// Maximum quadtree subdivision depth with f64 tile origins and floating origin
/// (`docs/layer1-plan.md` §2 Step 2a, `band0-spec.md` §3.7). Level 20 gives
/// ~0.3 m quad edges on Earth; level 24 covers worlds up to 16× Earth radius.
pub(crate) const MAX_LEVEL: u32 = 24;

/// Derive maximum tile subdivision depth from `planet.radius` (m), following
/// `band0-spec.md` §3.7 (`ceil(log2(π/2 · R / (TILE_QUADS · 0.3 m)))`).
pub(crate) fn max_level_for_radius(radius_m: f32) -> u32 {
    let target = (FRAC_PI_2 * radius_m.max(1e5) / (TILE_QUADS as f32 * 0.3)).log2().ceil() as u32;
    target.clamp(6, MAX_LEVEL)
}

/// `app/assets/graphics.toml`: the graphics settings.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GraphicsConfig {
    format: u32,
    /// Target tile quad edge in physical pixels at 4K (2160 px height),
    /// scaled by the runtime viewport height so 1440p and 4K keep the same
    /// angular detail (`LD3`).
    pub(crate) tile_px: f32,
}

/// The graphics settings, read once.
pub(crate) fn graphics_config() -> &'static GraphicsConfig {
    static CONFIG: std::sync::OnceLock<GraphicsConfig> = std::sync::OnceLock::new();
    CONFIG.get_or_init(|| {
        let file = sim_core::data_file!("assets", "graphics.toml");
        let cfg: GraphicsConfig =
            sim_core::data::load_core_table(&file).unwrap_or_else(|e| panic!("graphics.toml: {e}"));
        assert!(cfg.format == 1 && cfg.tile_px >= 1.0, "graphics.toml: format 1, tile_px >= 1");
        cfg
    })
}

/// The tile edge target in use: `PLANETSIM_TILE_PX` if set, else the file.
pub(crate) fn target_px_at_4k_setting() -> f32 {
    crate::util::config::AppConfig::get().tile_px.unwrap_or(graphics_config().tile_px)
}

/// Reference screen height for [`GraphicsConfig::tile_px`].
pub(crate) const REFERENCE_HEIGHT_PX: f32 = 2160.0;

/// Share of a tile level's effective distance range at which morphing begins
/// (outer 30 % morphs to parent grid).
pub(crate) const MORPH_START_RATIO: f32 = 0.70;

/// Share of a tile level's split distance at which morphing finishes (1.0),
/// slightly under 1.0 so every boundary vertex adjacent to a coarser neighbor
/// is guaranteed to reach `morph == 1.0`.
pub(crate) const MORPH_END_RATIO: f32 = 0.98;

/// Minimum effective-distance multiplier right on the planet limb/horizon
/// (`|ndotv| = 0`), adding +1 extra refinement level (4× smaller chord sag)
/// strictly on the silhouette so chord sag stays far below `LIMB_SLACK`
/// (`DESIGN 24`) without over-subdividing the midground at low altitudes.
pub(crate) const LIMB_MIN_FACTOR: f32 = 0.50;

/// Grazing cosine `|ndotv|` above which the limb refinement boost fades to 0.
pub(crate) const LIMB_NDOTV_WIDTH: f32 = 0.15;

/// Mean arc length of one cube-face side (radians) divided by [`TILE_QUADS`]:
/// tangent projection spans `[1.11, 1.57]` rad across a face with mean ~1.35.
const MEAN_QUAD_EDGE_0: f32 = 1.35 / TILE_QUADS as f32;

/// Initial pooled tile entity count; grows on demand if a view ever needs more.
const INITIAL_POOL: usize = 384;

/// Single-source WGSL constants injected into `globe_vertex.wesl` (by
/// `shader_defs.rs`) and `globe.wgsl` (by `effects.rs`), with the cube
/// projection both ways generated from [`FACES`], so the shaders never
/// carry their own copy of the face table.
pub(crate) fn wgsl_consts() -> String {
    let k_rad = sim_space::SpaceConfig::default().kernel_radius as f32;
    format!(
        "const TILE_QUADS: u32 = {TILE_QUADS}u;\nconst TILE_FRAC_PI_4: f32 = {:?};\nconst TILE_FRAC_PI_2: f32 = {:?};\nconst SPACE_KERNEL_RADIUS: f32 = {:?};\n{}",
        FRAC_PI_4,
        FRAC_PI_2,
        k_rad,
        cube_wgsl()
    )
}

/// `cube_face_frame(face)` (columns normal, right, up), `cube_to_sphere`
/// (as [`cube_to_sphere`]) and `sphere_to_cube_uv` (as the test-only `sphere_to_cube`,
/// returning face and (u, v) in 0 … 1), in WGSL, from [`FACES`].
fn cube_wgsl() -> String {
    let v = |a: Vec3| format!("vec3<f32>({:?}, {:?}, {:?})", a.x, a.y, a.z);
    let mut frame = String::from("fn cube_face_frame(face: u32) -> mat3x3<f32> {\n");
    for (f, &(n, r, u)) in FACES.iter().enumerate() {
        let cond = if f + 1 < FACES.len() { format!("if (face == {f}u) ") } else { String::new() };
        frame += &format!("    {cond}{{ return mat3x3<f32>({}, {}, {}); }}\n", v(n), v(r), v(u));
    }
    frame += "}\n";
    // The face whose normal is the dominant axis `axis` with sign `pos`.
    let face_of = |axis: usize, pos: bool| {
        FACES.iter().position(|&(n, _, _)| (n[axis] > 0.5 && pos) || (n[axis] < -0.5 && !pos)).expect("a face per axis and sign")
    };
    let pick = |axis: usize, c: char| format!("select({}u, {}u, d.{c} >= 0.0)", face_of(axis, false), face_of(axis, true));
    format!(
        "{frame}\
fn cube_to_sphere(face: u32, uv01: vec2<f32>) -> vec3<f32> {{
    let s = tan((uv01.x * 2.0 - 1.0) * TILE_FRAC_PI_4);
    let t = tan((uv01.y * 2.0 - 1.0) * TILE_FRAC_PI_4);
    let m = cube_face_frame(face);
    return normalize(m[0] + m[1] * s + m[2] * t);
}}
fn cube_to_sphere_delta(face: u32, p0: vec3<f32>, st0: vec2<f32>, inv_l0: f32, duv: vec2<f32>) -> vec3<f32> {{
    let m = cube_face_frame(face);
    let a = duv * (2.0 * TILE_FRAC_PI_4);
    let ta = select(tan(a), a + (a * a * a) * (1.0 / 3.0), abs(a) < vec2<f32>(0.01));
    let ds = ta.x * (1.0 + st0.x * st0.x) / (1.0 - st0.x * ta.x);
    let dt = ta.y * (1.0 + st0.y * st0.y) / (1.0 - st0.y * ta.y);
    let q_rel = (m[1] * ds + m[2] * dt) * inv_l0;
    let e = 2.0 * dot(p0, q_rel) + dot(q_rel, q_rel);
    let s1 = sqrt(max(1.0 + e, 1e-12));
    let inv_len = 1.0 / s1;
    let inv_minus_1 = -e / (s1 * (1.0 + s1));
    return q_rel * inv_len + p0 * inv_minus_1;
}}
// The direction the height inputs are sampled at (see `ANCHOR_LEVEL`):
// `anchor_p0`/`anchor_st` are the tile's `TileGpu` fields, `duv0` the vertex's
// offset from the tile centre in face uv and `morph_shift` its morph move.
fn tile_sample_up(face: u32, anchor_p0: vec4<f32>, anchor_st: vec4<f32>, duv0: vec2<f32>, morph_shift: vec2<f32>) -> vec3<f32> {{
    let duv = (anchor_st.zw + duv0) + morph_shift;
    // `cube_to_sphere_delta` with `tan` as a series where the offset from the
    // anchor is small (every tile of level 6 and finer: |a| < 0.025, the next
    // term is below 1e-12; no SFU `tan`), and `tan` for the few coarse tiles.
    let m = cube_face_frame(face);
    let a = duv * (2.0 * TILE_FRAC_PI_4);
    let a2 = a * a;
    var ta = a + a * a2 * (1.0 / 3.0 + a2 * (2.0 / 15.0));
    if (any(abs(a) > vec2<f32>(0.03))) {{
        ta = tan(a);
    }}
    let ds = ta.x * (1.0 + anchor_st.x * anchor_st.x) / (1.0 - anchor_st.x * ta.x);
    let dt = ta.y * (1.0 + anchor_st.y * anchor_st.y) / (1.0 - anchor_st.y * ta.y);
    let q_rel = (m[1] * ds + m[2] * dt) * anchor_p0.w;
    let e = 2.0 * dot(anchor_p0.xyz, q_rel) + dot(q_rel, q_rel);
    let s1 = sqrt(max(1.0 + e, 1e-12));
    let inv_minus_1 = -e / (s1 * (1.0 + s1));
    return normalize(anchor_p0.xyz + (q_rel / s1 + anchor_p0.xyz * inv_minus_1));
}}
fn sphere_to_cube_uv(d: vec3<f32>) -> vec3<f32> {{
    let a = abs(d);
    var face = {z};
    if (a.x >= a.y && a.x >= a.z) {{
        face = {x};
    }} else if (a.y >= a.z) {{
        face = {y};
    }}
    let m = cube_face_frame(face);
    let k = 1.0 / (2.0 * TILE_FRAC_PI_4);
    let dn = max(dot(d, m[0]), 1e-7);
    let st = clamp(vec2<f32>(dot(d, m[1]), dot(d, m[2])) / dn, vec2<f32>(-1.0), vec2<f32>(1.0));
    let uv = clamp(vec2<f32>(atan(st.x), atan(st.y)) * k + vec2<f32>(0.5), vec2<f32>(0.0), vec2<f32>(1.0));
    return vec3<f32>(f32(face), uv);
}}
",
        x = pick(0, 'x'),
        y = pick(1, 'y'),
        z = pick(2, 'z'),
    )
}

// ------------------------------------------------------------ cube sphere

/// Right-handed cube face frames `(normal, right, up)` in Bevy axes (`Y` up),
/// satisfying `right × up == normal` so grid quads `(u, v)` wind CCW outward.
/// Derived from `sim_space::cube::FACES` (the one table; docs/sim-space.md
/// §1), so a sim leaf and a tile with the same `(face, level, ix, iy)` cover
/// the same patch.
///
/// Face order: 0 = `+X`, 1 = `-X`, 2 = `+Y`, 3 = `-Y`, 4 = `+Z`, 5 = `-Z`.
pub(crate) const FACES: [(Vec3, Vec3, Vec3); 6] = {
    let mut out = [(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO); 6];
    let mut f = 0;
    while f < 6 {
        let (n, r, u) = sim_space::cube::FACES[f];
        out[f] = (to_bevy(n), to_bevy(r), to_bevy(u));
        f += 1;
    }
    out
};

/// [`FACES`] in double precision for f64 tile selection and floating origin.
const FACES_F64: [([f64; 3], [f64; 3], [f64; 3]); 6] = {
    let mut out = [([0.0; 3], [0.0; 3], [0.0; 3]); 6];
    let mut f = 0;
    while f < 6 {
        let (n, r, u) = sim_space::cube::FACES[f];
        out[f] = (crate::util::math::to_bevy_f64(n), crate::util::math::to_bevy_f64(r), crate::util::math::to_bevy_f64(u));
        f += 1;
    }
    out
};

/// Map `(face, u01, v01)` with `u01, v01 ∈ [0, 1]` to a unit direction on the
/// sphere (Bevy axes) via the tangent (equiangular) cube projection.
#[cfg(test)]
#[inline]
pub(crate) fn cube_to_sphere(face: usize, u01: f32, v01: f32) -> Vec3 {
    let (n, r, u) = FACES[face];
    let s = ((u01 * 2.0 - 1.0) * FRAC_PI_4).tan();
    let t = ((v01 * 2.0 - 1.0) * FRAC_PI_4).tan();
    (n + r * s + u * t).normalize()
}

/// Double-precision cube-to-sphere mapping (Bevy axes) for f64 tile origins.
#[inline]
pub(crate) fn cube_to_sphere_f64(face: usize, u01: f64, v01: f64) -> [f64; 3] {
    let (n, r, u) = FACES_F64[face];
    let s = ((u01 * 2.0 - 1.0) * std::f64::consts::FRAC_PI_4).tan();
    let t = ((v01 * 2.0 - 1.0) * std::f64::consts::FRAC_PI_4).tan();
    let p = [n[0] + r[0] * s + u[0] * t, n[1] + r[1] * s + u[1] * t, n[2] + r[2] * s + u[2] * t];
    let inv = 1.0 / (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    [p[0] * inv, p[1] * inv, p[2] * inv]
}

/// Double-precision cube-to-sphere with `(p0, s0, t0, inv_l0)` for exact
/// tile-relative GPU descriptors.
#[inline]
fn cube_tile_center_f64(face: usize, uc: f64, vc: f64) -> (bevy::math::DVec3, f64, f64, f64) {
    let (n, r, u) = FACES_F64[face];
    let s0 = ((uc * 2.0 - 1.0) * std::f64::consts::FRAC_PI_4).tan();
    let t0 = ((vc * 2.0 - 1.0) * std::f64::consts::FRAC_PI_4).tan();
    let q = bevy::math::DVec3::new(
        n[0] + r[0] * s0 + u[0] * t0,
        n[1] + r[1] * s0 + u[1] * t0,
        n[2] + r[2] * s0 + u[2] * t0,
    );
    let inv_l0 = 1.0 / q.length();
    (q * inv_l0, s0, t0, inv_l0)
}

/// [`cube_tile_center_f64`] for the dev parity tests.
#[cfg(test)]
pub(crate) fn cube_tile_center_f64_pub(face: usize, uc: f64, vc: f64) -> (bevy::math::DVec3, f64, f64, f64) {
    cube_tile_center_f64(face, uc, vc)
}

/// Inverse of [`cube_to_sphere`]: unit direction (Bevy axes) to
/// `(face, u01, v01)` with `u01, v01 ∈ [0, 1]`.
#[cfg(test)]
pub(crate) fn sphere_to_cube(dir: Vec3) -> (usize, f32, f32) {
    let a = dir.abs();
    let face = if a.x >= a.y && a.x >= a.z {
        if dir.x >= 0.0 { 0 } else { 1 }
    } else if a.y >= a.z {
        if dir.y >= 0.0 { 2 } else { 3 }
    } else if dir.z >= 0.0 {
        4
    } else {
        5
    };
    let (n, r, u) = FACES[face];
    let denom = dir.dot(n).max(1e-7);
    let s = (dir.dot(r) / denom).clamp(-1.0, 1.0);
    let t = (dir.dot(u) / denom).clamp(-1.0, 1.0);
    let inv_quarter_pi = 4.0 / std::f32::consts::PI;
    let u01 = (s.atan() * inv_quarter_pi + 1.0) * 0.5;
    let v01 = (t.atan() * inv_quarter_pi + 1.0) * 0.5;
    (face, u01.clamp(0.0, 1.0), v01.clamp(0.0, 1.0))
}

/// CPU mirror of `globe_vertex.wesl`'s odd-vertex morphing (for unit tests).
#[cfg(test)]
pub(crate) fn morph_uv(face: usize, u0: f32, v0: f32, size: f32, gx: u32, gy: u32, morph: f32) -> (f32, f32) {
    let step = size / TILE_QUADS as f32;
    let uv0_x = u0 + gx as f32 * step;
    let uv0_y = v0 + gy as f32 * step;
    let mut dx = -((gx & 1) as f32);
    let dy = -((gy & 1) as f32);
    if (gx & 1) == 1 && (gy & 1) == 0 {
        let at_bottom = uv0_y <= 1e-6 && (face == 0 || face == 5);
        let at_top = uv0_y >= 1.0 - 1e-6 && (face == 1 || face == 5);
        if at_bottom || at_top {
            dx = 1.0;
        }
    }
    let m = morph.clamp(0.0, 1.0);
    ((uv0_x + dx * m * step).clamp(0.0, 1.0), (uv0_y + dy * m * step).clamp(0.0, 1.0))
}

// ------------------------------------------------------------ GPU structs

/// Per-tile descriptor uploaded in a storage buffer (`@group(3) @binding(16)`).
///
/// Tile origins are computed in f64 relative to the frame's floating origin so
/// vertex positions keep sub-millimetre precision even at 1.7 m eye height on
/// max-radius planets (`docs/layer1-plan.md` §2 Step 2a).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub(crate) struct TileGpu {
    /// `xyz`: `(P0_f64 * surface_r - floating_origin_f64) as Vec3`; `w`: face index `0..=5`.
    pub(crate) origin_rel: Vec4,
    /// `xyz`: unit-sphere tile centre `P0_f64 as Vec3`; `w`: tile span `size` (`2^-level`).
    pub(crate) p0_span: Vec4,
    /// `x`: tile centre `uc`; `y`: tile centre `vc`; `z`: `s0 = tan((2*uc - 1)*π/4)`; `w`: `t0 = tan((2*vc - 1)*π/4)`.
    pub(crate) uv_st: Vec4,
    /// `x`: `morph_start`, `y`: `morph_end`, `z`: `limb_min`, `w`: `limb_ndotv_width`.
    pub(crate) morph: Vec4,
    /// `x`: `1.0 / |Q0|` (`inv_l0`); `y`: integer tile `ix`; `z`: integer tile `iy`; `w`: `level`.
    pub(crate) grid_info: Vec4,
    /// `xyz`: integer tile centre in world metres `floor(P0_f64 * radius_m)` for split-domain noise; `w`: 0.
    pub(crate) tile_m_int: IVec4,
    /// `xyz`: sub-metre fractional tile centre `(P0_f64 * radius_m - floor)` in `[0, 1)`; `w`: `radius_m`.
    pub(crate) tile_m_frac: Vec4,
    /// The tile's anchor (its ancestor at level `ANCHOR_LEVEL`, or itself when
    /// coarser): `xyz`: anchor centre unit vector `P0_f64 as Vec3`; `w`: its `1 / |Q0|`.
    pub(crate) anchor_p0: Vec4,
    /// `xy`: the anchor's `(s0, t0)`; `zw`: tile centre minus anchor centre in
    /// face `(u, v)` (exact: both are multiples of `2^-(level + 1)`).
    pub(crate) anchor_st: Vec4,
}

/// Tiles sample the height inputs at a direction computed from their anchor
/// (a tile's ancestor at this level), not from their own centre: neighbours
/// under one anchor evaluate a shared vertex from the same operands, so they
/// get the same direction to the last bit and the heights meet exactly
/// (`tile_sample_up`, `dev::parity::tile_edge_heights_agree`). The only
/// seams left are the few where two anchors meet (every 2^-6 of a face).
pub(crate) const ANCHOR_LEVEL: u32 = 6;

/// `vec4`s per tile in the storage buffer (`TileGpu`'s fields).
const TILE_VEC4S: usize = 9;

/// Shared 33×33 tile grid mesh: `POSITION` holds `(gx, gy, 0.0)` for
/// `gx, gy ∈ 0..=TILE_QUADS`, triangulated with consistent BL→TR diagonals so
/// CDLOD odd-vertex collapses form exact coarse parent triangles.
pub(crate) fn shared_grid_mesh() -> Mesh {
    let side = TILE_QUADS + 1;
    let mut positions = Vec::with_capacity((side * side) as usize);
    for gy in 0..side {
        for gx in 0..side {
            positions.push([gx as f32, gy as f32, 0.0]);
        }
    }
    let mut indices = Vec::with_capacity((TILE_QUADS * TILE_QUADS * 6) as usize);
    for gy in 0..TILE_QUADS {
        for gx in 0..TILE_QUADS {
            let bl = (gy * side + gx) as u16;
            let br = bl + 1;
            let tl = bl + side as u16;
            let tr = tl + 1;
            indices.extend_from_slice(&[bl, br, tr, bl, tr, tl]);
        }
    }
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_indices(Indices::U16(indices));
    mesh
}

// --------------------------------------------------------- quadtree select

/// Six normalized frustum half-spaces `(normal, d)` where `n·p + d >= 0` is inside.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FrustumPlanes {
    pub(crate) planes: [(Vec3, f32); 6],
    pub(crate) count: usize,
}

impl FrustumPlanes {
    /// Extract frustum planes from a Bevy reverse-Z `clip_from_world` matrix
    /// (Gribb-Hartmann). Skips degenerate planes (such as an infinite far plane).
    pub(crate) fn from_clip_from_world(m: Mat4) -> Self {
        let r0 = m.row(0);
        let r1 = m.row(1);
        let r2 = m.row(2);
        let r3 = m.row(3);
        let raw = [
            r3 + r0, // left:   cw + cx >= 0
            r3 - r0, // right:  cw - cx >= 0
            r3 + r1, // bottom: cw + cy >= 0
            r3 - r1, // top:    cw - cy >= 0
            r3 - r2, // near (reverse-Z): cw - cz >= 0
            r2,      // far  (reverse-Z): cz >= 0
        ];
        let mut planes = [(Vec3::ZERO, 0.0); 6];
        let mut count = 0;
        for p in raw {
            let n = p.truncate();
            let len = n.length();
            if len > 1e-6 {
                planes[count] = (n / len, p.w / len);
                count += 1;
            }
        }
        Self { planes, count }
    }

    /// True if all 8 corners of a tile's displaced spherical-frustum volume
    /// lie completely outside any single frustum plane (with `pad` covering
    /// spherical-cap bulge on coarse tiles). Unlike a bounding sphere, tall
    /// radial relief does not bloat the tile horizontally past the near plane,
    /// so behind-camera tiles cull cleanly even at 1.7 m eye height.
    #[inline]
    pub(crate) fn culls_corners(&self, corners: &[Vec3; 8], pad: f32) -> bool {
        for &(n, d) in &self.planes[..self.count] {
            if corners.iter().all(|&c| n.dot(c) + d < -pad) {
                return true;
            }
        }
        false
    }
}

/// Inputs for one frame of CDLOD tile selection (f64 camera & floating origin).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectInput<'a> {
    /// Camera position in planet-centred coordinates (planet radii, Bevy axes, f64).
    pub(crate) cam_pos: bevy::math::DVec3,
    /// Floating origin subtracted from world-space positions (planet radii, Bevy axes, f64).
    pub(crate) floating_origin: bevy::math::DVec3,
    /// Reference surface radius `1.0 + cam_ground_radii` under the camera (planet radii, f64).
    pub(crate) surface_r: f64,
    pub(crate) frustum: FrustumPlanes,
    pub(crate) fov_y: f32,
    /// Actual physical viewport height in pixels (detected at runtime).
    pub(crate) viewport_height_px: f32,
    /// Target edge length in pixels at 4K (2160 px height).
    pub(crate) target_px_at_4k: f32,
    /// Conservative upper bound on terrain relief height above unit sphere (planet radii).
    pub(crate) max_relief_radii: f32,
    /// Per-patch height bounds (`bounds.rs`) that replace `max_relief_radii`
    /// where given, and the drawn height's radii per metre (the relief
    /// scale `k`). `None`: the one planet-wide bound for every tile.
    pub(crate) bounds: Option<&'a crate::render::bounds::BoundData>,
    pub(crate) relief_k: f64,
    /// Planet radius in metres (for split-domain world-metre noise origins).
    pub(crate) radius_m: f64,
    /// Maximum quadtree subdivision depth for this planet radius.
    pub(crate) max_level: u32,
}

/// Selected leaf tile metadata.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectedTile {
    #[cfg(test)]
    pub(crate) face: u8,
    #[cfg(test)]
    pub(crate) level: u8,
    #[cfg(test)]
    pub(crate) u0: f64,
    #[cfg(test)]
    pub(crate) v0: f64,
    #[cfg(test)]
    pub(crate) size: f64,
    pub(crate) gpu: TileGpu,
}

/// Smooth limb effective-distance multiplier matching `globe_vertex.wesl`.
/// Uses `|ndotv|` so the boost peaks strictly on the silhouette (`ndotv = 0`)
/// and fades away both toward the camera and behind the horizon.
#[inline]
pub(crate) fn limb_factor(abs_ndotv: f64) -> f64 {
    let t = (abs_ndotv.abs().clamp(0.0, 1.0) / LIMB_NDOTV_WIDTH as f64).clamp(0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    LIMB_MIN_FACTOR as f64 + (1.0 - LIMB_MIN_FACTOR as f64) * s
}

/// Effective distance at a unit-sphere point `up` on reference sphere `surface_r`,
/// matching `globe_vertex.wesl`.
#[cfg(test)]
#[inline]
pub(crate) fn effective_distance_f64(cam_pos: bevy::math::DVec3, up: bevy::math::DVec3, surface_r: f64) -> f64 {
    let to_cam = cam_pos - up * surface_r;
    let dist = to_cam.length();
    let abs_ndotv = if dist > 1e-12 { up.dot(to_cam / dist).abs() } else { 1.0 };
    dist * limb_factor(abs_ndotv)
}

/// Split distance threshold for quadtree `level` (`level >= 1`).
///
/// Level `L` is active for `d_eff ∈ [split_dist(L + 1), split_dist(L)]`.
/// Setting `split_dist(L) = mean_edge(L) * K / target_px` splits a tile as
/// soon as its child's edges reach `target_px` at the closest point of its
/// cap (keeping on-screen edges centered around `target_px`: 8 px at 4K,
/// 6 px at 1440p — identical angular resolution across screen heights).
#[inline]
pub(crate) fn split_distance(level: u32, fov_y: f32, viewport_height_px: f32, target_px_at_4k: f32) -> f64 {
    let h = (viewport_height_px as f64).max(64.0);
    let target_px = (target_px_at_4k as f64 * (h / REFERENCE_HEIGHT_PX as f64)).max(1.0);
    let proj_k = h / (2.0 * ((fov_y as f64) * 0.5).tan().max(1e-4));
    let edge_l = MEAN_QUAD_EDGE_0 as f64 / (1u64 << level) as f64;
    edge_l * (proj_k / target_px)
}

/// Added to the angle at which a tile's top stops being visible past the
/// horizon, for rounding only (radians, about 130 m on Earth).
const HORIZON_SLACK: f64 = 2e-5;

/// Select visible CDLOD leaf tiles across all 6 cube faces for `input`.
pub(crate) fn select_tiles(input: &SelectInput<'_>, out: &mut Vec<SelectedTile>) {
    out.clear();
    let cam_r = input.cam_pos.length().max(1e-6);
    let cam_dir = input.cam_pos / cam_r;
    let r_ref = input.surface_r.max(1.0);
    let r_max = (1.0 + input.max_relief_radii.max(0.002) as f64).max(r_ref + 0.001);
    let horizon_angle = if cam_r > r_ref { (r_ref / cam_r).clamp(-1.0, 1.0).acos() } else { 0.0 };
    let horizon_unit = if cam_r > 1.0 { (1.0 / cam_r).clamp(-1.0, 1.0).acos() } else { 0.0 };
    let peak_dip = (1.0 / r_max).clamp(-1.0, 1.0).acos();
    let max_vis_angle = horizon_unit.max(horizon_angle) + peak_dip + 0.015;

    let mut splits = [0.0f64; (MAX_LEVEL as usize) + 2];
    for (l, slot) in splits.iter_mut().enumerate() {
        *slot = split_distance(l as u32, input.fov_y, input.viewport_height_px, input.target_px_at_4k);
    }

    struct Ctx<'a> {
        input: &'a SelectInput<'a>,
        cam_r: f64,
        cam_dir: bevy::math::DVec3,
        r_ref: f64,
        horizon_angle: f64,
        horizon_unit: f64,
        r_max: f64,
        max_vis_angle: f64,
        splits: [f64; (MAX_LEVEL as usize) + 2],
    }

    let ctx = Ctx {
        input,
        cam_r,
        cam_dir,
        r_ref,
        horizon_angle,
        horizon_unit,
        r_max,
        max_vis_angle,
        splits,
    };

    fn visit(ctx: &Ctx<'_>, face: usize, level: u32, ix: u32, iy: u32, out: &mut Vec<SelectedTile>) {
        let size = 1.0 / (1u64 << level) as f64;
        let u0 = ix as f64 * size;
        let v0 = iy as f64 * size;
        let half = 0.5 * size;
        let uc = u0 + half;
        let vc = v0 + half;
        let (pc, s0, t0, inv_l0) = cube_tile_center_f64(face, uc, vc);
        let c00 = bevy::math::DVec3::from_array(cube_to_sphere_f64(face, u0, v0));
        let c10 = bevy::math::DVec3::from_array(cube_to_sphere_f64(face, u0 + size, v0));
        let c01 = bevy::math::DVec3::from_array(cube_to_sphere_f64(face, u0, v0 + size));
        let c11 = bevy::math::DVec3::from_array(cube_to_sphere_f64(face, u0 + size, v0 + size));

        // Spherical cap enclosing the tile (exact at the 4 corners, f64 so small
        // tiles at level 20+ don't lose acos precision via 1 - cos).
        let chord_sq = |a: bevy::math::DVec3, b: bevy::math::DVec3| (a - b).length_squared();
        let max_c2 = chord_sq(pc, c00)
            .max(chord_sq(pc, c10))
            .max(chord_sq(pc, c01))
            .max(chord_sq(pc, c11));
        let alpha = 2.0 * (0.5 * max_c2.sqrt()).clamp(0.0, 1.0).asin();
        let min_dot = (1.0 - 0.5 * max_c2).clamp(-1.0, 1.0);
        let pc_angle = 2.0 * (0.5 * (pc - ctx.cam_dir).length()).clamp(0.0, 1.0).asin();

        // The highest and lowest the drawn ground can be over this tile: its
        // own bounds when there are some, else the planet-wide one.
        let (r_lo, r_hi, max_vis_angle) = match ctx.input.bounds {
            Some(b) => {
                let (lo, hi) = b.node(face, level, ix, iy);
                let r_hi = 1.0 + ctx.input.relief_k * hi as f64;
                let r_lo = if crate::util::config::AppConfig::get().tile_floor_strict { 1.0 + ctx.input.relief_k * (lo as f64).min(0.0) } else { 1.0 };
                // A point at `r_hi` is seen from the camera out to the
                // tangent over the sea-level sphere and on to it (`acos`),
                // a hair more for rounding.
                let dip = (1.0 / r_hi.max(1.0)).clamp(-1.0, 1.0).acos();
                (r_lo, r_hi.max(ctx.r_ref), ctx.horizon_angle.max(ctx.horizon_unit) + dip + HORIZON_SLACK)
            }
            None => (1.0, ctx.r_max, ctx.max_vis_angle),
        };

        // Horizon / backface culling.
        if pc_angle - alpha > max_vis_angle {
            return;
        }

        // Exact 8-corner frustum test on the displaced tile volume `r ∈ [1, r_max]`
        // in floating-origin world space, with `pad` covering the spherical cap
        // bulge on coarse tiles. Avoids the horizontal bloat of a bounding sphere
        // so behind-camera tiles cull cleanly even at 1.7 m eye height.
        let fo = ctx.input.floating_origin;
        let corners = [
            (c00 * r_lo - fo).as_vec3(),
            (c10 * r_lo - fo).as_vec3(),
            (c01 * r_lo - fo).as_vec3(),
            (c11 * r_lo - fo).as_vec3(),
            (c00 * r_hi - fo).as_vec3(),
            (c10 * r_hi - fo).as_vec3(),
            (c01 * r_hi - fo).as_vec3(),
            (c11 * r_hi - fo).as_vec3(),
        ];
        let bulge_pad = (r_hi * (1.0 - min_dot)) as f32;
        if ctx.input.frustum.culls_corners(&corners, bulge_pad) {
            return;
        }

        // Exact conservative lower bound on `d_eff(p)` over the spherical cap on
        // the reference surface sphere `r = r_ref`, using the half-angle form
        // `dr^2 + 4 * cam_r * r_ref * sin^2(theta / 2)` so distance stays exact
        // down to sub-millimetre eye heights.
        let theta_min = (pc_angle - alpha).max(0.0);
        let theta_max = (pc_angle + alpha).min(std::f64::consts::PI);
        let dr = ctx.cam_r - ctx.r_ref;
        let s_min = (0.5 * theta_min).sin();
        let min_d = (dr * dr + 4.0 * ctx.cam_r * ctx.r_ref * s_min * s_min).max(0.0).sqrt();
        let min_abs_ndotv = if theta_min <= ctx.horizon_angle && theta_max >= ctx.horizon_angle {
            0.0
        } else {
            let ndotv_at = |theta: f64, d: f64| {
                if d > 1e-12 {
                    let s = (0.5 * theta).sin();
                    ((dr - 2.0 * ctx.cam_r * s * s) / d).abs()
                } else {
                    1.0
                }
            };
            let s_max = (0.5 * theta_max).sin();
            let max_d = (dr * dr + 4.0 * ctx.cam_r * ctx.r_ref * s_max * s_max).max(1e-24).sqrt();
            ndotv_at(theta_min, min_d).min(ndotv_at(theta_max, max_d))
        };
        let min_d_eff = min_d * limb_factor(min_abs_ndotv);

        let max_level = ctx.input.max_level.min(MAX_LEVEL);
        // Always split level 0 so chord sag stays well under LIMB_SLACK even
        // at MAX_ALTITUDE; split finer levels whenever the cap enters the next
        // level's effective distance range.
        if level < max_level && (level == 0 || min_d_eff < ctx.splits[(level + 1) as usize]) {
            let next = level + 1;
            let cx = ix << 1;
            let cy = iy << 1;
            visit(ctx, face, next, cx, cy, out);
            visit(ctx, face, next, cx + 1, cy, out);
            visit(ctx, face, next, cx, cy + 1, out);
            visit(ctx, face, next, cx + 1, cy + 1, out);
            return;
        }

        let morph_end = (ctx.splits[level as usize] * MORPH_END_RATIO as f64) as f32;
        let morph_start = morph_end * MORPH_START_RATIO;
        let origin_rel = (pc * ctx.r_ref - ctx.input.floating_origin).as_vec3();
        let split_m = sim_detail::height::SplitPos::from_dir_radius(pc.to_array(), ctx.input.radius_m);
        let a_lvl = level.min(ANCHOR_LEVEL);
        let a_size = 1.0 / (1u64 << a_lvl) as f64;
        let (a_ix, a_iy) = (ix >> (level - a_lvl), iy >> (level - a_lvl));
        let (a_uc, a_vc) = ((a_ix as f64 + 0.5) * a_size, (a_iy as f64 + 0.5) * a_size);
        let (a_pc, a_s0, a_t0, a_inv) = cube_tile_center_f64(face, a_uc, a_vc);
        let gpu = TileGpu {
            anchor_p0: a_pc.as_vec3().extend(a_inv as f32),
            anchor_st: Vec4::new(a_s0 as f32, a_t0 as f32, (uc - a_uc) as f32, (vc - a_vc) as f32),
            origin_rel: origin_rel.extend(face as f32),
            p0_span: pc.as_vec3().extend(size as f32),
            uv_st: Vec4::new(uc as f32, vc as f32, s0 as f32, t0 as f32),
            morph: Vec4::new(morph_start, morph_end, LIMB_MIN_FACTOR, LIMB_NDOTV_WIDTH),
            grid_info: Vec4::new(inv_l0 as f32, ix as f32, iy as f32, level as f32),
            tile_m_int: IVec4::new(split_m.int_m[0], split_m.int_m[1], split_m.int_m[2], 0),
            tile_m_frac: Vec4::new(split_m.frac_m[0], split_m.frac_m[1], split_m.frac_m[2], ctx.input.radius_m as f32),
        };
        out.push(SelectedTile {
            #[cfg(test)]
            face: face as u8,
            #[cfg(test)]
            level: level as u8,
            #[cfg(test)]
            u0,
            #[cfg(test)]
            v0,
            #[cfg(test)]
            size,
            gpu,
        });
    }

    for face in 0..6 {
        visit(&ctx, face, 0, 0, 0, out);
    }
}

// -------------------------------------------------------------- material

/// Material for CDLOD globe tiles: shares `GlobeUniform`, cell data, noise,
/// waves, sky LUT, and life tiles with `GlobeMaterial`, plus focus-patch
/// delta/ground textures (bindings 2, 7, 8, 9), the adaptive quadtree index
/// (15), per-tile descriptors (16), and per-leaf Wendland samples (17)
/// (`@if(GLOBE_TILES)`).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(crate) struct TileMaterial {
    #[uniform(0)]
    pub(crate) data: GlobeUniform,
    #[storage(1, read_only)]
    pub(crate) cells: Handle<ShaderBuffer>,
    /// Active focus patch height delta & gradient (`Rgba32Float`, 1×1 zero dummy when inactive).
    #[texture(2, sample_type = "float", filterable = false, visibility(vertex))]
    pub(crate) patch_relief: Handle<Image>,
    /// Previous focus patch publish for smooth cross-fading (`g.patch_lod.x`).
    #[texture(7, sample_type = "float", filterable = false, visibility(vertex))]
    pub(crate) patch_relief_prev: Handle<Image>,
    /// Active focus patch ground composition/colour/cover (`Rgba32Uint`, 1×1 neutral dummy when inactive).
    #[texture(8, sample_type = "u_int", visibility(vertex))]
    pub(crate) patch_ground: Handle<Image>,
    /// Previous focus patch ground publish for smooth cross-fading.
    #[texture(9, sample_type = "u_int", visibility(vertex))]
    pub(crate) patch_ground_prev: Handle<Image>,
    #[texture(3, dimension = "3d")]
    #[sampler(4)]
    pub(crate) noise: Handle<Image>,
    #[texture(10, dimension = "3d")]
    pub(crate) noise4: Handle<Image>,
    #[texture(5, dimension = "3d")]
    #[sampler(6)]
    pub(crate) waves: Handle<Image>,
    #[texture(11, dimension = "3d")]
    #[sampler(12)]
    pub(crate) sky: Handle<Image>,
    #[texture(13)]
    #[sampler(14)]
    pub(crate) life: Handle<Image>,
    /// Adaptive quadtree index + 2-hop candidate lists (`GpuSpaceData::tree`).
    #[storage(15, read_only, visibility(vertex))]
    pub(crate) space_tree: Handle<ShaderBuffer>,
    /// Per-tile descriptors indexed by `mesh_functions::get_tag(instance_index)`.
    #[storage(16, read_only, visibility(vertex))]
    pub(crate) tiles: Handle<ShaderBuffer>,
    /// Per-leaf jittered sample positions (Bevy axes) and inverted Wendland
    /// radii (`GpuSpaceData::samples`).
    #[storage(17, read_only, visibility(vertex))]
    pub(crate) space_samples: Handle<ShaderBuffer>,
}

impl Material for TileMaterial {
    fn vertex_shader() -> bevy::shader::ShaderRef {
        bevy::shader::ShaderRef::Handle(GLOBE_VERTEX_SHADER)
    }
    fn fragment_shader() -> bevy::shader::ShaderRef {
        bevy::shader::ShaderRef::Handle(GLOBE_TILE_SHADER)
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        let vertex = layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?;
        descriptor.vertex.buffers = vec![vertex];
        descriptor.vertex.shader_defs.push("GLOBE_TILES".into());
        Ok(())
    }
}

/// Marker on each pooled CDLOD tile entity (carries its pool slot index).
#[derive(Component)]
pub(crate) struct TileMesh(pub(crate) u32);

/// Runtime state for the CDLOD globe tile renderer.
#[derive(Resource)]
pub(crate) struct TileState {
    pub(crate) grid_mesh: Handle<Mesh>,
    pub(crate) material: Handle<TileMaterial>,
    pub(crate) space_tree: Handle<ShaderBuffer>,
    pub(crate) space_samples: Handle<ShaderBuffer>,
    pub(crate) tile_buffer: Handle<ShaderBuffer>,
    /// Safe 1×1 dummy focus-patch textures bound when no focus patch is active.
    pub(crate) dummy_relief: Handle<Image>,
    pub(crate) dummy_ground: Handle<Image>,
    pub(crate) pool_size: u32,
    pub(crate) last_active: u32,
    pub(crate) scratch: Vec<SelectedTile>,
    /// Debug: select with the one planet-wide height bound (`PLANETSIM_NO_TILE_CULL`).
    pub(crate) no_cull: bool,
    pub(crate) last_gpu: Vec<TileGpu>,
    pub(crate) target_px_at_4k: f32,
    /// Shared band 0/1 context-tile cache built on a worker thread (<= 2 ms/frame, L1-2e).
    pub(crate) ctx_cache: sim_detail::ctx::TileCtxCache,
    /// Cached world snapshot handed to the context-tile worker, refreshed on space/elevation update.
    pub(crate) ctx_snap: Option<(u64, std::sync::Arc<sim_detail::ctx::CtxWorldSnapshot>)>,
}

fn dummy_patch_relief() -> Image {
    Image::new(
        Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        TextureDimension::D2,
        vec![0u8; 16],
        TextureFormat::Rgba32Float,
        RenderAssetUsages::RENDER_WORLD,
    )
}

fn dummy_patch_ground() -> Image {
    let mid = 0x8080_8080u32.to_le_bytes();
    let mut bytes = Vec::with_capacity(16);
    for _ in 0..4 {
        bytes.extend_from_slice(&mid);
    }
    Image::new(
        Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba32Uint,
        RenderAssetUsages::RENDER_WORLD,
    )
}

pub(crate) fn setup(
    mut commands: Commands,
    globe: Res<Globe>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<TileMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let initial_gpu = globe.topology.gpu_space_data(0);
    let space_tree = buffers.add(ShaderBuffer::new(initial_gpu.tree, RenderAssetUsages::RENDER_WORLD));
    let space_samples = buffers.add(ShaderBuffer::new(initial_gpu.samples, RenderAssetUsages::RENDER_WORLD));
    let dummy_relief = images.add(dummy_patch_relief());
    let dummy_ground = images.add(dummy_patch_ground());
    let grid_mesh = meshes.add(shared_grid_mesh());
    let tile_buffer = buffers.add(ShaderBuffer::new(
        vec![UVec4::ZERO; INITIAL_POOL * TILE_VEC4S],
        RenderAssetUsages::RENDER_WORLD,
    ));
    let material = materials.add(TileMaterial {
        data: GlobeMaterial::new(globe.cells.clone(), 0.0).data,
        cells: globe.cells.clone(),
        patch_relief: dummy_relief.clone(),
        patch_relief_prev: dummy_relief.clone(),
        patch_ground: dummy_ground.clone(),
        patch_ground_prev: dummy_ground.clone(),
        noise: crate::render::noisetex::NOISE_TEXTURE,
        noise4: crate::render::noisetex::NOISE4_TEXTURE,
        waves: crate::render::noisetex::WAVE_TEXTURE,
        sky: crate::render::skylut::SKY_TABLE,
        life: crate::render::noisetex::LIFE_TEXTURE,
        space_tree: space_tree.clone(),
        tiles: tile_buffer.clone(),
        space_samples: space_samples.clone(),
    });

    for slot in 0..INITIAL_POOL as u32 {
        spawn_tile_entity(&mut commands, slot, &grid_mesh, &material, Visibility::Hidden);
    }

    commands.insert_resource(TileState {
        grid_mesh,
        material,
        space_tree,
        space_samples,
        tile_buffer,
        dummy_relief,
        dummy_ground,
        pool_size: INITIAL_POOL as u32,
        last_active: 0,
        scratch: Vec::with_capacity(INITIAL_POOL),
        no_cull: crate::util::config::AppConfig::get().no_tile_cull,
        last_gpu: Vec::with_capacity(INITIAL_POOL),
        target_px_at_4k: target_px_at_4k_setting(),
        ctx_cache: sim_detail::ctx::TileCtxCache::new(
            sim_detail::ctx::DEFAULT_CACHE_CAPACITY,
            sim_detail::ctx::CTX_BUDGET_MS,
        ),
        ctx_snap: None,
    });
}

fn spawn_tile_entity(
    commands: &mut Commands,
    slot: u32,
    grid_mesh: &Handle<Mesh>,
    material: &Handle<TileMaterial>,
    visibility: Visibility,
) {
    commands.spawn((
        TileMesh(slot),
        Mesh3d(grid_mesh.clone()),
        MeshMaterial3d(material.clone()),
        MeshTag::new(slot),
        Transform::IDENTITY,
        NoFrustumCulling,
        visibility,
    ));
}

/// Grow the pooled tile entities to at least `count` and sync visibility.
///
/// Newly spawned entities start as `Visibility::Inherited` because
/// `commands.spawn` is deferred until after `update_tiles` runs: they are not
/// yet in `tile_entities` during the loop below, so spawning them hidden would
/// leave slots `old_pool_size..count` undrawn on this frame and indefinitely
/// while the camera stays still.
fn sync_tile_pool(
    commands: &mut Commands,
    state: &mut TileState,
    count: u32,
    changed: bool,
    tile_entities: &mut Query<(&TileMesh, &mut Visibility), Without<LegacyGlobeMesh>>,
) {
    while state.pool_size < count {
        let slot = state.pool_size;
        spawn_tile_entity(commands, slot, &state.grid_mesh, &state.material, Visibility::Inherited);
        state.pool_size += 1;
    }

    if count != state.last_active || changed {
        for (tile, mut vis) in tile_entities.iter_mut() {
            let want = if tile.0 < count { Visibility::Inherited } else { Visibility::Hidden };
            if *vis != want {
                *vis = want;
            }
        }
        state.last_active = count;
    }
}

/// Select CDLOD tiles for the current camera, upload the tile storage buffer,
/// sync `TileMaterial::data` from `GlobeMaterial`, and toggle visibility
/// between CDLOD tiles (globe view) and the legacy refined mesh (flat map,
/// globe↔map blend, or `PLANETSIM_LEGACY_GLOBE=1`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn update_tiles(
    mut commands: Commands,
    mut globe: ResMut<Globe>,
    map: Res<MapView>,
    origin: Res<crate::input::camera::FloatingOrigin>,
    mut state: ResMut<TileState>,
    globe_materials: Res<Assets<GlobeMaterial>>,
    mut tile_materials: ResMut<Assets<TileMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut meshes: ResMut<Assets<Mesh>>,
    camera: Query<(&Camera, &Transform, &Projection), With<Camera3d>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut legacy_mesh: Query<(&mut Visibility, &mut Transform), (With<LegacyGlobeMesh>, Without<TileMesh>, Without<Camera3d>)>,
    mut tile_entities: Query<(&TileMesh, &mut Visibility), Without<LegacyGlobeMesh>>,
) {
    let cfg = crate::util::config::AppConfig::get();
    let use_tiles = !cfg.legacy_globe && map.t == 0.0;

    let legacy_vis = if use_tiles { Visibility::Hidden } else { Visibility::Inherited };
    let legacy_shift = (-origin.origin).as_vec3();
    for (mut v, mut tf) in &mut legacy_mesh {
        if *v != legacy_vis {
            *v = legacy_vis;
        }
        tf.translation = legacy_shift;
    }

    if !use_tiles {
        // Lazily sync the legacy refined mesh to the GPU's current adaptive
        // tree when switching to flat map / blend / PLANETSIM_LEGACY_GLOBE=1.
        if globe.legacy_space_gen != globe.gpu_space_gen {
            let topo = crate::render::topology::Topology::from_space((*globe.gpu_space).clone());
            let refined = std::sync::Arc::new(crate::render::refine::refine(&topo, crate::render::globe::RENDER_VERTEX_BUDGET));
            let _ = meshes.insert(&globe.mesh, crate::render::globe::static_mesh(&refined));
            globe.refined = refined;
            globe.legacy_space_gen = globe.gpu_space_gen;
        }
        if state.last_active > 0 {
            for (_, mut v) in &mut tile_entities {
                if *v != Visibility::Hidden {
                    *v = Visibility::Hidden;
                }
            }
            state.last_active = 0;
        }
        crate::dev::bench::record_tiles(0, std::time::Duration::ZERO);
        return;
    }

    let Ok((cam, cam_tf, proj)) = camera.single() else { return };
    let viewport_h = cam
        .physical_viewport_size()
        .map(|s| s.y as f32)
        .or_else(|| window.single().ok().map(|w| w.physical_height() as f32))
        .unwrap_or(1080.0);
    let fov_y = match proj {
        Projection::Perspective(p) => p.fov,
        _ => 0.70,
    };

    // Copy the fully updated GlobeUniform (including focus patch frame/morph)
    // from the primary GlobeMaterial (relief.w == 0.0).
    let primary_data = globe_materials
        .iter()
        .find(|(_, m)| m.data.relief.w == 0.0)
        .map(|(_, m)| m.data.clone());
    if let (Some(data), Some(mut tm)) = (primary_data, tile_materials.get_mut(&state.material)) {
        tm.data = data;
    }

    let t0 = Instant::now();
    let clip_from_world = proj.get_clip_from_view() * cam_tf.to_matrix().inverse();
    let max_elev_m = globe
        .elevation
        .iter()
        .fold(0.0f32, |a, &e| a.max(e - globe.sea_level))
        .max(6_000.0);
    // Add generous margin for Phase 2 vertex displacement + Phase 6 focus patch relief.
    let max_relief_radii = ((max_elev_m + 3_500.0) * globe.shown_exaggeration.max(1.0) / globe.radius_m).clamp(0.002, 0.14);
    // Per-patch height bounds, when they match what is on the GPU and nothing
    // else moves the ground (a focus patch, a different displacement scale).
    let uniform = tile_materials.get(&state.material).map(|m| (m.data.relief.x, m.data.params.y, m.data.focus.w, m.data.patch_lod.y));
    let bounds = match (&globe.bounds, uniform) {
        (Some(b), Some((k, strength, focus, patch)))
            if !state.no_cull
                && b.space_gen == globe.gpu_space_gen
                && b.n_cells == globe.blend.n_cells as usize
                && strength == crate::render::bounds::DISPLACEMENT_STRENGTH
                && !(focus > 0.0 && patch > 0.0)
                && k > 0.0 =>
        {
            Some(&**b)
        }
        _ => None,
    };
    let relief_k = uniform.map_or(0.0, |u| u.0 as f64);
    let input = SelectInput {
        cam_pos: origin.cam_pos,
        floating_origin: origin.origin,
        surface_r: origin.surface_r,
        frustum: FrustumPlanes::from_clip_from_world(clip_from_world),
        fov_y,
        viewport_height_px: viewport_h,
        target_px_at_4k: state.target_px_at_4k,
        max_relief_radii,
        bounds,
        relief_k,
        radius_m: globe.radius_m as f64,
        max_level: max_level_for_radius(globe.radius_m),
    };
    let mut scratch = std::mem::take(&mut state.scratch);
    select_tiles(&input, &mut scratch);
    // Nearest first: tiles draw in this order (one instanced draw, instance =
    // pool slot), so early-Z rejects the ground hidden behind nearer ground
    // instead of shading it (docs/frame-time-plan.md, overdraw).
    let cam_rel = (origin.cam_pos - origin.origin).as_vec3();
    scratch.sort_by_cached_key(|t| (t.gpu.origin_rel.truncate() - cam_rel).length_squared().to_bits());
    let elapsed = t0.elapsed();
    let count = scratch.len() as u32;
    crate::dev::bench::record_tiles(count, elapsed);

    // Update GPU tile buffer only when the selected tile list changed.
    let changed = state.last_gpu.len() != scratch.len()
        || state
            .last_gpu
            .iter()
            .zip(&scratch)
            .any(|(prev, cur)| *prev != cur.gpu);
    if changed {
        state.last_gpu.clear();
        state.last_gpu.extend(scratch.iter().map(|t| t.gpu));
        if state.last_gpu.is_empty() {
            state.last_gpu.push(TileGpu::default());
        }
        let mut packed: Vec<UVec4> = Vec::with_capacity(state.last_gpu.len() * TILE_VEC4S);
        let f4 = |v: Vec4| UVec4::new(v.x.to_bits(), v.y.to_bits(), v.z.to_bits(), v.w.to_bits());
        for t in &state.last_gpu {
            packed.push(f4(t.origin_rel));
            packed.push(f4(t.p0_span));
            packed.push(f4(t.uv_st));
            packed.push(f4(t.morph));
            packed.push(f4(t.grid_info));
            packed.push(UVec4::new(t.tile_m_int.x as u32, t.tile_m_int.y as u32, t.tile_m_int.z as u32, t.tile_m_int.w as u32));
            packed.push(f4(t.tile_m_frac));
            packed.push(f4(t.anchor_p0));
            packed.push(f4(t.anchor_st));
        }
        let _ = buffers.insert(&state.tile_buffer, ShaderBuffer::new(packed, RenderAssetUsages::RENDER_WORLD));
    }
    state.scratch = scratch;

    // L1-2e: poll & dispatch context tiles (`TileCtx`) for visible band 0/1
    // tiles on the worker thread, capped at <= 2 ms of new tiles per frame.
    state.ctx_cache.set_generation(globe.space_gen);
    state.ctx_cache.poll_ready();
    if globe.elevation.len() == globe.topology.len() && !globe.elevation.is_empty() {
        let finest_leaf_m = (globe.topology.mean_spacing() * globe.radius_m as f64).max(1000.0);
        let ctx_level = sim_detail::ctx::context_tile_level(
            globe.radius_m as f64,
            finest_leaf_m,
            sim_detail::ctx::default_context_tile_m(),
        );
        let mut wanted = Vec::new();
        for t in &state.last_gpu {
            let lvl = t.grid_info.w.round() as u8;
            if lvl + 2 < ctx_level {
                continue;
            }
            let dir_sim = crate::util::math::to_sim(t.p0_span.truncate());
            let key = sim_detail::ctx::context_key_for_dir(dir_sim, ctx_level);
            if !wanted.contains(&key) {
                wanted.push(key);
            }
        }
        if !wanted.is_empty() {
            let need_snap = state.ctx_snap.as_ref().is_none_or(|(g, _)| *g != globe.space_gen);
            if need_snap {
                let snap = std::sync::Arc::new(sim_detail::ctx::CtxWorldSnapshot {
                    space: globe.topology.space.clone(),
                    radius_m: globe.radius_m as f64,
                    sea_level_m: globe.sea_level,
                    elevation_m: std::sync::Arc::new(globe.elevation.clone()),
                    roughness_m: std::sync::Arc::new(globe.roughness.clone()),
                    regolith_m: (!globe.regolith_m.is_empty()).then(|| std::sync::Arc::new(globe.regolith_m.clone())),
                    top_material: (!globe.top_material.is_empty()).then(|| std::sync::Arc::new(globe.top_material.clone())),
                    sub_material: (!globe.sub_material.is_empty()).then(|| std::sync::Arc::new(globe.sub_material.clone())),
                    bedding_dip_deg: (!globe.bedding_dip_deg.is_empty()).then(|| std::sync::Arc::new(globe.bedding_dip_deg.clone())),
                    exposure_age_yr: (!globe.exposure_age_yr.is_empty()).then(|| std::sync::Arc::new(globe.exposure_age_yr.clone())),
                });
                state.ctx_snap = Some((globe.space_gen, snap));
            }
            if let Some(snap) = state.ctx_snap.as_ref().map(|(_, s)| std::sync::Arc::clone(s)) {
                state.ctx_cache.request_batch(&wanted, &snap);
            }
        }
    }

    sync_tile_pool(&mut commands, &mut state, count, changed, &mut tile_entities);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_camera_input(
        altitude: f64,
        tilt_rad: f32,
        fov_y: f32,
        viewport_h: f32,
        aspect: f32,
    ) -> SelectInput<'static> {
        let cam_pos = bevy::math::DVec3::new(0.0, 0.0, 1.0 + altitude);
        // Look straight down at planet center when tilt_rad == 0; pitch up
        // toward +Y horizon by `tilt_rad`.
        let forward = (Vec3::NEG_Z * tilt_rad.cos() + Vec3::Y * tilt_rad.sin()).normalize();
        let up = (Vec3::Y * tilt_rad.cos() + Vec3::Z * tilt_rad.sin()).normalize();
        // Floating origin sits at the camera (`Transform::IDENTITY` translation).
        let cam_tf = Transform::IDENTITY.looking_to(forward, up);
        let proj = Projection::Perspective(PerspectiveProjection {
            fov: fov_y,
            aspect_ratio: aspect,
            near: (altitude * 0.02).clamp(1e-8, 0.1) as f32,
            far: 100.0,
            near_clip_plane: Vec4::new(0.0, 0.0, -1.0, -((altitude * 0.02).clamp(1e-8, 0.1) as f32)),
        });
        let clip_from_world = proj.get_clip_from_view() * cam_tf.to_matrix().inverse();
        // Realistic relief scale at this altitude (shown_exaggeration ~15 far, ~3.3 close).
        let exag = if altitude > 0.5 { 15.0 } else if altitude > 0.05 { 6.0 } else { 3.5 };
        let max_relief_radii = (8_000.0f32 * exag / 6.371e6).clamp(0.002, 0.05);
        SelectInput {
            cam_pos,
            floating_origin: cam_pos,
            surface_r: 1.0,
            frustum: FrustumPlanes::from_clip_from_world(clip_from_world),
            fov_y,
            viewport_height_px: viewport_h,
            target_px_at_4k: graphics_config().tile_px,
            max_relief_radii,
            bounds: None,
            relief_k: 0.0,
            radius_m: 6.371e6,
            max_level: max_level_for_radius(6.371e6),
        }
    }

    #[test]
    fn cube_sphere_roundtrip_and_orthogonality() {
        for (face, &(n, r, u)) in FACES.iter().enumerate() {
            assert!((r.cross(u) - n).length() < 1e-6, "face {face} must be right-handed");
            assert!((n.length() - 1.0).abs() < 1e-6);
            assert!((r.length() - 1.0).abs() < 1e-6);
            assert!((u.length() - 1.0).abs() < 1e-6);
            for iy in 1..10 {
                for ix in 1..10 {
                    let u01 = ix as f32 / 10.0;
                    let v01 = iy as f32 / 10.0;
                    let d = cube_to_sphere(face, u01, v01);
                    assert!((d.length() - 1.0).abs() < 1e-6);
                    let d64 = cube_to_sphere_f64(face, u01 as f64, v01 as f64);
                    let diff = (d - Vec3::new(d64[0] as f32, d64[1] as f32, d64[2] as f32)).length();
                    assert!(diff < 1e-6, "f32/f64 mismatch {diff}");
                    let (f2, u2, v2) = sphere_to_cube(d);
                    assert_eq!(f2, face, "face mismatch at ({u01}, {v01})");
                    assert!((u2 - u01).abs() < 1e-5, "u roundtrip {u01} -> {u2}");
                    assert!((v2 - v01).abs() < 1e-5, "v roundtrip {v01} -> {v2}");
                }
            }
        }
    }

    /// `sim_space::cube` owns the face table (docs/sim-space.md §1) and the
    /// tiles derive theirs from it; this checks the axis change (Bevy
    /// `(x, y, z)` = sim `(x, −z, y)`) and the projection agree, point by
    /// point and seam by seam.
    #[test]
    fn faces_match_sim_space() {
        use crate::util::math::to_sim;
        for (face, &(n, r, u)) in FACES.iter().enumerate() {
            let (sn, sr, su) = sim_space::cube::FACES[face];
            for (bevy, sim) in [(n, sn), (r, sr), (u, su)] {
                assert_eq!(to_sim(bevy), sim, "face {face} frame");
            }
            for iy in 0..=16 {
                for ix in 0..=16 {
                    let (uu, vv) = (ix as f64 / 16.0, iy as f64 / 16.0);
                    let b = cube_to_sphere_f64(face, uu, vv);
                    let s = sim_space::cube::face_uv_to_dir(face as u8, uu, vv);
                    let b = [b[0], -b[2], b[1]];
                    let d = (0..3).map(|k| (b[k] - s[k]).abs()).fold(0.0, f64::max);
                    assert!(d < 1e-15, "face {face} ({uu}, {vv}): {d}");
                    // Face choice and (u, v) agree with the tiles' inverse.
                    if (1..16).contains(&ix) && (1..16).contains(&iy) {
                        let (f2, u2, v2) = sphere_to_cube(cube_to_sphere(face, uu as f32, vv as f32));
                        let (g, su2, sv2) = sim_space::cube::dir_to_face_uv(s);
                        assert_eq!(f2 as u8, g);
                        assert!((u2 as f64 - su2).abs() < 1e-5 && (v2 as f64 - sv2).abs() < 1e-5);
                    }
                }
            }
        }
        // The seam table sim-space computes is the twelve seams listed in
        // `cube_seam_continuity_and_morph_match`.
        let edge = |e: u8| sim_space::Edge::ALL[e as usize];
        for &(fa, ea, fb, eb, rev) in &TILE_SEAMS {
            let s = sim_space::cube::seam(fa as u8, edge(ea));
            assert_eq!((s.face, s.edge, s.reversed), (fb as u8, edge(eb), rev), "seam {fa}/{ea}");
        }
    }

    /// Every one of the 12 cube seams: (face_a, edge_a, face_b, edge_b, reversed).
    /// Edge encoding: 0=bottom(v=0), 1=top(v=1), 2=left(u=0), 3=right(u=1).
    const TILE_SEAMS: [(usize, u8, usize, u8, bool); 12] = [
        // 4 vertical side seams
        (0, 2, 4, 3, false), // +X left  == +Z right
        (0, 3, 5, 2, false), // +X right == -Z left
        (1, 2, 5, 3, false), // -X left  == -Z right
        (1, 3, 4, 2, false), // -X right == +Z left
        // 4 +Y seams
        (2, 0, 4, 1, false), // +Y bottom == +Z top
        (2, 3, 0, 1, false), // +Y right  == +X top
        (2, 1, 5, 1, true),  // +Y top    == -Z top (reversed)
        (2, 2, 1, 1, true),  // +Y left   == -X top (reversed)
        // 4 -Y seams
        (3, 1, 4, 0, false), // -Y top    == +Z bottom
        (3, 2, 1, 0, false), // -Y left   == -X bottom
        (3, 0, 5, 0, true),  // -Y bottom == -Z bottom (reversed)
        (3, 3, 0, 0, true),  // -Y right  == +X bottom (reversed)
    ];

    #[test]
    fn cube_seam_continuity_and_morph_match() {
        let seams = TILE_SEAMS;

        let edge_grid = |edge: u8, k: u32| -> (u32, u32) {
            match edge {
                0 => (k, 0),
                1 => (k, TILE_QUADS),
                2 => (0, k),
                3 => (TILE_QUADS, k),
                _ => unreachable!(),
            }
        };

        for (seam_i, &(fa, ea, fb, eb, rev)) in seams.iter().enumerate() {
            for k in 0..=TILE_QUADS {
                let kb = if rev { TILE_QUADS - k } else { k };
                let (gxa, gya) = edge_grid(ea, k);
                let (gxb, gyb) = edge_grid(eb, kb);

                // Unmorphed seam continuity.
                let pa = cube_to_sphere(fa, gxa as f32 / TILE_QUADS as f32, gya as f32 / TILE_QUADS as f32);
                let pb = cube_to_sphere(fb, gxb as f32 / TILE_QUADS as f32, gyb as f32 / TILE_QUADS as f32);
                assert!(
                    (pa - pb).length() < 1e-6,
                    "seam {seam_i} (faces {fa}/{fb}) unmorphed mismatch at k={k}: {pa:?} vs {pb:?}"
                );

                // Morphed seam continuity for every morph value in [0, 1].
                for &m in &[0.0, 0.25, 0.5, 0.75, 1.0] {
                    let (ua, va) = morph_uv(fa, 0.0, 0.0, 1.0, gxa, gya, m);
                    let (ub, vb) = morph_uv(fb, 0.0, 0.0, 1.0, gxb, gyb, m);
                    let ma = cube_to_sphere(fa, ua, va);
                    let mb = cube_to_sphere(fb, ub, vb);
                    assert!(
                        (ma - mb).length() < 1e-5,
                        "seam {seam_i} (faces {fa}/{fb}) morph={m} mismatch at k={k}: {ma:?} vs {mb:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn max_level_scales_with_radius_to_1m_scale() {
        // Earth (6,371 km): ~0.3 m quad edges -> level 20.
        assert_eq!(max_level_for_radius(6.371e6), 20);
        // Super-Earth (2× Earth): one deeper level (21).
        assert_eq!(max_level_for_radius(2.0 * 6.371e6), 21);
        // Small moon (200 km): coarser cap, still >= 6.
        assert!(max_level_for_radius(2.0e5) < 20);
        assert!(max_level_for_radius(2.0e5) >= 6);
    }

    /// K2 precision test (`docs/layer1-plan.md` §2 Checkpoint K2):
    /// Camera at 1.7 m eye height on a world at today's radius maximum
    /// (max `planet.radius` = 2.0× Earth = 12,742 km, tested up to 20,000 km)
    /// over a 5,000 m mountain: tile-relative f32 vertex reconstruction matches
    /// exact f64 world positions with < 1 mm error and < 1 mm jitter as the
    /// camera moves in sub-centimetre steps.
    #[test]
    fn precision_at_eye_height_max_radius_under_1mm() {
        let radius_m = 20_000_000.0_f64; // 3.14× Earth, above planet.radius max
        let mountain_m = 5_000.0_f64;
        let eye_m = 1.7_f64;
        let surface_r = 1.0 + mountain_m / radius_m;
        let alt_r = eye_m / radius_m;
        let max_level = max_level_for_radius(radius_m as f32);
        assert!(max_level >= 21, "expected level >= 21 for 20 Mm planet, got {max_level}");

        // Mirror of WGSL `cube_to_sphere_delta` in f32.
        let wgsl_delta = |face: usize, p0: Vec3, st0: Vec2, inv_l0: f32, duv: Vec2| -> Vec3 {
            let (_, r, u) = FACES[face];
            let ta = Vec2::new((duv.x * (2.0 * FRAC_PI_4)).tan(), (duv.y * (2.0 * FRAC_PI_4)).tan());
            let ds = ta.x * (1.0 + st0.x * st0.x) / (1.0 - st0.x * ta.x);
            let dt = ta.y * (1.0 + st0.y * st0.y) / (1.0 - st0.y * ta.y);
            let q_rel = (r * ds + u * dt) * inv_l0;
            let e = 2.0 * p0.dot(q_rel) + q_rel.dot(q_rel);
            let s1 = (1.0 + e).max(1e-12).sqrt();
            let inv_len = 1.0 / s1;
            let inv_minus_1 = -e / (s1 * (1.0 + s1));
            q_rel * inv_len + p0 * inv_minus_1
        };

        let mut max_err_m = 0.0_f64;
        let mut max_jitter_m = 0.0_f64;
        // Walk camera in 3 mm steps near a non-trivial face interior point (u=0.37, v=0.61).
        let face = 4usize; // +Z
        let base_u = 0.37_f64;
        let base_v = 0.61_f64;
        let size = 1.0 / (1u64 << max_level) as f64;
        let ix = (base_u / size).floor() as u32;
        let iy = (base_v / size).floor() as u32;
        let uc = (ix as f64 + 0.5) * size;
        let vc = (iy as f64 + 0.5) * size;
        let (pc, s0, t0, inv_l0) = cube_tile_center_f64(face, uc, vc);

        let mut prev_vertex_planet: Option<Vec<bevy::math::DVec3>> = None;
        for step_i in 0..8 {
            let walk_m = step_i as f64 * 0.003;
            let cam_dir = bevy::math::DVec3::from_array(cube_to_sphere_f64(face, uc + walk_m / (radius_m * 1.5), vc));
            let cam_pos = cam_dir * (surface_r + alt_r);
            let origin_rel = (pc * surface_r - cam_pos).as_vec3();
            let ref_h = (surface_r - 1.0) as f32;

            let mut cur_verts = Vec::new();
            for gy in [0u32, 8, 16, 24, TILE_QUADS] {
                for gx in [0u32, 8, 16, 24, TILE_QUADS] {
                    let step_f32 = size as f32 / TILE_QUADS as f32;
                    let duv = Vec2::new(
                        (gx as f32 - TILE_QUADS as f32 * 0.5) * step_f32,
                        (gy as f32 - TILE_QUADS as f32 * 0.5) * step_f32,
                    );
                    let delta_up = wgsl_delta(face, pc.as_vec3(), Vec2::new(s0 as f32, t0 as f32), inv_l0 as f32, duv);
                    // Simulate local relief variation of ±0.8 m around mountain_m.
                    let h_m = mountain_m + 0.8 * ((gx as f64 * 0.3).sin());
                    let h_r = (h_m / radius_m) as f32;
                    let local_rel = origin_rel + delta_up * (1.0 + h_r) + pc.as_vec3() * (h_r - ref_h);
                    let reconstructed_planet = cam_pos + local_rel.as_dvec3();

                    let u_exact = (ix as f64 + gx as f64 / TILE_QUADS as f64) * size;
                    let v_exact = (iy as f64 + gy as f64 / TILE_QUADS as f64) * size;
                    let exact_planet = bevy::math::DVec3::from_array(cube_to_sphere_f64(face, u_exact, v_exact)) * (1.0 + h_m / radius_m);

                    let err_m = (reconstructed_planet - exact_planet).length() * radius_m;
                    max_err_m = max_err_m.max(err_m);
                    cur_verts.push(reconstructed_planet);
                }
            }
            if let Some(prev) = &prev_vertex_planet {
                for (a, b) in prev.iter().zip(&cur_verts) {
                    max_jitter_m = max_jitter_m.max((*a - *b).length() * radius_m);
                }
            }
            prev_vertex_planet = Some(cur_verts);
        }
        eprintln!(
            "K2 precision (R={:.0} km, eye={eye_m} m, level={max_level}): max_err={:.4} mm, max_jitter={:.4} mm",
            radius_m / 1000.0,
            max_err_m * 1000.0,
            max_jitter_m * 1000.0
        );
        assert!(max_err_m < 1e-3, "vertex error {:.4} mm >= 1 mm", max_err_m * 1000.0);
        assert!(max_jitter_m < 1e-3, "vertex jitter {:.4} mm >= 1 mm", max_jitter_m * 1000.0);

        // Verify adjacent tiles at level 18 meet to < 1 mm along their shared edge.
        let lvl = 18u32;
        let sz = 1.0 / (1u64 << lvl) as f64;
        let ix0 = (0.37 / sz).floor() as u32;
        let iy0 = (0.61 / sz).floor() as u32;
        let eval_edge = |ix: u32, iy: u32, gx: u32, gy: u32| -> bevy::math::DVec3 {
            let uc = (ix as f64 + 0.5) * sz;
            let vc = (iy as f64 + 0.5) * sz;
            let (pc, s0, t0, inv_l0) = cube_tile_center_f64(face, uc, vc);
            let cam_dir = bevy::math::DVec3::from_array(cube_to_sphere_f64(face, uc, vc));
            let cam_pos = cam_dir * (surface_r + 100.0 / radius_m);
            let origin_rel = (pc * surface_r - cam_pos).as_vec3();
            let step_f32 = sz as f32 / TILE_QUADS as f32;
            let duv = Vec2::new(
                (gx as f32 - TILE_QUADS as f32 * 0.5) * step_f32,
                (gy as f32 - TILE_QUADS as f32 * 0.5) * step_f32,
            );
            let delta_up = wgsl_delta(face, pc.as_vec3(), Vec2::new(s0 as f32, t0 as f32), inv_l0 as f32, duv);
            let h_r = (mountain_m / radius_m) as f32;
            let ref_h = (surface_r - 1.0) as f32;
            let local = origin_rel + delta_up * (1.0 + h_r) + pc.as_vec3() * (h_r - ref_h);
            cam_pos + local.as_dvec3()
        };
        let p_right = eval_edge(ix0, iy0, TILE_QUADS, 16);
        let p_left = eval_edge(ix0 + 1, iy0, 0, 16);
        let seam_mm = (p_right - p_left).length() * radius_m * 1000.0;
        eprintln!("level-18 adjacent tile seam gap: {seam_mm:.4} mm");
        assert!(seam_mm < 1.0, "adjacent tile seam gap {seam_mm:.4} mm >= 1 mm");
    }

    #[test]
    fn quadtree_tile_counts_and_culling_across_altitudes() {
        let mut out = Vec::new();
        let views = [
            ("globe (2.9r)", 2.9, 0.0, 0.70, 20usize, 200usize),
            ("limb (0.3r)", 0.3, 0.55, 0.84, 30, 320),
            ("orbit-150km (0.0235r)", 0.0235, 0.95, 0.96, 30, 420),
            ("land-38km (0.006r)", 0.006, 1.15, 1.00, 30, 450),
            ("land-lowest (0.004r)", 0.004, 1.20, 1.00, 30, 450),
        ];

        for &(name, alt, tilt, fov, lo, hi) in &views {
            let input_4k = test_camera_input(alt, tilt, fov, 2160.0, 16.0 / 9.0);
            let t0 = Instant::now();
            select_tiles(&input_4k, &mut out);
            let sel_us = t0.elapsed().as_secs_f64() * 1e6;
            let count_4k = out.len();
            let tris_4k = count_4k * (TILE_QUADS * TILE_QUADS * 2) as usize;
            let max_lvl = out.iter().map(|t| t.level).max().unwrap_or(0);
            let min_lvl = out.iter().map(|t| t.level).min().unwrap_or(0);
            eprintln!("tiles [{name}]: {count_4k} tiles ({}k tris), levels {min_lvl}..={max_lvl}, select {sel_us:.1} us", tris_4k / 1000);
            assert!(
                (lo..=hi).contains(&count_4k),
                "{name}: expected {lo}..={hi} tiles, got {count_4k}"
            );

            // Runtime viewport scaling (LD3): 1440p scales target_px proportionally,
            // preserving identical angular tile selection.
            let input_1440 = test_camera_input(alt, tilt, fov, 1440.0, 16.0 / 9.0);
            let mut out_1440 = Vec::new();
            select_tiles(&input_1440, &mut out_1440);
            assert_eq!(count_4k, out_1440.len(), "{name}: 4K and 1440p should keep same angular selection");
        }

        // Camera looking directly away from the planet selects 0 tiles.
        let cam_pos = bevy::math::DVec3::new(0.0, 0.0, 3.9);
        let cam_tf = Transform::IDENTITY.looking_to(Vec3::Z, Vec3::Y);
        let proj = Projection::Perspective(PerspectiveProjection {
            fov: 0.70,
            aspect_ratio: 16.0 / 9.0,
            near: 1e-4,
            far: 100.0,
            near_clip_plane: Vec4::new(0.0, 0.0, -1.0, -1e-4),
        });
        let away = SelectInput {
            cam_pos,
            floating_origin: cam_pos,
            surface_r: 1.0,
            frustum: FrustumPlanes::from_clip_from_world(proj.get_clip_from_view() * cam_tf.to_matrix().inverse()),
            fov_y: 0.70,
            viewport_height_px: 2160.0,
            target_px_at_4k: graphics_config().tile_px,
            max_relief_radii: 0.02,
            bounds: None,
            relief_k: 0.0,
            radius_m: 6.371e6,
            max_level: MAX_LEVEL,
        };
        select_tiles(&away, &mut out);
        assert_eq!(out.len(), 0, "camera looking away from planet must cull all tiles");
    }

    #[test]
    fn quadtree_2to1_balance_morph_continuity_and_limb_refinement() {
        let mut out = Vec::new();
        for &(alt, tilt, fov) in &[
            (2.9f64, 0.0f32, 0.70f32),
            (1.0, 0.2, 0.76),
            (0.3, 0.55, 0.84),
            (0.06, 0.85, 0.92),
            (0.0235, 0.95, 0.96),
            (0.006, 1.15, 1.00),
            (0.004, 1.20, 1.00),
            (1.7 / 6.371e6, 1.45, 1.00),
        ] {
            let input = test_camera_input(alt, tilt, fov, 2160.0, 16.0 / 9.0);
            select_tiles(&input, &mut out);
            assert!(!out.is_empty());

            // Check every pair of same-face edge-adjacent tiles for 2:1 balance
            // and morph == 1.0 along the shared edge of the finer tile.
            let eps = 1e-12;
            for i in 0..out.len() {
                for j in (i + 1)..out.len() {
                    let (a, b) = (out[i], out[j]);
                    if a.face != b.face {
                        continue;
                    }
                    let u_overlap = (a.u0.max(b.u0), (a.u0 + a.size).min(b.u0 + b.size));
                    let v_overlap = (a.v0.max(b.v0), (a.v0 + a.size).min(b.v0 + b.size));
                    let share_h = (v_overlap.1 - v_overlap.0).abs() < eps && u_overlap.1 - u_overlap.0 > eps;
                    let share_v = (u_overlap.1 - u_overlap.0).abs() < eps && v_overlap.1 - v_overlap.0 > eps;
                    if !share_h && !share_v {
                        continue;
                    }
                    let diff = a.level.abs_diff(b.level);
                    assert!(
                        diff <= 1,
                        "2:1 balance violated at alt={alt}: level {} adjacent to level {}",
                        a.level,
                        b.level
                    );
                    if diff == 1 {
                        let fine = if a.level > b.level { a } else { b };
                        for k in 0..=8 {
                            let f = k as f64 / 8.0;
                            let (u, v) = if share_h {
                                (u_overlap.0 + (u_overlap.1 - u_overlap.0) * f, v_overlap.0)
                            } else {
                                (u_overlap.0, v_overlap.0 + (v_overlap.1 - v_overlap.0) * f)
                            };
                            let up = bevy::math::DVec3::from_array(cube_to_sphere_f64(fine.face as usize, u, v));
                            let d_eff = effective_distance_f64(input.cam_pos, up, input.surface_r);
                            let morph = ((d_eff - fine.gpu.morph.x as f64) / (fine.gpu.morph.y as f64 - fine.gpu.morph.x as f64)).clamp(0.0, 1.0);
                            assert!(
                                morph >= 0.999,
                                "T-junction crack at alt={alt}: fine level {} edge has morph={morph} < 1.0 (d_eff={d_eff}, end={})",
                                fine.level,
                                fine.gpu.morph.y
                            );
                        }
                    }
                }
            }

            // Worst-case chord sag across all selected tiles stays well below LIMB_SLACK (2e-4).
            for t in &out {
                let max_edge = (std::f64::consts::FRAC_PI_2 / TILE_QUADS as f64) * t.size;
                let sag = max_edge * max_edge / 8.0;
                assert!(sag < 2e-4, "chord sag {sag} exceeds LIMB_SLACK at level {}", t.level);
            }
        }

        // Verify limb refinement at globe view: silhouette tiles refine finer than nadir.
        let globe_in = test_camera_input(2.9, 0.0, 0.70, 2160.0, 16.0 / 9.0);
        select_tiles(&globe_in, &mut out);
        // (The tile whose centre is nearest the nadir: a fixed cap around it
        // holds no tile centre when tiles are large.)
        let nadir_lvl = out
            .iter()
            .max_by(|a, b| {
                let up = |t: &SelectedTile| bevy::math::DVec3::from_array(cube_to_sphere_f64(t.face as usize, t.u0 + 0.5 * t.size, t.v0 + 0.5 * t.size)).z;
                up(a).total_cmp(&up(b))
            })
            .map(|t| t.level)
            .unwrap();
        let limb_lvl = out
            .iter()
            .filter(|t| {
                let pc = bevy::math::DVec3::from_array(cube_to_sphere_f64(t.face as usize, t.u0 + 0.5 * t.size, t.v0 + 0.5 * t.size));
                pc.dot(bevy::math::DVec3::Z) < 0.45
            })
            .map(|t| t.level)
            .max()
            .unwrap();
        assert!(
            limb_lvl > nadir_lvl,
            "limb tiles should refine finer than nadir ({limb_lvl} vs {nadir_lvl})"
        );

        // Verify morph continuity and monotonicity in [0, 1].
        let sample = out[0].gpu.morph;
        let mut prev = 0.0f32;
        for step in 0..=100 {
            let d = sample.y * 1.5 * step as f32 / 100.0;
            let m = ((d - sample.x) / (sample.y - sample.x)).clamp(0.0, 1.0);
            assert!((0.0..=1.0).contains(&m));
            assert!(m + 1e-6 >= prev, "morph must be monotonically non-decreasing");
            prev = m;
        }
    }

    /// Regression test for the wall-glitch bug: jumping from a low-tile view
    /// (e.g. `globe` at 138 tiles) to a stationary high-tile view exceeding
    /// `INITIAL_POOL` (e.g. `land-lowest` at 553 tiles) previously spawned the
    /// extra pool entities with `Visibility::Hidden` via deferred `Commands`,
    /// leaving slots `INITIAL_POOL..count` invisible for the entire still view.
    #[test]
    fn pool_growth_makes_new_tiles_visible_immediately() {
        #[derive(Resource, Default)]
        struct StepInput {
            count: u32,
            changed: bool,
        }

        fn drive(
            mut commands: Commands,
            input: Res<StepInput>,
            mut state: ResMut<TileState>,
            mut tiles: Query<(&TileMesh, &mut Visibility), Without<LegacyGlobeMesh>>,
        ) {
            sync_tile_pool(&mut commands, &mut state, input.count, input.changed, &mut tiles);
        }

        let mut world = World::new();
        let grid_mesh = Handle::<Mesh>::default();
        let material = Handle::<TileMaterial>::default();
        for slot in 0..INITIAL_POOL as u32 {
            world.spawn((
                TileMesh(slot),
                Mesh3d(grid_mesh.clone()),
                MeshMaterial3d(material.clone()),
                MeshTag::new(slot),
                Transform::IDENTITY,
                NoFrustumCulling,
                Visibility::Hidden,
            ));
        }
        world.insert_resource(TileState {
            grid_mesh,
            material,
            space_tree: Handle::default(),
            space_samples: Handle::default(),
            tile_buffer: Handle::default(),
            dummy_relief: Handle::default(),
            dummy_ground: Handle::default(),
            pool_size: INITIAL_POOL as u32,
            last_active: 0,
            scratch: Vec::new(),
            no_cull: false,
            last_gpu: Vec::new(),
            target_px_at_4k: graphics_config().tile_px,
            ctx_cache: sim_detail::ctx::TileCtxCache::new(32, sim_detail::ctx::CTX_BUDGET_MS),
            ctx_snap: None,
        });
        world.insert_resource(StepInput::default());

        let mut schedule = Schedule::default();
        schedule.add_systems(drive);

        let assert_vis = |world: &mut World, expected_visible: u32, label: &str| {
            let mut q = world.query::<(&TileMesh, &Visibility)>();
            let mut visible = 0u32;
            let mut total = 0u32;
            for (tile, vis) in q.iter(world) {
                total += 1;
                let want = if tile.0 < expected_visible { Visibility::Inherited } else { Visibility::Hidden };
                assert_eq!(*vis, want, "{label}: slot {} visibility mismatch", tile.0);
                if *vis == Visibility::Inherited {
                    visible += 1;
                }
            }
            assert_eq!(visible, expected_visible, "{label}: visible tile count");
            assert!(total >= expected_visible, "{label}: total pooled entities");
        };

        // Frame 1: globe view (below INITIAL_POOL).
        *world.resource_mut::<StepInput>() = StepInput { count: 138, changed: true };
        schedule.run(&mut world);
        assert_vis(&mut world, 138, "globe");

        // Frame 2: jump straight to land-lowest (exceeds INITIAL_POOL).
        *world.resource_mut::<StepInput>() = StepInput { count: 553, changed: true };
        schedule.run(&mut world);
        assert_eq!(world.resource::<TileState>().pool_size, 553);
        assert_vis(&mut world, 553, "land-lowest frame 1");

        // Frame 3: still camera on land-lowest (changed == false).
        *world.resource_mut::<StepInput>() = StepInput { count: 553, changed: false };
        schedule.run(&mut world);
        assert_vis(&mut world, 553, "land-lowest still frame 2");

        // Frame 4: jump to sea-lowest (grows pool a second time).
        *world.resource_mut::<StepInput>() = StepInput { count: 817, changed: true };
        schedule.run(&mut world);
        assert_eq!(world.resource::<TileState>().pool_size, 817);
        assert_vis(&mut world, 817, "sea-lowest");

        // Frame 5: back to globe (shrinks active count, hides surplus slots).
        *world.resource_mut::<StepInput>() = StepInput { count: 138, changed: true };
        schedule.run(&mut world);
        assert_vis(&mut world, 138, "return to globe");
    }
}
