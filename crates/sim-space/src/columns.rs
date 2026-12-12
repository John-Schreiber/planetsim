//! Shell columns: layers under and over each leaf (`docs/sim-space.md` §5).
//!
//! One generic store serves rock (on crust particles), ocean and air (on
//! leaves). Layers sit bottom (index 0) to top. Each column has a fixed
//! capacity in flat storage, so 100k columns are one allocation, not 100k
//! small `Vec`s. A full column compacts: the neighbouring pair with the
//! lowest merge cost merges (ties: the lowest index), never touching the
//! top `keep_top` layers.

use crate::space::{Origin, Remap, Space};

/// A layer type: rock or fluid.
pub trait Layer: Copy + Default + PartialEq + std::fmt::Debug {
    fn thickness(&self) -> f32;
    fn set_thickness(&mut self, t: f32);
    /// `self` below, `above` on top: one layer with the summed thickness.
    fn merge(self, above: Self) -> Self;
    /// How much detail merging these two loses; the lowest pair merges first.
    fn merge_cost(&self, above: &Self) -> f32;
}

/// A rock layer, 12 bytes. `material` indexes the sim's materials table;
/// sim-space doesn't read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RockLayer {
    pub material: u16,
    /// m
    pub thickness: f32,
    /// Myr at deposition.
    pub age: f32,
}

/// How much more a merge of different materials costs than one of the same.
const MATERIAL_COST: f32 = 16.0;

impl Layer for RockLayer {
    fn thickness(&self) -> f32 {
        self.thickness
    }
    fn set_thickness(&mut self, t: f32) {
        self.thickness = t;
    }
    /// Thickness sums, age is the thickness-weighted mean, material is the
    /// thicker layer's (the lower one on a tie).
    fn merge(self, above: Self) -> Self {
        let t = self.thickness + above.thickness;
        let age = if t > 0.0 { (self.age * self.thickness + above.age * above.thickness) / t } else { self.age };
        let material = if above.thickness > self.thickness { above.material } else { self.material };
        RockLayer { material, thickness: t, age }
    }
    /// Thin layers and same-material neighbours merge first, so a thick
    /// sedimentary stack keeps its structure and uniform rock collapses.
    fn merge_cost(&self, above: &Self) -> f32 {
        let f = if self.material == above.material { 1.0 } else { MATERIAL_COST };
        (self.thickness + above.thickness) * f
    }
}

/// An ocean or air layer: thickness and two intensive properties (ocean:
/// temperature, salinity; air: temperature, humidity).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FluidLayer {
    /// m
    pub thickness: f32,
    pub temperature: f32,
    pub tracer: f32,
}

impl Layer for FluidLayer {
    fn thickness(&self) -> f32 {
        self.thickness
    }
    fn set_thickness(&mut self, t: f32) {
        self.thickness = t;
    }
    /// Thickness sums; properties are thickness-weighted means, so heat
    /// and tracer are kept.
    fn merge(self, above: Self) -> Self {
        let t = self.thickness + above.thickness;
        if t <= 0.0 {
            return FluidLayer { thickness: 0.0, ..self };
        }
        let w = |a: f32, b: f32| (a * self.thickness + b * above.thickness) / t;
        FluidLayer { thickness: t, temperature: w(self.temperature, above.temperature), tracer: w(self.tracer, above.tracer) }
    }
    fn merge_cost(&self, above: &Self) -> f32 {
        (self.thickness + above.thickness) * (1.0 + (self.temperature - above.temperature).abs() + (self.tracer - above.tracer).abs())
    }
}

/// Fixed-capacity columns in flat storage: column `i` is
/// `layers[i·cap .. i·cap + count[i]]`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Columns<L: Layer> {
    cap: u8,
    keep_top: u8,
    layers: Vec<L>,
    count: Vec<u8>,
}

impl<L: Layer> Columns<L> {
    /// `n` empty columns of `cap` layers, compaction sparing the top
    /// `keep_top` (from `shells.toml`).
    pub fn new(n: usize, cap: u8, keep_top: u8) -> Self {
        assert!(cap >= 1 && keep_top < cap);
        Columns { cap, keep_top, layers: vec![L::default(); n * cap as usize], count: vec![0; n] }
    }

    pub fn len(&self) -> usize {
        self.count.len()
    }

    pub fn is_empty(&self) -> bool {
        self.count.is_empty()
    }

    pub fn capacity(&self) -> u8 {
        self.cap
    }

    /// Column `i`, bottom first.
    pub fn get(&self, i: usize) -> &[L] {
        let s = i * self.cap as usize;
        &self.layers[s..s + self.count[i] as usize]
    }

    fn get_mut(&mut self, i: usize) -> &mut [L] {
        let s = i * self.cap as usize;
        &mut self.layers[s..s + self.count[i] as usize]
    }

    /// Total thickness of column `i`.
    pub fn depth(&self, i: usize) -> f32 {
        self.get(i).iter().map(|l| l.thickness()).sum()
    }

    /// Add a layer on top, compacting first when full.
    pub fn push_top(&mut self, i: usize, l: L) {
        if self.count[i] == self.cap {
            self.compact(i, self.cap as usize - 1);
        }
        let s = i * self.cap as usize + self.count[i] as usize;
        self.layers[s] = l;
        self.count[i] += 1;
    }

    /// Replace column `i` (at most `cap` layers).
    pub fn set_column(&mut self, i: usize, layers: &[L]) {
        assert!(layers.len() <= self.cap as usize);
        let s = i * self.cap as usize;
        self.layers[s..s + layers.len()].copy_from_slice(layers);
        self.count[i] = layers.len() as u8;
    }

    /// Strip `depth` from the top of column `i`; `removed` gets each
    /// removed piece (a partly eroded layer gives a copy with the removed
    /// thickness). Returns the depth actually removed.
    pub fn erode(&mut self, i: usize, depth: f32, mut removed: impl FnMut(L)) -> f32 {
        let mut left = depth;
        while left > 0.0 && self.count[i] > 0 {
            let top = i * self.cap as usize + self.count[i] as usize - 1;
            let l = self.layers[top];
            if l.thickness() <= left {
                left -= l.thickness();
                removed(l);
                self.count[i] -= 1;
            } else {
                let mut piece = l;
                piece.set_thickness(left);
                removed(piece);
                self.layers[top].set_thickness(l.thickness() - left);
                left = 0.0;
            }
        }
        depth - left
    }

    /// Split layer `layer` of column `i` in two with the same properties:
    /// the lower part `frac` of the thickness. Compacts first when full.
    pub fn split(&mut self, i: usize, layer: usize, frac: f32) {
        if self.count[i] == self.cap {
            return;
        }
        let c = self.count[i] as usize;
        assert!(layer < c);
        let s = i * self.cap as usize;
        self.layers.copy_within(s + layer..s + c, s + layer + 1);
        let t = self.layers[s + layer].thickness();
        self.layers[s + layer].set_thickness(t * frac);
        self.layers[s + layer + 1].set_thickness(t - t * frac);
        self.count[i] += 1;
    }

    /// Merge layer `layer` of column `i` with the one above it.
    pub fn merge(&mut self, i: usize, layer: usize) {
        let c = self.count[i] as usize;
        assert!(layer + 1 < c);
        let col = self.get_mut(i);
        col[layer] = col[layer].merge(col[layer + 1]);
        col.copy_within(layer + 2..c, layer + 1);
        self.count[i] -= 1;
    }

    /// Merge lowest-cost pairs until column `i` has at most `keep` layers,
    /// never merging into the top `keep_top`. Ties go to the lowest index.
    pub fn compact(&mut self, i: usize, keep: usize) {
        while self.count[i] as usize > keep {
            let c = self.count[i] as usize;
            let last_pair = c.saturating_sub(self.keep_top as usize + 1);
            if last_pair == 0 {
                return;
            }
            let col = self.get(i);
            let mut best = 0;
            let mut best_cost = f32::INFINITY;
            for k in 0..last_pair {
                let cost = col[k].merge_cost(&col[k + 1]);
                if cost < best_cost {
                    best = k;
                    best_cost = cost;
                }
            }
            self.merge(i, best);
        }
    }

    /// Keep the columns where `keep[i]` (particles' `compact`), in order.
    pub fn retain(&mut self, keep: &[bool]) {
        let cap = self.cap as usize;
        let mut w = 0;
        for (r, &k) in keep.iter().enumerate() {
            if k {
                if w != r {
                    self.layers.copy_within(r * cap..(r + 1) * cap, w * cap);
                    self.count[w] = self.count[r];
                }
                w += 1;
            }
        }
        self.layers.truncate(w * cap);
        self.count.truncate(w);
    }

    /// Reorder: column `k` becomes the one now at `order[k]` (a
    /// permutation; particles' `permute`).
    pub fn permute(&mut self, order: &[u32]) {
        let cap = self.cap as usize;
        let mut layers = Vec::with_capacity(self.layers.len());
        for &o in order {
            let o = o as usize;
            layers.extend_from_slice(&self.layers[o * cap..(o + 1) * cap]);
        }
        self.count = order.iter().map(|&o| self.count[o as usize]).collect();
        self.layers = layers;
    }

    /// Append an empty column.
    pub fn push_empty(&mut self) {
        self.layers.extend(std::iter::repeat_n(L::default(), self.cap as usize));
        self.count.push(0);
    }
}

impl Columns<FluidLayer> {
    /// Follow a refine or coarsen. On a split, children copy the parent's
    /// column (thickness is per area, so volume is kept). On a merge, layer
    /// by layer: thickness is the area-weighted mean, properties are
    /// weighted by area × thickness, so volume, heat and tracer are kept. A
    /// missing layer counts as zero thickness.
    pub fn remap(&mut self, r: &Remap, space: &Space) {
        let mut out = Columns::new(space.len(), self.cap, self.keep_top);
        let mut n = 0;
        while n < r.origin.len() {
            match r.origin[n] {
                Origin::Same { old } => {
                    out.set_column(n, self.get(old as usize));
                    n += 1;
                }
                Origin::Child { parent, .. } => {
                    for c in n..n + 4 {
                        out.set_column(c, self.get(parent as usize));
                    }
                    n += 4;
                }
                Origin::Merged { first } => {
                    let f = first as usize;
                    let depth = (f..f + 4).map(|i| self.count[i]).max().unwrap_or(0) as usize;
                    let area: f64 = (f..f + 4).map(|i| r.old_area(i)).sum();
                    let mut col = Vec::with_capacity(depth);
                    for k in 0..depth {
                        let (mut vol, mut heat, mut tr) = (0.0f64, 0.0f64, 0.0f64);
                        for i in f..f + 4 {
                            if let Some(l) = self.get(i).get(k) {
                                let v = l.thickness as f64 * r.old_area(i);
                                vol += v;
                                heat += v * l.temperature as f64;
                                tr += v * l.tracer as f64;
                            }
                        }
                        let (t, tr) = if vol > 0.0 { (heat / vol, tr / vol) } else { (0.0, 0.0) };
                        col.push(FluidLayer { thickness: (vol / area) as f32, temperature: t as f32, tracer: tr as f32 });
                    }
                    out.set_column(n, &col);
                    n += 1;
                }
            }
        }
        *self = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SpaceConfig;

    fn rock(material: u16, thickness: f32, age: f32) -> RockLayer {
        RockLayer { material, thickness, age }
    }

    #[test]
    fn push_compacts_cheapest_pair_and_keeps_the_top() {
        let mut c: Columns<RockLayer> = Columns::new(2, 4, 1);
        for (m, t) in [(1, 100.0), (1, 5.0), (2, 1.0), (3, 50.0)] {
            c.push_top(1, rock(m, t, 10.0));
        }
        assert_eq!(c.get(1).len(), 4);
        c.push_top(1, rock(4, 0.5, 1.0));
        // Pairs (excluding the top layer before the push): (1,100)+(1,5)=105,
        // (1,5)+(2,1)=96, (2,1)+(3,50)=816. The middle pair merges.
        let col = c.get(1);
        assert_eq!(col.len(), 4);
        assert_eq!(col[1], rock(1, 6.0, 10.0));
        assert_eq!(col[3], rock(4, 0.5, 1.0));
        assert!((c.depth(1) - 156.5).abs() < 1e-4);
        assert!(c.get(0).is_empty());
    }

    #[test]
    fn erode_split_merge() {
        let mut c: Columns<RockLayer> = Columns::new(1, 8, 0);
        c.set_column(0, &[rock(1, 10.0, 100.0), rock(2, 4.0, 50.0)]);
        let mut got = Vec::new();
        assert_eq!(c.erode(0, 6.0, |l| got.push(l)), 6.0);
        assert_eq!(got, [rock(2, 4.0, 50.0), rock(1, 2.0, 100.0)]);
        assert_eq!(c.get(0), [rock(1, 8.0, 100.0)]);
        c.split(0, 0, 0.25);
        assert_eq!(c.get(0), [rock(1, 2.0, 100.0), rock(1, 6.0, 100.0)]);
        c.merge(0, 0);
        assert_eq!(c.get(0), [rock(1, 8.0, 100.0)]);
        assert_eq!(c.erode(0, 100.0, |_| {}), 8.0);
    }

    #[test]
    fn retain_keeps_order() {
        let mut c: Columns<RockLayer> = Columns::new(4, 2, 0);
        for i in 0..4 {
            c.push_top(i, rock(i as u16, 1.0, 0.0));
        }
        c.retain(&[true, false, true, false]);
        assert_eq!(c.len(), 2);
        assert_eq!(c.get(1)[0].material, 2);
    }

    #[test]
    fn fluid_remap_keeps_volume_heat_and_tracer() {
        let mut space = Space::uniform(2, 1, &SpaceConfig::default());
        let mut cols: Columns<FluidLayer> = Columns::new(space.len(), 4, 0);
        for i in 0..space.len() {
            let n = 1 + i % 4;
            for k in 0..n {
                cols.push_top(i, FluidLayer { thickness: 10.0 + (i + k) as f32, temperature: (i % 7) as f32, tracer: 35.0 - k as f32 });
            }
        }
        let totals = |c: &Columns<FluidLayer>, s: &Space| {
            let (mut v, mut h, mut t) = (0.0f64, 0.0f64, 0.0f64);
            for i in 0..s.len() {
                for l in c.get(i) {
                    let vol = l.thickness as f64 * s.area(i);
                    v += vol;
                    h += vol * l.temperature as f64;
                    t += vol * l.tracer as f64;
                }
            }
            (v, h, t)
        };
        let before = totals(&cols, &space);
        let r = space.refine(|i, _| i % 3 == 0);
        cols.remap(&r, &space);
        let r = space.coarsen(|_, _| true);
        cols.remap(&r, &space);
        let after = totals(&cols, &space);
        for (a, b) in [(before.0, after.0), (before.1, after.1), (before.2, after.2)] {
            assert!(((a - b) / a).abs() < 1e-6, "{a} vs {b}");
        }
    }
}
