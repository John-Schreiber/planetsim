//! Plants in 3D near the camera (`docs/plants-3d-plan.md`): the `[plants]
//! tuft_figure` of `roles.toml`, built once per variant at real size by
//! `sim_detail::figure_mesh`, scattered on the ground where the cell has
//! plant cover (`life.x` > 0), in the cover colour.
//!
//! Scatter (plan step 2): sites on a fine lattice fixed to the planet
//! (equal-angle coordinates on the cube face below the eye), each jittered a
//! whole cell by a hash of its lattice index, so a spot has the same plants
//! on every visit (until the eye crosses a cube face's edge). A site
//! is kept by three fixed ranks: under the cover times a clump field with
//! real sizes (`clump_m`), under the distance thinning (full density to
//! `full_m`, then falling as (full_m / d)² through nested lattice levels),
//! and under the range fade over the last `fade_share` of `range_m`. Each
//! plant gets a variant, scale, yaw, lean and tint from its own hash (D4),
//! and its colour is muted as the ground's cover is (`plant_mute`).
//! Each sits at the CPU twin of the drawn ground height
//! (`Globe::surface_height_m_at_f64`, as the camera uses). The copies are
//! merged into one mesh with vertex colours (one draw), rebuilt when the
//! eye has moved half the full-density radius (or half its height).
//! Real GPU instancing with a per-instance record comes with step 3.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use bevy::asset::RenderAssetUsages;
use bevy::math::DVec3;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;

use crate::render::globe::Globe;
use crate::sim_bridge::cell_record::{CellField, get};
use sim_detail::figure_mesh::{COLOUR_ACCENT, COLOUR_DARK, COLOUR_SECONDARY, FigureMesh};
use sim_lore::stand::{PlantForm, PlantOrderSummary, PlantOrders};

/// Set by the frame bench's plants-off views (`Ablate::NoPlants`).
pub(crate) static BENCH_OFF: AtomicBool = AtomicBool::new(false);
/// The bench's motion views hold the sway at this time (ms); below 0 it runs.
pub(crate) static BENCH_SWAY_MS: AtomicI64 = AtomicI64::new(-1);

/// Herb and forest tints of the ground cover, as `globe.wgsl` multiplies them
/// onto the ground colour (checked against the shader by a test below).
const HERBS_DRY: [f32; 3] = [1.30, 1.08, 0.62];
const HERBS_WET: [f32; 3] = [0.80, 1.18, 0.62];
const FOREST: [f32; 3] = [0.52, 0.74, 0.55];

/// Hash salts for a site's independent draws.
const S_JX: i64 = 1;
const S_JY: i64 = 2;
const S_THIN: i64 = 3;
const S_FADE: i64 = 4;
const S_COVER: i64 = 5;
const S_VARIANT: i64 = 6;
const S_SCALE: i64 = 7;
const S_YAW: i64 = 8;
const S_LEAN: i64 = 9;
const S_LEAN_DIR: i64 = 10;
const S_TINT: i64 = 11;
const S_HUE: i64 = 12;
const S_PATCH: i64 = 13;
const S_DEAD: i64 = 15;
const S_BLADE: i64 = 16;
const S_PHASE: i64 = 17;

/// The gust field's period (m): its waves fit it whole, so the field's coordinates wrap without a seam.
const GUST_PERIOD_M: f64 = 4096.0;
/// The flutter clock wraps (s), for f32 precision: one small jump every 68 minutes.
const SWAY_CLOCK_S: f64 = 4096.0;

pub(crate) const PLANT_SWAY_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("7c1e5a90-3b2d-4f6e-9a81-2d4c6b8e0f17");

/// The plants' material: Bevy's StandardMaterial (matte, lit like everything else), with a vertex stage
/// that sways the blades (`plant_sway.wesl`). An extension, not a material of our own, so the lighting
/// stays Bevy's.
pub(crate) type PlantMaterial = bevy::pbr::ExtendedMaterial<StandardMaterial, PlantSway>;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub(crate) struct PlantSway {
    #[uniform(100)]
    pub(crate) u: SwayUniform,
}

/// `plant_sway.wesl`'s uniform.
#[derive(Clone, Copy, Debug, Default, Reflect, bevy::render::render_resource::ShaderType)]
pub(crate) struct SwayUniform {
    /// xyz: downwind (world, tangent); w: tip bend as a share of the blade's height (`tip_share`; 0: off).
    wind: Vec4,
    /// xyz: up at the eye (world).
    up: Vec4,
    /// xyz: the field's ground axes at the anchor (world); w: the anchor's field coordinate less the drift (m, wrapped).
    axis_u: Vec4,
    axis_v: Vec4,
    /// The gust waves (rad/m on the field axes): two in k01, the third in k2.xy; k2.z the clock (s), k2.w the radius (m).
    k01: Vec4,
    k2: Vec4,
    /// Lean, gust and flutter shares of the bend; w: how far off its place a plant reads the gusts (m).
    mixes: Vec4,
}

impl bevy::pbr::MaterialExtension for PlantSway {
    fn vertex_shader() -> bevy::shader::ShaderRef {
        bevy::shader::ShaderRef::Handle(PLANT_SWAY_SHADER)
    }
}

pub(crate) fn register_sway_shader(mut shaders: ResMut<Assets<bevy::shader::Shader>>) {
    let _ = shaders.insert(&PLANT_SWAY_SHADER, bevy::shader::Shader::from_wesl(include_str!("../../assets/shaders/plant_sway.wesl"), "shaders/plant_sway.wesl"));
}

/// The wind as drawn: lagged behind the sim's, and the gusts' drift along the field axes.
#[derive(Default)]
struct Wind {
    /// World, m/s.
    v: DVec3,
    drift: [f64; 2],
    clock: f64,
    /// Field axes and the anchor's field coordinates, from the last build.
    axes: [DVec3; 2],
    at: [f64; 2],
}

/// Woody stand scatter spacings (ranges and LOD0 cutoffs live in `roles.toml` `[plants]`).
const SHRUB_SPACING_M: f64 = 5.5;
const CANOPY_SPACING_M: f64 = 10.5;
const WOODY_CLUMP_M: f64 = 28.0;
/// Hash salts for woody stand draws.
const S_WOODY_X: i64 = 31;
const S_WOODY_Y: i64 = 32;
const S_WOODY_KEEP: i64 = 33;
const S_WOODY_FADE: i64 = 34;
const S_WOODY_VAR: i64 = 35;
const S_WOODY_SCALE: i64 = 36;
const S_WOODY_YAW: i64 = 37;
const S_WOODY_LEAN: i64 = 38;
const S_WOODY_LEAN_DIR: i64 = 39;
const S_WOODY_TINT: i64 = 40;
const S_WOODY_HUE: i64 = 41;
const S_WOODY_PHASE: i64 = 42;

/// A figure mesh pair (LOD0 close-up, LOD1 distant silhouette).
struct LodPair {
    lod0: FigureMesh,
    lod1: FigureMesh,
}

/// Number of generated variants per order (plan D4).
const ORDER_VARIANTS: u32 = 4;
/// Bounded LRU cap on cached order-specific `LodPair` meshes.
const MAX_CACHED_ORDER_MESHES: usize = 256;

type OrderMeshKey = (u32, PlantForm, u32);

fn form_slot(form: PlantForm) -> usize {
    match form {
        PlantForm::Canopy => 0,
        PlantForm::Shrub => 1,
        PlantForm::Herb => 2,
        PlantForm::Carpet => 3,
    }
}

/// Bounded LRU cache of generated `LodPair` meshes keyed by
/// `(order_id, form, variant_seed)`.
struct OrderMeshCache {
    figures: [Option<sim_detail::tables::FigureRow>; 4],
    entries: HashMap<OrderMeshKey, (u64, Arc<LodPair>)>,
    tick: u64,
    max_entries: usize,
}

impl OrderMeshCache {
    fn new(figures: [Option<sim_detail::tables::FigureRow>; 4], max_entries: usize) -> Self {
        Self { figures, entries: HashMap::new(), tick: 0, max_entries: max_entries.max(1) }
    }

    fn get_or_build(&mut self, order: &PlantOrderSummary, variant_seed: u32) -> Option<Arc<LodPair>> {
        let seed = variant_seed % ORDER_VARIANTS;
        let key = (order.order_id, order.form, seed);
        self.tick = self.tick.wrapping_add(1);
        let now = self.tick;
        if let Some((last_used, pair)) = self.entries.get_mut(&key) {
            *last_used = now;
            return Some(Arc::clone(pair));
        }
        let fig = self.figures[form_slot(order.form)].as_ref()?;
        let inputs = order.inputs();
        let mesh_seed = order.order_id.wrapping_mul(0x9E37_79B9) ^ seed;
        let pair = Arc::new(LodPair {
            lod0: sim_detail::figure_mesh::build_lod(fig, &inputs, mesh_seed, 0),
            lod1: sim_detail::figure_mesh::build_lod(fig, &inputs, mesh_seed, 1),
        });
        if self.entries.len() >= self.max_entries
            && let Some(evict_key) = self.entries.iter().min_by_key(|(_, (t, _))| *t).map(|(&k, _)| k)
        {
            self.entries.remove(&evict_key);
        }
        self.entries.insert(key, (now, Arc::clone(&pair)));
        Some(pair)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Pick one order matching `filter` proportionally to its `share` using `draw` in [0, 1).
fn pick_order<'a>(
    orders: &'a [PlantOrderSummary],
    draw: f64,
    filter: impl Fn(PlantForm) -> bool,
) -> Option<&'a PlantOrderSummary> {
    let total: f64 = orders.iter().filter(|o| filter(o.form)).map(|o| o.share.max(0.0) as f64).sum();
    if total <= 0.0 {
        return None;
    }
    let target = draw.clamp(0.0, 1.0 - f64::EPSILON) * total;
    let mut acc = 0.0;
    let mut last = None;
    for o in orders.iter().filter(|o| filter(o.form)) {
        acc += o.share.max(0.0) as f64;
        last = Some(o);
        if target < acc {
            return Some(o);
        }
    }
    last
}

#[derive(Resource)]
pub(crate) struct Plants {
    on: bool,
    cfg: Scatter,
    /// Low-layer fallback preset meshes (`herb` + `carpet`) with cumulative share (0..1].
    variants: Vec<(f64, FigureMesh)>,
    /// Multi-stem shrub fallback presets (LOD0/LOD1 pairs), visible to `cfg.shrub_range_m`.
    shrubs: Vec<LodPair>,
    /// Tall canopy stalk / tree fallback presets (LOD0/LOD1 pairs), visible to `cfg.canopy_range_m`.
    canopy: Vec<LodPair>,
    /// Latest per-region land producer order summaries from the sim thread.
    orders: Arc<PlantOrders>,
    /// Bounded LRU cache of lineage/order-driven `LodPair` meshes.
    order_cache: OrderMeshCache,
    /// Where the current mesh was built (eye ground point, planet radii), the
    /// eye's height then (m), and the anchor.
    built_at: Option<DVec3>,
    built_h: f64,
    anchor: DVec3,
    /// Plants and triangles in the current mesh, and the last build's CPU time (ms).
    pub(crate) count: usize,
    pub(crate) tris: usize,
    pub(crate) build_ms: f32,
    /// A rebuild in progress, spread over frames (`BUILD_SLICE_MS` each).
    job: Option<Job>,
    material: Handle<PlantMaterial>,
    wind: Wind,
}

impl Plants {
    pub(crate) fn set_orders(&mut self, orders: Arc<PlantOrders>) {
        if Arc::ptr_eq(&self.orders, &orders) {
            return;
        }
        if self.orders.regions.is_empty() && !orders.regions.is_empty() {
            // Trigger one rebuild as soon as real order summaries first arrive.
            self.built_at = None;
        }
        self.orders = orders;
    }
}

/// Tufts of each variant, their blades drawn differently, so neighbours are not copies.
const VARIANT_SEEDS: u32 = 6;
/// CPU time a rebuild may take per frame (ms); the old mesh stays until it ends.
const BUILD_SLICE_MS: f32 = 3.0;
/// Ground height and cell cached on this lattice (m) for the fine levels,
/// whose plants share corners; plants read the height bilinearly.
const CACHE_M: f64 = 1.0;

/// The `[plants]` scatter knobs.
#[derive(Clone, Copy)]
struct Scatter {
    spacing_m: f64,
    full_m: f64,
    range_m: f64,
    fade_share: f64,
    shrub_range_m: f64,
    shrub_lod0_m: f64,
    canopy_range_m: f64,
    canopy_lod0_m: f64,
    clump_m: f64,
    clump_gap: f64,
    scale_spread: f64,
    lean_tan: f64,
    tint_spread: f64,
    hue_spread: f64,
    tip_pale: f32,
    dead_share: f64,
    straw_lift: f32,
    patch_m: f64,
    patch_dry: f64,
    max: usize,
    sway_on: bool,
    sway_max: f64,
    sway_half_m_s: f64,
    gust_scatter_m: f64,
    wind_m_s: f64,
    wind_lag_s: f64,
    gust_m: f64,
    sway_mix: [f32; 3],
    /// `relief.toml`'s `plant_mute`, `plant_mute_wet`, and the colour muted toward (`shader_defs::plant_litter`).
    mute: f32,
    mute_wet: f32,
    /// `relief.toml`'s `plant_mesh_mute`: the share of that muting the drawn plants take.
    mesh_mute: f32,
    /// `roles.toml`'s `[plants] lineage_tint`: blend from cover colour (0) to order rgb (1).
    lineage_tint: f32,
    litter: [f32; 3],
}

#[derive(Component)]
pub(crate) struct PlantMesh(Handle<Mesh>);

pub(crate) fn spawn_plants(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<PlantMaterial>>) {
    let roles = sim_detail::tables::RolesTable::load().expect("roles.toml");
    let cfg = &roles.plants;
    let find_fig = |id: &str| roles.figures.iter().find(|f| f.id == id || f.id.rsplit(':').next() == Some(id));
    let fig = find_fig(&cfg.tuft_figure).expect("[plants] tuft_figure (checked at load)");
    let total: f64 = cfg.variants.iter().map(|v| v.share).sum();
    let mut acc = 0.0;
    let carpet_share = if find_fig("carpet").is_some() { 0.14 } else { 0.0 };
    let herb_scale = 1.0 - carpet_share;
    let mut variants: Vec<(f64, FigureMesh)> = cfg
        .variants
        .iter()
        .flat_map(|v| (0..VARIANT_SEEDS).map(move |seed| (v, seed)))
        .map(|(v, seed)| {
            let mut inputs: BTreeMap<String, f64> = v.inputs.clone();
            inputs.entry("u".into()).or_insert(0.5);
            acc += herb_scale * (v.share / total / VARIANT_SEEDS as f64);
            (acc, sim_detail::figure_mesh::build_lod(fig, &inputs, seed, 0))
        })
        .collect();
    if let Some(carpet_fig) = find_fig("carpet") {
        let carpet_presets = [
            (0.14, 0.7, 0.5),
            (0.22, 0.9, 0.7),
        ];
        let step = carpet_share / (carpet_presets.len() * 2) as f64;
        for (idx, (h, clump_v, rough)) in carpet_presets.iter().enumerate() {
            for seed in 0..2u32 {
                let inputs: BTreeMap<String, f64> = [
                    ("height_m".into(), *h),
                    ("clumping".into(), *clump_v),
                    ("rough".into(), *rough),
                    ("u".into(), 0.5),
                ]
                .into();
                acc += step;
                variants.push((acc, sim_detail::figure_mesh::build_lod(carpet_fig, &inputs, seed + idx as u32 * 7, 0)));
            }
        }
    }
    let build_pair = |f: &sim_detail::tables::FigureRow, inputs: &BTreeMap<String, f64>, seed: u32| LodPair {
        lod0: sim_detail::figure_mesh::build_lod(f, inputs, seed, 0),
        lod1: sim_detail::figure_mesh::build_lod(f, inputs, seed, 1),
    };
    let shrubs: Vec<LodPair> = find_fig("shrub")
        .map(|shrub_fig| {
            let presets = [
                (1.2, 0.5, 0.5, 0.35),
                (1.8, 0.8, 0.35, 0.40),
                (2.6, 0.7, 0.7, 0.32),
            ];
            presets
                .iter()
                .enumerate()
                .flat_map(|(i, &(h, open, crown, cs))| {
                    (0..2u32).map(move |s| {
                        let inputs: BTreeMap<String, f64> = [
                            ("height_m".into(), h),
                            ("openness".into(), open),
                            ("crown".into(), crown),
                            ("crown_size".into(), cs),
                            ("rough".into(), 0.45),
                            ("twist".into(), 0.3),
                            ("u".into(), 0.5),
                        ]
                        .into();
                        build_pair(shrub_fig, &inputs, s + i as u32 * 11)
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let canopy: Vec<LodPair> = find_fig("canopy")
        .map(|canopy_fig| {
            let presets = [
                // Conifer/spire, broad rounded dome, spreading umbrella.
                (11.0, 0.15, 0.25, 0.22),
                (14.0, 0.15, 0.50, 0.25),
                (9.0, 0.50, 0.65, 0.36),
                (15.0, 0.50, 0.80, 0.38),
                (10.0, 0.85, 0.75, 0.42),
                (13.0, 0.85, 0.55, 0.40),
            ];
            presets
                .iter()
                .enumerate()
                .map(|(i, &(h, shape, open, cs))| {
                    let inputs: BTreeMap<String, f64> = [
                        ("height_m".into(), h),
                        ("crown".into(), shape),
                        ("crown_size".into(), cs),
                        ("openness".into(), open),
                        ("rough".into(), 0.45),
                        ("twist".into(), 0.25),
                        ("u".into(), 0.5),
                    ]
                    .into();
                    build_pair(canopy_fig, &inputs, i as u32 * 13 + 1)
                })
                .collect()
        })
        .unwrap_or_default();
    let tris: Vec<usize> = variants.iter().map(|v| v.1.triangles()).collect();
    eprintln!(
        "plants: figure {:?}, low variants {:?} tris, {} shrub pairs, {} canopy pairs, on = {}",
        fig.id, tris, shrubs.len(), canopy.len(), cfg.on
    );
    let placeholder = roles_tuft_mesh_placeholder(&variants[0].1);
    let relief = crate::input::camera::relief_config();
    // Matte: no specular (owner, 2026-12-20; plan §5).
    let material = materials.add(PlantMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 1.0, reflectance: 0.0, double_sided: false, cull_mode: None, ..default() },
        extension: PlantSway::default(),
    });
    let order_figures = [
        find_fig("canopy").cloned(),
        find_fig("shrub").cloned(),
        find_fig("herb").cloned(),
        find_fig("carpet").cloned(),
    ];
    commands.insert_resource(Plants {
        material: material.clone(),
        wind: Wind::default(),
        on: cfg.on,
        cfg: Scatter {
            spacing_m: cfg.spacing_m,
            full_m: cfg.full_m,
            range_m: cfg.range_m,
            fade_share: cfg.fade_share.clamp(0.0, 1.0),
            shrub_range_m: cfg.shrub_range_m,
            shrub_lod0_m: cfg.shrub_lod0_m,
            canopy_range_m: cfg.canopy_range_m,
            canopy_lod0_m: cfg.canopy_lod0_m,
            clump_m: cfg.clump_m,
            clump_gap: cfg.clump_gap.clamp(0.0, 1.0),
            scale_spread: cfg.scale_spread,
            lean_tan: cfg.lean_max_deg.to_radians().tan(),
            tint_spread: cfg.tint_spread,
            hue_spread: cfg.hue_spread,
            tip_pale: cfg.tip_pale as f32,
            dead_share: cfg.dead_share,
            straw_lift: cfg.straw_lift as f32,
            patch_m: cfg.patch_m,
            patch_dry: cfg.patch_dry,
            sway_on: cfg.sway_on,
            sway_max: cfg.sway_max,
            sway_half_m_s: cfg.sway_half_m_s,
            gust_scatter_m: cfg.gust_scatter_m,
            wind_m_s: cfg.wind_m_s,
            wind_lag_s: cfg.wind_lag_s,
            gust_m: cfg.gust_m,
            sway_mix: [cfg.sway_lean as f32, cfg.sway_gust as f32, cfg.sway_flutter as f32],
            max: cfg.max_instances as usize,
            mute: relief.plant_mute,
            mute_wet: relief.plant_mute_wet,
            mesh_mute: relief.plant_mesh_mute,
            lineage_tint: cfg.lineage_tint.clamp(0.0, 1.0) as f32,
            litter: crate::render::shader_defs::plant_litter(),
        },
        variants,
        shrubs,
        canopy,
        orders: Arc::new(PlantOrders::default()),
        order_cache: OrderMeshCache::new(order_figures, MAX_CACHED_ORDER_MESHES),
        built_at: None,
        built_h: 0.0,
        anchor: DVec3::ZERO,
        count: 0,
        tris: 0,
        build_ms: 0.0,
        job: None,
    });
    // Starts as one tuft (hidden), never empty: Bevy warns every frame about
    // a mesh without vertices. A build that finds no plants keeps the old one hidden.
    let mesh = meshes.add(placeholder);
    commands.spawn((PlantMesh(mesh.clone()), Mesh3d(mesh), MeshMaterial3d(material), Transform::default(), Visibility::Hidden, bevy::camera::visibility::NoFrustumCulling));
}

fn roles_tuft_mesh_placeholder(t: &FigureMesh) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, t.positions.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, t.normals.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0f32, 0.0, 0.0, 1.0]; t.positions.len()])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32, 0.0]; t.positions.len()])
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
    h ^= h >> 29;
    (h >> 32) as u32
}

/// A site's draw `salt`, uniform in [0, 1).
fn rnd(i: i64, j: i64, salt: i64) -> f64 {
    hash(i ^ salt.wrapping_mul(0x5851_F42D_4C95_7F2D), j) as f64 / 4_294_967_296.0
}

/// Smooth value noise in [0, 1] on a lattice of `cell` metres.
fn value_noise(x: f64, y: f64, cell: f64, salt: i64) -> f64 {
    let (fx, fy) = (x / cell, y / cell);
    let (ix, iy) = (fx.floor() as i64, fy.floor() as i64);
    let (tx, ty) = (fx - ix as f64, fy - iy as f64);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let v = |a: i64, b: i64| rnd(a, b, salt);
    let top = v(ix, iy) + (v(ix + 1, iy) - v(ix, iy)) * sx;
    let bot = v(ix, iy + 1) + (v(ix + 1, iy + 1) - v(ix, iy + 1)) * sx;
    top + (bot - top) * sy
}

/// Clump field: 1 in a clump, 0 in a gap; two scales, `cell` and a third of it.
fn clump(x: f64, y: f64, cell: f64) -> f64 {
    let n = 0.65 * value_noise(x, y, cell, 101) + 0.35 * value_noise(x, y, cell / 3.0, 102);
    smoothstep(0.38, 0.62, n as f32) as f64
}

/// A lattice site's level: how many times both indices halve (capped), so
/// level-l sites and up form a lattice 2^l times coarser.
fn level(i: i64, j: i64, lmax: u32) -> u32 {
    i.trailing_zeros().min(j.trailing_zeros()).min(lmax)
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
    let range_r = plants.cfg.range_m.max(plants.cfg.shrub_range_m).max(plants.cfg.canopy_range_m) / r_m;
    let shown = plants.on && !BENCH_OFF.load(Ordering::Relaxed) && map.t <= 0.0 && orbit.altitude < 3.0 * range_r && !globe.shown_cells.is_empty();
    if !shown {
        if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
            plants.built_at = None;
            plants.count = 0;
            plants.job = None;
        }
        return;
    }
    let up = floating_origin.cam_pos.normalize_or(DVec3::Y);
    let finest_vs = finest_spacing(&globe);
    let ground_r = 1.0 + globe.shown_exaggeration as f64 / r_m * globe.surface_height_m_at_f64(up, finest_vs) as f64;
    let eye_h = ((floating_origin.cam_pos.length() - ground_r) * r_m).max(0.0);
    let near = plants.cfg.full_m.max(eye_h);
    let need = plants.built_at.is_none_or(|b| (b - up).length() * r_m > 0.5 * near || (eye_h - plants.built_h).abs() > 0.25 * near);
    if need && plants.job.is_none() {
        plants.job = Some(Job::new(&plants.cfg, &globe, up, eye_h, Arc::clone(&plants.orders)));
    }
    if let Some(mut job) = plants.job.take() {
        let t0 = std::time::Instant::now();
        let plants_ref = &mut *plants;
        let done = job.run(
            &plants_ref.cfg,
            &plants_ref.variants,
            &plants_ref.shrubs,
            &plants_ref.canopy,
            &mut plants_ref.order_cache,
            globe.as_ref(),
            t0,
        );
        job.ms += t0.elapsed().as_secs_f32() * 1e3;
        job.frames += 1;
        if done {
            plants.anchor = job.anchor;
            let up = job.anchor.normalize();
            let tangent = |a: DVec3| (a - up * a.dot(up)).normalize_or(DVec3::X);
            plants.wind.axes = [tangent(job.face_u), tangent(job.face_v)];
            plants.wind.at = [job.ex, job.ey];
            plants.count = job.count;
            plants.tris = job.idx.len() / 3;
            plants.build_ms = job.ms;
            plants.built_at = Some(job.eye_up);
            plants.built_h = job.eye_h;
            eprintln!(
                "plants: {} plants, {} triangles, eye {:.1} m up, built in {:.2} ms over {} frames",
                job.count, plants.tris, job.eye_h, job.ms, job.frames
            );
            if job.count > 0
                && let Some(mut mesh) = meshes.get_mut(&pm.0)
            {
                mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, std::mem::take(&mut job.pos));
                mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, std::mem::take(&mut job.nor));
                mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, std::mem::take(&mut job.col));
                mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, std::mem::take(&mut job.uv));
                mesh.insert_indices(Indices::U32(std::mem::take(&mut job.idx)));
            }
        } else {
            plants.job = Some(job);
        }
    }
    tf.translation = (plants.anchor - floating_origin.origin).as_vec3();
    let want = if plants.count > 0 { Visibility::Inherited } else { Visibility::Hidden };
    if *vis != want {
        *vis = want;
    }
}

fn finest_spacing(globe: &Globe) -> f32 {
    let finest = crate::render::tiles::max_level_for_radius(globe.radius_m);
    std::f32::consts::FRAC_PI_2 / ((1u64 << finest) as f32 * crate::render::tiles::TILE_QUADS as f32)
}

/// A rebuild: the scatter walked level by level, row by row, resumable.
struct Job {
    eye_up: DVec3,
    eye_h: f64,
    /// The lattice's cube face: its normal and two axes (planet-fixed).
    face_n: DVec3,
    face_u: DVec3,
    face_v: DVec3,
    /// The eye in metres on the face's equal-angle lattice.
    ex: f64,
    ey: f64,
    anchor: DVec3,
    lmax: u32,
    /// Cursor: level, and the next row in it (None: the level not started).
    l: u32,
    row: Option<i64>,
    cache: std::collections::HashMap<(i64, i64), (f64, usize)>,
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    /// Flex (m) and phase per vertex, for the sway.
    uv: Vec<[f32; 2]>,
    idx: Vec<u32>,
    count: usize,
    ms: f32,
    frames: u32,
    orders: Arc<PlantOrders>,
}

impl Job {
    fn new(c: &Scatter, globe: &Globe, eye_up: DVec3, eye_h: f64, orders: Arc<PlantOrders>) -> Self {
        let r_m = globe.radius_m as f64;
        // The lattice: equal-angle coordinates on the cube face the eye is over, fixed to the planet, so a
        // spot keeps its plants however the eye comes and goes.
        let k = (0..3).max_by(|&a, &b| eye_up[a].abs().total_cmp(&eye_up[b].abs())).unwrap_or(1);
        let axes = [DVec3::X, DVec3::Y, DVec3::Z];
        let (face_n, face_u, face_v) = (axes[k] * eye_up[k].signum(), axes[(k + 1) % 3], axes[(k + 2) % 3]);
        let dn = eye_up.dot(face_n);
        let exag = globe.shown_exaggeration as f64 / r_m;
        // The mesh's origin, for precision only: the ground below the eye.
        let anchor = eye_up * (1.0 + exag * globe.surface_height_m_at_f64(eye_up, finest_spacing(globe)) as f64);
        Job {
            eye_up,
            eye_h,
            face_n,
            face_u,
            face_v,
            ex: (eye_up.dot(face_u) / dn).atan() * r_m,
            ey: (eye_up.dot(face_v) / dn).atan() * r_m,
            anchor,
            lmax: (c.range_m / c.full_m).log2().ceil().max(0.0) as u32,
            l: 0,
            row: None,
            cache: Default::default(),
            pos: Vec::new(),
            nor: Vec::new(),
            col: Vec::new(),
            uv: Vec::new(),
            idx: Vec::new(),
            count: 0,
            ms: 0.0,
            frames: 0,
            orders,
        }
    }

    /// A lattice point (metres on the face) as a direction.
    fn dir(&self, r_m: f64, x: f64, y: f64) -> DVec3 {
        (self.face_n + self.face_u * (x / r_m).tan() + self.face_v * (y / r_m).tan()).normalize()
    }

    /// The ground at a point of the lattice (metres): its direction,
    /// its radius (radii, exaggerated as drawn) and its cell.
    fn ground(&self, globe: &Globe, x: f64, y: f64) -> (DVec3, f64, usize) {
        let r_m = globe.radius_m as f64;
        let up = self.dir(r_m, x, y);
        let h = globe.surface_height_m_at_f64(up, finest_spacing(globe)) as f64;
        let cell = globe.gpu_topology.nearest_fast(crate::util::math::to_sim(up.as_vec3())) as usize;
        (up, 1.0 + globe.shown_exaggeration as f64 / r_m * h, cell)
    }

    /// Height and cell through the corner cache: bilinear height, the nearest corner's cell.
    fn ground_cached(&mut self, globe: &Globe, x: f64, y: f64) -> (DVec3, f64, usize) {
        let r_m = globe.radius_m as f64;
        let up = self.dir(r_m, x, y);
        let (fx, fy) = (x / CACHE_M, y / CACHE_M);
        let (kx, ky) = (fx.floor() as i64, fy.floor() as i64);
        let (tx, ty) = (fx - kx as f64, fy - ky as f64);
        let mut corner = |a: i64, b: i64| {
            if let Some(v) = self.cache.get(&(a, b)) {
                return *v;
            }
            let (_, r, cell) = self.ground(globe, a as f64 * CACHE_M, b as f64 * CACHE_M);
            self.cache.insert((a, b), (r, cell));
            (r, cell)
        };
        let (c00, c10, c01, c11) = (corner(kx, ky), corner(kx + 1, ky), corner(kx, ky + 1), corner(kx + 1, ky + 1));
        let r = (c00.0 * (1.0 - tx) + c10.0 * tx) * (1.0 - ty) + (c01.0 * (1.0 - tx) + c11.0 * tx) * ty;
        let cell = [[c00.1, c10.1], [c01.1, c11.1]][(ty >= 0.5) as usize][(tx >= 0.5) as usize];
        (up, r, cell)
    }

    /// Walks rows until the slice is spent; true when the scatter is done.
    fn run(
        &mut self,
        c: &Scatter,
        variants: &[(f64, FigureMesh)],
        shrubs: &[LodPair],
        canopy: &[LodPair],
        order_cache: &mut OrderMeshCache,
        globe: &Globe,
        t0: std::time::Instant,
    ) -> bool {
        let r_m = globe.radius_m as f64;
        let nb = globe.blend.n_cells as usize;
        let cw = crate::sim_bridge::cell_record::CELL_WORDS;
        // The keyframe slot weighted most this frame.
        let slot = (0..4).max_by(|&a, &b| globe.blend.weights[a].total_cmp(&globe.blend.weights[b])).unwrap_or(0);
        let slot_base = globe.blend.slots[slot] as usize * nb;
        let h2 = self.eye_h * self.eye_h;
        let s = c.spacing_m;
        while self.l <= self.lmax {
            let l = self.l;
            let step = 1i64 << l;
            // Level-l sites reach full_m · 2^(l + rank) < full_m · 2^(l+1); the top level reaches the range.
            let reach = if l == self.lmax { c.range_m } else { (c.full_m * (2u64 << l) as f64).min(c.range_m) };
            let rh = (reach * reach - h2).max(0.0).sqrt();
            let st = s * step as f64;
            let (a0, a1) = (((self.ex - rh) / st).floor() as i64 - 1, ((self.ex + rh) / st).ceil() as i64 + 1);
            let (b0, b1) = (((self.ey - rh) / st).floor() as i64 - 1, ((self.ey + rh) / st).ceil() as i64 + 1);
            let mut a = self.row.unwrap_or(a0);
            while rh > 0.0 && a <= a1 {
                if t0.elapsed().as_secs_f32() * 1e3 > BUILD_SLICE_MS {
                    self.row = Some(a);
                    return false;
                }
                for b in b0..=b1 {
                    let (i, j) = (a * step, b * step);
                    if level(i, j, self.lmax) != l {
                        continue;
                    }
                    // Jittered over the whole level-l cell (st), not one fine cell: jittered by s only, the
                    // coarse sites that alone survive past full_m stood in straight rows st apart (owner,
                    // 2026-12-21: "rows in the layout").
                    let (x, y) = ((i as f64 + rnd(i, j, S_JX) * step as f64) * s, (j as f64 + rnd(i, j, S_JY) * step as f64) * s);
                    let d = ((x - self.ex).powi(2) + (y - self.ey).powi(2) + h2).sqrt();
                    if l < self.lmax && d >= c.full_m * (l as f64 + rnd(i, j, S_THIN)).exp2() {
                        continue;
                    }
                    if d >= c.range_m * (1.0 - c.fade_share * rnd(i, j, S_FADE)) {
                        continue;
                    }
                    // Clumps before the ground lookup: a site outside them at full cover is out anyway.
                    let keep = c.clump_gap + (1.0 - c.clump_gap) * clump(x, y, c.clump_m);
                    let rc = rnd(i, j, S_COVER);
                    if rc >= keep {
                        continue;
                    }
                    if self.count >= c.max {
                        self.l = self.lmax + 1;
                        return true;
                    }
                    let (up, ground_r, cell_i) = if st < 0.5 * CACHE_M { self.ground_cached(globe, x, y) } else { self.ground(globe, x, y) };
                    let base = (slot_base + cell_i) * cw;
                    let Some(words) = globe.shown_cells.get(base..base + cw) else { continue };
                    let cover = get(words, CellField::life, 0) as f64;
                    if cover <= 0.0 || rc >= cover * keep {
                        continue;
                    }
                    let forest = get(words, CellField::life, 1).clamp(0.0, 1.0) as f32;
                    let wet = smoothstep(0.15, 0.65, get(words, CellField::ground_c, 2) as f32);
                    let ground = globe.terrain_colors.get(cell_i).copied().unwrap_or([0.3, 0.3, 0.2]);
                    let bright = 1.0 + c.tint_spread * (2.0 * rnd(i, j, S_TINT) - 1.0);
                    let hue = c.hue_spread * (2.0 * rnd(i, j, S_HUE) - 1.0);
                    // By place: patches greener or drier, a ground-fixed field, drier where the cell's soil is dry
                    // (`ground_c` lane 2, the wetness the cover tint already reads).
                    let place = 2.0 * (0.65 * value_noise(x, y, c.patch_m, S_PATCH) + 0.35 * value_noise(x, y, 0.37 * c.patch_m, S_PATCH + 1)) - 1.0;
                    let dry = (c.patch_dry * ((1.0 - wet as f64) * 0.6 + 0.6 * place).clamp(0.0, 1.0)) as f32;
                    let green = (c.patch_dry * 0.5 * (-place).clamp(0.0, 1.0) * (0.5 + wet as f64)) as f32;
                    let cover_col: [f32; 3] = std::array::from_fn(|k| {
                        let herbs = HERBS_DRY[k] + (HERBS_WET[k] - HERBS_DRY[k]) * wet;
                        ground[k] * (herbs + (FOREST[k] - herbs) * forest)
                    });
                    let rv = rnd(i, j, S_VARIANT);
                    let picked_order = pick_order(self.orders.for_cell(cell_i), rv, PlantForm::is_low);
                    let cached_pair = picked_order.and_then(|o| {
                        let vseed = hash(i ^ 0x517C_C1B7, j) % ORDER_VARIANTS;
                        order_cache.get_or_build(o, vseed)
                    });
                    let fig: &FigureMesh = match &cached_pair {
                        Some(pair) => &pair.lod0,
                        None => &variants.iter().find(|v| rv < v.0).unwrap_or(variants.last().expect("a variant")).1,
                    };
                    let (order_cover, order_bark, order_accent) = match picked_order {
                        Some(o) => (
                            blend_lineage_colour(cover_col, o.rgb, c.lineage_tint),
                            darken_if_bright(o.rgb2),
                            accent_colour(o.rgb, o.rgb2),
                        ),
                        None => (cover_col, [0.28, 0.22, 0.16], accent_colour(cover_col, [0.28, 0.22, 0.16])),
                    };
                    // Muted as the ground's cover is at full cover (globe.wgsl, `plant_mute`), by the plants' share of it.
                    let cover_col = muted(order_cover, c.litter, c.mesh_mute * c.mute * (1.0 + (c.mute_wet - 1.0) * wet.max(forest)));
                    let bark_col = muted(blend_lineage_colour([0.28, 0.22, 0.16], order_bark, c.lineage_tint), c.litter, 0.35 * c.mesh_mute * c.mute);
                    let accent_col = muted(order_accent, c.litter, 0.25 * c.mesh_mute * c.mute);
                    // Straw: the same colour's grey toward the litter tone, paler (dead leaf).
                    let straw = muted(cover_col, c.litter, 1.0).map(|v| v * c.straw_lift);
                    let live: [f32; 3] = std::array::from_fn(|k| {
                        // Brightness ±, a yellow / blue-green shift (red against blue), greener or drier by place.
                        let shift = [1.0 + hue, 1.0, 1.0 - hue][k];
                        let lush = [1.0 - 0.10 * green, 1.0 + 0.08 * green, 1.0 - 0.08 * green][k];
                        let v = cover_col[k] * (bright * shift) as f32 * lush;
                        v + (straw[k] - v) * dry
                    });
                    // Within the tuft: a share of blades yellowed or dead, more on dry ground.
                    let dead = c.dead_share * 2.0 * rnd(i, j, S_DEAD) * (0.5 + dry as f64 / c.patch_dry.max(1e-6));
                    let blade_colour = |b: u32| -> [f32; 3] {
                        let rb = rnd(i ^ (b as i64 + 1).wrapping_mul(0x2545_F491_4F6C_DD1D), j, S_BLADE);
                        let to_straw = if rb < dead { 1.0 } else if rb < 1.5 * dead { 0.5 } else { 0.0 };
                        let tone = 1.0 + 0.16 * (rnd(j, i ^ b as i64, S_BLADE) as f32 - 0.5);
                        std::array::from_fn(|k| (live[k] + (straw[k] - live[k]) * to_straw) * tone)
                    };
                    let mut last = (u32::MAX, [0.0f32; 3]);
                    let sc = 1.0 + c.scale_spread * (2.0 * rnd(i, j, S_SCALE) - 1.0);
                    let p = up * ground_r - self.anchor;
                    let (e, nn) = tangent_frame(up);
                    let (sy, cy) = (rnd(i, j, S_YAW) * std::f64::consts::TAU).sin_cos();
                    let (ax, az) = (e * cy + nn * sy, nn * cy - e * sy);
                    // Lean: a shear toward a fixed direction, up to lean_max_deg.
                    let (sl, cl) = (rnd(i, j, S_LEAN_DIR) * std::f64::consts::TAU).sin_cos();
                    let lean = (e * cl + nn * sl) * (c.lean_tan * rnd(i, j, S_LEAN));
                    let v0 = self.pos.len() as u32;
                    let phase = rnd(i, j, S_PHASE) as f32;
                    for (n, (q, m)) in fig.positions.iter().zip(&fig.normals).enumerate() {
                        let (qx, qy, qz) = (q[0] as f64 * sc, q[1] as f64 * sc, q[2] as f64 * sc);
                        // Metres to radii; the base 2 cm into the ground (plan §4).
                        let local = ax * qx + up * (qy - 0.02) + az * qz + lean * qy;
                        self.pos.push((p + local / r_m).as_vec3().to_array());
                        self.nor.push((ax * m[0] as f64 + up * m[1] as f64 + az * m[2] as f64).as_vec3().to_array());
                        let role = fig.role.get(n).copied().unwrap_or(0);
                        let ao = fig.ao.get(n).copied().unwrap_or(1.0).clamp(0.45, 1.0);
                        let (b, f) = (fig.blade.get(n).copied().unwrap_or(0), fig.along.get(n).copied().unwrap_or(0.5));
                        if last.0 != b {
                            last = (b, blade_colour(b));
                        }
                        let col: [f32; 3] = match role {
                            COLOUR_SECONDARY => bark_col.map(|v| v * ao),
                            COLOUR_ACCENT => accent_col.map(|v| v * ao),
                            COLOUR_DARK => last.1.map(|v| v * 0.65 * ao),
                            _ => {
                                // Baked AO darkens bases; keep subtle tip drying toward straw.
                                let tip = c.tip_pale * f * f * f;
                                std::array::from_fn(|k| {
                                    let v = last.1[k] * ao;
                                    v + (straw[k] - v) * tip
                                })
                            }
                        };
                        self.col.push([col[0], col[1], col[2], 1.0]);
                        self.uv.push([fig.flex.get(n).copied().unwrap_or(0.0) * sc as f32, phase]);
                    }
                    self.idx.extend(fig.indices.iter().map(|k| k + v0));
                    self.count += 1;
                }
                a += 1;
            }
            self.l += 1;
            self.row = None;
        }
        // Woody stand pass: shrubs (to shrub_range_m) and canopy stalks (to canopy_range_m).
        self.scatter_woody(c, shrubs, PlantForm::Shrub, order_cache, SHRUB_SPACING_M, c.shrub_range_m, c.shrub_lod0_m, 0.02, 0.30, 0.04, 17, globe);
        self.scatter_woody(c, canopy, PlantForm::Canopy, order_cache, CANOPY_SPACING_M, c.canopy_range_m, c.canopy_lod0_m, 0.08, 1.0, 0.08, 29, globe);
        true
    }

    /// Ground-fixed scatter for shrubs and tall canopy stalks (trees).
    #[allow(clippy::too_many_arguments)]
    fn scatter_woody(
        &mut self,
        c: &Scatter,
        pairs: &[LodPair],
        target_form: PlantForm,
        order_cache: &mut OrderMeshCache,
        spacing: f64,
        range_m: f64,
        lod0_m: f64,
        min_forest: f32,
        min_cover_fallback: f32,
        sink_m: f64,
        layer_salt: i64,
        globe: &Globe,
    ) {
        if pairs.is_empty() {
            return;
        }
        let h2 = self.eye_h * self.eye_h;
        let rh = (range_m * range_m - h2).max(0.0).sqrt();
        if rh <= 0.0 {
            return;
        }
        let r_m = globe.radius_m as f64;
        let nb = globe.blend.n_cells as usize;
        let cw = crate::sim_bridge::cell_record::CELL_WORDS;
        let slot = (0..4).max_by(|&a, &b| globe.blend.weights[a].total_cmp(&globe.blend.weights[b])).unwrap_or(0);
        let slot_base = globe.blend.slots[slot] as usize * nb;
        let (a0, a1) = (((self.ex - rh) / spacing).floor() as i64 - 1, ((self.ex + rh) / spacing).ceil() as i64 + 1);
        let (b0, b1) = (((self.ey - rh) / spacing).floor() as i64 - 1, ((self.ey + rh) / spacing).ceil() as i64 + 1);
        for a in a0..=a1 {
            for b in b0..=b1 {
                if self.count >= c.max {
                    return;
                }
                let (si, sj) = (a ^ layer_salt.wrapping_mul(0x2545_F491_4F6C_DD1D), b);
                let (x, y) = ((a as f64 + rnd(si, sj, S_WOODY_X)) * spacing, (b as f64 + rnd(si, sj, S_WOODY_Y)) * spacing);
                let d = ((x - self.ex).powi(2) + (y - self.ey).powi(2) + h2).sqrt();
                if d >= range_m * (1.0 - c.fade_share * rnd(si, sj, S_WOODY_FADE)) {
                    continue;
                }
                let keep = 0.20 + 0.80 * clump(x, y, WOODY_CLUMP_M);
                let rc = rnd(si, sj, S_WOODY_KEEP);
                if rc >= keep {
                    continue;
                }
                let (up, ground_r, cell_i) = self.ground(globe, x, y);
                let base = (slot_base + cell_i) * cw;
                let Some(words) = globe.shown_cells.get(base..base + cw) else { continue };
                let cover = get(words, CellField::life, 0) as f32;
                let forest = get(words, CellField::life, 1).clamp(0.0, 1.0) as f32;
                let density = if forest >= min_forest {
                    (forest * 1.15).clamp(0.0, 1.0)
                } else if cover >= min_cover_fallback {
                    ((cover - min_cover_fallback) * 0.8).clamp(0.0, 0.45)
                } else {
                    0.0
                };
                if density <= 0.0 || rc >= density as f64 * keep {
                    continue;
                }
                let wet = smoothstep(0.15, 0.65, get(words, CellField::ground_c, 2) as f32);
                let ground = globe.terrain_colors.get(cell_i).copied().unwrap_or([0.3, 0.3, 0.2]);
                let bright = (1.0 + c.tint_spread * (2.0 * rnd(si, sj, S_WOODY_TINT) - 1.0)) as f32;
                let hue = (c.hue_spread * (2.0 * rnd(si, sj, S_WOODY_HUE) - 1.0)) as f32;
                let cover_col: [f32; 3] = std::array::from_fn(|k| {
                    let herbs = HERBS_DRY[k] + (HERBS_WET[k] - HERBS_DRY[k]) * wet;
                    ground[k] * (herbs + (FOREST[k] - herbs) * forest.max(0.5))
                });
                let rv = rnd(si, sj, S_WOODY_VAR);
                let picked_order = pick_order(self.orders.for_cell(cell_i), rv, |f| f == target_form);
                let cached_pair = picked_order.and_then(|o| {
                    let vseed = hash(si ^ 0x517C_C1B7, sj) % ORDER_VARIANTS;
                    order_cache.get_or_build(o, vseed)
                });
                let pair: &LodPair = match &cached_pair {
                    Some(p) => p.as_ref(),
                    None => {
                        let idx = (rv * pairs.len() as f64) as usize;
                        &pairs[idx.min(pairs.len() - 1)]
                    }
                };
                let (order_foliage, order_bark, order_accent) = match picked_order {
                    Some(o) => (
                        blend_lineage_colour(cover_col, o.rgb, c.lineage_tint),
                        blend_lineage_colour([0.28, 0.22, 0.16], darken_if_bright(o.rgb2), c.lineage_tint),
                        accent_colour(o.rgb, o.rgb2),
                    ),
                    None => (cover_col, [0.28, 0.22, 0.16], accent_colour(cover_col, [0.28, 0.22, 0.16])),
                };
                let foliage_base = muted(order_foliage, c.litter, c.mesh_mute * c.mute * (1.0 + (c.mute_wet - 1.0) * wet.max(forest)));
                let foliage: [f32; 3] = std::array::from_fn(|k| {
                    let shift = [1.0 + hue, 1.0, 1.0 - hue][k];
                    foliage_base[k] * bright * shift
                });
                let bark_muted = muted(order_bark, c.litter, 0.35 * c.mesh_mute * c.mute);
                let bark: [f32; 3] = bark_muted.map(|v| v * (0.85 + 0.30 * bright * 0.5));
                let accent: [f32; 3] = muted(order_accent, c.litter, 0.25 * c.mesh_mute * c.mute);
                let fig = if d < lod0_m { &pair.lod0 } else { &pair.lod1 };
                let sc = 1.0 + c.scale_spread * 1.25 * (2.0 * rnd(si, sj, S_WOODY_SCALE) - 1.0);
                let p = up * ground_r - self.anchor;
                let (e, nn) = tangent_frame(up);
                let (sy, cy) = (rnd(si, sj, S_WOODY_YAW) * std::f64::consts::TAU).sin_cos();
                let (ax, az) = (e * cy + nn * sy, nn * cy - e * sy);
                let (sl, cl) = (rnd(si, sj, S_WOODY_LEAN_DIR) * std::f64::consts::TAU).sin_cos();
                let lean = (e * cl + nn * sl) * (c.lean_tan * 0.6 * rnd(si, sj, S_WOODY_LEAN));
                let v0 = self.pos.len() as u32;
                let phase = rnd(si, sj, S_WOODY_PHASE) as f32;
                for (n, (q, m)) in fig.positions.iter().zip(&fig.normals).enumerate() {
                    let (qx, qy, qz) = (q[0] as f64 * sc, q[1] as f64 * sc, q[2] as f64 * sc);
                    let local = ax * qx + up * (qy - sink_m * sc) + az * qz + lean * qy;
                    self.pos.push((p + local / r_m).as_vec3().to_array());
                    self.nor.push((ax * m[0] as f64 + up * m[1] as f64 + az * m[2] as f64).as_vec3().to_array());
                    let role = fig.role.get(n).copied().unwrap_or(0);
                    let ao = fig.ao.get(n).copied().unwrap_or(1.0).clamp(0.45, 1.0);
                    let base_c = match role {
                        COLOUR_SECONDARY => bark,
                        COLOUR_ACCENT => accent,
                        COLOUR_DARK => foliage.map(|v| v * 0.65),
                        _ => foliage,
                    };
                    self.col.push([base_c[0] * ao, base_c[1] * ao, base_c[2] * ao, 1.0]);
                    self.uv.push([fig.flex.get(n).copied().unwrap_or(0.0) * sc as f32, phase]);
                }
                self.idx.extend(fig.indices.iter().map(|k| k + v0));
                self.count += 1;
            }
        }
    }
}

/// Sways the plants: the wind at the cell under the eye (the climate's, east and north), lagged, and the uniform from it.
/// On real time, as the aurora: pausing the world stops the simulation, not Bevy's clocks, so grass still moves then.
pub(crate) fn sway_plants(
    mut plants: ResMut<Plants>,
    globe: Res<Globe>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    flow: Res<crate::render::flow::FlowField>,
    time: Res<Time<Real>>,
    mut materials: ResMut<Assets<PlantMaterial>>,
) {
    if plants.count == 0 {
        return;
    }
    let plants = &mut *plants;
    let up = floating_origin.cam_pos.normalize_or(DVec3::Y);
    // A hitch moves the grass by at most this much time, so it never jumps.
    let dt = time.delta_secs_f64().min(0.1);
    let c = &plants.cfg;
    let s = crate::util::math::to_sim(up.as_vec3());
    let (east, north) = tangent_frame(up);
    let cell = globe.topology.nearest_fast(s) as usize;
    let target = match flow.wind.get(cell) {
        Some(w) if w[0].hypot(w[1]) > 0.01 => east * w[0] as f64 + north * w[1] as f64,
        _ => east * c.wind_m_s,
    };
    let w = &mut plants.wind;
    let pinned = BENCH_SWAY_MS.load(Ordering::Relaxed);
    if pinned >= 0 {
        // The bench's motion frames: the state after this much steady wind.
        w.v = target;
        w.clock = pinned as f64 * 1e-3;
        w.drift = std::array::from_fn(|k| (w.v.dot(w.axes[k]) * w.clock).rem_euclid(GUST_PERIOD_M));
    } else {
        w.v += (target - w.v) * (1.0 - (-dt / c.wind_lag_s.max(1e-3)).exp());
        w.v -= up * w.v.dot(up);
        w.clock = (w.clock + dt).rem_euclid(SWAY_CLOCK_S);
        // Gusts drift downwind at the wind's speed.
        for k in 0..2 {
            w.drift[k] = (w.drift[k] + w.v.dot(w.axes[k]) * dt).rem_euclid(GUST_PERIOD_M);
        }
    }
    let n = GUST_PERIOD_M / c.gust_m.max(1.0);
    let wave = |a: f64, b: f64| [(n * a).round() * std::f64::consts::TAU / GUST_PERIOD_M, (n * b).round() * std::f64::consts::TAU / GUST_PERIOD_M];
    let (k0, k1, k2) = (wave(1.0, 0.35), wave(-0.28, 0.5), wave(1.19, -0.94));
    let field = |k: usize| (w.at[k] - w.drift[k]).rem_euclid(GUST_PERIOD_M) as f32;
    let dir = w.v.normalize_or(DVec3::ZERO).as_vec3();
    let share = if c.sway_on { tip_share(w.v.length(), c.sway_max, c.sway_half_m_s) as f32 } else { 0.0 };
    let u = SwayUniform {
        wind: dir.extend(share),
        up: up.as_vec3().extend(0.0),
        axis_u: w.axes[0].as_vec3().extend(field(0)),
        axis_v: w.axes[1].as_vec3().extend(field(1)),
        k01: Vec4::new(k0[0] as f32, k0[1] as f32, k1[0] as f32, k1[1] as f32),
        k2: Vec4::new(k2[0] as f32, k2[1] as f32, w.clock as f32, globe.radius_m),
        mixes: Vec4::new(c.sway_mix[0], c.sway_mix[1], c.sway_mix[2], c.gust_scatter_m as f32),
    };
    if let Some(mut m) = materials.get_mut(&plants.material) {
        m.extension.u = u;
    }
}

/// How far a blade's tip bends (share of its height) at `v` m/s: rising with the wind, half of `max` at `half`, never past it.
fn tip_share(v: f64, max: f64, half: f64) -> f64 {
    max * v / (v + half.max(1e-3))
}

/// Blend ground cover colour with an order's habitus colour by `lineage_tint` (plan D1).
fn blend_lineage_colour(cover_col: [f32; 3], lineage_rgb: [f32; 3], tint: f32) -> [f32; 3] {
    let t = tint.clamp(0.0, 1.0);
    std::array::from_fn(|k| cover_col[k] * (1.0 - t) + lineage_rgb[k] * t)
}

/// Darken bright secondary colours slightly so bark/stems stay grounded under crowns.
fn darken_if_bright(rgb: [f32; 3]) -> [f32; 3] {
    let y = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    let scale = if y > 0.35 { 0.35 / y } else { 1.0 };
    rgb.map(|v| (v * scale).clamp(0.0, 1.0))
}

/// Subtle complementary/warm-shifted accent colour for flowers, fruit and thorns.
fn accent_colour(rgb: [f32; 3], rgb2: [f32; 3]) -> [f32; 3] {
    let comp = [1.0 - rgb[0], 1.0 - rgb[1], 1.0 - rgb[2]];
    std::array::from_fn(|k| (0.55 * comp[k] + 0.45 * (rgb2[k] * 1.15 + 0.08)).clamp(0.05, 0.95))
}

/// globe.wgsl's `muted`: toward `to` at the same luminance (a test checks the shader still says so).
fn muted(c: [f32; 3], to: [f32; 3], amount: f32) -> [f32; 3] {
    let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    std::array::from_fn(|k| c[k] + (to[k] * y - c[k]) * amount)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses and validates with Bevy's modules stubbed. The naga_oil `#` forms must stay out: Bevy's modules are WESL,
    /// so such an import never resolves and the plants silently don't draw.
    #[test]
    fn sway_shader_is_valid_wesl() {
        let src = include_str!("../../assets/shaders/plant_sway.wesl");
        assert!(!src.lines().any(|l| l.trim_start().starts_with('#')), "naga_oil directive in a WESL shader");
        let body: String = src.lines().filter(|l| !l.starts_with("import ") && !l.starts_with("@if(")).map(|l| format!("{l}\n")).collect();
        let stub = "
            struct Vertex { @builtin(instance_index) instance_index: u32, @location(0) position: vec3<f32>, @location(1) normal: vec3<f32>,
                @location(2) uv: vec2<f32>, @location(5) color: vec4<f32> }
            struct VertexOutput { @builtin(position) position: vec4<f32>, @location(0) world_position: vec4<f32>, @location(1) world_normal: vec3<f32>,
                @location(2) uv: vec2<f32>, @location(5) color: vec4<f32>, @location(6) @interpolate(flat) instance_index: u32 }
            fn decompress_vertex(v: Vertex, i: u32) -> Vertex { return v; }
            fn position_world_to_clip(p: vec3<f32>) -> vec4<f32> { return vec4<f32>(p, 1.0); }
            fn get_world_from_local(i: u32) -> mat4x4<f32> { return mat4x4<f32>(); }
            fn mesh_position_local_to_world(m: mat4x4<f32>, p: vec4<f32>) -> vec4<f32> { return m * p; }
            fn mesh_normal_local_to_world(n: vec3<f32>, i: u32) -> vec3<f32> { return n; }
        ";
        let full = format!("{stub}{}", body.replace("mesh_functions::", ""));
        let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("plant_sway.wesl: {}", e.emit_to_string(&full)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("plant_sway.wesl: {}", e.emit_to_string(&full)));
    }

    #[test]
    fn tip_bend_rises_with_wind_and_saturates() {
        let b = |v| tip_share(v, 0.45, 5.0);
        assert_eq!(b(0.0), 0.0);
        assert!(b(2.0) < b(4.0) && b(4.0) < b(12.0) && b(100.0) < 0.45);
        assert!((b(5.0) - 0.225).abs() < 1e-12);
    }

    /// The tints are a copy of the ground shader's: fail when they drift.
    #[test]
    fn cover_tints_match_the_ground_shader() {
        let wgsl = include_str!("../../assets/shaders/globe.wgsl");
        for t in [HERBS_DRY, HERBS_WET, FOREST] {
            let s = format!("vec3<f32>({:.2}, {:.2}, {:.2})", t[0], t[1], t[2]);
            assert!(wgsl.contains(&s), "globe.wgsl lost {s}");
        }
    }

    /// `muted` is a copy of the ground shader's, and the ground mutes its cover with the same knobs.
    #[test]
    fn mute_matches_the_ground_shader() {
        let wgsl = include_str!("../../assets/shaders/globe.wgsl");
        assert!(wgsl.contains("return mix(c, to * dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)), amount);"), "globe.wgsl `muted` changed");
        assert!(wgsl.contains("muted(base, PLANT_LITTER, PLANT_MUTE * mix(1.0, PLANT_MUTE_WET, max(wet, forest)) * thick)"), "globe.wgsl cover muting changed");
        assert!(wgsl.contains("PLANT_LINEAGE_TINT"), "globe.wgsl lost PLANT_LINEAGE_TINT");
        let m = muted([0.2, 0.4, 0.1], [1.2, 1.0, 0.6], 0.5);
        let y = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        assert!((y(m) - y([0.2, 0.4, 0.1]) * (0.5 + 0.5 * y([1.2, 1.0, 0.6]))).abs() < 1e-6);
    }

    #[test]
    fn far_cover_tint_matches_shader_formula() {
        // Mirror of globe.wgsl's far cover blend: premultiplied rgb + validity weight w.
        let far_blend = |fixed: [f32; 3], premul: [f32; 3], w: f32, tint: f32| -> [f32; 3] {
            let wc = w.clamp(0.0, 1.0);
            let rgb = if wc > 0.01 { premul.map(|v| v / wc.max(1e-4)) } else { fixed };
            blend_lineage_colour(fixed, rgb, tint * wc)
        };
        let fixed = [0.22, 0.44, 0.18];
        let order = [0.75, 0.15, 0.20];
        // lineage_tint = 0.0 preserves fixed cover colour.
        assert_eq!(far_blend(fixed, order, 1.0, 0.0), fixed);
        // lineage_tint = 1.0 matches the order colour.
        assert_eq!(far_blend(fixed, order, 1.0, 1.0), order);
        // No orders (w = 0.0) preserves fixed cover colour regardless of lineage_tint.
        assert_eq!(far_blend(fixed, [0.0; 3], 0.0, 1.0), fixed);
        // Interpolated boundary (w = 0.5, premultiplied) un-premultiplies cleanly without darkening.
        let half = far_blend(fixed, order.map(|v| v * 0.5), 0.5, 1.0);
        for k in 0..3 {
            assert!((half[k] - (0.5 * fixed[k] + 0.5 * order[k])).abs() < 1e-5);
        }
    }

    fn sample_order(order_id: u32, form: PlantForm, share: f32) -> PlantOrderSummary {
        PlantOrderSummary {
            order_id,
            share,
            form,
            height_m: match form {
                PlantForm::Canopy => 12.0,
                PlantForm::Shrub => 1.8,
                PlantForm::Herb => 0.35,
                PlantForm::Carpet => 0.16,
            },
            crown: 0.5,
            crown_size: 0.4,
            openness: 0.6,
            clumping: 0.5,
            blade: 0.7,
            twist: 0.25,
            rough: 0.45,
            rgb: [0.25, 0.5, 0.22],
            rgb2: [0.28, 0.22, 0.15],
            has_flowers: false,
            has_thorns: false,
            has_needles: false,
        }
    }

    #[test]
    fn lineage_tint_blends_between_cover_and_lineage_colour() {
        let cover = [0.2, 0.5, 0.2];
        let lineage = [0.8, 0.1, 0.3];
        assert_eq!(blend_lineage_colour(cover, lineage, 0.0), cover);
        assert_eq!(blend_lineage_colour(cover, lineage, 1.0), lineage);
        let mid = blend_lineage_colour(cover, lineage, 0.6);
        for k in 0..3 {
            let expected = cover[k] + (lineage[k] - cover[k]) * 0.6;
            assert!((mid[k] - expected).abs() < 1e-6);
        }
    }

    #[test]
    fn pick_order_follows_share_and_filters() {
        assert!(pick_order(&[], 0.5, PlantForm::is_low).is_none());
        let orders = [
            sample_order(10, PlantForm::Canopy, 0.6),
            sample_order(20, PlantForm::Herb, 0.3),
            sample_order(30, PlantForm::Carpet, 0.1),
        ];
        assert_eq!(pick_order(&orders, 0.1, PlantForm::is_low).map(|o| o.order_id), Some(20));
        assert_eq!(pick_order(&orders, 0.9, PlantForm::is_low).map(|o| o.order_id), Some(30));
        assert_eq!(pick_order(&orders, 0.5, |f| f == PlantForm::Canopy).map(|o| o.order_id), Some(10));
        assert!(pick_order(&orders, 0.5, |f| f == PlantForm::Shrub).is_none());
    }

    #[test]
    fn order_mesh_cache_reuses_and_bounds_entries() {
        let roles = sim_detail::tables::RolesTable::load().expect("roles.toml");
        let find_fig = |id: &str| roles.figures.iter().find(|f| f.id == id || f.id.rsplit(':').next() == Some(id)).cloned();
        let figs = [find_fig("canopy"), find_fig("shrub"), find_fig("herb"), find_fig("carpet")];
        let mut cache = OrderMeshCache::new(figs, 2);
        let o1 = sample_order(1, PlantForm::Herb, 0.5);
        let o2 = sample_order(2, PlantForm::Shrub, 0.5);
        let o3 = sample_order(3, PlantForm::Canopy, 0.5);
        let a = cache.get_or_build(&o1, 0).expect("herb mesh");
        let b = cache.get_or_build(&o1, 0).expect("cached herb mesh");
        assert!(Arc::ptr_eq(&a, &b));
        assert!(a.lod0.triangles() > 0 && a.lod1.triangles() > 0);
        let _ = cache.get_or_build(&o2, 1).expect("shrub mesh");
        assert_eq!(cache.len(), 2);
        // Touch o1 so o2 is evicted when o3 is inserted.
        let _ = cache.get_or_build(&o1, 0).expect("touch o1");
        let _ = cache.get_or_build(&o3, 2).expect("canopy mesh");
        assert_eq!(cache.len(), 2);
        assert!(cache.entries.contains_key(&(1, PlantForm::Herb, 0)));
        assert!(cache.entries.contains_key(&(3, PlantForm::Canopy, 2)));
        assert!(!cache.entries.contains_key(&(2, PlantForm::Shrub, 1)));
    }
}
