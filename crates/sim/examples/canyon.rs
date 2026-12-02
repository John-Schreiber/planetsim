//! A canyon from first principles: a big river crossing a slowly rising
//! plateau of layered rock, over a metamorphic basement.
//!
//! Prototype of the focus patch's local geomorphology
//! (docs/rendering-and-lod.md). It runs on its own regular grid and nothing in
//! the game depends on it.
//!
//!   cargo run --release -p sim --example canyon -- [size] [myr] [seed]
//!
//! Defaults: a 512² grid at 100 m (51 km square), 6 Myr, seed 1.
//!
//! Processes, each step:
//! - uplift of everything but the outlet;
//! - flow routing (priority flood, steepest descent), with a large river
//!   entering at the upstream edge;
//! - implicit stream-power incision, E = K·k(rock)·Q^m·S, where k depends on
//!   the rock at the riverbed;
//! - slope limits that depend on *every layer a slope cuts through*: a slope
//!   needs Σ dz / Sc(rock) of horizontal room, so a strong cap can stand as a
//!   cliff only as high as itself above a weak shale;
//! - cliff retreat, E = v(rock)·S (a step moving sideways at v), so weak
//!   layers retreat faster than the strong ones above them and leave
//!   platforms;
//! - diffusion, faster on shales.
//!
//! The rock is a fixed 3D function in the rock's own frame (it rises with the
//! uplift): flat-lying strata over an angular unconformity, a tilted older
//! sequence, then schist cut by granite.
//!
//! Writes out/canyon_view_XX.png (a perspective view every Myr),
//! out/canyon_section_XX.png (a cross-section through the rocks) and
//! out/canyon_map.png.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::f64::consts::PI;
use std::time::Instant;

use rayon::prelude::*;
use sim::dmath::DetMath;
use sim::noise::{Noise, smoothstep};

// ---------------------------------------------------------------- rocks ---

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Rock {
    CapLimestone,
    CrossSandstone,
    RedShale,
    Interbeds,
    MassiveLimestone,
    Mudstone,
    GreenShale,
    BasalSandstone,
    TiltedSandstone,
    TiltedBasalt,
    Schist,
    Granite,
}

struct Props {
    /// Erodibility relative to the base K.
    k: f64,
    /// Steepest stable slope.
    sc: f64,
    /// Cliff retreat speed, m/yr.
    retreat: f64,
    /// Diffusivity, m²/yr.
    d: f64,
    col: [f64; 3],
}

impl Rock {
    fn props(self) -> Props {
        let p = |k, sc, retreat, d, col| Props { k, sc, retreat, d, col };
        match self {
            Rock::CapLimestone => p(0.5, 3.0, 1.5e-4, 0.002, [205.0, 196.0, 172.0]),
            Rock::CrossSandstone => p(0.7, 2.5, 2.0e-4, 0.003, [228.0, 210.0, 168.0]),
            Rock::RedShale => p(2.5, 0.45, 8.0e-4, 0.03, [168.0, 82.0, 58.0]),
            Rock::Interbeds => p(1.2, 1.0, 4.0e-4, 0.01, [186.0, 98.0, 68.0]),
            Rock::MassiveLimestone => p(0.4, 4.0, 1.0e-4, 0.002, [178.0, 142.0, 122.0]),
            Rock::Mudstone => p(1.8, 0.6, 6.0e-4, 0.02, [160.0, 132.0, 112.0]),
            Rock::GreenShale => p(3.0, 0.35, 1.0e-3, 0.04, [128.0, 136.0, 106.0]),
            Rock::BasalSandstone => p(0.6, 2.0, 2.0e-4, 0.003, [142.0, 96.0, 72.0]),
            Rock::TiltedSandstone => p(1.0, 1.2, 3.0e-4, 0.006, [150.0, 92.0, 72.0]),
            Rock::TiltedBasalt => p(0.6, 1.8, 2.0e-4, 0.003, [68.0, 64.0, 60.0]),
            Rock::Schist => p(0.3, 2.0, 1.0e-4, 0.002, [58.0, 52.0, 58.0]),
            Rock::Granite => p(0.25, 2.5, 1.0e-4, 0.002, [212.0, 156.0, 150.0]),
        }
    }
}

/// Flat-lying strata, top down, with thicknesses (m).
const STRATA: [(Rock, f64); 8] = [
    (Rock::CapLimestone, 110.0),
    (Rock::CrossSandstone, 100.0),
    (Rock::RedShale, 90.0),
    (Rock::Interbeds, 220.0),
    (Rock::MassiveLimestone, 170.0),
    (Rock::Mudstone, 90.0),
    (Rock::GreenShale, 130.0),
    (Rock::BasalSandstone, 60.0),
];

struct Geology {
    noise: Noise,
    l: f64,
}

impl Geology {
    /// Rock at map position (x, y) and `depth` below the original top of the
    /// strata (rock frame).
    fn rock(&self, x: f64, y: f64, depth: f64) -> Rock {
        // A slight regional dip: older layers come up downstream.
        let depth = depth + 0.003 * (x - 0.5 * self.l);
        let mut top = 0.0;
        for &(r, t) in &STRATA {
            if depth < top + t {
                return r;
            }
            top += t;
        }
        // Angular unconformity: a wedge of tilted older beds, missing at the
        // ends where they were eroded before the flat strata were laid down.
        let u = x / self.l;
        let wedge = if (0.15..0.85).contains(&u) { 380.0 * (PI * (u - 0.15) / 0.7).sin_d() } else { 0.0 };
        let below = depth - top;
        if below < wedge {
            let (s, c) = (15.0f64.to_radians()).sin_cos_d();
            // Dipping across the river's course, so cross-sections show the tilt.
            let along = below * c + y * s;
            return if (along / 70.0).floor() as i64 % 5 == 2 { Rock::TiltedBasalt } else { Rock::TiltedSandstone };
        }
        // Basement: schist, cut by granite bodies and dikes.
        let n = &self.noise;
        if n.sample([x / 2500.0, y / 2500.0, depth / 1200.0]) > 0.32 || n.sample([x / 6000.0, y / 6000.0, 7.3]).abs() < 0.025 {
            Rock::Granite
        } else {
            Rock::Schist
        }
    }
}

// ----------------------------------------------------------------- grid ---

const OFFS: [(i64, i64); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

struct Grid {
    n: usize,
    dx: f64,
}

impl Grid {
    fn xy(&self, i: usize) -> (f64, f64) {
        ((i % self.n) as f64 * self.dx, (i / self.n) as f64 * self.dx)
    }

    fn nbrs(&self, i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        let (x, y) = ((i % self.n) as i64, (i / self.n) as i64);
        let n = self.n as i64;
        OFFS.iter().filter_map(move |&(dx, dy)| {
            let (a, b) = (x + dx, y + dy);
            (a >= 0 && b >= 0 && a < n && b < n)
                .then(|| ((b * n + a) as usize, if dx != 0 && dy != 0 { self.dx * 2f64.sqrt() } else { self.dx }))
        })
    }

    /// Bilinear sample of a field at map position (m), clamped to the grid.
    fn sample(&self, f: &[f64], x: f64, y: f64) -> f64 {
        let m = (self.n - 1) as f64;
        let (fx, fy) = ((x / self.dx).clamp(0.0, m - 1e-6), (y / self.dx).clamp(0.0, m - 1e-6));
        let (x0, y0) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
        let at = |a: usize, b: usize| f[b * self.n + a];
        let top = at(x0, y0) * (1.0 - tx) + at(x0 + 1, y0) * tx;
        let bot = at(x0, y0 + 1) * (1.0 - tx) + at(x0 + 1, y0 + 1) * tx;
        top * (1.0 - ty) + bot * ty
    }
}

#[derive(PartialEq)]
struct Item(f64, u32);
impl Eq for Item {}
impl Ord for Item {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

struct Flow {
    filled: Vec<f64>,
    rec: Vec<u32>,
    dist: Vec<f64>,
    /// Receivers before donors.
    stack: Vec<u32>,
    q: Vec<f64>,
}

/// Priority flood from the outlet (lakes fill), steepest descent on the
/// filled surface, discharge accumulated downstream.
fn route(g: &Grid, h: &[f64], outlet: usize, cell_runoff: f64, inlet: (usize, f64), f: &mut Flow) {
    let n = h.len();
    let mut closed = vec![false; n];
    f.stack.clear();
    let mut heap = BinaryHeap::with_capacity(n / 8);
    f.filled[outlet] = h[outlet];
    closed[outlet] = true;
    heap.push(Item(h[outlet], outlet as u32));
    while let Some(Item(lev, i)) = heap.pop() {
        f.stack.push(i);
        for (j, _) in g.nbrs(i as usize) {
            if !closed[j] {
                closed[j] = true;
                f.filled[j] = h[j].max(lev + 1e-4);
                heap.push(Item(f.filled[j], j as u32));
            }
        }
    }
    for i in 0..n {
        f.rec[i] = i as u32;
        f.dist[i] = g.dx;
        if i == outlet {
            continue;
        }
        let mut best = 0.0;
        for (j, d) in g.nbrs(i) {
            let s = (f.filled[i] - f.filled[j]) / d;
            if s > best {
                best = s;
                f.rec[i] = j as u32;
                f.dist[i] = d;
            }
        }
    }
    f.q.fill(cell_runoff);
    f.q[inlet.0] += inlet.1;
    for &i in f.stack.iter().rev() {
        let r = f.rec[i as usize] as usize;
        if r != i as usize {
            f.q[r] += f.q[i as usize];
        }
    }
}

// ----------------------------------------------------------------- model ---

struct Model {
    g: Grid,
    geo: Geology,
    h: Vec<f64>,
    outlet: usize,
    inlet: usize,
    t: f64,
    flow: Flow,
}

// Knobs.
const UPLIFT: f64 = 2.5e-4; // m/yr
const K0: f64 = 2.0e-6; // stream power, Q in m³/yr
const M: f64 = 0.5;
const RIVER_Q: f64 = 1.5e10; // m³/yr (~475 m³/s)
const RUNOFF: f64 = 0.08; // m/yr, arid
const DATUM: f64 = 50.0; // original top of the strata, m
const CLIFF_S: f64 = 0.25; // slopes above this retreat

impl Model {
    fn new(n: usize, seed: u32) -> Self {
        let g = Grid { n, dx: 100.0 };
        let l = n as f64 * g.dx;
        let noise = Noise::new(seed);
        let geo = Geology { noise: Noise::new(seed ^ 0x9e37_79b9), l };
        // An old, low-relief river course meandering across the plateau: the
        // canyon inherits its bends (entrenched meanders).
        let yc = |x: f64| 0.5 * l + 3500.0 * (2.0 * PI * x / 14000.0).sin_d() + 1800.0 * (2.0 * PI * x / 5300.0 + 1.0).sin_d();
        let h: Vec<f64> = (0..n * n)
            .map(|i| {
                let (x, y) = g.xy(i);
                let off = (y - yc(x)).abs();
                let valley = 25.0 * (-(off / 500.0) * (off / 500.0)).exp_d();
                40.0 * (1.0 - x / l) + 0.002 * off - valley
                    + 8.0 * noise.sample([x / 3000.0, y / 3000.0, 0.5])
                    + 3.0 * noise.sample([x / 700.0, y / 700.0, 2.5])
            })
            .collect();
        let row = |x: f64| ((yc(x) / g.dx).round() as usize).min(n - 1);
        let outlet = row(l - g.dx) * n + (n - 1);
        let inlet = row(0.0) * n;
        let mut m = Model {
            flow: Flow { filled: vec![0.0; n * n], rec: vec![0; n * n], dist: vec![0.0; n * n], stack: vec![], q: vec![0.0; n * n] },
            g,
            geo,
            h,
            outlet,
            inlet,
            t: 0.0,
        };
        m.h[outlet] = m.h[outlet].min(-25.0);
        m
    }

    /// Depth below the original top of the strata of a point at elevation `z`.
    fn depth(&self, z: f64) -> f64 {
        DATUM + UPLIFT * self.t - z
    }

    fn rock_at(&self, i: usize, z: f64) -> Rock {
        let (x, y) = self.g.xy(i);
        self.geo.rock(x, y, self.depth(z))
    }

    /// Highest a cell may stand above a neighbour `d` away at `low`: the
    /// slope between needs Σ dz / Sc of horizontal room, layer by layer.
    fn max_rise(&self, i: usize, low: f64, d: f64, cur: f64) -> f64 {
        let (mut z, mut run) = (low, 0.0);
        const DZ: f64 = 5.0;
        while z < cur {
            let sc = self.rock_at(i, z + 0.5 * DZ).props().sc;
            if run + DZ / sc >= d {
                return z + (d - run) * sc;
            }
            run += DZ / sc;
            z += DZ;
        }
        cur
    }

    fn step(&mut self, dt: f64) {
        let n2 = self.h.len();
        self.t += dt;
        for (i, h) in self.h.iter_mut().enumerate() {
            if i != self.outlet {
                *h += UPLIFT * dt;
            }
        }
        let area = self.g.dx * self.g.dx;
        route(&self.g, &self.h, self.outlet, RUNOFF * area, (self.inlet, RIVER_Q), &mut self.flow);

        // Rock at the surface of each cell.
        let top: Vec<Rock> = (0..n2).into_par_iter().map(|i| self.rock_at(i, self.h[i] - 1.0)).collect();

        // Incision, implicit, receivers first.
        let f = &self.flow;
        for &i in &f.stack {
            let i = i as usize;
            let r = f.rec[i] as usize;
            if r == i || f.filled[i] > self.h[i] + 1e-3 {
                continue;
            }
            let base = if f.filled[r] > self.h[r] + 1e-3 { f.filled[r] } else { self.h[r] };
            if self.h[i] <= base {
                continue;
            }
            let c = K0 * top[i].props().k * dt * f.q[i].powf_d(M) / f.dist[i];
            self.h[i] = (self.h[i] + c * base) / (1.0 + c);
        }

        // Slope limits through the layers, low cells first.
        let stack = std::mem::take(&mut self.flow.stack);
        for &i in &stack {
            let i = i as usize;
            if i == self.outlet {
                continue;
            }
            let (mut lo, mut ld) = (f64::INFINITY, 1.0);
            for (j, d) in self.g.nbrs(i) {
                if self.h[j] < lo {
                    (lo, ld) = (self.h[j], d);
                }
            }
            if self.h[i] - lo > 0.3 * ld {
                self.h[i] = self.max_rise(i, lo, ld, self.h[i]);
            }
        }
        self.flow.stack = stack;

        // Cliff retreat and diffusion (explicit, from the same state).
        let h = &self.h;
        let g = &self.g;
        let dh: Vec<f64> = (0..n2)
            .into_par_iter()
            .map(|i| {
                if i == self.outlet {
                    return 0.0;
                }
                let p = top[i].props();
                let (mut s, mut lo) = (0.0f64, h[i]);
                let mut diff = 0.0;
                for (j, d) in g.nbrs(i) {
                    s = s.max((h[i] - h[j]) / d);
                    lo = lo.min(h[j]);
                    if d == g.dx {
                        diff += 0.5 * (p.d + top[j].props().d) * (h[j] - h[i]);
                    }
                }
                let retreat = (p.retreat * (s - CLIFF_S).max(0.0) * dt).min(0.5 * (h[i] - lo));
                diff * dt / (g.dx * g.dx) - retreat
            })
            .collect();
        for (h, d) in self.h.iter_mut().zip(dh) {
            *h += d;
        }
    }

    /// Cross-section across the river at map x: (river, rim, width at half depth), m.
    fn profile_stats(&self, x: f64) -> (f64, f64, f64) {
        let n = self.g.n;
        let col = ((x / self.g.dx) as usize).min(n - 1);
        let hs: Vec<f64> = (0..n).map(|y| self.h[y * n + col]).collect();
        let (ri, &river) = hs.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).unwrap();
        let span = (12000.0 / self.g.dx) as usize;
        let lo = ri.saturating_sub(span);
        let hi = (ri + span).min(n - 1);
        let rim = hs[lo..=hi].iter().cloned().fold(f64::MIN, f64::max);
        let half = river + 0.5 * (rim - river);
        let mut a = ri;
        while a > lo && hs[a] < half {
            a -= 1;
        }
        let mut b = ri;
        while b < hi && hs[b] < half {
            b += 1;
        }
        (river, rim, (b - a) as f64 * self.g.dx)
    }
}

// --------------------------------------------------------------- render ---

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// Rock colour with fine bedding.
fn rock_colour(r: Rock, depth: f64) -> [f64; 3] {
    let bed = 0.93 + 0.07 * (depth / 6.0).sin_d() + 0.04 * (depth / 2.3).sin_d();
    scale(r.props().col, bed)
}

struct Shading {
    /// Lambert light per cell, slope per cell.
    light: Vec<f64>,
    slope: Vec<f64>,
}

fn shading(m: &Model) -> Shading {
    let n = m.g.n;
    let sun = {
        let v = [-0.55f64, -0.45, 0.70];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let (light, slope) = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % n, i / n);
            let at = |a: usize, b: usize| m.h[b * n + a];
            let gx = (at((x + 1).min(n - 1), y) - at(x.saturating_sub(1), y)) / (2.0 * m.g.dx);
            let gy = (at(x, (y + 1).min(n - 1)) - at(x, y.saturating_sub(1))) / (2.0 * m.g.dx);
            let l = (gx * gx + gy * gy + 1.0).sqrt();
            let lam = ((-gx * sun[0] - gy * sun[1] + sun[2]) / l).max(0.0);
            (0.32 + 0.78 * lam, (gx * gx + gy * gy).sqrt())
        })
        .unzip();
    Shading { light, slope }
}

/// Colour of the ground surface at cell i (rock, sparse plateau scrub, river).
fn surface_colour(m: &Model, sh: &Shading, i: usize) -> [f64; 3] {
    let z = m.h[i];
    let flat = 1.0 - smoothstep(0.05, 0.2, sh.slope[i]);
    // Bedding stripes only where slopes cut across the beds.
    let mut c = mix(rock_colour(m.rock_at(i, z - 1.0), m.depth(z)), m.rock_at(i, z - 1.0).props().col, flat);
    c = mix(c, [104.0, 112.0, 78.0], 0.4 * flat);
    if m.flow.q[i] > 2.0e9 {
        c = [62.0, 98.0, 104.0];
    }
    c
}

fn put(img: &mut [u8], w: usize, x: usize, y: usize, c: [f64; 3]) {
    let k = (y * w + x) * 3;
    for j in 0..3 {
        img[k + j] = c[j].clamp(0.0, 255.0) as u8;
    }
}

fn save(path: &str, img: &[u8], w: usize, h: usize) {
    image::save_buffer(path, img, w as u32, h as u32, image::ColorType::Rgb8).expect("write png");
}

fn map(m: &Model, path: &str) {
    let n = m.g.n;
    let sh = shading(m);
    let mut img = vec![0u8; n * n * 3];
    for i in 0..n * n {
        put(&mut img, n, i % n, i / n, scale(surface_colour(m, &sh, i), sh.light[i]));
    }
    save(path, &img, n, n);
}

/// A cross-section through the rocks across the river at map x, 3×
/// vertical exaggeration.
fn section(m: &Model, x: f64, path: &str) {
    let n = m.g.n;
    let (w, hpx) = (1024usize, 360usize);
    let col = ((x / m.g.dx) as usize).min(n - 1);
    let (_, rim, _) = m.profile_stats(x);
    let ri = (0..n).min_by(|&a, &b| m.h[a * n + col].total_cmp(&m.h[b * n + col])).unwrap();
    let half = 13000.0;
    let mpp = 2.0 * half / w as f64;
    let vpp = mpp / 3.0;
    let ztop = rim + 120.0;
    let mut img = vec![0u8; w * hpx * 3];
    for px in 0..w {
        let y = ri as f64 * m.g.dx - half + px as f64 * mpp;
        let surf = m.g.sample(&m.h, x, y);
        let yi = ((y / m.g.dx).round().clamp(0.0, (n - 1) as f64)) as usize;
        let i = yi * n + col;
        for py in 0..hpx {
            let z = ztop - py as f64 * vpp;
            let c = if z > surf {
                mix([150.0, 185.0, 225.0], [215.0, 225.0, 235.0], py as f64 / hpx as f64)
            } else if surf - z < vpp * 1.5 {
                [30.0, 28.0, 26.0]
            } else {
                rock_colour(m.geo.rock(x, y, m.depth(z)), m.depth(z))
            };
            put(&mut img, w, px, py, c);
        }
        let _ = i;
    }
    save(path, &img, w, hpx);
}

/// Perspective view: a column-by-column height-field ray march. Spans of
/// cliff face are coloured by the rock at each pixel's own height, so walls
/// show the real strata.
fn view(m: &Model, path: &str) {
    let (w, hpx) = (1280usize, 720usize);
    let l = m.g.n as f64 * m.g.dx;
    let sh = shading(m);
    let colours: Vec<[f64; 3]> = (0..m.h.len()).into_par_iter().map(|i| surface_colour(m, &sh, i)).collect();
    let (_, rim, _) = m.profile_stats(0.5 * l);
    let river_y = |x: f64| {
        let col = ((x / m.g.dx) as usize).min(m.g.n - 1);
        let n = m.g.n;
        (0..n).min_by(|&a, &b| m.h[a * n + col].total_cmp(&m.h[b * n + col])).unwrap() as f64 * m.g.dx
    };
    // Above the north rim, looking down the canyon.
    let (cx, cy, cz) = (0.30 * l, river_y(0.30 * l) - 0.12 * l, rim + 0.05 * l);
    let (tx, ty) = (0.85 * l, river_y(0.85 * l));
    let phi = (ty - cy).atan2_d(tx - cx);
    let fov = 72f64.to_radians();
    let focal = 0.5 * w as f64 / (0.5 * fov).tan_d();
    let horizon = 0.08 * hpx as f64;
    let sky_top = [96.0, 140.0, 200.0];
    let sky_hor = [214.0, 222.0, 232.0];
    let haze_col = [200.0, 205.0, 215.0];

    let columns: Vec<Vec<[f64; 3]>> = (0..w)
        .into_par_iter()
        .map(|sx| {
            let mut out: Vec<[f64; 3]> = (0..hpx).map(|py| mix(sky_top, sky_hor, (py as f64 / horizon).min(1.0))).collect();
            let a = phi + (sx as f64 / w as f64 - 0.5) * fov;
            let (sa, ca) = a.sin_cos_d();
            let corr = (a - phi).cos_d();
            let mut ybuf = hpx as f64;
            let mut z = 30.0;
            while z < 90000.0 && ybuf > 0.0 {
                let (px, py) = (cx + ca * z, cy + sa * z);
                let ht = m.g.sample(&m.h, px, py);
                let zp = z * corr;
                let sy = horizon + (cz - ht) / zp * focal;
                if sy < ybuf {
                    let haze = 0.85 * (1.0 - (-z / 38000.0).exp_d());
                    let gi = ((py / m.g.dx).round().clamp(0.0, (m.g.n - 1) as f64) as usize) * m.g.n
                        + (px / m.g.dx).round().clamp(0.0, (m.g.n - 1) as f64) as usize;
                    let light = m.g.sample(&sh.light, px, py);
                    let top = (sy.max(0.0)) as usize;
                    for row in top..(ybuf as usize).min(hpx) {
                        // Height of the terrain seen at this row, at distance z.
                        let zr = cz - (row as f64 + 0.5 - horizon) * zp / focal;
                        let base = if ht - zr < 4.0 {
                            colours[gi]
                        } else {
                            rock_colour(m.geo.rock(px, py, m.depth(zr)), m.depth(zr))
                        };
                        out[row] = mix(scale(base, light), haze_col, haze);
                    }
                    ybuf = sy;
                }
                z += 4.0 + z * 0.0035;
            }
            out
        })
        .collect();
    let mut img = vec![0u8; w * hpx * 3];
    for (sx, col) in columns.iter().enumerate() {
        for (py, &c) in col.iter().enumerate() {
            put(&mut img, w, sx, py, c);
        }
    }
    save(path, &img, w, hpx);
}

// ----------------------------------------------------------------- main ---

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let n: usize = args.first().and_then(|s| s.parse().ok()).unwrap_or(512);
    let myr: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(6.0);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    std::fs::create_dir_all("out").ok();

    let mut m = Model::new(n, seed);
    let dt = 2000.0;
    let steps = (myr * 1e6 / dt).round() as usize;
    let per_myr = (1e6 / dt) as usize;
    let l = n as f64 * m.g.dx;
    let start = Instant::now();
    println!("{n}² cells at {} m ({:.0} km), {myr} Myr, dt {dt} yr", m.g.dx, l / 1000.0);
    for s in 1..=steps {
        m.step(dt);
        if s % per_myr == 0 || s == steps {
            let k = s / per_myr;
            let (river, rim, width) = m.profile_stats(0.6 * l);
            println!(
                "t = {:>4.1} Myr | at 60% downstream: rim {:>5.0} m, river {:>5.0} m, depth {:>5.0} m, width at half depth {:>5.1} km | {:.1} s",
                m.t / 1e6,
                rim,
                river,
                rim - river,
                width / 1000.0,
                start.elapsed().as_secs_f64()
            );
            view(&m, &format!("out/canyon_view_{k:02}.png"));
            section(&m, 0.6 * l, &format!("out/canyon_section_{k:02}.png"));
        }
    }
    map(&m, "out/canyon_map.png");
    println!("wrote out/canyon_view_*.png, out/canyon_section_*.png, out/canyon_map.png");
}
