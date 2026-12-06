use crate::dmath::DetMath;
use crate::mesh::{MAT3_IDENTITY, Mesh, V3, add, cross, dot, length, mat3_apply, mat3_mul, mat3_transpose, normalize};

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

fn run(p: &TectonicParams, steps: usize) -> (Mesh, Tectonics, f64, usize, usize, Vec<f64>) {
    let mesh = Mesh::icosphere(5);
    let mut elev: Vec<f64> = mesh.pos.iter().map(|q| if q[2] > 0.3 { 500.0 } else { -4000.0 }).collect();
    let mut t = Tectonics::new(&mesh, &elev, 0.0, p, 6.371e6, 3);
    let cont0 = t.continental_fraction(&mesh);
    let (mut carried, mut uplift, mut scratch) = (vec![0.0; mesh.len()], Vec::new(), Vec::new());
    let (mut spread, mut converge) = (0, 0);
    for _ in 0..steps {
        t.step(&mesh, p, 0.0, 6.371e6, 2e6, &mut elev, &mut carried, &mut uplift, &mut scratch);
        spread += t.boundary.iter().filter(|&&b| b == Boundary::Spreading).count();
        converge += t
            .boundary
            .iter()
            .filter(|&&b| matches!(b, Boundary::Subduction | Boundary::Collision | Boundary::IslandArc))
            .count();
    }
    (mesh, t, cont0, spread, converge, uplift)
}

#[test]
fn plates_spread_converge_and_keep_continents() {
    let p = TectonicParams { plate_count: 8, rift_rate_per_myr: 0.0, ..Default::default() };
    let (mesh, t, cont0, spread, converge, uplift) = run(&p, 20);
    assert!(t.plate.iter().all(|&k| (k as usize) < t.plates.len()));
    assert!(spread > 0, "no spreading ridges");
    assert!(converge > 0, "no convergent boundaries");
    assert!(uplift.iter().any(|&u| u > 0.0));
    let cont1 = t.continental_fraction(&mesh);
    assert!(cont1 > 0.5 * cont0, "continents vanished: {cont0} -> {cont1}");
}

#[test]
fn slow_plates_still_move() {
    // A plate moving a fraction of a cell per step must still travel:
    // cumulative rotation means no sticking.
    let mesh = Mesh::icosphere(5);
    let mut elev = vec![-4000.0; mesh.len()];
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
    let mut t = Tectonics::new(&mesh, &elev, 0.0, &p, 6.371e6, 9);
    // Mark one continent-sized patch and follow it.
    let marker = |e: &[f64]| -> V3 {
        let mut c = [0.0; 3];
        for (i, &h) in e.iter().enumerate() {
            if h > 0.0 {
                c = add(c, mesh.pos[i]);
            }
        }
        normalize(c)
    };
    let pole = normalize(t.plates[0].omega);
    let start_dir = normalize(cross(pole, [0.3, 0.2, 0.9]));
    for (i, e) in elev.iter_mut().enumerate() {
        if dot(mesh.pos[i], start_dir) > 0.97 {
            *e = 500.0;
            t.continental[i] = true;
        }
    }
    let before = marker(&elev);
    let (mut carried, mut uplift, mut scratch) = (vec![0.0; mesh.len()], Vec::new(), Vec::new());
    // 1 cm/yr for 0.2 Myr steps = 2 km per step, far below the ~240 km cell.
    for _ in 0..500 {
        t.step(&mesh, &p, 0.0, 6.371e6, 2e5, &mut elev, &mut carried, &mut uplift, &mut scratch);
    }
    let moved_km = dot(before, marker(&elev)).clamp(-1.0, 1.0).acos_d() * 6371.0;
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
