//! Karst in the focus patch (docs/tectonic-landforms.md, C2).
//!
//! - **Dissolution** is a third erosion law beside incision and cliff
//!   retreat: soluble rock lowers at a rate ∝ local runoff × solubility,
//!   scaled by the regional karst (`landforms::karst_at`).
//! - **Dolines** are point sinks. Their sites sit on a joint lattice and,
//!   more densely, along the fault traces of `faults` (B1), so karst
//!   follows the structure. A site is active while soluble rock is at the
//!   surface there: drainage ends in it (it is an outlet for routing only:
//!   it still rises and erodes), and the water it swallows dissolves a bowl
//!   around it. Valleys below a sink go dry.
//! - **Springs**: the water that sinks (at dolines, and a share of the
//!   runoff on soluble rock) re-emerges where soluble rock meets insoluble
//!   rock below it at the surface (the base of `CapLimestone` on
//!   `CrossSandstone`, of `MassiveLimestone` on `Mudstone`), at the lowest
//!   such contacts. With no such contact in the patch, it drains
//!   underground to the lowest outlet.
//! - Poljes and towers are not coded: poljes should form where a graben
//!   (faults) floors on insoluble rock with sinks around it, towers from
//!   long dissolution in humid tropics. If they don't emerge, the law is
//!   wrong (the plan's test).
//!
//! Site positions are pure functions of the seed and the world, in the
//! plate's rest frame, so neighbouring patches agree on them.
//!
//! Solubility comes from the rock's minerals (`landforms::solubility`,
//! an adapter until rocks.toml carries its own).

use super::faults::{FaultSet, current_cell};
use super::geology::Rock;
use super::grid::Grid;
use crate::landforms::{KarstCell, KarstStyle, Lithology, karst_at, solubility};
use crate::dmath::DetMath;
use crate::mesh::{V3, dot, normalize};
use crate::rng::Rng;
use crate::world::World;

/// Rock at least this soluble can hold a doline and pass water down.
pub const SOLUBLE_MIN: f64 = 0.5;
/// Rock at most this soluble holds water up: springs rise on it.
pub const INSOLUBLE_MAX: f64 = 0.2;
/// Spacing of the joint lattice that seeds dolines, m.
pub const JOINT_M: f64 = 1500.0;
/// Rock dissolved per volume of water swallowed at a sink (undersaturated
/// water: ~100 mg/l of calcite at 2700 kg/m³).
pub const C_SAT: f64 = 4.0e-5;
/// Diffuse dissolution, m of rock per m of runoff (≈ 25 mm/kyr at 1 m/yr
/// of runoff on pure limestone: humid karst lowers by tens of mm/kyr, and
/// weathering (`Patch::produce`) dissolves limestone too).
pub const KAPPA: f64 = 2.5e-5;
/// Height above base level over which dissolution fades out, m: water near
/// the water table is saturated and slow.
pub const WATER_TABLE_M: f64 = 30.0;
/// Most a doline swallows, m³/yr (~0.3 m³/s). A site that gathered more
/// in the last routing lies on a river, which floods across it instead of
/// sinking: it is not a sink while the river is there.
pub const SINK_MAX_M3_YR: f64 = 1.0e7;
/// Fastest a sink's floor dissolves, m/yr.
pub const SINK_MAX_RATE: f64 = 2.0e-3;
/// Most springs a patch has.
const MAX_SPRINGS: usize = 4;

/// Solubility of a patch rock.
pub fn rock_solubility(r: Rock) -> f64 {
    solubility(&r.props().comp)
}

/// Karst in a patch.
pub struct PatchKarst {
    /// The regional karst (the patch centre's cell).
    pub cell: KarstCell,
    /// Doline sites: patch cells, sorted.
    pub sites: Vec<usize>,
    /// Solubility of each cell's top rock (last step).
    pub sol: Vec<f64>,
    /// Water that went underground in the last routing, m³/yr.
    pub swallowed: f64,
    /// Where it came out.
    pub springs: Vec<usize>,
    /// Sites active in the last routing.
    pub active: Vec<usize>,
    /// Sites a river has reached (more than `SINK_MAX_M3_YR`): it floods
    /// across them, and they stay open channels.
    pub flooded: Vec<usize>,
    /// Rock dissolved so far, m³ (diffuse, at sinks).
    pub dissolved_m3: (f64, f64),
}

/// Doline sites near `center` (current frame) within `radius_m`, as
/// current-frame directions in a fixed order: a pure function of the world,
/// seed and fault set, so overlapping patches agree.
pub fn doline_sites(world: &World, lith: &dyn Lithology, seed: u32, faults: &FaultSet, center: V3, radius_m: f64) -> Vec<V3> {
    let mesh = &world.mesh;
    let r = world.params.radius_m;
    let center = normalize(center);
    let cos_r = cos_of(radius_m / r);
    let mut out: Vec<(u16, u32, u64, V3)> = Vec::new();
    let mut frac_cache: std::collections::BTreeMap<(u16, u32), f64> = Default::default();
    let mut fraction = |k: u16, rest: u32| -> f64 {
        *frac_cache.entry((k, rest)).or_insert_with(|| current_cell(world, k, rest).map_or(0.0, |c| karst_at(world, c, lith).fraction))
    };
    let rot = |k: u16| world.plates.plates[k as usize].rotation;
    let to_now = |k: u16, p: V3| -> V3 {
        let m = rot(k);
        [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2])
    };
    let to_rest = |k: u16, p: V3| -> V3 {
        let m = rot(k);
        [0, 1, 2].map(|i| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2])
    };
    let plate_at = |d: V3| world.plates.plate[mesh.nearest_fast(d) as usize];
    // A site counts only where its plate is the one there now.
    let keep = |k: u16, rest: u32, id: u64, p_rest: V3, out: &mut Vec<(u16, u32, u64, V3)>| {
        let now = normalize(to_now(k, p_rest));
        if dot(now, center) >= cos_r && plate_at(now) == k {
            out.push((k, rest, id, now));
        }
    };
    // Along fault traces: a site every joint spacing, likelier than on
    // the lattice (fault and joint intersections).
    for f in &faults.faults {
        let frac = fraction(f.plate, f.owner);
        if frac <= 0.0 {
            continue;
        }
        let steps = (f.length_m / JOINT_M).floor() as i64;
        for s in 0..=steps {
            let along = (s as f64 - 0.5 * steps as f64) * JOINT_M;
            let p = normalize([0, 1, 2].map(|i| f.mid[i] + f.strike[i] * along / r));
            let id = (1u64 << 63) | ((f.idx as u64) << 20) | s as u64;
            let u = Rng::new(hash(seed, f.plate, f.owner, id)).f64();
            if u < (1.5 * frac).min(0.9) {
                keep(f.plate, f.owner, id, p, &mut out);
            }
        }
    }
    // The joint lattice, in each rest cell's tangent plane, over the part
    // of it near the patch.
    let cell = mesh.mean_spacing();
    let mut plates: Vec<u16> = Vec::new();
    for &c in &disc_cells(world, center, cos_of(radius_m / r + cell)) {
        plates.push(world.plates.plate[c]);
    }
    plates.sort_unstable();
    plates.dedup();
    for &k in &plates {
        let rc = to_rest(k, center);
        for rest in disc_cells(world, rc, cos_of(radius_m / r + 1.5 * cell)) {
            let frac = fraction(k, rest as u32);
            if frac <= 0.0 {
                continue;
            }
            let p0 = mesh.pos[rest];
            let (e, n) = crate::mesh::tangent_frame(p0);
            // The patch centre in this plane, and the lattice range near it.
            let cd = dot(rc, p0).max(1e-9);
            let (cx, cy) = (r * dot(rc, e) / cd, r * dot(rc, n) / cd);
            let span = radius_m + JOINT_M;
            let (i0, i1) = (((cx - span) / JOINT_M).floor() as i64, ((cx + span) / JOINT_M).ceil() as i64);
            let (j0, j1) = (((cy - span) / JOINT_M).floor() as i64, ((cy + span) / JOINT_M).ceil() as i64);
            for i in i0..=i1 {
                for j in j0..=j1 {
                    let id = (((i + (1 << 30)) as u64) << 31) ^ (j + (1 << 30)) as u64;
                    let mut g = Rng::new(hash(seed, k, rest as u32, id));
                    let u = g.f64();
                    if u >= 0.35 * frac {
                        continue;
                    }
                    let (x, y) = ((i as f64 + g.range(0.15, 0.85)) * JOINT_M, (j as f64 + g.range(0.15, 0.85)) * JOINT_M);
                    let p = normalize([0, 1, 2].map(|q| p0[q] + (e[q] * x + n[q] * y) / r));
                    if mesh.nearest_fast(p) as usize != rest {
                        continue;
                    }
                    keep(k, rest as u32, id, p, &mut out);
                }
            }
        }
    }
    out.sort_by_key(|s| (s.0, s.1, s.2));
    out.dedup_by_key(|s| (s.0, s.1, s.2));
    out.into_iter().map(|s| s.3).collect()
}

fn hash(seed: u32, plate: u16, rest: u32, id: u64) -> u64 {
    let mut g = Rng::new(((seed as u64) << 32) ^ ((plate as u64) << 24) ^ rest as u64 ^ 0x006b_6172_7374);
    g.next_u64() ^ id.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

fn disc_cells(world: &World, center: V3, cos_r: f64) -> Vec<usize> {
    let mesh = &world.mesh;
    let start = mesh.nearest_fast(center) as usize;
    let mut seen = vec![start];
    let mut set = std::collections::HashSet::new();
    set.insert(start);
    let mut k = 0;
    while k < seen.len() {
        let i = seen[k];
        k += 1;
        for &j in mesh.neighbors(i) {
            let j = j as usize;
            if dot(mesh.pos[j], center) >= cos_r && set.insert(j) {
                seen.push(j);
            }
        }
    }
    seen.sort_unstable();
    seen
}

/// Cosine of an angle (radians), clamped to [0, π].
fn cos_of(a: f64) -> f64 {
    a.min(std::f64::consts::PI).cos_d()
}

impl PatchKarst {
    /// Karst for a patch whose cells are `cells`, with doline sites at the
    /// given cells.
    pub fn new(cell: KarstCell, mut sites: Vec<usize>, cells: usize) -> PatchKarst {
        sites.sort_unstable();
        sites.dedup();
        PatchKarst { cell, sites, sol: vec![0.0; cells], swallowed: 0.0, springs: Vec::new(), active: Vec::new(), flooded: Vec::new(), dissolved_m3: (0.0, 0.0) }
    }

    /// Karst on a patch not cut from a world (the test plateau): regional
    /// karst `cell`, sites on a joint lattice in patch coordinates.
    pub fn local(g: &Grid, cell: KarstCell, seed: u32) -> PatchKarst {
        let l = g.n as f64 * g.dx;
        let m = (l / JOINT_M).ceil() as i64;
        let mut sites = Vec::new();
        for i in 0..m {
            for j in 0..m {
                let mut r = Rng::new(hash(seed, 0, 0, ((i as u64) << 32) | j as u64));
                if r.f64() >= 0.35 * cell.fraction {
                    continue;
                }
                let (x, y) = ((i as f64 + r.range(0.15, 0.85)) * JOINT_M, (j as f64 + r.range(0.15, 0.85)) * JOINT_M);
                let (a, b) = ((x / g.dx) as usize, (y / g.dx) as usize);
                if a < g.n && b < g.n {
                    sites.push(b * g.n + a);
                }
            }
        }
        PatchKarst::new(cell, sites, g.n * g.n)
    }

    /// Before routing: take water underground and give it back at springs.
    /// `runoff` (m³/yr per cell) loses the underground share on soluble
    /// rock; returns the outlets with the active sinks added, and the
    /// inflows with the springs added. `q_prev` is the last routing's
    /// discharge (what the sinks swallowed then).
    #[allow(clippy::too_many_arguments)]
    pub fn routing(
        &mut self,
        g: &Grid,
        h: &[f64],
        is_base: &[bool],
        runoff: &mut [f64],
        outlets: &[usize],
        inflows: &[(usize, f64)],
        q_prev: &[f64],
    ) -> (Vec<usize>, Vec<(usize, f64)>) {
        let budget: f64 = runoff.iter().sum::<f64>() + inflows.iter().map(|x| x.1).sum::<f64>();
        let mut under = 0.0;
        let share = self.cell.underground;
        for (i, r) in runoff.iter_mut().enumerate() {
            let s = self.sol[i];
            if s >= SOLUBLE_MIN && !is_base[i] {
                let take = *r * share * s;
                *r -= take;
                under += take;
            }
        }
        let q_at = |s: usize| q_prev.get(s).copied().unwrap_or(0.0);
        // What the last routing's sinks swallowed comes out now, wherever
        // they are now; a sink a river reached is flooded from now on.
        for &s in &self.active {
            under += q_at(s);
            if q_at(s) > SINK_MAX_M3_YR {
                self.flooded.push(s);
            }
        }
        self.flooded.sort_unstable();
        self.flooded.dedup();
        let flooded = &self.flooded;
        self.active = self
            .sites
            .iter()
            .copied()
            .filter(|&s| !is_base[s] && self.sol[s] >= SOLUBLE_MIN && q_at(s) <= SINK_MAX_M3_YR && flooded.binary_search(&s).is_err())
            .collect();
        // Water can't multiply by sinking twice.
        under = under.min(budget);
        let mut outs = outlets.to_vec();
        outs.extend_from_slice(&self.active);
        outs.sort_unstable();
        outs.dedup();
        // Springs: the lowest contacts of insoluble rock below soluble rock.
        let mut contacts: Vec<usize> = (0..h.len())
            .filter(|&i| !is_base[i] && self.sol[i] <= INSOLUBLE_MAX && g.nbrs(i).any(|(j, _)| self.sol[j] >= SOLUBLE_MIN && h[j] > h[i]))
            .collect();
        contacts.sort_by(|&a, &b| h[a].total_cmp(&h[b]).then(a.cmp(&b)));
        contacts.truncate(MAX_SPRINGS);
        self.springs = contacts;
        self.swallowed = under;
        let mut ins = inflows.to_vec();
        if under > 0.0 {
            if self.springs.is_empty() {
                // No contact to rise at: it drains underground to base
                // level and leaves with the river (or into the sea).
                if let Some(&o) = outlets.iter().min_by(|&&a, &&b| h[a].total_cmp(&h[b]).then(a.cmp(&b))) {
                    ins.push((o, under));
                }
            } else {
                let each = under / self.springs.len() as f64;
                ins.extend(self.springs.iter().map(|&s| (s, each)));
            }
        }
        (outs, ins)
    }

    /// After weathering: dissolve. `top` is each cell's top rock, `runoff`
    /// local runoff (m/yr), `q` the discharge (m³/yr; at an active sink,
    /// what it swallows). Lowers `h`.
    #[allow(clippy::too_many_arguments)]
    pub fn dissolve(&mut self, g: &Grid, h: &mut [f64], is_base: &[bool], runoff: &[f64], top: &[Rock], q: &[f64], dt: f64) {
        for (s, &r) in self.sol.iter_mut().zip(top) {
            *s = rock_solubility(r);
        }
        // A sink whose limestone is gone (cut through to the rock below)
        // stops swallowing; routing drops it next time.
        let sol = &self.sol;
        self.active.retain(|&s| sol[s] >= SOLUBLE_MIN);
        let area = g.dx * g.dx;
        let style = match self.cell.style {
            KarstStyle::Tower => 2.0,
            _ => 1.0,
        };
        let k = KAPPA * style * self.cell.climate;
        // Base level: the lowest base cell (the sea, or where the river
        // leaves). Dissolution works above the water table only, so karst
        // depth is the soluble rock's height above it; drowned karst is
        // fossil.
        let base = (0..h.len()).filter(|&i| is_base[i]).map(|i| h[i]).fold(f64::INFINITY, f64::min);
        let base = if base.is_finite() { base } else { f64::NEG_INFINITY };
        let room = |z: f64| (z - base).max(0.0);
        let vadose = |z: f64| crate::noise::smoothstep(0.0, WATER_TABLE_M, z - base);
        let mut diffuse = 0.0;
        for i in 0..h.len() {
            if is_base[i] || self.sol[i] < SOLUBLE_MIN {
                continue;
            }
            let e = (k * runoff[i].max(0.0) * self.sol[i] * vadose(h[i]) * dt).min(room(h[i]));
            h[i] -= e;
            diffuse += e * area;
        }
        // At the sinks: a bowl dissolved by the water they swallow.
        let mut at_sinks = 0.0;
        for &s in &self.active {
            if is_base[s] || self.sol[s] < SOLUBLE_MIN {
                continue;
            }
            let swallowed = q.get(s).copied().unwrap_or(0.0).min(SINK_MAX_M3_YR);
            let vol = (C_SAT * swallowed * dt).min(SINK_MAX_RATE * dt * area);
            if vol <= 0.0 {
                continue;
            }
            let ring: Vec<usize> = g.nbrs(s).map(|(j, _)| j).filter(|&j| !is_base[j] && self.sol[j] >= SOLUBLE_MIN).collect();
            let centre = if ring.is_empty() { 1.0 } else { 0.5 };
            let e = (centre * vol / area).min(room(h[s]));
            h[s] -= e;
            at_sinks += e * area;
            for &j in &ring {
                let e = ((1.0 - centre) * vol / ring.len() as f64 / area).min(room(h[j]));
                h[j] -= e;
                at_sinks += e * area;
            }
        }
        self.dissolved_m3.0 += diffuse;
        self.dissolved_m3.1 += at_sinks;
    }
}
