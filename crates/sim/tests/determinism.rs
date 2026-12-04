//! Determinism guards. Forecasts, replays and save/load all assume that the
//! same seed and inputs give a bit-identical planet, whatever the thread
//! scheduling.

use sim::world::InitialFields;
use sim::{Params, World};

/// FNV-1a over raw bits: stable across Rust versions, unlike `DefaultHasher`.
struct Fnv(u64);
impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x100_0000_01b3);
        }
    }
    fn f(&mut self, v: f64) {
        self.u64(v.to_bits());
    }
    fn fs(&mut self, v: &[f64]) {
        self.u64(v.len() as u64);
        v.iter().for_each(|&x| self.f(x));
    }
}

/// A digest of the state that every subsystem writes into.
fn digest(w: &World) -> u64 {
    let mut h = Fnv::new();
    h.f(w.time_yr);
    h.fs(&w.elevation);
    h.fs(&w.uplift);
    h.fs(&w.surface_load);
    h.fs(&w.erodibility);
    h.fs(&w.soil_fertility);
    h.fs(&w.sea_fertility);
    let t = &w.plates;
    t.plate.iter().for_each(|&k| h.u64(k as u64));
    t.continental.iter().for_each(|&c| h.u64(c as u64));
    h.fs(&t.age_myr);
    h.fs(&t.thickness_m);
    h.fs(&t.dynamic_topo);
    h.u64(t.plates.len() as u64);
    h.u64(t.plumes.len() as u64);
    h.fs(&w.climate.temperature_c);
    h.fs(&w.climate.precip_m_yr);
    h.fs(&w.climate.runoff_m_yr);
    h.fs(&w.flow.discharge);
    let c = &w.params.climate;
    h.f(w.params.sea_level_m);
    h.f(c.co2_ubar.get());
    h.f(c.o2_bar.get());
    h.f(c.ch4_ubar.get());
    h.f(w.geochem.degassed_m3);
    h.f(w.geochem.regassed_m3);
    h.f(w.delivered_water_m3);
    h.f(w.sediment_to_deep_ocean_m3);
    h.u64(w.impacts.len() as u64);
    h.u64(w.life.lineages.len() as u64);
    h.u64(w.life.tree.len() as u64);
    h.f(w.life.totals.biomass);
    h.fs(&w.life.cover);
    h.0
}

const LEVEL: u32 = 4;
const DT: f64 = 1e5;

fn run(seed: u32, steps: usize) -> World {
    let mut w = World::new(LEVEL, seed, Params::default());
    for _ in 0..steps {
        w.step(DT);
    }
    w
}

#[test]
fn same_seed_same_planet() {
    // 3 Myr: three plate steps, several climate updates, life throughout.
    let a = run(7, 30);
    let b = run(7, 30);
    assert_eq!(digest(&a), digest(&b));
    eprintln!("digest(level {LEVEL}, seed 7, 30 steps) = {:016x}", digest(&a));
}

#[test]
fn different_seeds_differ() {
    assert_ne!(digest(&run(7, 0)), digest(&run(8, 0)));
}

#[test]
fn assemble_matches_new() {
    let p = Params::default();
    let a = World::new(LEVEL, 3, p.clone());
    let mesh = sim::mesh::Mesh::icosphere(LEVEL);
    let fields: InitialFields = World::noise_fields(&mesh, 3, &p);
    let b = World::assemble(mesh, fields, 3, p);
    assert_eq!(digest(&a), digest(&b));
}
