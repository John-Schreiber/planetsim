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
            // Every species of the kind is a chance to hit on it.
            let species = l.species(p).max(1.0).powf_d(p.innovation_species_exp);
            let chance = 1.0 - (-p.innovation_per_myr * total * species * dt).exp_d();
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
    pub(super) fn found_without(&mut self, p: &EvolutionParams, li: usize, k: usize, t_max: f64) {
        let gain = self.spec(k).gain;
        // A lineage returning to the sea starts where land meets water.
        let back = gain.habitat.is_some();
        if !back {
            // A smaller loss changes the kind itself: it stays one order.
            self.lose_in_place(li, k);
            return;
        }
        let region = if back {
            let l = &self.lineages[li];
            (0..self.space.len())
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
        self.counters.loss += 1;
        self.lineages.push(d);
    }

    /// Whether tier `tier` is open to new kinds in `habitat`: producers
    /// always; grazers when producers live; predators and above when the
    /// tier below holds `opens_after` of its potential (the tier under it
    /// times `trophic_efficiency`); side tiers when anything below lives.
    pub(super) fn tier_open(&self, p: &EvolutionParams, habitat: Habitat, tier: usize) -> bool {
        let tiers = crate::realms::tiers();
        let level = tiers[tier].level;
        let held = |lv: u8| -> f64 {
            self.lineages
                .iter()
                .filter(|l| l.habitat == habitat && tiers[crate::realms::tier_of(l.energy, l.innov, l.size)].level == lv)
                .map(|l| l.biomass)
                .sum()
        };
        match level {
            0 | 1 => true,
            2 => held(1) > 0.0,
            lv => held(lv - 1) > 0.0 && held(lv - 1) >= tiers[tier].opens_after * p.trophic_efficiency * tiers[tier].efficiency_scale * held(lv - 2),
        }
    }

    /// Kind `li` gains innovation `k` itself, as `lose_in_place` mirrors:
    /// trait bit, pigment, tolerance, water need, dispersal, body-size rule,
    /// origins, milestone, event and a radiation boost.
    fn gain_in_place(&mut self, li: usize, k: usize) {
        let gain = self.spec(k).gain;
        let d = &mut self.lineages[li];
        d.innov |= bit(k);
        if k == MULTICELLULAR {
            d.size = d.size.max(MULTICELL_MIN_LOG_KG);
        }
        d.radiation = d.radiation.max(1.0);
        if let Some(pigment) = gain.pigment {
            d.pigment = pigment;
        }
        if gain.tolerance_mul != 1.0 {
            d.t_tol *= gain.tolerance_mul;
        }
        if gain.water_need_mul != 1.0 {
            d.water_need *= gain.water_need_mul;
        }
        if gain.dispersal_mul != 1.0 {
            d.dispersal *= gain.dispersal_mul;
        }
        let (node, name) = (d.node, d.name.clone());
        let first = self.discovered & bit(k) == 0;
        self.discovered |= bit(k);
        self.origins[k] += 1;
        let what = self.spec(k).name.clone();
        let n = self.origins[k];
        if first || n <= 5 {
            let text = if first { format!("{name} evolved {what}") } else { format!("{name} evolved {what} independently (origin {n})") };
            self.event(EventKind::Innovation, Some(node), text);
        }
        if first && let Some(mi) = milestones::for_innovation(k) {
            self.reach(mi, Some(node), Some(&name));
        }
    }

    /// Kind `li` loses innovation `k`, undoing what gaining it did.
    fn lose_in_place(&mut self, li: usize, k: usize) {
        let gain = self.spec(k).gain;
        let d = &mut self.lineages[li];
        d.innov &= !bit(k);
        d.radiation = d.radiation.max(0.5);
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
        let (node, name) = (d.node, d.name.clone());
        self.losses[k] += 1;
        if self.losses[k] <= 3 {
            let what = self.spec(k).name.clone();
            self.event(EventKind::Loss, Some(node), format!("{name} lost {what}"));
        }
    }

    /// A daughter lineage carrying innovation `k`.
    pub(super) fn found_with(&mut self, p: &EvolutionParams, li: usize, k: usize, t_max: f64) {
        let (gain, founds) = (self.spec(k).gain, self.spec(k).founds);
        // Land founders start on the most coastal occupied region.
        let region = if gain.at_coast {
            let l = &self.lineages[li];
            (0..self.space.len())
                .filter(|&r| l.pop[r] as f64 > p.occupancy && self.env[r].land > 0.05)
                .max_by(|&a, &b| self.env[a].land.min(0.5).total_cmp(&self.env[b].land.min(0.5)))
        } else {
            self.random_occupied(li, p.occupancy)
        };
        let Some(region) = region else { return };
        // A tier opens when the tier below holds enough of its potential.
        {
            let l = &self.lineages[li];
            let energy = gain.energy.unwrap_or(l.energy);
            let habitat = gain.habitat.map_or(l.habitat, |h| h.0);
            let tier = crate::realms::tier_of(energy, l.innov | bit(k), l.size);
            if !self.tier_open(p, habitat, tier) {
                return;
            }
        }
        // A family-rank gain that changes neither habitat nor energy source
        // changes the kind itself (plan O2.1); the variation stays inside the
        // order.
        if founds > Rank::Order && gain.habitat.is_none() && gain.energy.is_none() {
            self.gain_in_place(li, k);
            return;
        }
        // The same innovation arising again in a kind of the same way of
        // life and climate joins that kind rather than founding a copy.
        let after = |l: &Lineage| (gain.habitat.map_or(l.habitat, |h| h.0), gain.energy.unwrap_or(l.energy), l.innov | bit(k));
        let (habitat, energy, mask) = after(&self.lineages[li]);
        let t = self.lineages[li].t_opt;
        let twin = (0..self.lineages.len()).find(|&j| {
            let m = &self.lineages[j];
            j != li && m.habitat == habitat && m.energy == energy && m.innov == mask && (m.t_opt - t).abs() <= p.merge_dt_k
        });
        if let Some(j) = twin {
            let founders = self.lineages[li].founder_stats(region, p);
            let m = &mut self.lineages[j];
            if m.pop[region] <= 0.0 {
                m.pop[region] = (p.occupancy * 3.0) as f32;
                m.set_stats(region, founders);
            }
            m.radiation = m.radiation.max(1.0);
            self.origins[k] += 1;
            return;
        }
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
        self.counters.innovation += 1;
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
        let founders = parent.founder_stats(region, p);
        (d.pop, d.rich, d.t_mean, d.t_sd) = {
            let (a, b, c) = Lineage::empty_regions(self.space.len());
            (vec![0.0; self.space.len()], a, b, c)
        };
        d.apart_myr = 0.0;
        d.diverged_myr = 0.0;
        let take = parent.pop[region] * share;
        parent.pop[region] -= take;
        if parent.pop[region] <= 0.0 {
            parent.clear(region);
        }
        d.pop[region] = take;
        d.node = node;
        d.radiation = 0.0;
        // Peripheral populations start adapted to where they split off.
        let t_hi = t_max.max(p.t_min_c);
        d.t_opt = (0.5 * (d.t_opt + local_t) + p.mutation_temp_k * g[0]).clamp(p.t_min_c, t_hi);
        d.set_stats(region, (founders.0, d.t_opt, founders.2));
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
            if (2..=6).contains(&n) {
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

    /// New orders from ranges (life-orders plan O2). Isolation: a range in
    /// separate pieces for `isolation_myr`, where a piece has drifted
    /// `isolation_dt_k` from the main one in thermal optimum, becomes its
    /// own order; pieces that meet again first are one range again.
    /// Divergence: a part of the range whose optimum sits further from the
    /// rest than the species' own spread can hold, for `diverge_myr`.
    pub(super) fn split_ranges(&mut self, p: &EvolutionParams, dt: f64, t_max: f64) {
        let n = self.space.len();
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
                    for j in self.space.adjacent(r) {
                        if comp[j] == u32::MAX && l.pop[j] as f64 > p.occupancy {
                            comp[j] = id;
                            stack.push(j);
                        }
                    }
                }
                pieces.push((mass, cells));
            }
            let total: f64 = pieces.iter().map(|x| x.0).sum();
            pieces.sort_by(|a, b| b.0.total_cmp(&a.0));
            let big = pieces.iter().filter(|x| x.0 >= p.split_min_share * total).count();
            if big < 2 {
                // One range, or one big piece and specks: whole again.
                self.lineages[li].apart_myr = 0.0;
            } else {
                self.lineages[li].apart_myr += dt;
            }
            if big >= 2 && self.lineages[li].apart_myr >= p.isolation_myr {
                let main_t = self.mean_t_mean(li, &pieces[0].1, p);
                let mut cut = false;
                for (mass, cells) in pieces.iter().skip(1) {
                    if *mass < p.split_min_share * total || self.lineages.len() >= p.max_lineages as usize {
                        continue;
                    }
                    if (self.mean_t_mean(li, cells, p) - main_t).abs() < p.isolation_dt_k {
                        continue;
                    }
                    self.split_off(p, li, cells, t_max);
                    self.counters.split += 1;
                    cut = true;
                }
                if cut {
                    self.lineages[li].apart_myr = 0.0;
                }
            }
            self.diverge(p, li, dt, t_max);
        }
    }

    /// Biomass-weighted thermal mean of kind `li` over `cells`.
    fn mean_t_mean(&self, li: usize, cells: &[usize], p: &EvolutionParams) -> f64 {
        let l = &self.lineages[li];
        let (mut sum, mut w) = (0.0, 0.0);
        for &r in cells {
            let m = l.pop[r] as f64 * self.area[r];
            sum += m * l.stats_at(r, p).1;
            w += m;
        }
        if w > 0.0 { sum / w } else { 0.0 }
    }

    /// Divergence within a range: the regions of kind `li` whose thermal
    /// optimum lies further from the kind's mean than `diverge_min_k` or
    /// `diverge_sd_mult` times its spread. When they hold a share of the
    /// kind and have for `diverge_myr`, they become their own order.
    fn diverge(&mut self, p: &EvolutionParams, li: usize, dt: f64, t_max: f64) {
        if self.lineages.len() >= p.max_lineages as usize {
            return;
        }
        let l = &self.lineages[li];
        let (mut sum, mut sd_sum, mut w) = (0.0, 0.0, 0.0);
        for r in 0..l.pop.len() {
            if l.pop[r] as f64 > p.occupancy {
                let m = l.pop[r] as f64 * self.area[r];
                let (_, t, sd) = l.stats_at(r, p);
                sum += m * t;
                sd_sum += m * sd;
                w += m;
            }
        }
        if w <= 0.0 {
            return;
        }
        let (mean, thr) = (sum / w, p.diverge_min_k.max(p.diverge_sd_mult * sd_sum / w));
        let (mut hot, mut cold) = ((0.0, Vec::new()), (0.0, Vec::new()));
        for r in 0..l.pop.len() {
            if l.pop[r] as f64 > p.occupancy {
                let t = l.stats_at(r, p).1;
                let side = if t - mean > thr {
                    &mut hot
                } else if mean - t > thr {
                    &mut cold
                } else {
                    continue;
                };
                side.0 += l.pop[r] as f64 * self.area[r];
                side.1.push(r);
            }
        }
        let side = if hot.0 >= cold.0 { hot } else { cold };
        if side.0 < p.split_min_share * w {
            self.lineages[li].diverged_myr = 0.0;
            return;
        }
        self.lineages[li].diverged_myr += dt;
        if self.lineages[li].diverged_myr >= p.diverge_myr {
            self.lineages[li].diverged_myr = 0.0;
            self.split_off(p, li, &side.1, t_max);
            self.counters.diverge += 1;
        }
    }

    /// Move `cells` of kind `li` to a new kind (its own order), keeping the
    /// species statistics they had.
    fn split_off(&mut self, p: &EvolutionParams, li: usize, cells: &[usize], t_max: f64) {
        let first = self.lineages[li].stats_at(cells[0], p);
        let mut d = self.daughter(p, li, cells[0], 1.0, t_max);
        d.set_stats(cells[0], first);
        for &r in cells {
            let parent = &mut self.lineages[li];
            if parent.pop[r] > 0.0 {
                let st = parent.stats_at(r, p);
                d.pop[r] += parent.pop[r];
                d.set_stats(r, st);
                parent.clear(r);
            }
        }
        self.lineages.push(d);
    }

    /// Kinds that have become copies of each other (same traits, habitat
    /// and energy, thermal optimum within `merge_dt_k`) and touch merge
    /// into the larger: the pieces met again, or gained and lost their way
    /// back to one another. The smaller one's tree node ends.
    pub(super) fn merge_copies(&mut self, p: &EvolutionParams) {
        let count = self.lineages.len();
        let mut gone = vec![false; count];
        for a in 0..count {
            if gone[a] {
                continue;
            }
            for b in (a + 1)..count {
                if gone[b] || gone[a] {
                    continue;
                }
                let (x, y) = (&self.lineages[a], &self.lineages[b]);
                if x.habitat != y.habitat
                    || x.energy != y.energy
                    || x.innov != y.innov
                    || (x.t_opt - y.t_opt).abs() > p.merge_dt_k
                    || !self.touch(a, b, p.occupancy)
                {
                    continue;
                }
                let (win, lose) = if x.biomass >= y.biomass { (a, b) } else { (b, a) };
                self.absorb(win, lose, p);
                gone[lose] = true;
            }
        }
        if gone.iter().any(|&g| g) {
            let now = self.time_myr;
            let mut i = 0;
            let mut ended = Vec::new();
            self.lineages.retain(|l| {
                i += 1;
                if gone[i - 1] {
                    ended.push(l.node);
                }
                !gone[i - 1]
            });
            for node in ended {
                self.tree[node as usize].died_myr = Some(now);
                self.counters.merged += 1;
            }
        }
    }

    /// Whether kinds `a` and `b` share a region or border on each other.
    fn touch(&self, a: usize, b: usize, occupancy: f64) -> bool {
        let (x, y) = (&self.lineages[a], &self.lineages[b]);
        (0..x.pop.len()).any(|r| {
            x.pop[r] as f64 > occupancy && (y.pop[r] as f64 > occupancy || self.space.adjacent(r).any(|j| y.pop[j] as f64 > occupancy))
        })
    }

    /// Fold kind `lose` into `win`: densities add, species statistics mix
    /// by density, species unite (their count adds, less the shared one).
    fn absorb(&mut self, win: usize, lose: usize, p: &EvolutionParams) {
        for r in 0..self.space.len() {
            let (xl, xw) = (self.lineages[lose].pop[r], self.lineages[win].pop[r]);
            if xl <= 0.0 {
                continue;
            }
            let (rl, tl, sl) = self.lineages[lose].stats_at(r, p);
            let w = &mut self.lineages[win];
            if xw <= 0.0 {
                w.pop[r] = xl;
                w.set_stats(r, (rl, tl, sl));
            } else {
                let (rw, tw, sw) = w.stats_at(r, p);
                let (fl, fw) = (xl as f64 / (xl + xw) as f64, xw as f64 / (xl + xw) as f64);
                w.pop[r] = xl + xw;
                w.set_stats(r, (rw + rl - 1.0, fw * tw + fl * tl, fw * sw + fl * sl));
            }
        }
        self.lineages[lose].pop.iter_mut().for_each(|x| *x = 0.0);
        self.recount(win);
    }

    /// Radiation fades; the kind's thermal optimum is the mean of its
    /// regions' (the regions adapt on their own, in `ecology`).
    pub(super) fn adapt(&mut self, p: &EvolutionParams, dt: f64) {
        let decay = (-dt / p.radiation_decay_myr.max(1e-6)).exp_d();
        for l in &mut self.lineages {
            let (mut sum, mut w) = (0.0, 0.0);
            for r in 0..l.pop.len() {
                let x = l.pop[r] as f64;
                if x > 0.0 {
                    let m = x * self.area[r];
                    sum += m * l.stats_at(r, p).1;
                    w += m;
                }
            }
            if w > 0.0 {
                l.t_opt = sum / w;
            }
            l.radiation *= decay;
        }
    }

    pub(super) fn extinguish(&mut self, p: &EvolutionParams) {
        let before = self.lineages.len();
        let now = self.time_myr;
        let dominant = self.lineages.iter().max_by(|a, b| a.biomass.total_cmp(&b.biomass)).map(|l| self.view_of(l));
        let mut lost = Vec::new();
        let mut counters = self.counters;
        self.lineages.retain(|l| {
            let occupied = l.pop.iter().any(|&x| x as f64 > p.occupancy);
            let alive = l.biomass >= p.extinction_biomass && occupied;
            if !alive {
                lost.push(l.node);
                if occupied {
                    counters.died_small += 1;
                } else {
                    counters.died_empty += 1;
                }
            }
            alive
        });
        self.counters = counters;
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
                let text = format!("mass extinction ends the {era}: {died} of {before} orders lost");
                self.event(EventKind::MassExtinction, None, text);
            }
            if gone {
                self.recovery_target = None;
                self.event(EventKind::MassExtinction, None, format!("life is extinct; the {era} is over"));
            }
        }
    }
}
