//! Carrying capacity, niches, dispersal, biomass growth, competition, and
//! physical feedbacks.

use rayon::prelude::*;

use super::Evolution;
use super::types::{Energy, Environment, EvolutionParams, Habitat, LifeTotals, Lineage, RegionEnv, innov::MULTICELLULAR};
use crate::dmath::DetMath;
use crate::geom::{cross, dot, normalize, sub};
use crate::traits::{Effect, Fold, Jumps, Pressure, Signal, Table};

impl Evolution {
    /// Reef-building life per terrain cell, 0–1: the density of shelled
    /// (`Armor`) sea lineages in the cell's region, saturating. The coast
    /// classifier turns it into reef coasts where the water is warm,
    /// shallow and clear.
    pub fn reef_life(&self, p: &EvolutionParams) -> Vec<f64> {
        let mut density = vec![0.0; self.space.len()];
        for l in &self.lineages {
            if l.habitat != Habitat::Sea || self.table().hooks(l.innov) & Effect::Armor.bit() == 0 {
                continue;
            }
            for (d, &x) in density.iter_mut().zip(&l.pop) {
                *d += x as f64;
            }
        }
        let cover: Vec<f64> = density.iter().map(|&d| 1.0 - (-p.reef_cover * d).exp_d()).collect();
        self.owner.iter().map(|&r| cover[r as usize]).collect()
    }

    /// Aggregate the physics onto the regions.
    pub(super) fn update_env(&mut self, env: &Environment) {
        let n = self.space.len();
        let mut sum = vec![RegionEnv::default(); n];
        let mut w = vec![0.0; n];
        let mut land_w = vec![0.0; n];
        let mut sea_w = vec![0.0; n];
        for (i, &o) in self.owner.iter().enumerate() {
            let r = o as usize;
            let a = env.space.area(i);
            let s = &mut sum[r];
            let is_land = env.elevation[i] > env.sea;
            w[r] += a;
            s.temp_c += a * env.temperature_c[i];
            s.precip_m_yr += a * env.precip_m_yr[i];
            s.vent += a * env.vent[i];
            s.ice += a * env.ice_cover[i];
            if is_land {
                s.height_m += a * (env.elevation[i] - env.sea);
                s.land += a;
                land_w[r] += a;
                s.soil_fertility += a * env.soil_fertility[i];
            } else {
                s.depth_m += a * (env.sea - env.elevation[i]);
                sea_w[r] += a;
                s.sea_fertility += a * env.sea_fertility[i];
            }
        }
        let mut vents_from_plumes = vec![0.0; n];
        for &pl in env.plumes {
            vents_from_plumes[self.region_of(pl)] += 0.5;
        }
        for r in 0..n {
            let s = &sum[r];
            let wr = w[r].max(1e-30);
            let z = self.space.sample_pos(r)[2];
            let centre = env.space.locate(self.space.sample_pos(r));
            self.env[r] = RegionEnv {
                land: s.land / wr,
                temp_c: s.temp_c / wr,
                precip_m_yr: s.precip_m_yr / wr,
                soil_fertility: if land_w[r] > 0.0 { s.soil_fertility / land_w[r] } else { 0.0 },
                sea_fertility: if sea_w[r] > 0.0 { s.sea_fertility / sea_w[r] } else { 0.0 },
                vent: ((s.vent / wr) * 8.0 + vents_from_plumes[r]).min(1.0),
                ice: s.ice / wr,
                light: 1.0 - 0.6 * z * z,
                plate: env.plate[centre],
                depth_m: if sea_w[r] > 0.0 { s.depth_m / sea_w[r] } else { 0.0 },
                height_m: if land_w[r] > 0.0 { s.height_m / land_w[r] } else { 0.0 },
            };
        }
        self.derive_realms();
    }

    /// Which realms hold each region's sea and land parts.
    pub(super) fn derive_realms(&mut self) {
        let realms = crate::realms::realms();
        self.realm_sea.clear();
        self.realm_land.clear();
        for e in &self.env {
            let (mut sea, mut land) = (0u16, 0u16);
            for (k, realm) in realms.iter().enumerate() {
                sea |= (realm.holds(e, true) as u16) << k;
                land |= (realm.holds(e, false) as u16) << k;
            }
            self.realm_sea.push(sea);
            self.realm_land.push(land);
        }
    }

    /// Populations ride the crust: each region passes density downstream to
    /// neighbors on the same plate, in proportion to plate speed.
    pub(super) fn ride_plates(&mut self, p: &EvolutionParams, env: &Environment, dt_yr: f64) {
        let n = self.space.len();
        let spacing_m = crate::grid::mean_spacing(&self.space) * env.radius_m;
        let mut moves: Vec<Vec<(u32, f32)>> = vec![Vec::new(); n];
        for r in 0..n {
            let plate = self.env[r].plate as usize;
            let Some(&omega) = env.plate_omega.get(plate) else { continue };
            let x = self.space.sample_pos(r);
            let v = crate::geom::scale(cross(omega, x), env.radius_m);
            for j in self.space.adjacent(r) {
                if self.env[j].plate as usize != plate {
                    continue;
                }
                let d = normalize(sub(self.space.sample_pos(j), x));
                let f = (dot(v, d) * dt_yr / spacing_m).max(0.0);
                if f > 0.0 {
                    moves[r].push((j as u32, f.min(0.5) as f32));
                }
            }
        }
        self.lineages.par_iter_mut().for_each(|l| {
            let mut next = l.pop.clone();
            let mut mix = Mix::new(n);
            for r in 0..n {
                let n0 = l.pop[r];
                if n0 <= 0.0 {
                    continue;
                }
                let own = l.stats_at(r, p);
                let mut stay = n0;
                for &(j, f) in &moves[r] {
                    let m = n0 * f;
                    next[r] -= m;
                    next[j as usize] += m;
                    stay -= m;
                    // The whole community rides along.
                    mix.add(j as usize, m as f64, own);
                }
                mix.add(r, stay.max(0.0) as f64, own);
            }
            for x in &mut next {
                *x = x.max(0.0);
            }
            l.pop = next;
            mix.finish(l, p);
        });
    }

    pub(super) fn disperse(&mut self, p: &EvolutionParams, dt: f64) {
        let space = &self.space;
        self.lineages.par_iter_mut().for_each(|l| {
            let s = (1.0 - (-p.dispersal_per_myr * l.dispersal * dt).exp_d()) as f32;
            let mut next = l.pop.clone();
            let mut mix = Mix::new(space.len());
            for r in 0..space.len() {
                let n0 = l.pop[r];
                if n0 <= 0.0 {
                    continue;
                }
                let nb = space.adjacent(r);
                let out = n0 * s;
                next[r] -= out;
                let each = out / nb.len() as f32;
                mix.add(r, (n0 - out) as f64, l.stats_at(r, p));
                // Founders carry only part of the richness and spread.
                let founders = l.founder_stats(r, p);
                for j in nb {
                    next[j] += each;
                    mix.add(j, each as f64, founders);
                }
            }
            l.pop = next;
            mix.finish(l, p);
        });
        // Long jumps: a few founders far away.
        let count = self.lineages.len();
        for li in 0..count {
            let l = &self.lineages[li];
            let mut rate = p.jump_per_myr * l.dispersal;
            let table = Table { authored: crate::traits::authored(), extra: &self.generated };
            for (k, spec) in table.iter().enumerate() {
                if l.has(k) {
                    match spec.jumps {
                        Jumps::Normal => {}
                        Jumps::Flight => rate *= p.flight_jump_factor,
                        Jumps::Times(x) => rate *= x,
                    }
                }
            }
            if self.rng.f64() >= 1.0 - (-rate * dt).exp_d() {
                continue;
            }
            let Some(from) = self.random_occupied(li, p.occupancy) else { continue };
            let mut r = from;
            let hops = 2 + self.rng.below(p.jump_max_hops.max(2) as usize - 1);
            for _ in 0..hops {
                let nb = self.space.neighbours(r);
                r = nb[self.rng.below(nb.len())].leaf as usize;
            }
            let founders = (p.occupancy * 3.0) as f32;
            let l = &mut self.lineages[li];
            if l.pop[r] < founders {
                if l.pop[r] <= 0.0 {
                    l.set_stats(r, l.founder_stats(from, p));
                }
                l.pop[r] = founders;
            }
        }
    }

    pub(super) fn random_occupied(&mut self, li: usize, occupancy: f64) -> Option<usize> {
        let l = &self.lineages[li];
        let total: f64 = l.pop.iter().map(|&x| x as f64).filter(|&x| x > occupancy).sum();
        if total <= 0.0 {
            return None;
        }
        let mut t = self.rng.f64() * total;
        for (r, &x) in l.pop.iter().enumerate() {
            let x = x as f64;
            if x > occupancy {
                t -= x;
                if t <= 0.0 {
                    return Some(r);
                }
            }
        }
        None
    }

    /// Growth and competition. Returns per-lineage pressure statistics.
    pub(super) fn ecology(&mut self, p: &EvolutionParams, dt: f64, o2: f64, t_max: f64, surface_uv: f64) -> Vec<Pressures> {
        let n = self.space.len();
        let count = self.lineages.len();
        if self.realm_sea.len() != n {
            self.derive_realms();
        }
        // Each region lists its lineages in index order, on its own, in
        // parallel.
        let present: Vec<Vec<u16>> = (0..n)
            .into_par_iter()
            .map(|r| (0..count).filter(|&li| self.lineages[li].pop[r] > 0.0).map(|li| li as u16).collect())
            .collect();
        let phi = 1.0 - (-p.growth_per_myr * dt).exp_d();
        let lineages = &self.lineages;
        let envs = &self.env;
        let wood = &self.wood;
        let undecayed = &self.undecayed;
        let fire = &self.fire;
        let area = &self.area;
        let folds: Vec<Fold> = self.lineages.iter().map(|l| self.fold(p, l)).collect();
        let folds = &folds;
        // How much of a resource two kinds of one guild (habitat and energy
        // source) share has a part that depends only on the pair: the water
        // niche and the kind's own overlap channel. The thermal part is local
        // (below). Row `a`, column `b`; each entry on its own, in parallel.
        let s = p.shared_resource.clamp(0.0, 1.0);
        let mut pair = vec![0.0f64; count * count];
        if count > 0 {
            pair.par_chunks_mut(count).enumerate().for_each(|(a, row)| {
                let l = &lineages[a];
                for (b, c) in row.iter_mut().enumerate() {
                    let m = &lineages[b];
                    if m.habitat == l.habitat && m.energy == l.energy {
                        // A narrower niche (the overlap channel) shares less
                        // with the rest of its guild.
                        *c = if a == b { 1.0 } else { water_overlap(l, m) * folds[a].overlap };
                    }
                }
            });
        }
        let pair = &pair;
        // Each kind's tier and the realms that admit it, and which realms
        // are preferred (the ones its traits open) and most specific.
        let realm_list = crate::realms::realms();
        let tier_list = crate::realms::tiers();
        let meta: Vec<(usize, u16, u16)> = lineages
            .iter()
            .map(|l| {
                let tier = crate::realms::tier_of(l.energy, l.innov, l.size);
                let (mut access, mut prefer) = (0u16, 0u16);
                for (k, realm) in realm_list.iter().enumerate() {
                    if realm.admits(l.innov) && realm.tiers.contains(&tier) {
                        access |= 1 << k;
                        if realm.bounds.is_empty() {
                            prefer |= 1 << k;
                        }
                    }
                }
                (tier, access, prefer)
            })
            .collect();
        let meta = &meta;
        let realm_order: Vec<usize> = {
            let mut o: Vec<usize> = (0..realm_list.len()).collect();
            o.sort_by_key(|&k| std::cmp::Reverse(realm_list[k].bounds.len()));
            o
        };
        let realm_order = &realm_order;
        let realm_sea = &self.realm_sea;
        let realm_land = &self.realm_land;
        let ntier = tier_list.len();
        let mean_area = 4.0 * std::f64::consts::PI / n.max(1) as f64;
        let t_hi = t_max.max(p.t_min_c);
        // Per region: (lineage, new density, pressure sample).
        type Cell = (u16, f32, Sample, [f32; 3]);
        let results: Vec<Vec<Cell>> = present
            .par_iter()
            .enumerate()
            .map(|(r, list)| {
                let e = &envs[r];
                let (mut prod, mut het) = ([0.0f64; 2], [0.0f64; 2]);
                for &li in list {
                    let l = &lineages[li as usize];
                    let x = l.pop[r] as f64;
                    match l.energy {
                        Energy::Hetero => het[l.habitat as usize] += x,
                        _ => prod[l.habitat as usize] += x,
                    }
                }
                // Dryness depends only on the region.
                let arid = (-e.precip_m_yr / p.land_water_m_yr.max(1e-6)).exp_d();
                let local = Local { wood: wood[r], undecayed: undecayed[r], fire: fire.get(r).copied().unwrap_or(0.0) };
                // Slots: each kind sits in one (realm, tier) group here, and
                // groups over their slots compete harder.
                let group: Vec<Option<usize>> = list
                    .iter()
                    .map(|&li| {
                        let (tier, access, prefer) = meta[li as usize];
                        let held = if lineages[li as usize].habitat == Habitat::Sea { realm_sea[r] } else { realm_land[r] };
                        let cand = held & access;
                        let cand = if cand & prefer != 0 { cand & prefer } else { cand };
                        realm_order.iter().find(|&&k| cand >> k & 1 != 0).map(|&k| k * ntier + tier)
                    })
                    .collect();
                let mut crowd_in = vec![0u16; realm_list.len() * ntier];
                for g in group.iter().flatten() {
                    crowd_in[*g] += 1;
                }
                let excess = |g: Option<usize>| match g {
                    Some(g) => {
                        let slots = (tier_list[g % ntier].slots_base * p.slots_scale).max(1.0);
                        (crowd_in[g] as f64 / slots - 1.0).max(0.0)
                    }
                    None => 0.0,
                };
                // Each kind's species here: count, thermal mean and spread.
                let niche: Vec<(f64, f64, f64)> = list.iter().map(|&li| lineages[li as usize].stats_at(r, p)).collect();
                let k: Vec<f64> = list
                    .iter()
                    .zip(&niche)
                    .map(|(&li, &(_, tm, sd))| {
                        capacity(p, &lineages[li as usize], &folds[li as usize], e, o2, t_max, surface_uv, prod, het, local, (tm, sd))
                    })
                    .collect();
                list.iter()
                    .enumerate()
                    .map(|(a, &li)| {
                        let l = &lineages[li as usize];
                        let f = &folds[li as usize];
                        let mut demand = 0.0;
                        let row = &pair[li as usize * count..(li as usize + 1) * count];
                        let (_, ta, sa) = niche[a];
                        let va = l.t_tol * l.t_tol + sa * sa;
                        let harsh = 1.0 + p.slot_harshness * excess(group[a]);
                        for (b, &lj) in list.iter().enumerate() {
                            let m = &lineages[lj as usize];
                            if m.habitat == l.habitat && m.energy == l.energy {
                                let (_, tb, sb) = niche[b];
                                let d = ta - tb;
                                let s2 = va + m.t_tol * m.t_tol + sb * sb;
                                let thermal = (-d * d / (2.0 * s2.max(1e-9))).exp_d();
                                let mut share = s + (1.0 - s) * thermal * row[lj as usize];
                                if b != a {
                                    // Other ways of life share less; a crowded
                                    // group presses the others harder.
                                    let differ = (l.innov ^ m.innov).count_ones() as f64;
                                    share *= (p.way_floor + (1.0 - p.way_floor) * (-p.way_of_life_k * differ).exp_d()) * harsh;
                                }
                                demand += share * m.pop[r] as f64;
                            }
                        }
                        let x = l.pop[r] as f64;
                        let ratio = (k[a] / demand.max(1e-12)).clamp(1e-3, 1e3);
                        let mut next = x * ratio.powf_d(phi);
                        // Disease spreads best through a dominant host.
                        let total = prod[l.habitat as usize] + het[l.habitat as usize];
                        let dominance = if total > 0.0 { (x / total).min(1.0) } else { 0.0 };
                        if p.disease_per_myr > 0.0 && total > 0.0 {
                            next *= (-p.disease_per_myr * f.disease * dt * dominance.powf_d(p.disease_exponent)).exp_d();
                        }
                        if next < p.occupancy * 0.01 {
                            next = 0.0;
                        }
                        let crowd = if demand > 0.0 { 1.0 - x / demand } else { 0.0 };
                        let t = e.temp_for(l.habitat, p);
                        let w = area[r] * x;
                        let share = |h: usize| if prod[h] + het[h] > 0.0 { het[h] / (prod[h] + het[h]) } else { 0.0 };
                        let sample = Sample {
                            w,
                            wood: undecayed[r],
                            fire: fire.get(r).copied().unwrap_or(0.0),
                            temp: t,
                            crowd,
                            cold: ((5.0 - t) / 15.0).max(0.0),
                            heat: ((t - 28.0) / 10.0).max(0.0),
                            arid,
                            infertile: 1.0
                                - if l.habitat == Habitat::Land { e.soil_fertility } else { e.sea_fertility },
                            coast: (2.0 * e.land.min(1.0 - e.land)).clamp(0.0, 1.0),
                            ice: e.ice,
                            predation: share(l.habitat as usize),
                            dark: 1.0 - e.light,
                            vent: e.vent,
                            dominance,
                        };
                        // Species: richness grows towards what the region holds at
                        // the new density (species–area), and falls back to it;
                        // their spread follows richness; the local optimum tracks
                        // the local temperature, faster the wider the spread.
                        let (rich, tm, sd) = niche[a];
                        let (rich2, tm2, sd2) = if next > 0.0 {
                            // What the region holds at the density now (a hit
                            // that thinned the kind shows here) and as it grows.
                            let cap_now = 1.0 + p.rich_per_density * (area[r] / mean_area * x).powf_d(p.rich_area_exp);
                            let cap_rich = 1.0 + p.rich_per_density * (area[r] / mean_area * next).powf_d(p.rich_area_exp);
                            let gens = 10f64.powf_d(-p.size_speciation_exponent * l.size.max(0.0));
                            let g = p.speciation_per_myr * f.speciation * (1.0 + p.radiation_boost * l.radiation) * gens;
                            let rich2 = if rich < cap_rich {
                                let room = (1.0 - (rich - 1.0) / (cap_rich - 1.0).max(1e-9)).max(0.0);
                                (rich + rich * g * dt * room).min(cap_rich)
                            } else {
                                rich + (cap_rich - rich) * (1.0 - (-p.rich_loss_per_myr * dt).exp_d())
                            }
                            // Species the density now can't hold are gone at once
                            // (a bottleneck costs species); regrowth takes Myr.
                            .min(cap_now)
                            .max(1.0);
                            let sd_target = p.spread_min_k + p.spread_per_ln_rich * rich2.ln_d();
                            let sd2 = sd + (sd_target - sd) * (1.0 - (-p.spread_relax_per_myr * dt).exp_d());
                            let q = sd2 / p.adapt_ref_spread_k.max(1e-9);
                            let rate = 1.0 - (-p.adaptation_per_myr * (p.adapt_floor + q * q) * dt).exp_d();
                            (rich2, (tm + (t - tm) * rate).clamp(p.t_min_c, t_hi), sd2)
                        } else {
                            (0.0, 0.0, 0.0)
                        };
                        (li, next as f32, sample, [rich2 as f32, tm2 as f32, sd2 as f32])
                    })
                    .collect()
            })
            .collect();
        let mut stats = vec![Pressures::default(); count];
        for (r, list) in results.into_iter().enumerate() {
            for (li, x, s, [rich, tm, sd]) in list {
                let l = &mut self.lineages[li as usize];
                l.pop[r] = x;
                (l.rich[r], l.t_mean[r], l.t_sd[r]) = (rich, tm, sd);
                stats[li as usize].add(&s);
            }
        }
        for (l, s) in self.lineages.iter_mut().zip(&mut stats) {
            l.biomass = l.pop.iter().zip(area).map(|(&x, &a)| x as f64 * a).sum::<f64>() / (4.0 * std::f64::consts::PI);
            s.finish();
        }
        stats
    }

    /// Life's footprint on the physics, per region and globally.
    pub(super) fn feedbacks(&mut self, p: &EvolutionParams) {
        let n = self.space.len();
        let (mut cover, mut rock, mut burrow, mut albedo) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
        let (mut wood, mut decomposers) = (vec![0.0; n], vec![0.0; n]);
        let mut t = LifeTotals::default();
        let total_area = 4.0 * std::f64::consts::PI;
        for l in &self.lineages {
            let f = self.fold(p, l);
            let has = |e: Effect| f.has(e);
            let photo = l.energy == Energy::Photo;
            let land = l.habitat == Habitat::Land;
            for r in 0..n {
                let x = l.pop[r] as f64;
                if x <= 0.0 {
                    continue;
                }
                let a = self.area[r] / total_area;
                t.biomass += x * a;
                if land {
                    t.land_biomass += x * a;
                    if photo {
                        cover[r] += x * if has(Effect::Rooted) { 1.0 } else { p.mat_yield };
                    }
                    if has(Effect::RockMining) {
                        rock[r] += x;
                    }
                    if photo && has(Effect::Canopy) {
                        wood[r] += x;
                    }
                    if has(Effect::WoodEating) {
                        decomposers[r] += x;
                    }
                    if has(Effect::NicheConstruction) {
                        t.tool_users += x * a;
                    }
                }
                if photo {
                    albedo[r] += x * l.pigment;
                    if has(Effect::Oxygenic) {
                        t.oxygenic += x * a;
                    }
                }
                if has(Effect::AnoxicEnergy) {
                    t.methanogens += x * a;
                }
                if !land && has(Effect::Armor) {
                    t.shells += x * a;
                }
                if has(Effect::Burrowing) {
                    burrow[r] += x;
                }
                // Channel footprints, beside the hooks' own.
                if f.weathering != 0.0 && land {
                    rock[r] += x * f.weathering;
                }
                if f.bioturbation != 0.0 {
                    burrow[r] += x * f.bioturbation;
                }
                if f.carbonate != 0.0 && !land {
                    t.shells += x * a * f.carbonate;
                }
                if f.cover != 0.0 && land {
                    cover[r] += x * f.cover;
                }
                if f.albedo != 0.0 {
                    albedo[r] += x * f.albedo;
                }
                if f.methane != 0.0 {
                    t.methanogens += x * a * f.methane;
                }
            }
        }
        for r in 0..n {
            let land = self.env[r].land.max(p.cover_land_floor);
            cover[r] = 1.0 - (-p.cover_per_density * cover[r].max(0.0) / land).exp_d();
            rock[r] = 1.0 - (-2.0 * rock[r].max(0.0) / land).exp_d();
            burrow[r] = 1.0 - (-2.0 * burrow[r].max(0.0)).exp_d();
            albedo[r] = (p.pigment_albedo * albedo[r]).clamp(-0.2, 0.2);
        }
        // Wood nobody can digest is buried: coal.
        let mut undecayed = vec![0.0; n];
        for r in 0..n {
            if wood[r] > 0.0 {
                let left = (-p.decay_strength * decomposers[r] / wood[r].max(1e-9)).exp_d();
                undecayed[r] = left;
                let a = self.area[r] / total_area;
                t.wood += wood[r] * a;
                t.coal += wood[r] * left * a;
            }
        }
        self.wood = wood;
        self.undecayed = undecayed;
        let tiers = crate::realms::tiers().len();
        self.tier_first_myr.resize(tiers, None);
        for l in &self.lineages {
            let slot = &mut self.tier_first_myr[crate::realms::tier_of(l.energy, l.innov, l.size)];
            slot.get_or_insert(self.time_myr);
        }
        t.alive = self.lineages.len();
        t.ways = super::sameness::ways_of_life(self.lineages.iter()) as u32;
        t.species = self.lineages.iter().map(|l| l.species(p)).sum();
        t.discovered = self.discovered.count_ones();
        t.shells = t.shells.max(0.0);
        t.methanogens = t.methanogens.max(0.0);
        self.cover = cover;
        self.rock = rock;
        self.burrow = burrow;
        self.albedo = albedo;
        self.totals = t;
    }
}

/// Mass-weighted mixing of species statistics where populations move.
struct Mix {
    mass: Vec<f64>,
    rich: Vec<f64>,
    t: Vec<f64>,
    sd: Vec<f64>,
}

impl Mix {
    fn new(n: usize) -> Self {
        Mix { mass: vec![0.0; n], rich: vec![0.0; n], t: vec![0.0; n], sd: vec![0.0; n] }
    }

    fn add(&mut self, r: usize, mass: f64, (rich, t, sd): (f64, f64, f64)) {
        if mass <= 0.0 {
            return;
        }
        self.mass[r] += mass;
        self.rich[r] += mass * rich;
        self.t[r] += mass * t;
        self.sd[r] += mass * sd;
    }

    /// Write the mixed statistics into every region where `l` now lives.
    fn finish(&self, l: &mut Lineage, p: &EvolutionParams) {
        for r in 0..self.mass.len() {
            if l.pop[r] <= 0.0 {
                l.rich[r] = 0.0;
                l.t_mean[r] = 0.0;
                l.t_sd[r] = 0.0;
            } else if self.mass[r] > 0.0 {
                let w = 1.0 / self.mass[r];
                l.set_stats(r, ((self.rich[r] * w).max(1.0), self.t[r] * w, self.sd[r] * w));
            } else {
                let own = l.stats_at(r, p);
                l.set_stats(r, own);
            }
        }
    }
}

/// Per-region state besides `RegionEnv` that capacity reads: wood
/// density, its undecayed share, and wildfire activity.
#[derive(Clone, Copy, Default)]
pub(super) struct Local {
    pub(super) wood: f64,
    pub(super) undecayed: f64,
    pub(super) fire: f64,
}

/// A pressure signal's value in one region, for capacity channels that
/// scale with it. The formulas are the ones `ecology` samples.
#[allow(clippy::too_many_arguments)]
fn regional_signal(x: Signal, p: &EvolutionParams, l: &Lineage, e: &RegionEnv, o2_ratio: f64, prod: [f64; 2], het: [f64; 2], local: Local) -> f64 {
    let h = l.habitat as usize;
    let t = e.temp_for(l.habitat, p);
    match x {
        Signal::Cold => ((5.0 - t) / 15.0).max(0.0),
        Signal::Heat => ((t - 28.0) / 10.0).max(0.0),
        Signal::Arid => (-e.precip_m_yr / p.land_water_m_yr.max(1e-6)).exp_d(),
        Signal::Infertile => 1.0 - if l.habitat == Habitat::Land { e.soil_fertility } else { e.sea_fertility },
        Signal::Coast => (2.0 * e.land.min(1.0 - e.land)).clamp(0.0, 1.0),
        Signal::Ice => e.ice,
        Signal::Predation => {
            if prod[h] + het[h] > 0.0 {
                het[h] / (prod[h] + het[h])
            } else {
                0.0
            }
        }
        Signal::Wood => local.undecayed,
        Signal::Fire => local.fire,
        Signal::Oxygen => o2_ratio,
        Signal::Anoxia => 1.0 - o2_ratio,
        Signal::Dark => 1.0 - e.light,
        Signal::Vent => e.vent,
        Signal::Crowd | Signal::Dominance => 0.0,
    }
}

/// UV tolerance (`0.0..=1.0`) derived from existing lineage traits:
/// screening pigment (dark melanin-like or reflective coat), mineral armor,
/// and burrowing shelter below the surface.
pub fn uv_tolerance(l: &Lineage, f: &Fold) -> f64 {
    let mut tol = l.pigment.abs().clamp(0.0, 1.0) * 0.65;
    if f.has(Effect::Armor) {
        tol += 0.25;
    }
    if f.has(Effect::Burrowing) {
        tol += 0.25;
    }
    tol.clamp(0.0, 1.0)
}

/// Capacity multiplier (`0.1..=1.0`) from surface biologically effective UV
/// flux relative to modern Earth (`~1.0`).
///
/// - In the sea ([`Habitat::Sea`]), water shields life from UV, returning `1.0`.
/// - At modern-Earth or lower UV (`surface_uv <= 1.0`), returns `1.0`.
/// - On bare land ([`Habitat::Land`]) under excess UV, stress attenuates
///   exponentially using [`DetMath::exp_d`]; higher `uv_tolerance` (`0..=1`)
///   strongly mitigates the penalty.
/// - Non-finite inputs return `1.0`; result is clamped to `[0.1, 1.0]`.
pub fn uv_stress_multiplier(surface_uv: f64, uv_tolerance: f64, habitat: Habitat) -> f64 {
    if habitat == Habitat::Sea || !surface_uv.is_finite() || surface_uv <= 1.0 {
        return 1.0;
    }
    let excess = surface_uv - 1.0;
    let tol = if uv_tolerance.is_finite() { uv_tolerance.clamp(0.0, 1.0) } else { 0.0 };
    // Bare land exposure sensitivity: at anoxic ~10× modern UV, tol=0 hits the
    // 0.1 floor while tol=1 retains ~0.62 capacity.
    let effective_excess = excess * (1.0 - 0.85 * tol);
    (-0.35 * effective_excess).exp_d().clamp(0.1, 1.0)
}

/// Carrying capacity of lineage `l` in a region with producer and consumer
/// densities `prod`, `het` (by habitat). `niche` is the thermal mean and
/// spread (K) of the kind's species in this region.
#[allow(clippy::too_many_arguments)]
pub(super) fn capacity(
    p: &EvolutionParams,
    l: &Lineage,
    f: &Fold,
    e: &RegionEnv,
    o2: f64,
    t_max: f64,
    surface_uv: f64,
    prod: [f64; 2],
    het: [f64; 2],
    local: Local,
    niche: (f64, f64),
) -> f64 {
    let h = l.habitat as usize;
    let wood = local.wood;
    let has = |e: Effect| f.has(e);
    let room = match l.habitat {
        Habitat::Sea => 1.0 - e.land,
        Habitat::Land => e.land,
    };
    if room <= 1e-6 {
        return 0.0;
    }
    // No liquid water, no life.
    let temp = e.temp_for(l.habitat, p);
    if temp < p.t_min_c || temp > t_max {
        return 0.0;
    }
    let water = match l.habitat {
        Habitat::Sea => 1.0,
        Habitat::Land => 1.0 - (-e.precip_m_yr / (p.land_water_m_yr * l.water_need).max(1e-6)).exp_d(),
    };
    let fert = match l.habitat {
        Habitat::Sea => e.sea_fertility,
        Habitat::Land => e.soil_fertility,
    };
    let o2_ratio = (o2 / 0.21).min(1.0);
    let anoxia = 1.0 - o2_ratio;
    let resource = match l.energy {
        Energy::Chemo => {
            let vent = if l.habitat == Habitat::Sea { p.vent_energy * e.vent } else { 0.0 };
            let methane = if has(Effect::AnoxicEnergy) { p.methanogen_energy * anoxia } else { 0.0 };
            vent + p.rock_energy * (p.rock_floor + fert) + methane
        }
        Energy::Photo => {
            let ice = if has(Effect::IceAlgae) { p.dark_ice_shading } else { p.ice_shading };
            let mut y = e.light * (p.photo_floor + fert) * water * (1.0 - ice * e.ice);
            if has(Effect::Oxygenic) {
                // Oxygen competes with CO2 at the carbon-fixing enzyme.
                y *= p.oxygenic_gain / (1.0 + f.photorespiration * o2 / p.photorespiration_bar.max(1e-9));
            }
            if l.habitat == Habitat::Land {
                y *= (-f.fire_loss * (o2 - p.fire_o2_bar).max(0.0) / p.fire_scale_bar.max(1e-9)).exp_d();
            }
            if l.habitat == Habitat::Land && !has(Effect::Rooted) {
                y *= p.mat_yield;
            }
            if l.habitat == Habitat::Land && has(Effect::Canopy) {
                y *= p.lignin_gain;
            }
            y
        }
        Energy::Hetero => {
            let breath = if has(Effect::Respiration) { 1.0 + p.respiration_gain * o2_ratio } else { 1.0 };
            let soil = if has(Effect::Burrowing) { p.burrow_food } else { 1.0 };
            // Decomposers that can break down lignin also eat wood.
            let rot = if l.habitat == Habitat::Land && has(Effect::WoodEating) { p.wood_food * wood } else { 0.0 };
            let sight = if has(Effect::Vision) { p.vision_hunt } else { 1.0 };
            p.trophic_efficiency * (prod[h] + rot) * breath * soil * sight * f.hunting
        }
    };
    let rock = if has(Effect::RockMining) { 1.0 + p.rock_mining * (1.0 - fert) } else { 1.0 };
    // Thermal fit; antifreeze widens the cold side.
    let dt = temp - niche.0;
    let mut tol = if dt < 0.0 && has(Effect::ColdTolerance) { l.t_tol * p.antifreeze_tolerance } else { l.t_tol };
    // Warm blood: the body holds its own temperature, on both sides.
    if has(Effect::Endothermy) {
        tol *= p.endotherm_tolerance;
    }
    // Channels widen one side of the niche.
    tol *= if dt < 0.0 { f.cold_tolerance } else { f.heat_tolerance };
    // The kind's species spread over `niche.1` K: the community fits a
    // wider band, and pays for it like a generalist.
    let tol_eff = (tol * tol + niche.1 * niche.1).sqrt();
    let wide = (l.t_tol * l.t_tol + niche.1 * niche.1).sqrt();
    let thermal = (-0.5 * (dt / tol_eff).powi(2)).exp_d()
        * (p.reference_tolerance_k / wide.max(1e-6)).powf_d(p.generalist_cost).min(1.5);
    let poison = if has(Effect::Respiration) { 1.0 } else { 1.0 / (1.0 + o2 / p.o2_poison_bar.max(1e-9)) };
    let complex = if has(Effect::Complex) { p.complex_gain * (o2 / p.complex_o2_bar.max(1e-9)).min(1.0) } else { 1.0 };
    let eaten = if l.energy != Energy::Hetero && prod[h] + het[h] > 0.0 {
        let mut defense = if has(Effect::Armor) { p.shell_defense } else { 1.0 };
        if has(Effect::Vision) {
            defense *= p.vision_defense;
        }
        1.0 - p.predation * defense * f.predation * het[h] / (prod[h] + het[h])
    } else {
        1.0
    };
    let upkeep = f.upkeep;
    let form = if l.converged.is_some() { 1.0 + p.attractor_bonus } else { 1.0 };
    let tools = if has(Effect::NicheConstruction) { p.tool_gain } else { 1.0 };
    let social = if has(Effect::Cooperation) { p.social_gain } else { 1.0 };
    // Many-celled bodies bigger than the air can feed with oxygen struggle:
    // each order of magnitude past the cap costs a factor e. (Single cells
    // don't depend on oxygen reaching tissues.)
    let oversize = if l.has(MULTICELLULAR) {
        let size_cap = p.size_cap_log_kg + p.size_o2_slope * (o2 / 0.21).max(1e-6).log10_d() + f.size_cap;
        (-(l.size - size_cap).max(0.0)).exp_d()
    } else {
        1.0
    };
    let culture = if has(Effect::Culture) { p.culture_gain } else { 1.0 };
    let hearth = if has(Effect::FireMaking) { p.fire_use_gain } else { 1.0 };
    // High surface UV stresses bare-land life until ozone builds up or
    // lineages evolve screening/shelter traits; gated at >1.05 so modern-Earth
    // worlds (~1.0) are unchanged.
    let uv = if surface_uv > 1.05 {
        uv_stress_multiplier(surface_uv, uv_tolerance(l, f), l.habitat)
    } else {
        1.0
    };
    let base = tools * social * culture * hearth * oversize * resource * rock * thermal * poison * complex * eaten * upkeep * form * room * uv;
    // Channel capacity: a constant factor, and terms that scale with where
    // it lives (nitrogen fixers gain most on poor ground).
    let mut chan = f.capacity;
    for &(x, k) in &f.cap {
        chan *= 1.0 + k * regional_signal(x, p, l, e, o2_ratio, prod, het, local);
    }
    (base * chan).max(0.0)
}

/// Niche overlap that does not depend on the place: the water need.
fn water_overlap(a: &Lineage, b: &Lineage) -> f64 {
    let water = (a.water_need.ln_d() - b.water_need.ln_d()).abs();
    (-0.5 * water).exp_d()
}

/// Per-region sample for a lineage's pressure statistics.
#[derive(Clone, Copy, Default)]
struct Sample {
    w: f64,
    wood: f64,
    fire: f64,
    temp: f64,
    crowd: f64,
    cold: f64,
    heat: f64,
    arid: f64,
    infertile: f64,
    coast: f64,
    ice: f64,
    predation: f64,
    dark: f64,
    vent: f64,
    dominance: f64,
}

/// Biomass-weighted pressures across a lineage's range.
#[derive(Clone, Copy, Default)]
pub(super) struct Pressures {
    pub(super) w: f64,
    pub(super) wood: f64,
    pub(super) fire: f64,
    pub(super) temp: f64,
    pub(super) crowd: f64,
    pub(super) cold: f64,
    pub(super) heat: f64,
    pub(super) arid: f64,
    pub(super) infertile: f64,
    pub(super) coast: f64,
    pub(super) ice: f64,
    pub(super) predation: f64,
    pub(super) dark: f64,
    pub(super) vent: f64,
    pub(super) dominance: f64,
}

impl Pressures {
    fn add(&mut self, s: &Sample) {
        let w = s.w;
        self.w += w;
        self.wood += w * s.wood;
        self.fire += w * s.fire;
        self.temp += w * s.temp;
        self.crowd += w * s.crowd;
        self.cold += w * s.cold;
        self.heat += w * s.heat;
        self.arid += w * s.arid;
        self.infertile += w * s.infertile;
        self.coast += w * s.coast;
        self.ice += w * s.ice;
        self.predation += w * s.predation;
        self.dark += w * s.dark;
        self.vent += w * s.vent;
        self.dominance += w * s.dominance;
    }

    fn finish(&mut self) {
        if self.w <= 0.0 {
            return;
        }
        let w = self.w;
        for x in [
            &mut self.temp,
            &mut self.wood,
            &mut self.fire,
            &mut self.crowd,
            &mut self.cold,
            &mut self.heat,
            &mut self.arid,
            &mut self.infertile,
            &mut self.coast,
            &mut self.ice,
            &mut self.predation,
            &mut self.dark,
            &mut self.vent,
            &mut self.dominance,
        ] {
            *x /= w;
        }
    }
}

/// How strongly a lineage is pushed toward an innovation (0 if it can't
/// evolve it): `times × (bias + Σ weight·signal) × scale`, evaluated in
/// that order.
pub(super) fn pressure_on(pr: &Pressure, l: &Lineage, s: &Pressures, o2: f64, o2_ratio: f64, p: &EvolutionParams) -> f64 {
    let g = &pr.gate;
    let open = g.habitat.is_none_or(|h| l.habitat == h)
        && g.energy.is_none_or(|e| l.energy == e)
        && g.not_energy.is_none_or(|e| l.energy != e)
        && l.innov & g.has == g.has
        && l.innov & g.lacks == 0
        && (!g.complex_o2 || o2 > p.complex_o2_bar);
    if !open {
        return 0.0;
    }
    let signal = |x: Signal| match x {
        Signal::Crowd => s.crowd,
        Signal::Cold => s.cold,
        Signal::Heat => s.heat,
        Signal::Arid => s.arid,
        Signal::Infertile => s.infertile,
        Signal::Coast => s.coast,
        Signal::Ice => s.ice,
        Signal::Predation => s.predation,
        Signal::Wood => s.wood,
        Signal::Fire => s.fire,
        Signal::Oxygen => o2_ratio,
        Signal::Anoxia => 1.0 - o2_ratio,
        Signal::Dark => s.dark,
        Signal::Vent => s.vent,
        Signal::Dominance => s.dominance,
    };
    let mut inner = pr.bias;
    for &(x, w) in &pr.terms {
        inner += w * signal(x);
    }
    let times = pr.times.map_or(1.0, signal);
    times * inner * pr.scale
}
