//! The legacy render mesh over the simulation's space (shown on the flat
//! map, during the globe↔map blend, or with `PLANETSIM_LEGACY_GLOBE=1`).
//!
//! Its vertices are a cached render-only icosphere (`topology::render_icosphere`)
//! with about `budget` vertices; each samples the space's three heaviest
//! leaves (`Topology::locate3`). The GPU blends each vertex's three cells
//! (`source`) from per-cell data; see `globe_vertex.wesl`.

use std::sync::OnceLock;

use rayon::prelude::*;

use crate::render::topology::{Topology, render_icosphere};

pub struct Refined {
    /// Each render vertex: three simulation leaves and their weights.
    pub source: Vec<([u32; 3], [f32; 3])>,
    /// Unit direction of each render vertex, simulation coordinates.
    pub dir: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
}

/// Icosphere level with at most `budget` vertices (at least 2).
pub fn level_for(budget: usize) -> u32 {
    let mut l = 2;
    while 10 * 4usize.pow(l + 1) + 2 <= budget && l < 10 {
        l += 1;
    }
    l
}

type CachedIco = (u32, Vec<[f64; 3]>, Vec<[u32; 3]>);

fn cached_icosphere(level: u32) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    static CACHE: OnceLock<CachedIco> = OnceLock::new();
    if let Some((l, d, t)) = CACHE.get()
        && *l == level
    {
        return (d.clone(), t.clone());
    }
    let (dir, tris) = render_icosphere(level);
    let _ = CACHE.set((level, dir.clone(), tris.clone()));
    (dir, tris)
}

pub fn refine(topo: &Topology, budget: usize) -> Refined {
    let (dir, tris) = cached_icosphere(level_for(budget));
    let source = dir.par_iter().map(|&d| topo.locate3(d)).collect();
    Refined { source, dir, tris }
}

impl Refined {
    /// Vertex positions in Bevy coordinates (y up) for heights `h` above sea
    /// (m) at relief scale `k` (radii per metre); the sea is the unit sphere.
    pub fn positions(&self, h: &[f32], k: f32) -> Vec<[f32; 3]> {
        self.dir
            .par_iter()
            .zip(h)
            .map(|(p, &h)| {
                let s = 1.0 + k * h;
                (crate::util::math::to_bevy(*p) * s).to_array()
            })
            .collect()
    }
}
