//! Coupled run: plates, uplift, climate, rivers. Exports maps.
//!
//!   cargo run --release -p sim --example erode -- [level] [myr] [seed] [knob=value ...]
//!
//! e.g. `-- 7 100 1 planet.rotation=12 interior.rift_rate=0.05`
//!
//! Writes out/erode_*.png (terrain) and out/final_{precip,temp,plates}.png.

use sim::dmath::DetMath;
use std::time::{Duration, Instant};

use sim::render::Layer;
use sim::{Params, World};

fn save(world: &World, path: &str, layer: Layer) {
    let (w, h) = (2048, 1024);
    let rgb = sim::render::equirect(world, w, h, layer);
    image::save_buffer(path, &rgb, w as u32, h as u32, image::ColorType::Rgb8).expect("write png");
}

fn report(world: &World) {
    let s = world.stats();
    println!(
        "t = {:>5.1} Myr | plates {:>2} (rifts {:>2}) | land {:>4.1}% (crust {:>4.1}%) | max {:>5.0} m | mean land {:>4.0} m | lakes {:>4.1}% | T {:>5.1} C | land P {:.2} m/yr",
        world.time_yr / 1e6,
        world.plates.active_plates(),
        world.plates.rifts,
        100.0 * s.land_fraction,
        100.0 * s.continental_fraction,
        s.max_elevation_m,
        s.mean_land_elevation_m,
        100.0 * s.lake_fraction_of_land,
        s.global_mean_temp_c,
        s.mean_land_precip_m_yr,
    );
    let (mut age_sum, mut ocean_n) = (0.0, 0usize);
    for i in 0..world.space.len() {
        if !world.crust.continental[i] {
            age_sum += world.crust.age_myr[i];
            ocean_n += 1;
        }
    }
    println!("    sea level {:+.0} m, mean ocean-floor age {:.0} Myr", s.sea_level_m, age_sum / ocean_n.max(1) as f64);
    let speeds: Vec<f64> = world
        .plates
        .plates
        .iter()
        .enumerate()
        .filter(|(k, _)| world.crust.plate.contains(&(*k as u16)))
        .map(|(_, p)| p)
        .map(|p| (p.omega[0].powi(2) + p.omega[1].powi(2) + p.omega[2].powi(2)).sqrt() * world.params.radius_m * 100.0)
        .collect();
    println!(
        "    plate speeds (cm/yr): mean {:.1}, max {:.1}; spreading {:.4} sr/step, subducting {:.4}",
        speeds.iter().sum::<f64>() / speeds.len().max(1) as f64,
        speeds.iter().cloned().fold(0.0, f64::max),
        world.plates.spread_area_sr,
        world.plates.subducted_area_sr
    );
    let (cp, g) = (&world.params.climate, &world.geochem);
    let area: f64 = world.area_m2.iter().sum();
    println!(
        "    air {:.3} bar, CO2 {:.0} µbar | outgassing x{:.2} weathering x{:.2} | dust {:.3} g/m² | water: degassed {:+.0} regassed {:+.0} escaped {:+.0} comets {:+.0} m",
        cp.surface_pressure_bar(),
        cp.co2_ubar.get(),
        g.outgassing_now,
        g.weathering_now,
        world.climate_grid.climate.dust_column_g_m2,
        g.degassed_m3 / area,
        -g.regassed_m3 / area,
        -g.escaped_m3 / area,
        world.delivered_water_m3 / area,
    );
    let speed = |v: &[[f64; 2]]| v.iter().map(|v| v[0].hypot_d(v[1])).fold(0.0, f64::max);
    println!(
        "    ocean: max current {:.2} m/s (gyre part {:.2} m/s)",
        speed(&world.climate.current),
        speed(&world.climate.gyre_current)
    );
    let t = &world.plates;
    println!(
        "    crust cells: lost to collision {}, lost to gaps {}, gained by arcs {}, lost to erosion {}",
        t.crust_lost_collision, t.crust_lost_gap, t.crust_gained_arc, t.crust_lost_erosion
    );
    let t = &world.crust;
    let sea = world.params.sea_level_m;
    let mut bins = [0usize; 6];
    let edges = [-6000.0, -2000.0, -1000.0, -300.0, 0.0, 1e9];
    for i in 0..world.space.len() {
        if t.continental[i] {
            let h = world.elevation()[i] - sea;
            let b = (0..5).find(|&b| h < edges[b + 1] && h >= edges[b]).unwrap_or(0);
            bins[b] += 1;
        }
    }
    let top = (0..world.space.len()).max_by(|&a, &b| world.elevation()[a].total_cmp(&world.elevation()[b])).unwrap();
    let iso = world.params.tectonics.isostatic_elevation(t.thickness_m[top], t.continental[top], sea);
    println!(
        "    peak cell: h {:.0} m, thickness {:.1} km, isostatic {:.0} m, swell {:.0} m, uplift {:.2e} m/yr, continental {}, boundary {:?}",
        world.elevation()[top], t.thickness_m[top] / 1e3, iso, t.dynamic_topo[top], world.uplift()[top], t.continental[top], t.boundary[top]
    );
    println!("    continental crust by depth: <-2km {} | -2..-1km {} | -1km..-300 {} | -300..0 {} | land {}", bins[0], bins[1], bins[2], bins[3], bins[4]);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(7);
    let myr: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20.0);
    let seed: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
    let dt = sim::world::Params::default().step_yr;

    let t0 = Instant::now();
    let mut params = Params::default();
    for kv in args.iter().skip(4) {
        let (k, v) = kv.split_once('=').expect("knob overrides look like key=value");
        params.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}"));
        println!("knob {k} = {v}");
    }
    let mut world = World::new(level, seed, params);
    println!(
        "level {level}: {} cells, ~{:.0} km spacing, {} plates, built in {:.2?}",
        world.space.len(),
        world.spacing_km,
        world.plates.plates.len(),
        t0.elapsed()
    );
    std::fs::create_dir_all("out").expect("create out/");
    save(&world, "out/erode_0000.png", Layer::Terrain);
    save(&world, "out/start_plates.png", Layer::Plates);
    report(&world);

    let steps = (myr * 1e6 / dt).round().max(1.0) as usize;
    let mut stepping = Duration::ZERO;
    for s in 1..=steps {
        let t = Instant::now();
        world.step(dt);
        stepping += t.elapsed();
        if s % (steps / 4).max(1) == 0 || s == steps {
            save(&world, &format!("out/erode_{s:04}.png"), Layer::Terrain);
            report(&world);
        }
    }
    save(&world, "out/final_precip.png", Layer::Precipitation);
    save(&world, "out/final_temp.png", Layer::Temperature);
    save(&world, "out/final_plates.png", Layer::Plates);
    save(&world, "out/final_fertility.png", Layer::Fertility);
    println!(
        "{steps} steps of {:.0} kyr in {:.2?} ({:.1} ms/step)",
        dt / 1e3,
        stepping,
        stepping.as_secs_f64() * 1e3 / steps as f64
    );
    let tm = world.timings;
    let per = |d: Duration| d.as_secs_f64() * 1e3 / steps as f64;
    println!(
        "  per step: crust {:.1} | surface {:.1} | isostasy {:.1} | tectonics {:.1} | climate {:.1} | routing {:.1} ms",
        per(tm.crust),
        per(tm.surface),
        per(tm.isostasy),
        per(tm.tectonics),
        per(tm.climate),
        per(tm.routing)
    );
}
