//! Crust particles: the store and its bookkeeping (`docs/sim-space.md` §6,
//! port plan §4.2 and gap G8).
//!
//! The solid earth rides on particles: crust type, plate, the patch of
//! crust each stands for (`area`), the user's attribute columns (thickness,
//! age, ...) and the rock column. Each particle stores its position **in
//! its plate's frame** (`rest`), constant while it lives; the store's user
//! holds one rotation per plate and gets world positions with
//! [`Particles::world_positions`]. Rigid motion is then exact: no
//! renormalisation creep over a gigayear.
//!
//! Ids are never reused and new ids are the largest, so appending keeps the
//! arrays sorted by id. Removal marks a particle dead and
//! [`Particles::compact`] drops the dead in order. [`Particles::permute`]
//! reorders the store (say, by where particles are, so neighbours sit
//! together in memory); ids stay with their particles, and iteration order
//! is the storage order, which every operation keeps deterministic. No
//! tectonics here (0c): no ridge insertion, trench removal or gap repair.

use std::marker::PhantomData;

use rayon::prelude::*;
use sim_core::dmath::DetMath;
use sim_core::geom::{Mat3, V3, cross, dot, mat3_apply, mat3_apply_t, normalize};
use sim_core::units::{In, SimUnit};

use crate::columns::{Columns, RockLayer};
use crate::space::Space;

/// Oceanic or continental crust.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CrustType {
    Oceanic,
    Continental,
}

/// Where a particle is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum State {
    /// At the surface: it counts for the crust above it.
    Surface,
    /// Gone under at a trench at base tick `since`; it still rides its plate
    /// until removed.
    Subducting { since: u64 },
    /// Removed; dropped at the next [`Particles::compact`].
    Dead,
}

/// A handle to a per-particle `f64` attribute column in unit `U`.
pub struct Attr<U> {
    idx: u16,
    _u: PhantomData<fn() -> U>,
}

impl<U> Clone for Attr<U> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<U> Copy for Attr<U> {}

impl<U> Attr<U> {
    pub fn index(self) -> usize {
        self.idx as usize
    }
}

/// A particle to insert.
#[derive(Clone, Debug)]
pub struct NewParticle {
    pub plate: u16,
    /// Position in the plate's frame (unit vector; normalised on insert).
    /// From a world position: [`to_rest`].
    pub rest: V3,
    /// Steradians of crust it stands for.
    pub area: f64,
    pub crust: CrustType,
    /// Attribute values by handle index; missing ones take the column's
    /// default.
    pub attrs: Vec<f64>,
    pub column: Vec<RockLayer>,
}

/// The crust particle store, structure of arrays, sorted by id. Saved
/// whole (dead slots too, so indices held by the user stay valid across a
/// save and load).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Particles {
    next_id: u64,
    id: Vec<u64>,
    plate: Vec<u16>,
    rest: Vec<V3>,
    area: Vec<f64>,
    crust: Vec<CrustType>,
    state: Vec<State>,
    attr_names: Vec<String>,
    attr_default: Vec<f64>,
    attrs: Vec<Vec<f64>>,
    columns: Columns<RockLayer>,
}

/// Which particles are in which leaf: CSR, particles of leaf `i` in
/// store order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bins {
    off: Vec<u32>,
    idx: Vec<u32>,
}

impl Bins {
    /// Bins from each particle's leaf (`u32::MAX`: left out), a stable
    /// counting sort: within a leaf, particles in index order.
    pub fn from_leaves(leaves: usize, leaf: &[u32]) -> Bins {
        let mut off = vec![0u32; leaves + 1];
        for &l in leaf {
            if l != u32::MAX {
                off[l as usize + 1] += 1;
            }
        }
        for i in 0..leaves {
            off[i + 1] += off[i];
        }
        let mut fill = off.clone();
        let mut idx = vec![0u32; off[leaves] as usize];
        for (i, &l) in leaf.iter().enumerate() {
            if l != u32::MAX {
                idx[fill[l as usize] as usize] = i as u32;
                fill[l as usize] += 1;
            }
        }
        Bins { off, idx }
    }

    /// Indices (into the particle arrays) of the particles in leaf `i`.
    pub fn of(&self, i: usize) -> &[u32] {
        &self.idx[self.off[i] as usize..self.off[i + 1] as usize]
    }

    /// The particles of leaf `i` and of its edge neighbours (gap G9): leaf
    /// `i`'s first, then each neighbour's in stored neighbour order, each
    /// in store order.
    pub fn near(&self, space: &Space, i: usize) -> Vec<u32> {
        let mut out = self.of(i).to_vec();
        for nb in space.neighbours(i) {
            out.extend_from_slice(self.of(nb.leaf as usize));
        }
        out
    }
}

/// Rotation by `angle` (radians) about unit `axis` (Rodrigues).
pub fn rotation(axis: V3, angle: f64) -> Mat3 {
    let [x, y, z] = normalize(axis);
    let (s, c) = angle.sin_cos_d();
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ]
}

/// Re-orthonormalise a rotation (Gram–Schmidt on its columns in a fixed
/// order: x, then y, then z = x × y), so a rotation accumulated over many
/// small steps stays a rotation. The port plan does this every 64 ticks.
pub fn orthonormalise(r: &Mat3) -> Mat3 {
    let col = |k: usize| [r[0][k], r[1][k], r[2][k]];
    let x = normalize(col(0));
    let y0 = col(1);
    let d = dot(x, y0);
    let y = normalize([y0[0] - d * x[0], y0[1] - d * x[1], y0[2] - d * x[2]]);
    let z = cross(x, y);
    [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]]
}

/// A world position in the frame of a plate with rotation `r`: `rᵀ · p`.
pub fn to_rest(r: &Mat3, world: V3) -> V3 {
    normalize(mat3_apply_t(r, world))
}

impl Particles {
    /// An empty store; rock columns hold `cap` layers, sparing `keep_top`.
    pub fn new(cap: u8, keep_top: u8) -> Self {
        Self::with_keep_top_m(cap, keep_top, 0.0)
    }

    /// An empty store; rock columns hold `cap` layers, sparing the top
    /// `keep_top` layers or `keep_top_m` metres (whichever is more).
    pub fn with_keep_top_m(cap: u8, keep_top: u8, keep_top_m: f32) -> Self {
        Particles {
            next_id: 0,
            id: Vec::new(),
            plate: Vec::new(),
            rest: Vec::new(),
            area: Vec::new(),
            crust: Vec::new(),
            state: Vec::new(),
            attr_names: Vec::new(),
            attr_default: Vec::new(),
            attrs: Vec::new(),
            columns: Columns::new(0, cap, keep_top).with_keep_top_m(keep_top_m),
        }
    }

    /// Declare an attribute column (`thickness_m`, `age_myr`, ...). Existing
    /// particles get `default`. Names are unique.
    pub fn declare<U: SimUnit>(&mut self, name: &str, default: f64) -> Attr<U> {
        assert!(!self.attr_names.iter().any(|n| n == name), "attribute {name} declared twice");
        assert!(self.attrs.len() < u16::MAX as usize, "too many attributes");
        self.attr_names.push(name.to_string());
        self.attr_default.push(default);
        self.attrs.push(vec![default; self.id.len()]);
        Attr { idx: (self.attrs.len() - 1) as u16, _u: PhantomData }
    }

    /// The handle of a declared attribute, by name (after a load, where
    /// handles aren't saved). The unit is the caller's claim.
    pub fn attr_handle<U>(&self, name: &str) -> Option<Attr<U>> {
        self.attr_names.iter().position(|n| n == name).map(|k| Attr { idx: k as u16, _u: PhantomData })
    }

    /// Drop the attributes declared after the first `n`, as a save from
    /// before they existed has them.
    pub fn truncate_attrs(&mut self, n: usize) {
        self.attr_names.truncate(n);
        self.attr_default.truncate(n);
        self.attrs.truncate(n);
    }

    /// The attribute names, in handle order.
    pub fn attr_names(&self) -> &[String] {
        &self.attr_names
    }

    /// Slots, dead ones included until [`compact`](Self::compact).
    pub fn len(&self) -> usize {
        self.id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.id.is_empty()
    }

    pub fn alive_count(&self) -> usize {
        self.state.iter().filter(|&&s| s != State::Dead).count()
    }

    /// Append a particle; its id is the next, so order by id holds.
    pub fn insert(&mut self, p: NewParticle) -> u64 {
        assert!(p.attrs.len() <= self.attrs.len(), "more attribute values than attributes");
        let id = self.next_id;
        self.next_id += 1;
        self.id.push(id);
        self.plate.push(p.plate);
        self.rest.push(normalize(p.rest));
        self.area.push(p.area);
        self.crust.push(p.crust);
        self.state.push(State::Surface);
        for (k, col) in self.attrs.iter_mut().enumerate() {
            col.push(p.attrs.get(k).copied().unwrap_or(self.attr_default[k]));
        }
        self.columns.push_empty();
        let k = self.columns.len() - 1;
        for l in p.column {
            self.columns.push_top(k, l);
        }
        id
    }

    /// The slot of particle `id`, if it exists and isn't dead (a binary
    /// search while the store is in id order, else a scan).
    pub fn index(&self, id: u64) -> Option<usize> {
        let found = if self.id.is_sorted() { self.id.binary_search(&id).ok() } else { self.id.iter().position(|&x| x == id) };
        found.filter(|&i| self.state[i] != State::Dead)
    }

    /// Mark a particle dead. Returns whether it was alive.
    pub fn remove(&mut self, id: u64) -> bool {
        match self.index(id) {
            Some(i) => {
                self.state[i] = State::Dead;
                true
            }
            None => false,
        }
    }

    /// Drop the dead, keeping order.
    pub fn compact(&mut self) {
        let keep: Vec<bool> = self.state.iter().map(|&s| s != State::Dead).collect();
        fn keep_in<T>(v: &mut Vec<T>, keep: &[bool]) {
            let mut k = keep.iter();
            v.retain(|_| *k.next().expect("parallel"));
        }
        keep_in(&mut self.id, &keep);
        keep_in(&mut self.plate, &keep);
        keep_in(&mut self.rest, &keep);
        keep_in(&mut self.area, &keep);
        keep_in(&mut self.crust, &keep);
        keep_in(&mut self.state, &keep);
        for col in &mut self.attrs {
            keep_in(col, &keep);
        }
        self.columns.retain(&keep);
    }

    /// Reorder the store: slot `k` takes the particle now in slot
    /// `order[k]` (`order` is a permutation of the slots).
    pub fn permute(&mut self, order: &[u32]) {
        assert_eq!(order.len(), self.len());
        fn take<T: Copy>(v: &mut Vec<T>, order: &[u32]) {
            *v = order.iter().map(|&o| v[o as usize]).collect();
        }
        take(&mut self.id, order);
        take(&mut self.plate, order);
        take(&mut self.rest, order);
        take(&mut self.area, order);
        take(&mut self.crust, order);
        take(&mut self.state, order);
        for col in &mut self.attrs {
            take(col, order);
        }
        self.columns.permute(order);
    }

    pub fn ids(&self) -> &[u64] {
        &self.id
    }

    pub fn plates(&self) -> &[u16] {
        &self.plate
    }

    pub fn set_plate(&mut self, i: usize, plate: u16) {
        self.plate[i] = plate;
    }

    /// Positions in each particle's plate frame.
    pub fn rest(&self) -> &[V3] {
        &self.rest
    }

    /// Move a particle to another frame position (a plate split that keeps
    /// it on a new plate with another rotation).
    pub fn set_rest(&mut self, i: usize, rest: V3) {
        self.rest[i] = normalize(rest);
    }

    pub fn areas(&self) -> &[f64] {
        &self.area
    }

    pub fn areas_mut(&mut self) -> &mut [f64] {
        &mut self.area
    }

    pub fn crust(&self, i: usize) -> CrustType {
        self.crust[i]
    }

    pub fn set_crust(&mut self, i: usize, c: CrustType) {
        self.crust[i] = c;
    }

    pub fn state(&self, i: usize) -> State {
        self.state[i]
    }

    pub fn states(&self) -> &[State] {
        &self.state
    }

    /// Set a particle's state (`Dead` is [`remove`](Self::remove)).
    pub fn set_state(&mut self, i: usize, s: State) {
        self.state[i] = s;
    }

    pub fn is_alive(&self, i: usize) -> bool {
        self.state[i] != State::Dead
    }

    pub fn get<U>(&self, a: Attr<U>, i: usize) -> In<U> {
        In::new(self.attrs[a.index()][i])
    }

    pub fn set<U>(&mut self, a: Attr<U>, i: usize, v: In<U>) {
        self.attrs[a.index()][i] = v.get();
    }

    /// An attribute column, parallel to the particles.
    pub fn attr<U>(&self, a: Attr<U>) -> &[f64] {
        &self.attrs[a.index()]
    }

    pub fn attr_mut<U>(&mut self, a: Attr<U>) -> &mut [f64] {
        &mut self.attrs[a.index()]
    }

    /// Several distinct attribute columns at once, mutable (panics if two
    /// handles are the same column).
    pub fn attrs_mut<const N: usize>(&mut self, handles: [usize; N]) -> [&mut [f64]; N] {
        self.attrs.get_disjoint_mut(handles).expect("distinct attribute columns").map(|c| &mut c[..])
    }

    pub fn columns(&self) -> &Columns<RockLayer> {
        &self.columns
    }

    pub fn columns_mut(&mut self) -> &mut Columns<RockLayer> {
        &mut self.columns
    }

    /// Mutable borrow of the rock columns and several distinct attribute
    /// columns at once.
    pub fn columns_and_attrs_mut<const N: usize>(&mut self, handles: [usize; N]) -> (&mut Columns<RockLayer>, [&mut [f64]; N]) {
        let attrs = self.attrs.get_disjoint_mut(handles).expect("distinct attribute columns").map(|c| &mut c[..]);
        (&mut self.columns, attrs)
    }

    /// Mutable borrow of rock columns and one attribute column simultaneously.
    pub fn columns_and_attr_mut<U>(&mut self, a: Attr<U>) -> (&mut Columns<RockLayer>, &mut [f64]) {
        (&mut self.columns, &mut self.attrs[a.index()])
    }

    /// World positions: `rotations[plate] · rest` for every slot (dead ones
    /// too, so indices line up), a parallel map collected in order.
    pub fn world_positions(&self, rotations: &[Mat3]) -> Vec<V3> {
        self.rest.par_iter().zip(self.plate.par_iter()).map(|(&r, &p)| mat3_apply(&rotations[p as usize], r)).collect()
    }

    /// Which particles are in which leaf, for the particles `include`
    /// accepts (dead ones never): `locate` per particle at its world
    /// position `pos[i]` (a parallel map collected in order), then a stable
    /// counting sort by leaf. Within a leaf, particles are in store order.
    pub fn bin(&self, space: &Space, pos: &[V3], include: impl Fn(State) -> bool + Sync) -> Bins {
        assert_eq!(pos.len(), self.len());
        let leaf: Vec<u32> = (0..self.len())
            .into_par_iter()
            .map(|i| {
                let s = self.state[i];
                if s != State::Dead && include(s) { space.locate(pos[i]) as u32 } else { u32::MAX }
            })
            .collect();
        Bins::from_leaves(space.len(), &leaf)
    }

    /// A stable hash of ids, plates, frame positions, areas, crust, states
    /// and attribute bits, in storage order (FNV-1a). Rock columns are not
    /// included (their layers are `f32` and hashed by their owner if needed).
    pub fn hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |x: u64| {
            for b in x.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        for i in 0..self.len() {
            eat(self.id[i]);
            eat(self.plate[i] as u64);
            self.rest[i].iter().for_each(|c| eat(c.to_bits()));
            eat(self.area[i].to_bits());
            eat(self.crust[i] as u64);
            eat(match self.state[i] {
                State::Surface => 0,
                State::Subducting { since } => 1 + (since << 2),
                State::Dead => 2,
            });
            for col in &self.attrs {
                eat(col[i].to_bits());
            }
        }
        h
    }
}

/// An axis perpendicular to `p` (for tests and seeding plate poles).
pub fn perpendicular(p: V3) -> V3 {
    let a = if p[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    normalize(cross(p, a))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SpaceConfig;
    use sim_core::geom::{MAT3_IDENTITY, length, mat3_mul};
    use sim_core::rng::Rng;
    use sim_core::units::{M, Myr};

    fn store(n: usize) -> (Particles, Attr<M>, Attr<Myr>) {
        let mut rng = Rng::new(5);
        let mut p = Particles::new(24, 4);
        let th = p.declare::<M>("thickness_m", 7000.0);
        let age = p.declare::<Myr>("age_myr", 0.0);
        for k in 0..n {
            p.insert(NewParticle {
                plate: (k % 3) as u16,
                rest: rng.unit_vector(),
                area: 1e-4,
                crust: CrustType::Oceanic,
                attrs: vec![],
                column: vec![RockLayer { material: 1, beds: 0, thickness: 7000.0, age: 0.0 }],
            });
        }
        (p, th, age)
    }

    #[test]
    fn insert_remove_compact_keep_id_order_and_attributes() {
        let (mut p, th, age) = store(10);
        for i in 0..10 {
            p.set(age, i, In::new(i as f64));
        }
        assert!(p.remove(3) && p.remove(7) && !p.remove(3));
        p.compact();
        assert_eq!(p.ids(), [0, 1, 2, 4, 5, 6, 8, 9]);
        assert_eq!(p.attr(age), [0.0, 1.0, 2.0, 4.0, 5.0, 6.0, 8.0, 9.0]);
        assert_eq!(p.columns().len(), 8);
        assert!(p.attr(th).iter().all(|&t| t == 7000.0));
        let id = p.insert(NewParticle {
            plate: 0,
            rest: [0.0, 0.0, 2.0],
            area: 2e-4,
            crust: CrustType::Continental,
            attrs: vec![35000.0],
            column: vec![],
        });
        assert_eq!(id, 10);
        let i = p.index(10).unwrap();
        assert_eq!(i, 8);
        assert_eq!(p.get(th, i).get(), 35000.0);
        assert_eq!(p.get(age, i).get(), 0.0);
        assert_eq!(p.rest()[i], [0.0, 0.0, 1.0]);
        // Handles by name, and a save round trip keeps everything.
        assert_eq!(p.attr_handle::<Myr>("age_myr").map(|a| a.index()), Some(age.index()));
        assert!(p.attr_handle::<M>("missing").is_none());
        let back: Particles = postcard::from_bytes(&postcard::to_stdvec(&p).unwrap()).unwrap();
        assert_eq!(back.hash(), p.hash());
        // A late attribute fills with its default.
        let dyn_m = p.declare::<M>("dynamic_m", -1.0);
        assert!(p.attr(dyn_m).iter().all(|&v| v == -1.0));
        assert_eq!(p.attr_names(), ["thickness_m", "age_myr", "dynamic_m"]);
    }

    #[test]
    fn permute_moves_particles_whole() {
        let (mut p, th, _) = store(6);
        for i in 0..6 {
            p.set(th, i, In::new(i as f64));
        }
        p.permute(&[5, 0, 4, 1, 3, 2]);
        assert_eq!(p.ids(), [5, 0, 4, 1, 3, 2]);
        assert_eq!(p.attr(th), [5.0, 0.0, 4.0, 1.0, 3.0, 2.0]);
        assert_eq!(p.plates(), [2, 0, 1, 1, 0, 2]);
        assert_eq!(p.index(4), Some(2));
        assert!(p.remove(4) && p.index(4).is_none());
        let id = p.insert(NewParticle { plate: 0, rest: [0.0, 0.0, 1.0], area: 1e-4, crust: CrustType::Oceanic, attrs: vec![], column: vec![] });
        assert_eq!((id, p.index(6)), (6, Some(6)));
    }

    #[test]
    fn plate_frames_make_rigid_motion_exact() {
        let (p, _, _) = store(200);
        let start = p.world_positions(&[MAT3_IDENTITY; 3]);
        assert_eq!(start, p.rest());
        // Accumulate one full turn of plate 1 in 100k steps, re-orthonormalising
        // every 64 steps as the port plan does; plates 0 and 2 stay put.
        let pole = normalize([0.3, -0.2, 0.9]);
        let steps = 100_000;
        let dr = rotation(pole, std::f64::consts::TAU / steps as f64);
        let mut r = MAT3_IDENTITY;
        for k in 1..=steps {
            r = mat3_mul(&dr, &r);
            if k % 64 == 0 {
                r = orthonormalise(&r);
            }
        }
        let rots = [MAT3_IDENTITY, r, MAT3_IDENTITY];
        let end = p.world_positions(&rots);
        for i in 0..p.len() {
            assert!((length(end[i]) - 1.0).abs() < 1e-12);
            if p.plates()[i] == 1 {
                assert!(length([end[i][0] - start[i][0], end[i][1] - start[i][1], end[i][2] - start[i][2]]) < 1e-9);
            } else {
                assert_eq!(end[i], start[i]);
            }
        }
        // to_rest inverts the rotation.
        let q = rotation([1.0, 2.0, 0.5], 0.7);
        let w = [0.6, 0.0, 0.8];
        let back = mat3_apply(&q, to_rest(&q, w));
        assert!(length([back[0] - w[0], back[1] - w[1], back[2] - w[2]]) < 1e-15);
        // A quarter turn about z moves x to y.
        let qz = mat3_apply(&rotation([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2), [1.0, 0.0, 0.0]);
        assert!(dot(qz, [0.0, 1.0, 0.0]) > 1.0 - 1e-15);
        // Orthonormalising a rotation leaves it (nearly) as it is.
        let o = orthonormalise(&q);
        for a in 0..3 {
            for b in 0..3 {
                assert!((o[a][b] - q[a][b]).abs() < 1e-15);
            }
        }
    }

    #[test]
    fn binning_is_deterministic_complete_and_filtered() {
        let space = Space::uniform(3, 1, &SpaceConfig::default());
        let (mut p, _, _) = store(5000);
        p.remove(17);
        let i40 = p.index(40).unwrap();
        p.set_state(i40, State::Subducting { since: 12 });
        let pos = p.world_positions(&[MAT3_IDENTITY; 3]);
        let all = p.bin(&space, &pos, |_| true);
        assert_eq!(all, p.bin(&space, &pos, |_| true));
        let surface = p.bin(&space, &pos, |s| s == State::Surface);
        let (mut seen, mut seen_surface) = (0, 0);
        for i in 0..space.len() {
            let ids: Vec<u64> = all.of(i).iter().map(|&k| p.ids()[k as usize]).collect();
            assert!(ids.windows(2).all(|w| w[0] < w[1]));
            for &k in all.of(i) {
                assert_eq!(space.locate(pos[k as usize]), i);
            }
            seen += ids.len();
            seen_surface += surface.of(i).len();
            // near = own plus the edge neighbours' particles.
            let near = all.near(&space, i);
            let want: usize = all.of(i).len() + space.neighbours(i).iter().map(|n| all.of(n.leaf as usize).len()).sum::<usize>();
            assert_eq!(near.len(), want);
        }
        assert_eq!(seen, 4999);
        assert_eq!(seen_surface, 4998);
        // The hash sees states and attributes.
        let h = p.hash();
        p.set_state(i40, State::Surface);
        assert_ne!(h, p.hash());
    }
}
