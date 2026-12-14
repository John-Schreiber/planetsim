//! Flow routing, implicit stream-power incision, sediment transport, slope
//! limits, and closed-lake evaporation.

use rayon::prelude::*;

use super::super::MaterialId;
use super::super::grid::route;
use super::regolith::RegMix;
use super::{Patch, PatchParams};
use crate::dmath::DetMath;

impl Patch {
    /// Route drainage (with optional karst sinks/springs) every `reroute_every` steps.
    pub(super) fn route_step(&mut self, p: &PatchParams, area: f64) {
        if self.since_route >= p.reroute_every.max(1) - 1 {
            let mut runoff: Vec<f64> = self.runoff.iter().map(|r| r * area).collect();
            // Karst takes water underground at sinks and gives it back at
            // springs (C2).
            let karst = self.karst.as_mut().map(|k| k.routing(&self.g, &self.h, &self.is_base, &mut runoff, &self.outlets, &self.inflows, &self.flow.q));
            let (outlets, inflows) = karst.as_ref().map_or((&self.outlets[..], &self.inflows[..]), |(o, i)| (&o[..], &i[..]));
            route(&self.g, &self.h, outlets, &runoff, inflows, &mut self.flow);
            self.since_route = 0;
        } else {
            self.since_route += 1;
        }
    }

    /// Each cell's incision coefficient on its own, in parallel; only the
    /// implicit update below must run in stack order.
    pub(super) fn incision_coef(&self, p: &PatchParams, top: &[MaterialId], dt: f64) -> Vec<f64> {
        let f = &self.flow;
        (0..self.h.len())
            .into_par_iter()
            .map(|i| p.k0 * self.erodibility(i, top[i]) * dt * f.q[i].powf_d(p.m) / f.dist[i])
            .collect()
    }

    /// Implicit stream-power incision, receivers first.
    pub(super) fn incise_step(&mut self, stack: &[u32], coef: &[f64], transport: bool, area: f64) {
        let n2 = self.h.len();
        if transport {
            self.cut_reg.clear();
            self.cut_reg.resize(n2, 0.0);
            self.cut_rock.clear();
            self.cut_rock.resize(n2, 0.0);
        }
        for &i in stack {
            let i = i as usize;
            let f = &self.flow;
            let r = f.rec[i] as usize;
            if r == i || f.filled[i] > self.h[i] + 1e-3 {
                continue;
            }
            let base = if f.filled[r] > self.h[r] + 1e-3 { f.filled[r] } else { self.h[r] };
            if self.h[i] <= base {
                continue;
            }
            let c = coef[i];
            let new = (self.h[i] + c * base) / (1.0 + c);
            let (a, b) = self.take(i, self.h[i] - new);
            if transport {
                (self.cut_reg[i], self.cut_rock[i]) = (a * area, b * area);
            }
        }
    }

    /// Highest a cell may stand above a neighbour `d` away at `low`: the
    /// slope between needs Σ dz / Sc of horizontal room, layer by layer;
    /// its regolith holds only up to the angle of repose.
    fn max_rise(&self, i: usize, low: f64, d: f64, cur: f64) -> f64 {
        let rock_top = self.rock_top(i);
        let (mut z, mut run) = (low, 0.0);
        const DZ: f64 = 5.0;
        while z < cur {
            let mid = z + 0.5 * DZ;
            let sc = if mid > rock_top { self.params.repose } else { self.rock_at(i, mid).props().sc };
            if run + DZ / sc >= d {
                return z + (d - run) * sc;
            }
            run += DZ / sc;
            z += DZ;
        }
        cur
    }

    /// Slope limits through the layers, low cells first. What fails falls to
    /// the lowest neighbour as talus.
    pub(super) fn slope_limits_step(&mut self, stack: &[u32], top: &[MaterialId], p: &PatchParams) {
        for &i in stack {
            let i = i as usize;
            if self.is_base[i] {
                continue;
            }
            let (mut lo, mut ld, mut jlo) = (f64::INFINITY, 1.0, i);
            for (j, d) in self.g.nbrs(i) {
                if self.h[j] < lo {
                    (lo, ld, jlo) = (self.h[j], d, j);
                }
            }
            if self.h[i] - lo > 0.3 * ld {
                let new = self.max_rise(i, lo, ld, self.h[i]);
                if new < self.h[i] {
                    let (a, b) = self.take(i, self.h[i] - new);
                    if p.regolith {
                        // At most half the drop, so the pile can't stand
                        // above the cell it fell from.
                        let m = self.shed_mix(i, a, b, top[i]);
                        let amount = (a + b).min(0.5 * (self.h[i] - self.h[jlo]).max(0.0));
                        self.drop_on(jlo, amount, &m);
                    }
                }
            }
        }
    }

    /// Carry sediment down the drainage, donors first: each cell adds what
    /// it eroded to what came in, drops the excess over its capacity
    /// (`sed_kc` × discharge × slope), never higher
    /// than the lowest cell draining into it, and passes the rest on.
    pub(super) fn transport(&mut self, stack: &[u32], top: &[MaterialId], dt: f64) {
        let area = self.g.dx * self.g.dx;
        let (kc, settle) = (self.params.sed_kc, self.params.sed_settle);
        // The load starts as the talus that fell in last step; `load` is
        // emptied for this step's falls.
        let mut qs = std::mem::take(&mut self.load);
        let mut qmix = std::mem::take(&mut self.qmix);
        std::mem::swap(&mut qmix, &mut self.load_mix);
        self.load.resize(qs.len(), 0.0);
        self.load_mix.clear();
        self.load_mix.resize(qs.len(), RegMix::default());
        for &i in stack.iter().rev() {
            let i = i as usize;
            let (cr, ck) = (self.cut_reg[i], self.cut_rock[i]);
            if cr > 0.0 {
                qmix[i].blend(qs[i], &self.mix[i], cr);
            }
            qs[i] += cr;
            if ck > 0.0 {
                qmix[i].blend(qs[i], &RegMix::weathered(top[i]), ck);
            }
            qs[i] += ck;
            self.sed.eroded += cr + ck;
            let total = qs[i];
            if total <= 0.0 {
                continue;
            }
            let f = &self.flow;
            let r = f.rec[i] as usize;
            if self.is_base[i] || r == i {
                self.sed.exported += total;
                continue;
            }
            // Capacity falls with slope, so load settles where rivers slow:
            // fans at the foot of side canyons, bars on gentle reaches, and
            // in pits (no slope, no capacity). Filling pits to the brim in
            // one go was tried and stalls incision: a big river's bed turns
            // into ε-tilted flats it can barely cut.
            let s = (self.h[i] - self.h[r]).max(0.0) / f.dist[i];
            let cap = kc * f.q[i] * s * dt;
            let dep = settle * (total - cap).max(0.0);
            let mut dep_h = dep / area;
            if dep_h > 0.0 {
                let lowest_donor = self.g.nbrs(i).filter(|&(j, _)| f.rec[j] as usize == i && j != i).map(|(j, _)| self.h[j]).fold(f64::INFINITY, f64::min);
                dep_h = dep_h.min((lowest_donor - self.h[i]).max(0.0));
                if lowest_donor.is_infinite() {
                    dep_h = 0.0;
                }
            }
            if dep_h > 0.0 {
                self.mix[i].blend(self.reg[i], &qmix[i], dep_h);
                self.reg[i] += dep_h;
                self.h[i] += dep_h;
                self.sed.deposited += dep_h * area;
            }
            let rest = total - dep_h * area;
            let m = qmix[i];
            qmix[r].blend(qs[r], &m, rest);
            qs[r] += rest;
        }
        self.qs = qs;
        self.qmix = qmix;
    }

    /// Periodic wind transport and closed-lake salt evaporation.
    pub(super) fn dry_step(&mut self, p: &PatchParams, dt: f64) {
        self.since_dry = (self.since_dry.0 + 1, self.since_dry.1 + dt);
        if p.regolith && self.since_dry.0 >= p.dry_every.max(1) {
            let span = self.since_dry.1;
            self.since_dry = (0, 0.0);
            if p.salt {
                let stack = std::mem::take(&mut self.flow.stack);
                self.evaporate(&stack);
                self.flow.stack = stack;
            } else {
                self.dissolved.fill(0.0);
            }
            if p.wind {
                self.blow(span);
            }
        }
    }

    /// Salt (§2.7): water carries what weathering dissolved down the
    /// drainage, donors first. A lake (cells under the filled surface,
    /// draining to one exit) gathers all the water and salts that reach it
    /// and evaporates `lake_evap` a year over its wet area. A lake that
    /// can't fill to its brim is closed: it shrinks to the lowest cells that
    /// evaporate what flows in, and keeps all its salts there as crust (a
    /// playa). One that overflows keeps the evaporated share over its whole
    /// floor; one spilling into a big river, or smaller than a few cells,
    /// keeps none.
    /// Crust never rises above the lake's level; the rest flows on. Big rivers and wet climates carry nearly all of it
    /// out.
    fn evaporate(&mut self, stack: &[u32]) {
        let area = self.g.dx * self.g.dx;
        let n2 = self.h.len();
        let mut w: Vec<f64> = self.runoff.iter().map(|r| r * area).collect();
        for &(c, q) in &self.inflows {
            w[c] += q;
        }
        let mut sol = std::mem::take(&mut self.dissolved);
        self.dry.dissolved += sol.iter().sum::<f64>();
        // Lakes, receivers first: a lake cell draining to a lake cell is in
        // its lake; one draining out of it is its lake's exit.
        let depths: Vec<f64> = (0..n2).map(|i| (self.flow.filled[i] - self.h[i]).max(0.0)).collect();
        let depth = |i: usize| depths[i];
        let mut lake = vec![u32::MAX; n2];
        let mut exit_of: Vec<usize> = Vec::new();
        for &i in stack {
            let i = i as usize;
            if self.is_base[i] || depth(i) <= 1e-3 {
                continue;
            }
            let r = self.flow.rec[i] as usize;
            lake[i] = if r != i && lake[r] != u32::MAX {
                lake[r]
            } else {
                exit_of.push(i);
                (exit_of.len() - 1) as u32
            };
        }
        // Each lake's cells, in cell order.
        let nl = exit_of.len();
        let mut start = vec![0usize; nl + 1];
        for &l in &lake {
            if l != u32::MAX {
                start[l as usize + 1] += 1;
            }
        }
        for k in 0..nl {
            start[k + 1] += start[k];
        }
        let mut cells = vec![0usize; start[nl]];
        let mut fill = start.clone();
        for (i, &l) in lake.iter().enumerate() {
            if l != u32::MAX {
                cells[fill[l as usize]] = i;
                fill[l as usize] += 1;
            }
        }
        let evap = self.params.lake_evap * area;
        /// Fewest cells a lake needs to leave a crust.
        const MIN_PLAYA: usize = 4;
        for &i in stack.iter().rev() {
            let i = i as usize;
            let r = self.flow.rec[i] as usize;
            if lake[i] != u32::MAX && exit_of[lake[i] as usize] == i && sol[i] > 0.0 {
                let l = lake[i] as usize;
                let members = &mut cells[start[l]..start[l + 1]];
                let e = evap * members.len() as f64;
                // A closed lake shrinks until it evaporates what flows in:
                // it covers only its lowest cells.
                // A hollow spilling into a big river is flushed by its
                // floods; a small one drains into the ground and its salts
                // seep on.
                let flushed = (r != i && self.flow.q[r] > self.params.channel_q) || members.len() < MIN_PLAYA;
                let (kept, wet) = if flushed {
                    (0.0, members.len())
                } else if w[i] > e {
                    (e / w[i], members.len())
                } else {
                    (1.0, ((w[i] / evap).ceil() as usize).clamp(1, members.len()))
                };
                members.sort_unstable_by(|&a, &b| self.h[a].total_cmp(&self.h[b]).then(a.cmp(&b)));
                let salt = sol[i] * kept;
                let each = salt / (wet as f64 * area);
                let mut laid = 0.0;
                for &j in &members[..wet] {
                    let d = each.min(depth(j));
                    if d > 0.0 {
                        let salt_mix = RegMix::salt();
                        self.mix[j].blend(self.reg[j], &salt_mix, d);
                        self.reg[j] += d;
                        self.h[j] += d;
                        laid += d * area;
                    }
                }
                self.dry.salt += laid;
                sol[i] -= laid;
                w[i] = (w[i] - e).max(0.0);
            }
            if self.is_base[i] || r == i {
                self.dry.salt_out += sol[i];
                continue;
            }
            w[r] += w[i];
            sol[r] += sol[i];
        }
        sol.fill(0.0);
        self.dissolved = sol;
    }
}
