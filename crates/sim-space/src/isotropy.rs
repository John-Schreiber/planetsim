//! The isotropy measurement (`docs/sim-space.md` §9): do routes over
//! jittered samples run the way the terrain slopes, or snap to the grid's
//! axes and diagonals?
//!
//! A uniform tree at level 7; the central 64 × 64 cells of face 0, with
//! samples projected to the face's gnomonic plane (distortion of a few per
//! cent). Heights are a tilted plane plus hashed noise of 0.05 cell sizes.
//! Two routers over [`Space::touching`] neighbours: steepest descent
//! (D8-like, 25 steps) and multiple flow directions (Freeman, slope^1.1)
//! to sinks on a circle 20 cells out. The error is the angle between the
//! route (or the flux centroid) and the slope's direction. Run by
//! `tests/isotropy.rs` and `cargo ex`-style by the `isotropy` example.

use sim_core::dmath::DetMath;
use sim_core::geom::dot;

use crate::config::SpaceConfig;
use crate::cube::{self, FACES};
use crate::sample::hash2;
use crate::space::Space;

/// The router.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Steepest,
    Mfd,
}

/// One route's result.
#[derive(Clone, Copy, Debug)]
pub struct Trial {
    pub method: Method,
    pub jitter: f64,
    pub theta_deg: f64,
    pub seed: u64,
    /// Route direction minus slope direction, degrees in (−180, 180].
    pub error_deg: f64,
    /// Circular spread of the flux at the sinks, degrees (MFD only).
    pub spread_deg: f64,
}

/// A summary row: per method and jitter.
#[derive(Clone, Copy, Debug)]
pub struct Summary {
    pub method: Method,
    pub jitter: f64,
    pub mean_abs_deg: f64,
    pub max_abs_deg: f64,
    pub mean_spread_deg: f64,
}

const LEVEL: u8 = 7;
const STEPS: usize = 25;
const SINK_CELLS: f64 = 20.0;
const NOISE: f64 = 0.05;

fn wrap(mut d: f64) -> f64 {
    while d > 180.0 {
        d -= 360.0;
    }
    while d <= -180.0 {
        d += 360.0;
    }
    d
}

struct Region {
    /// Leaf index, plane position, noise, touching (region-local indices).
    leaf: Vec<usize>,
    pos: Vec<(f64, f64)>,
    noise: Vec<f64>,
    touch: Vec<Vec<usize>>,
    start: usize,
    cell: f64,
}

fn region(space: &Space, seed: u64) -> Region {
    let n = 1u32 << LEVEL;
    let (lo, hi) = (n / 4, 3 * n / 4);
    let (nrm, r, u) = FACES[0];
    let cell = cube::warp(0.5 + 1.0 / n as f64) - cube::warp(0.5);
    let leaf: Vec<usize> = (0..space.len())
        .filter(|&i| {
            let (f, _, ix, iy) = space.key(i).tile();
            f == 0 && (lo..hi).contains(&ix) && (lo..hi).contains(&iy)
        })
        .collect();
    let local = |i: usize| leaf.binary_search(&i).ok();
    let pos = leaf
        .iter()
        .map(|&i| {
            let d = space.sample_pos(i);
            let dn = dot(d, nrm);
            (dot(d, r) / dn, dot(d, u) / dn)
        })
        .collect();
    let noise = leaf.iter().map(|&i| (hash2(seed ^ 0x006e_6f69_7365, space.key(i)).0 * 2.0 - 1.0) * NOISE * cell).collect();
    let touch = leaf.iter().map(|&i| space.touching(i).into_iter().filter_map(|j| local(j as usize)).collect()).collect();
    let start = local(space.locate([1.0, 0.0, 0.0])).expect("centre is in the region");
    Region { leaf, pos, noise, touch, start, cell }
}

fn route(g: &Region, theta: f64, method: Method) -> (f64, f64) {
    let (s, c) = theta.sin_cos_d();
    let h: Vec<f64> = g.pos.iter().zip(&g.noise).map(|(&(x, y), &e)| -(x * c + y * s) + e).collect();
    let dist = |a: usize, b: usize| {
        let (dx, dy) = (g.pos[b].0 - g.pos[a].0, g.pos[b].1 - g.pos[a].1);
        (dx * dx + dy * dy).sqrt()
    };
    let p0 = g.pos[g.start];
    match method {
        Method::Steepest => {
            let mut cur = g.start;
            for _ in 0..STEPS {
                let mut best = None;
                let mut best_slope = 0.0;
                for &j in &g.touch[cur] {
                    let slope = (h[cur] - h[j]) / dist(cur, j);
                    if slope > best_slope {
                        best_slope = slope;
                        best = Some(j);
                    }
                }
                match best {
                    Some(j) => cur = j,
                    None => break,
                }
            }
            let (dx, dy) = (g.pos[cur].0 - p0.0, g.pos[cur].1 - p0.1);
            (wrap(dy.atan2_d(dx).to_degrees() - theta.to_degrees()), 0.0)
        }
        Method::Mfd => {
            let far = SINK_CELLS * g.cell;
            let sink = |i: usize| dist(g.start, i) > far;
            let mut order: Vec<usize> = (0..g.leaf.len()).collect();
            order.sort_by(|&a, &b| h[b].total_cmp(&h[a]).then(a.cmp(&b)));
            let mut flux = vec![0.0; g.leaf.len()];
            flux[g.start] = 1.0;
            let mut sinks = vec![0.0; g.leaf.len()];
            for &i in &order {
                if flux[i] == 0.0 {
                    continue;
                }
                if sink(i) {
                    sinks[i] = flux[i];
                    continue;
                }
                let lower: Vec<(usize, f64)> = g.touch[i]
                    .iter()
                    .filter_map(|&j| {
                        let slope = (h[i] - h[j]) / dist(i, j);
                        (slope > 0.0).then(|| (j, slope.powf_d(1.1)))
                    })
                    .collect();
                let total: f64 = lower.iter().map(|(_, w)| w).sum();
                if total <= 0.0 {
                    sinks[i] = flux[i];
                    continue;
                }
                for (j, w) in lower {
                    flux[j] += flux[i] * w / total;
                }
            }
            let (mut cx, mut cy, mut ux, mut uy, mut tot) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for (i, &f) in sinks.iter().enumerate() {
                if f == 0.0 {
                    continue;
                }
                let (dx, dy) = (g.pos[i].0 - p0.0, g.pos[i].1 - p0.1);
                let l = (dx * dx + dy * dy).sqrt().max(1e-300);
                cx += f * dx;
                cy += f * dy;
                ux += f * dx / l;
                uy += f * dy / l;
                tot += f;
            }
            let rbar = ((ux * ux + uy * uy).sqrt() / tot).min(1.0);
            let spread = (-2.0 * rbar.max(1e-300).ln_d()).sqrt().to_degrees();
            (wrap(cy.atan2_d(cx).to_degrees() - theta.to_degrees()), spread)
        }
    }
}

/// Every trial of the sweep: θ from 0° to 87° in 3° steps, each jitter,
/// each seed, both methods.
pub fn sweep(jitters: &[f64], seeds: &[u64]) -> Vec<Trial> {
    let mut out = Vec::new();
    for &jitter in jitters {
        for &seed in seeds {
            let space = Space::uniform(LEVEL, seed, &SpaceConfig::default().with_jitter(jitter));
            let g = region(&space, seed);
            for k in 0..30 {
                let theta_deg = 3.0 * k as f64;
                for method in [Method::Steepest, Method::Mfd] {
                    let (error_deg, spread_deg) = route(&g, theta_deg.to_radians(), method);
                    out.push(Trial { method, jitter, theta_deg, seed, error_deg, spread_deg });
                }
            }
        }
    }
    out
}

/// Mean and largest |error| per method and jitter.
pub fn summarise(trials: &[Trial]) -> Vec<Summary> {
    let mut rows: Vec<Summary> = Vec::new();
    for t in trials {
        if !rows.iter().any(|r| r.method == t.method && r.jitter == t.jitter) {
            let these: Vec<&Trial> = trials.iter().filter(|u| u.method == t.method && u.jitter == t.jitter).collect();
            let n = these.len() as f64;
            rows.push(Summary {
                method: t.method,
                jitter: t.jitter,
                mean_abs_deg: these.iter().map(|u| u.error_deg.abs()).sum::<f64>() / n,
                max_abs_deg: these.iter().map(|u| u.error_deg.abs()).fold(0.0, f64::max),
                mean_spread_deg: these.iter().map(|u| u.spread_deg).sum::<f64>() / n,
            });
        }
    }
    rows
}

/// The summary as a Markdown table.
pub fn table(rows: &[Summary]) -> String {
    let mut s = String::from("| method | jitter | mean abs error (deg) | max abs error (deg) | mean spread (deg) |\n|---|---|---|---|---|\n");
    for r in rows {
        let m = match r.method {
            Method::Steepest => "steepest descent",
            Method::Mfd => "MFD (Freeman 1.1)",
        };
        s += &format!("| {m} | {:.2} | {:.2} | {:.2} | {:.1} |\n", r.jitter, r.mean_abs_deg, r.max_abs_deg, r.mean_spread_deg);
    }
    s
}
