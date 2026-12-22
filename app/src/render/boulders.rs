//! Procedural boulders and glacial erratics near the camera (10a.2 + step 8).
//!
//! Uses a planet-fixed cube-face equal-angle lattice (matching `plants.rs`)
//! so boulders stay anchored to the ground regardless of zoom or camera orbit.
//! Ordinary boulders concentrate on steep, rocky, bare slopes. Glacial
//! erratics are placed where `till_source` (populated via
//! [`Boulders::set_erratics`]) indicates glaciated ground, tinted to contrast
//! against local bedrock.

use bevy::asset::RenderAssetUsages;
use bevy::math::DVec3;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::render::globe::Globe;
use crate::sim_bridge::cell_record::{CellField, get};
use sim_detail::rock_mesh::{self, RockMesh, RockParams};

/// Maximum boulders / erratics merged into the near-camera mesh.
const MAX_BOULDERS: usize = 4000;
/// Outer scatter radius around the camera ground point, m.
const RANGE_M: f64 = 250.0;
/// Distance within which boulders keep full density and LOD0 meshes, m.
const FULL_M: f64 = 60.0;
/// Base lattice spacing at full density, m.
const SPACING_M: f64 = 4.0;
/// Distance beyond which LOD1 (20-tri) rock meshes replace LOD0 (80-tri), m.
const LOD1_M: f64 = 90.0;
/// Sea-ice / glacial-ice coast weight threshold above which cells are skipped.
const ICE_SKIP_WEIGHT: f64 = 0.25;

// Independent hash salts for deterministic lattice draws.
const S_JX: i64 = 1;
const S_JY: i64 = 2;
const S_KEEP: i64 = 3;
const S_VARIANT: i64 = 4;
const S_SCALE: i64 = 5;
const S_YAW: i64 = 6;
const S_TILT: i64 = 7;
const S_TINT: i64 = 8;
const S_ERRATIC: i64 = 9;

/// Resource holding boulder meshes, erratic `till_source` hook, and rebuild state.
#[derive(Resource)]
pub(crate) struct Boulders {
    on: bool,
    /// Optional per-cell dominant till source material id (0 = unglaciated / unset).
    /// Populated via [`Self::set_erratics`] so `cell_record` stays lean.
    till_source: Vec<u16>,
    /// Pre-built `(LOD0, LOD1)` rock mesh pairs.
    variants: Vec<(RockMesh, RockMesh)>,
    built_at: Option<DVec3>,
    built_h: f64,
    anchor: DVec3,
    pub(crate) count: usize,
    pub(crate) erratic_count: usize,
    pub(crate) tris: usize,
}

impl Boulders {
    /// Supplies per-cell glacial `till_source` material ids (from `Cryosphere::record`)
    /// so erratics are scattered with contrasting rock tint on glaciated ground.
    pub(crate) fn set_erratics(&mut self, till_source: Vec<u16>) {
        if self.till_source != till_source {
            self.till_source = till_source;
            self.built_at = None;
        }
    }

    #[allow(dead_code)]
    pub(crate) fn has_erratics(&self) -> bool {
        !self.till_source.is_empty()
    }
}

#[derive(Component)]
pub(crate) struct BoulderMesh(Handle<Mesh>);

pub(crate) fn spawn_boulders(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Build a small deterministic palette covering angular hard rock, blocky
    // rock, tightly jointed slabs, and rounded glacial rocks (LOD0 + LOD1).
    let specs: [(f64, f64, u32); 6] = [
        (0.18, 1.5, 101), // hard angular granite/basalt
        (0.45, 0.3, 102), // jointed slab
        (0.85, 0.9, 103), // moderately rounded
        (1.60, 1.2, 104), // softer rounded cobble/boulder
        (0.25, 0.4, 105), // angular slab
        (0.60, 2.0, 106), // massive erratic block
    ];
    let variants: Vec<(RockMesh, RockMesh)> = specs
        .into_iter()
        .map(|(k, joint_m, seed)| {
            let p0 = rock_mesh::rock_params_from_material(k, joint_m, 1.0, seed, 0);
            let p1 = RockParams { lod: 1, ..p0 };
            (rock_mesh::build(p0), rock_mesh::build(p1))
        })
        .collect();

    let placeholder = rock_mesh_to_bevy(&variants[0].1);
    let mesh = meshes.add(placeholder);
    // Matte rock PBR response: roughness 0.92, low dielectric reflectance 0.05.
    let material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.92,
        reflectance: 0.05,
        ..default()
    });

    commands.insert_resource(Boulders {
        on: true,
        till_source: Vec::new(),
        variants,
        built_at: None,
        built_h: 0.0,
        anchor: DVec3::ZERO,
        count: 0,
        erratic_count: 0,
        tris: 0,
    });
    commands.spawn((
        BoulderMesh(mesh.clone()),
        Mesh3d(mesh),
        MeshMaterial3d(material),
        Transform::default(),
        Visibility::Hidden,
        bevy::camera::visibility::NoFrustumCulling,
    ));
}

fn rock_mesh_to_bevy(r: &RockMesh) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, r.positions.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, r.normals.clone())
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_COLOR,
            r.ao.iter().map(|&a| [a, a, a, 1.0]).collect::<Vec<_>>(),
        )
        .with_inserted_indices(Indices::U32(r.indices.clone()))
}

fn tangent_frame(up: DVec3) -> (DVec3, DVec3) {
    let east = DVec3::Y.cross(up).try_normalize().unwrap_or(DVec3::X);
    (east, up.cross(east))
}

/// Deterministic planet-fixed lattice hash.
pub(crate) fn hash(a: i64, b: i64) -> u32 {
    let mut h = (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 32) as u32
}

/// Deterministic uniform draw in `[0, 1)` for lattice site `(i, j)` and `salt`.
pub(crate) fn rnd(i: i64, j: i64, salt: i64) -> f64 {
    hash(i ^ salt.wrapping_mul(0x5851_F42D_4C95_7F2D), j) as f64 / 4_294_967_296.0
}

/// True when a cell should never receive boulders (water/sea or ice-covered).
pub(crate) fn should_skip_cell(elevation_m: f64, ice_weight: f64, sea_ice: f64) -> bool {
    elevation_m <= 0.0 || ice_weight > ICE_SKIP_WEIGHT || sea_ice > 0.5
}

/// Placement probability in `[0, 1]` from slope (rise/run), rockiness `[0, 1]`,
/// plant cover `[0, 1]`, and whether the cell holds glacial till (`is_erratic`).
pub(crate) fn boulder_probability(slope: f64, rockiness: f64, cover: f64, is_erratic: bool) -> f64 {
    let steep = (slope / 0.45).clamp(0.0, 1.0);
    let rocky = rockiness.clamp(0.0, 1.0);
    let bare = (1.0 - cover.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let base = 0.03 + 0.34 * steep + 0.28 * rocky * (0.35 + 0.65 * bare);
    let erratic_boost = if is_erratic { 0.24 } else { 0.0 };
    (base + erratic_boost).clamp(0.0, 0.85)
}

/// Contrasting linear colour for a boulder or glacial erratic.
/// When `till_source != 0`, shifts hue and luminance noticeably away from local
/// `bedrock` so erratics read clearly as transported rock.
pub(crate) fn rock_tint(bedrock: [f32; 3], till_source: u16, jitter: f32) -> [f32; 3] {
    let bright = 0.82 + 0.36 * jitter.clamp(0.0, 1.0);
    if till_source == 0 {
        // Local bedrock boulder: slightly darker and cooler neutral stone.
        return [
            (bedrock[0] * 0.88 * bright).clamp(0.04, 0.95),
            (bedrock[1] * 0.87 * bright).clamp(0.04, 0.95),
            (bedrock[2] * 0.85 * bright).clamp(0.04, 0.95),
        ];
    }
    // Erratic rock: deterministic colour from till_source id, contrasted against bedrock luminance.
    let h = hash(till_source as i64, 0x7111_500C);
    let r_hue = ((h & 0xFF) as f32) / 255.0;
    let g_hue = (((h >> 8) & 0xFF) as f32) / 255.0;
    let b_hue = (((h >> 16) & 0xFF) as f32) / 255.0;
    let lum = 0.2126 * bedrock[0] + 0.7152 * bedrock[1] + 0.0722 * bedrock[2];
    let target_lum = if lum > 0.32 { 0.16 } else { 0.56 };
    let raw = [0.45 + 0.55 * r_hue, 0.42 + 0.48 * g_hue, 0.40 + 0.50 * b_hue];
    let raw_lum = (0.2126 * raw[0] + 0.7152 * raw[1] + 0.0722 * raw[2]).max(1e-4);
    let scale = (target_lum / raw_lum) * bright;
    [
        (raw[0] * scale).clamp(0.04, 0.95),
        (raw[1] * scale).clamp(0.04, 0.95),
        (raw[2] * scale).clamp(0.04, 0.95),
    ]
}

fn finest_spacing(globe: &Globe) -> f32 {
    let finest = crate::render::tiles::max_level_for_radius(globe.radius_m);
    std::f32::consts::FRAC_PI_2 / ((1u64 << finest) as f32 * crate::render::tiles::TILE_QUADS as f32)
}

/// Rebuilds the near-camera boulder/erratic mesh when the eye moves significantly.
pub(crate) fn update_boulders(
    mut boulders: ResMut<Boulders>,
    globe: Res<Globe>,
    orbit: Res<crate::input::camera::Orbit>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    map: Res<crate::input::mapview::MapView>,
    mut q: Query<(&BoulderMesh, &mut Visibility, &mut Transform)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let Ok((bm, mut vis, mut tf)) = q.single_mut() else { return };
    let r_m = globe.radius_m as f64;
    let range_r = RANGE_M / r_m;
    let shown = boulders.on
        && map.t <= 0.0
        && orbit.altitude < 3.0 * range_r
        && !globe.shown_cells.is_empty();
    if !shown {
        if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
            boulders.built_at = None;
            boulders.count = 0;
            boulders.erratic_count = 0;
        }
        return;
    }

    let up = floating_origin.cam_pos.normalize_or(DVec3::Y);
    let finest_vs = finest_spacing(&globe);
    let exag = globe.shown_exaggeration as f64 / r_m;
    let ground_r = 1.0 + exag * globe.surface_height_m_at_f64(up, finest_vs) as f64;
    let eye_h = ((floating_origin.cam_pos.length() - ground_r) * r_m).max(0.0);
    let move_thresh = 0.4 * FULL_M.max(eye_h);
    let need = boulders.built_at.is_none_or(|b| (b - up).length() * r_m > move_thresh);

    if need {
        let (pos, nor, col, idx, count, erratics) = build_scatter(&boulders, &globe, up, finest_vs);
        boulders.anchor = up * ground_r;
        boulders.built_at = Some(up);
        boulders.built_h = eye_h;
        boulders.count = count;
        boulders.erratic_count = erratics;
        boulders.tris = idx.len() / 3;
        if count > 0
            && let Some(mut mesh) = meshes.get_mut(&bm.0)
        {
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, nor);
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, col);
            mesh.insert_indices(Indices::U32(idx));
        }
    }

    tf.translation = (boulders.anchor - floating_origin.origin).as_vec3();
    let want = if boulders.count > 0 { Visibility::Inherited } else { Visibility::Hidden };
    if *vis != want {
        *vis = want;
    }
}

#[allow(clippy::type_complexity)]
fn build_scatter(
    boulders: &Boulders,
    globe: &Globe,
    eye_up: DVec3,
    finest_vs: f32,
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 4]>, Vec<u32>, usize, usize) {
    let r_m = globe.radius_m as f64;
    let exag = globe.shown_exaggeration as f64 / r_m;
    let anchor = eye_up * (1.0 + exag * globe.surface_height_m_at_f64(eye_up, finest_vs) as f64);

    // Planet-fixed cube-face equal-angle coordinate frame (matches `plants.rs`).
    let k = (0..3).max_by(|&a, &b| eye_up[a].abs().total_cmp(&eye_up[b].abs())).unwrap_or(1);
    let axes = [DVec3::X, DVec3::Y, DVec3::Z];
    let (face_n, face_u, face_v) = (axes[k] * eye_up[k].signum(), axes[(k + 1) % 3], axes[(k + 2) % 3]);
    let dn = eye_up.dot(face_n);
    let ex = (eye_up.dot(face_u) / dn).atan() * r_m;
    let ey = (eye_up.dot(face_v) / dn).atan() * r_m;

    let nb = globe.blend.n_cells as usize;
    let cw = crate::sim_bridge::cell_record::CELL_WORDS;
    let slot = (0..4)
        .max_by(|&a, &b| globe.blend.weights[a].total_cmp(&globe.blend.weights[b]))
        .unwrap_or(0);
    let slot_base = globe.blend.slots[slot] as usize * nb;

    let i0 = ((ex - RANGE_M) / SPACING_M).floor() as i64 - 1;
    let i1 = ((ex + RANGE_M) / SPACING_M).ceil() as i64 + 1;
    let j0 = ((ey - RANGE_M) / SPACING_M).floor() as i64 - 1;
    let j1 = ((ey + RANGE_M) / SPACING_M).ceil() as i64 + 1;

    let mut pos = Vec::new();
    let mut nor = Vec::new();
    let mut col = Vec::new();
    let mut idx = Vec::new();
    let mut count = 0usize;
    let mut erratic_count = 0usize;

    'outer: for i in i0..=i1 {
        for j in j0..=j1 {
            if count >= MAX_BOULDERS {
                break 'outer;
            }
            let x = (i as f64 + rnd(i, j, S_JX)) * SPACING_M;
            let y = (j as f64 + rnd(i, j, S_JY)) * SPACING_M;
            let d = (x - ex).hypot(y - ey);
            if d > RANGE_M {
                continue;
            }

            let up = (face_n + face_u * (x / r_m).tan() + face_v * (y / r_m).tan()).normalize();
            let cell_i = globe.gpu_topology.nearest_fast(crate::util::math::to_sim(up.as_vec3())) as usize;
            let base = (slot_base + cell_i) * cw;
            let Some(words) = globe.shown_cells.get(base..base + cw) else { continue };

            let elev = get(words, CellField::elevation, 0);
            let ice_w = get(words, CellField::coast, 3);
            let sea_ice = get(words, CellField::sea_ice, 0);
            if should_skip_cell(elev, ice_w, sea_ice) {
                continue;
            }

            let gx = get(words, CellField::gradient, 0);
            let gy = get(words, CellField::gradient, 1);
            let gz = get(words, CellField::gradient, 2);
            let slope = (gx * gx + gy * gy + gz * gz).sqrt() / r_m.max(1.0);
            let rockiness = get(words, CellField::ground_d, 1);
            let cover = get(words, CellField::life, 0);
            let till_src = boulders.till_source.get(cell_i).copied().unwrap_or(0);
            let is_erratic = till_src != 0 && rnd(i, j, S_ERRATIC) < 0.45;

            let prob = boulder_probability(slope, rockiness, cover, is_erratic);
            if rnd(i, j, S_KEEP) >= prob {
                continue;
            }

            let h = globe.surface_height_m_at_f64(up, finest_vs) as f64;
            let ground_r = 1.0 + exag * h;
            let p = up * ground_r - anchor;

            let v_idx = ((rnd(i, j, S_VARIANT) * boulders.variants.len() as f64) as usize)
                .min(boulders.variants.len() - 1);
            let rm = if d > LOD1_M {
                &boulders.variants[v_idx].1
            } else {
                &boulders.variants[v_idx].0
            };

            let sc = if is_erratic {
                0.75 + 1.65 * rnd(i, j, S_SCALE)
            } else {
                0.30 + 0.95 * rnd(i, j, S_SCALE)
            };

            let (e, nn) = tangent_frame(up);
            let (sy, cy) = (rnd(i, j, S_YAW) * std::f64::consts::TAU).sin_cos();
            let ax = e * cy + nn * sy;
            let az = nn * cy - e * sy;
            let tilt = 0.14 * (2.0 * rnd(i, j, S_TILT) - 1.0);
            let tilted_up = (up + ax * tilt).normalize();
            let tilted_ax = tilted_up.cross(az).normalize();

            let bedrock = globe.terrain_colors.get(cell_i).copied().unwrap_or([0.32, 0.30, 0.28]);
            let tint = rock_tint(bedrock, if is_erratic { till_src } else { 0 }, rnd(i, j, S_TINT) as f32);

            let v0 = pos.len() as u32;
            for n_i in 0..rm.positions.len() {
                let q = rm.positions[n_i];
                let m = rm.normals[n_i];
                let ao = rm.ao[n_i];
                let local = tilted_ax * (q[0] as f64 * sc)
                    + tilted_up * (q[1] as f64 * sc)
                    + az * (q[2] as f64 * sc);
                pos.push((p + local / r_m).as_vec3().to_array());
                let wn = (tilted_ax * m[0] as f64 + tilted_up * m[1] as f64 + az * m[2] as f64).normalize();
                nor.push(wn.as_vec3().to_array());
                col.push([tint[0] * ao, tint[1] * ao, tint[2] * ao, 1.0]);
            }
            idx.extend(rm.indices.iter().map(|&k| k + v0));
            count += 1;
            if is_erratic {
                erratic_count += 1;
            }
        }
    }

    (pos, nor, col, idx, count, erratic_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boulder_hash_and_jitter_are_deterministic() {
        let a = rnd(12, -7, S_JX);
        let b = rnd(12, -7, S_JX);
        let c = rnd(12, -8, S_JX);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!((0.0..1.0).contains(&a));
        assert!((0.0..1.0).contains(&c));
    }

    #[test]
    fn excludes_water_and_ice_cells() {
        assert!(should_skip_cell(0.0, 0.0, 0.0), "sea level skipped");
        assert!(should_skip_cell(-120.0, 0.0, 0.0), "underwater skipped");
        assert!(should_skip_cell(450.0, 0.5, 0.0), "glaciated/ice coast skipped");
        assert!(should_skip_cell(20.0, 0.0, 0.8), "sea ice skipped");
        assert!(!should_skip_cell(250.0, 0.05, 0.0), "dry rocky land kept");
    }

    #[test]
    fn steep_rocky_bare_cells_get_more_boulders() {
        let flat_green = boulder_probability(0.01, 0.05, 0.9, false);
        let steep_rocky = boulder_probability(0.6, 0.85, 0.0, false);
        let erratic = boulder_probability(0.05, 0.2, 0.4, true);
        let plain = boulder_probability(0.05, 0.2, 0.4, false);
        assert!(steep_rocky > flat_green);
        assert!(erratic > plain);
    }

    #[test]
    fn erratic_tint_contrasts_with_local_bedrock() {
        let bedrock = [0.35, 0.33, 0.30];
        let local = rock_tint(bedrock, 0, 0.5);
        let erratic = rock_tint(bedrock, 4, 0.5);
        let diff = (local[0] - erratic[0]).abs()
            + (local[1] - erratic[1]).abs()
            + (local[2] - erratic[2]).abs();
        assert!(diff > 0.15, "erratic {erratic:?} should contrast with local {local:?}");
    }
}
