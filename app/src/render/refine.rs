//! The legacy render mesh over the simulation's space (shown on the flat
//! map, during the globe↔map blend, or with `PLANETSIM_LEGACY_GLOBE=1`).
//!
//! Its vertices are a render-only icosphere (`topology::render_icosphere`)
//! with about `budget` vertices; each samples the space's three heaviest
//! leaves (`Topology::locate3`) at a point displaced by fractal noise (a
//! domain warp of about a cell), so the edges of cells — a lone land leaf,
//! straight runs of coast, biome borders — come out ragged instead of
//! tracing the grid. The GPU blends each vertex's three cells (`source`)
//! from per-cell data; see `globe_vertex.wesl`.

use rayon::prelude::*;

use sim::geom::normalize;
use sim::noise::Noise;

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

pub fn refine(topo: &Topology, budget: usize) -> Refined {
    let (dir, tris) = render_icosphere(level_for(budget));
    let spacing = topo.mean_spacing();
    let noise = warp_noises();
    let source = dir.par_iter().map(|&d| topo.locate3(warp_dir(d, spacing, &noise))).collect();
    Refined { source, dir, tris }
}

/// Domain warp, in cell spacings: typical displacement of a sample point.
const WARP_CELLS: f64 = 1.6;
/// Wavelength of the warp's largest octave, in cell spacings.
const WARP_WAVELENGTH_CELLS: f64 = 3.0;

/// Fixed noise generators for the cell-edge domain warp (shared between
/// `refine.rs` and the CDLOD cube-map lookup bake in `tiles.rs`).
pub(crate) fn warp_noises() -> [Noise; 3] {
    [Noise::new(0x51a7), Noise::new(0x9e37), Noise::new(0x2c6b)]
}

/// Displace a unit direction `d` (simulation axes) tangentially by the fractal
/// cell-edge warp for a mesh with mean cell spacing `spacing` (radians).
pub(crate) fn warp_dir(d: [f64; 3], spacing: f64, noise: &[Noise; 3]) -> [f64; 3] {
    let freq = 1.0 / (WARP_WAVELENGTH_CELLS * spacing);
    let amp = WARP_CELLS * spacing;
    let q = d.map(|c| c * freq);
    let v: [f64; 3] = std::array::from_fn(|k| noise[k].fbm(q, 4));
    // Tangential part only, and never more than a cell.
    let along = v[0] * d[0] + v[1] * d[1] + v[2] * d[2];
    let mut t = [0, 1, 2].map(|k| (v[k] - along * d[k]) * amp);
    let len = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
    if len > spacing {
        t = t.map(|c| c * spacing / len);
    }
    normalize([d[0] + t[0], d[1] + t[1], d[2] + t[2]])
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
