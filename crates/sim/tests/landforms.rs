//! Tectonic landforms (docs/deprecated/tectonic-landforms.md, Parts B and C): the
//! deformation proxy, sub-tile faults and karst are pure functions of the
//! world and seed; neighbouring patches agree; faults appear only where the
//! regime allows, with plausible offsets; karst only on soluble rock with
//! enough water.

use std::sync::OnceLock;

use sim::dmath::DetMath;
use sim::landforms::{BoundaryProxy, Deformation, DeformationSource, GroundLithology, KARST_MIN_RUNOFF, KarstCell, KarstStyle, Lithology, Regime, karst_at};
use sim::geom::{V3, dot, normalize, tangent_frame};
use sim::patch::faults::{FaultSet, Slip, cell_faults, current_cell};
use sim::patch::karst::{INSOLUBLE_MAX, PatchKarst, SOLUBLE_MIN, doline_sites, rock_solubility};
use sim::patch::{Patch, PatchParams};
use sim::{Params, World};

/// One world for the whole file (level 4, a few plate steps).
fn world() -> &'static World {
    static W: OnceLock<World> = OnceLock::new();
    W.get_or_init(|| {
        let mut w = World::new(5, 3, Params::default());
        for _ in 0..6 {
            w.step(1.0e5);
        }
        w
    })
}

/// The rest-frame cell whose crust is at current cell `c`.
fn rest_of(w: &World, c: usize) -> (u16, u32) {
    let k = w.crust.plate[c];
    let m = w.plates.plates[k as usize].rotation;
    let p = w.space.sample_pos(c);
    (k, w.space.locate([0, 1, 2].map(|i| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2])) as u32)
}

/// Every land cell with faults, and its faults.
fn faulted(w: &World) -> Vec<(usize, Vec<sim::patch::faults::Fault>)> {
    (0..w.space.len())
        .filter_map(|c| {
            let (k, r) = rest_of(w, c);
            let f = cell_faults(w, &BoundaryProxy, w.seed, k, r);
            (!f.is_empty()).then_some((c, f))
        })
        .collect()
}

/// A point `d_m` metres from `p` toward tangent direction `t`.
fn offset(p: V3, t: V3, d_m: f64, radius: f64) -> V3 {
    normalize([0, 1, 2].map(|k| p[k] + t[k] * d_m / radius))
}

#[test]
fn faults_only_where_the_regime_allows() {
    let w = world();
    let mut seen = std::collections::BTreeMap::new();
    for c in 0..w.space.len() {
        let d = BoundaryProxy.deformation(w, c);
        assert!(d.proxy, "today's regimes are all proxies");
        *seen.entry(format!("{:?}", d.regime)).or_insert(0) += 1;
        let (k, r) = rest_of(w, c);
        let f = cell_faults(w, &BoundaryProxy, w.seed, k, r);
        // The rest cell's current cell may differ from `c` by resampling;
        // judge by that cell's regime.
        let now = current_cell(w, k, r).map(|x| BoundaryProxy.deformation(w, x).regime);
        if now == Some(Regime::Stable) || now.is_none() {
            assert!(f.is_empty(), "cell {c}: stable ground has no faults");
        }
        if !w.crust.continental[c] {
            assert_eq!(d.regime, Regime::Stable, "ocean floor is stable (no abyssal faulting yet)");
        }
        // A craton: continental, normal thickness, no boundary and no other
        // plate within three rings on the crust grid (matching BoundaryProxy's
        // physical search radius even when leaves are adaptively refined).
        let gspace = &w.crust_grid.space;
        let g = gspace.locate(w.space.sample_pos(c));
        let mut ring = vec![g];
        for _ in 0..4 {
            let next: Vec<usize> = ring.iter().flat_map(|&i| gspace.adjacent(i)).collect();
            ring.extend(next);
            ring.sort_unstable();
            ring.dedup();
        }
        let quiet = ring.iter().all(|&i| w.plates.plate[i] == w.plates.plate[g] && w.plates.boundary[i] == sim::tectonics::Boundary::Interior);
        if w.crust.continental[c] && quiet && w.crust.tectonic_m[c] < sim::landforms::COLLAPSE_THICKNESS_M {
            assert_eq!(d.regime, Regime::Stable, "cell {c}: a craton is stable");
            if now == Some(Regime::Stable) {
                assert!(f.is_empty(), "cell {c}: cratons have no faults");
            }
        }
    }
    assert!(seen.len() >= 3, "several regimes appear: {seen:?}");
    assert!(!faulted(w).is_empty(), "some cells have faults");
}

#[test]
fn faults_repeat_exactly_and_depend_on_the_seed() {
    let w = world();
    let (c, _) = faulted(w).into_iter().next().expect("a faulted cell");
    let (k, r) = rest_of(w, c);
    let key = |fs: &[sim::patch::faults::Fault]| fs.iter().map(|f| (f.idx, f.mid.map(f64::to_bits), f.length_m.to_bits(), f.rate.to_bits())).collect::<Vec<_>>();
    let a = cell_faults(w, &BoundaryProxy, 11, k, r);
    let b = cell_faults(w, &BoundaryProxy, 11, k, r);
    assert_eq!(key(&a), key(&b));
    let c2 = cell_faults(w, &BoundaryProxy, 12, k, r);
    assert_ne!(key(&a), key(&c2), "the seed matters");
}

#[test]
fn offsets_are_plausible() {
    let w = world();
    let mut dl = Vec::new();
    for (_, fs) in faulted(w) {
        for f in fs {
            assert!(f.length_m > 1000.0 && f.length_m.is_finite());
            if f.slip == Slip::StrikeSlip {
                assert!(f.rate < 0.06, "strike-slip rate {:.3} m/yr", f.rate);
                continue;
            }
            // Throw rates of real normal and thrust faults: up to a few mm/yr.
            assert!(f.rate > 0.0 && f.rate < 3e-3, "{:?} throw rate {:.2} mm/yr", f.regime, f.rate * 1e3);
            assert!(f.displacement_m < 8000.0, "{:?} displacement {:.0} m", f.regime, f.displacement_m);
            assert!(f.a_up * f.w_up - (1.0 - f.a_up) * f.w_down < 1e-6 * f.w_up, "zero-mean profile");
            dl.push(f.displacement_m / f.length_m);
        }
    }
    assert!(!dl.is_empty());
    dl.sort_by(f64::total_cmp);
    let q = |p: f64| dl[((dl.len() - 1) as f64 * p) as usize];
    // D ≈ 0.01–0.05 L (Cowie and Scholz): the middle of the population in
    // range, the tails within a factor of a few.
    assert!((0.008..0.06).contains(&q(0.5)), "median D/L {:.3}", q(0.5));
    assert!(q(0.05) > 0.002 && q(0.95) < 0.12, "D/L p5 {:.4} p95 {:.4}", q(0.05), q(0.95));
}

/// Every continental cell is a wide rift extending east with a known
/// strain: checks consistency rule 1.
struct UniformRift(f64);
impl DeformationSource for UniformRift {
    fn deformation(&self, w: &World, c: usize) -> Deformation {
        if !w.crust.continental[c] {
            return Deformation::stable();
        }
        let rate = 5e-9;
        Deformation { regime: Regime::WideRift, axis: tangent_frame(w.space.sample_pos(c)).0, rate, total: self.0, proxy: false }
    }
}

#[test]
fn heave_sums_to_the_recorded_strain() {
    let w = world();
    let r = w.params.radius_m;
    // An interior continental cell well away from other plates.
    let c = (0..w.space.len())
        .filter(|&c| w.crust.continental[c] && w.space.adjacent(c).all(|j| w.crust.continental[j] && w.crust.plate[j] == w.crust.plate[c]))
        .max_by_key(|&c| (w.space.adjacent(c).len(), std::cmp::Reverse(c)))
        .expect("continental interior");
    let total = 0.03;
    let src = UniformRift(total);
    let set = FaultSet::gather(w, &src, 5, w.space.sample_pos(c), 30_000.0);
    let k = w.crust.plate[c];
    let m = w.plates.plates[k as usize].rotation;
    let to_rest = |p: V3| [0, 1, 2].map(|i| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2]);
    // Transects along the extension axis (east, in the current frame, as
    // the source gives it), 60 km long, across the cell centre.
    let (east, north) = tangent_frame(w.space.sample_pos(c));
    let len = 60_000.0;
    let mut heave = 0.0;
    let mut count = 0;
    for t in -10..=10 {
        let base = offset(w.space.sample_pos(c), north, t as f64 * 1500.0, r);
        for f in set.of_plate(k) {
            // Where the transect crosses the trace: sign change of `across`.
            let steps = 600;
            let mut prev: Option<(f64, f64)> = None;
            for s in 0..=steps {
                let x = -0.5 * len + len * s as f64 / steps as f64;
                let p = to_rest(offset(base, east, x, r));
                let (along, across) = (r * dot(p, f.strike) / dot(p, f.mid), r * dot(p, f.up) / dot(p, f.mid));
                if dot(p, f.mid) > 0.0
                    && let Some((_, pa)) = prev
                    && pa.signum() != across.signum()
                {
                    let rr = 2.0 * along / f.length_m;
                    if rr.abs() < 1.0 {
                        let throw = f.displacement_m * (1.0 - rr * rr) * (1.0 - rr * rr);
                        heave += throw / f.dip_deg.to_radians().tan_d();
                    }
                }
                prev = Some((along, across));
            }
        }
        count += 1;
    }
    let mean = heave / count as f64;
    let want = total * len;
    assert!((0.6 * want..1.5 * want).contains(&mean), "heave per transect {mean:.0} m, strain × width {want:.0} m");
}

/// Two patches' worth of faults, gathered around different centres, give
/// bit-identical fields where they overlap.
#[test]
fn neighbouring_patches_agree_at_the_seam() {
    let w = world();
    let r = w.params.radius_m;
    let (c, _) = faulted(w).into_iter().max_by_key(|x| (x.1.len(), std::cmp::Reverse(x.0))).expect("a faulted cell");
    let p = w.space.sample_pos(c);
    let (east, north) = tangent_frame(p);
    let half = 25_600.0;
    let (a, b) = (offset(p, east, -half, r), offset(p, east, half, r));
    let reach = half * std::f64::consts::SQRT_2;
    let fa = FaultSet::gather(w, &BoundaryProxy, w.seed, a, reach);
    let fb = FaultSet::gather(w, &BoundaryProxy, w.seed, b, reach);
    let mut nonzero = 0;
    for j in -40..=40 {
        for s in [-200.0, 0.0, 200.0] {
            let d = offset(offset(p, north, j as f64 * 600.0, r), east, s, r);
            let (sa, sb) = (fa.sample(w, d), fb.sample(w, d));
            assert_eq!(sa.uplift_rate.to_bits(), sb.uplift_rate.to_bits(), "uplift at the seam");
            assert_eq!(sa.throw_m.to_bits(), sb.throw_m.to_bits());
            nonzero += (sa.uplift_rate != 0.0) as usize;
        }
    }
    assert!(nonzero > 0, "the seam crosses faulted ground");
    // Doline sites in the overlap agree too.
    let lith = AllLimestone;
    let (sa, sb) = (doline_sites(w, &lith, w.seed, &fa, a, reach), doline_sites(w, &lith, w.seed, &fb, b, reach));
    let near_seam = |v: &Vec<V3>| -> Vec<[u64; 3]> {
        v.iter().filter(|&&d| dot(d, a) >= (reach / r).cos_d() && dot(d, b) >= (reach / r).cos_d()).map(|d| d.map(f64::to_bits)).collect()
    };
    assert_eq!(near_seam(&sa), near_seam(&sb), "doline sites at the seam");
}

/// Soluble everywhere, for karst tests.
struct AllLimestone;
impl Lithology for AllLimestone {
    fn soluble(&self, _: &World, _: usize) -> f64 {
        1.0
    }
}
struct NoLimestone;
impl Lithology for NoLimestone {
    fn soluble(&self, _: &World, _: usize) -> f64 {
        0.0
    }
}

#[test]
fn karst_needs_soluble_rock_and_water() {
    let w = world();
    let sea = w.params.sea_level_m;
    let mut wet_karst = 0;
    for c in 0..w.space.len() {
        let none = karst_at(w, c, &NoLimestone);
        assert_eq!(none.fraction, 0.0, "no soluble rock, no karst");
        assert_eq!(none.style, KarstStyle::None);
        let k = karst_at(w, c, &AllLimestone);
        if w.climate.runoff_m_yr[c] <= KARST_MIN_RUNOFF || w.elevation()[c] <= sea {
            assert_eq!(k.fraction, 0.0, "cell {c}: too dry or under the sea");
        }
        wet_karst += (k.fraction > 0.1) as usize;
        let g = karst_at(w, c, &GroundLithology);
        assert!((0.0..=1.0).contains(&g.fraction));
    }
    assert!(wet_karst > 0, "wet limestone country makes karst");
}

fn karst_plateau(fraction: f64, climate: f64, runoff: f64) -> Patch {
    let n = 96;
    let mut p = Patch::plateau(n, 4, PatchParams { runoff, ..PatchParams::default() });
    let cell = KarstCell { soluble: 1.0, climate, depth_m: 200.0, fraction, style: KarstStyle::Doline, underground: 0.7 * fraction, denudation_m_yr: 0.0 };
    p.karst = Some(PatchKarst::local(&p.g, cell, 9));
    p
}

#[test]
fn patch_karst_sinks_on_limestone_and_springs_below_it() {
    // The test plateau is capped by limestone over sandstone.
    let mut p = karst_plateau(0.8, 1.0, 0.6);
    for _ in 0..100 {
        p.step(2000.0);
    }
    let k = p.karst.as_ref().expect("karst");
    assert!(!k.sites.is_empty(), "dolines seeded");
    assert!(!k.active.is_empty(), "some sinks active");
    for &s in &k.active {
        assert!(k.sol[s] >= SOLUBLE_MIN, "a sink sits on soluble rock");
    }
    for &s in &k.springs {
        assert!(k.sol[s] <= INSOLUBLE_MAX, "a spring rises on insoluble rock");
    }
    // Most sinks are still on soluble rock now.
    let on = k.active.iter().filter(|&&s| rock_solubility(p.top_rock(s)) >= SOLUBLE_MIN).count();
    assert!(2 * on >= k.active.len(), "{on} of {} sinks on soluble rock", k.active.len());
    assert!(k.dissolved_m3.0 > 0.0 && k.dissolved_m3.1 > 0.0, "dissolution, diffuse and at sinks: {:?}", k.dissolved_m3);
    assert!(k.swallowed > 0.0, "water goes underground");
    // Repeats exactly.
    let mut q = karst_plateau(0.8, 1.0, 0.6);
    for _ in 0..100 {
        q.step(2000.0);
    }
    assert_eq!(p.h.iter().map(|x| x.to_bits()).collect::<Vec<_>>(), q.h.iter().map(|x| x.to_bits()).collect::<Vec<_>>());
}

#[test]
fn patch_karst_needs_water() {
    // Dry: the regional karst is nil, so no dolines and no dissolution.
    let mut p = karst_plateau(0.0, 0.0, 0.05);
    for _ in 0..50 {
        p.step(2000.0);
    }
    let k = p.karst.as_ref().expect("karst");
    assert!(k.sites.is_empty() && k.active.is_empty());
    assert_eq!(k.dissolved_m3, (0.0, 0.0));
}

#[test]
fn faulted_patch_from_a_world() {
    let w = world();
    let sea = w.params.sea_level_m;
    // A land cell whose patch gets faults, and a stable land cell.
    let land: Vec<usize> = (0..w.space.len()).filter(|&c| w.elevation()[c] > sea + 50.0).collect();
    // Dip-slip faults (a transform's strike-slip faults lift nothing).
    let fc = land
        .iter()
        .copied()
        .find(|&c| !matches!(BoundaryProxy.deformation(w, c).regime, Regime::Stable | Regime::Transform))
        .expect("faulted land");
    let stable = land.iter().copied().find(|&c| {
        let mut near = vec![c];
        near.extend(w.space.adjacent(c));
        near.iter().all(|&i| BoundaryProxy.deformation(w, i).regime == Regime::Stable)
            && w.space.adjacent(c).all(|j| w.space.adjacent(j).all(|k| BoundaryProxy.deformation(w, k).regime == Regime::Stable))
    });
    let make = |c: usize| {
        let mut p = Patch::from_world(w, w.space.sample_pos(c), 64, 400.0, 7, PatchParams::default());
        for _ in 0..25 {
            p.step(2000.0);
        }
        p
    };
    let p = make(fc);
    let f = p.faults.as_ref().expect("faults in a deforming cell");
    let max = f.rate.iter().fold(0.0f64, |a, &x| a.max(x.abs()));
    assert!(max > 1e-5, "the faults move: {max:.2e} m/yr");
    assert!(p.h.iter().all(|h| h.is_finite()));
    // The rock frame rises with the fault uplift: lifted varies across faults.
    let (lo, hi) = p.lifted.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    assert!(hi - lo > 0.0);
    assert_eq!(p.h.iter().map(|x| x.to_bits()).collect::<Vec<_>>(), make(fc).h.iter().map(|x| x.to_bits()).collect::<Vec<_>>(), "repeats exactly");
    if let Some(s) = stable {
        // Far from any deforming cell, nothing reaches it.
        let q = Patch::from_world(w, w.space.sample_pos(s), 32, 400.0, 7, PatchParams::default());
        assert!(q.faults.is_none(), "stable ground: no faults");
    }
}

/// Strike-slip (kept last; a proof on the test plateau): a N–S fault
/// across the plateau's E–W river offsets a marker trench by the slip,
/// keeps scarps whole-cell sharp, and runs with erosion.
#[test]
fn strike_slip_offsets_a_trench() {
    use sim::patch::shear::Shear;
    let n = 96;
    let mut p = Patch::plateau(n, 2, PatchParams::default());
    let dx = p.g.dx;
    let l = n as f64 * dx;
    // A marker trench along x at y = 30 % (crossing the fault at x = l/2).
    let y0 = (0.3 * n as f64) as usize;
    for x in 0..n {
        p.h[y0 * n + x] -= 200.0;
    }
    // Right-lateral at 1 cm/yr along +y: the east side moves −y… seen from
    // the west, the east side moves to the right (south, −y).
    let rate = 0.01;
    let mut s = Shear::straight(&p, 0.5 * l, 0.5 * l, [0.0, 1.0], rate, 300.0);
    let t = 100_000.0;
    let mut steps = 0;
    while s.t < t - 1.0 {
        s.advance(&mut p, 2000.0);
        steps += 1;
    }
    assert!(s.shifts > 0 && s.shifts <= steps);
    let trench_y = |x: usize| (0..n).min_by(|&a, &b| p.h[a * n + x].total_cmp(&p.h[b * n + x])).unwrap();
    // Each side moves half the slip: 500 m = 5 cells.
    let (w, e) = (trench_y(n / 8), trench_y(7 * n / 8));
    assert_eq!(w as i64 - y0 as i64, 5, "west side moves north (+y) by half the slip");
    assert_eq!(e as i64 - y0 as i64, -5, "east side moves south by half the slip");
    // Whole-cell shifts: the trench keeps its full depth (no smearing).
    assert!(p.h[e * n + 7 * n / 8] < p.h[(e + 2) * n + 7 * n / 8] - 150.0);
    // And with erosion running between shifts.
    let mut q = Patch::plateau(n, 2, PatchParams::default());
    let mut s2 = Shear::straight(&q, 0.5 * l, 0.5 * l, [0.0, 1.0], rate, 300.0);
    for _ in 0..100 {
        q.step(2000.0);
        s2.advance(&mut q, 2000.0);
    }
    assert!(q.h.iter().all(|h| h.is_finite()));
}

#[test]
fn rocks_carry_solubility_and_faulted_settings_use_the_new_rocks() {
    use sim::patch::{Geology, MaterialId, Setting, core_materials};
    let m = core_materials();
    for id in sim_detail::tables::materials::REQUIRED_CORE_MATERIALS {
        let r = MaterialId::of(id);
        let s = r.props().solubility;
        assert!((0.0..=1.0).contains(&s), "{id} solubility {s}");
    }
    assert_eq!(m.evaporite.props().solubility, 1.0);
    assert!(m.cap_limestone.props().solubility >= SOLUBLE_MIN && m.massive_limestone.props().solubility >= SOLUBLE_MIN);
    assert_eq!(m.granite.props().solubility, 0.0);
    assert!(m.alluvium.props().solubility < 0.2);
    // Which rocks each faulted setting shows in its top 1.5 km.
    let found = |setting: Setting| {
        let g = Geology::new(3, 50_000.0).with_setting(setting);
        let mut seen = std::collections::BTreeSet::new();
        for i in 0..60 {
            for d in 0..150 {
                seen.insert(g.rock(i as f64 * 830.0, i as f64 * 470.0, d as f64 * 10.0).name());
            }
        }
        seen
    };
    let br = found(Setting::BasinRange);
    assert!(br.contains("core:alluvium") && br.contains("core:evaporite") && br.contains("core:cap_limestone"), "{br:?}");
    let rift = found(Setting::Rift);
    assert!(rift.contains("core:tilted_basalt") && rift.contains("core:evaporite"), "{rift:?}");
    assert!(found(Setting::FoldThrust).contains("core:red_shale"));
    assert!(found(Setting::Transform).contains("core:schist"));
    // Patches pick the faulted setting by regime.
    use sim::patch::faults::patch_setting;
    assert_eq!(patch_setting(Regime::WideRift, Setting::Orogen), Setting::BasinRange);
    assert_eq!(patch_setting(Regime::NarrowRift, Setting::Volcanic), Setting::Rift);
    assert_eq!(patch_setting(Regime::FoldThrust, Setting::Orogen), Setting::FoldThrust);
    assert_eq!(patch_setting(Regime::Transform, Setting::Platform), Setting::Transform);
    assert_eq!(patch_setting(Regime::Stable, Setting::Platform), Setting::Platform);
}
