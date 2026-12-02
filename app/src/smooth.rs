//! Smoothing between simulation frames, on its own thread.
//!
//!   prep ──Prepared──▶ smoother ──Upload──▶ render thread
//!                         └──────Prepared (cell data, UI)──▶ render thread
//!
//! The simulation changes the surface in bursts: plates move once per
//! tectonic step (1 Myr, every tenth step), then isostasy settles the land
//! over the next few steps; climate, life and coasts update every fifth step.
//! Shown frame by frame, landforms jump, settle, and jump again on that beat,
//! however smoothly the frames are blended.
//!
//! So the smoother plays the simulation back one burst period behind it,
//! through keyframes one period apart: the first frame at or past each
//! period boundary, so every keyframe sits at the same point of the cycle.
//! Between keyframes the surface follows a minimum-jerk path (a quintic
//! that matches speed and acceleration at each keyframe), so the rate of
//! change, and how it changes, carry smoothly through every burst. The
//! playback clock runs at the simulation's measured pace. The cost is about
//! one burst period of delay.
//!
//! Each display frame it builds a finished mesh (positions at the current
//! relief scale, colours, normals, coast weights, glow) so the render thread
//! only swaps it in. It is a render-world-only mesh, so Bevy moves it to the
//! GPU side instead of copying it on the main thread; building it there, or
//! editing meshes in place, made upload frames miss vsync.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, Mesh, PrimitiveTopology};
use rayon::prelude::*;
use sim::render::Layer;

use crate::prep::Prepared;
use crate::refine::Refined;

/// A finished globe mesh for one upload.
pub(crate) struct Upload {
    pub(crate) globe: Mesh,
    /// Render vertices (to match against the current render mesh).
    pub(crate) verts: usize,
    /// Relief scale the positions were made at (radii per metre).
    pub(crate) k: f32,
}

/// Per-render-vertex data of one frame (or a weighted sum of frames).
#[derive(Default, Clone)]
struct Attrs {
    h: Vec<f32>,
    col: Vec<[f32; 4]>,
    glow: Vec<f32>,
    normals: Vec<[f32; 3]>,
    /// Coast weights (sand, rock), (mud, ice).
    coast_a: Vec<[f32; 2]>,
    coast_b: Vec<[f32; 2]>,
}

trait Elem: Copy + Default + Send + Sync {
    fn add_scaled(&mut self, o: Self, w: f32);
}

impl Elem for f32 {
    fn add_scaled(&mut self, o: f32, w: f32) {
        *self += o * w;
    }
}

impl<const N: usize> Elem for [f32; N]
where
    [f32; N]: Default,
{
    fn add_scaled(&mut self, o: Self, w: f32) {
        for k in 0..N {
            self[k] += o[k] * w;
        }
    }
}

fn add_scaled_vec<T: Elem>(x: &mut [T], o: &[T], w: f32) {
    x.par_iter_mut().zip(o).for_each(|(x, &o)| x.add_scaled(o, w));
}

fn scaled_vec<T: Elem>(o: &[T], w: f32) -> Vec<T> {
    o.par_iter()
        .map(|&o| {
            let mut x = T::default();
            x.add_scaled(o, w);
            x
        })
        .collect()
}

impl Attrs {
    /// `w × self`.
    fn scaled(&self, w: f32) -> Attrs {
        Attrs {
            h: scaled_vec(&self.h, w),
            col: scaled_vec(&self.col, w),
            glow: scaled_vec(&self.glow, w),
            normals: scaled_vec(&self.normals, w),
            coast_a: scaled_vec(&self.coast_a, w),
            coast_b: scaled_vec(&self.coast_b, w),
        }
    }

    /// `self += w × o`.
    fn add_scaled(&mut self, o: &Attrs, w: f32) {
        add_scaled_vec(&mut self.h, &o.h, w);
        add_scaled_vec(&mut self.col, &o.col, w);
        add_scaled_vec(&mut self.glow, &o.glow, w);
        add_scaled_vec(&mut self.normals, &o.normals, w);
        add_scaled_vec(&mut self.coast_a, &o.coast_a, w);
        add_scaled_vec(&mut self.coast_b, &o.coast_b, w);
    }
}

fn unit(n: [f32; 3]) -> [f32; 3] {
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-20);
    n.map(|c| c / l)
}

/// Weights on keyframes `j − 2, j − 1, j, j + 1` for the point `s` (0–1) of
/// the way from `j` to `j + 1` on a minimum-jerk path: the quintic that
/// matches position, speed and acceleration at both ends. Speed at a
/// keyframe is its change from the one before; acceleration is the change
/// in that. Each keyframe's speed and acceleration are the same for the
/// segments on either side, so the path is smooth through two derivatives,
/// and they look only backwards, so the segment needs nothing beyond `j + 1`.
/// Without the earlier keyframes (just after a restart) speed or
/// acceleration there is taken as zero.
fn min_jerk_weights(s: f32, has_prev: bool, has_prev2: bool) -> [f32; 4] {
    let (s3, s4, s5) = (s * s * s, s * s * s * s, s * s * s * s * s);
    // Quintic Hermite basis: start position, speed, acceleration; end
    // acceleration, speed, position.
    let h0 = 1.0 - 10.0 * s3 + 15.0 * s4 - 6.0 * s5;
    let h1 = s - 6.0 * s3 + 8.0 * s4 - 3.0 * s5;
    let h2 = 0.5 * s * s - 1.5 * s3 + 1.5 * s4 - 0.5 * s5;
    let h3 = 0.5 * s3 - s4 + 0.5 * s5;
    let h4 = -4.0 * s3 + 7.0 * s4 - 3.0 * s5;
    let h5 = 10.0 * s3 - 15.0 * s4 + 6.0 * s5;
    // With A, B, C, D the keyframes j − 2 … j + 1:
    //   start speed C − B, start acceleration C − 2B + A,
    //   end speed D − C, end acceleration D − 2C + B.
    let mut w = [0.0f32; 4];
    w[2] += h0;
    w[3] += h5;
    w[3] += h4;
    w[2] -= h4;
    if has_prev {
        w[2] += h1;
        w[1] -= h1;
        w[3] += h3;
        w[2] -= 2.0 * h3;
        w[1] += h3;
    }
    if has_prev2 {
        w[2] += h2;
        w[1] -= 2.0 * h2;
        w[0] += h2;
    }
    w
}

/// Playback runs this many frame spacings behind the newest keyframe's
/// period, for margin against uneven arrivals: the curve between two
/// keyframes needs the later one to have arrived.
const MARGIN_FRAMES: f64 = 2.0;
/// Time to pull the playback clock back onto its lag, seconds. Slow enough
/// that corrections don't read as speed changes.
const CATCH_UP_S: f64 = 1.5;
/// Span of recent arrivals the simulation's pace is measured over, seconds.
const PACE_WINDOW_S: f64 = 1.5;
/// Time between uploads: once per 60 fps display frame.
const UPLOAD_INTERVAL: Duration = Duration::from_micros(16_667);

/// Keyframes one burst period apart and a playback clock running behind
/// them, following a minimum-jerk path between keyframes (see
/// [`min_jerk_weights`]).
#[derive(Default)]
struct Playback {
    /// (simulation time in Myr, frame), oldest first; at most five (the
    /// segment being shown, the two before it for its starting speed and
    /// acceleration, and a newer one arriving).
    keys: VecDeque<(f64, Attrs)>,
    /// Keyframe period, Myr.
    period: f64,
    layer: Option<Layer>,
    /// Relief scale the keyframes' normals were made for.
    normals_k: f32,
    /// Simulation time being shown, Myr.
    clock: f64,
    /// Newest frame's simulation time, Myr.
    newest: f64,
    /// Pace of the simulation, Myr per wall second, over recent arrivals.
    pace: f64,
    /// Recent arrivals: (wall time, simulation time), oldest first.
    arrivals: VecDeque<(Instant, f64)>,
    /// Typical simulation time between frames, Myr (smoothed).
    spacing: f64,
    ticked: Option<Instant>,
    /// Something changed since the last upload.
    dirty: bool,
}

impl Playback {
    /// Take in a frame's vertex data. Returns whether playback started over
    /// from it (so older frames still waiting to be shown are stale).
    fn push(&mut self, p: &mut Prepared) -> bool {
        let f = &p.frame;
        let (t, period, layer, paused) = (f.time_myr, f.burst_myr.max(1e-9), f.layer, f.paused);
        let incoming = Attrs {
            h: std::mem::take(&mut p.h),
            col: std::mem::take(&mut p.col),
            glow: std::mem::take(&mut p.glow),
            normals: std::mem::take(&mut p.normals),
            coast_a: std::mem::take(&mut p.coast_a),
            coast_b: std::mem::take(&mut p.coast_b),
        };
        let same_mesh = self.keys.back().is_some_and(|k| k.1.h.len() == incoming.h.len());
        let same_k = (self.normals_k / p.normals_k.max(1e-12) - 1.0).abs() < 0.03;
        let continues = same_mesh && self.layer == Some(layer) && !paused && t >= self.newest && self.period == period;
        self.normals_k = p.normals_k;
        if !continues {
            // First frame, a new mesh, a layer switch, paused (edits show at
            // once), or time went backwards (a restart or a load): start over
            // from this frame.
            *self = Playback {
                period,
                layer: Some(layer),
                normals_k: p.normals_k,
                clock: t,
                newest: t,
                dirty: true,
                ..Playback::default()
            };
            self.keys.push_back((t, incoming));
            return true;
        }
        if t > self.newest {
            let now = Instant::now();
            // Pace over the last stretch of arrivals: any one gap jitters by
            // tens of milliseconds, which would wobble the playback.
            self.arrivals.push_back((now, t));
            while self.arrivals.len() > 2 && (now - self.arrivals[0].0).as_secs_f64() > PACE_WINDOW_S {
                self.arrivals.pop_front();
            }
            if let (Some(&(w0, t0)), true) = (self.arrivals.front(), self.arrivals.len() >= 2) {
                self.pace = (t - t0) / (now - w0).as_secs_f64().max(1e-3);
            }
            let gap = t - self.newest;
            self.spacing = if self.spacing > 0.0 { self.spacing + 0.2 * (gap - self.spacing) } else { gap };
            self.newest = t;
        }
        // The first frame at or past each period boundary is a keyframe, so
        // every keyframe sits at the same point of the burst cycle.
        let last = self.keys.back().expect("has a keyframe").0;
        if (t / period).floor() > (last / period).floor() {
            self.keys.push_back((t, incoming));
            while self.keys.len() > 5 {
                self.keys.pop_front();
            }
            self.dirty = true;
        }
        if !same_k {
            // Normals made at another relief scale don't blend; the next
            // keyframe brings matching ones.
            self.dirty = true;
        }
        false
    }

    /// Advance the playback clock to now and return the surface to show, or
    /// `None` when nothing has changed since the last one.
    fn tick(&mut self) -> Option<Attrs> {
        let now = Instant::now();
        let dt = self.ticked.map_or(0.0, |t| (now - t).as_secs_f64().min(0.25));
        self.ticked = Some(now);
        let last_key = self.keys.back()?.0;
        let before = self.clock;
        if self.spacing > 0.0 && self.pace > 0.0 {
            // Run at the simulation's pace, easing toward the target lag:
            // one period plus a margin behind where the simulation is now
            // (the newest frame carried forward at its pace; the newest
            // frame itself jumps a frame at a time and would wobble the
            // speed).
            let since = self.arrivals.back().map_or(0.0, |(at, _)| (now - *at).as_secs_f64());
            let sim_now = self.newest + self.pace * since.min(2.0 * self.spacing / self.pace);
            let target = sim_now - self.period - MARGIN_FRAMES * self.spacing;
            self.clock += self.pace * dt;
            self.clock += (target - self.clock) * (1.0 - (-dt / CATCH_UP_S).exp());
        }
        // Never past the newest keyframe: the curve needs both ends.
        self.clock = self.clock.min(last_key).max(self.keys[0].0);
        if self.clock == before && !std::mem::take(&mut self.dirty) {
            return None;
        }
        self.dirty = false;
        let n = self.keys.len();
        // Segment from keyframe j to j + 1 containing the clock.
        let j = (0..n - 1).rev().find(|&j| self.keys[j].0 <= self.clock).unwrap_or(0);
        let mut shown = if n == 1 {
            self.keys[0].1.clone()
        } else {
            let (k0, k1) = (&self.keys[j], &self.keys[j + 1]);
            let s = (((self.clock - k0.0) / (k1.0 - k0.0).max(1e-12)) as f32).clamp(0.0, 1.0);
            // Weights on keyframes j − 2 … j + 1, then the weighted sum.
            let w = min_jerk_weights(s, j >= 1, j >= 2);
            let mut out = k1.1.scaled(w[3]);
            out.add_scaled(&k0.1, w[2]);
            for (d, wd) in [(1, w[1]), (2, w[0])] {
                if wd != 0.0 {
                    out.add_scaled(&self.keys[j - d].1, wd);
                }
            }
            out
        };
        shown.normals.par_iter_mut().for_each(|n| *n = unit(*n));
        Some(shown)
    }

    fn upload(&self, shown: &Attrs, refined: &Refined, k: f32) -> Upload {
        let positions = refined.positions(&shown.h, k);
        // Prepared normals fit if they were made at (about) this relief scale.
        let fits = (self.normals_k / k.max(1e-12) - 1.0).abs() < 0.03;
        let normals = if fits { shown.normals.clone() } else { refined.normals(&positions) };
        // The second coast slot carries ice-coast weight minus volcanic glow:
        // the shader reads positive as ice, negative as glow (lava and ice
        // shores don't share a vertex). A separate glow mesh would double
        // every upload.
        let coast_b: Vec<[f32; 2]> =
            shown.coast_b.par_iter().zip(&shown.glow).map(|(c, &g)| [c[0], c[1].max(0.0) - g.clamp(0.0, 1.0)]).collect();
        let verts = positions.len();
        let mut globe = render_only_mesh(refined);
        globe.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        globe.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        globe.insert_attribute(Mesh::ATTRIBUTE_COLOR, shown.col.clone());
        // Coast weights ride in the UV slots (the globe shader reads them).
        globe.insert_attribute(Mesh::ATTRIBUTE_UV_0, shown.coast_a.clone());
        globe.insert_attribute(Mesh::ATTRIBUTE_UV_1, coast_b);
        Upload { globe, verts, k }
    }
}

/// An empty triangle mesh over `refined` that lives only in the render world.
fn render_only_mesh(refined: &Refined) -> Mesh {
    let indices: Vec<u32> = refined.tris.par_iter().flat_map_iter(|t| t.iter().copied()).collect();
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// `newer` replaces `older`, which is dropped: keep what it carried that
/// `newer` lacks, a mesh swap (or the renderer would get new-level data on
/// the old mesh) and a tree-of-life image.
fn carry(mut older: Prepared, newer: &mut Prepared) {
    if newer.new_mesh.is_none() {
        newer.new_mesh = older.new_mesh.take();
    }
    if newer.frame.tree.is_none() {
        newer.frame.tree = older.frame.tree.take();
    }
}

/// Start the smoother. It takes prepared frames from `input`, forwards their
/// remaining (non-vertex) data to `forward` as playback reaches them, and
/// posts uploads to `shown`.
pub(crate) fn spawn(
    mut refined: Arc<Refined>,
    input: Arc<Mutex<Option<Prepared>>>,
    forward: Arc<Mutex<Option<Prepared>>>,
    shown: Arc<Mutex<Option<Upload>>>,
    relief_k: Arc<AtomicU32>,
) {
    thread::spawn(move || {
        // Normal priority (it paces what is on screen), in its own pool so it
        // doesn't queue behind the render thread's parallel work.
        let pool = rayon::ThreadPoolBuilder::new().num_threads(3).build().expect("smoother pool");
        let mut playback = Playback::default();
        // Frames whose cell and UI data wait for playback to reach them.
        let mut waiting: VecDeque<Prepared> = VecDeque::new();
        let mut uploaded_k = f32::NAN;
        let mut next = Instant::now();
        loop {
            if let Some(mut p) = input.lock().expect("smoother input").take() {
                if let Some((_, r)) = &p.new_mesh {
                    refined = r.clone();
                    playback = Playback::default();
                }
                if pool.install(|| playback.push(&mut p)) {
                    // Started over: frames still waiting are from before.
                    // Keep a mesh swap or tree image they carried.
                    for old in waiting.drain(..) {
                        carry(old, &mut p);
                    }
                }
                waiting.push_back(p);
            }
            // Pass on each frame's cell and UI data once playback reaches
            // it, so the panels, flow particles and camera ground match the
            // globe.
            let mut due = None;
            while waiting.front().is_some_and(|w| w.frame.time_myr <= playback.clock) {
                let mut p = waiting.pop_front().expect("checked");
                if let Some(old) = due.take() {
                    carry(old, &mut p);
                }
                due = Some(p);
            }
            if let Some(mut p) = due {
                let mut slot = forward.lock().expect("prepared slot");
                // Replacing a frame the renderer never took.
                if let Some(old) = slot.take() {
                    carry(old, &mut p);
                }
                *slot = Some(p);
            }
            let now = Instant::now();
            if now < next {
                thread::sleep((next - now).min(Duration::from_millis(2)));
                continue;
            }
            next = (next + UPLOAD_INTERVAL).max(now);
            let k = f32::from_bits(relief_k.load(Ordering::Relaxed));
            let rescaled = !((k / uploaded_k - 1.0).abs() < 1e-3);
            if rescaled {
                playback.dirty = true;
            }
            let up = pool.install(|| playback.tick().map(|a| playback.upload(&a, &refined, k)));
            if let Some(up) = up {
                uploaded_k = k;
                *shown.lock().expect("upload slot") = Some(up);
            }
        }
    });
}
