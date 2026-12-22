//! The preparation stage between the simulation and the renderer.
//!
//!   sim thread ──Frame──▶ prep thread ──Prepared──▶ render thread
//!
//! The prep thread packs each simulation frame into one compact record per
//! cell (see [`pack_cells`]): height, height gradient, linear colour with the
//! coastal colour fix, the volcanic-glow envelope and coast weights. The GPU
//! blends these between keyframes and spreads them over the render mesh, so
//! nothing here is per render vertex. Each hand-off is a one-slot mailbox
//! that keeps only the newest item. The renderer only ever `try_lock`s its
//! mailbox, so it never waits on the simulation or on this stage.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::render::topology::{GpuSpaceData, Topology};
use crate::sim_bridge::simthread::Frame;

/// A simulation frame made ready for the render thread.
pub(crate) struct Prepared {
    /// The frame's small fields and its UI and flow data (cell arrays moved out).
    pub(crate) frame: Frame,
    /// Per cell, [`CELL_WORDS`] packed words (see [`pack_cells`]).
    pub(crate) cells: Vec<u32>,
    /// Updated CPU topology when the adaptive tree changed (`frame.space_gen`).
    pub(crate) new_topology: Option<(Topology, u64)>,
    /// Updated GPU tree + Wendland sample buffers when the adaptive tree changed,
    /// forwarded atomically with `cells` by the smoother.
    pub(crate) gpu_space: Option<GpuSpaceData>,
    /// Per cell, for the camera, picking, and flow particles.
    pub(crate) elevation: Vec<f32>,
    pub(crate) sea_level: f32,
    /// Per cell, sub-cell roughness (m), coast noise amplitude, and terrain
    /// recipe (ridge, rock, age, erode) for the CPU surface-height twin.
    pub(crate) roughness: Vec<f32>,
    pub(crate) coast_amp: Vec<f32>,
    pub(crate) recipe: Vec<[f32; 4]>,
    pub(crate) regolith_m: Vec<f32>,
    pub(crate) top_material: Vec<u16>,
    pub(crate) sub_material: Vec<u16>,
    pub(crate) bedding_dip_deg: Vec<f32>,
    pub(crate) exposure_age_yr: Vec<f64>,
    /// Per cell, the terrain colours (linear) as the globe draws them;
    /// None on other layers.
    pub(crate) terrain_colors: Option<Vec<[f32; 3]>>,
}

/// Shared between the render thread and the prep and smoother threads.
pub(crate) struct PrepLink {
    /// Each frame's cell and UI data (its vertex arrays go to the smoother).
    pub(crate) prepared: Arc<Mutex<Option<Prepared>>>,
    /// Keyframe data and blend weights from the smoother.
    pub(crate) shown: Arc<Mutex<Option<crate::sim_bridge::smooth::Upload>>>,
}

/// Glow envelope time constants, seconds.
const GLOW_ATTACK_S: f32 = 0.5;
const GLOW_RELEASE_S: f32 = 3.0;

pub(crate) fn spawn(mut topology: crate::render::topology::Topology, input: Arc<Mutex<Option<Frame>>>) -> PrepLink {
    let prepared: Arc<Mutex<Option<Prepared>>> = Arc::new(Mutex::new(None));
    let shown = Arc::new(Mutex::new(None));
    let link = PrepLink { prepared: prepared.clone(), shown: shown.clone() };
    // This stage hands frames to the smoother, which passes them on.
    let to_smoother: Arc<Mutex<Option<Prepared>>> = Arc::new(Mutex::new(None));
    crate::sim_bridge::smooth::spawn(to_smoother.clone(), prepared, shown);
    let prepared = to_smoother;
    crate::util::watch::spawn("prep", move || {
        // Its own small pool, so it doesn't compete with the render thread's
        // parallel work in the global pool.
        use crate::sim_bridge::simthread::{Background, background_pool, lower_priority};
        lower_priority(Background::Simulation);
        let pool = background_pool(2, Background::Simulation);
        let mut glow_env: Vec<f32> = Vec::new();
        let mut last_gen: u64 = u64::MAX;
        let mut last = Instant::now();
        loop {
            let Some(frame) = input.lock().expect("frame slot").take() else {
                thread::sleep(Duration::from_millis(3));
                continue;
            };
            let gap = last.elapsed().as_secs_f32().clamp(0.02, 1.0);
            last = Instant::now();
            let mut new_topology = None;
            let mut gpu_space = None;
            if frame.space_gen != last_gen {
                let sgen = frame.space_gen;
                let space_clone = frame.space.clone();
                let (topo, gpu) = pool.install(|| {
                    let t = Topology::from_space(space_clone);
                    let g = t.gpu_space_data(sgen);
                    (t, g)
                });
                topology = topo;
                last_gen = sgen;
                glow_env.clear();
                new_topology = Some((topology.clone(), sgen));
                gpu_space = Some(gpu);
            }
            let mut p = pool.install(|| prepare(frame, &topology, &mut glow_env, gap));
            p.new_topology = new_topology;
            p.gpu_space = gpu_space;
            let mut slot = prepared.lock().expect("prepared slot");
            // Replacing a frame the smoother never took: keep its topology /
            // GPU-space swap if this frame didn't carry a newer one.
            if let Some(unclaimed) = slot.take() {
                if p.new_topology.is_none() {
                    p.new_topology = unclaimed.new_topology;
                }
                if p.gpu_space.is_none() {
                    p.gpu_space = unclaimed.gpu_space;
                }
            }
            *slot = Some(p);
        }
    });
    link
}

use crate::sim_bridge::cell_record::{CELL_WORDS, CellField, climate_lanes, put, rock_step_lanes};
use crate::util::math::srgb_to_linear;

/// Gradient of land height (m per radian, metres above sea; zero at sea)
/// at each cell, along the sphere and in Bevy coordinates (y up): a least-
/// squares fit to the height differences with its neighbours in the cell's
/// tangent plane. The shader tilts the surface normal by it at whatever
/// relief scale is shown, so zooming never needs new data.
pub(crate) fn land_gradient(space: &sim_space::Space, h: &[f32]) -> Vec<[f32; 3]> {
    use rayon::prelude::*;
    (0..space.len())
        .into_par_iter()
        .map(|i| {
            let p = space.sample_pos(i);
            let (t1, t2) = sim::geom::tangent_frame(p);
            let (mut a11, mut a12, mut a22, mut b1, mut b2) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
            for j in space.adjacent(i) {
                let q = space.sample_pos(j);
                let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
                let (x, y) = (sim::geom::dot(d, t1), sim::geom::dot(d, t2));
                let dh = (h[j] - h[i]) as f64;
                (a11, a12, a22, b1, b2) = (a11 + x * x, a12 + x * y, a22 + y * y, b1 + x * dh, b2 + y * dh);
            }
            let det = a11 * a22 - a12 * a12;
            if det.abs() < 1e-30 {
                return [0.0; 3];
            }
            let (g1, g2) = ((a22 * b1 - a12 * b2) / det, (a11 * b2 - a12 * b1) / det);
            let g = [0, 1, 2].map(|k| g1 * t1[k] + g2 * t2[k]);
            // Simulation (z up) to Bevy (y up), as the render mesh does.
            [g[0] as f32, g[2] as f32, -g[1] as f32]
        })
        .collect()
}

/// The frame's per-cell fields beyond height and colour, for [`pack_cells`]
/// (any may be empty: its words stay zero).
struct CellExtras {
    coast: Vec<[f32; 4]>,
    life: Vec<[f32; 4]>,
    climate: Vec<[f32; 4]>,
    ground: Vec<[[f32; 4]; 4]>,
    fire: Vec<f32>,
    /// Share of the sea that is frozen ([`sea_ice_cover`]).
    sea_ice: Vec<f32>,
    /// Where two rocks meet (`sim::render::cell_colors_drawn`).
    rocks: Vec<[f32; 4]>,
    /// Share-weighted average lineage colour (linear RGB; lane 3 = 1.0 when orders exist).
    plant_rgb: Vec<[f32; 4]>,
}

/// One record of [`CELL_WORDS`] words per cell, laid out by `cell_record.rs`.
fn pack_cells(
    e: &[f32],
    grad: &[[f32; 3]],
    col: &[[f32; 3]],
    glow: &[f32],
    amp: &[f32],
    rough: &[f32],
    x: &CellExtras,
) -> Vec<u32> {
    let CellExtras {
        coast,
        life,
        climate,
        ground,
        fire,
        sea_ice,
        rocks,
        plant_rgb,
    } = x;
    let or_zero = |v: &[f32], i: usize| [v.get(i).copied().unwrap_or(0.0)];
    let mut out = Vec::with_capacity(e.len() * CELL_WORDS);
    for (i, &height) in e.iter().enumerate() {
        let mut cell = [0u32; CELL_WORDS];
        let w = &mut cell;
        put(w, CellField::elevation, [height]);
        put(w, CellField::gradient, grad[i]);
        put(w, CellField::rgb, col[i]);
        put(w, CellField::glow, or_zero(glow, i));
        put(w, CellField::coast, coast.get(i).copied().unwrap_or([0.0; 4]));
        put(w, CellField::life, life.get(i).copied().unwrap_or([0.0; 4]));
        if let Some(&c) = climate.get(i) {
            put(w, CellField::climate, climate_lanes(c));
        }
        if let Some(&[a, b, c, d]) = ground.get(i) {
            put(w, CellField::ground_a, a);
            put(w, CellField::ground_b, b);
            put(w, CellField::ground_c, c);
            put(w, CellField::ground_d, d);
        }
        put(w, CellField::fire, or_zero(fire, i));
        put(w, CellField::rough, or_zero(rough, i));
        put(w, CellField::coast_amp, or_zero(amp, i));
        put(w, CellField::sea_ice, or_zero(sea_ice, i));
        let [share, r, g, b] = rocks.get(i).copied().unwrap_or([0.0; 4]);
        put(w, CellField::rock_share, [share]);
        put(w, CellField::plant_rgb, plant_rgb.get(i).copied().unwrap_or([0.0; 4]));
        put(w, CellField::rock_step, rock_step_lanes([r, g, b]));
        out.extend_from_slice(&cell);
    }
    out
}

/// Per cell, the share of the sea that is frozen (0–1): from all ice `edge_c` below the freezing point to open
/// water `edge_c` above it. Neighbouring cells often differ by more than that, so the cover is averaged with the
/// sea cells around it `passes` times (which keeps its total), or the edge would trace the cells' squares. Land
/// cells have no sea to freeze; those by the shore carry their sea neighbours' mean, so the land's own
/// temperature does not reach into the water.
fn sea_ice_cover(space: &sim_space::Space, above: &[f32], climate: &[[f32; 4]], freeze_c: f32, edge_c: f32, passes: u32) -> Vec<f32> {
    if climate.len() != above.len() {
        return Vec::new();
    }
    let sea = |i: usize| above[i] < 0.0;
    let mut cover: Vec<f32> = (0..above.len())
        .map(|i| if sea(i) { ((freeze_c + edge_c - climate[i][3]) / (2.0 * edge_c)).clamp(0.0, 1.0) } else { 0.0 })
        .collect();
    for _ in 0..passes {
        // An eighth of the difference to each neighbour: symmetric, so what one cell gains the other loses.
        cover = (0..above.len())
            .map(|i| {
                let flow = |j: usize| if sea(j) { (cover[j] - cover[i]) / 8.0 } else { 0.0 };
                if sea(i) { (cover[i] + space.neighbours(i).iter().map(|n| flow(n.leaf as usize)).sum::<f32>()).clamp(0.0, 1.0) } else { 0.0 }
            })
            .collect();
    }
    // Two rings of land, so the drawing's blend between cells finds no bare land at the shore.
    let mut known: Vec<bool> = (0..above.len()).map(sea).collect();
    for _ in 0..2 {
        let ring: Vec<(usize, f32)> = (0..above.len())
            .filter(|&i| !known[i])
            .filter_map(|i| {
                let (sum, n) = space.neighbours(i).iter().map(|n| n.leaf as usize).filter(|&j| known[j]).fold((0.0, 0), |(s, n), j| (s + cover[j], n + 1));
                (n > 0).then(|| (i, sum / n as f32))
            })
            .collect();
        for (i, c) in ring {
            cover[i] = c;
            known[i] = true;
        }
    }
    cover
}

fn prepare(mut frame: Frame, topo: &crate::render::topology::Topology, glow_env: &mut Vec<f32>, gap: f32) -> Prepared {
    let elev = std::mem::take(&mut frame.elevation);
    let sea = frame.sea_level;
    // Linear light, so the GPU blends shades correctly.
    let mut linear: Vec<[f32; 3]> =
        frame.colors.iter().map(|c| [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2])]).collect();
    frame.colors = Vec::new();
    if frame.layer.is_terrain_like() {
        // The terrain shader paints the sea itself; give coastal sea cells
        // their land neighbours' colour so land colours run cleanly up to
        // the (fractal) coast instead of blending with water. Ice stays.
        let source = linear.clone();
        for i in 0..topo.len() {
            let c = source[i];
            let bright = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] > 0.45;
            if elev[i] > sea || bright {
                continue;
            }
            let (mut sum, mut n) = ([0.0f32; 3], 0.0);
            for &j in topo.neighbors(i) {
                let j = j as usize;
                if elev[j] > sea {
                    for d in 0..3 {
                        sum[d] += source[j][d];
                    }
                    n += 1.0;
                }
            }
            if n > 0.0 {
                linear[i] = [sum[0] / n, sum[1] / n, sum[2] / n];
            }
        }
    }
    // Volcanic glow envelope: lava brightens over ~half a second and
    // smoulders out over a few, instead of blinking with each frame.
    let glow = std::mem::take(&mut frame.glow);
    if glow_env.len() != glow.len() {
        *glow_env = glow;
    } else {
        let (up, down) = (1.0 - (-gap / GLOW_ATTACK_S).exp(), 1.0 - (-gap / GLOW_RELEASE_S).exp());
        for (e, &g) in glow_env.iter_mut().zip(&glow) {
            *e += (g - *e) * if g > *e { up } else { down };
        }
    }
    let terrain_colors = frame.layer.is_terrain_like().then(|| linear.clone());
    let above: Vec<f32> = elev.iter().map(|&h| h - sea).collect();
    let land: Vec<f32> = above.iter().map(|&x| x.max(0.0)).collect();
    let grad = land_gradient(&topo.space, &land);
    let relief = crate::input::camera::relief_config();
    let sea_ice = sea_ice_cover(&topo.space, &above, &frame.climate_cells, frame.ice_temp_c as f32, relief.sea_ice_edge_c, relief.sea_ice_smooth);
    let plant_rgb: Vec<[f32; 4]> = (0..above.len())
        .map(|i| match frame.plant_orders.average_rgb_for_cell(i) {
            Some(c) => [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), 1.0],
            None => [0.0; 4],
        })
        .collect();
    let extras = CellExtras {
        sea_ice,
        coast: std::mem::take(&mut frame.coast),
        life: std::mem::take(&mut frame.life_cells),
        climate: std::mem::take(&mut frame.climate_cells),
        ground: std::mem::take(&mut frame.ground_cells),
        fire: std::mem::take(&mut frame.fire_cells),
        rocks: std::mem::take(&mut frame.rock_cells),
        plant_rgb,
    };
    // Pack compact per-cell audio cues (4 bytes/cell) on the prep thread so
    // the render thread reads live forest, rain, ice and volcanic glow with
    // zero extra work on the main thread.
    frame.audio_cells = pack_audio_cells(above.len(), glow_env, &extras);
    let amp = crate::render::shore::cell_noise_amp(&topo.space, &above);
    let rough = sim_detail::detail::cell_roughness(&topo.space, &above);
    let recipe: Vec<[f32; 4]> = extras.ground.iter().map(|g| g[3]).collect();
    let cells = pack_cells(&above, &grad, &linear, glow_env, &amp, &rough, &extras);
    let regolith_m = std::mem::take(&mut frame.regolith_m);
    let top_material = std::mem::take(&mut frame.top_material);
    let sub_material = std::mem::take(&mut frame.sub_material);
    let bedding_dip_deg = std::mem::take(&mut frame.bedding_dip_deg);
    let exposure_age_yr = std::mem::take(&mut frame.exposure_age_yr);
    Prepared {
        frame,
        cells,
        new_topology: None,
        gpu_space: None,
        elevation: elev,
        sea_level: sea,
        roughness: rough,
        coast_amp: amp,
        recipe,
        regolith_m,
        top_material,
        sub_material,
        bedding_dip_deg,
        exposure_age_yr,
        terrain_colors,
    }
}

/// Quantize per-cell surface cues for the procedural audio engine:
/// `[forest_canopy, precip_norm (0..5 m/yr), ice_cover, volcanic_glow]`.
fn pack_audio_cells(n: usize, glow: &[f32], x: &CellExtras) -> Vec<[u8; 4]> {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    (0..n)
        .map(|i| {
            let life = x.life.get(i).copied().unwrap_or([0.0; 4]);
            let forest = life[1].max(life[0] * 0.35);
            let climate = x.climate.get(i).copied().unwrap_or([0.0, 0.0, 0.0, 14.0]);
            let precip = climate[2] / 5.0;
            let freeze = ((2.0 - climate[3]) / 10.0).clamp(0.0, 1.0);
            let coast_ice = x.coast.get(i).map_or(0.0, |c| c[3]);
            let ice = freeze.max(coast_ice);
            let vol = glow.get(i).copied().unwrap_or(0.0);
            [q(forest), q(precip), q(ice), q(vol)]
        })
        .collect()
}

#[cfg(test)]
mod sea_ice_tests {
    use super::sea_ice_cover;

    /// The drawn ice follows the freezing point it is given, keeps its total when smoothed, and the shore's
    /// land takes the sea's cover, not its own temperature.
    #[test]
    fn cover_follows_the_freezing_point() {
        let topo = crate::render::topology::Topology::new(4, 1);
        let space = &topo.space;
        let n = space.len();
        // Sea, but for one cold land cell; colder toward one side.
        let land = n / 2;
        let above: Vec<f32> = (0..n).map(|i| if i == land { 100.0 } else { -100.0 }).collect();
        let climate: Vec<[f32; 4]> = (0..n).map(|i| [0.0, 0.0, 0.0, if i == land { -60.0 } else { -20.0 + 40.0 * i as f32 / n as f32 }]).collect();
        let total = |freeze: f32, passes: u32| sea_ice_cover(space, &above, &climate, freeze, 1.0, passes).iter().enumerate().filter(|&(i, _)| i != land).map(|(_, c)| c).sum::<f32>();
        assert!(total(-2.0, 2) > 1.5 * total(-10.0, 2));
        let (raw, smooth) = (total(-10.0, 0), total(-10.0, 2));
        assert!((raw - smooth).abs() < 0.01 * raw, "smoothing changed the ice: {raw} to {smooth}");
        assert_eq!(sea_ice_cover(space, &above, &climate, -90.0, 1.0, 2)[land], 0.0);
    }
}
