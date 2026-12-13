use crate::dmath::DetMath;
use crate::geom::{MAT3_IDENTITY, V3, add, cross, dot, length, mat3_apply, mat3_mul, mat3_transpose, normalize};
use sim_space::Space;

use super::motion::rotation;
use super::{Boundary, TectonicParams, Tectonics};

#[test]
fn isostasy_is_earthlike_and_invertible() {
    let p = TectonicParams::default();
    // Old ocean floor with standard crust sits at the reference depth.
    let ocean = p.isostatic_elevation(p.oceanic_thickness_m, false, 0.0);
    assert!((ocean - p.max_ocean_depth_m).abs() < 1.0, "ocean {ocean}");
    // ~38 km of continental crust floats a few hundred metres up; 70 km makes a plateau.
    let cont = p.isostatic_elevation(38_000.0, true, 0.0);
    let plateau = p.isostatic_elevation(70_000.0, true, 0.0);
    assert!((0.0..1500.0).contains(&cont), "continent {cont}");
    assert!((4000.0..7000.0).contains(&plateau), "plateau {plateau}");
    // Removing 1 km of rock from land lowers it ~150 m (rebound ~85 %).
    let drop = p.isostatic_elevation(38_000.0, true, 0.0) - p.isostatic_elevation(37_000.0, true, 0.0);
    assert!((120.0..180.0).contains(&drop), "drop {drop}");
    for h in [-5000.0, -200.0, 0.0, 300.0, 4000.0] {
        let t = p.thickness_for(h, true, 0.0);
        assert!((p.isostatic_elevation(t, true, 0.0) - h).abs() < 1e-6, "inverse at {h}");
    }
}

#[test]
fn rotation_is_orthonormal_and_moves_points() {
    let r = rotation([0.0, 0.0, 1.0], 0.1);
    let v = mat3_apply(&r, [1.0, 0.0, 0.0]);
    assert!((length(v) - 1.0).abs() < 1e-12);
    assert!((v[1] - 0.1f64.sin_d()).abs() < 1e-12);
    assert!(dot(v, [0.0, 0.0, 1.0]).abs() < 1e-12);
    let m = mat3_mul(&r, &mat3_transpose(&r));
    for (a, b) in m.iter().flatten().zip(MAT3_IDENTITY.iter().flatten()) {
        assert!((a - b).abs() < 1e-12);
    }
}

/// One tick of `dt_yr` with a plate step after it.
fn step(t: &mut Tectonics, space: &Space, p: &TectonicParams, dt_yr: f64, elev: &mut [f64], load: &mut [f64], uplift: &mut [f64]) {
    t.tick(space, p, 0.0, 6.371e6, dt_yr, elev, load, uplift);
    t.dynamics_pass(space, p, 6.371e6, dt_yr, elev);
}

fn run(p: &TectonicParams, steps: usize) -> (Space, Tectonics, f64, usize, usize, Vec<f64>) {
    let space = crate::grid::uniform(5, 0);
    let mut elev: Vec<f64> = space.samples().iter().map(|q| if q[2] > 0.3 { 500.0 } else { -4000.0 }).collect();
    let mut t = Tectonics::new(&space, &elev, 0.0, p, 6.371e6, 3);
    let cont0 = t.continental_fraction(&space);
    let (mut carried, mut uplift) = (vec![0.0; space.len()], vec![0.0; space.len()]);
    let (mut spread, mut converge) = (0, 0);
    for _ in 0..steps {
        step(&mut t, &space, p, 2e6, &mut elev, &mut carried, &mut uplift);
        spread += t.boundary.iter().filter(|&&b| b == Boundary::Spreading).count();
        converge += t
            .boundary
            .iter()
            .filter(|&&b| matches!(b, Boundary::Subduction | Boundary::Collision | Boundary::IslandArc))
            .count();
    }
    (space, t, cont0, spread, converge, uplift)
}

#[test]
fn plates_spread_converge_and_keep_continents() {
    let p = TectonicParams { plate_count: 8, rift_rate_per_myr: 0.0, ..Default::default() };
    let (space, t, cont0, spread, converge, uplift) = run(&p, 20);
    assert!(t.plate.iter().all(|&k| (k as usize) < t.plates.len()));
    assert!(spread > 0, "no spreading ridges");
    assert!(converge > 0, "no convergent boundaries");
    assert!(uplift.iter().any(|&u| u > 0.0));
    let cont1 = t.continental_fraction(&space);
    assert!(cont1 > 0.5 * cont0, "continents vanished: {cont0} -> {cont1}");
}

#[test]
fn slow_plates_still_move() {
    // A plate moving a fraction of a cell per step must still travel:
    // cumulative rotation means no sticking.
    let space = crate::grid::uniform(5, 0);
    let mut elev = vec![-4000.0; space.len()];
    let p = TectonicParams {
        plate_count: 1,
        plate_speed_min_cm_yr: 1.0,
        plate_speed_max_cm_yr: 1.0,
        pole_wander_deg_per_myr: 0.0,
        rift_rate_per_myr: 0.0,
        plume_initial_count: 0,
        plume_rate_per_myr: 0.0,
        ..Default::default()
    };
    // Mark one continent-sized patch and follow it.
    let pole = {
        let t = Tectonics::new(&space, &elev, 0.0, &p, 6.371e6, 9);
        normalize(t.plates[0].omega)
    };
    let start_dir = normalize(cross(pole, [0.3, 0.2, 0.9]));
    for (i, e) in elev.iter_mut().enumerate() {
        if dot(space.sample_pos(i), start_dir) > 0.97 {
            *e = 500.0;
        }
    }
    let mut t = Tectonics::new(&space, &elev, 0.0, &p, 6.371e6, 9);
    let marker = |t: &Tectonics| -> V3 {
        let mut c = [0.0; 3];
        for i in 0..space.len() {
            if t.continental[i] {
                c = add(c, space.sample_pos(i));
            }
        }
        normalize(c)
    };
    let before = marker(&t);
    let (mut carried, mut uplift) = (vec![0.0; space.len()], vec![0.0; space.len()]);
    // 1 cm/yr for 0.2 Myr steps = 2 km per step, far below the ~290 km cell.
    for _ in 0..500 {
        step(&mut t, &space, &p, 2e5, &mut elev, &mut carried, &mut uplift);
    }
    let moved_km = dot(before, marker(&t)).clamp(-1.0, 1.0).acos_d() * 6371.0;
    // 100 Myr × 1 cm/yr = 1000 km of travel (less off the plate's equator).
    assert!(moved_km > 300.0, "slow plate stuck: moved {moved_km:.0} km");
}

#[test]
fn big_plates_rift() {
    let p = TectonicParams { plate_count: 3, rift_rate_per_myr: 0.2, ..Default::default() };
    let (_, t, _, _, _, _) = run(&p, 20);
    assert!(t.rifts > 0, "no rifts");
    assert!(t.active_plates() > 3);
}

#[test]
fn belt_width_is_physical() {
    use super::particles::belt_passes;
    // 300 km on the fixture's ~110 km cells is the old three passes; finer
    // cells take more passes for the same width.
    assert_eq!(belt_passes(300.0, 110.0), 3);
    assert_eq!(belt_passes(300.0, 72.0), 7);
    assert_eq!(belt_passes(0.0, 72.0), 0);
}

#[test]
fn scatter_conserves_crust_volume_and_rides_with_the_plate() {
    let space = crate::grid::uniform(4, 0);
    let p = TectonicParams { plate_count: 3, rift_rate_per_myr: 0.0, plume_initial_count: 0, plume_rate_per_myr: 0.0, ..Default::default() };
    let mut elev: Vec<f64> = space.samples().iter().map(|q| if q[2] > 0.3 { 500.0 } else { -4000.0 }).collect();
    let mut t = Tectonics::new(&space, &elev, 0.0, &p, 6.371e6, 3);
    let (mut load, mut uplift) = (vec![0.0; space.len()], vec![0.0; space.len()]);
    for _ in 0..5 {
        step(&mut t, &space, &p, 2e5, &mut elev, &mut load, &mut uplift);
    }
    let volume = |t: &Tectonics| -> f64 {
        let h = t.handles();
        (0..t.particles.len())
            .filter(|&k| t.particles.state(k) == sim_space::particles::State::Surface)
            .map(|k| t.particles.attr(h.thickness)[k] * t.particles.areas()[k])
            .sum()
    };
    // Erode a kilometre off one interior leaf: the particles lose exactly
    // that volume.
    let i = (0..space.len()).find(|&i| t.boundary[i] == Boundary::Interior && t.thickness_m[i] > 2000.0).unwrap();
    let all: Vec<u32> = (0..space.len() as u32).collect();
    t.scatter(&space, &load, &all); // what the last tick left (margins eroded)
    let before = volume(&t);
    t.thickness_m[i] -= 1000.0;
    t.scatter(&space, &load, &all);
    let lost = before - volume(&t);
    let want = 1000.0 * space.area(i);
    assert!((lost - want).abs() < 1e-9 * want.max(1.0), "lost {lost}, want {want}");
}

#[test]
fn particles_move_rigidly_and_keep_the_sphere_covered() {
    let p = TectonicParams { plate_count: 8, rift_rate_per_myr: 0.0, ..Default::default() };
    let (space, t, _, _, _, _) = run(&p, 30);
    // World positions are the plate rotations of the frame positions.
    let rot: Vec<_> = t.plates.iter().map(|pl| pl.rotation).collect();
    let pos = t.particles.world_positions(&rot);
    for k in 0..t.particles.len() {
        let r = mat3_apply(&rot[t.particles.plates()[k] as usize], t.particles.rest()[k]);
        assert_eq!(pos[k], r);
        assert!((length(r) - 1.0).abs() < 1e-12);
    }
    // Gaps and trenches roughly balance: the surface particles' area stays
    // near the sphere's (port plan §4.6 bookkeeping), and every leaf is a
    // plate's.
    let ratio = t.surface_area_ratio();
    assert!((0.9..1.15).contains(&ratio), "surface particle area {ratio} of 4π");
    assert!(t.plate.iter().all(|&k| (k as usize) < t.plates.len()));
    let (shown, hidden) = t.area_split(&space);
    assert!(hidden < 0.05, "hidden overlap {hidden} (shown {shown})");
}

#[test]
fn new_ocean_floor_is_young_and_old_floor_subducts() {
    let p = TectonicParams { plate_count: 10, rift_rate_per_myr: 0.0, ..Default::default() };
    let (space, t, _, spread, _, _) = run(&p, 40);
    assert!(spread > 0);
    assert!(t.inserted > 0, "no crust made at ridges");
    // Ridge leaves carry younger floor than the ocean at large (the gather
    // mixes a kernel's width of flank crust in, ~435 km at level 5).
    let mean = |f: &dyn Fn(usize) -> bool| -> f64 {
        let v: Vec<usize> = (0..space.len()).filter(|&i| !t.continental[i] && f(i)).collect();
        v.iter().map(|&i| t.age_myr[i]).sum::<f64>() / v.len().max(1) as f64
    };
    let (ridge, all) = (mean(&|i| t.boundary[i] == Boundary::Spreading), mean(&|_| true));
    assert!(ridge < 0.7 * all, "ridge floor {ridge:.1} Myr, all ocean {all:.1} Myr");
    // Slabs went under and were removed.
    assert!(t.subducted_area_sr > 0.0 || t.crust_lost_collision > 0);
}

#[test]
fn old_margins_start_subducting() {
    // Any floor counts as old and the chance is high: plates with ocean
    // beside their own continent split there, and the split-off ocean
    // closes on the continent.
    let p = TectonicParams {
        plate_count: 6,
        rift_rate_per_myr: 0.0,
        subduction_start_age_myr: 0.0,
        subduction_start_rate_per_myr: 1.0,
        ..Default::default()
    };
    let (space, t, _, _, _, _) = run(&p, 3);
    assert!(t.subduction_starts > 0, "no subduction started");
    assert!(t.plate.iter().all(|&k| (k as usize) < t.plates.len()) && space.len() == t.plate.len());
    // Off: nothing starts.
    let off = TectonicParams { subduction_start_rate_per_myr: 0.0, ..p };
    let (_, t, _, _, _, _) = run(&off, 3);
    assert_eq!(t.subduction_starts, 0);
}

#[test]
fn going_under_conserves_continental_crust() {
    use sim_space::particles::{CrustType, State};
    let p = TectonicParams { plate_count: 4, rift_rate_per_myr: 0.0, ..Default::default() };
    let space = crate::grid::uniform(5, 0);
    let elev: Vec<f64> = space.samples().iter().map(|q| if q[2] > 0.3 { 500.0 } else { -4000.0 }).collect();
    let mut t = Tectonics::new(&space, &elev, 0.0, &p, 6.371e6, 3);
    let h = t.handles();
    // A continental particle folded into a leaf of another plate: its
    // whole crust volume waits there to thicken the leaf.
    let k = (0..t.particles.len()).find(|&k| t.particles.crust(k) == CrustType::Continental).unwrap();
    let i = (0..space.len()).find(|&i| t.plate[i] != t.particles.plates()[k]).unwrap();
    let vol = t.particles.attr(h.tectonic)[k] * t.particles.areas()[k];
    let before = t.pending_m[i] * space.area(i);
    t.go_under(&space, &p, &h, i, k);
    assert_eq!(t.particles.state(k), State::Dead);
    let gained = t.pending_m[i] * space.area(i) - before;
    assert!((gained - vol).abs() < 1e-9 * vol, "gained {gained}, crust {vol}");
    // Ocean floor goes under as a slab, counted as subducted area.
    let k = (0..t.particles.len()).find(|&k| t.particles.crust(k) == CrustType::Oceanic).unwrap();
    t.go_under(&space, &p, &h, i, k);
    assert!(matches!(t.particles.state(k), State::Subducting { .. }));
    assert!(t.subducted_acc_sr > 0.0);
}

#[test]
fn small_patches_merge_and_hidden_crust_folds() {
    let p = TectonicParams { plate_count: 8, rift_rate_per_myr: 0.0, ..Default::default() };
    let off = TectonicParams { hidden_fold_myr: 0.0, merge_area: 0.0, ..p.clone() };
    let (space, on, _, _, _, _) = run(&p, 30);
    let (_, off, _, _, _, _) = run(&off, 30);
    assert!(on.hidden_folded > 0 && on.merged > 0, "folded {} merged {}", on.hidden_folded, on.merged);
    assert!(off.hidden_folded == 0 && off.merged == 0);
    // Fewer particles for the same sphere, less of them hidden.
    let count = |t: &Tectonics| (0..t.particles.len()).filter(|&k| t.particles.state(k) == sim_space::particles::State::Surface).count();
    assert!(count(&on) < count(&off), "particles {} with merging vs {} without", count(&on), count(&off));
    let (h_on, h_off) = (on.area_split(&space).1, off.area_split(&space).1);
    assert!(h_on <= h_off, "hidden {h_on} vs {h_off}");
    let ratio = on.surface_area_ratio();
    assert!((0.9..1.15).contains(&ratio), "surface particle area {ratio} of 4π");
}

#[test]
fn merging_conserves_crust_volume_and_area() {
    use sim_space::particles::State;
    let p = TectonicParams { plate_count: 4, rift_rate_per_myr: 0.0, ..Default::default() };
    let space = crate::grid::uniform(5, 0);
    let elev: Vec<f64> = space.samples().iter().map(|q| if q[2] > 0.3 { 500.0 } else { -4000.0 }).collect();
    let mut t = Tectonics::new(&space, &elev, 0.0, &p, 6.371e6, 3);
    t.rest_leaf = t.particles.rest().iter().map(|&r| space.locate(r) as u32).collect();
    let h = t.handles();
    let (a, b) = (0, space.adjacent(0).next().unwrap());
    let parts = &t.particles;
    let vol = |k: usize| parts.attr(h.tectonic)[k] * parts.areas()[k];
    let (v, area) = (vol(a) + vol(b), parts.areas()[a] + parts.areas()[b]);
    t.merge(&space, &h, a, b);
    assert_eq!(t.particles.state(b), State::Dead);
    let got = t.particles.attr(h.tectonic)[a] * t.particles.areas()[a];
    assert!((got - v).abs() < 1e-9 * v && (t.particles.areas()[a] - area).abs() < 1e-15);
}

#[test]
fn plate_fragments_join_their_neighbour() {
    let space = crate::grid::uniform(5, 4);
    let elev = vec![-3000.0; space.len()];
    let p = TectonicParams::default();
    let mut t = Tectonics::new(&space, &elev, 0.0, &p, 6.371e6, 3);
    // Carve a small piece of plate 0 out of the middle of another plate's
    // leaves: a leaf and its edge neighbours, relabelled with their
    // particles.
    let inner = (0..space.len()).find(|&i| t.plate[i] != 0 && space.adjacent(i).all(|j| t.plate[j] == t.plate[i])).unwrap();
    let host = t.plate[inner];
    let piece: Vec<usize> = std::iter::once(inner).chain(space.adjacent(inner)).collect();
    let rot = t.plates.iter().map(|pl| pl.rotation).collect::<Vec<_>>();
    let pos = t.particles.world_positions(&rot);
    for (q, &x) in pos.iter().enumerate() {
        if piece.contains(&space.locate(x)) {
            t.particles.set_plate(q, 0);
            t.particles.set_rest(q, sim_space::particles::to_rest(&rot[0], x));
        }
    }
    for &i in &piece {
        t.plate[i] = 0;
    }
    let (_, before) = t.plate_pieces(&space);
    t.merge_fragments(&space, &p);
    let (_, after) = t.plate_pieces(&space);
    assert_eq!(after.len(), before.len() - 1, "the fragment is gone");
    for &i in &piece {
        assert_eq!(t.plate[i], host);
    }
    let pos2 = t.particles.world_positions(&t.plates.iter().map(|pl| pl.rotation).collect::<Vec<_>>());
    for (q, &x) in pos.iter().enumerate() {
        if piece.contains(&space.locate(x)) {
            assert_eq!(t.particles.plates()[q], host);
            assert!(length(sub3(pos2[q], x)) < 1e-12, "particles don't move");
        }
    }
}

fn sub3(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[test]
fn co_moving_plates_fuse_without_moving_crust() {
    let space = crate::grid::uniform(5, 4);
    let mut elev = vec![-3000.0; space.len()];
    let p = TectonicParams {
        plate_count: 2,
        rift_rate_per_myr: 0.0,
        subduction_start_rate_per_myr: 0.0,
        plume_initial_count: 0,
        plume_rate_per_myr: 0.0,
        pole_wander_deg_per_myr: 0.0,
        fuse_myr: 4.0,
        ..Default::default()
    };
    let mut t = Tectonics::new(&space, &elev, 0.0, &p, 6.371e6, 3);
    // The second plate turns exactly as the first.
    t.plates[1].omega = t.plates[0].omega;
    t.plates[1].omega_next = t.plates[0].omega;
    let rot = t.plates.iter().map(|pl| pl.rotation).collect::<Vec<_>>();
    let pos = t.particles.world_positions(&rot);
    t.lifecycle(&space, &p, 6.371e6, 2.0);
    assert_eq!(t.plates_fused, 0, "not yet: they must move together for fuse_myr");
    t.lifecycle(&space, &p, 6.371e6, 2.0);
    assert_eq!(t.plates_fused, 1);
    assert_eq!(t.active_plates(), 1);
    let pos2 = t.particles.world_positions(&t.plates.iter().map(|pl| pl.rotation).collect::<Vec<_>>());
    for (a, b) in pos.iter().zip(&pos2) {
        assert!(length(sub3(*a, *b)) < 1e-12, "fusing moves no crust");
    }
    // And the fused plate keeps going.
    let (mut load, mut uplift) = (vec![0.0; space.len()], vec![0.0; space.len()]);
    step(&mut t, &space, &p, 1e5, &mut elev, &mut load, &mut uplift);
    assert_eq!(t.active_plates(), 1);
}

#[test]
fn diverging_plates_do_not_fuse() {
    let space = crate::grid::uniform(5, 4);
    let elev = vec![-3000.0; space.len()];
    let p = TectonicParams { plate_count: 2, fuse_myr: 2.0, weld_myr: 2.0, ..Default::default() };
    let mut t = Tectonics::new(&space, &elev, 0.0, &p, 6.371e6, 3);
    t.plates[1].omega = scale3(t.plates[0].omega, -1.0);
    for _ in 0..5 {
        t.lifecycle(&space, &p, 6.371e6, 2.0);
    }
    assert_eq!(t.plates_fused, 0);
    assert_eq!(t.active_plates(), 2);
}

#[test]
fn a_consumed_plate_accretes_to_the_plate_it_meets() {
    // Every plate counts as consumed (no ocean share needed, any size):
    // each converging pair loses one plate per step, its crust kept.
    let space = crate::grid::uniform(5, 4);
    let elev: Vec<f64> = space.samples().iter().map(|q| if q[2] > 0.3 { 500.0 } else { -4000.0 }).collect();
    let p = TectonicParams { plate_count: 6, consumed_ocean_share: 1.0, terrane_max_fraction: 1.0, ..Default::default() };
    let mut t = Tectonics::new(&space, &elev, 0.0, &p, 6.371e6, 3);
    let area = |t: &Tectonics| t.particles.areas().iter().enumerate().filter(|&(q, _)| t.particles.is_alive(q)).map(|(_, a)| a).sum::<f64>();
    let (a0, n0) = (area(&t), t.active_plates());
    t.lifecycle(&space, &p, 6.371e6, 1.0);
    assert!(t.plates_consumed > 0);
    assert!(t.active_plates() < n0);
    assert!((area(&t) - a0).abs() < 1e-12, "accretion keeps every particle");
    // No particle is left on a plate without leaves.
    let mut owns = vec![false; t.plates.len()];
    for &k in &t.plate {
        owns[k as usize] = true;
    }
    for q in 0..t.particles.len() {
        if t.particles.state(q) == sim_space::particles::State::Surface {
            assert!(owns[t.particles.plates()[q] as usize]);
        }
    }
}

#[test]
fn euler_poles_come_from_the_forces_and_scatter() {
    // With no pull toward the spin axis, the poles the plate forces give
    // are spread over latitudes (isotropic: mean |lat| ~33°), not stacked
    // at the spin axis as `pole_alignment` 0.6 made them.
    let p = TectonicParams { plate_count: 10, rift_rate_per_myr: 0.0, ..Default::default() };
    let (_, t, _, _, _, _) = run(&p, 30);
    let lats: Vec<f64> = (0..t.plates.len())
        .filter(|&k| t.plate.contains(&(k as u16)) && length(t.plates[k].omega) > 0.0)
        .map(|k| normalize(t.plates[k].omega)[2].abs().clamp(0.0, 1.0).asin().to_degrees())
        .collect();
    let mean = lats.iter().sum::<f64>() / lats.len() as f64;
    assert!(mean < 60.0, "poles stack at the spin axis: {lats:?}");
    assert!(lats.iter().any(|&l| l < 45.0), "no pole away from the spin axis: {lats:?}");
}

fn scale3(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
