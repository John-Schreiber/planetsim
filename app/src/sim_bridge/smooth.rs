//! Smoothing between simulation frames, on its own thread.
//!
//!   prep ──Prepared──▶ smoother ──Upload──▶ render thread (GPU buffer + blend)
//!                         └──────Prepared (cell data, UI)──▶ render thread
//!
//! The simulation changes the surface in bursts: plates move once per
//! tectonic step (1 Myr, every tenth step), then isostasy settles the land
//! over the next few steps. Shown frame by frame, landforms jump, settle,
//! and jump again on that beat, however smoothly the frames are blended.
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
//! The blending itself happens on the GPU. Keyframes are packed per cell
//! (see `prep::pack_cells`) into slots of one storage buffer, uploaded only
//! when the set of keyframes changes; every display frame the smoother just
//! hands over which slots to blend and with what weights.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use sim::render::Layer;

use crate::sim_bridge::prep::{CELL_WORDS, Prepared};

/// Keyframe slots in the GPU buffer: the four a segment blends, plus one
/// arriving.
pub(crate) const SLOTS: usize = 5;

/// What the render thread needs this display frame.
pub(crate) struct Upload {
    /// The whole slot buffer (`SLOTS` × cells × `CELL_WORDS` words), when
    /// the keyframes changed since the last one; `None` to keep the last.
    pub(crate) cells: Option<Vec<u32>>,
    /// Cells per slot (to match against the current mesh).
    pub(crate) n_cells: u32,
    /// Slots of keyframes j − 2 … j + 1 and their weights.
    pub(crate) slots: [u32; 4],
    pub(crate) weights: [f32; 4],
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
/// Time between blend updates: once per 60 fps display frame.
const TICK: Duration = Duration::from_micros(16_667);

/// A keyframe: simulation time (Myr), its running id (its slot is `id %
/// SLOTS`), and its packed cells.
struct Key {
    t: f64,
    id: u64,
    cells: Vec<u32>,
}

/// Keyframes one burst period apart and a playback clock running behind
/// them, following a minimum-jerk path between keyframes (see
/// [`min_jerk_weights`]).
#[derive(Default)]
struct Playback {
    /// Oldest first; at most `SLOTS` (the segment being shown, the two
    /// before it for its starting speed and acceleration, and a newer one
    /// arriving).
    keys: VecDeque<Key>,
    next_id: u64,
    n_cells: usize,
    /// Keyframe period, Myr.
    period: f64,
    layer: Option<Layer>,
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
    /// The keyframes changed since the last upload (the buffer must go up).
    keys_changed: bool,
}

impl Playback {
    fn add_key(&mut self, t: f64, cells: Vec<u32>) {
        self.keys.push_back(Key { t, id: self.next_id, cells });
        self.next_id += 1;
        while self.keys.len() > SLOTS {
            self.keys.pop_front();
        }
        self.keys_changed = true;
    }

    /// Take in a frame's cell data. Returns whether playback started over
    /// from it (so older frames still waiting to be shown are stale).
    fn push(&mut self, p: &mut Prepared) -> bool {
        let f = &p.frame;
        let (t, period, layer, paused) = (f.time_myr, f.burst_myr.max(1e-9), f.layer, f.paused);
        let cells = std::mem::take(&mut p.cells);
        let n_cells = cells.len() / CELL_WORDS;
        let continues =
            n_cells == self.n_cells && self.layer == Some(layer) && !paused && t >= self.newest && self.period == period;
        if !continues || self.keys.is_empty() {
            // First frame, a new mesh, a layer switch, paused (edits show at
            // once), or time went backwards (a restart or a load): start over
            // from this frame.
            *self = Playback {
                n_cells,
                period,
                layer: Some(layer),
                clock: t,
                newest: t,
                next_id: self.next_id,
                ..Playback::default()
            };
            self.add_key(t, cells);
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
        let last = self.keys.back().expect("has a keyframe").t;
        if (t / period).floor() > (last / period).floor() {
            self.add_key(t, cells);
        }
        false
    }

    /// Advance the playback clock to now and return what to show.
    fn tick(&mut self) -> Option<Upload> {
        let now = Instant::now();
        let dt = self.ticked.map_or(0.0, |t| (now - t).as_secs_f64().min(0.25));
        self.ticked = Some(now);
        let last_key = self.keys.back()?.t;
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
        self.clock = self.clock.min(last_key).max(self.keys[0].t);
        let n = self.keys.len();
        let slot = |k: &Key| (k.id % SLOTS as u64) as u32;
        let (slots, weights) = if n == 1 {
            ([slot(&self.keys[0]); 4], [0.0, 0.0, 0.0, 1.0])
        } else {
            // Segment from keyframe j to j + 1 containing the clock.
            let j = (0..n - 1).rev().find(|&j| self.keys[j].t <= self.clock).unwrap_or(0);
            let (k0, k1) = (&self.keys[j], &self.keys[j + 1]);
            let s = (((self.clock - k0.t) / (k1.t - k0.t).max(1e-12)) as f32).clamp(0.0, 1.0);
            let w = min_jerk_weights(s, j >= 1, j >= 2);
            let at = |d: usize| if j >= d { slot(&self.keys[j - d]) } else { slot(k0) };
            ([at(2), at(1), slot(k0), slot(k1)], w)
        };
        let cells = std::mem::take(&mut self.keys_changed).then(|| {
            let per = self.n_cells * CELL_WORDS;
            let mut buf = vec![0u32; SLOTS * per];
            for k in &self.keys {
                let s = (k.id % SLOTS as u64) as usize;
                buf[s * per..(s + 1) * per].copy_from_slice(&k.cells);
            }
            buf
        });
        Some(Upload { cells, n_cells: self.n_cells as u32, slots, weights })
    }
}

/// `newer` replaces `older`, which is dropped: keep a mesh swap it carried
/// that `newer` lacks (or the renderer would get new-level data on the old
/// mesh).
fn carry(mut older: Prepared, newer: &mut Prepared) {
    if newer.new_mesh.is_none() {
        newer.new_mesh = older.new_mesh.take();
    }
}

/// Start the smoother. It takes prepared frames from `input`, forwards their
/// remaining (non-cell) data to `forward` as playback reaches them, and
/// posts keyframes and blend weights to `shown`.
pub(crate) fn spawn(input: Arc<Mutex<Option<Prepared>>>, forward: Arc<Mutex<Option<Prepared>>>, shown: Arc<Mutex<Option<Upload>>>) {
    thread::spawn(move || {
        let mut playback = Playback::default();
        // Frames whose cell and UI data wait for playback to reach them.
        let mut waiting: VecDeque<Prepared> = VecDeque::new();
        let mut next = Instant::now();
        loop {
            if let Some(mut p) = input.lock().expect("smoother input").take() {
                if playback.push(&mut p) {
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
            next = (next + TICK).max(now);
            if let Some(mut up) = playback.tick() {
                let mut slot = shown.lock().expect("upload slot");
                // Replacing an upload the renderer never took: keep its
                // keyframe buffer if this one has none.
                if up.cells.is_none()
                    && let Some(old) = slot.take()
                {
                    up.cells = old.cells;
                }
                *slot = Some(up);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::min_jerk_weights;

    /// The weights sum to 1 but reach below 0, so a blend of 0–1 keyframe
    /// values can leave 0–1: the vertex shader clamps them (a negative
    /// terrain age made `sqrt(age)` NaN, the black hexagons of 2026-12-12).
    #[test]
    fn min_jerk_blends_overshoot_the_unit_range() {
        let mut lowest = f32::MAX;
        for k in 0..=20 {
            let w = min_jerk_weights(k as f32 / 20.0, true, true);
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5);
            // A value that was 1 two and one keyframes back and 0 since.
            for keys in [[1.0, 1.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]] {
                lowest = lowest.min((0..4).map(|i| w[i] * keys[i]).sum());
            }
        }
        assert!(lowest < -0.01, "lowest blend {lowest}");
    }
}
