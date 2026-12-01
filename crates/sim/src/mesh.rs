//! Geodesic mesh: a subdivided icosahedron on the unit sphere.
//!
//! Each vertex is a simulation cell (the cell is its Voronoi region). Level L
//! has 10·4^L + 2 cells: level 7 ≈ 164k (~55 km on Earth), level 8 ≈ 655k.

use crate::dmath::DetMath;
use std::collections::HashMap;
use std::f64::consts::PI;

pub type V3 = [f64; 3];

#[inline]
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
#[inline]
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
#[inline]
pub fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}
#[inline]
pub fn normalize(a: V3) -> V3 {
    scale(a, 1.0 / length(a))
}
#[inline]
pub fn triple(a: V3, b: V3, c: V3) -> f64 {
    dot(a, cross(b, c))
}

/// Unit vector for longitude/latitude in radians (z is the polar axis).
pub fn from_lon_lat(lon: f64, lat: f64) -> V3 {
    let c = lat.cos_d();
    [c * lon.cos_d(), c * lon.sin_d(), lat.sin_d()]
}

/// Local east and north unit vectors at a point on the unit sphere. At the
/// poles, where east is undefined, east is taken along +x.
pub fn tangent_frame(p: V3) -> (V3, V3) {
    let e = cross([0.0, 0.0, 1.0], p);
    let e = if dot(e, e) < 1e-18 { [1.0, 0.0, 0.0] } else { normalize(e) };
    (e, cross(p, e))
}

pub fn to_lon_lat(p: V3) -> (f64, f64) {
    (p[1].atan2_d(p[0]), p[2].clamp(-1.0, 1.0).asin_d())
}

/// Triangle containing a point, with barycentric-style weights summing to 1.
pub type Located = ([u32; 3], [f64; 3]);

#[derive(Clone)]
pub struct Mesh {
    pub level: u32,
    pub pos: Vec<V3>,
    pub tris: Vec<[u32; 3]>,
    /// Cell areas in steradians (sum to 4π).
    pub area: Vec<f64>,
    nbr_off: Vec<u32>,
    nbr: Vec<u32>,
    /// Great-circle angle (radians) to each neighbor, parallel to `nbr`.
    nbr_angle: Vec<f64>,
    vtri_off: Vec<u32>,
    vtri: Vec<u32>,
    /// Lat/lon table of nearby cells, for starting point-location walks anywhere.
    grid_w: usize,
    grid_h: usize,
    grid: Vec<u32>,
}

/// A mesh is fully determined by its subdivision level, so it serializes as
/// that one number and is rebuilt on load.
impl serde::Serialize for Mesh {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.level.serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for Mesh {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let level = u32::deserialize(d)?;
        // Level 12 is ~168M cells, well past anything that runs.
        if level > 12 {
            return Err(serde::de::Error::custom(format!("mesh level {level} is out of range")));
        }
        Ok(Mesh::icosphere(level))
    }
}

impl Mesh {
    pub fn icosphere(level: u32) -> Self {
        let t = (1.0 + 5f64.sqrt()) / 2.0;
        let mut pos: Vec<V3> = [
            [-1.0, t, 0.0],
            [1.0, t, 0.0],
            [-1.0, -t, 0.0],
            [1.0, -t, 0.0],
            [0.0, -1.0, t],
            [0.0, 1.0, t],
            [0.0, -1.0, -t],
            [0.0, 1.0, -t],
            [t, 0.0, -1.0],
            [t, 0.0, 1.0],
            [-t, 0.0, -1.0],
            [-t, 0.0, 1.0],
        ]
        .iter()
        .map(|&p| normalize(p))
        .collect();
        let mut tris: Vec<[u32; 3]> = vec![
            [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
            [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
            [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
            [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
        ];
        // Orient every face counter-clockwise seen from outside; subdivision keeps it.
        for tr in &mut tris {
            let [a, b, c] = tr.map(|v| pos[v as usize]);
            if triple(a, b, c) < 0.0 {
                tr.swap(1, 2);
            }
        }

        for _ in 0..level {
            let mut cache: HashMap<(u32, u32), u32> = HashMap::with_capacity(tris.len() * 3 / 2);
            let mut mid = |a: u32, b: u32, pos: &mut Vec<V3>| -> u32 {
                let key = if a < b { (a, b) } else { (b, a) };
                *cache.entry(key).or_insert_with(|| {
                    let (pa, pb) = (pos[a as usize], pos[b as usize]);
                    pos.push(normalize([pa[0] + pb[0], pa[1] + pb[1], pa[2] + pb[2]]));
                    (pos.len() - 1) as u32
                })
            };
            let mut next = Vec::with_capacity(tris.len() * 4);
            for &[a, b, c] in &tris {
                let ab = mid(a, b, &mut pos);
                let bc = mid(b, c, &mut pos);
                let ca = mid(c, a, &mut pos);
                next.extend_from_slice(&[[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
            }
            tris = next;
        }

        let n = pos.len();
        let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut vt: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut area = vec![0.0; n];
        for (ti, &[a, b, c]) in tris.iter().enumerate() {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                adj[u as usize].push(v);
                adj[v as usize].push(u);
            }
            let (pa, pb, pc) = (pos[a as usize], pos[b as usize], pos[c as usize]);
            let ar = 0.5 * length(cross(sub(pb, pa), sub(pc, pa)));
            for v in [a, b, c] {
                vt[v as usize].push(ti as u32);
                area[v as usize] += ar / 3.0;
            }
        }
        let total: f64 = area.iter().sum();
        let s = 4.0 * PI / total;
        area.iter_mut().for_each(|a| *a *= s);

        let mut nbr_off = Vec::with_capacity(n + 1);
        let mut nbr = Vec::with_capacity(n * 6);
        let mut nbr_angle = Vec::with_capacity(n * 6);
        nbr_off.push(0);
        for (i, list) in adj.iter_mut().enumerate() {
            list.sort_unstable();
            list.dedup();
            for &j in list.iter() {
                nbr.push(j);
                nbr_angle.push(dot(pos[i], pos[j as usize]).clamp(-1.0, 1.0).acos_d());
            }
            nbr_off.push(nbr.len() as u32);
        }
        let mut vtri_off = Vec::with_capacity(n + 1);
        let mut vtri = Vec::with_capacity(tris.len() * 3);
        vtri_off.push(0);
        for list in &vt {
            vtri.extend_from_slice(list);
            vtri_off.push(vtri.len() as u32);
        }

        let mut mesh = Mesh { level, pos, tris, area, nbr_off, nbr, nbr_angle, vtri_off, vtri, grid_w: 0, grid_h: 0, grid: Vec::new() };
        let gh = ((n as f64).sqrt() as usize).max(8);
        let gw = 2 * gh;
        let mut grid = vec![0u32; gw * gh];
        let mut hint = 0u32;
        for y in 0..gh {
            let lat = PI / 2.0 - (y as f64 + 0.5) / gh as f64 * PI;
            for x in 0..gw {
                let lon = -PI + (x as f64 + 0.5) / gw as f64 * 2.0 * PI;
                hint = mesh.nearest(from_lon_lat(lon, lat), hint);
                grid[y * gw + x] = hint;
            }
        }
        (mesh.grid_w, mesh.grid_h, mesh.grid) = (gw, gh, grid);
        mesh
    }

    /// A cell near direction `p`, from the lookup table.
    #[inline]
    pub fn hint(&self, p: V3) -> u32 {
        let (lon, lat) = to_lon_lat(p);
        let x = (((lon + PI) / (2.0 * PI)) * self.grid_w as f64) as usize;
        let y = (((PI / 2.0 - lat) / PI) * self.grid_h as f64) as usize;
        self.grid[y.min(self.grid_h - 1) * self.grid_w + x.min(self.grid_w - 1)]
    }

    /// Nearest cell to `p` with no prior hint.
    #[inline]
    pub fn nearest_fast(&self, p: V3) -> u32 {
        self.nearest(p, self.hint(p))
    }

    pub fn len(&self) -> usize {
        self.pos.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pos.is_empty()
    }

    #[inline]
    pub fn neighbors(&self, i: usize) -> &[u32] {
        &self.nbr[self.nbr_off[i] as usize..self.nbr_off[i + 1] as usize]
    }

    #[inline]
    pub fn neighbor_angles(&self, i: usize) -> &[f64] {
        &self.nbr_angle[self.nbr_off[i] as usize..self.nbr_off[i + 1] as usize]
    }

    #[inline]
    pub fn vertex_tris(&self, i: usize) -> &[u32] {
        &self.vtri[self.vtri_off[i] as usize..self.vtri_off[i + 1] as usize]
    }

    /// Mean distance between neighboring cells, in radians.
    pub fn mean_spacing(&self) -> f64 {
        self.nbr_angle.iter().sum::<f64>() / self.nbr_angle.len() as f64
    }

    /// Nearest cell to direction `p`, by greedy walk from `hint`. Fast when
    /// consecutive queries are close together.
    pub fn nearest(&self, p: V3, hint: u32) -> u32 {
        let mut cur = hint as usize;
        let mut best = dot(p, self.pos[cur]);
        loop {
            let start = cur;
            for &nb in self.neighbors(start) {
                let d = dot(p, self.pos[nb as usize]);
                if d > best {
                    best = d;
                    cur = nb as usize;
                }
            }
            if cur == start {
                return cur as u32;
            }
        }
    }

    /// Nearest cell, plus the triangle containing `p` when it can be found.
    pub fn locate(&self, p: V3, hint: u32) -> (u32, Option<Located>) {
        let v = self.nearest(p, hint) as usize;
        let found = self
            .tri_containing(p, self.vertex_tris(v))
            .or_else(|| self.neighbors(v).iter().find_map(|&nb| self.tri_containing(p, self.vertex_tris(nb as usize))));
        (v as u32, found)
    }

    fn tri_containing(&self, p: V3, candidates: &[u32]) -> Option<Located> {
        const TOL: f64 = -1e-12;
        for &t in candidates {
            let tri = self.tris[t as usize];
            let [a, b, c] = tri.map(|v| self.pos[v as usize]);
            let w = [triple(p, b, c), triple(a, p, c), triple(a, b, p)];
            if w.iter().all(|&x| x >= TOL) {
                let s = w[0] + w[1] + w[2];
                return Some((tri, w.map(|x| x / s)));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_area() {
        for level in 0..5 {
            let m = Mesh::icosphere(level);
            assert_eq!(m.len(), 10 * 4usize.pow(level) + 2);
            let total: f64 = m.area.iter().sum();
            assert!((total - 4.0 * PI).abs() < 1e-9);
            for i in 0..m.len() {
                let d = m.neighbors(i).len();
                assert!(d == 5 || d == 6, "vertex {i} has {d} neighbors");
            }
        }
    }

    #[test]
    fn locate_finds_triangles() {
        let m = Mesh::icosphere(4);
        let mut hint = 0;
        let mut misses = 0;
        for k in 0..2000 {
            let lon = (k as f64 * 0.731).rem_euclid(2.0 * PI) - PI;
            let lat = ((k as f64 * 0.377).sin_d()) * 1.5;
            let (v, tri) = m.locate(from_lon_lat(lon, lat), hint);
            hint = v;
            if tri.is_none() {
                misses += 1;
            }
        }
        assert_eq!(misses, 0);
    }
}
