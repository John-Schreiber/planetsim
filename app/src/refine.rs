//! A finer render mesh over the simulation mesh.
//!
//! Each simulation triangle is split `m`×`m`; the new vertices sit on the
//! sphere (not on the flat triangle), so the silhouette is round, and their
//! elevation and colour are blended from the triangle's three corners, so
//! colours shade smoothly instead of in flat facets. Shared edges and
//! corners are welded so normals are smooth across triangles.
//!
//! Each render vertex samples the simulation fields at a point displaced by
//! fractal noise (a domain warp of about half a cell), so the edges of
//! cells — a lone land cell's hexagon, straight runs of coast, biome borders —
//! come out ragged instead of tracing the simulation mesh.

use std::collections::HashMap;

use rayon::prelude::*;

use sim::mesh::{Mesh, normalize};
use sim::noise::Noise;

pub struct Refined {
    /// Each render vertex: three simulation vertices and their weights.
    pub source: Vec<([u32; 3], [f32; 3])>,
    /// Unit direction of each render vertex, simulation coordinates.
    pub dir: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
    /// Triangles around each render vertex (CSR): `vertex_tris[tri_start[v]..tri_start[v + 1]]`.
    tri_start: Vec<u32>,
    vertex_tris: Vec<u32>,
}

/// Split factor that keeps the render mesh near `budget` vertices.
pub fn factor_for(cells: usize, budget: usize) -> u32 {
    let m = ((budget as f64 / cells.max(1) as f64).sqrt()).floor() as u32;
    m.clamp(1, 6)
}

pub fn refine(mesh: &Mesh, m: u32) -> Refined {
    let m = m.max(1);
    // Weld key: the vertex's simulation corners and integer weights, sorted.
    let mut index: HashMap<Vec<(u32, u32)>, u32> = HashMap::new();
    let mut source = Vec::new();
    let mut dir = Vec::new();
    let mut tris = Vec::new();
    for t in &mesh.tris {
        let mut ids = vec![vec![0u32; (m + 1) as usize]; (m + 1) as usize];
        for a in 0..=m {
            for b in 0..=(m - a) {
                let c = m - a - b;
                let mut key: Vec<(u32, u32)> =
                    [(t[0], a), (t[1], b), (t[2], c)].into_iter().filter(|&(_, w)| w > 0).collect();
                key.sort_unstable();
                let id = *index.entry(key).or_insert_with(|| {
                    let w = [a, b, c].map(|x| x as f64 / m as f64);
                    let p = [0, 1, 2].map(|d| {
                        w[0] * mesh.pos[t[0] as usize][d] + w[1] * mesh.pos[t[1] as usize][d] + w[2] * mesh.pos[t[2] as usize][d]
                    });
                    dir.push(normalize(p));
                    source.push((*t, w.map(|x| x as f32)));
                    (source.len() - 1) as u32
                });
                ids[a as usize][b as usize] = id;
            }
        }
        // Same winding as the simulation triangle (corner 0 → 1 → 2).
        for a in 0..m {
            for b in 0..(m - a) {
                let (a, b) = (a as usize, b as usize);
                tris.push([ids[a + 1][b], ids[a][b + 1], ids[a][b]]);
                if a + b + 1 < m as usize {
                    tris.push([ids[a + 1][b], ids[a + 1][b + 1], ids[a][b + 1]]);
                }
            }
        }
    }
    warp_sources(mesh, &dir, &mut source);
    let mut count = vec![0u32; source.len() + 1];
    for t in &tris {
        for &v in t {
            count[v as usize + 1] += 1;
        }
    }
    for i in 1..count.len() {
        count[i] += count[i - 1];
    }
    let mut fill = count.clone();
    let mut vertex_tris = vec![0u32; tris.len() * 3];
    for (k, t) in tris.iter().enumerate() {
        for &v in t {
            vertex_tris[fill[v as usize] as usize] = k as u32;
            fill[v as usize] += 1;
        }
    }
    Refined { source, dir, tris, tri_start: count, vertex_tris }
}

/// Domain warp, in cell spacings: typical displacement of a sample point.
const WARP_CELLS: f64 = 1.6;
/// Wavelength of the warp's largest octave, in cell spacings.
const WARP_WAVELENGTH_CELLS: f64 = 3.0;

/// Move each render vertex's sample point by a fractal vector field and
/// re-locate it on the simulation mesh.
fn warp_sources(mesh: &Mesh, dir: &[[f64; 3]], source: &mut [([u32; 3], [f32; 3])]) {
    let spacing = mesh.mean_spacing();
    let freq = 1.0 / (WARP_WAVELENGTH_CELLS * spacing);
    let amp = WARP_CELLS * spacing;
    let noise = [Noise::new(0x51a7), Noise::new(0x9e37), Noise::new(0x2c6b)];
    source.par_iter_mut().zip(dir).for_each(|(src, &d)| {
        let q = d.map(|c| c * freq);
        let v: [f64; 3] = std::array::from_fn(|k| noise[k].fbm(q, 4));
        // Tangential part only, and never more than a cell.
        let along = v[0] * d[0] + v[1] * d[1] + v[2] * d[2];
        let mut t = [0, 1, 2].map(|k| (v[k] - along * d[k]) * amp);
        let len = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        if len > spacing {
            t = t.map(|c| c * spacing / len);
        }
        let p = normalize([d[0] + t[0], d[1] + t[1], d[2] + t[2]]);
        let hint = src.0[(0..3).max_by(|&a, &b| src.1[a].total_cmp(&src.1[b])).unwrap_or(0)];
        if let (_, Some((tri, w))) = mesh.locate(p, hint) {
            *src = (tri, w.map(|x| x as f32));
        }
    });
}

impl Refined {
    /// Blend a per-cell field onto the render vertices.
    pub fn blend<const N: usize>(&self, f: impl Fn(usize) -> [f32; N] + Sync) -> Vec<[f32; N]> {
        self.source
            .par_iter()
            .map(|(t, w)| {
                let (a, b, c) = (f(t[0] as usize), f(t[1] as usize), f(t[2] as usize));
                std::array::from_fn(|k| w[0] * a[k] + w[1] * b[k] + w[2] * c[k])
            })
            .collect()
    }

    /// Smooth vertex normals for vertex positions `p` (area-weighted).
    pub fn normals(&self, p: &[[f32; 3]]) -> Vec<[f32; 3]> {
        let face: Vec<[f32; 3]> = self
            .tris
            .par_iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| p[i as usize]);
                let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
            })
            .collect();
        (0..p.len())
            .into_par_iter()
            .map(|v| {
                let mut n = [0.0f32; 3];
                for &t in &self.vertex_tris[self.tri_start[v] as usize..self.tri_start[v + 1] as usize] {
                    let f = face[t as usize];
                    n = [n[0] + f[0], n[1] + f[1], n[2] + f[2]];
                }
                let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-20);
                [n[0] / l, n[1] / l, n[2] / l]
            })
            .collect()
    }

    /// Vertex positions in Bevy coordinates (y up) for heights `h` above sea
    /// (m) at relief scale `k` (radii per metre); the sea is the unit sphere.
    pub fn positions(&self, h: &[f32], k: f32) -> Vec<[f32; 3]> {
        self.dir
            .par_iter()
            .zip(h)
            .map(|(p, &h)| {
                let s = 1.0 + k * h;
                [p[0] as f32 * s, p[2] as f32 * s, -p[1] as f32 * s]
            })
            .collect()
    }
}
