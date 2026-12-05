//! Specimen plates: procedural line art in the style of early
//! natural-history engravings, hand-coloured (DESIGN.md, part 3b).
//!
//! What is drawn comes from data (`sim::bodies`): a body plan picks one of
//! the frames below (a bell, a sea lily, a four-legged walker, a palm) and
//! its parameter ranges, and the lineage's traits add marks (eyes, fur,
//! hands, flowers). Frames build lists of drawing steps with the anatomy
//! marks attach to, so a body can be drawn again small (a school, a young
//! one) and marks go behind or in front of it.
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

use std::borrow::Cow;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;

use crate::bodies::{Frame, Plan};
use crate::dmath::DetMath;
use crate::evolution::innov::*;
use crate::evolution::{Evolution, Habitat, Lineage};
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

// ------------------------------------------------------------ drawing lists

type P = (f64, f64);
type BBox = (f64, f64, f64, f64);
type Field = Rc<dyn Fn(f64, f64) -> f64>;

/// One drawing step. Frames and marks build lists of these, so a body can
/// be drawn again smaller (a school, a young one) and marks can go behind
/// or in front of it.
enum Op {
    Shape(Field, BBox, f64, f64, f64),
    Stroke(Vec<P>, f64, f64),
    Stipple(Field, BBox, f64, u64),
    Fringe(Field, BBox, f64, f64),
    Disc(f64, f64, f64),
}

impl Canvas {
    fn run(&mut self, ops: &[Op]) {
        for op in ops {
            match op {
                Op::Shape(f, bb, line, hatch, wash) => self.shape(&**f, *bb, *line, *hatch, *wash),
                Op::Stroke(pts, a, b) => self.stroke(pts, *a, *b),
                Op::Stipple(f, bb, d, seed) => self.stipple(&**f, *bb, *d, *seed),
                Op::Fringe(f, bb, every, len) => self.fringe(&**f, *bb, *every, *len),
                Op::Disc(x, y, r) => self.disc(*x, *y, *r),
            }
        }
    }
}

/// Steps moved and scaled: `p` → `p·sc + d`.
fn moved(ops: Vec<Op>, sc: f64, dx: f64, dy: f64) -> Vec<Op> {
    let pt = move |q: P| (q.0 * sc + dx, q.1 * sc + dy);
    let bm = move |b: BBox| (b.0 * sc + dx, b.1 * sc + dy, b.2 * sc + dx, b.3 * sc + dy);
    let fm = move |f: Field| -> Field { Rc::new(move |x, y| f((x - dx) / sc, (y - dy) / sc) * sc) };
    let w = move |x: f64| x * (0.4 + 0.6 * sc);
    ops.into_iter()
        .map(|op| match op {
            Op::Shape(f, b, line, hatch, wash) => Op::Shape(fm(f), bm(b), w(line), hatch, wash * 0.8),
            Op::Stroke(pts, a, b) => Op::Stroke(pts.into_iter().map(pt).collect(), w(a), w(b)),
            Op::Stipple(f, b, d, seed) => Op::Stipple(fm(f), bm(b), d, seed),
            Op::Fringe(f, b, every, len) => Op::Fringe(fm(f), bm(b), every * sc, len * sc),
            Op::Disc(x, y, r) => Op::Disc(x * sc + dx, y * sc + dy, r * sc),
        })
        .collect()
}

/// A frame's drawing and the anatomy marks attach to. Points are in
/// pixels, y down; heads face right.
#[derive(Default)]
struct Sketch {
    ops: Vec<Op>,
    body: Option<(Field, BBox)>,
    /// Centre and radius.
    head: Option<(f64, f64, f64)>,
    /// Tip and the outward direction, radians.
    tail: Option<(f64, f64, f64)>,
    /// Points along the body's midline, with the body's half-thickness.
    back: Vec<(f64, f64, f64)>,
    /// Where hands are, and the direction the limb points.
    hands: Vec<(f64, f64, f64)>,
    /// Branch, leaf, arm and tentacle ends, with their direction.
    tips: Vec<(f64, f64, f64)>,
    /// A producer's stem, base first.
    stem: Vec<P>,
    ground: Option<f64>,
}

impl Sketch {
    fn shape(&mut self, f: impl Fn(f64, f64) -> f64 + 'static, bb: BBox, line: f64, hatch: f64, wash: f64) -> Field {
        let f: Field = Rc::new(f);
        self.ops.push(Op::Shape(f.clone(), bb, line, hatch, wash));
        f
    }

    /// The main body: drawn, and remembered for marks.
    fn body(&mut self, f: impl Fn(f64, f64) -> f64 + 'static, bb: BBox, line: f64, hatch: f64, wash: f64) -> Field {
        let f = self.shape(f, bb, line, hatch, wash);
        self.body = Some((f.clone(), bb));
        f
    }

    fn stroke(&mut self, pts: &[P], w0: f64, w1: f64) {
        self.ops.push(Op::Stroke(pts.to_vec(), w0, w1));
    }

    fn disc(&mut self, x: f64, y: f64, r: f64) {
        self.ops.push(Op::Disc(x, y, r));
    }

    fn stipple(&mut self, f: &Field, bb: BBox, density: f64, seed: u64) {
        self.ops.push(Op::Stipple(f.clone(), bb, density, seed));
    }

    fn fringe(&mut self, f: &Field, bb: BBox, every: f64, len: f64) {
        self.ops.push(Op::Fringe(f.clone(), bb, every, len));
    }

    fn ring(&mut self, x: f64, y: f64, r: f64, w: f64) {
        self.stroke(&circle(x, y, r, 18), w, w);
    }
}

fn circle(x: f64, y: f64, r: f64, k: usize) -> Vec<P> {
    (0..=k)
        .map(|i| {
            let a = i as f64 / k as f64 * TAU;
            (x + r * a.cos_d(), y + r * a.sin_d())
        })
        .collect()
}

fn around(at: P, r: f64) -> BBox {
    (at.0 - r, at.1 - r, at.0 + r, at.1 + r)
}

/// Signed distance to a polygon (negative inside).
fn polygon(px: f64, py: f64, v: &[P]) -> f64 {
    let mut d = (px - v[0].0).powi(2) + (py - v[0].1).powi(2);
    let mut sign = 1.0;
    let mut j = v.len() - 1;
    for i in 0..v.len() {
        let e = (v[j].0 - v[i].0, v[j].1 - v[i].1);
        let w = (px - v[i].0, py - v[i].1);
        let t = ((w.0 * e.0 + w.1 * e.1) / (e.0 * e.0 + e.1 * e.1).max(1e-12)).clamp(0.0, 1.0);
        let b = (w.0 - e.0 * t, w.1 - e.1 * t);
        d = d.min(b.0 * b.0 + b.1 * b.1);
        let (c1, c2, c3) = (py >= v[i].1, py < v[j].1, e.0 * w.1 > e.1 * w.0);
        if (c1 && c2 && c3) || (!c1 && !c2 && !c3) {
            sign = -sign;
        }
        j = i;
    }
    sign * d.sqrt()
}

fn bbox_of(v: &[P], pad: f64) -> BBox {
    let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in v {
        b = (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1));
    }
    (b.0 - pad, b.1 - pad, b.2 + pad, b.3 + pad)
}

/// A smooth body along a chain of points with radii.
fn chain_field(pts: Vec<P>, radii: Vec<f64>) -> impl Fn(f64, f64) -> f64 + 'static {
    move |px, py| {
        if pts.len() == 1 {
            return ellipse(px, py, pts[0], radii[0], radii[0], 0.0);
        }
        let mut d = f64::MAX;
        for i in 0..pts.len() - 1 {
            d = smin(d, capsule(px, py, pts[i], pts[i + 1], 0.5 * (radii[i] + radii[i + 1])), 6.0);
        }
        d
    }
}

fn chain_bbox(pts: &[P], radii: &[f64]) -> BBox {
    let r = radii.iter().cloned().fold(0.0, f64::max);
    bbox_of(pts, r + 2.0)
}

// ------------------------------------------------------------ plate

/// Per-genus numbers: the frame's parameters, drawn once from the plan's
/// ranges, then a stream for the frame's own choices.
struct Build {
    r: Rng,
    vals: Vec<(&'static str, f64)>,
}

impl Build {
    fn new(seed: u64, frame: &Frame, plan: Option<&Plan>) -> Build {
        let mut r = Rng::new(seed);
        let vals = frame
            .params
            .iter()
            .map(|&(k, lo, hi)| {
                let [a, b] = plan.and_then(|p| p.params.get(k)).copied().unwrap_or([lo, hi]);
                (k, a + (b - a) * r.f64())
            })
            .collect();
        Build { r, vals }
    }

    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        self.r.range(lo, hi)
    }

    fn p(&self, k: &str) -> f64 {
        self.vals.iter().find(|v| v.0 == k).map(|v| v.1).unwrap_or_else(|| panic!("frame parameter `{k}`"))
    }

    fn count(&self, k: &str) -> usize {
        self.p(k).round().max(0.0) as usize
    }
}

/// What every frame and mark is drawn with.
struct Ctx<'a> {
    l: &'a Lineage,
    /// Pixels per plate unit (256 px plate = 1).
    s: f64,
    /// Plate size, pixels.
    n: f64,
    seed: u64,
    marks: &'a [&'static str],
}

impl Ctx<'_> {
    fn has(&self, m: &str) -> bool {
        self.marks.contains(&m)
    }

    fn rng(&self, salt: u64) -> Rng {
        Rng::new(self.seed ^ salt)
    }

    fn sea(&self) -> bool {
        self.l.habitat == Habitat::Sea
    }
}

impl Evolution {
    /// The plate's own seed, its genus seed, and the lineage as drawn (a
    /// convergent body plan takes the attractor's form and seed, so it looks
    /// the same whoever reaches it).
    pub fn plate_seeds<'a>(&self, l: &'a Lineage) -> (u64, u64, Cow<'a, Lineage>) {
        let seed = self.name_style ^ (l.node as u64 + 1).wrapping_mul(0x2545_f491_4f6c_dd1d);
        let genus_seed = self.name_style ^ (l.genus as u64 + 7).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        match l.converged.and_then(|k| self.attractors.get(k as usize).map(|a| (k, a))) {
            Some((k, a)) => {
                let mut c = l.clone();
                c.form = a.form;
                (seed, self.name_style ^ (k as u64 + 1).wrapping_mul(0xa7c0_93e5_11d5_f00d), Cow::Owned(c))
            }
            None => (seed, genus_seed, Cow::Borrowed(l)),
        }
    }

    /// The specimen plate for lineage `l`, `size` px square (256 for a card).
    pub fn plate(&self, l: &Lineage, size: usize) -> Plate {
        let (_, genus_seed, drawn) = self.plate_seeds(l);
        let chosen = self.choose_body(&drawn, genus_seed);
        self.plate_as(l, chosen, size)
    }

    /// The plate for `l` drawn with a given plan (a gallery of plans; the
    /// plate itself uses `choose_body`).
    pub fn plate_as(&self, l: &Lineage, chosen: crate::bodies::Chosen<'_>, size: usize) -> Plate {
        let (seed, genus_seed, l) = self.plate_seeds(l);
        let l = l.as_ref();
        let marks = self.marks_for(l, chosen.plan);
        let s = size as f64 / 256.0;
        let ctx = Ctx { l, s, n: size as f64, seed, marks: &marks };
        let sketch = draw_frame(chosen.frame.name, &ctx, &mut Build::new(genus_seed, chosen.frame, chosen.plan));
        // The same body without marks, for copies (a school, a young one).
        let bare = || {
            let plain = Ctx { marks: &[], ..ctx };
            draw_frame(chosen.frame.name, &plain, &mut Build::new(genus_seed, chosen.frame, chosen.plan)).ops
        };
        let mut c = Canvas::new(size, seed);
        let mut behind = Sketch::default();
        marks_behind(&ctx, &sketch, &mut behind, &bare);
        c.run(&behind.ops);
        c.run(&sketch.ops);
        let mut front = Sketch::default();
        marks_front(&ctx, &sketch, &mut front);
        c.run(&front.ops);
        // Ruled double border.
        let (m, n) = (8.0 * s, size as f64);
        for inset in [m, m + 3.0 * s] {
            let pts = [(inset, inset), (n - inset, inset), (n - inset, n - inset), (inset, n - inset), (inset, inset)];
            c.stroke(&pts, 0.9 * s, 0.9 * s);
        }
        Plate { size, rgba: c.finish(tint(l), seed) }
    }
}

fn draw_frame(name: &str, c: &Ctx, b: &mut Build) -> Sketch {
    match name {
        "cells" => cells(c, b),
        "filaments" => filaments(c, b),
        "spirals" => spirals(c, b),
        "colony" => colony(c, b),
        "diatoms" => diatoms(c, b),
        "coccoliths" => coccoliths(c, b),
        "branching" => branching(c, b),
        "palm" => palm(c, b),
        "conifer" => conifer(c, b),
        "rosette" => rosette(c, b),
        "grass" => grass(c, b),
        "kelp" => kelp(c, b),
        "cushion" => cushion(c, b),
        "column" => column(c, b),
        "fern" => fern(c, b),
        "worm" => worm(c, b),
        "radial" => radial(c, b),
        "shell" => shell(c, b),
        "bell" => bell(c, b),
        "stalk" => stalk(c, b),
        "vase" => vase(c, b),
        "fish" => fish(c, b),
        "ray" => ray(c, b),
        "quadruped" => quadruped(c, b),
        "biped" => biped(c, b),
        "cephalopod" => cephalopod(c, b),
        "serpent" => serpent(c, b),
        "arthropod" => arthropod(c, b),
        _ => chain(c, b),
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

// ------------------------------------------------------------ microbes

/// The lens: a ruled circle; returns its centre and radius.
fn lens(k: &mut Sketch, c: &Ctx) -> (f64, f64, f64) {
    let (x, y, r) = (c.n * 0.5, c.n * 0.5, c.n * 0.36);
    k.stroke(&circle(x, y, r, 96), 1.6 * c.s, 1.6 * c.s);
    (x, y, r)
}

/// One cell, with the marks microbes carry.
fn cell(k: &mut Sketch, c: &Ctx, at: P, rx: f64, ry: f64, rot: f64, salt: u64) {
    let s = c.s;
    let bb = around(at, rx.max(ry) + 2.0);
    let f = k.shape(move |px, py| ellipse(px, py, at, rx, ry, rot), bb, 1.0 * s, 0.0, 0.45);
    k.stipple(&f, bb, 3.0, c.seed ^ salt);
    if c.l.form[2] > 0.3 || c.has("cilia") {
        k.fringe(&f, bb, 3.0 * s, 2.5 * s);
    }
    if c.has("vesicles") {
        for t in [-0.45, 0.0, 0.45] {
            k.ring(at.0 + t * rx * rot.cos_d(), at.1 + t * rx * rot.sin_d(), 0.22 * rx.min(ry), 0.5 * s);
        }
    }
    if c.has("endospore") {
        let (ex, ey) = (rx * 0.4, ry * 0.4);
        k.shape(move |px, py| ellipse(px, py, at, ex, ey, rot), around(at, ex + 1.0), 0.8 * s, 1.2 * s, 0.7);
    }
    if c.has("glow") {
        k.disc(at.0, at.1, 0.8 * s);
    }
}

fn cells(c: &Ctx, b: &mut Build) -> Sketch {
    let mut k = Sketch::default();
    let (ox, oy, rad) = lens(&mut k, c);
    let rod = b.p("rod") > 0.5;
    let chained = b.p("chain") > 0.5;
    let size = b.p("cell") * c.s;
    let mut r = c.rng(0xce11);
    for _ in 0..b.count("count") {
        let a = r.range(0.0, TAU);
        let d = rad * 0.78 * r.f64().sqrt();
        let (x, y) = (ox + d * a.cos_d(), oy + d * a.sin_d());
        let rot = r.range(0.0, PI);
        let links = if chained { 2 + r.below(3) } else { 1 };
        for j in 0..links {
            let at = (x + j as f64 * size * 1.9 * rot.cos_d(), y + j as f64 * size * 1.9 * rot.sin_d());
            let (rx, ry) = if rod { (size * 1.6, size * 0.6) } else { (size, size) };
            cell(&mut k, c, at, rx, ry, rot, j as u64 * 31 + x as u64);
        }
    }
    k
}

fn filaments(c: &Ctx, b: &mut Build) -> Sketch {
    let mut k = Sketch::default();
    let (ox, oy, rad) = lens(&mut k, c);
    let size = b.p("cell") * c.s;
    let curl = b.p("curl");
    let mut r = c.rng(0xf11a);
    for i in 0..b.count("strands") {
        let a0 = r.range(0.0, TAU);
        let d0 = rad * 0.6 * r.f64().sqrt();
        let (mut x, mut y) = (ox + d0 * a0.cos_d(), oy + d0 * a0.sin_d());
        let mut a = r.range(0.0, TAU);
        for j in 0..40 {
            if ((x - ox).powi(2) + (y - oy).powi(2)).sqrt() > rad * 0.86 {
                break;
            }
            cell(&mut k, c, (x, y), size * 1.05, size * 0.75, a, (i * 64 + j) as u64);
            a += curl * 0.35 * (j as f64 * 0.7 + i as f64).sin_d() + r.range(-0.08, 0.08);
            x += size * 2.0 * a.cos_d();
            y += size * 2.0 * a.sin_d();
        }
    }
    k
}

fn spirals(c: &Ctx, b: &mut Build) -> Sketch {
    let mut k = Sketch::default();
    let (ox, oy, rad) = lens(&mut k, c);
    let (size, turns) = (b.p("cell") * c.s, b.p("turns"));
    let mut r = c.rng(0x5b1a);
    for _ in 0..b.count("count") {
        let a = r.range(0.0, TAU);
        let d = rad * 0.7 * r.f64().sqrt();
        let (x, y, rot) = (ox + d * a.cos_d(), oy + d * a.sin_d(), r.range(0.0, PI));
        let len = size * 12.0;
        let pts: Vec<P> = (0..=40)
            .map(|i| {
                let t = i as f64 / 40.0;
                let (u, v) = (-0.5 * len + len * t, size * 1.3 * (turns * TAU * t).sin_d());
                (x + u * rot.cos_d() - v * rot.sin_d(), y + u * rot.sin_d() + v * rot.cos_d())
            })
            .collect();
        k.stroke(&pts, size * 0.9, size * 0.7);
        if c.has("cilia") || c.l.form[2] > 0.3 {
            let end = pts[40];
            let tail: Vec<P> = (0..=10).map(|i| (end.0 + i as f64 * size * rot.cos_d(), end.1 + i as f64 * size * rot.sin_d() + size * (i as f64).sin_d())).collect();
            k.stroke(&tail, 0.5 * c.s, 0.2 * c.s);
        }
    }
    k
}

fn colony(c: &Ctx, b: &mut Build) -> Sketch {
    let mut k = Sketch::default();
    let (ox, oy, rad) = lens(&mut k, c);
    let balls = b.count("balls").max(1);
    let big = b.p("radius") * c.n;
    let per = b.count("cells");
    let mut r = c.rng(0xc010);
    for i in 0..balls {
        let rr = big * if i == 0 { 1.0 } else { r.range(0.45, 0.75) };
        let room = (rad * 0.9 - rr).max(0.0);
        let (a, d) = (r.range(0.0, TAU), if i == 0 { 0.0 } else { room * r.range(0.4, 1.0) });
        let at = (ox + d * a.cos_d(), oy + d * a.sin_d());
        k.shape(move |px, py| ellipse(px, py, at, rr, rr, 0.0), around(at, rr + 2.0), 1.0 * c.s, 0.0, 0.2);
        let n = ((per as f64) * rr / big).max(8.0) as usize;
        for j in 0..n {
            let t = j as f64 / n as f64 * TAU;
            let p = (at.0 + rr * 0.9 * t.cos_d(), at.1 + rr * 0.9 * t.sin_d());
            let cr = (rr * 0.07).max(1.2 * c.s);
            cell(&mut k, c, p, cr, cr, 0.0, (i * 512 + j) as u64);
        }
        for _ in 0..1 + r.below(3) {
            let (a2, d2) = (r.range(0.0, TAU), rr * r.range(0.1, 0.45));
            let q = (at.0 + d2 * a2.cos_d(), at.1 + d2 * a2.sin_d());
            let qr = rr * r.range(0.18, 0.28);
            let f = k.shape(move |px, py| ellipse(px, py, q, qr, qr, 0.0), around(q, qr + 2.0), 0.8 * c.s, 1.6 * c.s, 0.45);
            k.stipple(&f, around(q, qr), 4.0, c.seed ^ j_salt(i));
        }
    }
    k
}

fn j_salt(i: usize) -> u64 {
    0xd00d ^ (i as u64).wrapping_mul(0x9e37)
}

fn diatoms(c: &Ctx, b: &mut Build) -> Sketch {
    let mut k = Sketch::default();
    let (ox, oy, rad) = lens(&mut k, c);
    let count = b.count("count").max(1);
    let ribs = b.count("ribs");
    let pennate = b.p("pennate") > 0.5;
    let size = rad * 0.75 / (count as f64).sqrt();
    let mut r = c.rng(0xd1a7);
    let mut placed: Vec<P> = Vec::new();
    for _ in 0..count * 6 {
        if placed.len() == count {
            break;
        }
        let (a, d) = (r.range(0.0, TAU), rad * 0.7 * r.f64().sqrt());
        let at = (ox + d * a.cos_d(), oy + d * a.sin_d());
        if placed.iter().any(|q| (q.0 - at.0).hypot_d(q.1 - at.1) < size * 1.6) {
            continue;
        }
        placed.push(at);
        let rot = r.range(0.0, PI);
        let (rx, ry) = if pennate { (size * 1.1, size * 0.32) } else { (size * 0.75, size * 0.75) };
        k.shape(move |px, py| ellipse(px, py, at, rx, ry, rot), around(at, rx + 2.0), 1.4 * c.s, 0.0, 0.4);
        k.shape(move |px, py| ellipse(px, py, at, rx * 0.82, ry * 0.75, rot), around(at, rx), 0.6 * c.s, 0.0, 0.0);
        let (co, si) = (rot.cos_d(), rot.sin_d());
        if pennate {
            k.stroke(&[(at.0 - rx * 0.8 * co, at.1 - rx * 0.8 * si), (at.0 + rx * 0.8 * co, at.1 + rx * 0.8 * si)], 0.7 * c.s, 0.7 * c.s);
            for j in 0..ribs {
                let t = -0.85 + 1.7 * (j as f64 + 0.5) / ribs as f64;
                let h = ry * 0.85 * (1.0 - t * t).sqrt();
                let (x, y) = (at.0 + t * rx * co, at.1 + t * rx * si);
                k.stroke(&[(x - h * si, y + h * co), (x + h * si, y - h * co)], 0.5 * c.s, 0.5 * c.s);
            }
        } else {
            k.ring(at.0, at.1, rx * 0.25, 0.6 * c.s);
            for j in 0..ribs {
                let a = j as f64 / ribs as f64 * TAU;
                k.stroke(&[(at.0 + rx * 0.3 * a.cos_d(), at.1 + rx * 0.3 * a.sin_d()), (at.0 + rx * 0.92 * a.cos_d(), at.1 + rx * 0.92 * a.sin_d())], 0.5 * c.s, 0.3 * c.s);
            }
        }
    }
    k
}

fn coccoliths(c: &Ctx, b: &mut Build) -> Sketch {
    let mut k = Sketch::default();
    let (ox, oy, rad) = lens(&mut k, c);
    let count = b.count("count").max(1);
    let plates = b.count("plates");
    let size = rad * 0.55 / (count as f64).sqrt();
    let mut r = c.rng(0xc0cc);
    for i in 0..count {
        let (a, d) = (r.range(0.0, TAU), rad * 0.65 * r.f64().sqrt());
        let at = (ox + d * a.cos_d(), oy + d * a.sin_d());
        let f = k.shape(move |px, py| ellipse(px, py, at, size, size, 0.0), around(at, size + 2.0), 1.0 * c.s, 1.8 * c.s, 0.4);
        k.stipple(&f, around(at, size), 2.0, c.seed ^ i as u64);
        for j in 0..plates {
            let t = (j as f64 + 0.5 * (i % 2) as f64) / plates as f64 * TAU;
            let p = (at.0 + size * t.cos_d(), at.1 + size * t.sin_d());
            let (px_, py_) = (size * 0.34, size * 0.17);
            let rot = t + FRAC_PI_2;
            k.shape(move |x, y| ellipse(x, y, p, px_, py_, rot), around(p, px_ + 1.0), 0.8 * c.s, 0.0, 0.55);
            k.shape(move |x, y| ellipse(x, y, p, px_ * 0.5, py_ * 0.4, rot), around(p, px_), 0.5 * c.s, 0.0, 0.0);
        }
    }
    k
}

// ------------------------------------------------------------ producers

/// The ground or sea floor; returns its height.
fn ground(k: &mut Sketch, c: &Ctx) -> f64 {
    let (n, s) = (c.n, c.s);
    let g = n * if c.sea() { 0.86 } else { 0.8 };
    if c.sea() {
        let pts: Vec<P> = (0..=24).map(|i| (n * 0.15 + i as f64 * n * 0.7 / 24.0, g + 1.5 * s * (i as f64 * 1.3).sin_d())).collect();
        k.stroke(&pts, 1.0 * s, 1.0 * s);
        let mut r = c.rng(0x5a4d);
        for _ in 0..40 {
            k.disc(r.range(n * 0.17, n * 0.83), g + r.range(2.0, 8.0) * s, 0.5 * s);
        }
    } else {
        k.stroke(&[(n * 0.2, g + 1.0), (n * 0.8, g - 1.0)], 1.2 * s, 0.8 * s);
        for j in 0..12 {
            let x = n * 0.22 + j as f64 * n * 0.05;
            k.stroke(&[(x, g + 3.0 * s), (x - 4.0 * s, g + 9.0 * s)], 0.7 * s, 0.3 * s);
        }
    }
    k.ground = Some(g);
    g
}

/// One branch and its children, L-system style; leaves at the tips.
#[allow(clippy::too_many_arguments)]
fn grow(
    k: &mut Sketch,
    from: P,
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
    k.stroke(&[from, mid, to], width, width * 0.7);
    if depth == 0 {
        if leaf > 0.0 {
            let rot = angle + r.range(-0.4, 0.4);
            let (lc, rx, ry) = ((to.0 + leaf * rot.cos_d(), to.1 + leaf * rot.sin_d()), leaf * 1.1, leaf * 0.4);
            k.shape(move |px, py| ellipse(px, py, lc, rx, ry, rot), around(lc, rx), 0.9, 2.2, 0.5);
            k.stroke(&[to, (lc.0 + rx * 0.8 * rot.cos_d(), lc.1 + rx * 0.8 * rot.sin_d())], 0.6, 0.2);
            k.tips.push((lc.0 + rx * rot.cos_d(), lc.1 + rx * rot.sin_d(), rot));
        }
        return;
    }
    for j in 0..forks {
        let f = if forks == 1 { 0.0 } else { j as f64 / (forks - 1) as f64 - 0.5 };
        let a = angle + f * 2.0 * spread + r.range(-0.12, 0.12);
        grow(k, to, a, len * r.range(0.66, 0.78), width * 0.68, depth - 1, spread, forks, leaf, sea, r);
    }
}

fn branching(c: &Ctx, b: &mut Build) -> Sketch {
    let (l, n, s) = (c.l, c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let base = (n * 0.5 + b.f(-10.0, 10.0) * s, g);
    let woody = l.has(LIGNIN);
    let spread = 0.35 + 0.25 * (l.form[0] + 1.5) / 3.0 + b.p("spread");
    let forks = if l.form[2] > 0.0 { 3 } else { 2 };
    let depth = if woody { 5 } else { 4 } - u32::from(b.p("depth") < 0.3);
    let len = n * if woody { 0.2 } else { 0.17 } * b.f(0.9, 1.1);
    let trunk = if woody { 7.0 } else { 3.0 } * s;
    let leaf = (6.0 + 4.0 * (l.form[3] + 1.5) / 3.0) * s * b.p("leaf");
    let mut r = c.rng(0xb4a);
    k.stem = vec![base, (base.0, base.1 - len)];
    grow(&mut k, base, -FRAC_PI_2, len, trunk, depth, spread, forks, leaf, c.sea(), &mut r);
    k
}

fn palm(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let (h, lean, droop) = (b.p("height") * n, b.p("lean") * n, b.p("droop"));
    let bx = n * 0.5 - 0.5 * lean;
    let trunk: Vec<P> = (0..=12).map(|i| {
        let t = i as f64 / 12.0;
        (bx + lean * t * t, g - h * t)
    }).collect();
    k.stroke(&trunk, 6.0 * s, 3.5 * s);
    for w in trunk.windows(2) {
        k.stroke(&[(w[0].0 - 3.0 * s, w[0].1), (w[0].0 + 3.0 * s, w[0].1 - 1.5 * s)], 0.7 * s, 0.7 * s);
    }
    let top = trunk[12];
    let fronds = b.count("fronds").max(3);
    let len = n * 0.24;
    for i in 0..fronds {
        let a = -PI + PI * (i as f64 + 0.5) / fronds as f64;
        let pts: Vec<P> = (0..=14).map(|j| {
            let t = j as f64 / 14.0;
            (top.0 + len * t * a.cos_d(), top.1 + len * t * a.sin_d() + droop * len * t * t)
        }).collect();
        k.stroke(&pts, 1.8 * s, 0.4 * s);
        for w in pts.windows(2).skip(1) {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let dl = dx.hypot_d(dy).max(1e-9);
            for side in [-1.0, 1.0] {
                let (nx, ny) = (-dy / dl * side, dx / dl * side);
                let ll = 7.0 * s;
                k.stroke(&[w[0], (w[0].0 + ll * (nx * 0.7 + dx / dl * 0.3), w[0].1 + ll * (ny * 0.7 + dy / dl * 0.3) + 2.0 * s)], 0.6 * s, 0.2 * s);
            }
        }
        let e = pts[14];
        k.tips.push((e.0, e.1, a));
    }
    k.stem = trunk;
    k
}

fn conifer(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let (h, w) = (b.p("height") * n, b.p("width") * n);
    let x = n * 0.5;
    k.stroke(&[(x, g), (x, g - h)], 5.0 * s, 1.5 * s);
    let tiers = b.count("tiers").max(2);
    let th = h * 0.85 / tiers as f64 * 1.35;
    for i in 0..tiers {
        let f = (i + 1) as f64 / tiers as f64;
        let y = g - h + h * 0.82 * i as f64 / tiers as f64;
        let half = w * f * b.f(0.85, 1.05);
        let v = vec![(x, y - th * 0.25), (x + half, y + th), (x + half * 0.3, y + th * 0.85), (x - half * 0.3, y + th * 0.85), (x - half, y + th)];
        let bb = bbox_of(&v, 2.0);
        k.shape(move |px, py| polygon(px, py, &v), bb, 1.2 * s, 2.6 * s, 0.5);
        k.tips.push((x + half, y + th, 0.4));
        k.tips.push((x - half, y + th, PI - 0.4));
    }
    k.tips.push((x, g - h - th * 0.25, -FRAC_PI_2));
    k.stem = vec![(x, g), (x, g - h)];
    k
}

fn rosette(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let base = (n * 0.5, g - 2.0 * s);
    let leaves = b.count("leaves").max(3);
    let (len, wid) = (b.p("length") * n, b.p("width"));
    let mut r = c.rng(0x2053);
    for i in 0..leaves {
        let a = -PI + 0.25 + (PI - 0.5) * (i as f64 + 0.5) / leaves as f64 + r.range(-0.08, 0.08);
        let ll = len * r.range(0.75, 1.1);
        let lc = (base.0 + 0.5 * ll * a.cos_d(), base.1 + 0.5 * ll * a.sin_d());
        let (rx, ry) = (0.5 * ll, 0.5 * ll * wid);
        k.shape(move |px, py| ellipse(px, py, lc, rx, ry, a), around(lc, rx + 1.0), 1.0 * s, 2.2 * s, 0.5);
        k.stroke(&[base, (base.0 + ll * 0.9 * a.cos_d(), base.1 + ll * 0.9 * a.sin_d())], 0.7 * s, 0.2 * s);
        k.tips.push((base.0 + ll * a.cos_d(), base.1 + ll * a.sin_d(), a));
    }
    k.stem = vec![base, (base.0, base.1 - len * 0.3)];
    k
}

fn grass(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let tufts = b.count("tufts").max(1);
    let (blades, h) = (b.count("blades").max(2), b.p("height") * n);
    let mut r = c.rng(0x62a5);
    for i in 0..tufts {
        let bx = n * (0.25 + 0.5 * (i as f64 + 0.5) / tufts as f64) + r.range(-6.0, 6.0) * s;
        for _ in 0..blades {
            let a = -FRAC_PI_2 + r.range(-0.55, 0.55);
            let hh = h * r.range(0.55, 1.0);
            let bend = r.range(-0.25, 0.25) * hh;
            let pts: Vec<P> = (0..=8).map(|j| {
                let t = j as f64 / 8.0;
                (bx + hh * t * a.cos_d() + bend * t * t, g + hh * t * a.sin_d())
            }).collect();
            k.stroke(&pts, 1.6 * s, 0.3 * s);
            let e = pts[8];
            k.tips.push((e.0, e.1, a));
        }
        k.stem.push((bx, g));
    }
    k
}

fn kelp(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let stipes = b.count("stipes").max(1);
    let (blades, wave) = (b.count("blades").max(2), b.p("wave"));
    let mut r = c.rng(0xce1b);
    for i in 0..stipes {
        let bx = n * (0.3 + 0.4 * (i as f64 + 0.5) / stipes as f64);
        let h = n * r.range(0.55, 0.72);
        let ph = r.range(0.0, TAU);
        let pts: Vec<P> = (0..=30).map(|j| {
            let t = j as f64 / 30.0;
            (bx + wave * n * 0.08 * (t * 3.0 * PI + ph).sin_d() * t, g - h * t)
        }).collect();
        k.stroke(&pts, 2.2 * s, 1.0 * s);
        for f in [-1.0, -0.4, 0.4, 1.0] {
            k.stroke(&[(bx, g), (bx + f * 7.0 * s, g + 3.0 * s)], 1.0 * s, 0.4 * s);
        }
        for j in 0..blades {
            let t = (j + 1) as f64 / (blades + 1) as f64;
            let p = pts[(t * 30.0) as usize];
            let side = if j % 2 == 0 { 1.0 } else { -1.0 };
            let a = -FRAC_PI_2 + side * 0.9;
            let (rx, ry) = (n * 0.06, n * 0.016);
            let lc = (p.0 + rx * a.cos_d(), p.1 + rx * a.sin_d());
            k.shape(move |px, py| ellipse(px, py, lc, rx, ry, a), around(lc, rx + 1.0), 0.9 * s, 2.0 * s, 0.5);
            k.ring(p.0 + 2.0 * s * a.cos_d(), p.1 + 2.0 * s * a.sin_d(), 2.2 * s, 0.7 * s);
            k.tips.push((lc.0 + rx * a.cos_d(), lc.1 + rx * a.sin_d(), a));
        }
        k.stem.push((bx, g));
    }
    k
}

fn cushion(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let mounds = b.count("mounds").max(1);
    let mut r = c.rng(0xc05);
    for i in 0..mounds {
        let rad = b.p("radius") * n * r.range(0.7, 1.1);
        let at = (n * (0.3 + 0.4 * (i as f64 + 0.5) / mounds as f64), g);
        let f = k.shape(move |px, py| ellipse(px, py, at, rad, rad * 0.6, 0.0).max(py - at.1), around(at, rad + 2.0), 1.4 * s, 2.8 * s, 0.55);
        k.stipple(&f, around(at, rad), 6.0, c.seed ^ i as u64);
        if i == 0 {
            k.body = Some((f.clone(), around(at, rad)));
        }
        for _ in 0..4 {
            let x = at.0 + r.range(-0.6, 0.6) * rad;
            let top = at.1 - rad * 0.6 * (1.0 - ((x - at.0) / rad).powi(2)).max(0.0).sqrt();
            let h = r.range(8.0, 16.0) * s;
            k.stroke(&[(x, top), (x + 1.5 * s, top - h)], 0.7 * s, 0.4 * s);
            k.disc(x + 1.5 * s, top - h, 1.4 * s);
            k.tips.push((x + 1.5 * s, top - h, -FRAC_PI_2));
        }
        k.stem.push(at);
    }
    k
}

fn column(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let (h, w) = (b.p("height") * n, n * 0.055);
    let x = n * 0.5;
    let mut caps: Vec<(P, P, f64)> = vec![((x, g), (x, g - h), w)];
    let mut r = c.rng(0xcac7);
    for i in 0..b.count("arms") {
        let side = if i % 2 == 0 { 1.0 } else { -1.0 };
        let y = g - h * r.range(0.3, 0.65);
        let out = (x + side * n * r.range(0.08, 0.12), y);
        let up = (out.0, y - n * r.range(0.1, 0.2));
        caps.push(((x, y), out, w * 0.65));
        caps.push((out, up, w * 0.65));
        k.tips.push((up.0, up.1 - w * 0.65, -FRAC_PI_2));
    }
    let cs = caps.clone();
    let f = k.body(
        move |px, py| cs.iter().fold(f64::MAX, |d, &(a, bb, rr)| smin(d, capsule(px, py, a, bb, rr), 3.0)).max(py - g),
        (x - n * 0.2, g - h - w, x + n * 0.2, g),
        1.6 * s,
        3.0 * s,
        0.55,
    );
    let _ = f;
    let ribs = b.count("ribs").max(2);
    for i in 0..ribs {
        let off = w * (-0.75 + 1.5 * i as f64 / (ribs - 1) as f64);
        k.stroke(&[(x + off, g - 2.0 * s), (x + off * 0.9, g - h + w * 0.6)], 0.6 * s, 0.4 * s);
    }
    k.tips.push((x, g - h - w, -FRAC_PI_2));
    k.stem = vec![(x, g), (x, g - h)];
    k
}

fn fern(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let trunk = b.p("trunk") * n;
    let x = n * 0.5;
    let top = (x, g - trunk);
    if trunk > 4.0 * s {
        k.stroke(&[(x, g), (x + 2.0 * s, g - trunk * 0.5), top], 6.0 * s, 4.5 * s);
    }
    let fronds = b.count("fronds").max(2);
    let leaflets = b.count("leaflets").max(4);
    let arch = b.p("arch");
    let len = n * (0.3 - 0.25 * trunk / n);
    let mut r = c.rng(0xfe2);
    for i in 0..fronds {
        let a = -PI + 0.45 + (PI - 0.9) * (i as f64 + 0.5) / fronds as f64 + r.range(-0.06, 0.06);
        let ll = len * r.range(0.8, 1.05);
        let at = |t: f64| (top.0 + ll * t * a.cos_d(), top.1 + ll * t * a.sin_d() + arch * ll * t * t);
        let pts: Vec<P> = (0..=16).map(|j| at(j as f64 / 16.0)).collect();
        k.stroke(&pts, 1.4 * s, 0.4 * s);
        for j in 1..leaflets {
            let t = j as f64 / leaflets as f64;
            let (p, q) = (at(t), at(t + 0.01));
            let dir = (q.1 - p.1).atan2_d(q.0 - p.0);
            let size = n * 0.032 * (1.0 - 0.7 * t);
            for side in [-1.0, 1.0] {
                let la = dir + side * 1.2;
                let lc = (p.0 + size * la.cos_d(), p.1 + size * la.sin_d());
                let (rx, ry) = (size, size * 0.35);
                k.shape(move |px, py| ellipse(px, py, lc, rx, ry, la), around(lc, rx + 1.0), 0.7 * s, 0.0, 0.45);
            }
        }
        let e = at(1.0);
        k.tips.push((e.0, e.1, a));
    }
    // A fiddlehead uncurling at the foot.
    let fh = (x + n * 0.07, g - 6.0 * s);
    let spiral: Vec<P> = (0..=30).map(|i| {
        let t = i as f64 / 30.0;
        let rr = 5.0 * s * (1.0 - t);
        (fh.0 + rr * (t * 9.0).cos_d(), fh.1 - 8.0 * s * (1.0 - t) + rr * (t * 9.0).sin_d())
    }).collect();
    k.stroke(&spiral, 1.0 * s, 0.4 * s);
    k.stem = vec![(x, g), top];
    k
}

// ------------------------------------------------------------ animals

/// The bilateral body: segments along a spine, head to the right, legs or
/// fins by habitat.
fn chain(c: &Ctx, b: &mut Build) -> Sketch {
    let (l, n, s) = (c.l, c.n, c.s);
    let mut k = Sketch::default();
    let (cx, cy) = (n * 0.5, n * 0.52);
    let rough = l.form[1];
    let segs = b.count("segs").max(2);
    let arch = b.p("arch") + 0.06 * l.form[0];
    let length = n * b.p("length");
    let girth = n * b.p("girth");
    let pts: Vec<P> = (0..segs)
        .map(|i| {
            let t = i as f64 / (segs - 1) as f64;
            (cx - length * 0.5 + length * t, cy - n * arch * 4.0 * t * (1.0 - t))
        })
        .collect();
    let radii: Vec<f64> = (0..segs)
        .map(|i| {
            let t = i as f64 / (segs - 1) as f64;
            girth * (0.55 + 0.6 * (PI * (0.15 + 0.7 * t)).sin_d()) * if i + 1 == segs { 0.85 } else { 1.0 }
        })
        .collect();
    let sea = c.sea();
    for (i, &(x, y)) in pts.iter().enumerate().skip(1).take(segs.saturating_sub(2).max(1)) {
        let r = radii[i];
        if sea {
            k.stroke(&[(x, y + r * 0.8), (x - r * 0.9, y + r * 1.9)], 1.2 * s, 0.4 * s);
        } else {
            for side in [-1.0, 1.0] {
                let knee = (x + side * r * 0.5, y + r * 1.6);
                let foot = (x + side * r * 0.2 - r * 0.6, y + r * 2.7);
                k.stroke(&[(x, y + r * 0.6), knee, foot], 1.4 * s, 0.6 * s);
                k.ground = Some(k.ground.unwrap_or(0.0).max(foot.1));
            }
        }
    }
    if sea {
        let (tx, ty) = pts[0];
        let tr = radii[0] * 1.8;
        k.shape(move |px, py| ellipse(px, py, (tx - tr * 0.8, ty), tr * 0.6, tr, 0.0), (tx - tr * 1.6, ty - tr, tx, ty + tr), 1.1 * s, 3.0 * s, 0.45);
    }
    let bb = chain_bbox(&pts, &radii);
    let body = k.body(chain_field(pts.clone(), radii.clone()), bb, 1.8 * s, 3.0 * s, 0.55);
    if rough > 0.35 {
        k.fringe(&body, bb, (7.0 - 3.0 * rough.min(1.0)) * s, 3.5 * s);
    } else if rough < -0.2 {
        k.stipple(&body, bb, 4.0, c.seed ^ 0x57);
    }
    for (i, w) in pts.windows(2).enumerate().skip(1) {
        let (x, y) = (0.5 * (w[0].0 + w[1].0), 0.5 * (w[0].1 + w[1].1));
        let r = 0.5 * (radii[i] + radii[i + 1]);
        k.stroke(&[(x - 1.5 * s, y - r * 0.85), (x + 0.5 * s, y), (x - 1.0 * s, y + r * 0.85)], 0.9 * s, 0.5 * s);
    }
    let (hx, hy) = pts[segs - 1];
    let hr = radii[segs - 1];
    if l.form[3] > 0.0 {
        feelers(&mut k, (hx, hy), hr, s);
    }
    if c.has("hands") || c.has("tool") || c.has("blade") {
        let (sx, sy) = pts[segs - 2];
        let hand = (sx + hr * 2.0, sy + hr * 0.5);
        k.stroke(&[(sx, sy), (sx + hr * 1.2, sy + hr * 0.9), hand], 1.4 * s, 0.8 * s);
        k.hands.push((hand.0, hand.1, -0.3));
    }
    k.head = Some((hx, hy, hr));
    k.tail = Some((pts[0].0 - radii[0], pts[0].1, PI));
    k.back = pts.iter().zip(&radii).map(|(p, r)| (p.0, p.1, *r)).collect();
    k
}

fn feelers(k: &mut Sketch, (hx, hy): P, hr: f64, s: f64) {
    for side in [-1.0, 1.0] {
        let tip = (hx + hr * 2.6, hy - hr * (1.6 + 0.5 * side));
        k.stroke(&[(hx + hr * 0.6, hy - hr * 0.5), (hx + hr * 1.6, hy - hr * (1.3 + 0.2 * side)), tip], 0.9 * s, 0.3 * s);
    }
}

fn worm(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let (cx, cy) = (n * 0.5, n * 0.52);
    let segs = b.count("segs").max(4);
    let (girth, wave) = (n * b.p("girth"), b.p("wave"));
    let length = n * 0.62;
    let pts: Vec<P> = (0..segs)
        .map(|i| {
            let t = i as f64 / (segs - 1) as f64;
            (cx - length * 0.5 + length * t, cy - n * wave * (t * 9.0).sin_d())
        })
        .collect();
    let radii: Vec<f64> = (0..segs).map(|i| girth * (0.7 + 0.3 * (PI * i as f64 / (segs - 1) as f64).sin_d())).collect();
    let bb = chain_bbox(&pts, &radii);
    k.body(chain_field(pts.clone(), radii.clone()), bb, 1.6 * s, 3.0 * s, 0.55);
    for (i, w) in pts.windows(2).enumerate() {
        let r = 0.5 * (radii[i] + radii[i + 1]);
        for f in [0.33, 0.66] {
            let (x, y) = (w[0].0 + f * (w[1].0 - w[0].0), w[0].1 + f * (w[1].1 - w[0].1));
            k.stroke(&[(x - 1.0 * s, y - r * 0.9), (x + 0.5 * s, y), (x - 0.5 * s, y + r * 0.9)], 0.7 * s, 0.4 * s);
        }
    }
    let last = segs - 1;
    k.head = Some((pts[last].0, pts[last].1, radii[last]));
    k.tail = Some((pts[0].0 - radii[0], pts[0].1, PI));
    k.back = pts.iter().zip(&radii).map(|(p, r)| (p.0, p.1, *r)).collect();
    k
}

fn radial(c: &Ctx, b: &mut Build) -> Sketch {
    let (l, n, s) = (c.l, c.n, c.s);
    let mut k = Sketch::default();
    let (cx, cy) = (n * 0.5, n * 0.52);
    let arms = b.count("arms").max(3) as f64;
    let rad = n * b.p("radius");
    let depth = b.p("depth");
    let f = move |px: f64, py: f64| {
        let (dx, dy) = (px - cx, py - cy);
        let a = dy.atan2_d(dx);
        let rr = rad * (1.0 - depth + depth * (0.5 * arms * a).cos_d().abs().powi(3));
        (dx * dx + dy * dy).sqrt() - rr
    };
    let bb = (cx - rad, cy - rad, cx + rad, cy + rad);
    let body = k.body(f, bb, 1.6 * s, 3.0 * s, 0.5);
    for i in 0..arms as usize {
        let a = i as f64 / arms * TAU;
        k.stroke(&[(cx, cy), (cx + rad * 0.8 * a.cos_d(), cy + rad * 0.8 * a.sin_d())], 1.0 * s, 0.3 * s);
        k.tips.push((cx + rad * 0.9 * a.cos_d(), cy + rad * 0.9 * a.sin_d(), a));
    }
    if l.form[1] > 0.0 {
        k.fringe(&body, bb, 5.0 * s, 3.0 * s);
    }
    k.ring(cx, cy, rad * 0.08, 0.9 * s);
    k
}

fn shell(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let foot = b.p("foot") > 0.5;
    let (cx, cy) = (n * 0.47, n * if foot { 0.46 } else { 0.52 });
    let rad = n * b.p("radius");
    if foot {
        let fy = cy + rad * 0.85;
        let (fc, rx, ry) = ((cx + rad * 0.35, fy), rad * 1.25, rad * 0.22);
        k.shape(move |px, py| ellipse(px, py, fc, rx, ry, 0.0), around(fc, rx + 2.0), 1.4 * s, 3.0 * s, 0.45);
        let head = (fc.0 + rx * 0.85, fy - ry * 0.4);
        for (dx, h) in [(0.0, 1.0), (3.0, 0.8)] {
            let tip = (head.0 + (6.0 + dx) * s, head.1 - rad * 0.45 * h);
            k.stroke(&[head, tip], 1.0 * s, 0.6 * s);
            k.disc(tip.0, tip.1, 1.3 * s);
        }
        k.head = Some((head.0, head.1, ry));
        k.tail = Some((fc.0 - rx, fy, PI));
        k.ground = Some(fy + ry);
    }
    k.body(move |px, py| ellipse(px, py, (cx, cy), rad, rad * 0.92, 0.0), around((cx, cy), rad), 1.8 * s, 3.0 * s, 0.55);
    let turns = b.p("turns");
    let spiral: Vec<P> = (0..=240)
        .map(|i| {
            let t = i as f64 / 240.0;
            let a = t * turns * TAU;
            let rr = rad * 0.92 * (-2.4 * (1.0 - t)).exp_d();
            (cx + rr * a.cos_d(), cy + rr * a.sin_d())
        })
        .collect();
    k.stroke(&spiral, 0.6 * s, 1.6 * s);
    let ribs = b.count("ribs");
    for i in 0..ribs {
        let a = i as f64 / ribs as f64 * TAU;
        k.stroke(&[(cx + rad * 0.55 * a.cos_d(), cy + rad * 0.55 * a.sin_d()), (cx + rad * 0.97 * a.cos_d(), cy + rad * 0.9 * a.sin_d())], 0.7 * s, 0.3 * s);
    }
    k.back = vec![(cx, cy, rad * 0.9)];
    k
}

fn bell(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let rad = b.p("dome") * n * 1.25;
    let tall = b.p("height");
    let (cx, cy) = (n * 0.5, n * 0.36);
    let mut r = c.rng(0xbe11);
    // Oral arms and tentacles hang behind the bell.
    for i in 0..4 {
        let x0 = cx + rad * (-0.3 + 0.2 * i as f64);
        let len = b.p("length") * n * 0.6;
        let ph = r.range(0.0, TAU);
        let pts: Vec<P> = (0..=16).map(|j| {
            let t = j as f64 / 16.0;
            (x0 + 5.0 * s * (t * 7.0 + ph).sin_d(), cy + len * t)
        }).collect();
        k.stroke(&pts, 3.0 * s, 0.8 * s);
    }
    let count = b.count("tentacles").max(2);
    for i in 0..count {
        let x0 = cx - rad * 0.95 + 1.9 * rad * i as f64 / (count - 1) as f64;
        let len = b.p("length") * n * r.range(0.8, 1.1);
        let ph = r.range(0.0, TAU);
        let pts: Vec<P> = (0..=20).map(|j| {
            let t = j as f64 / 20.0;
            (x0 + 4.0 * s * t * (t * 9.0 + ph).sin_d(), cy + 2.0 * s + len * t)
        }).collect();
        k.stroke(&pts, 0.8 * s, 0.2 * s);
        let e = pts[20];
        k.tips.push((e.0, e.1, FRAC_PI_2));
    }
    let f = move |px: f64, py: f64| ellipse(px, py, (cx, cy), rad, rad * tall, 0.0).max(py - cy - 2.0);
    k.body(f, (cx - rad, cy - rad * tall, cx + rad, cy + 2.0), 1.6 * s, 2.6 * s, 0.4);
    let inner: Vec<P> = (0..=24).map(|i| {
        let a = PI + PI * i as f64 / 24.0;
        (cx + rad * 0.7 * a.cos_d(), cy + rad * tall * 0.7 * a.sin_d())
    }).collect();
    k.stroke(&inner, 0.7 * s, 0.7 * s);
    for i in 0..10 {
        let x = cx - rad + 2.0 * rad * (i as f64 + 0.5) / 10.0;
        k.stroke(&[(x - rad * 0.09, cy + 1.0), (x, cy + 3.5 * s), (x + rad * 0.09, cy + 1.0)], 0.7 * s, 0.7 * s);
    }
    k.back = vec![(cx - rad * 0.5, cy - rad * tall * 0.4, rad * tall * 0.4), (cx, cy - rad * tall * 0.5, rad * tall * 0.5), (cx + rad * 0.5, cy - rad * tall * 0.4, rad * tall * 0.4)];
    k
}

fn stalk(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let h = b.p("height") * n;
    let x = n * 0.5;
    let mut r = c.rng(0x57a1);
    for f in [-1.0, -0.5, 0.5, 1.0] {
        k.stroke(&[(x, g - 2.0 * s), (x + f * 9.0 * s, g + 2.0 * s)], 1.6 * s, 0.6 * s);
    }
    let sway = r.range(-0.06, 0.06) * n;
    let stem: Vec<P> = (0..=16).map(|i| {
        let t = i as f64 / 16.0;
        (x + sway * (t * PI * 0.5).sin_d(), g - h * t)
    }).collect();
    k.stroke(&stem, 2.6 * s, 1.8 * s);
    for p in stem.iter().step_by(2).skip(1) {
        k.stroke(&[(p.0 - 2.6 * s, p.1), (p.0 + 2.6 * s, p.1)], 0.7 * s, 0.7 * s);
    }
    let top = stem[16];
    let cup = b.p("cup") * n;
    let cc = (top.0, top.1 - cup * 0.5);
    k.body(move |px, py| ellipse(px, py, cc, cup, cup * 0.85, 0.0), around(cc, cup + 2.0), 1.4 * s, 2.6 * s, 0.55);
    let arms = b.count("arms").max(3);
    let feathery = b.p("feathery") > 0.5;
    let reach = if feathery { n * 0.2 } else { n * 0.075 };
    for i in 0..arms {
        let a = -PI + 0.35 + (PI - 0.7) * (i as f64 + 0.5) / arms as f64;
        let curl = if a < -FRAC_PI_2 { -1.0 } else { 1.0 } * if feathery { 0.9 } else { 2.2 };
        let pts: Vec<P> = (0..=14).map(|j| {
            let t = j as f64 / 14.0;
            let aa = a + curl * t * t;
            (cc.0 + reach * t * aa.cos_d(), cc.1 - cup * 0.3 + reach * t * aa.sin_d())
        }).collect();
        k.stroke(&pts, if feathery { 1.6 } else { 1.2 } * s, 0.3 * s);
        if feathery {
            for w in pts.windows(2).skip(2) {
                let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                let dl = dx.hypot_d(dy).max(1e-9);
                for side in [-1.0, 1.0] {
                    k.stroke(&[w[0], (w[0].0 - dy / dl * side * 4.0 * s + dx / dl * 2.0 * s, w[0].1 + dx / dl * side * 4.0 * s + dy / dl * 2.0 * s)], 0.5 * s, 0.2 * s);
                }
            }
        } else {
            k.disc(pts[14].0, pts[14].1, 1.3 * s);
        }
        let e = pts[14];
        k.tips.push((e.0, e.1, a));
    }
    k.back = vec![(cc.0, cc.1, cup * 0.8)];
    k
}

fn vase(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let g = ground(&mut k, c);
    let tubes = b.count("tubes").max(1);
    let mut r = c.rng(0x7a5e);
    for i in 0..tubes {
        let h = b.p("height") * n * if i == 0 { 1.0 } else { r.range(0.55, 0.8) };
        let w = b.p("width") * n * if i == 0 { 1.0 } else { 0.75 };
        let x = n * 0.5 + if i == 0 { 0.0 } else if i % 2 == 1 { -1.0 } else { 1.0 } * n * 0.13;
        let f = move |px: f64, py: f64| {
            let t = ((g - py) / h).clamp(0.0, 1.0);
            let half = w * (0.55 + 0.55 * (PI * (0.15 + 0.6 * t)).sin_d());
            ((px - x).abs() - half).max(py - g).max(g - h - py)
        };
        let bb = (x - w * 1.2, g - h, x + w * 1.2, g);
        let body = k.shape(f, bb, 1.6 * s, 3.0 * s, 0.5);
        if i == 0 {
            k.body = Some((body.clone(), bb));
        }
        let top = g - h;
        let half = w * (0.55 + 0.55 * (PI * 0.75).sin_d());
        let rim: Vec<P> = (0..=20).map(|j| {
            let a = j as f64 / 20.0 * TAU;
            (x + half * 0.85 * a.cos_d(), top + 3.0 * s * a.sin_d())
        }).collect();
        k.stroke(&rim, 1.0 * s, 1.0 * s);
        for _ in 0..b.count("pores") {
            let (px, py) = (x + r.range(-0.8, 0.8) * w, g - r.range(0.08, 0.9) * h);
            if body(px, py) < -2.0 * s {
                k.ring(px, py, 1.2 * s, 0.5 * s);
            }
        }
        k.tips.push((x, top, -FRAC_PI_2));
        k.back.push((x, g - h * 0.5, w));
    }
    k
}

fn fish(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let len = b.p("length") * n;
    let half = b.p("depth") * len * 0.5;
    let (cx, cy) = (n * 0.52, n * 0.5);
    let x0 = cx - len * 0.5;
    let fork = b.p("fork");
    let tail = vec![(x0 + len * 0.06, cy), (x0 - len * 0.2, cy - half * 1.1), (x0 - len * 0.2 + fork * len * 0.12, cy), (x0 - len * 0.2, cy + half * 1.1)];
    let tb = bbox_of(&tail, 2.0);
    let tv = tail.clone();
    k.shape(move |px, py| polygon(px, py, &tv), tb, 1.2 * s, 0.0, 0.4);
    for f in [-0.8f64, -0.4, 0.0, 0.4, 0.8] {
        k.stroke(&[(x0, cy), (x0 - len * 0.18 + fork * len * 0.1 * (1.0 - f.abs()), cy + f * half * 1.05)], 0.5 * s, 0.3 * s);
    }
    let fins = b.count("fins").max(1);
    let fin = |k: &mut Sketch, x: f64, w: f64, h: f64, down: bool| {
        let y = if down { cy + half * 0.85 } else { cy - half * 0.85 };
        let tip = if down { y + h } else { y - h };
        let v = vec![(x - w * 0.5, y), (x - w * 0.7, tip), (x + w * 0.5, y)];
        let bb = bbox_of(&v, 2.0);
        k.shape(move |px, py| polygon(px, py, &v), bb, 1.0 * s, 0.0, 0.4);
        for j in 0..5 {
            let t = j as f64 / 4.0;
            k.stroke(&[(x - w * 0.5 + w * t, y), (x - w * 0.7 + w * 0.6 * t, tip + (y - tip) * t * 0.6)], 0.4 * s, 0.2 * s);
        }
    };
    fin(&mut k, cx - len * 0.02, len * 0.26, half * 0.9, false);
    if fins >= 2 {
        fin(&mut k, cx - len * 0.22, len * 0.16, half * 0.6, true);
    }
    if fins >= 3 {
        fin(&mut k, cx - len * 0.28, len * 0.12, half * 0.5, false);
    }
    let body = k.body(move |px, py| ellipse(px, py, (cx, cy), len * 0.5, half, 0.0), (x0, cy - half, cx + len * 0.5, cy + half), 1.8 * s, 3.0 * s, 0.55);
    let _ = body;
    let gill: Vec<P> = (0..=10).map(|i| {
        let a = -0.9 + 1.8 * i as f64 / 10.0;
        (cx + len * 0.22 + half * 0.4 * a.cos_d() - half * 0.4, cy + half * 0.75 * a.sin_d())
    }).collect();
    k.stroke(&gill, 1.0 * s, 0.6 * s);
    let pc = (cx + len * 0.12, cy + half * 0.3);
    let (prx, pry) = (len * 0.09, half * 0.22);
    k.shape(move |px, py| ellipse(px, py, pc, prx, pry, 0.5), around(pc, prx + 1.0), 0.9 * s, 0.0, 0.35);
    k.stroke(&[(x0 + len * 0.1, cy + half * 0.1), (cx + len * 0.2, cy - half * 0.05)], 0.5 * s, 0.5 * s);
    k.head = Some((cx + len * 0.36, cy - half * 0.1, half * 0.55));
    k.tail = Some((x0 - len * 0.2, cy, PI));
    k.back = (0..6).map(|i| {
        let t = -0.35 + 0.7 * i as f64 / 5.0;
        (cx + t * len, cy, half * (1.0 - (2.0 * t).powi(2)).max(0.2).sqrt())
    }).collect();
    k
}

fn ray(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let (span, len) = (b.p("span") * n, b.p("length") * n);
    let (cx, cy) = (n * 0.52, n * 0.48);
    let back = cx - len * 0.5;
    let tail: Vec<P> = (0..=16).map(|i| {
        let t = i as f64 / 16.0;
        (back - b.p("tail") * n * t, cy + 6.0 * s * (t * 5.0).sin_d() * t)
    }).collect();
    k.stroke(&tail, 2.2 * s, 0.3 * s);
    let v = vec![(cx + len * 0.5, cy), (cx - len * 0.05, cy - span * 0.5), (back, cy), (cx - len * 0.05, cy + span * 0.5)];
    let bb = bbox_of(&v, 4.0);
    let round = 4.0 * s;
    k.body(move |px, py| polygon(px, py, &v) - round, bb, 1.8 * s, 3.0 * s, 0.5);
    for side in [-1.0, 1.0] {
        let pts: Vec<P> = (0..=8).map(|i| {
            let t = i as f64 / 8.0;
            (cx + len * 0.2 - len * 0.35 * t, cy + side * span * 0.38 * t)
        }).collect();
        k.stroke(&pts, 0.6 * s, 0.3 * s);
    }
    k.head = Some((cx + len * 0.28, cy, len * 0.1));
    let e = tail[16];
    k.tail = Some((e.0, e.1, PI));
    k.back = (0..5).map(|i| (back + len * (0.15 + 0.17 * i as f64), cy, span * 0.15)).collect();
    k
}

/// A limb with volume: two tapering capsules through `pts`, shaded like the
/// body. A far limb (`far`) is drawn lighter, behind.
fn limb(k: &mut Sketch, pts: [P; 3], r0: f64, r1: f64, s: f64, far: bool) {
    let rm = 0.5 * (r0 + r1);
    let f = move |px: f64, py: f64| smin(capsule(px, py, pts[0], pts[1], 0.5 * (r0 + rm)), capsule(px, py, pts[1], pts[2], 0.5 * (rm + r1)), 2.0);
    let bb = bbox_of(&pts, r0.max(r1) + 2.0);
    if far {
        k.shape(f, bb, 1.0 * s, 0.0, 0.3);
    } else {
        k.shape(f, bb, 1.4 * s, 2.6 * s, 0.5);
    }
}

/// A jointed leg from `hip` down to the ground at `drop` below it; returns
/// the foot.
fn leg(k: &mut Sketch, hip: P, drop: f64, knee_out: f64, r: f64, s: f64, far: bool) -> P {
    let knee = (hip.0 + knee_out, hip.1 + drop * 0.5);
    let foot = (hip.0, hip.1 + drop);
    limb(k, [hip, knee, foot], r, r * 0.55, s, far);
    k.stroke(&[foot, (foot.0 + r * 1.6, foot.1 + 0.5 * s)], r * 0.9, r * 0.5);
    foot
}

/// A tail with volume, tapering from `r` at the root.
fn tail_shape(k: &mut Sketch, pts: &[P], r: f64, s: f64) {
    let m = pts.len().max(2) - 1;
    let radii: Vec<f64> = (0..pts.len()).map(|i| r * (1.0 - 0.85 * i as f64 / m as f64)).collect();
    let bb = chain_bbox(pts, &radii);
    k.shape(chain_field(pts.to_vec(), radii), bb, 1.2 * s, 2.6 * s, 0.5);
}

fn quadruped(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let rx = b.p("length") * n * 0.5;
    let ry = b.p("girth") * n;
    let neck = b.p("neck");
    let (cx, cy) = (n * 0.46, n * (0.5 - 0.06 * neck));
    let drop = b.p("legs") * ry * 1.8;
    let lr = ry * 0.3;
    // Far legs, lighter, behind.
    for x in [cx + rx * 0.55 + 5.0 * s, cx - rx * 0.6 + 5.0 * s] {
        leg(&mut k, (x, cy + ry * 0.2), drop + ry * 0.5, ry * 0.18, lr * 0.85, s, true);
    }
    let tail_root = (cx - rx * 0.9, cy - ry * 0.25);
    let tl = b.p("tail") * n;
    let tail: Vec<P> = (0..=10)
        .map(|i| {
            let t = i as f64 / 10.0;
            (tail_root.0 - tl * t, tail_root.1 + tl * 0.5 * t * t)
        })
        .collect();
    tail_shape(&mut k, &tail, ry * 0.22, s);
    let sh = (cx + rx * 0.75, cy - ry * 0.3);
    let na = -0.45 - 0.75 * neck;
    let nl = ry * 0.6 + neck * n * 0.32;
    let ne = (sh.0 + nl * na.cos_d(), sh.1 + nl * na.sin_d());
    let hr = ry * 0.5;
    let hc = (ne.0 + hr * 0.7, ne.1 + hr * 0.15);
    let body = move |px: f64, py: f64| {
        let torso = ellipse(px, py, (cx, cy), rx, ry, 0.0);
        let nk = capsule(px, py, sh, ne, ry * 0.32);
        let hd = ellipse(px, py, hc, hr * 1.1, hr * 0.7, 0.25);
        smin(smin(torso, nk, 6.0), hd, 4.0)
    };
    let bb = (tail_root.0 - 4.0, hc.1 - hr * 2.0, hc.0 + hr * 1.5, cy + ry + 2.0);
    k.body(body, bb, 1.8 * s, 3.0 * s, 0.55);
    let mut feet = Vec::new();
    for x in [cx + rx * 0.55, cx - rx * 0.6] {
        feet.push(leg(&mut k, (x, cy + ry * 0.3), drop + ry * 0.4, ry * 0.2, lr, s, false));
    }
    let gy = feet[0].1 + lr * 0.5;
    k.ground = Some(gy);
    k.stroke(&[(cx - rx * 1.2, gy), (cx + rx * 1.2, gy)], 0.6 * s, 0.6 * s);
    k.head = Some((hc.0 + hr * 0.2, hc.1, hr * 0.8));
    k.tail = Some((tail[10].0, tail[10].1, PI + 0.4));
    k.back = (0..6)
        .map(|i| {
            let t = -0.8 + 1.6 * i as f64 / 5.0;
            (cx + t * rx, cy, ry * (1.0 - t * t).max(0.1).sqrt())
        })
        .collect();
    if c.has("hands") {
        k.hands.push((feet[0].0 + 2.0 * s, feet[0].1 - 2.0 * s, 0.0));
    }
    k
}

fn biped(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let h = b.p("height") * n;
    let girth = b.p("girth") * n;
    let lean = b.p("lean");
    let legl = h * 0.42;
    let gy = n * 0.86;
    let hip = (n * 0.47, gy - legl);
    let th = lean * 1.2;
    let dir = (th.sin_d(), -th.cos_d());
    let tl = h * 0.34;
    let sh = (hip.0 + dir.0 * tl, hip.1 + dir.1 * tl);
    let hr = girth * 0.85;
    // A short neck, the head forward of it.
    let nk = (sh.0 + dir.0 * girth * 0.9, sh.1 + dir.1 * girth * 0.9);
    let hc = (nk.0 + dir.0 * hr * 0.9 + hr * 0.6 * lean, nk.1 + dir.1 * hr * 0.9);
    let bird = lean > 0.35;
    let lr = girth * 0.38;
    for far in [true, false] {
        let at = (hip.0 + if far { 5.0 * s } else { 0.0 }, hip.1);
        let knee = (at.0 + if bird { -legl * 0.22 } else { legl * 0.08 }, at.1 + legl * 0.5);
        let foot = (at.0 + if bird { legl * 0.06 } else { 0.0 }, gy - lr * 0.4);
        limb(&mut k, [at, knee, foot], lr * if far { 0.85 } else { 1.0 }, lr * 0.55, s, far);
        k.stroke(&[foot, (foot.0 + lr * 2.2, foot.1 + 0.5 * s)], lr * 0.9, lr * 0.4);
    }
    k.ground = Some(gy);
    k.stroke(&[(hip.0 - h * 0.35, gy), (hip.0 + h * 0.35, gy)], 0.6 * s, 0.6 * s);
    if lean > 0.3 {
        let tlen = h * 0.55 * lean;
        let tail: Vec<P> = (0..=10)
            .map(|i| {
                let t = i as f64 / 10.0;
                (hip.0 - girth * 0.5 - tlen * t * 1.2, hip.1 - girth * 0.2 + tlen * 0.3 * t * t)
            })
            .collect();
        tail_shape(&mut k, &tail, girth * 0.6, s);
        k.tail = Some((tail[10].0, tail[10].1, PI));
    }
    let al = tl * b.p("arm");
    let ar = girth * 0.26;
    let arm = |far: bool| {
        let at = (sh.0 - if far { 4.0 * s } else { 0.0 }, sh.1 + girth * 0.3);
        let elbow = (at.0 + al * 0.15, at.1 + al * 0.5);
        let hand = (at.0 + al * 0.6, at.1 + al * 0.72);
        ([at, elbow, hand], hand)
    };
    let (far_arm, _) = arm(true);
    limb(&mut k, far_arm, ar * 0.9, ar * 0.6, s, true);
    let body = move |px: f64, py: f64| {
        let chest = ellipse(px, py, (0.4 * hip.0 + 0.6 * sh.0, 0.4 * hip.1 + 0.6 * sh.1), girth * 1.1, tl * 0.42, th + FRAC_PI_2);
        let torso = smin(capsule(px, py, hip, sh, girth * 0.95), chest, 5.0);
        let neck = capsule(px, py, sh, nk, girth * 0.4);
        smin(smin(torso, neck, 3.0), ellipse(px, py, hc, hr * 1.05, hr * 0.9, 0.2 * lean), 2.5)
    };
    let bb = bbox_of(&[hip, sh, hc], girth * 1.6 + hr);
    k.body(body, bb, 1.8 * s, 3.0 * s, 0.55);
    let (near_arm, hand) = arm(false);
    limb(&mut k, near_arm, ar, ar * 0.65, s, false);
    if c.has("hands") || c.has("tool") || c.has("blade") {
        k.hands.push((hand.0, hand.1, 0.7));
    } else {
        for a in [0.2, 0.9] {
            k.stroke(&[hand, (hand.0 + 3.5 * s * a.cos_d(), hand.1 + 3.5 * s * a.sin_d())], 0.9 * s, 0.3 * s);
        }
    }
    k.head = Some((hc.0, hc.1, hr));
    k.back = (0..4)
        .map(|i| {
            let t = 0.15 + 0.7 * i as f64 / 3.0;
            (hip.0 + dir.0 * tl * t, hip.1 + dir.1 * tl * t, girth)
        })
        .collect();
    k
}

fn cephalopod(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let m = b.p("mantle") * n;
    let rot = -2.3;
    let mc = (n * 0.56, n * 0.34);
    let (ax, ay) = (rot.cos_d(), rot.sin_d());
    let (mrx, mry) = (m * 1.3, m * 0.55);
    let hc = (mc.0 - ax * mrx * 0.95, mc.1 - ay * mrx * 0.95);
    let hr = mry * 0.85;
    let arms = b.count("arms").max(4);
    let reach = b.p("reach") * n;
    let mut r = c.rng(0xce9a);
    for i in 0..arms {
        let a = 0.35 + (PI - 0.7) * (i as f64 + 0.5) / arms as f64;
        let curl = r.range(-1.4, 1.4);
        let ll = reach * r.range(0.8, 1.1);
        let base = (hc.0 + hr * 0.5 * a.cos_d(), hc.1 + hr * 0.6 * a.sin_d());
        let pts: Vec<P> = (0..=18).map(|j| {
            let t = j as f64 / 18.0;
            let aa = a + curl * t * t;
            (base.0 + ll * t * aa.cos_d(), base.1 + ll * t * aa.sin_d())
        }).collect();
        k.stroke(&pts, 2.8 * s, 0.3 * s);
        for p in pts.iter().skip(2).step_by(3) {
            k.disc(p.0 + 1.2 * s, p.1, 0.7 * s);
        }
        k.tips.push((pts[18].0, pts[18].1, a));
    }
    let tip = (mc.0 + ax * mrx * 0.9, mc.1 + ay * mrx * 0.9);
    for side in [-1.0, 1.0] {
        let fc = (tip.0 - ay * side * mry * 0.6, tip.1 + ax * side * mry * 0.6);
        k.shape(move |px, py| ellipse(px, py, fc, mry * 0.7, mry * 0.35, rot), around(fc, mry), 1.0 * s, 0.0, 0.4);
    }
    let body = move |px: f64, py: f64| smin(ellipse(px, py, mc, mrx, mry, rot), ellipse(px, py, hc, hr, hr * 0.9, 0.0), 4.0);
    k.body(body, bbox_of(&[mc, hc, tip], mrx * 0.6 + hr), 1.8 * s, 3.0 * s, 0.5);
    k.head = Some((hc.0, hc.1, hr));
    k.back = (0..4).map(|i| {
        let t = -0.6 + 1.2 * i as f64 / 3.0;
        (mc.0 + ax * mrx * t, mc.1 + ay * mrx * t, mry * 0.9)
    }).collect();
    k
}

fn serpent(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let len = b.p("length") * n;
    let girth = b.p("girth") * n;
    let waves = b.p("waves");
    let (cx, cy) = (n * 0.5, n * 0.52);
    let amp = n * 0.09;
    let segs = 24;
    let pts: Vec<P> = (0..segs).map(|i| {
        let t = i as f64 / (segs - 1) as f64;
        (cx - len * 0.5 + len * t, cy + amp * (waves * TAU * t).sin_d() * (0.3 + 0.7 * t))
    }).collect();
    let radii: Vec<f64> = (0..segs).map(|i| {
        let t = i as f64 / (segs - 1) as f64;
        girth * (0.25 + 0.75 * (t * 4.0).min(1.0)) * if i + 1 == segs { 1.25 } else { 1.0 }
    }).collect();
    let bb = chain_bbox(&pts, &radii);
    k.body(chain_field(pts.clone(), radii.clone()), bb, 1.6 * s, 2.6 * s, 0.55);
    for (i, w) in pts.windows(2).enumerate().skip(3).step_by(2) {
        let (x, y) = (0.5 * (w[0].0 + w[1].0), 0.5 * (w[0].1 + w[1].1));
        let r = radii[i] * 0.85;
        k.stroke(&[(x, y - r), (x + 0.6 * s, y + r)], 0.5 * s, 0.5 * s);
    }
    let last = segs - 1;
    let (hx, hy) = pts[last];
    let hr = radii[last];
    k.stroke(&[(hx + hr, hy), (hx + hr + 5.0 * s, hy), (hx + hr + 8.0 * s, hy - 2.0 * s)], 0.6 * s, 0.3 * s);
    k.stroke(&[(hx + hr + 5.0 * s, hy), (hx + hr + 8.0 * s, hy + 2.0 * s)], 0.5 * s, 0.3 * s);
    k.head = Some((hx, hy, hr));
    k.tail = Some((pts[0].0, pts[0].1, PI));
    k.back = pts.iter().zip(&radii).step_by(3).map(|(p, r)| (p.0, p.1, *r)).collect();
    k
}

fn arthropod(c: &Ctx, b: &mut Build) -> Sketch {
    let (n, s) = (c.n, c.s);
    let mut k = Sketch::default();
    let segs = b.count("segs").max(3);
    let girth = b.p("girth") * n;
    let (cx, cy) = (n * 0.5, n * 0.5);
    let length = n * (0.3 + 0.03 * segs as f64);
    let pts: Vec<P> = (0..segs).map(|i| (cx - length * 0.5 + length * i as f64 / (segs - 1) as f64, cy)).collect();
    let radii: Vec<f64> = (0..segs).map(|i| {
        let t = i as f64 / (segs - 1) as f64;
        girth * if i + 1 == segs { 0.7 } else { 0.75 + 0.45 * (PI * (0.2 + 0.6 * t)).sin_d() }
    }).collect();
    let pairs = b.count("legs").clamp(3, 5);
    let mut r = c.rng(0xa27);
    let mut lowest = cy;
    for side in [1.0, 0.0] {
        for j in 0..pairs {
            let i = 1 + (j * (segs - 2)) / pairs.max(1);
            let (x, y) = pts[i.min(segs - 2)];
            let rr = radii[i.min(segs - 2)];
            let spread = (j as f64 - (pairs - 1) as f64 * 0.5) * rr * 0.9;
            let knee = (x + spread * 0.9, y - rr * (0.5 + 0.2 * side));
            let foot = (x + spread * 1.7 + r.range(-2.0, 2.0) * s, y + rr * (1.9 + 0.3 * side));
            let w = if side > 0.5 { 2.0 } else { 1.3 } * s;
            k.stroke(&[(x, y), knee, foot], w, w * 0.5);
            lowest = lowest.max(foot.1);
        }
    }
    k.ground = Some(lowest + 1.0 * s);
    let bb = chain_bbox(&pts, &radii);
    k.body(chain_field(pts.clone(), radii.clone()), bb, 1.8 * s, 3.0 * s, 0.55);
    for (i, w) in pts.windows(2).enumerate() {
        let (x, y) = (0.5 * (w[0].0 + w[1].0), 0.5 * (w[0].1 + w[1].1));
        let rr = 0.5 * (radii[i] + radii[i + 1]);
        k.stroke(&[(x - 1.0 * s, y - rr * 0.95), (x + 1.0 * s, y), (x - 1.0 * s, y + rr * 0.95)], 1.2 * s, 0.7 * s);
    }
    let last = segs - 1;
    let (hx, hy) = pts[last];
    let hr = radii[last];
    let ant = b.p("antennae") * n;
    for side in [-1.0, 1.0] {
        let pts: Vec<P> = (0..=10).map(|i| {
            let t = i as f64 / 10.0;
            (hx + hr * 0.6 + ant * t, hy - hr * 0.6 - ant * (0.5 + 0.15 * side) * t + ant * 0.3 * t * t)
        }).collect();
        k.stroke(&pts, 0.9 * s, 0.3 * s);
    }
    for side in [-1.0, 1.0] {
        k.stroke(&[(hx + hr * 0.8, hy + side * hr * 0.3), (hx + hr * 1.5, hy + side * hr * 0.1)], 1.0 * s, 0.4 * s);
    }
    k.head = Some((hx, hy, hr));
    k.tail = Some((pts[0].0 - radii[0], pts[0].1, PI));
    k.back = pts.iter().zip(&radii).map(|(p, r)| (p.0, p.1, *r)).collect();
    k
}

// ------------------------------------------------------------ marks

/// An eye: an inked ring round a large pupil.
fn eye(k: &mut Sketch, x: f64, y: f64, r: f64, s: f64) {
    k.stroke(&circle(x, y, r, 16), 1.1 * s, 1.1 * s);
    k.disc(x + 0.2 * r, y, 0.55 * r);
}

/// A small copy of `l`'s own body.
fn copies(out: &mut Sketch, bare: &dyn Fn() -> Vec<Op>, at: &[(f64, f64, f64)]) {
    for &(sc, dx, dy) in at {
        out.ops.extend(moved(bare(), sc, dx, dy));
    }
}

/// Marks drawn before the body: wings, companions, scenery.
fn marks_behind(c: &Ctx, k: &Sketch, out: &mut Sketch, bare: &dyn Fn() -> Vec<Op>) {
    let (n, s) = (c.n, c.s);
    let g = k.ground.unwrap_or(n * 0.84);
    if c.has("school") {
        copies(out, bare, &[(0.3, n * 0.02, n * 0.02), (0.26, n * 0.62, n * 0.05), (0.28, n * 0.05, n * 0.62)]);
    }
    if c.has("group") {
        copies(out, bare, &[(0.42, n * 0.0, n * 0.1), (0.38, n * 0.58, n * 0.08)]);
    }
    if c.has("colony") {
        let sc = 0.16;
        let at: Vec<(f64, f64, f64)> = (0..4).map(|i| (sc, n * (0.1 + 0.2 * i as f64), g - n * sc * 0.75)).collect();
        copies(out, bare, &at);
    }
    if c.has("young") {
        copies(out, bare, &[(0.36, n * 0.06, g - n * 0.36 * 0.8)]);
    }
    if c.has("wings")
        && c.has("feathers")
        && let Some(&(ax, ay, ar)) = k.back.get(k.back.len() / 2)
    {
        // A bird's wing: an arm swept up and back, a fan of long flight
        // feathers from it, coverts over their roots.
        let width = k.body.as_ref().map_or(n * 0.4, |b| b.1.2 - b.1.0);
        let span = (width * 0.55).max(ar * 3.0);
        let root = (ax, ay - ar * 0.6);
        let wrist = (root.0 - span * 0.2, root.1 - span * 0.55);
        for (lift, light) in [(0.85, true), (1.0, false)] {
            let w = (root.0 + (wrist.0 - root.0) * lift + if light { 6.0 * s } else { 0.0 }, root.1 + (wrist.1 - root.1) * lift);
            for f in 0..9 {
                let t = f as f64 / 8.0;
                let a = -1.9 + 1.5 * t;
                let len = span * (0.75 - 0.35 * t);
                let base = (root.0 + (w.0 - root.0) * (1.0 - 0.8 * t), root.1 + (w.1 - root.1) * (1.0 - 0.8 * t));
                let fc = (base.0 + 0.5 * len * a.cos_d(), base.1 + 0.5 * len * a.sin_d());
                let (rx, ry) = (0.5 * len, (2.6 - 0.8 * t) * s);
                out.shape(move |px, py| ellipse(px, py, fc, rx, ry, a), around(fc, rx + 1.0), 0.8 * s, 0.0, if light { 0.2 } else { 0.35 });
                out.stroke(&[base, (base.0 + len * 0.95 * a.cos_d(), base.1 + len * 0.95 * a.sin_d())], 0.5 * s, 0.2 * s);
            }
            out.stroke(&[root, w], 3.0 * s, 2.0 * s);
            for j in 0..5 {
                let t = 0.15 + 0.17 * j as f64;
                let (x, y) = (root.0 + (w.0 - root.0) * t, root.1 + (w.1 - root.1) * t);
                let cc = (x - 3.0 * s, y + 2.0 * s);
                out.shape(move |px, py| ellipse(px, py, cc, 4.5 * s, 2.2 * s, -2.0), around(cc, 5.0 * s), 0.6 * s, 0.0, 0.3);
            }
        }
    }
    if c.has("feathers")
        && let Some((tx, ty, ta)) = k.tail
    {
        // A fanned tail.
        let ar = k.back.get(k.back.len() / 2).map_or(4.0 * s, |b| b.2);
        for f in 0..5 {
            let a = ta - 0.45 + 0.225 * f as f64;
            let len = 14.0 * s + ar * 1.2;
            let fc = (tx + 0.5 * len * a.cos_d(), ty + 0.5 * len * a.sin_d());
            let (rx, ry) = (0.5 * len, 2.6 * s);
            out.shape(move |px, py| ellipse(px, py, fc, rx, ry, a), around(fc, rx + 1.0), 0.8 * s, 0.0, 0.35);
            out.stroke(&[(tx, ty), (tx + len * a.cos_d(), ty + len * a.sin_d())], 0.5 * s, 0.2 * s);
        }
    }
    if c.has("wings")
        && !c.has("feathers")
        && let Some(&(ax, ay, ar)) = k.back.get(k.back.len() / 2)
    {
        let width = k.body.as_ref().map_or(n * 0.4, |b| b.1.2 - b.1.0);
        for (j, lift) in [(0usize, 1.0f64), (1, 0.7)] {
            let (wc, rx, ry) = ((ax - 6.0 * s * j as f64, ay - ar * 1.9 * lift), width * 0.32, ar * 0.9);
            let rot = -0.35 - 0.2 * j as f64;
            out.shape(move |px, py| ellipse(px, py, wc, rx, ry, rot), around(wc, rx), 1.0 * s, 0.0, 0.3);
            // Veins from the root to the far edge of the wing.
            let (co, si) = (rot.cos_d(), rot.sin_d());
            for v in 0..5 {
                let phi = -1.1 + 0.55 * v as f64;
                let (u, w) = (rx * 0.95 * phi.cos_d(), ry * 0.95 * phi.sin_d());
                let edge = (wc.0 + u * co - w * si, wc.1 + u * si + w * co);
                let root = (wc.0 - rx * 0.8 * co, wc.1 - rx * 0.8 * si);
                out.stroke(&[(ax, ay - ar * 0.5), root, edge], 0.6 * s, 0.2 * s);
            }
        }
    }
    if c.has("gliding") && k.back.len() >= 2 {
        let (a, z) = (k.back[0], k.back[k.back.len() - 1]);
        let mc = (0.5 * (a.0 + z.0), 0.5 * (a.1 + z.1) + a.2 * 0.9);
        let (rx, ry) = (0.6 * (z.0 - a.0).abs().max(10.0 * s), a.2.max(z.2) * 1.1);
        out.shape(move |px, py| ellipse(px, py, mc, rx, ry, 0.0), around(mc, rx), 0.9 * s, 0.0, 0.25);
    }
    if c.has("reef") {
        let mut r = c.rng(0x2eef);
        for i in 0..5 {
            let x = n * (0.15 + 0.17 * i as f64);
            grow(out, (x, n * 0.9), -FRAC_PI_2 + r.range(-0.3, 0.3), n * 0.06, 2.0 * s, 3, 0.6, 2, 0.0, false, &mut r);
        }
    }
    if c.has("burrow") {
        out.stroke(&[(n * 0.15, g), (n * 0.85, g)], 0.9 * s, 0.9 * s);
        let pts: Vec<P> = (0..=20).map(|i| {
            let t = i as f64 / 20.0;
            (n * (0.2 + 0.6 * t), g + n * 0.05 + n * 0.02 * (t * 9.0).sin_d())
        }).collect();
        out.stroke(&pts, 3.0 * s, 3.0 * s);
        for x in [0.3, 0.6] {
            let cc = (n * x, g + n * 0.07);
            out.shape(move |px, py| ellipse(px, py, cc, n * 0.035, n * 0.018, 0.0), around(cc, n * 0.04), 1.0 * s, 0.0, 0.3);
            out.stroke(&[(n * x, g), (n * x + 2.0 * s, g + n * 0.05)], 2.0 * s, 2.0 * s);
        }
    }
    if c.has("crop") {
        for i in 0..6 {
            let x = n * (0.62 + 0.04 * i as f64);
            let top = g - 10.0 * s;
            out.stroke(&[(x, g), (x, top)], 0.8 * s, 0.4 * s);
            for side in [-1.0, 1.0] {
                let lc = (x + side * 2.5 * s, top + 3.0 * s);
                let rot = if side > 0.0 { -0.6 } else { PI + 0.6 };
                out.shape(move |px, py| ellipse(px, py, lc, 2.8 * s, 1.1 * s, rot), around(lc, 3.0 * s), 0.6 * s, 0.0, 0.5);
            }
        }
    }
    if c.has("fire") {
        let (fx, fy) = (n * 0.8, g);
        for d in [-1.0, 1.0] {
            out.stroke(&[(fx - 7.0 * s, fy - 1.0 * s * d), (fx + 7.0 * s, fy + 1.0 * s * d)], 1.6 * s, 1.6 * s);
        }
        let v = vec![(fx, fy - 18.0 * s), (fx + 5.0 * s, fy - 6.0 * s), (fx + 3.0 * s, fy - 1.0 * s), (fx - 4.0 * s, fy - 1.0 * s), (fx - 5.0 * s, fy - 8.0 * s), (fx - 1.0 * s, fy - 11.0 * s)];
        let bb = bbox_of(&v, 2.0);
        out.shape(move |px, py| polygon(px, py, &v), bb, 0.9 * s, 0.0, 0.6);
    }
}

/// Marks drawn over the body.
fn marks_front(c: &Ctx, k: &Sketch, out: &mut Sketch) {
    let (n, s, l) = (c.n, c.s, c.l);
    let kind = crate::bodies::Kind::of(l);
    let animal = kind == crate::bodies::Kind::Animal;
    let mut r = c.rng(0x3a2c);
    // Eyes: on the head; round the rim of a headless body; in a plant's crown.
    let big = if c.has("big_eyes") { 1.5 } else { 1.0 };
    if let Some((hx, hy, hr)) = k.head.filter(|_| animal) {
        if c.has("eyes") || c.has("big_eyes") {
            eye(out, hx + hr * 0.35, hy - hr * 0.2, (0.38 * hr * big).max(3.0 * s), s);
        } else {
            out.disc(hx + hr * 0.35, hy - hr * 0.2, 1.8 * s);
        }
    } else if c.has("eyes") && kind != crate::bodies::Kind::Microbe {
        let spots: Vec<P> = if animal {
            k.tips.iter().take(8).map(|t| (t.0 - 4.0 * s * t.2.cos_d(), t.1 - 4.0 * s * t.2.sin_d())).collect()
        } else {
            let bb = bbox_of(&k.tips.iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(), 0.0);
            (0..5).map(|_| (r.range(bb.0, bb.2.max(bb.0 + 1.0)), r.range(bb.1, bb.3.max(bb.1 + 1.0)))).collect()
        };
        for p in spots {
            eye(out, p.0, p.1, 2.6 * s, s);
        }
    }
    if let Some((f, bb)) = &k.body {
        if c.has("fur") {
            out.fringe(f, *bb, 2.4 * s, 2.2 * s);
            out.stipple(f, *bb, 6.0, c.seed ^ 0xf02);
        }
        if c.has("spines") && animal {
            out.fringe(f, *bb, 6.5 * s, 5.5 * s);
        }
        if c.has("mottle") {
            for _ in 0..8 {
                let (x, y) = (r.range(bb.0, bb.2), r.range(bb.1, bb.3));
                if f(x, y) < -2.0 * s {
                    let rr = r.range(3.0, 7.0) * s;
                    let g = f.clone();
                    let blob: Field = Rc::new(move |px, py| g(px, py).max(((px - x).powi(2) + (py - y).powi(2)).sqrt() - rr));
                    out.stipple(&blob, around((x, y), rr), 14.0, c.seed ^ (x as u64));
                }
            }
        }
        if c.has("stripes") {
            let bands = 5;
            for i in 0..bands {
                let x = bb.0 + (bb.2 - bb.0) * (i as f64 + 0.7) / (bands as f64 + 0.4);
                let w = 2.5 * s;
                let g = f.clone();
                let band: Field = Rc::new(move |px, py| g(px, py).max((px - x).abs() - w));
                out.stipple(&band, (x - w, bb.1, x + w, bb.3), 22.0, c.seed ^ (i as u64 * 77));
            }
        }
        if c.has("eyespots") {
            let mut spot = None;
            for _ in 0..20 {
                let (x, y) = (r.range(bb.0, bb.2), r.range(bb.1, bb.3));
                if f(x, y) < -8.0 * s {
                    spot = Some((x, y));
                    break;
                }
            }
            if let Some((x, y)) = spot {
                out.ring(x, y, 5.5 * s, 1.0 * s);
                out.ring(x, y, 3.2 * s, 0.8 * s);
                out.disc(x, y, 1.6 * s);
            }
        }
    }
    if c.has("armour") && animal && k.back.len() >= 2 {
        for p in &k.back[1..] {
            out.stroke(&[(p.0 - 2.0 * s, p.1 - p.2 * 0.95), (p.0 + 1.0 * s, p.1), (p.0 - 2.0 * s, p.1 + p.2 * 0.95)], 1.5 * s, 0.9 * s);
        }
    }
    if c.has("backbone") && k.back.len() >= 2 {
        for w in k.back.windows(2) {
            for j in 0..4 {
                let t = j as f64 / 4.0;
                let (x, y) = (w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t);
                let rr = w[0].2 + (w[1].2 - w[0].2) * t;
                out.stroke(&[(x, y - rr * 0.7), (x, y - rr * 0.45)], 1.1 * s, 0.8 * s);
            }
        }
    }
    if c.has("glow") {
        let spots: Vec<P> = if k.back.is_empty() {
            k.tips.iter().take(8).map(|t| (t.0, t.1)).collect()
        } else {
            k.back.iter().map(|p| (p.0, p.1 + p.2 * 0.5)).collect()
        };
        for (x, y) in spots {
            out.ring(x, y, 1.8 * s, 0.6 * s);
            out.disc(x, y, 0.8 * s);
            for a in [0.0, FRAC_PI_2, PI, -FRAC_PI_2] {
                out.stroke(&[(x + 2.6 * s * a.cos_d(), y + 2.6 * s * a.sin_d()), (x + 4.2 * s * a.cos_d(), y + 4.2 * s * a.sin_d())], 0.4 * s, 0.2 * s);
            }
        }
    }
    if let Some((hx, hy, hr)) = k.head.filter(|_| animal) {
        if c.has("ears") {
            for (dx, w) in [(-0.5, 0.8), (0.0, 1.0)] {
                let ec = (hx - hr * (0.2 - dx), hy - hr * 1.3);
                let (rx, ry) = (hr * 0.45, hr * 0.9);
                out.shape(move |px, py| ellipse(px, py, ec, rx, ry, -0.25), around(ec, ry + 1.0), 1.0 * s * w, 0.0, 0.45);
                out.stroke(&[(ec.0, ec.1 + ry * 0.6), (ec.0 + rx * 0.1, ec.1 - ry * 0.6)], 0.6 * s, 0.3 * s);
            }
        }
        if c.has("tentacles") {
            for j in 0..5 {
                let a = 0.2 + 0.25 * j as f64;
                let base = (hx + hr * 0.8 * a.cos_d(), hy + hr * 0.8 * a.sin_d());
                let len = hr * r.range(2.0, 3.2);
                let pts: Vec<P> = (0..=12).map(|i| {
                    let t = i as f64 / 12.0;
                    (base.0 + len * t * a.cos_d() + 3.0 * s * (t * 8.0 + j as f64).sin_d(), base.1 + len * t * a.sin_d())
                }).collect();
                out.stroke(&pts, 1.6 * s, 0.3 * s);
            }
        }
        if c.has("teeth") {
            let (jx, jy) = (hx + hr * 0.2, hy + hr * 0.55);
            out.stroke(&[(jx, jy), (jx + hr * 0.9, jy - hr * 0.15)], 0.8 * s, 0.6 * s);
            for j in 0..4 {
                let x = jx + hr * 0.2 * j as f64;
                out.stroke(&[(x, jy - 0.3 * s - hr * 0.04 * j as f64), (x, jy - 2.0 * s - hr * 0.04 * j as f64)], 0.8 * s, 0.6 * s);
            }
        }
        if c.has("suckers") {
            let m = (hx + hr * 0.95, hy);
            for j in 0..6 {
                let a = j as f64 / 6.0 * TAU;
                out.ring(m.0 + hr * 0.35 * a.cos_d(), m.1 + hr * 0.35 * a.sin_d(), 1.2 * s, 0.5 * s);
            }
        }
        if c.has("filter") {
            for j in 0..7 {
                let a = -0.6 + 0.2 * j as f64;
                let base = (hx + hr * 0.9, hy);
                out.stroke(&[base, (base.0 + hr * 1.3 * a.cos_d(), base.1 + hr * 1.3 * a.sin_d())], 0.6 * s, 0.2 * s);
            }
        }
    }
    if c.has("stinger") && animal {
        if let Some((tx, ty, a)) = k.tail {
            let p1 = (tx + 6.0 * s * a.cos_d(), ty + 6.0 * s * a.sin_d());
            let p2 = (p1.0 + 4.0 * s * (a - 1.2).cos_d(), p1.1 + 4.0 * s * (a - 1.2).sin_d() - 4.0 * s);
            out.stroke(&[(tx, ty), p1, p2], 2.4 * s, 0.3 * s);
        } else if let Some((hx, hy, hr)) = k.head {
            for dx in [0.4, 0.7] {
                out.stroke(&[(hx + hr * dx, hy + hr * 0.5), (hx + hr * (dx + 0.1), hy + hr * 0.5 + 4.0 * s)], 1.0 * s, 0.3 * s);
            }
        } else {
            for t in k.tips.iter().take(10) {
                out.disc(t.0, t.1, 1.0 * s);
            }
        }
    }
    for &(x, y, a) in &k.hands {
        if !(c.has("hands") || c.has("thumbs")) {
            continue;
        }
        out.disc(x, y, 2.2 * s);
        for f in [-0.5, -0.15, 0.2, 0.5] {
            let aa = a + f;
            out.stroke(&[(x, y), (x + 4.5 * s * aa.cos_d(), y + 4.5 * s * aa.sin_d())], 1.0 * s, 0.5 * s);
        }
        if c.has("thumbs") {
            let aa = a - 1.5;
            out.stroke(&[(x, y), (x + 2.5 * s * aa.cos_d(), y + 2.5 * s * aa.sin_d()), (x + 4.0 * s * (a - 0.7).cos_d(), y + 4.0 * s * (a - 0.7).sin_d())], 1.3 * s, 0.6 * s);
        }
    }
    if c.has("tool") || c.has("blade") {
        let (x, y) = match (k.hands.first(), k.head) {
            (Some(h), _) => (h.0, h.1),
            (None, Some((hx, hy, hr))) => (hx + hr * 1.5, hy + hr * 1.2),
            _ => (n * 0.7, n * 0.6),
        };
        let top = (x + 3.0 * s, y - 16.0 * s);
        out.stroke(&[(x - 2.0 * s, y + 8.0 * s), top], 1.6 * s, 1.0 * s);
        if c.has("blade") {
            let v = vec![top, (top.0 + 9.0 * s, top.1 + 2.0 * s), (top.0 + 8.0 * s, top.1 + 7.0 * s), (top.0 + 0.5 * s, top.1 + 4.0 * s)];
            let bb = bbox_of(&v, 2.0);
            out.shape(move |px, py| polygon(px, py, &v), bb, 1.0 * s, 1.4 * s, 0.2);
        } else {
            out.stroke(&[(top.0 - 4.0 * s, top.1 + 1.0 * s), (top.0 + 5.0 * s, top.1 - 1.0 * s)], 2.2 * s, 1.6 * s);
        }
    }
    uncanny(c, k, out, &mut r);
    let g = k.ground.unwrap_or(n * 0.84);
    if c.has("eggs") {
        for j in 0..4 {
            let ec = (n * 0.2 + j as f64 * 7.0 * s, g - 4.5 * s - if j % 2 == 1 { 3.0 * s } else { 0.0 });
            let f = out.shape(move |px, py| ellipse(px, py, ec, 3.6 * s, 4.8 * s, 0.2), around(ec, 5.0 * s), 0.9 * s, 0.0, 0.3);
            out.stipple(&f, around(ec, 5.0 * s), 3.0, c.seed ^ j);
        }
    }
    if c.has("larva") {
        let pts: Vec<P> = (0..6).map(|i| (n * 0.62 + i as f64 * 5.0 * s, g - 3.0 * s - 1.5 * s * (i as f64).sin_d())).collect();
        let radii = vec![2.2 * s; 6];
        let bb = chain_bbox(&pts, &radii);
        out.shape(chain_field(pts.clone(), radii), bb, 0.9 * s, 0.0, 0.4);
        for p in &pts[1..] {
            out.stroke(&[(p.0 - 2.0 * s, p.1 - 2.0 * s), (p.0 - 2.0 * s, p.1 + 2.0 * s)], 0.5 * s, 0.5 * s);
        }
    }
    if c.has("glyphs") {
        let y = n - 22.0 * s;
        for j in 0..9 {
            let x = n * 0.22 + j as f64 * 6.5 * s;
            let a = r.range(0.0, PI);
            out.stroke(&[(x, y - 2.5 * s), (x + 2.5 * s * a.cos_d(), y + 2.5 * s * a.sin_d())], 0.7 * s, 0.7 * s);
            if r.f64() < 0.6 {
                out.stroke(&[(x - 1.5 * s, y), (x + 2.0 * s, y - 1.0 * s)], 0.6 * s, 0.6 * s);
            }
        }
    }
    // Producers.
    if c.has("roots") && !c.sea()
        && let Some(&base) = k.stem.first()
    {
        let mut rr = c.rng(0x2007);
        let len = n * 0.12;
        grow(out, base, FRAC_PI_2, len, 3.0 * s, 3, 0.7, 2, 0.0, false, &mut rr);
        if c.has("hyphae") {
            for _ in 0..14 {
                let (x, y) = (base.0 + rr.range(-n * 0.15, n * 0.15), base.1 + rr.range(4.0 * s, len * 1.4));
                let pts: Vec<P> = (0..=6).map(|i| (x + i as f64 * 2.0 * s, y + 1.5 * s * (i as f64 * 1.7).sin_d())).collect();
                out.stroke(&pts, 0.35 * s, 0.35 * s);
            }
        }
    }
    let tips: Vec<(f64, f64, f64)> = {
        let mut t = k.tips.clone();
        // Spread over the plant: every few tips, not the first cluster.
        let step = (t.len() / 10).max(1);
        t = t.into_iter().step_by(step).collect();
        t
    };
    if c.has("spores") && !tips.is_empty() {
        let bb = bbox_of(&tips.iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(), 6.0 * s);
        for _ in 0..30 {
            out.disc(r.range(bb.0, bb.2), r.range(bb.1 - 10.0 * s, bb.1 + 0.5 * (bb.3 - bb.1)), 0.8 * s);
        }
    }
    if c.has("needles") {
        for &(x, y, a) in &tips {
            for j in 0..6 {
                let aa = a - 0.9 + 0.36 * j as f64;
                out.stroke(&[(x, y), (x + 4.0 * s * aa.cos_d(), y + 4.0 * s * aa.sin_d())], 0.5 * s, 0.2 * s);
            }
        }
    }
    if c.has("flowers") {
        for &(x, y, _) in tips.iter().take(10) {
            for j in 0..5 {
                let a = j as f64 / 5.0 * TAU;
                let pc = (x + 2.6 * s * a.cos_d(), y + 2.6 * s * a.sin_d());
                out.shape(move |px, py| ellipse(px, py, pc, 2.4 * s, 1.3 * s, a), around(pc, 2.6 * s), 0.6 * s, 0.0, 0.15);
            }
            out.disc(x, y, 1.2 * s);
        }
    }
    if c.has("fruit") {
        for &(x, y, _) in tips.iter().skip(1).step_by(2).take(6) {
            let fc = (x, y + 7.0 * s);
            out.stroke(&[(x, y), (fc.0, fc.1 - 3.0 * s)], 0.6 * s, 0.4 * s);
            out.shape(move |px, py| ellipse(px, py, fc, 3.4 * s, 3.6 * s, 0.0), around(fc, 4.0 * s), 1.0 * s, 1.6 * s, 0.75);
        }
    }
    if c.has("cones") {
        for &(x, y, a) in tips.iter().step_by(2).take(6) {
            let cc = (x + 3.0 * s * a.cos_d(), y + 3.0 * s * a.sin_d() + 3.0 * s);
            let f = out.shape(move |px, py| ellipse(px, py, cc, 2.4 * s, 4.2 * s, 0.0), around(cc, 4.5 * s), 0.8 * s, 0.0, 0.5);
            out.fringe(&f, around(cc, 4.5 * s), 2.0 * s, 0.8 * s);
        }
    }
    if c.has("trap") {
        for &(x, y, a) in tips.iter().take(5) {
            for side in [-1.0, 1.0] {
                let pts: Vec<P> = (0..=8).map(|i| {
                    let t = i as f64 / 8.0;
                    let aa = a + side * 0.6 * (1.0 - t);
                    (x + 7.0 * s * t * aa.cos_d(), y + 7.0 * s * t * aa.sin_d())
                }).collect();
                out.stroke(&pts, 0.9 * s, 0.5 * s);
                for p in pts.iter().skip(2).step_by(2) {
                    let (tx, ty) = (p.0 + side * 2.0 * s * (a + FRAC_PI_2).cos_d(), p.1 + side * 2.0 * s * (a + FRAC_PI_2).sin_d());
                    out.stroke(&[*p, (tx, ty)], 0.4 * s, 0.2 * s);
                }
            }
        }
    }
    if c.has("thorns") {
        for &(x, y, a) in &tips {
            for side in [-1.0, 1.0] {
                let aa = a + PI + side * 0.6;
                let base = (x - 5.0 * s * a.cos_d(), y - 5.0 * s * a.sin_d());
                out.stroke(&[base, (base.0 + 3.0 * s * aa.cos_d(), base.1 + 3.0 * s * aa.sin_d())], 0.8 * s, 0.2 * s);
            }
        }
        if let Some((f, bb)) = &k.body {
            out.fringe(f, *bb, 5.0 * s, 3.0 * s);
        }
    }
    if c.has("bark") && k.stem.len() >= 2 {
        let (a, z) = (k.stem[0], k.stem[k.stem.len() - 1]);
        for j in 1..10 {
            let t = j as f64 / 10.0;
            let (x, y) = (a.0 + (z.0 - a.0) * t, a.1 + (z.1 - a.1) * t);
            out.stroke(&[(x - 3.0 * s, y), (x - 1.0 * s, y - 2.0 * s), (x + 2.5 * s, y - 0.5 * s)], 0.7 * s, 0.4 * s);
        }
    }
    if c.has("crust") && k.stem.len() >= 2 {
        let (a, z) = (k.stem[0], k.stem[k.stem.len() - 1]);
        for j in 0..6 {
            let t = r.range(0.1, 0.9);
            let (x, y) = (a.0 + (z.0 - a.0) * t + r.range(-2.0, 2.0) * s, a.1 + (z.1 - a.1) * t);
            let rr = r.range(1.5, 3.0) * s;
            let blob: Field = Rc::new(move |px, py| ((px - x).powi(2) + (py - y).powi(2)).sqrt() - rr);
            out.stipple(&blob, around((x, y), rr), 30.0, c.seed ^ j);
        }
    }
    if c.has("litter") && !c.sea() {
        for _ in 0..9 {
            let lc = (r.range(n * 0.2, n * 0.8), g - r.range(0.5, 2.0) * s);
            let rot = r.range(-0.4, 0.4);
            out.shape(move |px, py| ellipse(px, py, lc, 3.0 * s, 1.2 * s, rot), around(lc, 3.5 * s), 0.6 * s, 0.0, 0.4);
        }
    }
    let _ = l;
}

/// Points well inside the body, on a jittered grid `step` apart.
fn inside(k: &Sketch, step: f64, margin: f64, r: &mut Rng) -> Vec<P> {
    let Some((f, bb)) = &k.body else { return Vec::new() };
    let mut out = Vec::new();
    let mut y = bb.1 + step * 0.5;
    while y < bb.3 {
        let mut x = bb.0 + step * 0.5;
        while x < bb.2 {
            let p = (x + r.range(-0.3, 0.3) * step, y + r.range(-0.3, 0.3) * step);
            if f(p.0, p.1) < -margin {
                out.push(p);
            }
            x += step;
        }
        y += step;
    }
    out
}

/// Feathers on the body, and the marks no Earth animal wears together:
/// eyes everywhere, eyes on stalks, a second head, mouths along the flank,
/// a toothed maw, a lure, one great claw, veins under the skin, tendrils.
fn uncanny(c: &Ctx, k: &Sketch, out: &mut Sketch, r: &mut Rng) {
    let s = c.s;
    let head = k.head;
    if c.has("feathers") {
        // Rows of contour feathers: small scallops, overlapping tailward.
        for p in inside(k, 5.5 * s, 2.5 * s, r) {
            out.stroke(&[(p.0 + 2.2 * s, p.1 - 1.6 * s), (p.0, p.1 + 0.6 * s), (p.0 + 2.2 * s, p.1 + 2.2 * s)], 0.6 * s, 0.6 * s);
        }
        if let Some((hx, hy, hr)) = head {
            for j in 0..4 {
                let a = -2.0 + 0.22 * j as f64;
                let base = (hx - hr * 0.2, hy - hr * 0.8);
                let len = hr * (1.2 + 0.25 * j as f64);
                out.stroke(&[base, (base.0 + len * a.cos_d(), base.1 + len * a.sin_d())], 1.0 * s, 0.3 * s);
            }
        }
    }
    if c.has("many_eyes") {
        let mut spots = inside(k, 9.0 * s, 4.0 * s, r);
        if spots.is_empty() {
            spots = k.tips.iter().map(|t| (t.0, t.1)).collect();
        }
        for p in spots.into_iter().take(14) {
            let rr = r.range(1.6, 3.2) * s;
            out.ring(p.0, p.1, rr, 0.8 * s);
            out.disc(p.0 + 0.3 * rr * r.range(-1.0, 1.0), p.1 + 0.3 * rr * r.range(-1.0, 1.0), rr * 0.5);
        }
    }
    if c.has("stalk_eyes") {
        let (bx, by, br) = head.or_else(|| k.back.get(k.back.len() / 2).copied()).unwrap_or((c.n * 0.5, c.n * 0.5, 6.0 * s));
        for j in 0..4 {
            let a = -FRAC_PI_2 - 0.7 + 0.45 * j as f64 + r.range(-0.1, 0.1);
            let len = br * r.range(1.6, 2.8) + 6.0 * s;
            let base = (bx + br * 0.6 * a.cos_d(), by + br * 0.6 * a.sin_d());
            let mid = (base.0 + 0.5 * len * a.cos_d() + 2.0 * s, base.1 + 0.5 * len * a.sin_d());
            let tip = (base.0 + len * a.cos_d(), base.1 + len * a.sin_d());
            out.stroke(&[base, mid, tip], 1.0 * s, 0.5 * s);
            eye(out, tip.0, tip.1, 2.4 * s, s);
        }
    }
    if c.has("extra_head")
        && let Some((hx, hy, hr)) = head
    {
        let hc = (hx - hr * 0.6, hy - hr * 2.3);
        out.stroke(&[(hx - hr * 0.7, hy - hr * 0.4), (hx - hr * 1.0, hy - hr * 1.4), hc], hr * 0.7, hr * 0.5);
        let (rx, ry) = (hr * 0.9, hr * 0.75);
        out.shape(move |px, py| ellipse(px, py, hc, rx, ry, -0.3), around(hc, rx + 1.0), 1.4 * s, 2.6 * s, 0.55);
        eye(out, hc.0 + rx * 0.3, hc.1 - ry * 0.1, (0.35 * hr).max(2.4 * s), s);
        out.stroke(&[(hc.0 + rx * 0.5, hc.1 + ry * 0.5), (hc.0 + rx, hc.1 + ry * 0.35)], 0.8 * s, 0.5 * s);
    }
    if c.has("maw") {
        let (mx, my, mr) = match head {
            Some((hx, hy, hr)) => (hx + hr * 0.6, hy + hr * 0.2, hr * 0.55),
            None => k.back.get(k.back.len() / 2).map_or((c.n * 0.5, c.n * 0.5, 6.0 * s), |b| (b.0, b.1, b.2 * 0.5)),
        };
        let mr = mr.max(3.0 * s);
        let f: Field = Rc::new(move |px, py| ellipse(px, py, (mx, my), mr, mr, 0.0));
        out.ops.push(Op::Shape(f, around((mx, my), mr + 1.0), 1.2 * s, 1.2 * s, 0.85));
        for j in 0..12 {
            let a = j as f64 / 12.0 * TAU;
            out.stroke(&[(mx + mr * a.cos_d(), my + mr * a.sin_d()), (mx + mr * 0.5 * (a + 0.12).cos_d(), my + mr * 0.5 * (a + 0.12).sin_d())], 0.9 * s, 0.2 * s);
        }
    }
    if c.has("mouths") && k.back.len() >= 3 {
        for b in k.back.iter().skip(1).take(k.back.len() - 2).step_by(2) {
            let (x, y) = (b.0, b.1 + b.2 * 0.35);
            let w = (b.2 * 0.5).max(3.0 * s);
            out.stroke(&[(x - w, y), (x, y + w * 0.35), (x + w, y)], 1.0 * s, 1.0 * s);
            out.stroke(&[(x - w, y), (x, y - w * 0.25), (x + w, y)], 0.8 * s, 0.8 * s);
            for t in [-0.5, 0.0, 0.5] {
                out.stroke(&[(x + w * t, y - w * 0.2), (x + w * t, y + w * 0.2)], 0.5 * s, 0.3 * s);
            }
        }
    }
    if c.has("lure")
        && let Some((hx, hy, hr)) = head
    {
        let base = (hx, hy - hr * 0.9);
        let pts: Vec<P> = (0..=10)
            .map(|i| {
                let t = i as f64 / 10.0;
                (base.0 + hr * 2.2 * t, base.1 - hr * 2.0 * (PI * t * 0.8).sin_d())
            })
            .collect();
        out.stroke(&pts, 0.9 * s, 0.5 * s);
        let e = pts[10];
        out.ring(e.0, e.1, 3.0 * s, 0.8 * s);
        out.disc(e.0, e.1, 1.2 * s);
        for j in 0..8 {
            let a = j as f64 / 8.0 * TAU;
            out.stroke(&[(e.0 + 4.0 * s * a.cos_d(), e.1 + 4.0 * s * a.sin_d()), (e.0 + 6.0 * s * a.cos_d(), e.1 + 6.0 * s * a.sin_d())], 0.4 * s, 0.2 * s);
        }
    }
    if c.has("claw") {
        let (x, y, rr) = match (k.hands.first(), head) {
            (Some(h), Some((_, _, hr))) => (h.0, h.1, hr),
            (_, Some((hx, hy, hr))) => (hx + hr * 1.2, hy + hr * 1.0, hr),
            _ => (c.n * 0.66, c.n * 0.6, 8.0 * s),
        };
        let size = rr * 1.6 + 6.0 * s;
        let pc = (x + size * 0.5, y + size * 0.1);
        out.shape(move |px, py| ellipse(px, py, pc, size * 0.55, size * 0.35, -0.2), around(pc, size), 1.4 * s, 2.6 * s, 0.55);
        for (lift, w) in [(-1.0, 1.0), (1.0, 0.8)] {
            let root = (pc.0 + size * 0.45, pc.1 + lift * size * 0.1);
            let tip = (root.0 + size * 0.7, root.1 + lift * size * 0.25);
            let bend = (root.0 + size * 0.45, root.1 + lift * size * 0.32);
            out.stroke(&[root, bend, tip], 3.0 * s * w, 0.4 * s);
        }
    }
    if c.has("veins")
        && let Some((f, bb)) = &k.body
    {
        let mut rv = c.rng(0x7e1a);
        let start = ((bb.0 + bb.2) * 0.5, (bb.1 + bb.3) * 0.5);
        if f(start.0, start.1) < 0.0 {
            for j in 0..4 {
                let a = j as f64 / 4.0 * TAU + rv.range(-0.3, 0.3);
                let mut p = start;
                let mut pts = vec![p];
                let mut dir = a;
                for _ in 0..12 {
                    dir += rv.range(-0.5, 0.5);
                    let q = (p.0 + 3.0 * s * dir.cos_d(), p.1 + 3.0 * s * dir.sin_d());
                    if f(q.0, q.1) > -1.5 * s {
                        break;
                    }
                    p = q;
                    pts.push(p);
                }
                if pts.len() > 1 {
                    out.stroke(&pts, 0.7 * s, 0.25 * s);
                }
            }
        }
    }
    if c.has("tendrils") {
        for &(x, y, a) in k.tips.iter().step_by(2).take(8) {
            let pts: Vec<P> = (0..=16)
                .map(|i| {
                    let t = i as f64 / 16.0;
                    let rr = 6.0 * s * (1.0 - 0.7 * t);
                    let aa = a + t * 7.0;
                    (x + 5.0 * s * t * a.cos_d() + rr * aa.cos_d() * t, y + 5.0 * s * t * a.sin_d() + rr * aa.sin_d() * t)
                })
                .collect();
            out.stroke(&pts, 0.7 * s, 0.25 * s);
        }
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

    /// Every frame draws, with every mark on, at its parameter bounds.
    #[test]
    fn every_frame_and_mark_draws() {
        use super::*;
        let w = World::new(3, 2, Params::default());
        let l = w.life.lineages[0].clone();
        let marks: Vec<&'static str> = crate::bodies::MARKS.iter().map(|m| m.0).collect();
        for f in crate::bodies::FRAMES {
            for (salt, habitat) in [(1u64, Habitat::Sea), (2, Habitat::Land)] {
                let mut l = l.clone();
                l.habitat = habitat;
                let ctx = Ctx { l: &l, s: 0.5, n: 128.0, seed: salt, marks: &marks };
                let k = draw_frame(f.name, &ctx, &mut Build::new(salt, f, None));
                let mut c = Canvas::new(128, salt);
                let mut behind = Sketch::default();
                let bare = || draw_frame(f.name, &Ctx { marks: &[], ..ctx }, &mut Build::new(salt, f, None)).ops;
                marks_behind(&ctx, &k, &mut behind, &bare);
                c.run(&behind.ops);
                c.run(&k.ops);
                let mut front = Sketch::default();
                marks_front(&ctx, &k, &mut front);
                c.run(&front.ops);
                let inked = c.ink.iter().filter(|&&a| a > 0.5).count();
                assert!(inked > 200, "frame {} drew {inked} px", f.name);
            }
        }
    }
}
