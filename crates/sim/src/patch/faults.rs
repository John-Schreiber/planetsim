//! Sub-tile faults (docs/tectonic-landforms.md, Part B): a deterministic
//! fault set generated from each global cell's deformation, regenerated
//! when needed and never stored (B1), and the uplift field it gives the
//! focus patch (B2).
//!
//! **Where faults live.** Each fault belongs to one *rest-frame cell* of one
//! plate: the mesh cell nearest the fault's midpoint after undoing the
//! plate's cumulative rotation. A cell's faults are drawn on a lattice in
//! its rest-frame tangent plane, from a generator keyed by (seed, plate,
//! rest cell), and kept only when their midpoint falls in that cell. So the
//! faults travel with the continent (consistency rule 3), and every point on
//! the planet sees the same faults whichever patch asks: a point's fault
//! field is a pure function of its direction, the world and the seed
//! (neighbouring patches agree at shared edges).
//!
//! **What a cell's record sets** (through `landforms::DeformationSource`,
//! today the boundary proxy): the regime picks the slip sense, dip, spacing
//! and polarity rules; the principal axis sets the strike (± 10° per cell);
//! the strain rate sets slip rates; the total strain sets the throw, so the
//! faults' heave along a transect sums to total × width (rule 1).
//!
//! **Shape.** Each dip-slip fault lifts one side and drops the other, by a
//! profile that falls to zero over a width on each side (footwall rotation
//! and hanging-wall rollover), tapered to zero at the tips. The two sides
//! carry equal and opposite volume (`a_up · w_up = (1 − a_up) · w_down`), so
//! the field is zero-mean about the cell elevation (rule 2). The patch adds
//! it to its uplift while the regime is active (rule 4: throw grows through
//! the spin-up at the cell's slip rate), and its rock frame rises with the
//! uplift, so strata step across the faults and tilted blocks expose older
//! rock on their crests without a separate offset.

use crate::dmath::DetMath;
use crate::landforms::{Deformation, DeformationSource, Regime};
use crate::mesh::{V3, cross, dot, length, normalize, scale, sub};
use crate::rng::Rng;
use crate::world::World;

/// How a fault moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slip {
    /// Extension: the hanging wall drops.
    Normal,
    /// Shortening: the hanging wall rides up (thrust).
    Reverse,
    /// Shear: the sides slide past each other.
    StrikeSlip,
}

/// Mean of the tip taper `(1 − r²)²` over a fault's length (8/15).
pub const TAPER_MEAN: f64 = 8.0 / 15.0;

/// One fault segment, in its plate's rest frame.
#[derive(Clone, Debug)]
pub struct Fault {
    pub plate: u16,
    /// Rest-frame cell that owns it, and its number there.
    pub owner: u32,
    pub idx: u32,
    pub regime: Regime,
    pub slip: Slip,
    /// Midpoint of the trace (unit vector, rest frame).
    pub mid: V3,
    /// Unit tangent along strike at `mid`.
    pub strike: V3,
    /// Unit tangent across strike toward the side that goes up (the
    /// footwall of a normal fault, the hanging wall of a thrust). For a
    /// strike-slip fault, the side that moves along `strike`.
    pub up: V3,
    pub length_m: f64,
    pub dip_deg: f64,
    /// Throw rate at the middle, m/yr (dip-slip), or horizontal slip rate
    /// (strike-slip).
    pub rate: f64,
    /// Displacement at the middle over the regime's active time, m.
    pub displacement_m: f64,
    /// Years the fault slips (the cell's `Deformation::active_yr`).
    pub active_yr: f64,
    /// Widths over which the up and down sides bend, m, and the share of
    /// the throw on the up side.
    pub w_up: f64,
    pub w_down: f64,
    pub a_up: f64,
    /// Cosine of the angular reach: beyond it the fault does nothing.
    pub cos_reach: f64,
}

impl Fault {
    /// (along strike, across toward `up`) in metres of rest-frame direction
    /// `p`, or None beyond the fault's reach.
    #[inline]
    pub fn local(&self, p: V3, radius_m: f64) -> Option<(f64, f64)> {
        let c = dot(p, self.mid);
        if c < self.cos_reach {
            return None;
        }
        Some((radius_m * dot(p, self.strike) / c, radius_m * dot(p, self.up) / c))
    }

    /// Share of the throw at local position (along, across): the tip taper
    /// times the bending profile, `a_up` just on the up side, `a_up − 1`
    /// just on the down side (a step of 1 at the trace).
    #[inline]
    pub fn shape(&self, along: f64, across: f64) -> f64 {
        let r = 2.0 * along / self.length_m;
        if r.abs() >= 1.0 {
            return 0.0;
        }
        let taper = (1.0 - r * r) * (1.0 - r * r);
        let side = if across >= 0.0 {
            let t = 1.0 - across / self.w_up;
            if t <= 0.0 { 0.0 } else { self.a_up * t * t }
        } else {
            let t = 1.0 + across / self.w_down;
            if t <= 0.0 { 0.0 } else { -(1.0 - self.a_up) * t * t }
        };
        taper * side
    }

    /// Uplift rate this fault gives rest-frame direction `p`, m/yr.
    pub fn uplift_rate(&self, p: V3, radius_m: f64) -> f64 {
        if self.slip == Slip::StrikeSlip {
            return 0.0;
        }
        self.local(p, radius_m).map_or(0.0, |(a, x)| self.rate * self.shape(a, x))
    }

    /// Strike-slip velocity at `p` along `strike`, m/yr: each side moves
    /// half the slip rate, smoothly across a zone `w_down` wide, tapered at
    /// the tips. Zero for dip-slip faults.
    pub fn shear_velocity(&self, p: V3, radius_m: f64) -> f64 {
        if self.slip != Slip::StrikeSlip {
            return 0.0;
        }
        let Some((a, x)) = self.local(p, radius_m) else { return 0.0 };
        let r = 2.0 * a / self.length_m;
        if r.abs() >= 1.0 {
            return 0.0;
        }
        let taper = (1.0 - r * r) * (1.0 - r * r);
        let s = (x / self.w_down).clamp(-1.0, 1.0);
        // A smooth step from −½ to +½ across the zone (3s/2 − s³/2, halved).
        0.5 * self.rate * taper * (1.5 * s - 0.5 * s * s * s)
    }
}

/// The settings of a regime's fault population.
struct Style {
    slip: Slip,
    dip_deg: f64,
    spacing_km: (f64, f64),
    length_km: (f64, f64),
    /// Share of the throw on the up side.
    a_up: f64,
    /// Width of the down side's bend, as a share of the spacing.
    w_down: f64,
}

fn style(regime: Regime) -> Option<Style> {
    Some(match regime {
        Regime::Stable => return None,
        // One master fault per 40–60 km segment; half-grabens.
        Regime::NarrowRift => Style { slip: Slip::Normal, dip_deg: 60.0, spacing_km: (40.0, 60.0), length_km: (30.0, 90.0), a_up: 0.25, w_down: 0.45 },
        // Basin and Range: ranges every 15–30 km.
        Regime::WideRift => Style { slip: Slip::Normal, dip_deg: 55.0, spacing_km: (15.0, 30.0), length_km: (15.0, 80.0), a_up: 0.3, w_down: 0.45 },
        // Thrust sheets every 5–15 km.
        Regime::FoldThrust => Style { slip: Slip::Reverse, dip_deg: 30.0, spacing_km: (5.0, 15.0), length_km: (8.0, 60.0), a_up: 0.6, w_down: 0.5 },
        // A few long strands.
        Regime::Transform => Style { slip: Slip::StrikeSlip, dip_deg: 90.0, spacing_km: (30.0, 60.0), length_km: (60.0, 200.0), a_up: 0.5, w_down: 0.03 },
    })
}

/// Key for a cell's generator: (seed, plate, rest cell), mixed.
fn key(seed: u32, plate: u16, rest: u32) -> u64 {
    let mut r = Rng::new(((seed as u64) << 32) ^ ((plate as u64) << 24) ^ rest as u64 ^ 0x6661_756c_7473);
    r.next_u64()
}

fn mat_apply(m: &[[f64; 3]; 3], v: V3) -> V3 {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

fn mat_apply_t(m: &[[f64; 3]; 3], v: V3) -> V3 {
    [0, 1, 2].map(|i| m[0][i] * v[0] + m[1][i] * v[1] + m[2][i] * v[2])
}

fn tangent(p: V3, v: V3) -> Option<V3> {
    let t = sub(v, scale(p, dot(v, p)));
    let l = length(t);
    (l > 1e-12).then(|| scale(t, 1.0 / l))
}

/// The present cell carrying plate `plate`'s rest-frame cell `rest`, if
/// that plate is there.
pub fn current_cell(world: &World, plate: u16, rest: u32) -> Option<usize> {
    let pl = world.plates.plates.get(plate as usize)?;
    let now = mat_apply(&pl.rotation, world.mesh.pos[rest as usize]);
    let c = world.mesh.nearest_fast(now) as usize;
    (world.plates.plate[c] == plate).then_some(c)
}

/// The faults owned by plate `plate`'s rest-frame cell `rest` (B1): a pure
/// function of the seed and the cell record. Empty where the regime is
/// stable.
pub fn cell_faults(world: &World, src: &dyn DeformationSource, seed: u32, plate: u16, rest: u32) -> Vec<Fault> {
    let Some(c) = current_cell(world, plate, rest) else { return Vec::new() };
    let def = src.deformation(world, c);
    faults_for(world, &def, seed, plate, rest)
}

/// The faults of a rest-frame cell whose deformation is `def`.
pub fn faults_for(world: &World, def: &Deformation, seed: u32, plate: u16, rest: u32) -> Vec<Fault> {
    let Some(st) = style(def.regime) else { return Vec::new() };
    if def.rate <= 0.0 || def.total <= 0.0 {
        return Vec::new();
    }
    let mesh = &world.mesh;
    let radius = world.params.radius_m;
    let cell_m = mesh.mean_spacing() * radius;
    let p0 = mesh.pos[rest as usize];
    let rot = &world.plates.plates[plate as usize].rotation;
    // The principal axis in the rest frame, in this cell's tangent plane.
    let Some(axis) = tangent(p0, mat_apply_t(rot, def.axis)) else { return Vec::new() };
    let mut rng = Rng::new(key(seed, plate, rest));
    let jitter = rng.range(-10.0, 10.0).to_radians();
    let (js, jc) = jitter.sin_cos_d();
    let side = cross(p0, axis);
    let axis = normalize([0, 1, 2].map(|k| jc * axis[k] + js * side[k]));
    let side = cross(p0, axis);
    // Dip-slip faults strike across the axis; strike-slip faults along it.
    let (across_dir, along_dir) = if st.slip == Slip::StrikeSlip { (side, axis) } else { (axis, side) };
    let spacing = 1000.0 * rng.range(st.spacing_km.0, st.spacing_km.1);
    let dip = st.dip_deg.to_radians();
    let active = def.active_yr();
    // Mean throw (or slip) per line over the active time: heave sums to
    // total × width, one line per spacing (rule 1).
    let line_d = if st.slip == Slip::StrikeSlip { def.total * spacing } else { def.total * spacing * dip.tan_d() };
    // Displacement-length ratio and the typical length it implies.
    let gamma0 = rng.range(0.015, 0.035);
    let max_len = 1.6 * cell_m;
    let lmax = (1000.0 * st.length_km.1).min(max_len);
    let lmin = (1000.0 * st.length_km.0).min(lmax);
    let l_eff = if st.slip == Slip::StrikeSlip { lmax } else { (line_d / (TAPER_MEAN * gamma0)).clamp(lmin, lmax) };
    // Polarity: per cell (a domain of tilted blocks or half-grabens, which
    // flips across cells as across accommodation zones), or alternating
    // per line (horsts and grabens).
    let cell_pol = if rng.f64() < 0.5 { 1.0 } else { -1.0 };
    let alternate = def.regime == Regime::WideRift && rng.f64() < 0.5;
    let mut w_down = (st.w_down * spacing).max(1500.0);
    let mut w_up = w_down * (1.0 - st.a_up) / st.a_up;
    let cap = 0.8 * cell_m;
    if w_up > cap {
        w_up = cap;
        w_down = w_up * st.a_up / (1.0 - st.a_up);
    }
    if w_down > cap {
        w_down = cap;
        w_up = w_down * (1.0 - st.a_up) / st.a_up;
    }
    let half = 1.2 * cell_m;
    let off = rng.range(0.0, spacing);
    let first = ((-half - off) / spacing).floor() as i64;
    let last = ((half - off) / spacing).ceil() as i64;
    let mut out = Vec::new();
    let mut idx = 0u32;
    for li in first..=last {
        let a = li as f64 * spacing + off + rng.range(-0.15, 0.15) * spacing;
        let pol = if alternate && li.rem_euclid(2) == 1 { -cell_pol } else { cell_pol };
        // Segments along strike: power-law lengths, overlapping at relays
        // or leaving small gaps.
        let mut segs: Vec<(f64, f64, f64)> = Vec::new();
        let mut pos = -half - rng.range(0.0, l_eff);
        while pos < half {
            let u = rng.f64();
            let w = (1.0 - u * 0.96).powf_d(-1.0 / 1.5).min(4.0);
            let len = (l_eff * w / 1.6).clamp(lmin, lmax);
            let ov = rng.range(-0.1, 0.25);
            segs.push((pos + 0.5 * len, len, ov));
            pos += len * (1.0 - ov);
        }
        // γ for this line so its mean throw is `line_d`.
        let (sum_adv, sum_l2) = segs.iter().fold((0.0, 0.0), |(a, b), &(_, l, ov)| (a + l * (1.0 - ov), b + l * l));
        let gamma = if st.slip == Slip::StrikeSlip { 0.0 } else { line_d * sum_adv / (TAPER_MEAN * sum_l2) };
        for (centre, len, _) in segs {
            let id = idx;
            idx += 1;
            let mid = normalize([0, 1, 2].map(|k| p0[k] + (across_dir[k] * a + along_dir[k] * centre) / radius));
            if mesh.nearest_fast(mid) != rest {
                continue;
            }
            let Some(strike) = tangent(mid, along_dir) else { continue };
            let mut up = cross(mid, strike);
            if dot(up, across_dir) * pol < 0.0 {
                up = scale(up, -1.0);
            }
            let disp = if st.slip == Slip::StrikeSlip { def.total * spacing } else { gamma * len };
            let reach = (0.5 * len).max(w_up).max(w_down);
            out.push(Fault {
                plate,
                owner: rest,
                idx: id,
                regime: def.regime,
                slip: st.slip,
                mid,
                strike,
                up,
                length_m: len,
                dip_deg: st.dip_deg,
                rate: disp / active,
                displacement_m: disp,
                active_yr: active,
                w_up,
                w_down,
                a_up: st.a_up,
                cos_reach: (reach / radius).cos_d(),
            });
        }
    }
    out
}

/// The faults that can reach a region: every fault of every plate present
/// there, sorted by (plate, owner, number) so sums over them run in one
/// order whoever gathered them.
pub struct FaultSet {
    pub faults: Vec<Fault>,
    /// `faults[ranges[k].1 .. ranges[k].2]` belong to plate `ranges[k].0`.
    ranges: Vec<(u16, usize, usize)>,
    radius_m: f64,
}

/// What the faults do at one point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaultSample {
    /// Uplift rate from dip-slip faults, m/yr.
    pub uplift_rate: f64,
    /// Throw accumulated over the active time, m (uplift rate × time,
    /// fault by fault).
    pub throw_m: f64,
    /// Strike-slip velocity, [east, north]-free: a rest-frame tangent
    /// vector, m/yr.
    pub shear: V3,
}

impl FaultSet {
    /// Gather the faults that can reach any point within `radius_m` of
    /// direction `center` (current frame).
    pub fn gather(world: &World, src: &dyn DeformationSource, seed: u32, center: V3, radius_m: f64) -> FaultSet {
        let mesh = &world.mesh;
        let r = world.params.radius_m;
        let cell = mesh.mean_spacing();
        let center = normalize(center);
        // Plates present: any cell within the region (plus a cell).
        let plates = {
            let reach = (radius_m / r + cell).cos_d();
            let mut ps: Vec<u16> = disc(world, center, reach).into_iter().map(|c| world.plates.plate[c]).collect();
            ps.sort_unstable();
            ps.dedup();
            ps
        };
        // A fault reaches at most 0.8 cells from its midpoint, and its
        // midpoint is within ~0.7 cells of its owner's centre.
        let owners_within = (radius_m / r + 2.2 * cell).min(std::f64::consts::PI).cos_d();
        let mut faults = Vec::new();
        for &k in &plates {
            let rest_center = mat_apply_t(&world.plates.plates[k as usize].rotation, center);
            for rest in disc(world, rest_center, owners_within) {
                faults.extend(cell_faults(world, src, seed, k, rest as u32));
            }
        }
        FaultSet::from_faults(faults, r)
    }

    pub fn from_faults(mut faults: Vec<Fault>, radius_m: f64) -> FaultSet {
        faults.sort_by_key(|f| (f.plate, f.owner, f.idx));
        let mut ranges: Vec<(u16, usize, usize)> = Vec::new();
        for (i, f) in faults.iter().enumerate() {
            match ranges.last_mut() {
                Some(r) if r.0 == f.plate => r.2 = i + 1,
                _ => ranges.push((f.plate, i, i + 1)),
            }
        }
        FaultSet { faults, ranges, radius_m }
    }

    /// The faults of plate `k`.
    pub fn of_plate(&self, k: u16) -> &[Fault] {
        self.ranges.iter().find(|r| r.0 == k).map_or(&[], |r| &self.faults[r.1..r.2])
    }

    /// The fault field at direction `d` (current frame), on the plate
    /// there now.
    pub fn sample(&self, world: &World, d: V3) -> FaultSample {
        let d = normalize(d);
        let k = world.plates.plate[world.mesh.nearest_fast(d) as usize];
        let p = mat_apply_t(&world.plates.plates[k as usize].rotation, d);
        let mut s = FaultSample::default();
        for f in self.of_plate(k) {
            if dot(p, f.mid) < f.cos_reach {
                continue;
            }
            let u = f.uplift_rate(p, self.radius_m);
            s.uplift_rate += u;
            s.throw_m += u * f.active_yr;
            let v = f.shear_velocity(p, self.radius_m);
            if v != 0.0 {
                s.shear = [0, 1, 2].map(|i| s.shear[i] + v * f.strike[i]);
            }
        }
        s
    }
}

/// Cells whose centres are within `cos_r` (cosine of an angle) of `center`,
/// breadth first from the nearest cell, sorted.
fn disc(world: &World, center: V3, cos_r: f64) -> Vec<usize> {
    let mesh = &world.mesh;
    let start = mesh.nearest_fast(center) as usize;
    let mut seen = vec![start];
    let mut k = 0;
    let mut set = std::collections::HashSet::new();
    set.insert(start);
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

/// The focus patch's faults (B2): the set, the uplift rate they add per
/// patch cell, and how long they slip.
pub struct PatchFaults {
    pub set: FaultSet,
    /// Uplift rate per patch cell from the faults, m/yr (zero-mean about
    /// the cell elevation).
    pub rate: Vec<f64>,
    /// Throw each cell will have when the faults stop, m.
    pub throw_m: Vec<f64>,
    /// Patch time after which the faults stop slipping, yr: the regime's
    /// active time, so a spin-up at least this long ends with exactly the
    /// recorded strain (rules 1 and 4).
    pub until_yr: f64,
    /// The regime at the patch centre.
    pub regime: Regime,
}

impl PatchFaults {
    /// Faults for patch cells at directions `dirs` (current frame) around
    /// `center`, reaching `radius_m` from it.
    pub fn new(world: &World, src: &dyn DeformationSource, seed: u32, center: V3, radius_m: f64, dirs: &[V3]) -> PatchFaults {
        use rayon::prelude::*;
        let set = FaultSet::gather(world, src, seed, center, radius_m);
        let (rate, throw_m): (Vec<f64>, Vec<f64>) = dirs
            .par_iter()
            .map(|&d| {
                let s = set.sample(world, d);
                (s.uplift_rate, s.throw_m)
            })
            .unzip();
        let until_yr = set.faults.iter().map(|f| f.active_yr).fold(0.0, f64::max);
        let regime = src.deformation(world, world.mesh.nearest_fast(center) as usize).regime;
        PatchFaults { set, rate, throw_m, until_yr, regime }
    }

    /// Years of slip within patch time (t − dt, t].
    pub fn slip_years(&self, t: f64, dt: f64) -> f64 {
        (t.min(self.until_yr) - (t - dt).max(0.0)).max(0.0)
    }
}

/// The rock column for a patch whose centre has `regime`: the faulted
/// settings of plan B2 where the ground deforms, else the setting
/// `setting_at` gave. The globe's ground (`setting_at`) doesn't use these
/// yet, so globe colours are unchanged.
pub fn patch_setting(regime: Regime, setting: super::geology::Setting) -> super::geology::Setting {
    use super::geology::Setting;
    match regime {
        Regime::Stable => setting,
        Regime::NarrowRift => Setting::Rift,
        Regime::WideRift => Setting::BasinRange,
        Regime::FoldThrust => Setting::FoldThrust,
        Regime::Transform => Setting::Transform,
    }
}
