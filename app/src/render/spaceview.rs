//! The sim-space inspector: a debug view of the adaptive quadtree
//! (`sim_space`, step 0b) built from the running world, drawn over the
//! globe. The sim runs on a uniform tree; this only reads it.
//!
//! - **Toggle:** the `space_view` action (`B` by default, View menu);
//!   Shift (or the menu's second item) toggles the LoD tiles' outlines on
//!   top, so the shared addressing can be compared.
//! - **What it draws:** every leaf's outline, inset a little and coloured by
//!   level; each leaf's jittered sample point as a small cross; the twelve
//!   cube seams; optionally the CDLOD tiles selected this frame.
//! - **How the tree is built:** from `refinement.toml`'s levels and
//!   criteria (the sim's own table), capped by `spaceview.toml`. The
//!   signals come from today's fields: relief inside the leaf (m),
//!   coast distance (leaves), river discharge (m³/s) and plate-boundary
//!   distance (leaves). Criteria on signals today's world doesn't have
//!   (marks, biomass) are skipped and listed in the log.
//! - **Cost:** the tree and its lines are built on a background thread
//!   every `rebuild_every_s`; the frame only copies the inputs, swaps the
//!   finished line asset in and (with tiles on) draws the tile outlines.
//!   The main-thread time is measured and logged with each rebuild.
//!
//! Kept as its own module so it can stay as a debug view through 0c.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bevy::prelude::*;
use rayon::prelude::*;
use crate::render::topology::Topology;
use sim::geom::V3;
use sim_space::refine::RefineConfig;
use sim_space::{Edge, Key, Space, SpaceConfig};

use crate::input::keys::{Action, just, shift};
use crate::input::mapview::MapView;
use crate::render::globe::Globe;
use crate::render::tiles::TileState;
use crate::util::async_job::AsyncJob;
use crate::util::math::to_bevy;

static WANTED: AtomicBool = AtomicBool::new(false);

/// Whether the inspector is on: the sim thread then adds plate ids and
/// discharge per cell to its frames.
pub(crate) fn wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

/// `app/assets/spaceview.toml`.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ViewConfig {
    format: u32,
    rebuild_every_s: f32,
    max_level: u8,
    max_leaves: usize,
    lift: f32,
    depth_bias: f32,
    line_width: f32,
    sample_size: f64,
    level_colors: Vec<String>,
    sample_color: String,
    seam_color: String,
    tile_color: String,
}

fn view_file() -> sim_core::data::DataFile {
    sim_core::data_file!("assets", "spaceview.toml")
}

/// `#rrggbb` or `#rrggbbaa` (sRGB).
fn parse_color(s: &str) -> Result<Color, String> {
    let h = s.strip_prefix('#').ok_or_else(|| format!("colour '{s}' needs a leading #"))?;
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2).ok_or(())?, 16).map_err(|_| ());
    let bad = |_| format!("colour '{s}' is not #rrggbb or #rrggbbaa");
    match h.len() {
        6 => Ok(Color::srgb_u8(byte(0).map_err(bad)?, byte(2).map_err(bad)?, byte(4).map_err(bad)?)),
        8 => Ok(Color::srgba_u8(byte(0).map_err(bad)?, byte(2).map_err(bad)?, byte(4).map_err(bad)?, byte(6).map_err(bad)?)),
        _ => Err(bad(())),
    }
}

/// The config with its colours parsed.
#[derive(Clone, Debug)]
struct Look {
    cfg: ViewConfig,
    levels: Vec<Color>,
    sample: Color,
    seam: Color,
    tile: Color,
}

impl Look {
    fn load() -> Result<Look, String> {
        let cfg: ViewConfig = sim_core::data::load_core_table(&view_file()).map_err(|e| e.to_string())?;
        if cfg.format != 1 {
            return Err(format!("spaceview.toml: format {} is not 1", cfg.format));
        }
        if cfg.level_colors.is_empty() || cfg.rebuild_every_s <= 0.0 || cfg.max_level > sim_space::MAX_LEVEL {
            return Err("spaceview.toml: needs level colours, a positive rebuild time and max_level <= 28".into());
        }
        let levels = cfg.level_colors.iter().map(|c| parse_color(c)).collect::<Result<Vec<_>, _>>()?;
        Ok(Look { levels, sample: parse_color(&cfg.sample_color)?, seam: parse_color(&cfg.seam_color)?, tile: parse_color(&cfg.tile_color)?, cfg })
    }

    fn level_color(&self, level: u8) -> Color {
        self.levels[(level as usize).min(self.levels.len() - 1)]
    }
}

/// What the background build reads: a copy of today's fields.
struct Inputs {
    mesh_level: u32,
    seed: u64,
    elevation: Vec<f32>,
    sea_level: f32,
    plate: Vec<u16>,
    discharge_m3_yr: Vec<f32>,
    /// Shown height per metre above sea, planet radii.
    height_scale: f32,
}

/// The world's leaves (the app's copy of its space) and their samples
/// sorted by key, per level and seed.
struct Cells {
    level: u32,
    seed: u64,
    topo: Topology,
    /// `(level-28 key bits, cell)`, sorted.
    keys: Vec<(u64, u32)>,
}

/// A finished build.
struct Built {
    leaves: GizmoAsset,
    seams: GizmoAsset,
    count: usize,
    level_counts: Vec<usize>,
    build_ms: f64,
    skipped: Vec<String>,
}

/// The inspector's state.
#[derive(Resource)]
pub(crate) struct SpaceView {
    on: bool,
    tiles: bool,
    look: Option<Look>,
    refine: Option<RefineConfig>,
    space_cfg: Option<SpaceConfig>,
    job: AsyncJob<u64, Result<Built, String>>,
    cells: Arc<Mutex<Option<Cells>>>,
    generation: u64,
    last_submit: Option<Instant>,
    entities: Option<(Entity, Entity)>,
    /// Main-thread time of [`update_space_view`] while on: sum, frames, worst (ms).
    main: (f64, u32, f64),
}

impl Default for SpaceView {
    fn default() -> Self {
        SpaceView {
            on: false,
            tiles: false,
            look: None,
            refine: None,
            space_cfg: None,
            job: AsyncJob::new("spaceview"),
            cells: Arc::new(Mutex::new(None)),
            generation: 0,
            last_submit: None,
            entities: None,
            main: (0.0, 0, 0.0),
        }
    }
}

/// Gizmo group for the per-frame tile outlines (its own depth bias).
#[derive(Default, Reflect, GizmoConfigGroup)]
pub(crate) struct TileOutlineGizmos;

/// Marks the inspector's retained line entities.
#[derive(Component)]
pub(crate) struct SpaceViewLines;

/// Registers the inspector.
pub(crate) struct SpaceViewPlugin;

impl Plugin for SpaceViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SpaceView>().init_gizmo_group::<TileOutlineGizmos>().add_systems(Startup, configure_tile_gizmos).add_systems(
            Update,
            update_space_view.after(crate::render::tiles::update_tiles).in_set(crate::AppSet::Render),
        );
        if std::env::var("PLANETSIM_SPACEVIEW").is_ok_and(|v| !v.is_empty() && v != "0") {
            let mut sv = app.world_mut().resource_mut::<SpaceView>();
            sv.on = true;
            sv.tiles = std::env::var("PLANETSIM_SPACEVIEW").is_ok_and(|v| v == "tiles");
            WANTED.store(true, Ordering::Relaxed);
        }
    }
}

/// The tile outlines draw in front of the terrain they outline.
fn configure_tile_gizmos(mut store: ResMut<GizmoConfigStore>) {
    let (cfg, _) = store.config_mut::<TileOutlineGizmos>();
    cfg.depth_bias = -0.5;
    cfg.line.width = Look::load().map_or(1.5, |l| l.cfg.line_width);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update_space_view(
    mut sv: ResMut<SpaceView>,
    keys: Res<ButtonInput<KeyCode>>,
    latest: Res<crate::ui::Latest>,
    globe: Res<Globe>,
    map: Res<MapView>,
    tiles: Option<Res<TileState>>,
    mut assets: ResMut<Assets<GizmoAsset>>,
    mut commands: Commands,
    mut lines: Query<(&mut Gizmo, &mut Visibility), With<SpaceViewLines>>,
    mut tile_gizmos: Gizmos<TileOutlineGizmos>,
) {
    let t0 = Instant::now();
    if just(Action::SpaceView, &keys) {
        if shift(&keys) {
            sv.tiles = !sv.tiles;
            sv.on = true;
        } else {
            sv.on = !sv.on;
        }
        WANTED.store(sv.on, Ordering::Relaxed);
        if sv.on {
            sv.last_submit = None;
        }
    }
    // Retained gizmos ignore `Visibility`, so hiding the lines left them
    // drawn (owner's report: B turned the inspector on but not off). Off,
    // or under the flat map, the line entities go; the next build makes
    // them again.
    let shown = sv.on && map.t <= 0.0;
    if !shown && let Some((le, se)) = sv.entities.take() {
        commands.entity(le).despawn();
        commands.entity(se).despawn();
        sv.last_submit = None;
    }
    if !shown {
        return;
    }
    if sv.look.is_none() {
        let loaded = Look::load().and_then(|l| {
            let r = RefineConfig::load().map_err(|e| e.to_string())?;
            let s = SpaceConfig::load().map_err(|e| e.to_string())?;
            Ok((l, r, s))
        });
        match loaded {
            Ok((l, r, s)) => {
                sv.look = Some(l);
                sv.refine = Some(r);
                sv.space_cfg = Some(s);
            }
            Err(e) => {
                warn!("sim-space inspector: {e}");
                sv.on = false;
                WANTED.store(false, Ordering::Relaxed);
                return;
            }
        }
    }
    let look = sv.look.clone().expect("loaded above");

    // Start a rebuild at the configured cadence, once the world is there.
    let due = sv.last_submit.is_none_or(|t| t.elapsed().as_secs_f32() >= look.cfg.rebuild_every_s);
    if due && let Some(frame) = &latest.0 && globe.elevation.len() == globe.topology.len() && !globe.elevation.is_empty() {
        let inputs = Inputs {
            mesh_level: frame.level,
            seed: frame.space_seed,
            elevation: globe.elevation.clone(),
            sea_level: globe.sea_level,
            plate: if frame.plate_cells.len() == globe.elevation.len() { frame.plate_cells.clone() } else { Vec::new() },
            discharge_m3_yr: if frame.discharge_cells.len() == globe.elevation.len() { frame.discharge_cells.clone() } else { Vec::new() },
            height_scale: globe.shown_exaggeration / globe.radius_m,
        };
        sv.generation += 1;
        let generation = sv.generation;
        let (cells, refine, space_cfg) = (sv.cells.clone(), sv.refine.clone().expect("loaded"), sv.space_cfg.clone().expect("loaded"));
        let look2 = look.clone();
        sv.job.submit(generation, move || build(&inputs, &cells, &refine, &space_cfg, &look2));
        sv.last_submit = Some(Instant::now());
    }

    if let Some((_, result)) = sv.job.poll() {
        match result {
            Ok(b) => {
                let (leaves, seams) = (assets.add(b.leaves), assets.add(b.seams));
                match sv.entities {
                    Some((le, se)) => {
                        for (e, h) in [(le, leaves), (se, seams)] {
                            if let Ok((mut g, _)) = lines.get_mut(e) {
                                g.handle = h;
                            }
                        }
                    }
                    None => {
                        let line = |w: f32| GizmoLineConfig { width: w, ..default() };
                        let le = commands
                            .spawn((SpaceViewLines, Gizmo { handle: leaves, line_config: line(look.cfg.line_width), depth_bias: look.cfg.depth_bias }, Transform::default(), Visibility::default()))
                            .id();
                        let se = commands
                            .spawn((SpaceViewLines, Gizmo { handle: seams, line_config: line(2.5 * look.cfg.line_width), depth_bias: look.cfg.depth_bias }, Transform::default(), Visibility::default()))
                            .id();
                        sv.entities = Some((le, se));
                    }
                }
                let (sum, n, worst) = sv.main;
                info!(
                    "sim-space inspector: {} leaves, per level {:?}; build {:.0} ms on its thread; main thread {:.3} ms/frame mean, {:.3} ms worst over {} frames{}",
                    b.count,
                    b.level_counts,
                    b.build_ms,
                    if n > 0 { sum / n as f64 } else { 0.0 },
                    worst,
                    n,
                    if b.skipped.is_empty() { String::new() } else { format!("; skipped (no signal yet): {}", b.skipped.join(", ")) }
                );
                sv.main = (0.0, 0, 0.0);
            }
            Err(e) => warn!("sim-space inspector: {e}"),
        }
    }

    // The LoD tiles selected this frame, as outlines.
    if shown && sv.tiles && let Some(state) = tiles {
        let r = 1.0 + look.cfg.lift;
        for t in &state.last_gpu {
            let (u0, v0, s, face) = (t.rect.x as f64, t.rect.y as f64, t.rect.z as f64, t.rect.w as u8);
            if s <= 0.0 {
                continue;
            }
            for e in Edge::ALL {
                let pts = edge_points(face, u0, v0, s, e, 0.0, 6);
                for w in pts.windows(2) {
                    tile_gizmos.line(to_bevy(w[0]) * r, to_bevy(w[1]) * r, look.tile);
                }
            }
        }
    }

    let ms = t0.elapsed().as_secs_f64() * 1e3;
    let (sum, n, worst) = sv.main;
    sv.main = (sum + ms, n + 1, worst.max(ms));
}

/// Points along edge `e` of the square `(u0, v0, s)` on `face`, inset by
/// `inset` of the size, in `segs` segments.
fn edge_points(face: u8, u0: f64, v0: f64, s: f64, e: Edge, inset: f64, segs: usize) -> Vec<V3> {
    let (a, b) = (u0 + inset * s, u0 + (1.0 - inset) * s);
    let (c, d) = (v0 + inset * s, v0 + (1.0 - inset) * s);
    let ((ua, va), (ub, vb)) = match e {
        Edge::Bottom => ((a, c), (b, c)),
        Edge::Top => ((a, d), (b, d)),
        Edge::Left => ((a, c), (a, d)),
        Edge::Right => ((b, c), (b, d)),
    };
    (0..=segs)
        .map(|k| {
            let t = k as f64 / segs as f64;
            sim_space::cube::face_uv_to_dir(face, ua + (ub - ua) * t, va + (vb - va) * t)
        })
        .collect()
}

/// Elevation at `p` (m), interpolated over the three heaviest leaves.
fn elevation_at(topo: &Topology, elev: &[f32], p: V3) -> (f32, u32) {
    let (tri, w) = topo.locate3(p);
    let e = (0..3).map(|k| w[k] * elev[tri[k] as usize]).sum();
    (e, tri[0])
}

/// Signals the inspector computes, by id.
const RELIEF: &str = "core:relief";
const COAST: &str = "core:coast_distance";
const DISCHARGE: &str = "core:discharge";
const BOUNDARY: &str = "core:boundary_distance";

/// Per leaf: relief (m), coast leaf, boundary leaf, discharge (m³/s).
fn leaf_facts(space: &Space, cells: &Cells, inp: &Inputs) -> Vec<(f64, bool, bool, f64)> {
    (0..space.len())
        .into_par_iter()
        .map(|i| {
            let k = space.key(i);
            let (u0, v0, s) = k.uv_rect();
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            let (mut land, mut sea) = (false, false);
            let mut plates: [Option<u16>; 2] = [None, None];
            let mut q: f32 = 0.0;
            let mut see = |e: f32, cell: u32| {
                lo = lo.min(e);
                hi = hi.max(e);
                if e > inp.sea_level {
                    land = true;
                } else {
                    sea = true;
                }
                if let Some(&p) = inp.plate.get(cell as usize) {
                    if plates[0].is_none() {
                        plates[0] = Some(p);
                    } else if plates[0] != Some(p) {
                        plates[1] = Some(p);
                    }
                }
                if let Some(&d) = inp.discharge_m3_yr.get(cell as usize) {
                    q = q.max(d);
                }
            };
            for a in 0..3 {
                for b in 0..3 {
                    let p = sim_space::cube::face_uv_to_dir(k.face(), u0 + s * (0.1 + 0.4 * a as f64), v0 + s * (0.1 + 0.4 * b as f64));
                    let (e, near) = elevation_at(&cells.topo, &inp.elevation, p);
                    see(e, near);
                }
            }
            // Every cell centre inside the leaf, too.
            let start = cells.keys.partition_point(|&(b, _)| b < k.bits());
            let end = k.end();
            for &(_, c) in cells.keys[start..].iter().take_while(|&&(b, _)| b < end) {
                see(inp.elevation[c as usize], c);
            }
            let q_s = q as f64 / sim::units::SECONDS_PER_YEAR;
            ((hi - lo) as f64, land && sea, plates[1].is_some(), q_s)
        })
        .collect()
}

/// Leaves from each leaf to the nearest flagged one (multi-source BFS over
/// edge neighbours, in index order).
fn distance(space: &Space, flag: &[bool]) -> Vec<f64> {
    let mut d = vec![f64::INFINITY; space.len()];
    let mut queue = std::collections::VecDeque::new();
    for (i, &f) in flag.iter().enumerate() {
        if f {
            d[i] = 0.0;
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        for n in space.neighbours(i) {
            let j = n.leaf as usize;
            if d[j] > d[i] + 1.0 {
                d[j] = d[i] + 1.0;
                queue.push_back(j);
            }
        }
    }
    d
}

fn build(inp: &Inputs, cells: &Mutex<Option<Cells>>, refine: &RefineConfig, space_cfg: &SpaceConfig, look: &Look) -> Result<Built, String> {
    let t0 = Instant::now();
    let mut guard = cells.lock().map_err(|_| "cells lock poisoned".to_string())?;
    if guard.as_ref().is_none_or(|c| c.level != inp.mesh_level || c.seed != inp.seed) {
        let topo = Topology::new(inp.mesh_level, inp.seed);
        let mut keys: Vec<(u64, u32)> = topo.pos.iter().enumerate().map(|(i, &p)| (Key::at(p, sim_space::MAX_LEVEL).bits(), i as u32)).collect();
        keys.sort_unstable();
        *guard = Some(Cells { level: inp.mesh_level, seed: inp.seed, topo, keys });
    }
    let cells = guard.as_ref().expect("filled above");
    if cells.topo.len() != inp.elevation.len() {
        return Err(format!("mesh level {} doesn't match {} cells", inp.mesh_level, inp.elevation.len()));
    }

    // Bind the sim's criteria; signals this world lacks are NaN (never refine).
    let mut signals: Vec<String> = Vec::new();
    for (_, s, _) in &refine.criteria {
        if !signals.contains(&s.to_string()) {
            signals.push(s.to_string());
        }
    }
    let refs: Vec<&str> = signals.iter().map(|s| s.as_str()).collect();
    let binding = refine.bind(&refs).map_err(|e| e.join("; "))?;
    let mut have: Vec<&str> = vec![RELIEF, COAST];
    if !inp.discharge_m3_yr.is_empty() {
        have.push(DISCHARGE);
    }
    if !inp.plate.is_empty() {
        have.push(BOUNDARY);
    }
    let skipped: Vec<String> = signals.iter().filter(|s| !have.contains(&s.as_str())).cloned().collect();

    let cap_level = refine.max_level.min(look.cfg.max_level);
    let cap_leaves = (refine.budget as usize).min(look.cfg.max_leaves);
    let mut space = Space::uniform(refine.min_level.min(cap_level), inp.seed, space_cfg);
    loop {
        let facts = leaf_facts(&space, cells, inp);
        let coast = distance(&space, &facts.iter().map(|f| f.1).collect::<Vec<_>>());
        let bound = distance(&space, &facts.iter().map(|f| f.2).collect::<Vec<_>>());
        let values: Vec<Vec<f64>> = (0..space.len())
            .map(|i| {
                signals
                    .iter()
                    .map(|s| match s.as_str() {
                        RELIEF => facts[i].0,
                        COAST => coast[i],
                        DISCHARGE if have.contains(&DISCHARGE) => facts[i].3,
                        BOUNDARY if have.contains(&BOUNDARY) => bound[i],
                        _ => f64::NAN,
                    })
                    .collect()
            })
            .collect();
        // Relax criteria by priority until the marks fit the leaf cap.
        let mut prios: Vec<i32> = refine.criteria.iter().map(|(_, _, c)| c.priority).collect();
        prios.sort_unstable();
        prios.dedup();
        let mut marks = Vec::new();
        for &floor in std::iter::once(&i32::MIN).chain(prios.iter().skip(1)) {
            let only: Vec<bool> = refine.criteria.iter().map(|(_, _, c)| c.priority >= floor).collect();
            marks = (0..space.len())
                .map(|i| {
                    let l = space.key(i).level();
                    l < cap_level && refine.wants_refine(&binding, l, &values[i], Some(&only))
                })
                .collect::<Vec<bool>>();
            if space.len() + 3 * marks.iter().filter(|&&m| m).count() <= cap_leaves {
                break;
            }
            marks.clear();
        }
        if !marks.iter().any(|&m| m) {
            break;
        }
        space.refine(|i, _| marks[i]);
        if space.len() > cap_leaves {
            break;
        }
    }

    // Lines, built per leaf in parallel and gathered in order.
    let lift = look.cfg.lift as f64;
    let place = |p: V3| -> Vec3 {
        let (e, _) = elevation_at(&cells.topo, &inp.elevation, p);
        let h = (inp.height_scale * (e - inp.sea_level).max(0.0)) as f64;
        to_bevy(p) * (1.0 + h + lift) as f32
    };
    let jitter = space_cfg.jitter;
    let per: Vec<Vec<(Vec3, Vec3, bool)>> = (0..space.len())
        .into_par_iter()
        .map(|i| {
            let k = space.key(i);
            let (face, level, _, _) = k.tile();
            let (u0, v0, s) = k.uv_rect();
            let segs = ((1.6 / (1u64 << level) as f64) / 0.03).ceil().clamp(1.0, 24.0) as usize;
            let mut out = Vec::with_capacity(4 * segs + 2);
            for e in Edge::ALL {
                let pts: Vec<Vec3> = edge_points(face, u0, v0, s, e, 0.04, segs).into_iter().map(place).collect();
                out.extend(pts.windows(2).map(|w| (w[0], w[1], false)));
            }
            let (su, sv) = sim_space::sample::sample_uv(inp.seed, k, jitter);
            let d = look.cfg.sample_size * s;
            let at = |du: f64, dv: f64| place(sim_space::cube::face_uv_to_dir(face, su + du, sv + dv));
            out.push((at(-d, 0.0), at(d, 0.0), true));
            out.push((at(0.0, -d), at(0.0, d), true));
            out
        })
        .collect();
    let mut leaves = GizmoAsset::new();
    for (i, lines) in per.iter().enumerate() {
        let colour = look.level_color(space.key(i).level());
        for &(a, b, sample) in lines {
            leaves.line(a, b, if sample { look.sample } else { colour });
        }
    }
    // The twelve cube seams, each once.
    let mut seams = GizmoAsset::new();
    for face in 0..6u8 {
        for e in Edge::ALL {
            let s = sim_space::cube::seam(face, e);
            if (face, e as u8) > (s.face, s.edge as u8) {
                continue;
            }
            let pts: Vec<Vec3> = edge_points(face, 0.0, 0.0, 1.0, e, 0.0, 128).into_iter().map(place).collect();
            for w in pts.windows(2) {
                seams.line(w[0], w[1], look.seam);
            }
        }
    }
    Ok(Built { leaves, seams, count: space.len(), level_counts: space.level_counts(), build_ms: t0.elapsed().as_secs_f64() * 1e3, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_config_loads() {
        let l = Look::load().unwrap();
        assert!(l.levels.len() >= 10);
        assert!(parse_color("#12345").is_err() && parse_color("#123456").is_ok() && parse_color("#12345678").is_ok());
    }

    /// The inspector refines a synthetic world where the criteria say.
    #[test]
    fn builds_from_a_world() {
        let look = Look::load().unwrap();
        let topo = Topology::new(5, 1);
        // A continent: land where x > 0.3, a ridge along it.
        let elevation: Vec<f32> = topo.pos.iter().map(|p| if p[0] > 0.3 { 500.0 + 3000.0 * (p[1] * 9.0).sin().abs() as f32 } else { -3000.0 }).collect();
        let plate: Vec<u16> = topo.pos.iter().map(|p| if p[2] > 0.0 { 1 } else { 2 }).collect();
        let inputs = Inputs { mesh_level: 5, seed: 1, elevation, sea_level: 0.0, plate, discharge_m3_yr: Vec::new(), height_scale: 1e-6 };
        let refine = RefineConfig::load().unwrap();
        let b = build(&inputs, &Mutex::new(None), &refine, &SpaceConfig::load().unwrap(), &look).unwrap();
        assert!(b.count > 6 * 4usize.pow(refine.min_level as u32), "refined somewhere: {:?}", b.level_counts);
        assert!(b.count <= look.cfg.max_leaves.min(refine.budget as usize) + 4 * 6);
        assert!(b.skipped.iter().any(|s| s.contains("discharge")));
    }
}
