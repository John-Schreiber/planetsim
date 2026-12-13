//! Baseline sanity checks for Earth-today (`DESIGN 8` / `M4`) and
//! parent-rock fertility CO2 balance (`M2`) ahead of S2's absolute carbon
//! calibration.

use sim::scenario::Scenario;
use sim::{Params, World};

/// `earth-today` relaxes cleanly and holds a habitable, oxic, low-CH4 modern
/// baseline over 5 Myr without runaway cooling or boiling.
#[test]
fn earth_today_baseline() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/earth-today");
    let scen = Scenario::read(&dir).expect("read earth-today");
    let p = scen.params().expect("earth-today params");
    let space = sim::grid::uniform(scen.manifest.level as u8, scen.manifest.seed as u64);
    let fields = scen.fields(&space, &p).expect("earth-today fields");
    let mut w = World::assemble(space, fields, scen.manifest.seed, p);
    if let Some(ref r) = scen.manifest.relax {
        sim::scenario::relax(&mut w, r);
    }
    let t_relax = w.climate.global_mean_c;
    let co2_relax = w.params.climate.co2_ppm();

    for _ in 0..50 {
        w.step(1e5);
    }
    let t_5myr = w.climate.global_mean_c;
    let co2_5myr = w.params.climate.co2_ppm();
    let o2 = w.params.climate.o2_bar.get();
    let ch4 = w.params.climate.ch4_ubar.get();

    eprintln!(
        "earth-today baseline: relax T={t_relax:.2} °C CO2={co2_relax:.0} ppm -> +5 Myr T={t_5myr:.2} °C CO2={co2_5myr:.0} ppm O2={o2:.3} bar CH4={ch4:.3} µbar"
    );

    assert!(t_relax.is_finite() && (5.0..25.0).contains(&t_relax), "relax T={t_relax:.2} °C");
    assert!(t_5myr.is_finite() && (4.0..25.0).contains(&t_5myr), "+5 Myr T={t_5myr:.2} °C");
    assert!((100.0..2000.0).contains(&co2_5myr), "+5 Myr CO2={co2_5myr:.0} ppm");
    assert!((0.05..0.5).contains(&o2), "+5 Myr O2={o2:.3} bar");
    assert!(ch4 < 20.0, "oxic CH4 should stay low, got {ch4:.3} µbar");
    assert!(w.life.totals.biomass > 0.01, "modern biosphere should persist");
}

/// Default generated planet with parent-rock fertility on (`M2`) holds
/// bounded CO2 and temperate climate over 20 Myr without runaway drift.
#[test]
fn generated_parent_rock_co2_baseline() {
    let mut w = World::new(5, 1, Params::default());
    let t0 = w.climate.global_mean_c;
    let co2_0 = w.params.climate.co2_ppm();
    for _ in 0..200 {
        w.step(1e5);
    }
    let t20 = w.climate.global_mean_c;
    let co2_20 = w.params.climate.co2_ppm();
    let sea = w.params.sea_level_m;
    let mut land_cells = 0usize;
    let mut fertile_sum = 0.0;
    for i in 0..w.space.len() {
        if w.elevation()[i] > sea {
            land_cells += 1;
            fertile_sum += w.soil_fertility()[i];
        }
    }
    let mean_soil = if land_cells > 0 { fertile_sum / land_cells as f64 } else { 0.0 };

    eprintln!(
        "generated L4 seed 1: t=0 T={t0:.2} °C CO2={co2_0:.0} ppm -> +20 Myr T={t20:.2} °C CO2={co2_20:.0} ppm soil={mean_soil:.3}"
    );

    assert!(mean_soil > 0.05 && mean_soil < 2.0, "parent-rock soil fertility out of range: {mean_soil:.3}");
    assert!((5.0..25.0).contains(&t20), "+20 Myr T={t20:.2} °C");
    assert!((150.0..1500.0).contains(&co2_20), "+20 Myr CO2={co2_20:.0} ppm");
}
