//! Life: lineages on ecoregions, a hidden innovation tree, and feedbacks.
//!
//! Fast because it works with lineages, not individuals:
//! - **Ecoregions** are the nodes of a coarse level view of the world's
//!   space (`region_level`). Each gets climate,
//!   light, nutrients, vents and land/sea shares from the physics.
//! - **Lineages** carry a few traits (habitat, energy source, thermal niche,
//!   water need, dispersal, pigment, a hidden body-plan vector) plus a set of
//!   innovations, and a population density in every region.
//! - **Ecology:** each lineage's capacity in a region comes from its energy
//!   source (vents, light, food) and how well it fits there. Lineages in the
//!   same guild share that capacity in proportion to niche overlap, so
//!   specialists win at home and generalists survive anywhere.
//! - **Spread:** dispersal to neighbors, rare long jumps (rafting, flight),
//!   and populations ride the plates with the crust.
//! - **Speciation:** a range split by a barrier (rift, sea, desert) becomes
//!   separate lineages; peripheral populations bud off with drifted niches.
//! - **Innovations** form a hidden tree with prerequisites and upkeep. The
//!   chance of one appearing scales with the pressure it would relieve.
//!   Close relatives share innovations; the same pressure produces the same
//!   innovation in unrelated lineages (convergence). Body plans drift toward
//!   per-world attractors ("carcinization").
//! - **Feedbacks:** oxygen, methane, land cover (vegetation), pigment albedo,
//!   rock-dissolving weathering, shell burial, erosion protection and
//!   burrowing go back to the physics.


use crate::dmath::DetMath;
use crate::geom::V3;
use sim_space::Space;
use crate::milestones::Reached;
use crate::names;
use crate::rng::Rng;
use crate::traits::{Fold, Table};

mod ecology;
mod milestones;
mod player;
mod sameness;
mod shocks;
mod speciation;
mod species;
mod taxonomy;
mod types;

#[cfg(test)]
mod tests;

pub use ecology::{uv_stress_multiplier, uv_tolerance};
pub use sameness::{Sameness, ways_of_life};
pub use species::DrawnSpecies;
pub use taxonomy::article;
pub use types::*;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Evolution {
    /// The life regions: the world's space seen at `region_level` (a
    /// coarse view's nodes, so regions share keys with the leaves).
    pub space: Space,
    /// Leaf → region (the leaf's ancestor at the region level): key
    /// arithmetic, rebuilt on load (`restore_geometry`).
    #[serde(skip)]
    pub owner: Vec<u32>,
    pub env: Vec<RegionEnv>,
    area: Vec<f64>,
    pub lineages: Vec<Lineage>,
    pub tree: Vec<Node>,
    pub events: Vec<Event>,
    pub attractors: Vec<Attractor>,
    /// Per-world innovation weights; 0 = locked.
    weights: Vec<f64>,
    /// Traits that have appeared, and independent origins of each.
    pub discovered: Mask,
    pub origins: Vec<u32>,
    /// Traits some lineage has lost, and how many times.
    pub losses: Vec<u32>,
    /// Traits made for this world by the rules (`rules/life.luau`), after
    /// the authored ones in the table (`Evolution::table`).
    pub generated: Vec<TraitSpec>,
    /// Body plans and trait marks made for this world by the rules
    /// (`rules/bodies.luau`), after the authored ones (`sim::bodies`).
    /// Plates read them; the simulation does not.
    pub bodies: Vec<crate::bodies::Plan>,
    pub body_marks: Vec<crate::bodies::MarkRow>,
    /// Per trait, the traits that meet each capability it needs
    /// (`traits::need_masks`); rebuilt on demand, never saved.
    #[serde(skip)]
    need_cache: std::sync::OnceLock<Vec<Vec<Mask>>>,
    pub time_myr: f64,
    pub totals: LifeTotals,
    /// Per region, 0–1: producer cover on land, rock-dissolving cover,
    /// burrower density; and albedo change.
    pub cover: Vec<f64>,
    pub rock: Vec<f64>,
    pub burrow: Vec<f64>,
    pub albedo: Vec<f64>,
    /// Wood density and its undecayed share per region.
    pub wood: Vec<f64>,
    pub undecayed: Vec<f64>,
    /// Wildfire activity per region, 0–1: fuel (land plant cover), oxygen,
    /// dryness and warmth together (`Evolution::fires`).
    pub fire: Vec<f64>,
    /// Fire the player set per region (`Evolution::ignite`), 0–1, dying
    /// down e-fold per `IGNITED_MYR`; it adds to `fire`.
    pub ignited: Vec<f64>,
    /// Wildfire activity per land leaf of the world's space, 0–1
    /// (`Evolution::leaf_fires`); derived each step, not saved (empty
    /// until the first step after a load).
    #[serde(skip)]
    pub fire_leaf: Vec<f64>,
    /// Orders, families and genera.
    pub taxa: Vec<Taxon>,
    /// The world's phonology, as indices into `CONSONANTS` and `VOWELS`.
    consonants: Vec<u8>,
    vowels: Vec<u8>,
    rng: Rng,
    /// Names draw from their own stream, so naming never changes the
    /// dynamics.
    name_rng: Rng,
    /// Which synonyms this world prefers (`names::genus`); fixed per world,
    /// so forecast branches name in the same style.
    pub(crate) name_style: u64,
    /// Milestones reached, in order (`milestones::milestones()`).
    pub reached: Vec<Reached>,
    /// Closed eras, oldest first; the present era is `current_era`.
    pub eras: Vec<Era>,
    /// Lineages alive before the last mass extinction, until diversity
    /// gets back there.
    recovery_target: Option<usize>,
    /// Per region, the realms (`realms::realms()` indices, as bits) that
    /// hold its sea part and its land part; derived each step, not saved.
    #[serde(skip)]
    pub realm_sea: Vec<u16>,
    #[serde(skip)]
    pub realm_land: Vec<u16>,
    /// Births and deaths of kinds by cause since the world began: a
    /// diagnostic (`Sameness`), not saved.
    #[serde(skip)]
    pub counters: Counters,
    /// When each tier (`realms::tiers()` order) first held a living kind: a
    /// diagnostic for the order tiers appear in, not saved.
    #[serde(skip)]
    pub tier_first_myr: Vec<Option<f64>>,
}

impl Evolution {
    pub fn new(fine: &Space, p: &EvolutionParams, seed: u64) -> Self {
        let floor = fine.keys().iter().map(|k| k.level()).min().unwrap_or(0);
        let view = fine.level_view((p.region_level as u8).min(floor));
        let owner = view.owners().to_vec();
        let space = view.space().clone();
        let mut rng = Rng::new(seed ^ 0x11fe_5eed);
        let mut name_rng = Rng::new(seed ^ 0x7a40_0a3e);
        // A phonology per world: names sound alike within a world.
        let (consonants, vowels) = taxonomy::phonology(&mut name_rng);
        let mut weights = vec![1.0; crate::traits::authored().len()];
        for w in &mut weights {
            *w = (p.innovation_weight_sigma * rng.gaussian()).exp_d();
            if rng.f64() < p.innovation_lock_chance {
                *w = 0.0;
            }
        }
        let nt = weights.len();
        let n = space.len();
        let area = space.areas().to_vec();
        let mut evo = Evolution {
            owner,
            env: vec![RegionEnv::default(); n],
            area,
            lineages: Vec::new(),
            tree: Vec::new(),
            events: Vec::new(),
            attractors: Vec::new(),
            weights,
            discovered: 0,
            losses: vec![0; nt],
            origins: vec![0; nt],
            generated: Vec::new(),
            bodies: Vec::new(),
            body_marks: Vec::new(),
            need_cache: std::sync::OnceLock::new(),
            time_myr: 0.0,
            totals: LifeTotals::default(),
            cover: vec![0.0; n],
            rock: vec![0.0; n],
            burrow: vec![0.0; n],
            albedo: vec![0.0; n],
            wood: vec![0.0; n],
            undecayed: vec![0.0; n],
            fire: vec![0.0; n],
            ignited: vec![0.0; n],
            fire_leaf: Vec::new(),
            taxa: Vec::new(),
            consonants,
            vowels,
            rng,
            name_rng,
            name_style: seed ^ 0x57e1_e5ee,
            reached: Vec::new(),
            eras: Vec::new(),
            recovery_target: None,
            counters: Counters::default(),
            tier_first_myr: Vec::new(),
            realm_sea: Vec::new(),
            realm_land: Vec::new(),
            space,
        };
        for _ in 0..p.attractor_count {
            let form = [0; 4].map(|_| evo.rng.range(-1.0, 1.0));
            let requires = match evo.rng.below(3) {
                0 => bit(innov::MULTICELLULAR),
                1 => bit(innov::HARD_PARTS),
                _ => 0,
            };
            let taken: Vec<String> = evo.attractors.iter().map(|a| a.name.clone()).collect();
            let name = names::form_name(form, &taken, &mut evo.name_rng);
            evo.attractors.push(Attractor { form, requires, name, arrivals: 0 });
        }
        evo
    }

    /// Seed the starting biosphere and settle populations to capacity.
    pub fn seed(&mut self, p: &EvolutionParams, env: &Environment) {
        self.update_env(env);
        let founders = crate::biospheres::by_key(&p.biosphere).map_or(&[][..], |b| &b.founders[..]);
        for &crate::biospheres::Founder { habitat, energy, innov, t_opt } in founders {
            let node = self.tree.len() as u32;
            let form = [0; 4].map(|_| self.rng.range(-1.0, 1.0));
            let mut l = Lineage {
                node,
                habitat,
                energy,
                innov,
                t_opt,
                t_tol: 12.0,
                water_need: 1.0,
                dispersal: 1.0,
                pigment: 0.0,
                form,
                converged: None,
                radiation: 0.0,
                pop: vec![0.0; self.space.len()],
                rich: vec![0.0; self.space.len()],
                t_mean: vec![0.0; self.space.len()],
                t_sd: vec![0.0; self.space.len()],
                apart_myr: 0.0,
                diverged_myr: 0.0,
                biomass: 0.0,
                size: if innov & bit(innov::MULTICELLULAR) != 0 { -1.0 } else { UNICELL_LOG_KG },
                genus: 0,
                name: String::new(),
            };
            let view = names::View::of(&l);
            l.genus = self.found_taxa(p, Rank::Class, None, &view, None);
            l.name = self.binomial(l.genus, &view, None, None, None);
            self.tree.push(Node { parent: ROOT, born_myr: 0.0, died_myr: None, name: l.name.clone(), genus: l.genus });
            for k in 0..self.table().len() {
                if innov & bit(k) != 0 && self.discovered & bit(k) == 0 {
                    self.origins[k] += 1;
                }
            }
            self.discovered |= innov;
            // Start at capacity alone; competition settles the rest.
            let t_max = p.max_temp_c(env.surface_pressure_bar);
            let food = [1.0, 0.5];
            for r in 0..self.space.len() {
                let fold = self.fold(p, &l);
                l.pop[r] = ecology::capacity(p, &l, &fold, &self.env[r], env.o2_bar, t_max, env.surface_uv_factor, food, [0.0; 2], ecology::Local::default(), (l.t_opt, p.spread_min_k)) as f32;
            }
            self.lineages.push(l);
        }
        let t_max = p.max_temp_c(env.surface_pressure_bar);
        for _ in 0..10 {
            self.ecology(p, 0.5, env.o2_bar, t_max, env.surface_uv_factor);
        }
        // A starting biosphere arrives with its milestones already behind it.
        if let Some(first) = self.lineages.first() {
            let node = first.node;
            self.mark(crate::milestones::index("first_life"), Some(node));
        }
        for k in 0..self.table().len() {
            if let Some(mi) = crate::milestones::for_innovation(k)
                && let Some(l) = self.lineages.iter().find(|l| l.has(k))
            {
                let node = l.node;
                self.mark(mi, Some(node));
            }
        }
        self.feedbacks(p);
        self.fires(p, env.o2_bar, 0.0);
        self.leaf_fires(p, env);
        self.check_milestones(env.o2_bar, false);
    }

    /// Replace the random streams (forecast branches).
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed ^ 0x11fe_5eed);
        self.name_rng = Rng::new(seed ^ 0x7a40_0a3e);
    }

    /// This world's trait table: the authored rows, then its generated ones.
    /// Per trait, the traits meeting each capability it needs.
    pub fn needs(&self) -> &[Vec<Mask>] {
        self.need_cache.get_or_init(|| crate::traits::need_masks(&self.table()))
    }

    pub fn table(&self) -> Table<'_> {
        Table { authored: crate::traits::authored(), extra: &self.generated }
    }

    /// Row `k` of this world's trait table.
    pub fn spec(&self, k: usize) -> &TraitSpec {
        self.table().get(k)
    }

    /// World naming-style hash seed (fixed per world, used by lore and plates).
    pub fn name_style(&self) -> u64 {
        self.name_style
    }

    /// Everything a lineage's traits do, folded (see `traits::Fold`).
    pub fn fold(&self, p: &EvolutionParams, l: &Lineage) -> Fold {
        self.table().fold(l.innov, l.habitat, l.energy, &p.trait_upkeep)
    }

    /// Add traits generated for this world (by the Luau rules, once, when
    /// the world is made). Each is checked (`traits::check_generated`):
    /// rows that break the rules are refused with a reason, and rows that
    /// ask too little upkeep are made to pay. A row may require authored
    /// traits and earlier generated ones. Returns notes for the player.
    pub fn add_generated(&mut self, p: &EvolutionParams, rows: &[crate::traits::TraitRow]) -> Vec<String> {
        let mut notes = Vec::new();
        for row in rows {
            if self.table().len() >= crate::traits::MAX_TRAITS {
                notes.push(format!("generated trait `{}`: the table is full", row.slug));
                break;
            }
            let known: Vec<&str> = self.table().iter().map(|s| s.slug.as_str()).collect();
            if known.contains(&row.slug.as_str()) {
                notes.push(format!("generated trait `{}`: that slug is taken", row.slug));
                continue;
            }
            let mut spec = match crate::traits::resolve(row, &known) {
                Ok(s) => s,
                Err(e) => {
                    notes.push(format!("generated {e}"));
                    continue;
                }
            };
            match crate::traits::check_generated(&mut spec, p.generated_price) {
                Ok(note) => notes.extend(note),
                Err(e) => {
                    notes.push(e);
                    continue;
                }
            }
            // Its weight on this world comes from the slug, so it doesn't
            // disturb the evolution's random stream.
            let mut r = Rng::new(self.name_style ^ crate::rng::hash_str(&spec.slug));
            let mut w = (p.innovation_weight_sigma * r.gaussian()).exp_d();
            if r.f64() < p.innovation_lock_chance {
                w = 0.0;
            }
            self.weights.push(w);
            self.origins.push(0);
            self.losses.push(0);
            self.generated.push(spec);
        }
        self.need_cache = std::sync::OnceLock::new();
        notes
    }

    pub fn region_of(&self, p: V3) -> usize {
        self.space.locate(p)
    }

    /// A region's stable key: its cube-tree node's Morton key bits (regions
    /// are a fixed level, so keys never change; life-roles request 1).
    pub fn region_key(&self, r: usize) -> u64 {
        self.space.keys()[r].bits()
    }

    /// The run of `leaves` (a finer space's keys, Morton-sorted) that region
    /// `r` holds: one contiguous range, by key arithmetic.
    pub fn region_leaves(&self, r: usize, leaves: &[sim_space::Key]) -> std::ops::Range<usize> {
        let k = self.space.keys()[r];
        let lo = leaves.partition_point(|x| x.bits() < k.bits());
        let hi = leaves.partition_point(|x| x.bits() < k.end());
        lo..hi
    }

    /// A lineage's order: the taxon id (stable across ticks) at order rank.
    pub fn order_of(&self, lineage: usize) -> u32 {
        self.taxon_at(self.lineages[lineage].genus, Rank::Order)
    }

    /// Every (region, order) with population, sorted: what
    /// `order_appear` / `order_vanish` compare across a life step.
    pub fn order_presence(&self) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        for (l, lin) in self.lineages.iter().enumerate() {
            if lin.pop.iter().all(|&p| p <= 0.0) {
                continue;
            }
            let order = self.order_of(l);
            for (r, &p) in lin.pop.iter().enumerate() {
                if p > 0.0 {
                    out.push((r as u32, order));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// What readers outside the sim need of life per region and lineage
    /// (life-roles spec §8 request 2): built on demand from the live
    /// state, so it can't drift from it.
    pub fn snapshot(&self, p: &EvolutionParams) -> LifeSnapshot {
        let alive: Vec<usize> = (0..self.lineages.len()).filter(|&l| self.lineages[l].pop.iter().any(|&p| p > 0.0)).collect();
        let mut regions: Vec<RegionLife> =
            (0..self.space.len()).map(|r| RegionLife { key: self.region_key(r), lineages: Vec::new() }).collect();
        for &l in &alive {
            for (r, &p) in self.lineages[l].pop.iter().enumerate() {
                if p > 0.0 {
                    regions[r].lineages.push((l as u32, p));
                }
            }
        }
        let lineages = alive
            .iter()
            .map(|&l| {
                let x = &self.lineages[l];
                LineageStats {
                    lineage: l as u32,
                    order: self.order_of(l),
                    traits: (0..128u16).filter(|&k| x.innov & (1u128 << k) != 0).collect(),
                    energy: x.energy,
                    habitat: x.habitat,
                    form: x.form,
                    log_mass_kg: x.size,
                    pigment: x.pigment,
                    t_opt_c: x.t_opt,
                    t_tol_k: x.t_tol,
                    water_need: x.water_need,
                    species: x.species(p),
                }
            })
            .collect();
        LifeSnapshot { regions, lineages }
    }

    /// The region level (cube level of the region view).
    pub fn region_level(&self) -> u8 {
        self.space.finest_level()
    }

    /// Rebuild the leaf → region map a snapshot leaves out.
    pub(crate) fn restore_geometry(&mut self, fine: &Space) {
        self.owner = fine.level_view(self.region_level()).owners().to_vec();
    }

    /// One evolutionary step of `dt_yr`.
    pub fn step(&mut self, p: &EvolutionParams, env: &Environment, dt_yr: f64) -> f64 {
        let dt = dt_yr / 1e6;
        self.time_myr += dt;
        let t_max = p.max_temp_c(env.surface_pressure_bar);
        self.update_env(env);
        self.ride_plates(p, env, dt_yr);
        self.disperse(p, dt);
        let stats = self.ecology(p, dt, env.o2_bar, t_max, env.surface_uv_factor);
        self.innovate(p, dt, env.o2_bar, t_max, &stats);
        self.lose(p, dt, env.o2_bar, t_max, &stats);
        self.transfer(p, dt);
        self.split_ranges(p, dt, t_max);
        self.adapt(p, dt);
        // Body size follows the body plan, however it was gained or lost
        // (founding, transfer, loss): many cells are at least a speck, a
        // single cell stays microscopic.
        for l in &mut self.lineages {
            l.size = if l.has(innov::MULTICELLULAR) {
                l.size.max(MULTICELL_MIN_LOG_KG)
            } else {
                l.size.min(UNICELL_MAX_LOG_KG)
            };
        }
        self.merge_copies(p);
        self.extinguish(p);
        self.feedbacks(p);
        self.fires(p, env.o2_bar, dt_yr / 1e6);
        self.leaf_fires(p, env);
        self.check_milestones(env.o2_bar, true);
        self.time_myr
    }

    pub(super) fn recount(&mut self, li: usize) {
        let l = &mut self.lineages[li];
        l.biomass = l.pop.iter().zip(&self.area).map(|(&x, &a)| x as f64 * a).sum::<f64>() / (4.0 * std::f64::consts::PI);
    }

    pub(super) fn totals_biomass(&self) -> f64 {
        self.lineages.iter().map(|l| l.biomass).sum()
    }
}
