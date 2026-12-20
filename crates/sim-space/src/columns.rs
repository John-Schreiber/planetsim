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
#[serde(from = "RockWire", into = "RockWire")]
pub struct RockLayer {
    pub material: u16,
    /// How the layer was laid down, four nibbles that set its thin beds when
    /// drawn (see [`Beds`]); 0 = unknown. Fills the padding after `material`.
    pub beds: u16,
    /// m
    pub thickness: f32,
    /// Myr at deposition.
    pub age: f32,
}

/// A rock layer as saved: `material` and `beds` in one integer. Postcard
/// writes u16 and u32 as the same varint, so saves from before `beds`
/// existed read with `beds` = 0 (unknown) and the format needn't change.
#[derive(serde::Serialize, serde::Deserialize)]
struct RockWire {
    material: u32,
    thickness: f32,
    age: f32,
}

impl From<RockWire> for RockLayer {
    fn from(w: RockWire) -> Self {
        RockLayer { material: w.material as u16, beds: (w.material >> 16) as u16, thickness: w.thickness, age: w.age }
    }
}

impl From<RockLayer> for RockWire {
    fn from(l: RockLayer) -> Self {
        RockWire { material: l.material as u32 | (l.beds as u32) << 16, thickness: l.thickness, age: l.age }
    }
}

/// How a layer was laid down, each 0–1, packed as four 4-bit codes in
/// [`RockLayer::beds`]. Code 0 in all four means unknown (old saves); a known
/// value is coded 1–15, so drawing should treat unknown as plain rock: no
/// thin beds, the material's own colour.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beds {
    /// How strongly climate and sea level swung within the layer (cycles
    /// shorter than a step: orbital rhythms, floods, lake levels).
    pub rhythm: f32,
    /// Iron oxidation, on the scale of sim-detail `Composition::ox`:
    /// 0 reduced (grey-green) … 1 oxidised (red).
    pub ox: f32,
    /// Volcanic ash falls within the layer.
    pub ash: f32,
    /// How often deposition stopped (breaks, old soils).
    pub pause: f32,
}

impl Beds {
    fn code(v: f32) -> u16 {
        1 + (v.clamp(0.0, 1.0) * 14.0).round() as u16
    }
    fn value(c: u16) -> f32 {
        (c.max(1) - 1) as f32 / 14.0
    }
    pub fn pack(self) -> u16 {
        [self.rhythm, self.ox, self.ash, self.pause].iter().enumerate().fold(0, |a, (i, &v)| a | Self::code(v) << (4 * i))
    }
    /// None when unknown (0).
    pub fn unpack(b: u16) -> Option<Beds> {
        if b == 0 {
            return None;
        }
        let v = |i: u16| Self::value((b >> (4 * i)) & 15);
        Some(Beds { rhythm: v(0), ox: v(1), ash: v(2), pause: v(3) })
    }
    /// Thickness-weighted mean of two layers' codes; unknown takes the other.
    pub fn mix(a: u16, ta: f32, b: u16, tb: f32) -> u16 {
        if a == 0 || tb <= 0.0 {
            return if b == 0 || ta > 0.0 && a != 0 { a } else { b };
        }
        if b == 0 || ta <= 0.0 {
            return a;
        }
        let t = ta + tb;
        (0..4).fold(0, |o, i| {
            let (ca, cb) = (((a >> (4 * i)) & 15) as f32, ((b >> (4 * i)) & 15) as f32);
            o | (((ca * ta + cb * tb) / t).round().clamp(1.0, 15.0) as u16) << (4 * i)
        })
    }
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
        let beds = Beds::mix(self.beds, self.thickness, above.beds, above.thickness);
        RockLayer { material, beds, thickness: t, age }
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
    #[serde(default)]
    keep_top_m: f32,
    layers: Vec<L>,
    count: Vec<u8>,
}

impl<L: Layer> Columns<L> {
    /// `n` empty columns of `cap` layers, compaction sparing the top
    /// `keep_top` (from `shells.toml`).
    pub fn new(n: usize, cap: u8, keep_top: u8) -> Self {
        assert!(cap >= 1 && keep_top < cap);
        Columns { cap, keep_top, keep_top_m: 0.0, layers: vec![L::default(); n * cap as usize], count: vec![0; n] }
    }

    /// Also spare enough top layers to cover at least `keep_top_m` metres
    /// (whichever is more than `keep_top`; `shells.toml`).
    pub fn with_keep_top_m(mut self, keep_top_m: f32) -> Self {
        assert!(keep_top_m.is_finite() && keep_top_m >= 0.0);
        self.keep_top_m = keep_top_m;
        self
    }

    pub fn keep_top(&self) -> u8 {
        self.keep_top
    }

    pub fn keep_top_m(&self) -> f32 {
        self.keep_top_m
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

    /// A mutable view of every column (the one place the layer logic lives).
    fn view(&mut self) -> ColumnsMut<'_, L> {
        ColumnsMut { cap: self.cap, keep_top: self.keep_top, keep_top_m: self.keep_top_m, layers: &mut self.layers, count: &mut self.count, base: 0 }
    }

    /// Views of consecutive runs of `chunk` columns (the last may be
    /// shorter), disjoint, so threads can each work on their own columns.
    /// A view takes column indices as in the whole set.
    pub fn chunks_mut(&mut self, chunk: usize) -> impl Iterator<Item = ColumnsMut<'_, L>> {
        let (cap, keep_top, keep_top_m) = (self.cap, self.keep_top, self.keep_top_m);
        let layers = self.layers.chunks_mut(chunk * cap as usize);
        let count = self.count.chunks_mut(chunk);
        layers.zip(count).enumerate().map(move |(c, (layers, count))| ColumnsMut { cap, keep_top, keep_top_m, layers, count, base: c * chunk })
    }

    /// Total thickness of column `i`.
    pub fn depth(&self, i: usize) -> f32 {
        self.get(i).iter().map(|l| l.thickness()).sum()
    }

    /// Add a layer on top, compacting first when full.
    pub fn push_top(&mut self, i: usize, l: L) {
        self.view().push_top(i, l);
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
    pub fn erode(&mut self, i: usize, depth: f32, removed: impl FnMut(L)) -> f32 {
        self.view().erode(i, depth, removed)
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
        self.view().merge(i, layer);
    }

    /// Merge lowest-cost pairs until column `i` has at most `keep` layers,
    /// never merging into the top `keep_top` layers or top `keep_top_m` m
    /// (whichever is more, falling back to `keep_top` if the top `keep_top_m`
    /// covers the whole column so compaction can still free a slot). Ties go
    /// to the lowest index.
    pub fn compact(&mut self, i: usize, keep: usize) {
        self.view().compact(i, keep);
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

/// A mutable view of a run of columns of a [`Columns`] (from
/// [`Columns::chunks_mut`], or all of them). Indices are those of the whole
/// set. Holds the layer logic for both.
pub struct ColumnsMut<'a, L: Layer> {
    cap: u8,
    keep_top: u8,
    keep_top_m: f32,
    layers: &'a mut [L],
    count: &'a mut [u8],
    /// Index of the first column in the view.
    base: usize,
}

impl<L: Layer> ColumnsMut<'_, L> {
    /// Column `i`, bottom first.
    pub fn get(&self, i: usize) -> &[L] {
        let j = i - self.base;
        let s = j * self.cap as usize;
        &self.layers[s..s + self.count[j] as usize]
    }

    fn get_mut(&mut self, i: usize) -> &mut [L] {
        let j = i - self.base;
        let s = j * self.cap as usize;
        &mut self.layers[s..s + self.count[j] as usize]
    }

    /// Replace column `i` (at most `cap` layers).
    pub fn set_column(&mut self, i: usize, layers: &[L]) {
        assert!(layers.len() <= self.cap as usize);
        let j = i - self.base;
        let s = j * self.cap as usize;
        self.layers[s..s + layers.len()].copy_from_slice(layers);
        self.count[j] = layers.len() as u8;
    }

    /// Add a layer on top, compacting first when full.
    pub fn push_top(&mut self, i: usize, l: L) {
        let j = i - self.base;
        if self.count[j] == self.cap {
            self.compact(i, self.cap as usize - 1);
        }
        let s = j * self.cap as usize + self.count[j] as usize;
        self.layers[s] = l;
        self.count[j] += 1;
    }

    /// Strip `depth` from the top of column `i`; see [`Columns::erode`].
    pub fn erode(&mut self, i: usize, depth: f32, mut removed: impl FnMut(L)) -> f32 {
        let j = i - self.base;
        let mut left = depth;
        while left > 0.0 && self.count[j] > 0 {
            let top = j * self.cap as usize + self.count[j] as usize - 1;
            let l = self.layers[top];
            if l.thickness() <= left {
                left -= l.thickness();
                removed(l);
                self.count[j] -= 1;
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

    /// Merge layer `layer` of column `i` with the one above it.
    pub fn merge(&mut self, i: usize, layer: usize) {
        let j = i - self.base;
        let c = self.count[j] as usize;
        assert!(layer + 1 < c);
        let col = self.get_mut(i);
        col[layer] = col[layer].merge(col[layer + 1]);
        col.copy_within(layer + 2..c, layer + 1);
        self.count[j] -= 1;
    }

    /// See [`Columns::compact`].
    pub fn compact(&mut self, i: usize, keep: usize) {
        let j = i - self.base;
        while self.count[j] as usize > keep {
            let c = self.count[j] as usize;
            let mut protected = self.keep_top as usize;
            if self.keep_top_m > 0.0 {
                let col = self.get(i);
                let mut acc = 0.0f32;
                let mut by_depth = 0usize;
                for l in col.iter().rev() {
                    by_depth += 1;
                    acc += l.thickness();
                    if acc >= self.keep_top_m {
                        break;
                    }
                }
                let max_protect = c.saturating_sub(2).max(self.keep_top as usize);
                protected = protected.max(by_depth).min(max_protect);
            }
            let last_pair = c.saturating_sub(protected + 1);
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
}

/// What column code that works on one column at a time needs, so it runs on
/// all the columns ([`Columns`]) or on a run of them ([`ColumnsMut`]).
pub trait ColumnAccess<L: Layer> {
    fn column(&self, i: usize) -> &[L];
    fn push_layer(&mut self, i: usize, l: L);
    fn erode_column(&mut self, i: usize, depth: f32, removed: impl FnMut(L)) -> f32;
    fn set_layers(&mut self, i: usize, layers: &[L]);
}

impl<L: Layer> ColumnAccess<L> for Columns<L> {
    fn column(&self, i: usize) -> &[L] {
        self.get(i)
    }
    fn push_layer(&mut self, i: usize, l: L) {
        self.push_top(i, l);
    }
    fn erode_column(&mut self, i: usize, depth: f32, removed: impl FnMut(L)) -> f32 {
        self.erode(i, depth, removed)
    }
    fn set_layers(&mut self, i: usize, layers: &[L]) {
        self.set_column(i, layers);
    }
}

impl<L: Layer> ColumnAccess<L> for ColumnsMut<'_, L> {
    fn column(&self, i: usize) -> &[L] {
        self.get(i)
    }
    fn push_layer(&mut self, i: usize, l: L) {
        self.push_top(i, l);
    }
    fn erode_column(&mut self, i: usize, depth: f32, removed: impl FnMut(L)) -> f32 {
        self.erode(i, depth, removed)
    }
    fn set_layers(&mut self, i: usize, layers: &[L]) {
        self.set_column(i, layers);
    }
}

impl Columns<RockLayer> {
    /// Remap every stored layer's `material` handle using `map[old] -> new`
    /// (used when loading a snapshot whose saved material table differs from
    /// the current `materials.toml` ordering).
    pub fn remap_materials(&mut self, map: &[u16]) {
        let cap = self.cap as usize;
        for (i, &c) in self.count.iter().enumerate() {
            let s = i * cap;
            for l in &mut self.layers[s..s + c as usize] {
                l.material = map[l.material as usize];
            }
        }
    }
}

impl Columns<FluidLayer> {
    /// Follow a refine or coarsen. On a split, children copy the parent's
    /// column (thickness is per area, so volume is kept). On a merge, layer
    /// by layer: thickness is the area-weighted mean, properties are
    /// weighted by area × thickness, so volume, heat and tracer are kept. A
    /// missing layer counts as zero thickness.
    pub fn remap(&mut self, r: &Remap, space: &Space) {
        let mut out = Columns::new(space.len(), self.cap, self.keep_top).with_keep_top_m(self.keep_top_m);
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
        RockLayer { material, beds: 0, thickness, age }
    }

    #[test]
    fn a_rock_layer_stays_twelve_bytes() {
        assert_eq!(std::mem::size_of::<RockLayer>(), 12);
    }

    #[test]
    fn beds_join_by_thickness_and_old_saves_read_unknown() {
        let a = Beds { rhythm: 0.0, ox: 1.0, ash: 0.5, pause: 0.25 };
        let b = Beds { rhythm: 1.0, ox: 0.0, ash: 0.5, pause: 0.25 };
        let mut lo = rock(1, 300.0, 10.0);
        lo.beds = a.pack();
        let mut hi = rock(1, 100.0, 5.0);
        hi.beds = b.pack();
        let m = Beds::unpack(lo.merge(hi).beds).unwrap();
        assert!((m.rhythm - 0.25).abs() < 0.04 && (m.ox - 0.75).abs() < 0.04, "{m:?}");
        assert!((m.ash - 0.5).abs() < 0.04 && (m.pause - 0.25).abs() < 0.04, "{m:?}");
        assert_eq!(rock(1, 1.0, 1.0).merge(hi).beds, hi.beds, "unknown takes the other");
        // A layer saved before `beds`: material as u16, thickness, age.
        #[derive(serde::Serialize)]
        struct Old { material: u16, thickness: f32, age: f32 }
        let old = postcard::to_allocvec(&Old { material: 300, thickness: 2.5, age: 7.0 }).unwrap();
        let l: RockLayer = postcard::from_bytes(&old).unwrap();
        assert_eq!(l, RockLayer { material: 300, beds: 0, thickness: 2.5, age: 7.0 });
        let back: RockLayer = postcard::from_bytes(&postcard::to_allocvec(&lo).unwrap()).unwrap();
        assert_eq!(back, lo);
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
    fn compact_spares_keep_top_m_and_falls_back_when_all_thin() {
        // 6 layers: bottom 3 are 200 m each, top 3 are 40 m each (120 m total).
        // With keep_top = 1 and keep_top_m = 100.0, top 3 layers (40+40+40=120 >= 100)
        // must be protected, so compaction merges among the bottom 3.
        let mut c: Columns<RockLayer> = Columns::new(1, 6, 1).with_keep_top_m(100.0);
        for (m, t) in [(1, 200.0), (1, 200.0), (2, 200.0), (3, 40.0), (4, 40.0), (5, 40.0)] {
            c.push_top(0, rock(m, t, 10.0));
        }
        c.push_top(0, rock(6, 10.0, 1.0));
        let col = c.get(0);
        assert_eq!(col.len(), 6);
        assert_eq!(col[0], rock(1, 400.0, 10.0));
        assert_eq!(col[2], rock(3, 40.0, 10.0));
        assert_eq!(col[3], rock(4, 40.0, 10.0));
        assert_eq!(col[4], rock(5, 40.0, 10.0));
        assert_eq!(col[5], rock(6, 10.0, 1.0));

        // All thin (10 m each, total 60 m < 100 m): must still merge bottom pair
        // rather than panicking when pushing onto a full column.
        let mut thin: Columns<RockLayer> = Columns::new(1, 4, 1).with_keep_top_m(100.0);
        for m in 1..=5 {
            thin.push_top(0, rock(m, 10.0, 1.0));
        }
        assert_eq!(thin.get(0).len(), 4);
        assert!((thin.depth(0) - 50.0).abs() < 1e-4);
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
