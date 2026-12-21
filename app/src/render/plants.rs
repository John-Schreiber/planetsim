//! Plants in 3D near the camera, step 1 of `docs/plants-3d-plan.md`: one
//! tuft figure from `roles.toml` (`[plants] tuft_figure`), built once at real
//! size by `sim_detail::figure_mesh`, copied on a placeholder grid where the
//! cell has plant cover (`life.x` > 0), in the cover colour.
//!
//! The grid is fixed to the ground: a tangent frame at an anchor snapped to
//! a planet-fixed lattice, rows `grid_spacing_m` apart, so the same spot
//! always has the same tufts while the anchor holds. Each tuft sits at the
//! CPU twin of the drawn ground height (`Globe::surface_height_m_at_f64`,
//! as the camera uses). The copies are merged into one mesh with vertex
//! colours, rebuilt when the eye has moved a set share of the range: one
//! draw. Step 2's scatter replaces the grid; real GPU instancing with a
//! per-instance record comes with the per-order meshes (step 3).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::asset::RenderAssetUsages;
use bevy::math::DVec3;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::render::globe::Globe;
use crate::sim_bridge::cell_record::{CellField, get};

/// Set by the frame bench's plants-off views (`Ablate::NoPlants`).
pub(crate) static BENCH_OFF: AtomicBool = AtomicBool::new(false);

/// Anchor lattice: the grid's frame moves only when the eye crosses one of
/// these cells (metres). Larger than the range, so it rarely moves.
const ANCHOR_CELL_M: f64 = 2_000.0;
/// Rebuild once the eye has moved this share of the range from the last build.
const REBUILD_SHARE: f64 = 0.15;

/// Herb and forest tints of the ground cover, as `globe.wgsl` multiplies them
/// onto the ground colour (checked against the shader by a test below).
const HERBS_DRY: [f32; 3] = [1.30, 1.08, 0.62];
const HERBS_WET: [f32; 3] = [0.80, 1.18, 0.62];
const FOREST: [f32; 3] = [0.52, 0.74, 0.55];

#[derive(Resource)]
pub(crate) struct Plants {
    on: bool,
    spacing_m: f64,
    range_m: f64,
    max: usize,
    tuft: sim_detail::figure_mesh::FigureMesh,
    /// Where the current mesh was built (eye ground point, planet radii) and its anchor.
    built_at: Option<DVec3>,
    anchor: DVec3,
    /// Tufts in the current mesh, and the last build's CPU time (ms).
    pub(crate) count: usize,
    pub(crate) build_ms: f32,
}

#[derive(Component)]
pub(crate) struct PlantMesh(Handle<Mesh>);

pub(crate) fn spawn_plants(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let roles = sim_detail::tables::RolesTable::load().expect("roles.toml");
    let cfg = &roles.plants;
    let fig = roles.figures.iter().find(|f| f.id == cfg.tuft_figure).expect("[plants] tuft_figure (checked at load)");
    let mut inputs: BTreeMap<String, f64> = cfg.tuft_inputs.clone();
    inputs.entry("u".into()).or_insert(0.5);
    let tuft = sim_detail::figure_mesh::build(fig, &inputs);
    let tuft_copy = tuft.clone();
    eprintln!("plants: tuft {:?}, {} triangles, on = {}", fig.id, tuft.triangles(), cfg.on);
    commands.insert_resource(Plants {
        on: cfg.on,
        spacing_m: cfg.grid_spacing_m,
        range_m: cfg.range_m,
        max: cfg.max_instances as usize,
        tuft,
        built_at: None,
        anchor: DVec3::ZERO,
        count: 0,
        build_ms: 0.0,
    });
    // Starts as one tuft (hidden), never empty: Bevy warns every frame about
    // a mesh without vertices. A build that finds no tufts keeps the old one hidden.
    let one = &roles_tuft_mesh_placeholder(&tuft_copy);
    let mesh = meshes.add(one.clone());
    // Matte: no specular (owner, 2026-12-20; plan §5).
    let material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 1.0,
        reflectance: 0.0,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    commands.spawn((PlantMesh(mesh.clone()), Mesh3d(mesh), MeshMaterial3d(material), Transform::default(), Visibility::Hidden, bevy::camera::visibility::NoFrustumCulling));
}

fn roles_tuft_mesh_placeholder(t: &sim_detail::figure_mesh::FigureMesh) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, t.positions.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, t.normals.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0f32, 0.0, 0.0, 1.0]; t.positions.len()])
        .with_inserted_indices(Indices::U32(t.indices.clone()))
}

/// A unit vector's east and north (Bevy axes; the spin axis is Bevy +Y).
fn tangent_frame(up: DVec3) -> (DVec3, DVec3) {
    let east = DVec3::Y.cross(up).try_normalize().unwrap_or(DVec3::X);
    (east, up.cross(east))
}

fn hash(a: i64, b: i64) -> u32 {
    let mut h = (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    (h >> 32) as u32
}

pub(crate) fn update_plants(
    mut plants: ResMut<Plants>,
    globe: Res<Globe>,
    orbit: Res<crate::input::camera::Orbit>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    map: Res<crate::input::mapview::MapView>,
    mut q: Query<(&PlantMesh, &mut Visibility, &mut Transform)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let Ok((pm, mut vis, mut tf)) = q.single_mut() else { return };
    let r_m = globe.radius_m as f64;
    let range_r = plants.range_m / r_m;
    let shown = plants.on && !BENCH_OFF.load(Ordering::Relaxed) && map.t <= 0.0 && orbit.altitude < 3.0 * range_r && !globe.shown_cells.is_empty();
    if !shown {
        if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
            plants.built_at = None;
            plants.count = 0;
        }
        return;
    }
    let up = floating_origin.cam_pos.normalize_or(DVec3::Y);
    let need = plants.built_at.is_none_or(|b| (b - up).length() > REBUILD_SHARE * range_r);
    if need {
        let t0 = std::time::Instant::now();
        build(&mut plants, &globe, up, &mut meshes, &pm.0);
        plants.build_ms = t0.elapsed().as_secs_f32() * 1e3;
        plants.built_at = Some(up);
        eprintln!("plants: {} tufts, built in {:.2} ms", plants.count, plants.build_ms);
    }
    tf.translation = (plants.anchor - floating_origin.origin).as_vec3();
    let want = if plants.count > 0 { Visibility::Inherited } else { Visibility::Hidden };
    if *vis != want {
        *vis = want;
    }
}

fn build(plants: &mut Plants, globe: &Globe, eye_up: DVec3, meshes: &mut Assets<Mesh>, handle: &Handle<Mesh>) {
    let r_m = globe.radius_m as f64;
    // The anchor: the eye's direction snapped to a planet-fixed lattice.
    let cell = ANCHOR_CELL_M / r_m;
    let snapped = (eye_up / cell).round() * cell;
    let anchor_up = snapped.normalize_or(eye_up);
    let (east, north) = tangent_frame(anchor_up);
    let s = plants.spacing_m / r_m;
    // The eye's position in grid steps.
    let rel = eye_up - anchor_up;
    let (ci, cj) = ((rel.dot(east) / s).round() as i64, (rel.dot(north) / s).round() as i64);
    let n = (plants.range_m / plants.spacing_m).ceil() as i64;
    let finest = crate::render::tiles::max_level_for_radius(globe.radius_m);
    let finest_vs = std::f32::consts::FRAC_PI_2 / ((1u64 << finest) as f32 * crate::render::tiles::TILE_QUADS as f32);
    let exag = globe.shown_exaggeration as f64 / r_m;
    let topo = &globe.gpu_topology;
    let nb = globe.blend.n_cells as usize;
    let cw = crate::sim_bridge::cell_record::CELL_WORDS;
    // The keyframe slot weighted most this frame.
    let slot = (0..4).max_by(|&a, &b| globe.blend.weights[a].total_cmp(&globe.blend.weights[b])).unwrap_or(0);
    let slot_base = globe.blend.slots[slot] as usize * nb;
    let anchor = anchor_up * (1.0 + exag * globe.surface_height_m_at_f64(anchor_up, finest_vs) as f64);
    let tuft = &plants.tuft;
    let (mut pos, mut nor, mut col, mut idx) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut count = 0usize;
    'grid: for di in -n..=n {
        for dj in -n..=n {
            if (di * di + dj * dj) as f64 > (n * n) as f64 {
                continue;
            }
            if count >= plants.max {
                break 'grid;
            }
            let (i, j) = (ci + di, cj + dj);
            let h = hash(i, j);
            // Jitter within the grid cell, so rows do not show.
            let jx = ((h & 0xffff) as f64 / 65535.0 - 0.5) * 0.8;
            let jy = ((h >> 16) as f64 / 65535.0 - 0.5) * 0.8;
            let up = (anchor_up + east * ((i as f64 + jx) * s) + north * ((j as f64 + jy) * s)).normalize();
            let c = topo.nearest_fast(crate::util::math::to_sim(up.as_vec3())) as usize;
            let base = (slot_base + c) * cw;
            let Some(words) = globe.shown_cells.get(base..base + cw) else { continue };
            let cover = get(words, CellField::life, 0) as f32;
            // Tufts thin with cover: a tuft where its rank is under the cover.
            if cover <= 0.0 || (h % 1024) as f32 / 1024.0 >= cover {
                continue;
            }
            let forest = get(words, CellField::life, 1).clamp(0.0, 1.0) as f32;
            let wet = smoothstep(0.15, 0.65, get(words, CellField::ground_c, 2) as f32);
            let ground = globe.terrain_colors.get(c).copied().unwrap_or([0.3, 0.3, 0.2]);
            let tint: [f32; 3] = std::array::from_fn(|k| {
                let herbs = HERBS_DRY[k] + (HERBS_WET[k] - HERBS_DRY[k]) * wet;
                let plant = herbs + (FOREST[k] - herbs) * forest;
                ground[k] * plant
            });
            let colour = [tint[0], tint[1], tint[2], 1.0];
            let ground_r = 1.0 + exag * globe.surface_height_m_at_f64(up, finest_vs) as f64;
            let p = up * ground_r - anchor;
            let (e, nn) = tangent_frame(up);
            let yaw = (h >> 10) as f64 / (1u64 << 22) as f64 * std::f64::consts::TAU;
            let (sy, cy) = yaw.sin_cos();
            let (ex, nz) = (e * cy + nn * sy, nn * cy - e * sy);
            let v0 = pos.len() as u32;
            for (q, m) in tuft.positions.iter().zip(&tuft.normals) {
                // Metres to radii; the base 2 cm into the ground (plan §4).
                let local = ex * q[0] as f64 + up * (q[1] as f64 - 0.02) + nz * q[2] as f64;
                pos.push((p + local / r_m).as_vec3().to_array());
                nor.push((ex * m[0] as f64 + up * m[1] as f64 + nz * m[2] as f64).as_vec3().to_array());
                col.push(colour);
            }
            idx.extend(tuft.indices.iter().map(|k| k + v0));
            count += 1;
        }
    }
    plants.anchor = anchor;
    plants.count = count;
    if count == 0 {
        return;
    }
    if let Some(mut mesh) = meshes.get_mut(handle) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, nor);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, col);
        mesh.insert_indices(Indices::U32(idx));
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tints are a copy of the ground shader's: fail when they drift.
    #[test]
    fn cover_tints_match_the_ground_shader() {
        let wgsl = include_str!("../../assets/shaders/globe.wgsl");
        for t in [HERBS_DRY, HERBS_WET, FOREST] {
            let s = format!("vec3<f32>({:.2}, {:.2}, {:.2})", t[0], t[1], t[2]);
            assert!(wgsl.contains(&s), "globe.wgsl lost {s}");
        }
    }
}
