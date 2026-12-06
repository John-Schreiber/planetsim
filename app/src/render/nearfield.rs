//! Near-field terrain: a level-of-detail mesh around the camera that adds
//! fractal relief below the simulation's cells (docs/rendering-and-lod.md,
//! options 3 and 4, a first version on the CPU).
//!
//! - **Rings:** nested square grids centred under the camera, each twice as
//!   coarse as the one inside it, cut out where the finer one lies. The
//!   finest spacing follows the camera's height, so descending subdivides
//!   the ground further and further.
//! - **Shape:** each vertex blends its three simulation cells as the globe's
//!   vertices do (barycentric in the cell triangle, so the surface rolls
//!   smoothly across the hex cells), on the GPU, from the same keyframes.
//! - **Detail:** fractal noise fixed to the planet, whose amplitude is the
//!   local roughness (relief between neighbouring cells, blended the same
//!   way), with octaves down to the vertex spacing, so each ring carries as
//!   much detail as it can show. The finest octave fades out toward each
//!   ring's edge and all detail toward the outermost edge, so rings and the
//!   globe beyond meet without steps.
//! - **Drawing:** the globe's own shaders (a `NEAR_FIELD` variant that adds
//!   the detail's height and slope), so colours, coasts, sea, weather and
//!   player effects match the globe exactly; the globe leaves the square to
//!   it (`GlobeUniform::near`), and the focus patch, inside, takes its own
//!   square from both.
//!
//! Visual only: nothing here touches the simulation.

use bevy::mesh::{Indices, MeshVertexAttribute, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, VertexFormat};
use rayon::prelude::*;
use sim::noise::{Noise, smoothstep};

use crate::render::effects::{GLOBE_SHADER, GLOBE_VERTEX_SHADER, GlobeMaterial, GlobeUniform};

/// Detail per vertex: x height m, yz slope east and north, m per radian, w
/// the globe's coast noise there (`shore::vertex_noise`).
pub(crate) const ATTRIBUTE_NEAR_DETAIL: MeshVertexAttribute =
    MeshVertexAttribute::new("Globe_NearDetail", 0x51a7_0c04, VertexFormat::Float32x4);

/// Share of the focus patch's half width inside which the near field isn't
/// drawn (the globe's hole is `patchview::HOLE`, larger).
const NEAR_UNDER_PATCH: f64 = 0.45;

/// Per vertex, the detail the previous mesh showed there (as
/// `ATTRIBUTE_NEAR_DETAIL`): a new mesh morphs from it over `MORPH_S`, so
/// rebuilds (zooming an octave, the rings sliding, re-anchoring, new data,
/// a patch arriving) ease in instead of popping.
pub(crate) const ATTRIBUTE_NEAR_FROM: MeshVertexAttribute =
    MeshVertexAttribute::new("Globe_NearFrom", 0x51a7_0c05, VertexFormat::Float32x4);

/// Height above sea (m) over which a cell's roughness fades in.
const ROUGH_FADE_M: f64 = 100.0;

/// Roughness change (m, at any cell) that rebuilds the near field.
const ROUGH_CHANGE_M: f64 = 5.0;

/// The builds' own pool, at the simulation's background priority, on half
/// the cores: on rayon's global pool the build (10-20 ms on every core)
/// took time from the frame and showed as hitches.
fn build_pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| crate::sim_bridge::simthread::background_pool((crate::sim_bridge::simthread::cores() / 2).max(2), crate::sim_bridge::simthread::Background::Simulation))
}

/// Seconds a new near-field mesh takes to morph from the previous one.
const MORPH_S: f32 = 0.6;

/// Camera altitude (planet radii) below which the near field is drawn.
const NEAR_ALTITUDE: f32 = 0.06;
/// Rings, and vertices per side of each.
const LEVELS: usize = 5;
const SIDE: i32 = 128;
/// How far (radians) the camera may move from the near field's anchor
/// before the frame is anchored afresh. Within it the vertices stay fixed
/// to the planet as the camera moves (the rings slide by whole cells), so
/// the detail doesn't shimmer; re-anchoring moves them once.
const ANCHOR_REACH: f32 = 0.12;
/// Finest vertex spacing as a share of the camera's altitude (rounded to a
/// power of two, so it changes only in octave steps).
pub(crate) const SPACING_PER_ALTITUDE: f64 = 0.02;
/// The near field never reaches further than this from its centre, radians.
const MAX_HALF: f64 = 0.45;
/// Detail amplitude at half a cell, as a share of the local roughness.
const DETAIL_PER_ROUGHNESS: f64 = 0.5;
/// Amplitude ratio between octaves (persistence): 0.75 is a Hurst exponent
/// of about 0.4, so slopes keep growing toward small scales as on real
/// mountains, before erosion carves anything.
const PERSISTENCE: f64 = 0.75;
/// Extra roughness per metre of height above sea: mountains carry local
/// relief that grows with their height, beyond what neighbouring cells show.
const MOUNTAIN_RELIEF: f64 = 0.35;

/// The near field's copy of the globe material: the same bindings, drawn
/// with the `NEAR_FIELD` vertex shader variant.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(crate) struct NearMaterial {
    #[uniform(0)]
    pub(crate) data: GlobeUniform,
    #[storage(1, read_only)]
    pub(crate) cells: Handle<bevy::render::storage::ShaderBuffer>,
    /// The baked noise (`noisetex.rs`), read by globe.wgsl's `tnoise`.
    #[texture(3, dimension = "3d")]
    #[sampler(4)]
    pub(crate) noise: Handle<Image>,
    /// Four independent noises (`noisetex.rs`), read by globe.wgsl's
    /// `fbm_looks` (mottle and snow line in one octave loop).
    #[texture(10, dimension = "3d")]
    pub(crate) noise4: Handle<Image>,
    /// The baked wind waves (`noisetex.rs`), read by globe.wgsl's `wind_waves`.
    #[texture(5, dimension = "3d")]
    #[sampler(6)]
    pub(crate) waves: Handle<Image>,
    /// The sky seen from the ground (`skylut.rs`): ambient light and the
    /// sea's reflection.
    #[texture(11, dimension = "3d")]
    #[sampler(12)]
    pub(crate) sky: Handle<Image>,
    /// The baked life tiles (`noisetex.rs`).
    #[texture(13)]
    #[sampler(14)]
    pub(crate) life: Handle<Image>,
}

impl Material for NearMaterial {
    fn vertex_shader() -> bevy::shader::ShaderRef {
        bevy::shader::ShaderRef::Handle(GLOBE_VERTEX_SHADER)
    }
    fn fragment_shader() -> bevy::shader::ShaderRef {
        bevy::shader::ShaderRef::Handle(GLOBE_SHADER)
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
        let vertex = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            crate::render::globe::ATTRIBUTE_CELLS.at_shader_location(1),
            crate::render::globe::ATTRIBUTE_CELL_WEIGHTS.at_shader_location(2),
            crate::render::globe::ATTRIBUTE_LON_SHIFT.at_shader_location(3),
            ATTRIBUTE_NEAR_DETAIL.at_shader_location(4),
            ATTRIBUTE_NEAR_FROM.at_shader_location(5),
        ])?;
        descriptor.vertex.buffers = vec![vertex];
        descriptor.vertex.shader_defs.push("NEAR_FIELD".into());
        Ok(())
    }
}

#[derive(Component)]
pub(crate) struct NearMesh;

/// What the current mesh was built for.
#[derive(Clone, Copy)]
struct Built {
    /// The frame's anchor, and the grid's centre on its tangent plane.
    anchor: Vec3,
    offset: (f64, f64),
    spacing: f64,
    elevation_stamp: u64,
    /// The focus patch's centre then, if there was one.
    patch: Option<Vec3>,
}

/// The focus patch's square, as the near field sees it. Under the patch's
/// rim, where the patch fades out over the near field, the near field sinks
/// by as much as the octaves it can't show (finer than its vertices, which
/// the patch has) could lift the patch's ground, so the fading patch is
/// always drawn over it rather than cut by it.
#[derive(Clone, Copy, PartialEq)]
struct PatchSquare {
    /// Centre, east and north, Bevy axes.
    c: Vec3,
    e: Vec3,
    n: Vec3,
    /// Half width, radians on the tangent plane.
    half: f64,
    /// The patch's shortest detail wavelength, radians.
    min_wavelength: f64,
}

impl PatchSquare {
    fn from_shown(radius_m: f64) -> Option<Self> {
        // The patch as drawn, not as last published: the near field sinks
        // only once the overlay is there to cover it.
        let f = crate::render::patchview::on_screen()?;
        Some(PatchSquare {
            c: crate::to_bevy(f.center).normalize(),
            e: crate::to_bevy(f.east).normalize(),
            n: crate::to_bevy(f.north).normalize(),
            half: 0.5 * f.n as f64 * f.dx / radius_m,
            min_wavelength: crate::render::patchview::detail_min_wavelength(f.dx, radius_m),
        })
    }

    /// How far to sink at direction `d`, as a share of the most: all of it
    /// inside the patch's hole, easing to none at the patch's edge.
    fn sink(&self, d: Vec3) -> f64 {
        let along = d.dot(self.c);
        if along <= 0.0 {
            return 0.0;
        }
        let (u, v) = (d.dot(self.e) / along, d.dot(self.n) / along);
        let e = u.abs().max(v.abs()) as f64 / self.half;
        1.0 - smoothstep(crate::render::patchview::HOLE, 1.0, e)
    }
}

#[derive(Resource, Default)]
pub(crate) struct NearField {
    /// What the mesh on screen was built for.
    built: Option<Built>,
    /// A build running on a worker thread (5-15 ms: too long for a frame),
    /// what it is for, and where its mesh will arrive.
    pending: Option<(Built, std::sync::Arc<std::sync::Mutex<Option<Mesh>>>)>,
    /// The simulation mesh, and per vertex the triangles around it, shared
    /// with the worker.
    topology: Option<std::sync::Arc<sim::mesh::Mesh>>,
    tris_of: std::sync::Arc<Vec<Vec<u32>>>,
    topology_len: usize,
    /// Roughness per cell, m, and the elevation it was made from.
    rough: std::sync::Arc<Vec<f64>>,
    elevation_stamp: u64,
    last_elevation_ptr: usize,
    /// The frame's anchor: a simulation vertex near the camera.
    anchor: Option<Vec3>,
    last_build: Option<std::time::Instant>,
    /// What the mesh on screen (or on its way) was built from: the next
    /// build morphs from it.
    from: Option<std::sync::Arc<Config>>,
    /// When the mesh on screen arrived (its morph runs from then).
    arrived: Option<std::time::Instant>,
}

/// Everything a build's surface depends on besides the topology.
#[derive(Clone)]
struct Config {
    anchor: Vec3,
    offset: (f64, f64),
    spacing: f64,
    rough: std::sync::Arc<Vec<f64>>,
    patch: Option<PatchSquare>,
}

impl NearField {
    /// The simulation mesh and the triangles around each vertex, shared
    /// with other builders (the focus patch overlay), once known.
    #[allow(clippy::type_complexity)]
    pub(crate) fn shared(&self) -> Option<(std::sync::Arc<sim::mesh::Mesh>, std::sync::Arc<Vec<Vec<u32>>>)> {
        Some((self.topology.clone()?, self.tris_of.clone()))
    }
}

/// Seed of the near field's detail noise (the focus patch starts from the
/// same detail, so it matches what was seen from above).
pub(crate) const DETAIL_SEED: u32 = 0x5ea7_0e1d;

/// Relief between neighbouring cells, m (zero at sea): how rough the
/// ground below the cell scale is likely to be. It fades in over the
/// `ROUGH_FADE_M` above sea level, so a cell that rises out of the sea
/// (isostasy, sea level) gains its detail gradually, not in one step.
pub(crate) fn roughness(topology: &sim::mesh::Mesh, elevation: &[f32], sea: f32) -> Vec<f64> {
    (0..topology.len())
        .map(|i| {
            let e = elevation.get(i).copied().unwrap_or(0.0);
            if e <= sea {
                return 0.0;
            }
            let fade = smoothstep(0.0, ROUGH_FADE_M, (e - sea) as f64);
            let nb = topology.neighbors(i);
            let ms: f64 = nb.iter().map(|&j| {
                let d = (elevation.get(j as usize).copied().unwrap_or(e).max(sea) - e) as f64;
                d * d
            }).sum::<f64>()
                / nb.len().max(1) as f64;
            fade * (ms.sqrt() + MOUNTAIN_RELIEF * (e - sea) as f64)
        })
        .collect()
}

/// Per simulation vertex: the triangles around it.
pub(crate) fn tris_of(topology: &sim::mesh::Mesh) -> Vec<Vec<u32>> {
    let mut tris_of = vec![Vec::new(); topology.len()];
    for (t, tri) in topology.tris.iter().enumerate() {
        for &v in tri {
            tris_of[v as usize].push(t as u32);
        }
    }
    tris_of
}

/// The simulation triangle containing `p` (simulation axes) and its
/// barycentric weights.
pub(crate) fn locate(topology: &sim::mesh::Mesh, tris_of: &[Vec<u32>], p: [f64; 3]) -> ([u32; 3], [f32; 3]) {
    let v = topology.nearest_fast(p) as usize;
    let mut best = (topology.tris[tris_of[v][0] as usize], [1.0f32, 0.0, 0.0], f64::MIN);
    for &t in &tris_of[v] {
        let tri = topology.tris[t as usize];
        let [a, b, c] = tri.map(|k| topology.pos[k as usize]);
        // Solve p = wa a + wb b + wc c (then normalise the weights).
        let det = |x: [f64; 3], y: [f64; 3], z: [f64; 3]| {
            x[0] * (y[1] * z[2] - y[2] * z[1]) - x[1] * (y[0] * z[2] - y[2] * z[0]) + x[2] * (y[0] * z[1] - y[1] * z[0])
        };
        let d = det(a, b, c);
        if d.abs() < 1e-18 {
            continue;
        }
        let w = [det(p, b, c) / d, det(a, p, c) / d, det(a, b, p) / d];
        let s = w[0] + w[1] + w[2];
        if s <= 0.0 {
            continue;
        }
        let w = w.map(|x| x / s);
        let worst = w[0].min(w[1]).min(w[2]);
        if worst > best.2 {
            best = (tri, w.map(|x| x.max(0.0) as f32), worst);
        }
    }
    let (tri, w, _) = best;
    let sum = (w[0] + w[1] + w[2]).max(1e-9);
    (tri, w.map(|x| x / sum))
}

/// The detail height at a direction (Bevy axes), m: what the cells can't
/// carry, from half a cell down to `min_wavelength` (radians; the finest
/// octave scaled by `last`). Amplitude follows a power law in wavelength
/// (`PERSISTENCE` per halving), starting at `DETAIL_PER_ROUGHNESS` of the
/// local roughness `rough` at half a cell. The larger octaves are ridged
/// (crests and valleys), centred so the detail doesn't lift the ground.
pub(crate) fn detail(noise: &Noise, d: Vec3, rough: f64, cell: f64, min_wavelength: f64, last: f64) -> f64 {
    if rough <= 0.0 {
        return 0.0;
    }
    let mut sum = 0.0;
    let mut amp = 1.0;
    let mut wavelength = 0.5 * cell;
    let mut k = 0;
    while wavelength >= min_wavelength && k < 18 {
        let f = 1.0 / wavelength;
        let a = if wavelength * 0.5 < min_wavelength { amp * last } else { amp };
        let off = k as f64 * 19.7;
        let n = noise.sample([d.x as f64 * f + off, d.y as f64 * f - off, d.z as f64 * f + 0.5 * off]);
        // Ridged (mean about zero) in the larger octaves, plain below.
        let v = if k < 3 { 0.6 - 2.0 * n.abs() } else { n };
        sum += a * v;
        amp *= PERSISTENCE;
        wavelength *= 0.5;
        k += 1;
    }
    rough * DETAIL_PER_ROUGHNESS * sum
}

/// The most the detail's octaves with wavelengths from `finest` up to (not
/// including) `coarsest` can add, m (`detail`'s sum at its extremes).
fn detail_bound(rough: f64, cell: f64, finest: f64, coarsest: f64) -> f64 {
    if rough <= 0.0 {
        return 0.0;
    }
    let (mut sum, mut amp, mut wavelength, mut k) = (0.0, 1.0, 0.5 * cell, 0);
    while wavelength >= finest && k < 18 {
        if wavelength < coarsest {
            // Ridged octaves reach 1.4 below their mean, plain ones 1.
            sum += amp * if k < 3 { 1.4 } else { 1.0 };
        }
        amp *= PERSISTENCE;
        wavelength *= 0.5;
        k += 1;
    }
    rough * DETAIL_PER_ROUGHNESS * sum
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update_near(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut near_materials: ResMut<Assets<NearMaterial>>,
    mut globe_materials: ResMut<Assets<GlobeMaterial>>,
    globe: Option<Res<crate::render::globe::Globe>>,
    orbit: Res<crate::input::camera::Orbit>,
    map: Res<crate::input::mapview::MapView>,
    camera: Query<&Transform, With<Camera3d>>,
    mut state: ResMut<NearField>,
    mut shown: Query<(Entity, &Mesh3d, &MeshMaterial3d<NearMaterial>, &mut Visibility), With<NearMesh>>,
) {
    let Some(globe) = globe else { return };
    let Ok(cam) = camera.single() else { return };
    let cfg = crate::util::config::AppConfig::get();
    let active = orbit.altitude < NEAR_ALTITUDE && map.t < 0.05 && !cfg.no_near;
    let mut square = Vec4::ZERO;
    let mut near_box = Vec4::ZERO;
    if active {
        let topology = &globe.topology;
        if state.topology_len != topology.len() {
            state.tris_of = std::sync::Arc::new(tris_of(topology));
            state.topology = Some(std::sync::Arc::new(topology.clone()));
            state.topology_len = topology.len();
            state.built = None;
            state.pending = None;
        }
        // New elevation: new roughness (the vector is replaced per frame).
        let ptr = globe.elevation.as_ptr() as usize;
        if ptr != state.last_elevation_ptr && globe.elevation.len() == topology.len() {
            state.last_elevation_ptr = ptr;
            // Only a real change rebuilds: the playback nudges heights every
            // frame, and rebuilding for that (twice a second) cost a worker
            // build each time and twitched the detail by ~10 m.
            let rough = roughness(topology, &globe.elevation, globe.sea_level);
            let changed = rough.len() != state.rough.len()
                || rough.iter().zip(state.rough.iter()).any(|(a, b)| (a - b).abs() > ROUGH_CHANGE_M);
            if changed {
                state.rough = std::sync::Arc::new(rough);
                state.elevation_stamp += 1;
            }
        }
        // A finished build goes on screen.
        let arrived = match &state.pending {
            Some((b, slot)) => match slot.lock().ok().and_then(|mut m| m.take()) {
                Some(mesh) => Some(Some((*b, mesh))),
                // The worker is gone without a mesh (it panicked): try again.
                None if std::sync::Arc::strong_count(slot) == 1 => Some(None),
                None => None,
            },
            None => None,
        };
        if let Some(done) = arrived {
            state.pending = None;
            if let Some((b, mesh)) = done {
                state.built = Some(b);
                state.arrived = Some(std::time::Instant::now());
                match shown.iter().next() {
                    Some((_, handle, _, _)) => {
                        let _ = meshes.insert(&handle.0, mesh);
                    }
                    None => {
                        let material = near_materials.add(NearMaterial {
                            data: globe_materials.iter().next().map(|(_, g)| g.data.clone()).unwrap_or_else(|| GlobeMaterial::new(globe.cells.clone(), 0.0).data),
                            cells: globe.cells.clone(),
                            noise: crate::render::noisetex::NOISE_TEXTURE,
                            noise4: crate::render::noisetex::NOISE4_TEXTURE,
                            waves: crate::render::noisetex::WAVE_TEXTURE,
                            sky: crate::render::skylut::SKY_TABLE,
                            life: crate::render::noisetex::LIFE_TEXTURE,
                        });
                        commands.spawn((NearMesh, Mesh3d(meshes.add(mesh)), MeshMaterial3d(material), Transform::default(), Visibility::Inherited));
                    }
                }
            }
        }
        // Clipmap snapping: spacing in octave steps, a frame anchored at a
        // simulation vertex, and the grid centred on whole multiples of the
        // coarsest ring's spacing in that frame. Each vertex then sits at a
        // fixed place on the planet while the camera moves; centring on the
        // camera itself resampled the detail at new places every rebuild,
        // and ridges jumped (the owner: "the ridges aren't fixed").
        let cam_dir = cam.translation.normalize();
        let spacing = 2f64.powf((orbit.altitude as f64 * SPACING_PER_ALTITUDE).max(2e-6).log2().round());
        if state.anchor.is_none_or(|a| a.angle_between(cam_dir) > ANCHOR_REACH) {
            let v = topology.nearest_fast(crate::input::pick::to_sim(cam_dir)) as usize;
            state.anchor = Some(crate::to_bevy(topology.pos[v]).normalize());
        }
        let anchor = state.anchor.unwrap_or(cam_dir);
        let (east, north) = frame(anchor);
        let along = cam_dir.dot(anchor).max(1e-6) as f64;
        let coarse = spacing * (1 << (LEVELS - 1)) as f64;
        let snap = |t: f64| (t / along / coarse).round() * coarse;
        let offset = (snap(cam_dir.dot(east) as f64), snap(cam_dir.dot(north) as f64));
        let patch = PatchSquare::from_shown(globe.radius_m as f64);
        // Compared with what is on its way, if anything, else what is shown;
        // one build at a time.
        let rebuild = state.pending.is_none()
            && match state.pending.as_ref().map(|p| p.0).or(state.built) {
            None => true,
            Some(b) => {
                let moved = b.anchor != anchor || b.offset != offset;
                let zoomed = b.spacing != spacing;
                // New data: rebuild, but not more than twice a second.
                let data = b.elevation_stamp != state.elevation_stamp && state.last_build.is_none_or(|t| t.elapsed().as_secs_f32() > 0.5);
                let new_patch = b.patch != patch.map(|p| p.c);
                moved || zoomed || data || new_patch
            }
        };
        if rebuild
            && !state.rough.is_empty()
            && let Some(topology) = state.topology.clone()
        {
            let tris = state.tris_of.clone();
            let config = std::sync::Arc::new(Config { anchor, offset, spacing, rough: state.rough.clone(), patch });
            // The first build has nothing to morph from.
            let from = state.from.replace(config.clone());
            let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
            let out = slot.clone();
            let timing = cfg.is_demo() || crate::dev::bench::active();
            build_pool().spawn(move || {
                let t0 = std::time::Instant::now();
                let mesh = build(&topology, &tris, &config, from.as_deref());
                if timing {
                    // How far the surface would have jumped without the morph.
                    let jump = match (mesh.attribute(ATTRIBUTE_NEAR_DETAIL), mesh.attribute(ATTRIBUTE_NEAR_FROM)) {
                        (Some(bevy::mesh::VertexAttributeValues::Float32x4(a)), Some(bevy::mesh::VertexAttributeValues::Float32x4(b))) => {
                            let ss: f64 = a.iter().zip(b).map(|(a, b)| ((a[0] - b[0]) as f64).powi(2)).sum();
                            (ss / a.len().max(1) as f64).sqrt()
                        }
                        _ => 0.0,
                    };
                    eprintln!("near: rebuilt in {:.1} ms (worker), morphing a {jump:.0} m rms jump", t0.elapsed().as_secs_f64() * 1e3);
                }
                if let Ok(mut m) = out.lock() {
                    *m = Some(mesh);
                }
            });
            state.pending = Some((Built { anchor, offset, spacing, elevation_stamp: state.elevation_stamp, patch: patch.map(|p| p.c) }, slot));
            state.last_build = Some(std::time::Instant::now());
        }
        if let Some(b) = state.built {
            let half = outer_half(b.spacing);
            square = b.anchor.extend(1.0);
            near_box = Vec4::new(b.offset.0 as f32, b.offset.1 as f32, (0.985 * half) as f32, 0.0);
        }
    }
    let vis = if active && !crate::dev::bench::hides_near() { Visibility::Inherited } else { Visibility::Hidden };
    for (_, _, _, mut v) in &mut shown {
        if *v != vis {
            *v = vis;
        }
    }
    // The globe leaves the square to the near field; the near field's copy
    // draws everything the globe's does there.
    let mut data = None;
    for (_, m) in globe_materials.iter_mut() {
        if m.data.near != square {
            m.data.near = square;
        }
        if m.data.near_box != near_box {
            m.data.near_box = near_box;
        }
        if data.is_none() && m.data.relief.w == 0.0 {
            data = Some(m.data.clone());
        }
    }
    if let Some(mut d) = data {
        // Negative marks the near field's own copy: no hole, softer bump.
        // y: how far the mesh on screen has morphed from the one before
        // (0 … 1, eased). x: its finest vertex spacing, radians (the
        // fragment shader wiggles the coast below it; `shore`).
        let t = state.arrived.map_or(1.0, |a| (a.elapsed().as_secs_f32() / MORPH_S).min(1.0));
        let spacing = state.built.map_or(0.0, |b| b.spacing as f32);
        d.near = Vec4::new(spacing, crate::util::math::smoothstep01(t), 0.0, -1.0);
        // A smaller hole for the focus patch than the globe's: the near
        // field sinks under the patch (`PatchSquare::sink`), so the patch
        // draws over it where it stands, and where the patch's fading rim
        // stands above the near field the line of sight finds ground under
        // it instead of the empty square (a black crack along the edge).
        // Deep inside, the patch is opaque and the near field well below
        // it, so it is cut there to save shading it twice.
        d.focus.w *= (NEAR_UNDER_PATCH / crate::render::patchview::HOLE) as f32;
        for (_, m) in near_materials.iter_mut() {
            m.data = d.clone();
        }
    }
}

/// Half the width of the whole near field, radians (on the tangent plane,
/// gnomonic).
fn outer_half(spacing: f64) -> f64 {
    (0.5 * SIDE as f64 * spacing * (1 << (LEVELS - 1)) as f64).min(MAX_HALF)
}

/// East and north at `anchor` (Bevy axes), as the globe shader takes them.
fn frame(anchor: Vec3) -> (Vec3, Vec3) {
    let east = Vec3::Y.cross(anchor).normalize_or(Vec3::X);
    (east, anchor.cross(east))
}

/// One build's surface: the rings' layout and the detail on them, so a
/// vertex of this build, or any direction (for the next build's morph),
/// can be evaluated.
struct Field<'a> {
    topology: &'a sim::mesh::Mesh,
    tris_of: &'a [Vec<u32>],
    rough: &'a [f64],
    anchor: Vec3,
    east: Vec3,
    north: Vec3,
    offset: (f64, f64),
    spacing: f64,
    patch: Option<PatchSquare>,
    cell: f64,
    outer: f64,
    noise: Noise,
}

impl<'a> Field<'a> {
    fn new(topology: &'a sim::mesh::Mesh, tris_of: &'a [Vec<u32>], c: &'a Config) -> Self {
        let (east, north) = frame(c.anchor);
        Field {
            topology,
            tris_of,
            rough: &c.rough,
            anchor: c.anchor,
            east,
            north,
            offset: c.offset,
            spacing: c.spacing,
            patch: c.patch,
            cell: topology.mean_spacing(),
            outer: outer_half(c.spacing),
            noise: Noise::new(DETAIL_SEED),
        }
    }

    fn half_of(&self, l: usize) -> f64 {
        (0.5 * SIDE as f64 * self.spacing * (1 << l) as f64).min(self.outer)
    }

    /// Half width and grid spacing actually used at a level (the grid is
    /// stretched to fit its half width exactly).
    fn grid_of(&self, l: usize) -> (f64, f64) {
        let half = self.half_of(l);
        let n = (2.0 * half / (self.spacing * (1 << l) as f64)).round().max(2.0);
        (half, 2.0 * half / n)
    }

    /// Direction, cells and detail at (x, y) on the tangent plane, drawn at
    /// `level`'s resolution.
    fn eval(&self, x: f64, y: f64, level: usize) -> ([f32; 3], [u32; 3], [f32; 3], [f32; 4]) {
        let (anchor, east, north) = (self.anchor, self.east, self.north);
        let d = (anchor + east * (self.offset.0 + x) as f32 + north * (self.offset.1 + y) as f32).normalize();
        let (tri, w) = locate(self.topology, self.tris_of, crate::input::pick::to_sim(d));
        let r = tri.iter().zip(w).map(|(&c, w)| self.rough[c as usize] * w as f64).sum::<f64>();
        // Octaves down to twice this level's spacing; the finest one fades
        // out over the level's outer quarter, so the coarser ring outside
        // meets it; and all detail fades over the outermost level's outer
        // quarter, to meet the globe.
        let s = self.spacing * (1 << level) as f64;
        let half = self.half_of(level);
        let edge = x.abs().max(y.abs()) / half;
        let last = 1.0 - smoothstep(0.75, 1.0, edge);
        let fade = 1.0 - smoothstep(0.75, 1.0, x.abs().max(y.abs()) / self.outer);
        let r = r * fade;
        let deepest = self.patch.map_or(0.0, |p| detail_bound(r, self.cell, p.min_wavelength, 2.0 * s * if last < 0.999 { 2.0 } else { 1.0 }));
        let h = |dd: Vec3| {
            let own = detail(&self.noise, dd, r, self.cell, 2.0 * s, last);
            match self.patch {
                Some(p) if deepest > 0.0 => own - deepest * p.sink(dd),
                _ => own,
            }
        };
        let h0 = h(d);
        // Slope by central differences over half a spacing, m per radian.
        let e = (0.5 * s) as f32;
        let de = (h((d + east * e).normalize()) - h((d - east * e).normalize())) / (2.0 * e as f64);
        let dn = (h((d + north * e).normalize()) - h((d - north * e).normalize())) / (2.0 * e as f64);
        // The globe's coast noise at this level's spacing (`shore`).
        let coast = crate::render::shore::vertex_noise(d, s);
        (d.to_array(), tri, w, [h0 as f32, de as f32, dn as f32, coast])
    }

    /// The detail this build shows in direction `d` (zero outside it): for
    /// the next build to morph from.
    fn detail_at(&self, d: Vec3) -> [f32; 4] {
        let along = d.dot(self.anchor);
        if along <= 0.0 {
            return [0.0; 4];
        }
        let (x, y) = ((d.dot(self.east) / along) as f64 - self.offset.0, (d.dot(self.north) / along) as f64 - self.offset.1);
        let m = x.abs().max(y.abs());
        if m >= self.outer {
            return [0.0; 4];
        }
        let level = (0..LEVELS).find(|&l| m <= self.half_of(l)).unwrap_or(LEVELS - 1);
        self.eval(x, y, level).3
    }
}

/// The rings, on `anchor`'s tangent plane (gnomonic), centred at `offset`
/// on it; each vertex also carries what `from` (the build before) showed
/// there, to morph from.
fn build(topology: &sim::mesh::Mesh, tris_of: &[Vec<u32>], config: &Config, from: Option<&Config>) -> Mesh {
    let field = Field::new(topology, tris_of, config);
    let before = from.map(|c| Field::new(topology, tris_of, c));
    // If (x, y) lies on level l's outer edge but not on a vertex of the next
    // coarser level: the two coarser vertices it lies between, and the
    // fraction along.
    #[allow(clippy::type_complexity)]
    let t_junction = |x: f64, y: f64, l: usize| -> Option<((f64, f64), (f64, f64), f64)> {
        if l + 1 >= LEVELS {
            return None;
        }
        let (half, _) = field.grid_of(l);
        let (big, s) = field.grid_of(l + 1);
        if big <= half + 1e-12 {
            return None;
        }
        let eps = 1e-6 * s;
        // The coarser grid's lines must run along this level's edge.
        let k = (half + big) / s;
        if (k - k.round()).abs() > 1e-6 {
            return None;
        }
        let on_x = (x.abs() - half).abs() < eps;
        let on_y = (y.abs() - half).abs() < eps;
        // Coordinate along the edge.
        let t = match (on_x, on_y) {
            (true, false) => y,
            (false, true) => x,
            _ => return None,
        };
        let g = (t + big) / s;
        let (lo, frac) = (g.floor(), g - g.floor());
        if !(1e-6..=1.0 - 1e-6).contains(&frac) {
            return None;
        }
        let (ta, tb) = (-big + lo * s, -big + (lo + 1.0) * s);
        Some(if on_x { ((x, ta), (x, tb), frac) } else { ((ta, y), (tb, y), frac) })
    };

    // Vertices per level: grid (i, j) on the tangent plane, keeping those
    // in a quad that is not wholly inside the next finer level.
    struct V {
        x: f64,
        y: f64,
        level: usize,
    }
    let mut verts: Vec<V> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for l in 0..LEVELS {
        let s = field.spacing * (1 << l) as f64;
        let half = field.half_of(l);
        let n = (2.0 * half / s).round().max(2.0) as i32;
        let s = 2.0 * half / n as f64;
        let inner = if l == 0 { 0.0 } else { field.half_of(l - 1) };
        if l > 0 && inner >= half - 1e-12 {
            continue;
        }
        let mut id = vec![u32::MAX; ((n + 1) * (n + 1)) as usize];
        let at = |i: i32, j: i32| -> (f64, f64) { (-half + i as f64 * s, -half + j as f64 * s) };
        let inside_inner = |x: f64, y: f64| l > 0 && x.abs() < inner - 1e-9 && y.abs() < inner - 1e-9;
        for j in 0..n {
            for i in 0..n {
                let (x0, y0) = at(i, j);
                let (x1, y1) = at(i + 1, j + 1);
                // Skip quads wholly inside the finer level.
                if inside_inner(x0, y0) && inside_inner(x1, y1) && inside_inner(x0, y1) && inside_inner(x1, y0) {
                    continue;
                }
                let mut q = [0u32; 4];
                for (k, (a, b)) in [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].into_iter().enumerate() {
                    let slot = (b * (n + 1) + a) as usize;
                    if id[slot] == u32::MAX {
                        let (x, y) = at(a, b);
                        id[slot] = verts.len() as u32;
                        verts.push(V { x, y, level: l });
                    }
                    q[k] = id[slot];
                }
                // Counter-clockwise seen from outside (east × north is up).
                indices.extend_from_slice(&[q[0], q[1], q[2], q[0], q[2], q[3]]);
            }
        }
    }

    #[allow(clippy::type_complexity)]
    let data: Vec<([f32; 3], [u32; 3], [f32; 3], [f32; 4], [f32; 4])> = verts
        .par_iter()
        .map(|v| {
            let (d, tri, w, det) = match t_junction(v.x, v.y, v.level) {
                // A vertex on a level's outer edge between two of the coarser
                // level's vertices takes the value on that coarser edge, so no
                // crack opens between the rings.
                Some(((xa, ya), (xb, yb), f)) => {
                    let (a, b) = (field.eval(xa, ya, v.level + 1), field.eval(xb, yb, v.level + 1));
                    let lerp = |p: [f32; 3], q: [f32; 3]| [0, 1, 2].map(|k| p[k] + (q[k] - p[k]) * f as f32);
                    let lerp4 = |p: [f32; 4], q: [f32; 4]| [0, 1, 2, 3].map(|k| p[k] + (q[k] - p[k]) * f as f32);
                    let d = Vec3::from_array(lerp(a.0, b.0)).normalize().to_array();
                    if a.1 == b.1 {
                        (d, a.1, lerp(a.2, b.2), lerp4(a.3, b.3))
                    } else {
                        let own = field.eval(v.x, v.y, v.level);
                        (d, own.1, own.2, lerp4(a.3, b.3))
                    }
                }
                None => field.eval(v.x, v.y, v.level),
            };
            // What the mesh before showed here; with nothing before, no morph.
            let was = before.as_ref().map_or(det, |b| b.detail_at(Vec3::from_array(d)));
            (d, tri, w, det, was)
        })
        .collect();
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::RENDER_WORLD);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, data.iter().map(|x| x.0).collect::<Vec<_>>());
    mesh.insert_attribute(crate::render::globe::ATTRIBUTE_CELLS, data.iter().map(|x| x.1).collect::<Vec<_>>());
    mesh.insert_attribute(crate::render::globe::ATTRIBUTE_CELL_WEIGHTS, data.iter().map(|x| x.2).collect::<Vec<_>>());
    mesh.insert_attribute(crate::render::globe::ATTRIBUTE_LON_SHIFT, vec![0.0f32; data.len()]);
    mesh.insert_attribute(ATTRIBUTE_NEAR_DETAIL, data.iter().map(|x| x.3).collect::<Vec<_>>());
    mesh.insert_attribute(ATTRIBUTE_NEAR_FROM, data.iter().map(|x| x.4).collect::<Vec<_>>());
    mesh.insert_indices(Indices::U32(indices));
    mesh
}
