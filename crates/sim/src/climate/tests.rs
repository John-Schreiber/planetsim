use std::f64::consts::PI;

use crate::dmath::DetMath;
use crate::units::In;

use super::wind::gauss;
use super::{Climate, ClimateParams, annual_insolation, cell_boundaries};

#[test]
fn insolation_matches_earth() {
    let eps = 23.44f64.to_radians();
    let eq = annual_insolation(1361.0, eps, 0.0);
    let pole = annual_insolation(1361.0, eps, PI / 2.0);
    assert!((410.0..425.0).contains(&eq), "equator {eq}");
    assert!((165.0..180.0).contains(&pole), "pole {pole}");
    // Global mean is S0/4 whatever the tilt.
    for tilt in [0.0f64, 23.44, 60.0, 90.0] {
        let n = 400;
        let mean: f64 = (0..n)
            .map(|k| {
                let x = -1.0 + (k as f64 + 0.5) * 2.0 / n as f64;
                annual_insolation(1361.0, tilt.to_radians(), x.asin_d())
            })
            .sum::<f64>()
            / n as f64;
        assert!((mean - 1361.0 / 4.0).abs() < 1.0, "tilt {tilt}: {mean}");
    }
    // High obliquity warms the poles more than the equator.
    assert!(annual_insolation(1361.0, 1.4, PI / 2.0) > annual_insolation(1361.0, 1.4, 0.0));
}

#[test]
fn earthlike_temperatures_and_co2_warms() {
    let space = crate::grid::uniform(4, 0);
    let h = vec![-1000.0; space.len()];
    let p = ClimateParams::default();
    let mut c = Climate::new(&space);
    c.update(&p, &space, &h, 0.0, 6.371e6, 30, true, None);
    let eq = c.band_temp_c[p.bands / 2];
    let pole = c.band_temp_c[p.bands - 1];
    assert!((20.0..35.0).contains(&eq), "equator {eq}");
    assert!((-40.0..-5.0).contains(&pole), "pole {pole}");
    let base = c.global_mean_c;

    let warm = ClimateParams { co2_ubar: In::new(560.0), ..p };
    c.update(&warm, &space, &h, 0.0, 6.371e6, 30, true, None);
    assert!(c.global_mean_c > base + 1.0, "doubling CO2: {base} -> {}", c.global_mean_c);
}

#[test]
fn rotation_sets_cells() {
    let at = |hours: f64| cell_boundaries(&ClimateParams { rotation_hours: hours, ..Default::default() });
    assert_eq!(at(24.0), vec![0.0, 30.0, 60.0, 90.0]);
    assert!(at(6.0).len() > 4, "fast spin: more cells");
    assert_eq!(at(24.0 * 20.0), vec![0.0, 90.0], "slow spin: one cell");
}

#[test]
fn subtropics_drier_than_itcz() {
    let space = crate::grid::uniform(5, 0);
    let h = vec![-1000.0; space.len()];
    let mut c = Climate::new(&space);
    c.update(&ClimateParams::default(), &space, &h, 0.0, 6.371e6, 160, true, None);
    let mean_in = |lo: f64, hi: f64| {
        let v: Vec<f64> = (0..space.len()).filter(|&i| (lo..hi).contains(&c.lat_deg[i].abs())).map(|i| c.precip_m_yr[i]).collect();
        v.iter().sum::<f64>() / v.len() as f64
    };
    let (itcz, subtropics) = (mean_in(0.0, 5.0), mean_in(22.0, 30.0));
    assert!(itcz > 1.5 * subtropics, "itcz {itcz} subtropics {subtropics}");
}

#[test]
fn high_ridge_blocks_and_deflects_wind() {
    // A tall north–south ridge in the westerlies should block the eastward
    // flow on its windward flank and turn it along the ridge.
    let space = crate::grid::uniform(5, 0);
    let h: Vec<f64> = space
        .samples()
        .iter()
        .map(|p| {
            let (lon, lat) = crate::geom::to_lon_lat(*p);
            if (lat.to_degrees() - 45.0).abs() < 15.0 { 4000.0 * gauss(lon.to_degrees(), 0.0, 4.0) - 10.0 } else { -1000.0 }
        })
        .collect();
    // Total upslope flow on the windward flank, with and without blocking.
    let climb = |stability: f64| {
        let p = ClimateParams {
            wind_smoothing_passes: 0,
            orographic_smoothing_passes: 0,
            static_stability_per_s: stability,
            ..Default::default()
        };
        let mut c = Climate::new(&space);
        c.update(&p, &space, &h, 0.0, 6.371e6, 1, true, None);
        let blocked = (0..space.len()).filter(|&i| c.blocking[i] > 0.5).count();
        let up: f64 = (0..space.len()).filter(|&i| h[i] > 1500.0).map(|i| c.upslope_m_s[i].max(0.0)).sum();
        (blocked, up)
    };
    let (blocked_stable, up_stable) = climb(0.02);
    let (blocked_weak, up_weak) = climb(0.001);
    assert!(blocked_stable > 0, "stable air should be blocked somewhere");
    assert!(blocked_weak * 5 < blocked_stable, "weakly stable air should mostly pass over: {blocked_weak} vs {blocked_stable}");
    assert!(up_stable < 0.7 * up_weak, "blocking should cut upslope flow: {up_stable} vs {up_weak}");
}
