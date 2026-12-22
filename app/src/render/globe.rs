//! The globe on the render thread: a static render mesh (uploaded once per
//! mesh level), a GPU buffer of per-cell keyframes, and the blend weights
//! the vertex shader mixes them with (see `smooth.rs` and
//! `globe_vertex.wesl`). Takes prepared frames and smoother output without
//! ever blocking.

use std::sync::Arc;
use std::time::Instant;

use bevy::mesh::{MeshVertexAttribute, VertexFormat};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use crate::input::camera::DayNight;
use crate::render::effects::{AtmosphereShell, GlobeMaterial};
use crate::render::flow::FlowField;
use crate::render::refine;
use crate::render::topology::Topology;
use crate::sim_bridge::prep::PrepLink;
use crate::{Exaggeration, Sun, ui};

#[derive(Resource)]
pub(crate) struct Globe {
    pub(crate) mesh: Handle<Mesh>,
    pub(crate) radius_m: f32,
    /// Latest cell elevation and sea level (camera ground, picking, flow particles).
    pub(crate) elevation: Vec<f32>,
    pub(crate) sea_level: f32,
    /// Per-cell sub-cell roughness (m), coast noise amplitude, and terrain
    /// recipe (ridge, rock, age, erode) for the CPU surface-height twin.
    pub(crate) roughness: Vec<f32>,
    pub(crate) coast_amp: Vec<f32>,
    pub(crate) recipe: Vec<[f32; 4]>,
    pub(crate) regolith_m: Vec<f32>,
    pub(crate) top_material: Vec<u16>,
    pub(crate) sub_material: Vec<u16>,
    pub(crate) bedding_dip_deg: Vec<f32>,
    pub(crate) exposure_age_yr: Vec<f64>,
    /// Latest terrain colours per cell (linear), kept while another layer
    /// shows.
    pub(crate) terrain_colors: Vec<[f32; 3]>,
    /// Relief exaggeration currently shown.
    pub(crate) shown_exaggeration: f32,
    pub(crate) topology: crate::render::topology::Topology,
    /// Generation of `topology` (CPU readers: picking, flow, fauna, rivers).
    pub(crate) space_gen: u64,
    /// Generation, `Space`, and `Topology` currently uploaded to the GPU
    /// (`space_tree` / `space_samples` / `cells`), kept in sync with
    /// `shown_cells` so `surface_height_m_at_f64` matches the vertex shader
    /// even while `smooth.rs` lags behind `apply_frame` across tree refinement.
    pub(crate) gpu_space_gen: u64,
    pub(crate) gpu_space: Arc<sim_space::Space>,
    pub(crate) gpu_topology: Arc<crate::render::topology::Topology>,
    /// Generation that `mesh` (`LegacyGlobeMesh`) was last built for.
    pub(crate) legacy_space_gen: u64,
    /// The finer render mesh over `topology` (flat map / blend / legacy mode).
    pub(crate) refined: Arc<refine::Refined>,
    /// Per-cell keyframes on the GPU, CPU mirror of the exact shown keyframe
    /// buffer (so `surface_height_m_at_f64` matches the GPU's `smooth.rs`
    /// keyframe blend bit-for-bit with zero lag), and how to blend them this frame.
    pub(crate) cells: Handle<ShaderBuffer>,
    pub(crate) shown_cells: Vec<u32>,
    pub(crate) blend: Blend,
}

impl Globe {
    /// Shown ground height above sea level at `cell`, in planet radii (0 over
    /// sea or before elevation data has arrived).
    pub(crate) fn ground_height_radii(&self, cell: usize) -> f32 {
        if self.elevation.len() != self.topology.len() {
            return 0.0;
        }
        self.shown_exaggeration / self.radius_m * (self.elevation[cell] - self.sea_level).max(0.0)
    }

    /// Shown surface radius from planet centre at `cell`, in planet radii.
    #[allow(dead_code)]
    pub(crate) fn surface_radius(&self, cell: usize) -> f32 {
        1.0 + self.ground_height_radii(cell)
    }

    /// Shown ground height above sea level at Bevy unit direction `bevy_dir`
    /// (metres, matching the CDLOD tile vertex shader's `shore`, `disp_recipe`,
    /// and `eval_height_split` twin at vertex spacing `v_spacing` radians).
    /// Returns 0 over sea or before elevation data has arrived.
    pub(crate) fn surface_height_m_at(&self, bevy_dir: Vec3, v_spacing: f32) -> f32 {
        self.surface_height_m_at_f64(bevy_dir.as_dvec3(), v_spacing)
    }

    /// Double-precision variant of [`Self::surface_height_m_at`], preserving
    /// sub-millimetre split-domain precision at eye height (L1-2c/2d).
    pub(crate) fn surface_height_m_at_f64(&self, bevy_dir: bevy::math::DVec3, v_spacing: f32) -> f32 {
        use crate::sim_bridge::cell_record::{CellField, get};
        let n_blend = self.blend.n_cells as usize;
        let cw = crate::sim_bridge::cell_record::CELL_WORDS;
        let use_shown = n_blend > 0
            && n_blend == self.gpu_topology.len()
            && !self.shown_cells.is_empty()
            && self.blend.slots.iter().all(|&s| ((s as usize + 1) * n_blend * cw) <= self.shown_cells.len());
        let topo: &crate::render::topology::Topology = if use_shown {
            &self.gpu_topology
        } else {
            &self.topology
        };
        let n = topo.len();
        if !use_shown && self.elevation.len() != n {
            return 0.0;
        }
        let up64 = bevy_dir.normalize_or(bevy::math::DVec3::Y);
        let up = up64.as_vec3();
        let sim_d = crate::util::math::to_sim(up);
        // Exact 2-hop Wendland C2 gather matching `globe_vertex.wesl::accum_space`.
        // When `shown_cells` is populated (live rendering), read the exact
        // keyframe-blended `cell_data` and `gpu_topology` that the GPU vertex
        // shader reads so `smooth.rs` playback lag, tree-refinement handoff,
        // and unorm8 quantization match bit-for-bit.
        let weights = topo.accum_weights(sim_d);
        let q8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() / 255.0;
        let mut floored = 0.0f64;
        let mut code = 0.0f64;
        let mut amp = 0.0f64;
        let mut rough = 0.0f32;
        let mut rec = [0.0f32; 4];
        let mut leaf_spacing_rad = 0.0f64;
        for &(c, w64) in &weights {
            let wf = w64 as f32;
            if use_shown {
                for s in 0..4 {
                    let sw = self.blend.weights[s];
                    if sw == 0.0 {
                        continue;
                    }
                    let w = wf * sw;
                    let w_f64 = w64 * sw as f64;
                    let base = (self.blend.slots[s] as usize * n_blend + c) * cw;
                    let cell = &self.shown_cells[base..base + cw];
                    let e = get(cell, CellField::elevation, 0) as f32;
                    floored += w_f64 * (e.max(0.0) as f64);
                    code += w_f64 * (0.5 + 0.5 * (e / 6000.0).clamp(-1.0, 1.0) as f64);
                    for (j, r) in rec.iter_mut().enumerate() {
                        *r += w * get(cell, CellField::ground_d, j) as f32;
                    }
                    rough += w * get(cell, CellField::rough, 0) as f32;
                    amp += w_f64 * get(cell, CellField::coast_amp, 0);
                }
            } else {
                let above = (self.elevation[c] - self.sea_level) as f64;
                floored += w64 * above.max(0.0);
                code += w64 * crate::render::shore::code_of(above);
                if self.coast_amp.len() == n {
                    amp += w64 * self.coast_amp[c] as f64;
                }
                if self.roughness.len() == n {
                    let rn = q8((self.roughness[c] / sim_detail::detail::ROUGH_MAX_M).clamp(0.0, 1.0).sqrt());
                    rough += wf * (rn * rn * sim_detail::detail::ROUGH_MAX_M);
                }
                if self.recipe.len() == n {
                    let r = self.recipe[c];
                    for j in 0..4 {
                        rec[j] += wf * q8(r[j]);
                    }
                }
            }
            leaf_spacing_rad += w64 * topo.space.area(c).sqrt();
        }
        rough = rough.max(0.0);
        amp = amp.max(0.0);
        for v in &mut rec {
            *v = v.clamp(0.0, 1.0);
        }
        let coast_margin = amp * sim_detail::detail::coast_max() as f64 + 0.055;
        let coast_dist = (code - 0.5).abs();
        let c_noise = if v_spacing > 0.0 && coast_dist < coast_margin + 0.02 {
            let t = ((coast_dist - coast_margin) / 0.02).clamp(0.0, 1.0);
            let cf = 1.0 - t * t * (3.0 - 2.0 * t);
            sim_detail::detail::coast_fbm(up.to_array(), 2.0 * v_spacing, 0.0) as f64 * cf
        } else {
            0.0
        };
        let s = crate::render::shore::coast_height(code, amp, c_noise);
        let on = crate::render::shore::gate(s);
        let disp_m = if on > 0.0 && rough > 0.0 {
            let h_norm = ((code - 0.5) * 2.0).clamp(0.0, 1.0) as f32;
            let r_ridge = rec[0].max(0.35 + (0.85 - 0.35) * h_norm).clamp(0.0, 1.0);
            let ds = if v_spacing > 0.0 {
                sim_detail::detail::disp_recipe(up.to_array(), sim_detail::detail::DISP_BASE, v_spacing.max(1e-3), r_ridge, rec[1], rec[2], rec[3], 0.0)
            } else {
                sim_detail::detail::disp_recipe(up.to_array(), sim_detail::detail::DISP_BASE, 1e-3, r_ridge, rec[1], rec[2], rec[3], 0.0)
            };
            let leaf_spacing_m = (leaf_spacing_rad * self.radius_m as f64) as f32;
            let split_pos = sim_detail::height::SplitPos::from_dir_radius(up64.to_array(), self.radius_m as f64);
            let hp = sim_detail::height::HeightParams {
                leaf_spacing_m,
                roughness_m: rough,
                ridge: r_ridge,
                rock: rec[1],
                age: rec[2],
                erode: rec[3],
                seed: 0,
            };
            let hs = sim_detail::height::eval_height(split_pos, hp, (v_spacing * self.radius_m).max(0.0));
            ds.h as f64 * rough as f64 * sim_detail::detail::DISP_SCALE as f64 + hs.h_m as f64
        } else {
            0.0
        };
        let f_h = crate::render::shore::base(floored, s) + disp_m * on;
        crate::render::shore::draw_height(f_h, s).max(0.0) as f32
    }

    /// Camera-independent limit-surface ground height above sea level at
    /// `bevy_dir` (f64 unit direction), in planet radii (`v_spacing = 0.0`).
    pub(crate) fn limit_height_radii_at(&self, bevy_dir: bevy::math::DVec3) -> f64 {
        let up = bevy_dir.normalize_or(bevy::math::DVec3::Y);
        let h_m = self.surface_height_m_at_f64(up, 0.0) as f64;
        (self.shown_exaggeration as f64 / self.radius_m as f64) * h_m
    }

    /// Shown ground height above sea level at `bevy_dir` in planet radii.
    pub(crate) fn ground_height_radii_at(&self, bevy_dir: Vec3, v_spacing: f32) -> f32 {
        self.shown_exaggeration / self.radius_m * self.surface_height_m_at(bevy_dir, v_spacing)
    }

    /// Shown surface radius from planet centre at `bevy_dir`, in planet radii.
    #[allow(dead_code)]
    pub(crate) fn surface_radius_at(&self, bevy_dir: Vec3, v_spacing: f32) -> f32 {
        1.0 + self.ground_height_radii_at(bevy_dir, v_spacing)
    }
}

/// Which keyframe slots the vertex shader blends, and with what weights.
#[derive(Clone, Copy, Default)]
pub(crate) struct Blend {
    pub(crate) slots: [u32; 4],
    pub(crate) weights: [f32; 4],
    pub(crate) n_cells: u32,
}

/// Per render vertex: the three simulation cells it lies among, and their
/// weights (`refine::Refined::source`).
pub(crate) const ATTRIBUTE_CELLS: MeshVertexAttribute =
    MeshVertexAttribute::new("Globe_Cells", 0x51a7_0c01, VertexFormat::Uint32x3);
pub(crate) const ATTRIBUTE_CELL_WEIGHTS: MeshVertexAttribute =
    MeshVertexAttribute::new("Globe_CellWeights", 0x51a7_0c02, VertexFormat::Float32x3);
/// Per render vertex: longitude shift on the flat map (0 or ±2π), for the
/// copies of triangles that cross the date line (see [`static_mesh`]).
pub(crate) const ATTRIBUTE_LON_SHIFT: MeshVertexAttribute =
    MeshVertexAttribute::new("Globe_LonShift", 0x51a7_0c03, VertexFormat::Float32);

/// Marker on the primary static refined globe entity (shown on the flat map,
/// during the globe↔map blend, or when `PLANETSIM_LEGACY_GLOBE=1`).
#[derive(Component)]
pub(crate) struct LegacyGlobeMesh;

/// The world's initial uniform space at `level` with sample seed `seed` and its
/// legacy render refinement (replaced by the real adaptive space on frame 0).
pub(crate) fn render_mesh_for(level: u32, seed: u64) -> (Topology, Arc<refine::Refined>) {
    let topology = Topology::new(level, seed);
    let refined = Arc::new(refine::refine(&topology, RENDER_VERTEX_BUDGET));
    (topology, refined)
}

/// The static render mesh over `refined`: each vertex's direction on the
/// unit sphere (Bevy axes), the cells it blends, and its longitude shift on
/// the flat map. The shape comes from the cell data on the GPU, so this is
/// uploaded once per mesh level.
///
/// On the flat map a triangle that crosses the date line would stretch
/// across the whole map (and a fragment shader `discard` still pays for
/// every pixel). So each such triangle is replaced by two copies, one with
/// its western vertices shifted east by 2π (sitting at the map's east
/// edge) and one with its eastern vertices shifted west (at the west edge).
/// On the sphere the shifts don't apply and the copies coincide.
pub(crate) fn static_mesh(refined: &refine::Refined) -> Mesh {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};
    use std::f32::consts::{PI, TAU};
    let mut dirs = refined.positions(&vec![0.0; refined.dir.len()], 0.0);
    let mut cells: Vec<[u32; 3]> = refined.source.iter().map(|(t, _)| *t).collect();
    let mut weights: Vec<[f32; 3]> = refined.source.iter().map(|(_, w)| *w).collect();
    let mut shift = vec![0.0f32; dirs.len()];
    let lon = |d: [f32; 3]| (-d[2]).atan2(d[0]);
    let mut indices: Vec<u32> = Vec::with_capacity(refined.tris.len() * 3 + 1024);
    // Shifted duplicates, made once per (vertex, shift).
    let mut dup: std::collections::HashMap<(u32, bool), u32> = std::collections::HashMap::new();
    let mut dup_of = |v: u32, east: bool, dirs: &mut Vec<[f32; 3]>, cells: &mut Vec<[u32; 3]>, weights: &mut Vec<[f32; 3]>, shift: &mut Vec<f32>| {
        *dup.entry((v, east)).or_insert_with(|| {
            let i = v as usize;
            dirs.push(dirs[i]);
            cells.push(cells[i]);
            weights.push(weights[i]);
            shift.push(if east { TAU } else { -TAU });
            (dirs.len() - 1) as u32
        })
    };
    for t in &refined.tris {
        let l = t.map(|v| lon(dirs[v as usize]));
        let span = l.iter().cloned().fold(f32::MIN, f32::max) - l.iter().cloned().fold(f32::MAX, f32::min);
        if span <= PI {
            indices.extend_from_slice(t);
            continue;
        }
        // East-edge copy: western (negative-longitude) vertices shift east.
        for k in 0..3 {
            let v = if l[k] < 0.0 { dup_of(t[k], true, &mut dirs, &mut cells, &mut weights, &mut shift) } else { t[k] };
            indices.push(v);
        }
        // West-edge copy: eastern vertices shift west.
        for k in 0..3 {
            let v = if l[k] >= 0.0 { dup_of(t[k], false, &mut dirs, &mut cells, &mut weights, &mut shift) } else { t[k] };
            indices.push(v);
        }
    }
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, dirs);
    mesh.insert_attribute(ATTRIBUTE_CELLS, cells);
    mesh.insert_attribute(ATTRIBUTE_CELL_WEIGHTS, weights);
    mesh.insert_attribute(ATTRIBUTE_LON_SHIFT, shift);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Render vertices to aim for: enough to round the silhouette and blend
/// colours smoothly; the terrain shader adds the fine detail. The mesh is
/// static (uploaded once per level), so this costs GPU vertex work, not
/// uploads.
pub(crate) const RENDER_VERTEX_BUDGET: usize = 1_500_000;

/// Take the smoother's latest blend, its keyframe buffer when the keyframes
/// changed, and any adaptive GPU tree update atomically with it; set the
/// relief scale. The vertex shader does the rest.
pub(crate) fn reshape_globe(
    mut globe: ResMut<Globe>,
    exaggeration: Res<Exaggeration>,
    prep: Res<PrepLinkRes>,
    tile_state: Option<Res<crate::render::tiles::TileState>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut telemetry: ResMut<crate::dev::telemetry::Telemetry>,
) {
    globe.shown_exaggeration = exaggeration.scale;
    let Ok(mut slot) = prep.0.shown.try_lock() else { return };
    let Some(up) = slot.take() else { return };
    drop(slot);
    let started = Instant::now();
    if let Some(gs) = up.gpu_space {
        use bevy::asset::RenderAssetUsages;
        if let Some(ts) = tile_state.as_deref() {
            let _ = buffers.insert(&ts.space_tree, ShaderBuffer::new(gs.tree, RenderAssetUsages::RENDER_WORLD));
            let _ = buffers.insert(&ts.space_samples, ShaderBuffer::new(gs.samples, RenderAssetUsages::RENDER_WORLD));
        }
        globe.gpu_space = gs.space;
        globe.gpu_topology = gs.topology;
        globe.gpu_space_gen = gs.space_gen;
    }
    if let Some(cells) = up.cells {
        use bevy::asset::RenderAssetUsages;
        globe.shown_cells = cells.clone();
        // Render-world only, so the data moves to the GPU side uncopied.
        let _ = buffers.insert(&globe.cells, ShaderBuffer::new(cells, RenderAssetUsages::RENDER_WORLD));
        telemetry.reshapes += 1;
        telemetry.reshape_ms += started.elapsed().as_secs_f32() * 1000.0;
    }
    globe.blend = Blend { slots: up.slots, weights: up.weights, n_cells: up.n_cells };
}

/// The prep stage's mailbox, as a Bevy resource.
#[derive(Resource)]
pub(crate) struct PrepLinkRes(pub(crate) PrepLink);

/// Take the newest prepared frame, if one is ready, without ever blocking.
/// The planet radius, m, until the first frame brings the world's own
/// (`apply_frame`): the sim's default for `planet.radius` (Earth's). The only
/// place the viewer takes a radius from anything but the running world.
pub(crate) fn default_radius_m() -> f32 {
    sim::knobs::data_defaults().radius_m as f32
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_frame(
    prep: Res<PrepLinkRes>,
    mut globe: ResMut<Globe>,
    mut flow: ResMut<FlowField>,
    mut shell: ResMut<AtmosphereShell>,
    mut day: ResMut<DayNight>,
    mut latest: ResMut<ui::Latest>,
    ui_state: Res<ui::UiState>,
    mut images: ResMut<Assets<Image>>,
    mut fauna: ResMut<crate::render::fauna::Fauna>,
    mut plants: ResMut<crate::render::plants::Plants>,
    mut boulders: ResMut<crate::render::boulders::Boulders>,
    mut last_erratics: Local<Option<Arc<Vec<u16>>>>,
) {
    let Ok(mut slot) = prep.0.prepared.try_lock() else { return };
    let Some(mut p) = slot.take() else { return };
    drop(slot);
    if let Some((topology, space_gen)) = p.new_topology.take() {
        globe.topology = topology;
        globe.space_gen = space_gen;
    }
    let frame = &mut p.frame;
    for &(k, v) in &frame.knobs {
        match k {
            "planet.obliquity" => day.obliquity_deg = v as f32,
            "planet.rotation" => day.spin = if v < 0.0 { -1.0 } else { 1.0 },
            _ => {}
        }
    }
    shell.day_night = day.on;
    flow.wind = std::mem::take(&mut frame.wind);
    flow.current = std::mem::take(&mut frame.current);
    flow.land = std::mem::take(&mut frame.land);
    globe.radius_m = frame.radius_m as f32;
    shell.pressure_bar = frame.pressure_bar as f32;
    shell.o2_bar = frame.life.o2_bar as f32;
    shell.n2_bar = frame.n2_bar as f32;
    shell.dust_g_m2 = frame.dust_g_m2 as f32;
    ui::update_fan_image(&ui_state, &mut images, std::mem::take(&mut frame.fan), std::mem::take(&mut frame.spark));
    fauna.set_spots(std::mem::take(&mut frame.fauna));
    plants.set_orders(std::sync::Arc::clone(&frame.plant_orders));
    if last_erratics.as_ref().is_none_or(|prev| !Arc::ptr_eq(prev, &frame.erratics)) {
        boulders.set_erratics(frame.erratics.as_ref().clone());
        *last_erratics = Some(Arc::clone(&frame.erratics));
    }
    globe.elevation = std::mem::take(&mut p.elevation);
    globe.sea_level = p.sea_level;
    globe.roughness = std::mem::take(&mut p.roughness);
    globe.coast_amp = std::mem::take(&mut p.coast_amp);
    globe.recipe = std::mem::take(&mut p.recipe);
    globe.regolith_m = std::mem::take(&mut p.regolith_m);
    globe.top_material = std::mem::take(&mut p.top_material);
    globe.sub_material = std::mem::take(&mut p.sub_material);
    globe.bedding_dip_deg = std::mem::take(&mut p.bedding_dip_deg);
    globe.exposure_age_yr = std::mem::take(&mut p.exposure_age_yr);
    if let Some(c) = p.terrain_colors.take() {
        globe.terrain_colors = c;
    }
    latest.0 = Some(p.frame);
}

/// The simulation mesh and its render refinement, built at startup (the prep
/// thread needs them too) and moved into [`Globe`] in [`setup`].
#[derive(Resource)]
pub(crate) struct RenderMesh(pub(crate) Option<(Topology, Arc<refine::Refined>)>);

pub(crate) fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<GlobeMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut render_mesh: ResMut<RenderMesh>,
) {
    let (topology, refined) = render_mesh.0.take().expect("render mesh built in SimBridgePlugin");
    let handle = meshes.add(static_mesh(&refined));
    // Per-cell keyframes, filled in by the smoother (see smooth.rs).
    let cells = buffers.add(ShaderBuffer::new(
        vec![0u32; crate::sim_bridge::cell_record::CELL_WORDS],
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    ));
    // The globe's mesh is swapped for a render-world-only one on every
    // upload, so its bounds can't be recomputed; it's never off screen anyway.
    use bevy::camera::visibility::NoFrustumCulling;

    commands.spawn((
        LegacyGlobeMesh,
        Mesh3d(handle.clone()),
        MeshMaterial3d(materials.add(GlobeMaterial::new(cells.clone(), 0.0))),
        Transform::default(),
        NoFrustumCulling,
    ));
    // Copies one map-width east and west, shown only on the flat map, so it
    // scrolls without an edge (see mapview.rs).
    for offset in [std::f32::consts::TAU, -std::f32::consts::TAU] {
        commands.spawn((
            Mesh3d(handle.clone()),
            MeshMaterial3d(materials.add(GlobeMaterial::new(cells.clone(), offset))),
            Transform::default(),
            NoFrustumCulling,
            Visibility::Hidden,
            crate::input::mapview::MapCopy,
        ));
    }
    let gpu_space = topology.space.clone();
    let gpu_topology = Arc::new(topology.clone());
    commands.insert_resource(Globe {
        mesh: handle,
        topology,
        space_gen: 0,
        gpu_space_gen: 0,
        gpu_space,
        gpu_topology,
        legacy_space_gen: 0,
        radius_m: default_radius_m(),
        elevation: Vec::new(),
        sea_level: 0.0,
        roughness: Vec::new(),
        coast_amp: Vec::new(),
        recipe: Vec::new(),
        regolith_m: Vec::new(),
        top_material: Vec::new(),
        sub_material: Vec::new(),
        bedding_dip_deg: Vec::new(),
        exposure_age_yr: Vec::new(),
        terrain_colors: Vec::new(),
        shown_exaggeration: crate::input::camera::relief_config().default,
        refined,
        cells,
        shown_cells: Vec::new(),
        blend: Blend::default(),
    });

    // 4× MSAA smooths geometry edges (the limb, relief, flow streaks).
    // HDR so the volcanic glow can exceed white and bloom softly.
    commands.spawn((
        Camera3d::default(),
        crate::render::antialiasing::AntialiasingSetting::from_config().mode.msaa(),
        bevy::camera::Hdr,
        bevy::post_process::bloom::Bloom {
            intensity: 0.25,
            // Only light brighter than white blooms: lava, not the day side.
            prefilter: bevy::post_process::bloom::BloomPrefilter { threshold: 1.0, threshold_softness: 0.3 },
            ..bevy::post_process::bloom::Bloom::NATURAL
        },
        Transform::from_xyz(0.0, 0.0, 3.2).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Sun,
        DirectionalLight { illuminance: 9000.0, ..default() },
        Transform::from_xyz(1.0, 1.0, 1.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The CPU surface-height twin (`Globe::surface_height_m_at`) stays zero
    /// over deep ocean, positive over mountains, and varies smoothly as
    /// `v_spacing` refines across LOD levels.
    #[test]
    fn surface_height_twin_continuity() {
        let topology = Topology::new(4, 1);
        let n = topology.len();
        // Northern hemisphere land (+2000 m), southern hemisphere ocean (-2000 m).
        let elevation: Vec<f32> = topology.pos.iter().map(|p| (p[2] as f32) * 3000.0).collect();
        let sea_level = 0.0;
        let above: Vec<f32> = elevation.iter().map(|&e| e - sea_level).collect();
        let roughness = sim_detail::detail::cell_roughness(&topology.space, &above);
        let coast_amp = crate::render::shore::cell_noise_amp(&topology.space, &above);
        let recipe = vec![[0.6, 0.4, 0.2, 0.5]; n];
        let refined = Arc::new(refine::refine(&topology, 1000));
        let gpu_space = topology.space.clone();
        let gpu_topology = Arc::new(topology.clone());
        let globe = Globe {
            mesh: Handle::default(),
            radius_m: default_radius_m(),
            elevation,
            sea_level,
            roughness,
            coast_amp,
            recipe,
            regolith_m: Vec::new(),
            top_material: Vec::new(),
            sub_material: Vec::new(),
            bedding_dip_deg: Vec::new(),
            exposure_age_yr: Vec::new(),
            terrain_colors: Vec::new(),
            shown_exaggeration: 4.0,
            topology,
            space_gen: 0,
            gpu_space_gen: 0,
            gpu_space,
            gpu_topology,
            legacy_space_gen: 0,
            refined,
            cells: Handle::default(),
            shown_cells: Vec::new(),
            blend: Blend::default(),
        };

        // Deep south pole is ocean (height == 0).
        assert_eq!(globe.surface_height_m_at(Vec3::NEG_Y, 1e-4), 0.0);
        // North pole is high land (> 1000 m).
        let north_h = globe.surface_height_m_at(Vec3::Y, 1e-4);
        assert!(north_h > 1000.0, "expected high land at north pole, got {north_h}");

        // Smooth transition as v_spacing refines across LOD levels.
        let sample_dir = Vec3::new(0.2, 0.9, 0.38).normalize();
        let mut prev: Option<f32> = None;
        for step in 0..25 {
            let vs = 5e-3 * 0.88f32.powi(step);
            let h = globe.surface_height_m_at(sample_dir, vs);
            assert!(h.is_finite() && h >= 0.0);
            if let Some(p) = prev {
                assert!((h - p).abs() < 250.0, "height jump at step {step} (vs={vs}): {p} -> {h}");
            }
            prev = Some(h);
        }
    }
}
