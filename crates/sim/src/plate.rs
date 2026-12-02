//! Specimen plates: procedural line art in the style of early
//! natural-history engravings, hand-coloured (DESIGN.md, part 3b).
//!
//! A plate is a pure function of the world's naming style, the lineage and
//! its traits: it uses hashes, never a simulation stream, so drawing one
//! changes nothing. It reads the same traits as the name and the field
//! guide, so they agree: a rooted, branching producer is drawn rooted and
//! branching, a shelled one with a shell. Structure is seeded by genus, so
//! species of one genus share a silhouette and differ in their traits.
//!
//! Drawing has three layers composed at the end: paper (laid lines,
//! foxing), a watercolour wash (thin, off-register, pooling at the edges,
//! sometimes left unfilled) and ink (strokes that swell and taper, contours
//! heavier on the shadow side, hatching that turns to cross-hatching in deep
//! shade). Labels are left to the UI, which has fonts.
//!
//! Built here, not in the app, so plates can be rendered headless (the
//! `plates` example, the offline chronicle); the app only uploads the RGBA.

use crate::dmath::DetMath;
use crate::evolution::innov::*;
use crate::evolution::{Energy, Evolution, Habitat, Lineage};
use crate::noise::Noise;
use crate::render::lineage_hue;
use crate::rng::Rng;

/// An RGBA8 (sRGB) image, `size` × `size`.
pub struct Plate {
    pub size: usize,
    pub rgba: Vec<u8>,
}

const INK: [f32; 3] = [0.13, 0.10, 0.08];
const PAPER: [f32; 3] = [0.93, 0.89, 0.80];
/// Light from the upper left (y grows downward).
const LIGHT: (f64, f64) = (-0.6, -0.8);

type Sdf<'a> = &'a dyn Fn(f64, f64) -> f64;

struct Canvas {
    n: usize,
    ink: Vec<f32>,
    wash: Vec<f32>,
    hand: Noise,
    /// Wash misregistration, px.
    offset: (f64, f64),
}

fn clamp01(x: f64) -> f64 {
    x.clamp(0.0, 1.0)
}

fn smin(a: f64, b: f64, k: f64) -> f64 {
    let h = clamp01(0.5 + 0.5 * (b - a) / k);
    b + (a - b) * h - k * h * (1.0 - h)
}

fn capsule(px: f64, py: f64, a: (f64, f64), b: (f64, f64), r: f64) -> f64 {
    let (pax, pay) = (px - a.0, py - a.1);
    let (bax, bay) = (b.0 - a.0, b.1 - a.1);
    let h = clamp01((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-9));
    let (dx, dy) = (pax - bax * h, pay - bay * h);
    (dx * dx + dy * dy).sqrt() - r
}

/// Approximate distance to a rotated ellipse.
fn ellipse(px: f64, py: f64, c: (f64, f64), rx: f64, ry: f64, rot: f64) -> f64 {
    let (s, co) = (rot.sin_d(), rot.cos_d());
    let (dx, dy) = (px - c.0, py - c.1);
    let (u, v) = (dx * co + dy * s, -dx * s + dy * co);
    let k = ((u / rx).powi(2) + (v / ry).powi(2)).sqrt();
    (k - 1.0) * rx.min(ry)
}

impl Canvas {
    fn new(n: usize, seed: u64) -> Self {
        let mut r = Rng::new(seed ^ 0x9a7e);
        let offset = (r.range(-2.5, 2.5) * n as f64 / 256.0, r.range(-2.5, 2.5) * n as f64 / 256.0);
        Canvas { n, ink: vec![0.0; n * n], wash: vec![0.0; n * n], hand: Noise::new(seed as u32), offset }
    }

    fn jitter(&self, x: f64, y: f64, scale: f64) -> f64 {
        self.hand.sample([x * scale, y * scale, 0.5])
    }

    fn put_ink(&mut self, x: i64, y: i64, a: f64) {
        if x >= 0 && y >= 0 && (x as usize) < self.n && (y as usize) < self.n && a > 0.0 {
            let i = y as usize * self.n + x as usize;
            self.ink[i] = self.ink[i].max(a.min(1.0) as f32);
        }
    }

    fn disc(&mut self, cx: f64, cy: f64, r: f64) {
        let r = r.max(0.35);
        let (x0, x1) = ((cx - r - 1.0).floor() as i64, (cx + r + 1.0).ceil() as i64);
        let (y0, y1) = ((cy - r - 1.0).floor() as i64, (cy + r + 1.0).ceil() as i64);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
                self.put_ink(x, y, clamp01(r + 0.5 - d));
            }
        }
    }

    /// An engraved stroke through `pts`: width runs from `w0` to `w1`,
    /// swelling in the middle, with the engraver's small wobble.
    fn stroke(&mut self, pts: &[(f64, f64)], w0: f64, w1: f64) {
        let lens: Vec<f64> =
            pts.windows(2).map(|s| ((s[1].0 - s[0].0).powi(2) + (s[1].1 - s[0].1).powi(2)).sqrt()).collect();
        let total: f64 = lens.iter().sum::<f64>().max(1e-9);
        let mut walked = 0.0;
        for (seg, &len) in pts.windows(2).zip(&lens) {
            let steps = (len / 0.4).ceil().max(1.0) as usize;
            for k in 0..=steps {
                let f = k as f64 / steps as f64;
                let t = (walked + f * len) / total;
                let (x, y) = (seg[0].0 + (seg[1].0 - seg[0].0) * f, seg[0].1 + (seg[1].1 - seg[0].1) * f);
                let w = (w0 + (w1 - w0) * t) * (0.75 + 0.5 * (std::f64::consts::PI * t).sin_d());
                let j = 0.5 * self.n as f64 / 256.0;
                self.disc(x + j * self.jitter(x, y, 0.08), y + j * self.jitter(y, x, 0.08), 0.5 * w);
            }
            walked += len;
        }
    }

    /// Ink, hatch and wash a shape given by its distance field, inside the
    /// box (x0, y0)–(x1, y1). `hatch` is the line spacing, px.
    fn shape(&mut self, sdf: Sdf, bbox: (f64, f64, f64, f64), line: f64, hatch: f64, wash: f64) {
        let n = self.n as i64;
        let (x0, y0) = ((bbox.0 - 4.0).floor().max(0.0) as i64, (bbox.1 - 4.0).floor().max(0.0) as i64);
        let (x1, y1) = ((bbox.2 + 4.0).ceil().min(n as f64 - 1.0) as i64, (bbox.3 + 4.0).ceil().min(n as f64 - 1.0) as i64);
        let size = ((bbox.2 - bbox.0).max(bbox.3 - bbox.1) * 0.5).max(4.0);
        let (ox, oy) = self.offset;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let d = sdf(px, py);
                // Wash, off register; thin, pooling at the edge, with gaps.
                let dw = sdf(px - ox, py - oy);
                if dw < 0.0 && wash > 0.0 {
                    let gap = 1.0 - 0.45 * clamp01((self.jitter(px, py, 0.02) - 0.35) * 4.0);
                    let pool = 0.35 * (dw / 3.0).exp_d();
                    let a = (wash * (0.8 + 0.2 * self.jitter(py, px, 0.2)) * gap + pool * wash).min(0.95);
                    let i = (y * n + x) as usize;
                    self.wash[i] = self.wash[i].max(a as f32);
                }
                if d > line + 1.0 {
                    continue;
                }
                let (gx, gy) = (sdf(px + 1.0, py) - sdf(px - 1.0, py), sdf(px, py + 1.0) - sdf(px, py - 1.0));
                let gl = (gx * gx + gy * gy).sqrt().max(1e-9);
                let lit = (gx / gl) * LIGHT.0 + (gy / gl) * LIGHT.1;
                let shade = clamp01(0.5 - 0.6 * lit);
                // Contour: heavier on the shadow side, with a wobble.
                let w = line * (0.6 + 0.8 * shade);
                let dj = d + 0.5 * self.jitter(px, py, 0.15);
                self.put_ink(x, y, clamp01(0.5 * w + 0.5 - dj.abs()));
                if d >= 0.0 || hatch <= 0.0 {
                    continue;
                }
                // Hatching: denser toward the dark side and the rim.
                let rim = (d / (0.45 * size)).exp_d();
                let s = shade * (0.35 + 0.65 * rim);
                let mut a = 0.0;
                let wob = 1.2 * self.jitter(px, py, 0.05);
                for (k, angle) in [(0.0, 0.8f64), (0.55, 2.2f64)] {
                    if s <= k {
                        continue;
                    }
                    let u = px * angle.cos_d() + py * angle.sin_d() + wob;
                    let f = (u / hatch).rem_euclid(1.0);
                    let width = 0.55 * (s - k) / (1.0 - k);
                    a += clamp01((width - (f - 0.5).abs() * 2.0) * hatch * 0.6);
                }
                self.put_ink(x, y, a.min(0.9));
            }
        }
    }

    /// Stipple dots inside a shape, for soft or velvety surfaces.
    fn stipple(&mut self, sdf: Sdf, bbox: (f64, f64, f64, f64), density: f64, seed: u64) {
        let mut r = Rng::new(seed);
        let area = (bbox.2 - bbox.0) * (bbox.3 - bbox.1);
        let count = (area * density * 0.02) as usize;
        for _ in 0..count {
            let (x, y) = (r.range(bbox.0, bbox.2), r.range(bbox.1, bbox.3));
            let d = sdf(x, y);
            if d < -1.5 {
                let (gx, gy) = (sdf(x + 1.0, y) - sdf(x - 1.0, y), sdf(x, y + 1.0) - sdf(x, y - 1.0));
                let gl = (gx * gx + gy * gy).sqrt().max(1e-9);
                let shade = clamp01(0.5 - 0.6 * ((gx / gl) * LIGHT.0 + (gy / gl) * LIGHT.1));
                if r.f64() < shade {
                    self.disc(x, y, 0.45);
                }
            }
        }
    }

    /// Short marks along a shape's contour, pointing outward (spines,
    /// cilia, setae).
    fn fringe(&mut self, sdf: Sdf, bbox: (f64, f64, f64, f64), every: f64, len: f64) {
        let step = every.max(2.0);
        let mut y = bbox.1;
        while y <= bbox.3 {
            let mut x = bbox.0;
            while x <= bbox.2 {
                let d = sdf(x, y);
                if d.abs() < step * 0.5 {
                    let (gx, gy) = (sdf(x + 1.0, y) - sdf(x - 1.0, y), sdf(x, y + 1.0) - sdf(x, y - 1.0));
                    let gl = (gx * gx + gy * gy).sqrt().max(1e-9);
                    let (nx, ny) = (gx / gl, gy / gl);
                    let (sx, sy) = (x - nx * d, y - ny * d);
                    self.stroke(&[(sx, sy), (sx + nx * len, sy + ny * len)], 0.9, 0.2);
                }
                x += step;
            }
            y += step;
        }
    }

    /// Paper, wash and ink to sRGB bytes.
    fn finish(&self, tint: [f32; 3], seed: u64) -> Vec<u8> {
        let n = self.n;
        let paper = Noise::new((seed >> 7) as u32 ^ 0x5eed);
        let mut r = Rng::new(seed ^ 0xf0c5);
        let spots: Vec<(f64, f64, f64)> =
            (0..1 + r.below(5)).map(|_| (r.range(0.0, n as f64), r.range(0.0, n as f64), r.range(1.5, 6.0))).collect();
        let mut out = vec![0u8; n * n * 4];
        for y in 0..n {
            for x in 0..n {
                let (fx, fy) = (x as f64, y as f64);
                let mottle = 1.0 + 0.025 * paper.fbm([fx * 0.03, fy * 0.03, 0.0], 3);
                let laid = if ((y as f64 * 256.0 / n as f64) as usize).is_multiple_of(7) { 0.985 } else { 1.0 };
                let fox: f64 = spots
                    .iter()
                    .map(|&(sx, sy, sr)| {
                        let d = ((fx - sx).powi(2) + (fy - sy).powi(2)).sqrt();
                        0.12 * clamp01(1.0 - d / sr)
                    })
                    .sum();
                let i = y * n + x;
                let (wa, ia) = (self.wash[i], self.ink[i] * 0.93);
                let mut c = [0f32; 3];
                for k in 0..3 {
                    let foxed = PAPER[k] * (1.0 - fox as f32 * [0.4, 0.7, 1.0][k]);
                    let p = foxed * (mottle * laid) as f32;
                    let washed = p * (1.0 - wa + wa * tint[k]);
                    c[k] = washed * (1.0 - ia) + INK[k] * ia;
                }
                for k in 0..3 {
                    out[i * 4 + k] = (c[k].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
                out[i * 4 + 3] = 255;
            }
        }
        out
    }
}

/// Structural numbers for a genus, so its species share a silhouette.
struct Build {
    r: Rng,
}

impl Build {
    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        self.r.range(lo, hi)
    }
}

impl Evolution {
    /// The specimen plate for lineage `l`, `size` px square (256 for a card).
    pub fn plate(&self, l: &Lineage, size: usize) -> Plate {
        let seed = self.name_style ^ (l.node as u64 + 1).wrapping_mul(0x2545_f491_4f6c_dd1d);
        let mut genus_seed = self.name_style ^ (l.genus as u64 + 7).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        // A convergent body plan looks the same whoever reaches it: draw
        // from the attractor's form and seed, not the lineage's own.
        let converged;
        let l = match l.converged.and_then(|k| self.attractors.get(k as usize).map(|a| (k, a))) {
            Some((k, a)) => {
                let mut c = l.clone();
                c.form = a.form;
                genus_seed = self.name_style ^ (k as u64 + 1).wrapping_mul(0xa7c0_93e5_11d5_f00d);
                converged = c;
                &converged
            }
            None => l,
        };
        let mut c = Canvas::new(size, seed);
        let mut b = Build { r: Rng::new(genus_seed) };
        let s = size as f64 / 256.0;
        if !l.has(MULTICELLULAR) {
            draw_microbes(&mut c, l, &mut b, s, seed);
        } else if l.energy == Energy::Photo {
            draw_producer(&mut c, l, &mut b, s, seed);
        } else {
            draw_animal(&mut c, l, &mut b, s, seed);
        }
        // Ruled double border.
        let (m, n) = (8.0 * s, size as f64);
        for inset in [m, m + 3.0 * s] {
            let pts = [(inset, inset), (n - inset, inset), (n - inset, n - inset), (inset, n - inset), (inset, inset)];
            c.stroke(&pts, 0.9 * s, 0.9 * s);
        }
        Plate { size, rgba: c.finish(tint(l), seed) }
    }
}

/// The hand-colouring tint: the lineage's map hue, muted toward ochre and
/// darkened by its pigment.
fn tint(l: &Lineage) -> [f32; 3] {
    let h = lineage_hue(l.node);
    let dark = 1.0 - 0.4 * (-l.pigment).max(0.0);
    let pale = 0.25 * l.pigment.max(0.0);
    let ochre = [0.80, 0.68, 0.45];
    let mut t = [0f32; 3];
    for k in 0..3 {
        let v = 0.55 * h[k] / 255.0 + 0.45 * ochre[k];
        t[k] = ((v * dark) * (1.0 - pale) + pale) as f32;
    }
    t
}

/// Single cells under a lens: a round field of rods, chains or spheres.
fn draw_microbes(c: &mut Canvas, l: &Lineage, b: &mut Build, s: f64, seed: u64) {
    let n = c.n as f64;
    let (cx, cy, rad) = (n * 0.5, n * 0.5, n * 0.36);
    let circle: Vec<(f64, f64)> = (0..=96)
        .map(|i| {
            let a = i as f64 / 96.0 * std::f64::consts::TAU;
            (cx + rad * a.cos_d(), cy + rad * a.sin_d())
        })
        .collect();
    c.stroke(&circle, 1.6 * s, 1.6 * s);
    let rod = l.form[0] > 0.0;
    let chain = l.form[1] > 0.0;
    let cell = b.f(5.0, 9.0) * s;
    let mut r = Rng::new(seed ^ 0xce11);
    let count = 14 + r.below(10);
    for _ in 0..count {
        let a = r.range(0.0, std::f64::consts::TAU);
        let d = rad * 0.78 * r.f64().sqrt();
        let (x, y) = (cx + d * a.cos_d(), cy + d * a.sin_d());
        let rot = r.range(0.0, std::f64::consts::PI);
        let links = if chain { 2 + r.below(3) } else { 1 };
        for k in 0..links {
            let (kx, ky) = (x + k as f64 * cell * 1.9 * rot.cos_d(), y + k as f64 * cell * 1.9 * rot.sin_d());
            let (rx, ry) = if rod { (cell * 1.6, cell * 0.6) } else { (cell, cell) };
            let f = move |px: f64, py: f64| ellipse(px, py, (kx, ky), rx, ry, rot);
            let bb = (kx - rx - 2.0, ky - rx - 2.0, kx + rx + 2.0, ky + rx + 2.0);
            c.shape(&f, bb, 1.0 * s, 0.0, 0.45);
            c.stipple(&f, bb, 3.0, seed ^ (k as u64 * 31 + x as u64));
            if l.form[2] > 0.3 {
                c.fringe(&f, bb, 3.0 * s, 2.5 * s);
            }
        }
    }
}

/// A producer: a branching body (tree, frond, kelp), with roots on land.
fn draw_producer(c: &mut Canvas, l: &Lineage, b: &mut Build, s: f64, seed: u64) {
    let n = c.n as f64;
    let land = l.habitat == Habitat::Land;
    let ground = n * if land { 0.78 } else { 0.86 };
    let base = (n * 0.5 + b.f(-10.0, 10.0) * s, ground);
    if land {
        c.stroke(&[(n * 0.2, ground + 1.0), (n * 0.8, ground - 1.0)], 1.2 * s, 0.8 * s);
        for k in 0..12 {
            let x = n * 0.22 + k as f64 * n * 0.05;
            c.stroke(&[(x, ground + 3.0 * s), (x - 4.0 * s, ground + 9.0 * s)], 0.7 * s, 0.3 * s);
        }
    }
    let woody = l.has(LIGNIN);
    let spread = 0.35 + 0.25 * (l.form[0] + 1.5) / 3.0 + b.f(-0.05, 0.05);
    let forks = if l.form[2] > 0.0 { 3 } else { 2 };
    let depth = if woody { 5 } else { 4 };
    let len = n * if woody { 0.2 } else { 0.17 } * b.f(0.9, 1.1);
    let trunk = if woody { 7.0 } else { 3.0 } * s;
    let mut r = Rng::new(seed ^ 0xb4a);
    let leaf = (6.0 + 4.0 * (l.form[3] + 1.5) / 3.0) * s;
    let sea = !land;
    grow(c, base, -std::f64::consts::FRAC_PI_2, len, trunk, depth, spread, forks, leaf, sea, &mut r);
    if land && l.has(ROOTS) {
        let mut rr = Rng::new(seed ^ 0x2007);
        grow(c, base, std::f64::consts::FRAC_PI_2, len * 0.45, trunk * 0.6, 3, 0.7, 2, 0.0, false, &mut rr);
    }
    if l.has(EYES) {
        // Eye spots scattered through the crown.
        let mut re = Rng::new(seed ^ 0xe7e5);
        for _ in 0..5 {
            let (x, y) = (re.range(n * 0.3, n * 0.7), re.range(n * 0.2, n * 0.45));
            eye(c, x, y, 3.5 * s, s);
        }
    }
    if l.has(SPORES) {
        let mut rs = Rng::new(seed ^ 0x5ee0);
        for _ in 0..30 {
            let (x, y) = (rs.range(n * 0.15, n * 0.85), rs.range(n * 0.12, n * 0.4));
            c.disc(x, y, 0.8 * s);
        }
    }
}

/// An eye: an inked ring round a large pupil.
fn eye(c: &mut Canvas, x: f64, y: f64, r: f64, s: f64) {
    let ring: Vec<(f64, f64)> = (0..=16)
        .map(|k| {
            let a = k as f64 / 16.0 * std::f64::consts::TAU;
            (x + r * a.cos_d(), y + r * a.sin_d())
        })
        .collect();
    c.stroke(&ring, 1.1 * s, 1.1 * s);
    c.disc(x + 0.2 * r, y, 0.55 * r);
}

/// One branch and its children, L-system style; leaves at the tips.
#[allow(clippy::too_many_arguments)]
fn grow(
    c: &mut Canvas,
    from: (f64, f64),
    angle: f64,
    len: f64,
    width: f64,
    depth: u32,
    spread: f64,
    forks: usize,
    leaf: f64,
    sea: bool,
    r: &mut Rng,
) {
    let bend = r.range(-0.15, 0.15) + if sea { 0.25 * (depth as f64).sin_d() } else { 0.0 };
    let mid = (from.0 + 0.5 * len * (angle + bend).cos_d(), from.1 + 0.5 * len * (angle + bend).sin_d());
    let to = (mid.0 + 0.5 * len * angle.cos_d(), mid.1 + 0.5 * len * angle.sin_d());
    c.stroke(&[from, mid, to], width, width * 0.7);
    if depth == 0 {
        if leaf > 0.0 {
            let rot = angle + r.range(-0.4, 0.4);
            let (lc, rx, ry) = ((to.0 + leaf * rot.cos_d(), to.1 + leaf * rot.sin_d()), leaf * 1.1, leaf * 0.4);
            let f = move |px: f64, py: f64| ellipse(px, py, lc, rx, ry, rot);
            c.shape(&f, (lc.0 - rx, lc.1 - rx, lc.0 + rx, lc.1 + rx), 0.9, 2.2, 0.5);
            c.stroke(&[to, (lc.0 + rx * 0.8 * rot.cos_d(), lc.1 + rx * 0.8 * rot.sin_d())], 0.6, 0.2);
        }
        return;
    }
    for k in 0..forks {
        let f = if forks == 1 { 0.0 } else { k as f64 / (forks - 1) as f64 - 0.5 };
        let a = angle + f * 2.0 * spread + r.range(-0.12, 0.12);
        grow(c, to, a, len * r.range(0.66, 0.78), width * 0.68, depth - 1, spread, forks, leaf, sea, r);
    }
}

/// An animal-like body from capsules and ellipses: radial, shelled,
/// burrowing or bilateral, with legs, fins, wings and feelers by trait.
fn draw_animal(c: &mut Canvas, l: &Lineage, b: &mut Build, s: f64, seed: u64) {
    let n = c.n as f64;
    let (cx, cy) = (n * 0.5, n * 0.52);
    let rough = l.form[1];
    let hatch = 3.0 * s;
    if l.form[1] < -0.3 && !l.has(FLIGHT) && !l.has(BURROWING) {
        // Radial: a star or disc.
        let arms = 5.0 + (b.f(0.0, 3.99)).floor();
        let rad = n * b.f(0.26, 0.32);
        let depth = 0.25 + 0.45 * clamp01((l.form[0] + 1.5) / 3.0);
        let f = move |px: f64, py: f64| {
            let (dx, dy) = (px - cx, py - cy);
            let a = dy.atan2_d(dx);
            let rr = rad * (1.0 - depth + depth * (0.5 * arms * a).cos_d().abs().powi(3));
            (dx * dx + dy * dy).sqrt() - rr
        };
        let bb = (cx - rad, cy - rad, cx + rad, cy + rad);
        c.shape(&f, bb, 1.6 * s, hatch, 0.5);
        for k in 0..arms as usize {
            let a = k as f64 / arms * std::f64::consts::TAU;
            c.stroke(&[(cx, cy), (cx + rad * 0.8 * a.cos_d(), cy + rad * 0.8 * a.sin_d())], 1.0 * s, 0.3 * s);
        }
        if rough > 0.0 || l.has(HARD_PARTS) {
            c.fringe(&f, bb, 5.0 * s, 3.0 * s);
        }
        return;
    }
    if l.has(HARD_PARTS) && !l.has(FLIGHT) && l.form[0] > 0.0 {
        // A coiled shell.
        let rad = n * b.f(0.22, 0.28);
        let f = move |px: f64, py: f64| ellipse(px, py, (cx, cy), rad, rad * 0.92, 0.0);
        let bb = (cx - rad, cy - rad, cx + rad, cy + rad);
        c.shape(&f, bb, 1.8 * s, hatch, 0.55);
        let turns = 2.5 + b.f(0.0, 1.0);
        let spiral: Vec<(f64, f64)> = (0..=240)
            .map(|i| {
                let t = i as f64 / 240.0;
                let a = t * turns * std::f64::consts::TAU;
                let rr = rad * 0.92 * (-2.4 * (1.0 - t)).exp_d();
                (cx + rr * a.cos_d(), cy + rr * a.sin_d())
            })
            .collect();
        c.stroke(&spiral, 0.6 * s, 1.6 * s);
        let ribs = 10 + (rough.max(0.0) * 14.0) as usize;
        for k in 0..ribs {
            let a = k as f64 / ribs as f64 * std::f64::consts::TAU;
            c.stroke(
                &[(cx + rad * 0.55 * a.cos_d(), cy + rad * 0.55 * a.sin_d()), (cx + rad * 0.97 * a.cos_d(), cy + rad * 0.9 * a.sin_d())],
                0.7 * s,
                0.3 * s,
            );
        }
        return;
    }
    // Bilateral: segments along a spine, head to the right.
    let burrower = l.has(BURROWING);
    let segs = if burrower { 9 } else { 2 + ((l.form[2] + 1.5) / 3.0 * 4.0).round() as usize };
    let arch = 0.06 * l.form[0] + b.f(-0.02, 0.02);
    let length = n * if burrower { 0.62 } else { 0.5 } * b.f(0.9, 1.05);
    let girth = n * if burrower { 0.045 } else { 0.09 } * b.f(0.85, 1.15);
    let pts: Vec<(f64, f64)> = (0..segs)
        .map(|i| {
            let t = if segs == 1 { 0.5 } else { i as f64 / (segs - 1) as f64 };
            let wave = if burrower { 0.08 * (t * 9.0).sin_d() } else { 0.0 };
            (cx - length * 0.5 + length * t, cy - n * (arch * 4.0 * t * (1.0 - t) + wave))
        })
        .collect();
    let radii: Vec<f64> = (0..segs)
        .map(|i| {
            let t = i as f64 / (segs.max(2) - 1) as f64;
            girth * (0.55 + 0.6 * (std::f64::consts::PI * (0.15 + 0.7 * t)).sin_d()) * if i + 1 == segs { 0.85 } else { 1.0 }
        })
        .collect();
    let (pts2, radii2) = (pts.clone(), radii.clone());
    let body = move |px: f64, py: f64| {
        let mut d = f64::MAX;
        for i in 0..pts2.len().saturating_sub(1) {
            let r = 0.5 * (radii2[i] + radii2[i + 1]);
            d = smin(d, capsule(px, py, pts2[i], pts2[i + 1], r), 6.0);
        }
        if pts2.len() == 1 {
            d = ellipse(px, py, pts2[0], radii2[0], radii2[0], 0.0);
        }
        d
    };
    let max_r = radii.iter().cloned().fold(0.0, f64::max);
    let bb = (cx - length * 0.5 - max_r, cy - n * 0.25 - max_r, cx + length * 0.5 + max_r, cy + n * 0.15 + max_r);
    let sea = l.habitat == Habitat::Sea;
    // Behind the body: wings, then legs or fins.
    if l.has(FLIGHT) {
        for (k, lift) in [(0usize, 1.0f64), (1, 0.7)] {
            let anchor = pts[(segs / 2).min(segs - 1)];
            let (wc, rx, ry) = ((anchor.0 - 6.0 * s * k as f64, anchor.1 - girth * 1.9 * lift), length * 0.32, girth * 0.9);
            let rot = -0.35 - 0.2 * k as f64;
            let w = move |px: f64, py: f64| ellipse(px, py, wc, rx, ry, rot);
            c.shape(&w, (wc.0 - rx, wc.1 - rx, wc.0 + rx, wc.1 + rx), 1.0 * s, 0.0, 0.3);
            for v in 0..5 {
                let a = rot - 0.5 + v as f64 * 0.25;
                c.stroke(&[anchor, (anchor.0 + rx * 1.6 * a.cos_d(), anchor.1 + rx * 1.6 * a.sin_d() - girth)], 0.6 * s, 0.2 * s);
            }
        }
    }
    if !burrower {
        for (i, &(x, y)) in pts.iter().enumerate().skip(1).take(segs.saturating_sub(2).max(1)) {
            let r = radii[i];
            if sea {
                c.stroke(&[(x, y + r * 0.8), (x - r * 0.9, y + r * 1.9)], 1.2 * s, 0.4 * s);
            } else {
                for side in [-1.0, 1.0] {
                    let knee = (x + side * r * 0.5, y + r * 1.6);
                    let foot = (x + side * r * 0.2 - r * 0.6, y + r * 2.7);
                    c.stroke(&[(x, y + r * 0.6), knee, foot], 1.4 * s, 0.6 * s);
                }
            }
        }
        if sea && segs >= 2 {
            let (tx, ty) = pts[0];
            let tr = radii[0] * 1.8;
            let tail = move |px: f64, py: f64| ellipse(px, py, (tx - tr * 0.8, ty), tr * 0.6, tr, 0.0);
            c.shape(&tail, (tx - tr * 1.6, ty - tr, tx, ty + tr), 1.1 * s, hatch, 0.45);
        }
    }
    c.shape(&body, bb, 1.8 * s, hatch, 0.55);
    if rough > 0.35 || l.has(HARD_PARTS) {
        c.fringe(&body, bb, (7.0 - 3.0 * rough.min(1.0)) * s, 3.5 * s);
    } else if rough < -0.2 {
        c.stipple(&body, bb, 4.0, seed ^ 0x57);
    }
    // Segment rings: every joint on a burrower, the main joints otherwise.
    for (i, w) in pts.windows(2).enumerate() {
        if !burrower && i == 0 {
            continue;
        }
        let (x, y) = (0.5 * (w[0].0 + w[1].0), 0.5 * (w[0].1 + w[1].1));
        let r = 0.5 * (radii[i] + radii[i + 1]);
        c.stroke(&[(x - 1.5 * s, y - r * 0.85), (x + 0.5 * s, y), (x - 1.0 * s, y + r * 0.85)], 0.9 * s, 0.5 * s);
    }
    // Head: an eye, feelers, and hands for tool users.
    let (hx, hy) = *pts.last().unwrap_or(&(cx, cy));
    let hr = *radii.last().unwrap_or(&girth);
    if l.has(EYES) {
        eye(c, hx + hr * 0.35, hy - hr * 0.2, (0.38 * hr).max(3.0 * s), s);
    } else {
        c.disc(hx + hr * 0.35, hy - hr * 0.2, 1.8 * s);
    }
    if l.form[3] > 0.0 {
        for k in [-1.0, 1.0] {
            let tip = (hx + hr * 2.6, hy - hr * (1.6 + 0.5 * k));
            c.stroke(&[(hx + hr * 0.6, hy - hr * 0.5), (hx + hr * 1.6, hy - hr * (1.3 + 0.2 * k)), tip], 0.9 * s, 0.3 * s);
        }
    }
    if l.has(TOOL_USE) {
        let (sx, sy) = pts[pts.len().saturating_sub(2)];
        c.stroke(&[(sx, sy), (sx + hr * 1.5, sy + hr * 0.6), (sx + hr * 2.4, sy + hr * 0.2)], 1.4 * s, 0.6 * s);
        c.stroke(&[(sx + hr * 2.4, sy - hr * 0.8), (sx + hr * 2.2, sy + hr * 1.4)], 1.6 * s, 1.0 * s);
    }
}

#[cfg(test)]
mod tests {
    use crate::{Params, World};

    /// Plates are deterministic, inked and coloured, and leave the world
    /// unchanged.
    #[test]
    fn plates_draw_and_change_nothing() {
        let mut w = World::new(4, 6, Params::default());
        for _ in 0..20 {
            w.step(1e5);
        }
        let before = w.snapshot_bytes().unwrap();
        for l in w.life.lineages.iter().take(6) {
            let a = w.life.plate(l, 128);
            let b = w.life.plate(l, 128);
            assert_eq!(a.rgba, b.rgba, "deterministic");
            assert_eq!(a.rgba.len(), 128 * 128 * 4);
            let dark = a.rgba.chunks(4).filter(|p| p[0] < 110).count();
            assert!(dark > 120, "too little ink: {dark}");
        }
        assert!(w.snapshot_bytes().unwrap() == before);
    }
}
