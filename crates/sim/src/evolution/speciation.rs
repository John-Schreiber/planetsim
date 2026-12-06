//! Speciation, innovation, trait loss, horizontal transfer, extinction, and
//! body-plan attractors.

use super::Evolution;
use super::ecology::{Pressures, pressure_on};
use super::taxonomy::{article, ordinal};
use super::types::{
    EventKind, EvolutionParams, Habitat, Lineage, MAX_LOG_KG, MULTICELL_MIN_LOG_KG, Mask, Node, Rank, UNICELL_LOG_KG,
    UNICELL_MAX_LOG_KG, bit, innov::MULTICELLULAR,
};
use crate::dmath::DetMath;
use crate::milestones;
use crate::rng::Rng;
use crate::traits::Effect;

impl Evolution {
    /// Pressure-driven innovations: each founds a new lineage where the
    /// pressure is felt, with an adaptive-radiation boost.
    pub(super) fn innovate(&mut self, p: &EvolutionParams, dt: f64, o2: f64, t_max: f64, stats: &[Pressures]) {
        let count = self.lineages.len();
        let o2_ratio = (o2 / 0.21).min(1.0);
        for li in 0..count {
            if self.lineages.len() >= p.max_lineages as usize {
                return;
            }
            let l = &self.lineages[li];
            let s = &stats[li];
            if s.w <= 0.0 {
                continue;
            }
            let mut candidates: Vec<(usize, f64)> = Vec::new();
            let table = self.table();
            let needs = self.needs();
            for (k, spec) in table.iter().enumerate() {
                if l.has(k) || !crate::traits::ready(l.innov, spec.requires, &needs[k]) || self.weights[k] == 0.0 {
                    continue;
                }
                let pressure = pressure_on(&spec.pressure, l, s, o2, o2_ratio, p);
                if pressure > 0.0 {
                    candidates.push((k, pressure * self.weights[k] * table.rarity(k, &p.trait_rarity)));
                }
            }
            let total: f64 = candidates.iter().map(|c| c.1).sum();
            if total <= 0.0 {
                continue;
            }
            let chance = 1.0 - (-p.innovation_per_myr * total * dt).exp_d();
            if self.rng.f64() >= chance {
                continue;
            }
            let mut t = self.rng.f64() * total;
            let mut pick = candidates[0].0;
            for &(k, w) in &candidates {
                t -= w;
                if t <= 0.0 {
                    pick = k;
                    break;
                }
            }
            self.found_with(p, li, pick, t_max);
        }
    }

    /// Trait loss: traits that cost upkeep but relieve little pressure are
    /// dropped by a daughter lineage. A trait another trait depends on is
    /// kept, as are traits that set the energy source (losing them would
    /// leave the lineage with no way to live). Losing a habitat shift goes
    /// back (desiccation tolerance lost: a return to the sea).
    pub(super) fn lose(&mut self, p: &EvolutionParams, dt: f64, o2: f64, t_max: f64, stats: &[Pressures]) {
        // Lineages founded by `innovate` this step have no stats yet.
        let count = stats.len().min(self.lineages.len());
        let o2_ratio = (o2 / 0.21).min(1.0);
        for li in 0..count {
            if self.lineages.len() >= p.max_lineages as usize {
                return;
            }
            let l = &self.lineages[li];
            let s = &stats[li];
            if s.w <= 0.0 {
                continue;
            }
            let table = self.table();
            // Needed: what a carried trait requires, and the only carrier of
            // a capability a carried trait needs.
            let needs = self.needs();
            let mut needed: Mask = table.iter().enumerate().filter(|&(k, _)| l.has(k)).fold(0, |m, (_, t)| m | t.requires);
            for (k, ms) in needs.iter().enumerate() {
                if l.has(k) {
                    for &m in ms {
                        let have = l.innov & m;
                        if have.count_ones() == 1 {
                            needed |= have;
                        }
                    }
                }
            }
            let mut candidates: Vec<(usize, f64)> = Vec::new();
            for (k, spec) in table.iter().enumerate() {
                let cost = 1.0 - table.upkeep(k, &p.trait_upkeep);
                if !l.has(k) || needed & bit(k) != 0 || spec.gain.energy.is_some() || cost <= 0.0 {
                    continue;
                }
                let pressure = pressure_on(&spec.pressure, l, s, o2, o2_ratio, p);
                candidates.push((k, cost / (1.0 + pressure / p.loss_pressure.max(1e-9))));
            }
            let total: f64 = candidates.iter().map(|c| c.1).sum();
            if total <= 0.0 || self.rng.f64() >= 1.0 - (-p.loss_per_myr * total * dt).exp_d() {
                continue;
            }
            let mut t = self.rng.f64() * total;
            let mut pick = candidates[0].0;
            for &(k, w) in &candidates {
                t -= w;
                if t <= 0.0 {
                    pick = k;
                    break;
                }
            }
            self.found_without(p, li, pick, t_max);
        }
    }

    /// A daughter lineage that has lost innovation `k`, undoing what gaining
    /// it did.
    fn found_without(&mut self, p: &EvolutionParams, li: usize, k: usize, t_max: f64) {
        let gain = self.spec(k).gain;
        // A lineage returning to the sea starts where land meets water.
        let back = gain.habitat.is_some();
        let region = if back {
            let l = &self.lineages[li];
            (0..self.mesh.len())
                .filter(|&r| l.pop[r] as f64 > p.occupancy && self.env[r].land < 0.95)
                .min_by(|&a, &b| (self.env[a].land - 0.5).abs().total_cmp(&(self.env[b].land - 0.5).abs()))
        } else {
            self.random_occupied(li, p.occupancy)
        };
        let Some(region) = region else { return };
        let mut d = self.daughter(p, li, region, 0.3, t_max);
        d.innov &= !bit(k);
        d.radiation = 0.5;
        if back {
            d.habitat = Habitat::Sea;
        }
        if gain.pigment.is_some() {
            d.pigment = 0.0;
        }
        if gain.tolerance_mul != 1.0 {
            d.t_tol /= gain.tolerance_mul;
        }
        if gain.water_need_mul != 1.0 {
            d.water_need /= gain.water_need_mul;
        }
        if gain.dispersal_mul != 1.0 {
            d.dispersal /= gain.dispersal_mul;
        }
        let first = self.losses[k] == 0;
        self.losses[k] += 1;
        let what = self.spec(k).name.clone();
        if self.losses[k] <= 3 {
            let text = if back {
                format!("{} lost {what} and returned to the sea", d.name)
            } else {
                format!("{} lost {what}", d.name)
            };
            self.event(EventKind::Loss, Some(d.node), text);
        }
        if first && back {
            self.reach(milestones::index("return_to_sea"), Some(d.node), Some(&d.name));
        }
        self.lineages.push(d);
    }

    /// A daughter lineage carrying innovation `k`.
    pub(super) fn found_with(&mut self, p: &EvolutionParams, li: usize, k: usize, t_max: f64) {
        let (gain, founds) = (self.spec(k).gain, self.spec(k).founds);
        // Land founders start on the most coastal occupied region.
        let region = if gain.at_coast {
            let l = &self.lineages[li];
            (0..self.mesh.len())
                .filter(|&r| l.pop[r] as f64 > p.occupancy && self.env[r].land > 0.05)
                .max_by(|&a, &b| self.env[a].land.min(0.5).total_cmp(&self.env[b].land.min(0.5)))
        } else {
            self.random_occupied(li, p.occupancy)
        };
        let Some(region) = region else { return };
        // A key innovation founds a new order or family, named for the
        // energy source the founder will have.
        let energy = gain.energy.unwrap_or(self.lineages[li].energy);
        let parent = match founds {
            Rank::Class => None,
            Rank::Order => Some(self.taxon_at(self.lineages[li].genus, Rank::Class)),
            Rank::Family => Some(self.taxon_at(self.lineages[li].genus, Rank::Order)),
            Rank::Genus => Some(self.taxon_at(self.lineages[li].genus, Rank::Family)),
        };
        let view = self.view_of(&self.lineages[li]).gained(k, &gain).founding_on(self.spec(k));
        let genus = self.found_taxa(p, founds, parent, &view, Some(k));
        let founded = self.taxa[self.taxon_at(genus, founds) as usize].name.clone();
        let mut d = self.daughter_in(p, li, region, 0.3, Some((genus, k)), t_max);
        d.innov |= bit(k);
        if k == MULTICELLULAR {
            d.size = d.size.max(MULTICELL_MIN_LOG_KG);
        }
        d.radiation = 1.0;
        d.energy = energy;
        if let Some((habitat, founders)) = gain.habitat {
            d.habitat = habitat;
            d.pop[region] = (p.occupancy * founders) as f32;
        }
        if let Some(pigment) = gain.pigment {
            d.pigment = pigment;
        }
        // Multipliers of exactly 1 change nothing, so they are skipped.
        if gain.tolerance_mul != 1.0 {
            d.t_tol *= gain.tolerance_mul;
        }
        if gain.water_need_mul != 1.0 {
            d.water_need *= gain.water_need_mul;
        }
        if gain.dispersal_mul != 1.0 {
            d.dispersal *= gain.dispersal_mul;
        }
        let first = self.discovered & bit(k) == 0;
        self.discovered |= bit(k);
        self.origins[k] += 1;
        let what = self.spec(k).name.clone();
        let rank = match founds {
            Rank::Class => "class",
            Rank::Order => "order",
            _ => "family",
        };
        let text = if first {
            format!("{} evolved {what}: a new branch of life, the {rank} {founded}", d.name)
        } else {
            let n = self.origins[k];
            format!("{} evolved {what} independently (origin {n}), founding the {rank} {founded}", d.name)
        };
        if first || self.origins[k] <= 5 {
            self.event(EventKind::Innovation, Some(d.node), text);
        }
        if first && let Some(mi) = milestones::for_innovation(k) {
            self.reach(mi, Some(d.node), Some(&d.name));
        }
        self.lineages.push(d);
    }

    /// A new lineage budded from `li` in `region`, taking `share` of the
    /// population there, with drifted traits.
    pub(super) fn daughter(&mut self, p: &EvolutionParams, li: usize, region: usize, share: f32, t_max: f64) -> Lineage {
        self.daughter_in(p, li, region, share, None, t_max)
    }

    /// As `daughter`; `founding` is the genus and innovation of a daughter
    /// founded on an innovation. Otherwise it goes in the parent's genus or a
    /// new one by age (`genus_for_daughter`). The name is chosen after the
    /// traits drift, so the epithet can describe how it differs.
    fn daughter_in(
        &mut self,
        p: &EvolutionParams,
        li: usize,
        region: usize,
        share: f32,
        founding: Option<(u32, usize)>,
        t_max: f64,
    ) -> Lineage {
        let parent_genus = self.lineages[li].genus;
        let parent_node = self.lineages[li].node;
        let node = self.tree.len() as u32;
        let local_t = self.env[region].temp_for(self.lineages[li].habitat, p);
        let g = [0; 8].map(|_| self.rng.gaussian());
        let mut d = self.lineages[li].clone();
        let parent = &mut self.lineages[li];
        d.pop = vec![0.0; self.mesh.len()];
        let take = parent.pop[region] * share;
        parent.pop[region] -= take;
        d.pop[region] = take;
        d.node = node;
        d.radiation = 0.0;
        // Peripheral populations start adapted to where they split off.
        let t_hi = t_max.max(p.t_min_c);
        d.t_opt = (0.5 * (d.t_opt + local_t) + p.mutation_temp_k * g[0]).clamp(p.t_min_c, t_hi);
        d.t_tol = (d.t_tol * (p.mutation_trait * g[1]).exp_d()).clamp(2.0, 40.0);
        d.water_need = (d.water_need * (p.mutation_trait * g[2]).exp_d()).clamp(0.1, 5.0);
        d.dispersal = (d.dispersal * (p.mutation_trait * g[3]).exp_d()).clamp(0.05, 20.0);
        d.pigment = (d.pigment + 0.5 * p.mutation_trait * g[4]).clamp(-1.0, 1.0);
        for k in 0..4 {
            d.form[k] = (d.form[k] + p.mutation_trait * g[4 + k]).clamp(-1.5, 1.5);
        }
        // Body size drifts at each split, a little upward on average (Cope's
        // rule). Its noise comes from the node, so the evolution's random
        // stream, and everything drawn from it, is unchanged.
        let mut size_rng = Rng::new((node as u64 + 1).wrapping_mul(0x5851_f42d_4c95_7f2d) ^ 0x51ce);
        let cap = if d.has(MULTICELLULAR) { MAX_LOG_KG } else { UNICELL_MAX_LOG_KG };
        d.size = (d.size + p.size_drift * size_rng.gaussian() + p.size_trend).clamp(UNICELL_LOG_KG - 3.0, cap);
        let parent_view = self.view_of(&self.lineages[li]);
        let key = founding.map(|f| f.1);
        let view = match key {
            Some(k) => {
                let gain = self.spec(k).gain;
                self.view_of(&d).gained(k, &gain).founding_on(self.spec(k))
            }
            None => self.view_of(&d),
        };
        d.genus = match founding {
            Some((g, _)) => g,
            None => self.genus_for_daughter(p, parent_genus, &view),
        };
        d.name = self.binomial(d.genus, &view, Some(&parent_view), key, Some(region));
        self.tree.push(Node {
            parent: parent_node,
            born_myr: self.time_myr,
            died_myr: None,
            name: d.name.clone(),
            genus: d.genus,
        });
        self.pull_to_attractor(p, &mut d);
        d
    }

    /// Carcinization: body plans near an attractor fall into it.
    fn pull_to_attractor(&mut self, p: &EvolutionParams, d: &mut Lineage) {
        let was = d.converged;
        let mut best: Option<(usize, f64)> = None;
        for (k, a) in self.attractors.iter().enumerate() {
            if d.innov & a.requires != a.requires {
                continue;
            }
            let dist = (0..4).map(|i| (d.form[i] - a.form[i]).powi(2)).sum::<f64>().sqrt();
            if dist < p.attractor_capture && best.is_none_or(|b| dist < b.1) {
                best = Some((k, dist));
            }
        }
        let Some((k, _)) = best else {
            d.converged = None;
            return;
        };
        let a = &self.attractors[k];
        for i in 0..4 {
            d.form[i] += (a.form[i] - d.form[i]) * p.attractor_pull;
        }
        let dist = (0..4).map(|i| (d.form[i] - a.form[i]).powi(2)).sum::<f64>().sqrt();
        d.converged = if dist < 0.25 { Some(k as u8) } else { None };
        if d.converged.is_some() && was != d.converged {
            let a = &mut self.attractors[k];
            a.arrivals += 1;
            let (n, name) = (a.arrivals, a.name.clone());
            if n == 2 {
                self.reach(milestones::index("convergence"), Some(d.node), Some(&d.name));
            }
            if n >= 2 && n <= 6 {
                self.event(
                    EventKind::Convergence,
                    Some(d.node),
                    format!("{} became {} {name}: the {} lineage to take that form independently", d.name, article(&name), ordinal(n)),
                );
            } else if n == 1 {
                self.event(EventKind::Convergence, Some(d.node), format!("{} took a new body plan: the {name}", d.name));
            }
        }
    }

    /// Close relatives that share a region share transferable innovations.
    pub(super) fn transfer(&mut self, p: &EvolutionParams, dt: f64) {
        let count = self.lineages.len();
        for li in 0..count {
            let Some(r) = self.random_occupied(li, p.occupancy) else { continue };
            let others: Vec<usize> =
                (0..count).filter(|&j| j != li && self.lineages[j].pop[r] as f64 > p.occupancy).collect();
            if others.is_empty() {
                continue;
            }
            let lj = others[self.rng.below(others.len())];
            let (a, b) = (&self.lineages[li], &self.lineages[lj]);
            let novel = b.innov & !a.innov;
            let a_innov = a.innov;
            if novel == 0 {
                continue;
            }
            let split = self.time_myr - self.divergence(a.node, b.node);
            let complex = if (self.table().hooks(a.innov) | self.table().hooks(b.innov)) & Effect::Complex.bit() != 0 {
                p.complex_transfer
            } else {
                1.0
            };
            let rate = p.transfer_per_myr * complex * (-split / p.transfer_distance_myr.max(1e-6)).exp_d();
            for k in 0..self.table().len() {
                let spec = self.spec(k);
                if novel & bit(k) == 0 || !spec.transferable || !crate::traits::ready(a_innov, spec.requires, &self.needs()[k]) {
                    continue;
                }
                let transfer_pigment = spec.transfer_pigment;
                if self.rng.f64() < 1.0 - (-rate * dt).exp_d() {
                    let a = &mut self.lineages[li];
                    a.innov |= bit(k);
                    match transfer_pigment {
                        Some(x) if x < 0.0 => a.pigment = a.pigment.min(x),
                        Some(x) => a.pigment = a.pigment.max(x),
                        None => {}
                    }
                }
            }
        }
    }

    /// Allopatric speciation: a range broken into separate pieces becomes
    /// separate lineages.
    pub(super) fn split_ranges(&mut self, p: &EvolutionParams, t_max: f64) {
        let n = self.mesh.len();
        let count = self.lineages.len();
        let mut comp = vec![u32::MAX; n];
        for li in 0..count {
            if self.lineages.len() >= p.max_lineages as usize {
                return;
            }
            comp.iter_mut().for_each(|c| *c = u32::MAX);
            let mut pieces: Vec<(f64, Vec<usize>)> = Vec::new();
            let l = &self.lineages[li];
            for start in 0..n {
                if comp[start] != u32::MAX || (l.pop[start] as f64) <= p.occupancy {
                    continue;
                }
                let id = pieces.len() as u32;
                let mut stack = vec![start];
                comp[start] = id;
                let mut cells = Vec::new();
                let mut mass = 0.0;
                while let Some(r) = stack.pop() {
                    cells.push(r);
                    mass += l.pop[r] as f64 * self.area[r];
                    for &j in self.mesh.neighbors(r) {
                        let j = j as usize;
                        if comp[j] == u32::MAX && l.pop[j] as f64 > p.occupancy {
                            comp[j] = id;
                            stack.push(j);
                        }
                    }
                }
                pieces.push((mass, cells));
            }
            if pieces.len() < 2 {
                continue;
            }
            let total: f64 = pieces.iter().map(|x| x.0).sum();
            pieces.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (mass, cells) in pieces.into_iter().skip(1) {
                if mass < p.split_min_share * total || self.lineages.len() >= p.max_lineages as usize {
                    continue;
                }
                let mut d = self.daughter(p, li, cells[0], 1.0, t_max);
                // `daughter` already moved cells[0]; take the rest of the piece.
                for &r in &cells {
                    d.pop[r] += self.lineages[li].pop[r];
                    self.lineages[li].pop[r] = 0.0;
                }
                // Isolated populations drift from where they are, not toward it.
                d.t_opt = (self.lineages[li].t_opt + p.mutation_temp_k * 0.5 * self.rng.gaussian())
                    .clamp(p.t_min_c, t_max.max(p.t_min_c));
                self.lineages.push(d);
            }
        }
    }

    /// Background (peripatric) speciation, faster during radiations.
    pub(super) fn bud(&mut self, p: &EvolutionParams, dt: f64, t_max: f64) {
        let count = self.lineages.len();
        for li in 0..count {
            let room = 1.0 - self.lineages.len() as f64 / p.max_lineages.max(1) as f64;
            if room <= 0.0 {
                return;
            }
            let l = &self.lineages[li];
            // Big bodies breed slowly (generation time grows about as
            // mass^¼), so they split into new species more slowly too.
            let generations = 10f64.powf_d(-p.size_speciation_exponent * l.size.max(0.0));
            let speciation = self.fold(p, l).speciation;
            let rate = p.speciation_per_myr * speciation * (1.0 + p.radiation_boost * l.radiation) * room * generations;
            if self.rng.f64() >= 1.0 - (-rate * dt).exp_d() {
                continue;
            }
            let Some(r) = self.random_occupied(li, p.occupancy) else { continue };
            let d = self.daughter(p, li, r, 0.5, t_max);
            self.lineages.push(d);
        }
    }

    pub(super) fn adapt(&mut self, p: &EvolutionParams, dt: f64, t_max: f64, stats: &[Pressures]) {
        let f = 1.0 - (-p.adaptation_per_myr * dt).exp_d();
        let decay = (-dt / p.radiation_decay_myr.max(1e-6)).exp_d();
        let t_hi = t_max.max(p.t_min_c);
        for (l, s) in self.lineages.iter_mut().zip(stats) {
            if s.w > 0.0 {
                l.t_opt = (l.t_opt + (s.temp - l.t_opt) * f).clamp(p.t_min_c, t_hi);
            }
            l.radiation *= decay;
        }
    }

    pub(super) fn extinguish(&mut self, p: &EvolutionParams) {
        let before = self.lineages.len();
        let now = self.time_myr;
        let dominant = self.lineages.iter().max_by(|a, b| a.biomass.total_cmp(&b.biomass)).map(|l| self.view_of(l));
        let mut lost = Vec::new();
        self.lineages.retain(|l| {
            let alive = l.biomass >= p.extinction_biomass && l.pop.iter().any(|&x| x as f64 > p.occupancy);
            if !alive {
                lost.push(l.node);
            }
            alive
        });
        for node in lost {
            self.tree[node as usize].died_myr = Some(now);
        }
        let died = before - self.lineages.len();
        let mass = before >= 20 && died as f64 > 0.25 * before as f64;
        let gone = before > 0 && self.lineages.is_empty();
        if mass || gone {
            let era = self.close_era(dominant.as_ref());
            if mass {
                self.recovery_target = Some(before);
                let text = format!("mass extinction ends the {era}: {died} of {before} lineages lost");
                self.event(EventKind::MassExtinction, None, text);
            }
            if gone {
                self.recovery_target = None;
                self.event(EventKind::MassExtinction, None, format!("life is extinct; the {era} is over"));
            }
        }
    }
}
