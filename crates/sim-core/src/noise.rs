//! Seeded 3D gradient noise (Perlin-style). Integer hashing only, so results
//! are identical on every platform, which keeps the simulation deterministic.

use crate::mesh::V3;

const GRAD: [[f64; 3]; 12] = [
    [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0], [-1.0, 0.0, 1.0], [1.0, 0.0, -1.0], [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0], [0.0, -1.0, 1.0], [0.0, 1.0, -1.0], [0.0, -1.0, -1.0],
];

#[inline]
fn hash(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut h = seed
        ^ (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

#[inline]
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
/// Hermite step from 0 at `e0` to 1 at `e1`.
pub fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[derive(Clone, Copy, Debug)]
pub struct Noise {
    seed: u32,
}

impl Noise {
    pub fn new(seed: u32) -> Self {
        Noise { seed }
    }

    /// Gradient noise, roughly in [-1, 1].
    pub fn sample(&self, p: V3) -> f64 {
        let (xf, yf, zf) = (p[0].floor(), p[1].floor(), p[2].floor());
        let (x0, y0, z0) = (xf as i32, yf as i32, zf as i32);
        let (fx, fy, fz) = (p[0] - xf, p[1] - yf, p[2] - zf);
        let g = |dx: i32, dy: i32, dz: i32| {
            let gr = GRAD[(hash(x0 + dx, y0 + dy, z0 + dz, self.seed) % 12) as usize];
            gr[0] * (fx - dx as f64) + gr[1] * (fy - dy as f64) + gr[2] * (fz - dz as f64)
        };
        let (u, v, w) = (fade(fx), fade(fy), fade(fz));
        let x00 = lerp(g(0, 0, 0), g(1, 0, 0), u);
        let x10 = lerp(g(0, 1, 0), g(1, 1, 0), u);
        let x01 = lerp(g(0, 0, 1), g(1, 0, 1), u);
        let x11 = lerp(g(0, 1, 1), g(1, 1, 1), u);
        lerp(lerp(x00, x10, v), lerp(x01, x11, v), w)
    }

    /// Fractal sum of octaves, normalized to roughly [-1, 1].
    pub fn fbm(&self, p: V3, octaves: u32) -> f64 {
        let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
        for o in 0..octaves {
            // Offset each octave so they don't share lattice points.
            let off = o as f64 * 17.13;
            sum += amp * self.sample([p[0] * freq + off, p[1] * freq - off, p[2] * freq + 0.5 * off]);
            norm += amp;
            amp *= 0.5;
            freq *= 2.0;
        }
        sum / norm
    }

    /// Ridged multifractal in [0, 1]: sharp crests, good for mountain belts.
    pub fn ridged(&self, p: V3, octaves: u32) -> f64 {
        let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
        for o in 0..octaves {
            let off = o as f64 * 31.7;
            let n = self.sample([p[0] * freq - off, p[1] * freq + off, p[2] * freq + off]);
            let r = 1.0 - n.abs().min(1.0);
            sum += amp * r * r;
            norm += amp;
            amp *= 0.5;
            freq *= 2.0;
        }
        sum / norm
    }
}
