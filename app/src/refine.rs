//! A finer render mesh over the simulation mesh.
//!
//! Each simulation triangle is split `m`×`m`; the new vertices sit on the
//! sphere (not on the flat triangle), so the silhouette is round, and their
//! elevation and colour are blended from the triangle's three corners, so
//! colours shade smoothly instead of in flat facets. Shared edges and
//! corners are welded so normals are smooth across triangles.

use std::collections::HashMap;

use sim::mesh::{Mesh, normalize};

pub struct Refined {
    /// Each render vertex: three simulation vertices and their weights.
    pub source: Vec<([u32; 3], [f32; 3])>,
    /// Unit direction of each render vertex, simulation coordinates.
    pub dir: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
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
    Refined { source, dir, tris }
}

impl Refined {
    pub fn len(&self) -> usize {
        self.source.len()
    }

    /// Blend a per-cell field onto the render vertices.
    pub fn blend<const N: usize>(&self, f: impl Fn(usize) -> [f32; N]) -> Vec<[f32; N]> {
        self.source
            .iter()
            .map(|(t, w)| {
                let (a, b, c) = (f(t[0] as usize), f(t[1] as usize), f(t[2] as usize));
                std::array::from_fn(|k| w[0] * a[k] + w[1] * b[k] + w[2] * c[k])
            })
            .collect()
    }
}
