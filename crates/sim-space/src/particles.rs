//! Crust particles: the store and its bookkeeping (`docs/sim-space.md` §6).
//!
//! The solid earth rides on particles: thickness, age, crust type, plate
//! and the rock column. Ids are never reused and new ids are the largest,
//! so appending keeps the arrays sorted by id. Removal marks a particle
//! dead and [`Particles::compact`] drops the dead in order: iteration order
//! is always id order. No tectonics here (0c): no ridge insertion, trench
//! removal or gap repair.

use rayon::prelude::*;
use sim_core::dmath::DetMath;
use sim_core::mesh::{Mat3, V3, cross, mat3_apply, normalize};
use sim_core::units::{In, M, Myr};

use crate::columns::{Columns, RockLayer};
use crate::space::Space;

/// Oceanic or continental crust.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CrustType {
    Oceanic,
    Continental,
}

/// A particle to insert.
#[derive(Clone, Debug)]
pub struct NewParticle {
    pub plate: u16,
    pub pos: V3,
    pub thickness: In<M>,
    pub age: In<Myr>,
    pub crust: CrustType,
    pub column: Vec<RockLayer>,
}

/// The crust particle store, structure of arrays, sorted by id.
#[derive(Clone, Debug)]
pub struct Particles {
    next_id: u64,
    id: Vec<u64>,
    plate: Vec<u16>,
    pos: Vec<V3>,
    thickness: Vec<In<M>>,
    age: Vec<In<Myr>>,
    crust: Vec<CrustType>,
    alive: Vec<bool>,
    columns: Columns<RockLayer>,
}

/// Which particles are in which leaf: CSR, particles of leaf `i` in
/// ascending id order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bins {
    off: Vec<u32>,
    idx: Vec<u32>,
}

impl Bins {
    /// Indices (into the particle arrays) of the particles in leaf `i`.
    pub fn of(&self, i: usize) -> &[u32] {
        &self.idx[self.off[i] as usize..self.off[i + 1] as usize]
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

impl Particles {
    /// An empty store; rock columns hold `cap` layers, sparing `keep_top`.
    pub fn new(cap: u8, keep_top: u8) -> Self {
        Particles {
            next_id: 0,
            id: Vec::new(),
            plate: Vec::new(),
            pos: Vec::new(),
            thickness: Vec::new(),
            age: Vec::new(),
            crust: Vec::new(),
            alive: Vec::new(),
            columns: Columns::new(0, cap, keep_top),
        }
    }

    /// Slots, dead ones included until [`compact`](Self::compact).
    pub fn len(&self) -> usize {
        self.id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.id.is_empty()
    }

    pub fn alive_count(&self) -> usize {
        self.alive.iter().filter(|&&a| a).count()
    }

    /// Append a particle; its id is the next, so order by id holds.
    pub fn insert(&mut self, p: NewParticle) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.id.push(id);
        self.plate.push(p.plate);
        self.pos.push(normalize(p.pos));
        self.thickness.push(p.thickness);
        self.age.push(p.age);
        self.crust.push(p.crust);
        self.alive.push(true);
        self.columns.push_empty();
        let k = self.columns.len() - 1;
        for l in p.column {
            self.columns.push_top(k, l);
        }
        id
    }

    /// The slot of particle `id`, if it exists and lives.
    pub fn index(&self, id: u64) -> Option<usize> {
        self.id.binary_search(&id).ok().filter(|&i| self.alive[i])
    }

    /// Mark a particle dead. Returns whether it was alive.
    pub fn remove(&mut self, id: u64) -> bool {
        match self.index(id) {
            Some(i) => {
                self.alive[i] = false;
                true
            }
            None => false,
        }
    }

    /// Drop the dead, keeping order (once per plate step).
    pub fn compact(&mut self) {
        let keep = self.alive.clone();
        let mut k = keep.iter();
        self.id.retain(|_| *k.next().expect("parallel"));
        macro_rules! keep {
            ($($v:ident),*) => {$(
                let mut k = keep.iter();
                self.$v.retain(|_| *k.next().expect("parallel"));
            )*};
        }
        keep!(plate, pos, thickness, age, crust, alive);
        self.columns.retain(&keep);
    }

    pub fn ids(&self) -> &[u64] {
        &self.id
    }

    pub fn plates(&self) -> &[u16] {
        &self.plate
    }

    pub fn positions(&self) -> &[V3] {
        &self.pos
    }

    pub fn thickness(&self, i: usize) -> In<M> {
        self.thickness[i]
    }

    pub fn age(&self, i: usize) -> In<Myr> {
        self.age[i]
    }

    pub fn crust(&self, i: usize) -> CrustType {
        self.crust[i]
    }

    pub fn is_alive(&self, i: usize) -> bool {
        self.alive[i]
    }

    pub fn columns(&self) -> &Columns<RockLayer> {
        &self.columns
    }

    pub fn columns_mut(&mut self) -> &mut Columns<RockLayer> {
        &mut self.columns
    }

    /// Rotate every particle of `plate` by `r`, renormalising so rounding
    /// can't drift them off the sphere.
    pub fn rotate_plate(&mut self, plate: u16, r: &Mat3) {
        let plates = &self.plate;
        self.pos.par_iter_mut().zip(plates.par_iter()).for_each(|(p, &pl)| {
            if pl == plate {
                *p = normalize(mat3_apply(r, *p));
            }
        });
    }

    /// Rotate `plate` about its Euler pole `pole` by `angle` radians.
    pub fn rotate_about(&mut self, plate: u16, pole: V3, angle: f64) {
        self.rotate_plate(plate, &rotation(pole, angle));
    }

    /// Which live particles are in which leaf: `locate` per particle (a
    /// parallel map collected in order), then a stable counting sort by
    /// leaf. Within a leaf, particles are in id order.
    pub fn bin(&self, space: &Space) -> Bins {
        let leaf: Vec<u32> = (0..self.len())
            .into_par_iter()
            .map(|i| if self.alive[i] { space.locate(self.pos[i]) as u32 } else { u32::MAX })
            .collect();
        let mut off = vec![0u32; space.len() + 1];
        for &l in &leaf {
            if l != u32::MAX {
                off[l as usize + 1] += 1;
            }
        }
        for i in 0..space.len() {
            off[i + 1] += off[i];
        }
        let mut fill = off.clone();
        let mut idx = vec![0u32; off[space.len()] as usize];
        for (i, &l) in leaf.iter().enumerate() {
            if l != u32::MAX {
                idx[fill[l as usize] as usize] = i as u32;
                fill[l as usize] += 1;
            }
        }
        Bins { off, idx }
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
    use sim_core::mesh::{dot, length};
    use sim_core::rng::Rng;

    fn store(n: usize) -> Particles {
        let mut rng = Rng::new(5);
        let mut p = Particles::new(24, 4);
        for k in 0..n {
            p.insert(NewParticle {
                plate: (k % 3) as u16,
                pos: rng.unit_vector(),
                thickness: In::new(7000.0),
                age: In::new(0.0),
                crust: CrustType::Oceanic,
                column: vec![RockLayer { material: 1, thickness: 7000.0, age: 0.0 }],
            });
        }
        p
    }

    #[test]
    fn insert_remove_compact_keep_id_order() {
        let mut p = store(10);
        assert!(p.remove(3) && p.remove(7) && !p.remove(3));
        p.compact();
        assert_eq!(p.ids(), [0, 1, 2, 4, 5, 6, 8, 9]);
        assert_eq!(p.columns().len(), 8);
        let id = p.insert(NewParticle { plate: 0, pos: [0.0, 0.0, 1.0], thickness: In::new(1.0), age: In::new(0.0), crust: CrustType::Continental, column: vec![] });
        assert_eq!(id, 10);
        assert_eq!(p.index(10), Some(8));
    }

    #[test]
    fn long_rotation_stays_on_the_sphere_and_is_exactish() {
        let mut p = store(200);
        let before = p.positions().to_vec();
        let pole = [0.3, -0.2, 0.9];
        // 100k small steps: one full turn.
        let steps = 100_000;
        let r = rotation(pole, std::f64::consts::TAU / steps as f64);
        for _ in 0..steps {
            p.rotate_plate(1, &r);
        }
        for (i, (a, b)) in before.iter().zip(p.positions()).enumerate() {
            assert!((length(*b) - 1.0).abs() < 1e-15);
            if p.plates()[i] == 1 {
                assert!(length([a[0] - b[0], a[1] - b[1], a[2] - b[2]]) < 1e-9, "drift after one turn");
            } else {
                assert_eq!(a, b);
            }
        }
        // A quarter turn about z moves x to y.
        let q = mat3_apply(&rotation([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2), [1.0, 0.0, 0.0]);
        assert!(dot(q, [0.0, 1.0, 0.0]) > 1.0 - 1e-15);
    }

    #[test]
    fn binning_is_deterministic_and_complete() {
        let space = Space::uniform(3, 1, &SpaceConfig::default());
        let mut p = store(5000);
        p.remove(17);
        let b = p.bin(&space);
        assert_eq!(b, p.bin(&space));
        let mut seen = 0;
        for i in 0..space.len() {
            let ids: Vec<u64> = b.of(i).iter().map(|&k| p.ids()[k as usize]).collect();
            assert!(ids.windows(2).all(|w| w[0] < w[1]));
            for &k in b.of(i) {
                assert_eq!(space.locate(p.positions()[k as usize]), i);
            }
            seen += ids.len();
        }
        assert_eq!(seen, 4999);
    }
}
