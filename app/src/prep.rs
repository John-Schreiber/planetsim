//! The preparation stage between the simulation and the renderer.
//!
//!   sim thread ──Frame──▶ prep thread ──Prepared──▶ render thread
//!
//! The prep thread turns each simulation frame into render-ready arrays:
//! linear colours with the height code, the coastal colour fix, the
//! volcanic-glow envelope, everything expanded from cells to render vertices,
//! and normals at the relief scale the renderer last used. Each hand-off is
//! a one-slot mailbox that keeps only the newest item. The renderer only
//! ever `try_lock`s its mailbox, so it never waits on the simulation or on
//! this stage; if a frame is still being prepared, it draws the last one.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use sim::render::Layer;

use crate::refine::Refined;
use crate::simthread::Frame;

/// A simulation frame made ready for the render thread.
pub(crate) struct Prepared {
    /// The frame's small fields and its UI and flow data (cell arrays moved out).
    pub(crate) frame: Frame,
    /// Per render vertex: height above sea (m), linear colour + height code, glow.
    pub(crate) h: Vec<f32>,
    pub(crate) col: Vec<[f32; 4]>,
    pub(crate) glow: Vec<f32>,
    /// Coast weights per render vertex: (sand, rock) and (mud, ice).
    pub(crate) coast_a: Vec<[f32; 2]>,
    pub(crate) coast_b: Vec<[f32; 2]>,
    /// Smooth normals at relief scale `normals_k` (radii per metre).
    pub(crate) normals: Vec<[f32; 3]>,
    pub(crate) normals_k: f32,
    /// A new simulation mesh and render refinement, when the planet's mesh
    /// level changed (a save or scenario at another level).
    pub(crate) new_mesh: Option<(sim::mesh::Mesh, Arc<Refined>)>,
    /// Per cell, for the camera and flow particles.
    pub(crate) elevation: Vec<f32>,
    pub(crate) sea_level: f32,
}

/// Shared between the render thread and the prep and smoother threads.
pub(crate) struct PrepLink {
    /// Each frame's cell and UI data (its vertex arrays go to the smoother).
    pub(crate) prepared: Arc<Mutex<Option<Prepared>>>,
    /// Finished vertex arrays from the smoother.
    pub(crate) shown: Arc<Mutex<Option<crate::smooth::Upload>>>,
    /// Relief scale the renderer is using, as f32 bits.
    pub(crate) relief_k: Arc<AtomicU32>,
}

/// Glow envelope time constants, seconds.
const GLOW_ATTACK_S: f32 = 0.5;
const GLOW_RELEASE_S: f32 = 3.0;

pub(crate) fn spawn(mut topology: sim::mesh::Mesh, mut refined: Arc<Refined>, input: Arc<Mutex<Option<Frame>>>) -> PrepLink {
    let prepared: Arc<Mutex<Option<Prepared>>> = Arc::new(Mutex::new(None));
    let shown = Arc::new(Mutex::new(None));
    let relief_k = Arc::new(AtomicU32::new(0f32.to_bits()));
    let link = PrepLink { prepared: prepared.clone(), shown: shown.clone(), relief_k: relief_k.clone() };
    // This stage hands frames to the smoother, which passes them on.
    let to_smoother: Arc<Mutex<Option<Prepared>>> = Arc::new(Mutex::new(None));
    crate::smooth::spawn(refined.clone(), to_smoother.clone(), prepared, shown, relief_k.clone());
    let prepared = to_smoother;
    thread::spawn(move || {
        // Its own small pool, so it doesn't compete with the render thread's
        // parallel work in the global pool.
        use crate::simthread::{Background, background_pool, lower_priority};
        lower_priority(Background::Simulation);
        let pool = background_pool(2, Background::Simulation);
        let mut glow_env: Vec<f32> = Vec::new();
        let mut last = Instant::now();
        loop {
            let Some(frame) = input.lock().expect("frame slot").take() else {
                thread::sleep(Duration::from_millis(3));
                continue;
            };
            let gap = last.elapsed().as_secs_f32().clamp(0.02, 1.0);
            last = Instant::now();
            let k = f32::from_bits(relief_k.load(Ordering::Relaxed));
            let mut new_mesh = None;
            if frame.elevation.len() != topology.len() {
                (topology, refined) = crate::globe::render_mesh_for(frame.level);
                glow_env.clear();
                new_mesh = Some((topology.clone(), refined.clone()));
            }
            let mut p = pool.install(|| prepare(frame, &topology, &refined, &mut glow_env, gap, k));
            p.new_mesh = new_mesh;
            let mut slot = prepared.lock().expect("prepared slot");
            // Replacing a frame the renderer never took: keep its mesh swap,
            // or the renderer would get new-level data on the old mesh.
            if let Some(unclaimed) = slot.take()
                && p.new_mesh.is_none()
            {
                p.new_mesh = unclaimed.new_mesh;
            }
            *slot = Some(p);
        }
    });
    link
}

/// sRGB component (0–1) to linear, which is what vertex colours expect.
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Height code for the globe shader: 0.5 at the coast, 1 at 6 km up, 0 at
/// 6 km down.
fn height_code(h: f32, sea: f32) -> f32 {
    0.5 + 0.5 * ((h - sea) / 6000.0).clamp(-1.0, 1.0)
}

fn prepare(
    mut frame: Frame,
    topo: &sim::mesh::Mesh,
    refined: &Refined,
    glow_env: &mut Vec<f32>,
    gap: f32,
    k: f32,
) -> Prepared {
    let elev = std::mem::take(&mut frame.elevation);
    let sea = frame.sea_level;
    // Blend in linear light so in-between shades are right; alpha carries
    // the height code for the terrain shader.
    let mut linear: Vec<[f32; 4]> = frame
        .colors
        .iter()
        .zip(&elev)
        .map(|(c, &h)| [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), height_code(h, sea)])
        .collect();
    frame.colors = Vec::new();
    if frame.layer == Layer::Terrain {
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
                linear[i] = [sum[0] / n, sum[1] / n, sum[2] / n, c[3]];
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
    let h: Vec<f32> = refined.blend(|i| [(elev[i] - sea).max(0.0)]).into_iter().map(|x| x[0]).collect();
    let col = refined.blend(|i| linear[i]);
    let env = &*glow_env;
    let glow: Vec<f32> = refined.blend(|i| [env[i]]).into_iter().map(|x| x[0]).collect();
    let coast = std::mem::take(&mut frame.coast);
    let (coast_a, coast_b) = if coast.len() == topo.len() {
        let w = refined.blend(|i| coast[i]);
        (w.iter().map(|c| [c[0], c[1]]).collect(), w.iter().map(|c| [c[2], c[3]]).collect())
    } else {
        (vec![[0.0; 2]; refined.dir.len()], vec![[0.0; 2]; refined.dir.len()])
    };
    let positions = refined.positions(&h, k);
    let normals = refined.normals(&positions);
    Prepared { frame, h, col, glow, coast_a, coast_b, normals, normals_k: k, new_mesh: None, elevation: elev, sea_level: sea }
}
