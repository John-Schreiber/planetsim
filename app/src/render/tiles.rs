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
//! - **Lookup texture:** one 6-layer `Rgba32Uint` `Texture2DArray` baked once
//!   per planet mesh level (`CellLookup`), storing the domain-warped cell
//!   indices and packed 16-bit barycentric weights (`refine::warp_dir`). The
//!   vertex shader bilinearly interpolates across the 4 surrounding texels so
//!   coasts and cell boundaries stay smooth at every zoom.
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

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
use std::sync::Arc;
use std::time::Instant;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, MeshTag, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat, TextureViewDescriptor,
    TextureViewDimension,
};
use bevy::render::storage::ShaderBuffer;
use bevy::window::PrimaryWindow;
use rayon::prelude::*;

use crate::input::mapview::MapView;
use crate::render::effects::{GLOBE_TILE_SHADER, GLOBE_VERTEX_SHADER, GlobeMaterial, GlobeUniform};
use crate::render::globe::{Globe, LegacyGlobeMesh};
use crate::util::math::{to_bevy, to_bevy_f64};

// ---------------------------------------------------------------- constants

/// Quads per tile side (33×33 vertices, 2048 triangles per tile).
pub(crate) const TILE_QUADS: u32 = 32;

/// Maximum quadtree subdivision depth (level 0 = whole face, level 12 = 4096²
/// tiles per face, ~76 m quad edges at Earth radius).
pub(crate) const MAX_LEVEL: u32 = 12;

/// Default target triangle edge in physical pixels at 4K (2160 px height),
/// scaled by actual runtime viewport height so 1440p and 4K keep the same
/// angular detail (`LD3`).
pub(crate) const TARGET_PX_AT_4K: f32 = 8.0;

/// Reference screen height for [`TARGET_PX_AT_4K`].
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
    format!(
        "const TILE_QUADS: u32 = {TILE_QUADS}u;\nconst TILE_FRAC_PI_4: f32 = {:?};\nconst TILE_FRAC_PI_2: f32 = {:?};\n{}",
        FRAC_PI_4,
        FRAC_PI_2,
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

/// [`FACES`] in double precision, for the lookup bake.
const FACES_F64: [([f64; 3], [f64; 3], [f64; 3]); 6] = {
    let mut out = [([0.0; 3], [0.0; 3], [0.0; 3]); 6];
    let mut f = 0;
    while f < 6 {
        let (n, r, u) = sim_space::cube::FACES[f];
        out[f] = (to_bevy_f64(n), to_bevy_f64(r), to_bevy_f64(u));
        f += 1;
    }
    out
};

/// Map `(face, u01, v01)` with `u01, v01 ∈ [0, 1]` to a unit direction on the
/// sphere (Bevy axes) via the tangent (equiangular) cube projection.
#[inline]
pub(crate) fn cube_to_sphere(face: usize, u01: f32, v01: f32) -> Vec3 {
    let (n, r, u) = FACES[face];
    let s = ((u01 * 2.0 - 1.0) * FRAC_PI_4).tan();
    let t = ((v01 * 2.0 - 1.0) * FRAC_PI_4).tan();
    (n + r * s + u * t).normalize()
}

/// Double-precision cube-to-sphere mapping (Bevy axes) for the lookup bake.
#[inline]
pub(crate) fn cube_to_sphere_f64(face: usize, u01: f64, v01: f64) -> [f64; 3] {
    let (n, r, u) = FACES_F64[face];
    let s = ((u01 * 2.0 - 1.0) * std::f64::consts::FRAC_PI_4).tan();
    let t = ((v01 * 2.0 - 1.0) * std::f64::consts::FRAC_PI_4).tan();
    let p = [n[0] + r[0] * s + u[0] * t, n[1] + r[1] * s + u[1] * t, n[2] + r[2] * s + u[2] * t];
    let inv = 1.0 / (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    [p[0] * inv, p[1] * inv, p[2] * inv]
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
    let inv_quarter_pi = 4.0 / PI;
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

// ------------------------------------------------------------ lookup bake

/// Cube-map lookup texture data baked once per simulation mesh level.
///
/// Layout: 6 face layers × `res × res` texels (`Rgba32Uint`), node-centered so
/// texel `0` sits on face coordinate `0.0` (`-1`) and texel `res - 1` sits on
/// `1.0` (`+1`), guaranteeing identical 3D positions along shared cube edges.
/// Each texel stores `[cell0, cell1, cell2, pack_unorm16x2(w0, w1)]`.
pub(crate) struct CellLookup {
    pub(crate) res: u32,
    pub(crate) texels: Vec<[u32; 4]>,
}

/// Lookup resolution per cube face for a simulation mesh subdivision level.
/// Sized so a texel is under a pixel at 4K globe view (`1024²` at L6+) while
/// keeping low-level test meshes fast to bake.
pub(crate) fn lookup_res_for(level: u32) -> u32 {
    match level {
        0..=3 => 128,
        4 => 256,
        5 => 512,
        _ => 1024,
    }
}

#[inline]
fn pack_weights(w: [f64; 3]) -> u32 {
    let w0 = (w[0].clamp(0.0, 1.0) * 65535.0).round() as u32;
    let w1 = ((w[1].clamp(0.0, 1.0) * 65535.0).round() as u32).min(65535u32.saturating_sub(w0));
    w0 | (w1 << 16)
}

/// Bake the 6-face domain-warped cell lookup for `topology`.
///
/// Uses the exact same warp (`refine::warp_dir` + `refine::warp_noises`) as
/// `refine.rs`; each texel holds the space's three heaviest kernel leaves
/// at the warped direction (`Topology::locate3`), renormalised (decision 32
/// in the 0c worklog: the plan's four leaves wait for layer 1's lookup by
/// key). Parallel over `(face, row)`, deterministic.
pub(crate) fn bake_lookup(topology: &crate::render::topology::Topology) -> CellLookup {
    let res = lookup_res_for(topology.level);
    let r = res as usize;
    let spacing = topology.mean_spacing();
    let noises = crate::render::refine::warp_noises();
    let inv_span = 1.0 / (r - 1) as f64;
    let mut texels = vec![[0u32; 4]; 6 * r * r];

    texels.par_chunks_mut(r).enumerate().for_each(|(row_idx, row)| {
        let face = row_idx / r;
        let y = row_idx % r;
        let v01 = y as f64 * inv_span;
        for (x, out) in row.iter_mut().enumerate() {
            let u01 = x as f64 * inv_span;
            let bevy_d = cube_to_sphere_f64(face, u01, v01);
            // Bevy (x, y, z) → simulation (x, -z, y) (`util::math::to_sim`).
            let sim_d = [bevy_d[0], -bevy_d[2], bevy_d[1]];
            let warped = crate::render::refine::warp_dir(sim_d, spacing, &noises);
            let (tri, w) = topology.locate3(warped);
            *out = [tri[0], tri[1], tri[2], pack_weights(w.map(|x| x as f64))];
        }
    });

    CellLookup { res, texels }
}

impl CellLookup {
    /// Convert baked lookup texels into a 6-layer `Rgba32Uint` `Texture2DArray`.
    pub(crate) fn to_image(&self) -> Image {
        let bytes: Vec<u8> = self
            .texels
            .iter()
            .flat_map(|t| t.iter().flat_map(|w| w.to_le_bytes()))
            .collect();
        let mut image = Image::new(
            Extent3d { width: self.res, height: self.res, depth_or_array_layers: 6 },
            TextureDimension::D2,
            bytes,
            TextureFormat::Rgba32Uint,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_view_descriptor = Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..default()
        });
        image
    }
}

// ------------------------------------------------------------ GPU structs

/// Per-tile descriptor uploaded in a storage buffer (`@group(3) @binding(16)`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub(crate) struct TileGpu {
    /// `xy`: tile origin `(u0, v0)` in `[0, 1]²`; `z`: tile span `size`; `w`: face index `0..=5`.
    pub(crate) rect: Vec4,
    /// `x`: `morph_start`, `y`: `morph_end`, `z`: `limb_min`, `w`: `limb_ndotv_width`.
    pub(crate) morph: Vec4,
}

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

    /// True if a bounding sphere `(center, radius)` lies completely outside any
    /// frustum plane.
    #[inline]
    pub(crate) fn culls_sphere(&self, center: Vec3, radius: f32) -> bool {
        for &(n, d) in &self.planes[..self.count] {
            if n.dot(center) + d < -radius {
                return true;
            }
        }
        false
    }
}

/// Inputs for one frame of CDLOD tile selection.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectInput {
    pub(crate) cam_pos: Vec3,
    pub(crate) frustum: FrustumPlanes,
    pub(crate) fov_y: f32,
    /// Actual physical viewport height in pixels (detected at runtime).
    pub(crate) viewport_height_px: f32,
    /// Target edge length in pixels at 4K (2160 px height).
    pub(crate) target_px_at_4k: f32,
    /// Conservative upper bound on terrain relief height above unit sphere (planet radii).
    pub(crate) max_relief_radii: f32,
}

/// Selected leaf tile metadata.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectedTile {
    #[cfg(test)]
    pub(crate) face: u8,
    #[cfg(test)]
    pub(crate) level: u8,
    #[cfg(test)]
    pub(crate) u0: f32,
    #[cfg(test)]
    pub(crate) v0: f32,
    #[cfg(test)]
    pub(crate) size: f32,
    pub(crate) gpu: TileGpu,
}

/// Smooth limb effective-distance multiplier matching `globe_vertex.wesl`.
/// Uses `|ndotv|` so the boost peaks strictly on the silhouette (`ndotv = 0`)
/// and fades away both toward the camera and behind the horizon.
#[inline]
pub(crate) fn limb_factor(abs_ndotv: f32) -> f32 {
    let t = crate::util::math::smoothstep(0.0, LIMB_NDOTV_WIDTH, abs_ndotv.abs().clamp(0.0, 1.0));
    LIMB_MIN_FACTOR + (1.0 - LIMB_MIN_FACTOR) * t
}

/// Effective distance at a unit-sphere point `up`, matching `globe_vertex.wesl`.
#[cfg(test)]
#[inline]
pub(crate) fn effective_distance(cam_pos: Vec3, up: Vec3) -> f32 {
    let to_cam = cam_pos - up;
    let dist = to_cam.length();
    let abs_ndotv = if dist > 1e-6 { up.dot(to_cam / dist).abs() } else { 1.0 };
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
pub(crate) fn split_distance(level: u32, fov_y: f32, viewport_height_px: f32, target_px_at_4k: f32) -> f32 {
    let h = viewport_height_px.max(64.0);
    let target_px = (target_px_at_4k * (h / REFERENCE_HEIGHT_PX)).max(1.0);
    let proj_k = h / (2.0 * (fov_y * 0.5).tan().max(1e-4));
    let edge_l = MEAN_QUAD_EDGE_0 / (1u32 << level) as f32;
    edge_l * (proj_k / target_px)
}

/// Select visible CDLOD leaf tiles across all 6 cube faces for `input`.
pub(crate) fn select_tiles(input: &SelectInput, out: &mut Vec<SelectedTile>) {
    out.clear();
    let cam_r = input.cam_pos.length().max(1e-4);
    let cam_dir = input.cam_pos / cam_r;
    let r_max = 1.0 + input.max_relief_radii.max(0.002);
    let horizon_angle = if cam_r > 1.0 { (1.0 / cam_r).clamp(-1.0, 1.0).acos() } else { 0.0 };
    let peak_dip = (1.0 / r_max).clamp(-1.0, 1.0).acos();
    let max_vis_angle = horizon_angle + peak_dip + 0.015;

    let mut splits = [0.0f32; (MAX_LEVEL as usize) + 2];
    for (l, slot) in splits.iter_mut().enumerate() {
        *slot = split_distance(l as u32, input.fov_y, input.viewport_height_px, input.target_px_at_4k);
    }

    struct Ctx<'a> {
        input: &'a SelectInput,
        cam_r: f32,
        cam_dir: Vec3,
        horizon_angle: f32,
        r_max: f32,
        r_mid: f32,
        max_vis_angle: f32,
        splits: [f32; (MAX_LEVEL as usize) + 2],
    }

    let ctx = Ctx {
        input,
        cam_r,
        cam_dir,
        horizon_angle,
        r_max,
        r_mid: 0.5 * (1.0 + r_max),
        max_vis_angle,
        splits,
    };

    fn visit(ctx: &Ctx<'_>, face: usize, level: u32, u0: f32, v0: f32, size: f32, out: &mut Vec<SelectedTile>) {
        let half = 0.5 * size;
        let pc = cube_to_sphere(face, u0 + half, v0 + half);
        let c00 = cube_to_sphere(face, u0, v0);
        let c10 = cube_to_sphere(face, u0 + size, v0);
        let c01 = cube_to_sphere(face, u0, v0 + size);
        let c11 = cube_to_sphere(face, u0 + size, v0 + size);

        // Spherical cap enclosing the tile (exact at the 4 corners).
        let min_dot = pc.dot(c00).min(pc.dot(c10)).min(pc.dot(c01)).min(pc.dot(c11)).clamp(-1.0, 1.0);
        let alpha = min_dot.acos();
        let pc_angle = pc.dot(ctx.cam_dir).clamp(-1.0, 1.0).acos();

        // Horizon / backface culling.
        if pc_angle - alpha > ctx.max_vis_angle {
            return;
        }

        // Exact bounding sphere of the displaced spherical cap `r ∈ [1, r_max]`.
        let sphere_center = pc * ctx.r_mid;
        let rc = ctx.r_mid;
        let d1_sq = (1.0 + rc * rc - 2.0 * rc * min_dot).max(0.0);
        let d2_sq = (ctx.r_max * ctx.r_max + rc * rc - 2.0 * ctx.r_max * rc * min_dot).max(0.0);
        let sphere_radius = d1_sq.max(d2_sq).sqrt();

        // Frustum culling.
        if ctx.input.frustum.culls_sphere(sphere_center, sphere_radius) {
            return;
        }

        // Exact conservative lower bound on `d_eff(p)` over the spherical cap.
        // `ndotv(theta)` crosses zero at `theta == horizon_angle`, so the
        // minimum of `|ndotv|` over `[theta_min, theta_max]` is 0 when the cap
        // straddles the horizon and `min(|ndotv(theta_min)|, |ndotv(theta_max)|)`
        // otherwise.
        let theta_min = (pc_angle - alpha).max(0.0);
        let theta_max = (pc_angle + alpha).min(PI);
        let cos_min = theta_min.cos();
        let min_d = (ctx.cam_r * ctx.cam_r + 1.0 - 2.0 * ctx.cam_r * cos_min).max(0.0).sqrt();
        let min_abs_ndotv = if theta_min <= ctx.horizon_angle && theta_max >= ctx.horizon_angle {
            0.0
        } else {
            let ndotv_at = |cos_t: f32, d: f32| {
                if d > 1e-6 { ((ctx.cam_r * cos_t - 1.0) / d).abs() } else { 1.0 }
            };
            let cos_max = theta_max.cos();
            let max_d = (ctx.cam_r * ctx.cam_r + 1.0 - 2.0 * ctx.cam_r * cos_max).max(1e-12).sqrt();
            ndotv_at(cos_min, min_d).min(ndotv_at(cos_max, max_d))
        };
        let min_d_eff = min_d * limb_factor(min_abs_ndotv);

        // Always split level 0 so chord sag stays well under LIMB_SLACK even
        // at MAX_ALTITUDE; split finer levels whenever the cap enters the next
        // level's effective distance range.
        if level < MAX_LEVEL && (level == 0 || min_d_eff < ctx.splits[(level + 1) as usize]) {
            let next = level + 1;
            visit(ctx, face, next, u0, v0, half, out);
            visit(ctx, face, next, u0 + half, v0, half, out);
            visit(ctx, face, next, u0, v0 + half, half, out);
            visit(ctx, face, next, u0 + half, v0 + half, half, out);
            return;
        }

        let morph_end = ctx.splits[level as usize] * MORPH_END_RATIO;
        let morph_start = morph_end * MORPH_START_RATIO;
        let gpu = TileGpu {
            rect: Vec4::new(u0, v0, size, face as f32),
            morph: Vec4::new(morph_start, morph_end, LIMB_MIN_FACTOR, LIMB_NDOTV_WIDTH),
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
        visit(&ctx, face, 0, 0.0, 0.0, 1.0, out);
    }
}

// -------------------------------------------------------------- material

/// Material for CDLOD globe tiles: shares `GlobeUniform`, cell data, noise,
/// waves, sky LUT, and life tiles with `GlobeMaterial`, plus focus-patch
/// delta/ground textures (bindings 2, 7, 8, 9), the 6-layer cell-lookup
/// texture (15), and per-tile storage buffer (16) (`@if(GLOBE_TILES)`).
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
    /// 6-layer `Rgba32Uint` cube-map lookup (`CellLookup`); the fragment
    /// shader reads it for the per-pixel coast (`coast_tiles.wgsl`).
    #[texture(15, dimension = "2d_array", sample_type = "u_int", visibility(vertex, fragment))]
    pub(crate) cell_lookup: Handle<Image>,
    /// Per-tile descriptors indexed by `mesh_functions::get_tag(instance_index)`.
    #[storage(16, read_only, visibility(vertex))]
    pub(crate) tiles: Handle<ShaderBuffer>,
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
    pub(crate) cell_lookup: Handle<Image>,
    pub(crate) tile_buffer: Handle<ShaderBuffer>,
    /// Safe 1×1 dummy focus-patch textures bound when no focus patch is active.
    pub(crate) dummy_relief: Handle<Image>,
    pub(crate) dummy_ground: Handle<Image>,
    pub(crate) pool_size: u32,
    pub(crate) last_active: u32,
    pub(crate) scratch: Vec<SelectedTile>,
    pub(crate) last_gpu: Vec<TileGpu>,
    pub(crate) target_px_at_4k: f32,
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

/// Initial baked lookup created in `SimBridgePlugin` and consumed by [`setup`].
#[derive(Resource)]
pub(crate) struct InitialLookup(pub(crate) Option<Arc<CellLookup>>);

pub(crate) fn setup(
    mut commands: Commands,
    globe: Res<Globe>,
    mut initial: ResMut<InitialLookup>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<TileMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let lookup = initial
        .0
        .take()
        .unwrap_or_else(|| Arc::new(bake_lookup(&globe.topology)));
    let cell_lookup = images.add(lookup.to_image());
    let dummy_relief = images.add(dummy_patch_relief());
    let dummy_ground = images.add(dummy_patch_ground());
    let grid_mesh = meshes.add(shared_grid_mesh());
    let tile_buffer = buffers.add(ShaderBuffer::new(
        vec![Vec4::ZERO; INITIAL_POOL * 2],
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
        cell_lookup: cell_lookup.clone(),
        tiles: tile_buffer.clone(),
    });

    for slot in 0..INITIAL_POOL as u32 {
        spawn_tile_entity(&mut commands, slot, &grid_mesh, &material, Visibility::Hidden);
    }

    commands.insert_resource(TileState {
        grid_mesh,
        material,
        cell_lookup,
        tile_buffer,
        dummy_relief,
        dummy_ground,
        pool_size: INITIAL_POOL as u32,
        last_active: 0,
        scratch: Vec::with_capacity(INITIAL_POOL),
        last_gpu: Vec::with_capacity(INITIAL_POOL),
        target_px_at_4k: TARGET_PX_AT_4K,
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
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_tiles(
    mut commands: Commands,
    globe: Res<Globe>,
    map: Res<MapView>,
    mut state: ResMut<TileState>,
    globe_materials: Res<Assets<GlobeMaterial>>,
    mut tile_materials: ResMut<Assets<TileMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    camera: Query<(&Camera, &Transform, &Projection), With<Camera3d>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut legacy_mesh: Query<&mut Visibility, (With<LegacyGlobeMesh>, Without<TileMesh>)>,
    mut tile_entities: Query<(&TileMesh, &mut Visibility), Without<LegacyGlobeMesh>>,
) {
    let cfg = crate::util::config::AppConfig::get();
    let use_tiles = !cfg.legacy_globe && map.t == 0.0;

    let legacy_vis = if use_tiles { Visibility::Hidden } else { Visibility::Inherited };
    for mut v in &mut legacy_mesh {
        if *v != legacy_vis {
            *v = legacy_vis;
        }
    }

    if !use_tiles {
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
    let input = SelectInput {
        cam_pos: cam_tf.translation,
        frustum: FrustumPlanes::from_clip_from_world(clip_from_world),
        fov_y,
        viewport_height_px: viewport_h,
        target_px_at_4k: state.target_px_at_4k,
        max_relief_radii,
    };
    let mut scratch = std::mem::take(&mut state.scratch);
    select_tiles(&input, &mut scratch);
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
        let mut packed: Vec<Vec4> = Vec::with_capacity(state.last_gpu.len() * 2);
        for t in &state.last_gpu {
            packed.push(t.rect);
            packed.push(t.morph);
        }
        let _ = buffers.insert(&state.tile_buffer, ShaderBuffer::new(packed, RenderAssetUsages::RENDER_WORLD));
    }
    state.scratch = scratch;

    sync_tile_pool(&mut commands, &mut state, count, changed, &mut tile_entities);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_camera_input(
        altitude: f32,
        tilt_rad: f32,
        fov_y: f32,
        viewport_h: f32,
        aspect: f32,
    ) -> SelectInput {
        let cam_pos = Vec3::new(0.0, 0.0, 1.0 + altitude);
        // Look straight down at planet center when tilt_rad == 0; pitch up
        // toward +Y horizon by `tilt_rad`.
        let forward = (Vec3::NEG_Z * tilt_rad.cos() + Vec3::Y * tilt_rad.sin()).normalize();
        let up = (Vec3::Y * tilt_rad.cos() + Vec3::Z * tilt_rad.sin()).normalize();
        let cam_tf = Transform::from_translation(cam_pos).looking_to(forward, up);
        let proj = Projection::Perspective(PerspectiveProjection {
            fov: fov_y,
            aspect_ratio: aspect,
            near: 1e-4,
            far: 100.0,
            near_clip_plane: Vec4::new(0.0, 0.0, -1.0, -1e-4),
        });
        let clip_from_world = proj.get_clip_from_view() * cam_tf.to_matrix().inverse();
        // Realistic relief scale at this altitude (shown_exaggeration ~15 far, ~3.3 close).
        let exag = if altitude > 0.5 { 15.0 } else if altitude > 0.05 { 6.0 } else { 3.5 };
        let max_relief_radii = (8_000.0f32 * exag / 6.371e6).clamp(0.002, 0.05);
        SelectInput {
            cam_pos,
            frustum: FrustumPlanes::from_clip_from_world(clip_from_world),
            fov_y,
            viewport_height_px: viewport_h,
            target_px_at_4k: TARGET_PX_AT_4K,
            max_relief_radii,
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
    fn lookup_bake_determinism_and_seam_validity() {
        let topo = crate::render::topology::Topology::new(3, 1);
        let a = bake_lookup(&topo);
        let b = bake_lookup(&topo);
        assert_eq!(a.res, 128);
        assert_eq!(a.texels, b.texels, "lookup bake must be bit-deterministic");

        let n_cells = topo.len() as u32;
        for (idx, t) in a.texels.iter().enumerate() {
            assert!(t[0] < n_cells && t[1] < n_cells && t[2] < n_cells, "invalid cell at texel {idx}");
            let w0 = (t[3] & 0xffff) as f32 / 65535.0;
            let w1 = (t[3] >> 16) as f32 / 65535.0;
            let w2 = (1.0 - w0 - w1).max(0.0);
            assert!((w0 + w1 + w2 - 1.0).abs() < 1e-4, "weights at {idx} do not sum to 1");
        }

        // Check seam texels across +X left (face 0, x=0) and +Z right (face 4, x=res-1).
        let r = a.res as usize;
        let at = |face: usize, x: usize, y: usize| a.texels[face * r * r + y * r + x];
        for y in 0..r {
            let ta = at(0, 0, y);
            let tb = at(4, r - 1, y);
            assert_eq!(ta, tb, "seam texel mismatch between +X left and +Z right at y={y}");
        }

        // Verify Image format & 2DArray view descriptor.
        let img = a.to_image();
        assert_eq!(img.texture_descriptor.size, Extent3d { width: 128, height: 128, depth_or_array_layers: 6 });
        assert_eq!(img.texture_descriptor.format, TextureFormat::Rgba32Uint);
        assert_eq!(
            img.texture_view_descriptor.as_ref().and_then(|d| d.dimension),
            Some(TextureViewDimension::D2Array)
        );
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
        let cam_pos = Vec3::new(0.0, 0.0, 3.9);
        let cam_tf = Transform::from_translation(cam_pos).looking_to(Vec3::Z, Vec3::Y);
        let proj = Projection::Perspective(PerspectiveProjection {
            fov: 0.70,
            aspect_ratio: 16.0 / 9.0,
            near: 1e-4,
            far: 100.0,
            near_clip_plane: Vec4::new(0.0, 0.0, -1.0, -1e-4),
        });
        let away = SelectInput {
            cam_pos,
            frustum: FrustumPlanes::from_clip_from_world(proj.get_clip_from_view() * cam_tf.to_matrix().inverse()),
            fov_y: 0.70,
            viewport_height_px: 2160.0,
            target_px_at_4k: TARGET_PX_AT_4K,
            max_relief_radii: 0.02,
        };
        select_tiles(&away, &mut out);
        assert_eq!(out.len(), 0, "camera looking away from planet must cull all tiles");
    }

    #[test]
    fn quadtree_2to1_balance_morph_continuity_and_limb_refinement() {
        let mut out = Vec::new();
        for &(alt, tilt, fov) in &[
            (2.9f32, 0.0f32, 0.70f32),
            (1.0, 0.2, 0.76),
            (0.3, 0.55, 0.84),
            (0.06, 0.85, 0.92),
            (0.0235, 0.95, 0.96),
            (0.006, 1.15, 1.00),
            (0.004, 1.20, 1.00),
        ] {
            let input = test_camera_input(alt, tilt, fov, 2160.0, 16.0 / 9.0);
            select_tiles(&input, &mut out);
            assert!(!out.is_empty());

            // Check every pair of same-face edge-adjacent tiles for 2:1 balance
            // and morph == 1.0 along the shared edge of the finer tile.
            let eps = 1e-6;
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
                            let f = k as f32 / 8.0;
                            let (u, v) = if share_h {
                                (u_overlap.0 + (u_overlap.1 - u_overlap.0) * f, v_overlap.0)
                            } else {
                                (u_overlap.0, v_overlap.0 + (v_overlap.1 - v_overlap.0) * f)
                            };
                            let up = cube_to_sphere(fine.face as usize, u, v);
                            let d_eff = effective_distance(input.cam_pos, up);
                            let morph = ((d_eff - fine.gpu.morph.x) / (fine.gpu.morph.y - fine.gpu.morph.x)).clamp(0.0, 1.0);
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
                let max_edge = (std::f32::consts::FRAC_PI_2 / TILE_QUADS as f32) * t.size;
                let sag = max_edge * max_edge / 8.0;
                assert!(sag < 2e-4, "chord sag {sag} exceeds LIMB_SLACK at level {}", t.level);
            }
        }

        // Verify limb refinement at globe view: silhouette tiles refine finer than nadir.
        let globe_in = test_camera_input(2.9, 0.0, 0.70, 2160.0, 16.0 / 9.0);
        select_tiles(&globe_in, &mut out);
        let nadir_lvl = out
            .iter()
            .filter(|t| {
                let pc = cube_to_sphere(t.face as usize, t.u0 + 0.5 * t.size, t.v0 + 0.5 * t.size);
                pc.dot(Vec3::Z) > 0.95
            })
            .map(|t| t.level)
            .min()
            .unwrap();
        let limb_lvl = out
            .iter()
            .filter(|t| {
                let pc = cube_to_sphere(t.face as usize, t.u0 + 0.5 * t.size, t.v0 + 0.5 * t.size);
                pc.dot(Vec3::Z) < 0.45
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
            cell_lookup: Handle::default(),
            tile_buffer: Handle::default(),
            dummy_relief: Handle::default(),
            dummy_ground: Handle::default(),
            pool_size: INITIAL_POOL as u32,
            last_active: 0,
            scratch: Vec::new(),
            last_gpu: Vec::new(),
            target_px_at_4k: TARGET_PX_AT_4K,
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
