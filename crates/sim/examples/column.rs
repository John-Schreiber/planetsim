//! Inspect particle rock columns, bedding/joint orientations, and snapshot
//! size at 0 Myr and after plate evolution (default 500 Myr; 0e step E1).
//!
//!   cargo ex column -- [level=6] [seed=1] [myr=500]

use std::collections::BTreeMap;
use std::time::Instant;

use sim::{Params, World};
use sim_space::particles::{CrustType, State};

fn report(tag: &str, w: &World) {
    let p = &w.plates.particles;
    let cols = p.columns();
    let dips = w.plates.particle_bedding_dip_rad();
    let strikes = w.plates.particle_bedding_strike_rad();
    let joints = w.plates.particle_joint_strike_rad();
    let thicks = w.plates.particle_thickness_m();

    let (mut n_alive, mut n_cont, mut n_ocean) = (0usize, 0usize, 0usize);
    let (mut non_empty_cont, mut non_empty_ocean) = (0usize, 0usize);
    let (mut layers_cont, mut layers_ocean, mut max_layers) = (0usize, 0usize, 0usize);
    let (mut cover_cont, mut base_cont, mut dip_cont) = (0.0f64, 0.0f64, 0.0f64);
    let (mut cover_ocean, mut base_ocean, mut dip_ocean) = (0.0f64, 0.0f64, 0.0f64);
    let mut mat_thickness: BTreeMap<u16, f64> = BTreeMap::new();
    let mut sample_cont: Option<usize> = None;
    let mut sample_orogen: Option<usize> = None;
    let mut sample_ocean: Option<usize> = None;

    for (k, &dip_rad) in dips.iter().enumerate() {
        if p.state(k) != State::Surface {
            continue;
        }
        n_alive += 1;
        let col = cols.get(k);
        let depth = cols.depth(k) as f64;
        let base = w.plates.particle_basement_m(k);
        max_layers = max_layers.max(col.len());
        for l in col {
            *mat_thickness.entry(l.material).or_insert(0.0) += l.thickness as f64;
        }
        let dip_deg = dip_rad.to_degrees();
        match p.crust(k) {
            CrustType::Continental => {
                n_cont += 1;
                layers_cont += col.len();
                if !col.is_empty() {
                    non_empty_cont += 1;
                }
                cover_cont += depth;
                base_cont += base;
                dip_cont += dip_deg;
                if sample_cont.is_none() && col.len() >= 4 && dip_deg < 15.0 {
                    sample_cont = Some(k);
                }
                if sample_orogen.is_none() && !col.is_empty() && dip_deg >= 25.0 {
                    sample_orogen = Some(k);
                }
            }
            CrustType::Oceanic => {
                n_ocean += 1;
                layers_ocean += col.len();
                if !col.is_empty() {
                    non_empty_ocean += 1;
                }
                cover_ocean += depth;
                base_ocean += base;
                dip_ocean += dip_deg;
                if sample_ocean.is_none() && !col.is_empty() {
                    sample_ocean = Some(k);
                }
            }
        }
    }

    let cap = cols.capacity() as usize;
    let cols_ram_bytes = p.len() * cap * std::mem::size_of::<sim_space::columns::RockLayer>();
    let projected_150k_mb = (150_000usize * cap * std::mem::size_of::<sim_space::columns::RockLayer>()) as f64 / (1024.0 * 1024.0);
    println!("=== {tag} (t = {:.1} Myr, {} leaves, {} particles, {} surface) ===", w.time_yr / 1e6, w.space.len(), p.len(), n_alive);
    println!(
        "  shell config: cap = {cap}, keep_top = {}, keep_top_m = {:.0} m; max layers used = {max_layers}",
        cols.keep_top(),
        cols.keep_top_m()
    );
    println!(
        "  continental ({n_cont}): {non_empty_cont} non-empty, mean {:.2} layers, cover {:.0} m, basement {:.0} m, mean dip {:.1}°",
        layers_cont as f64 / n_cont.max(1) as f64,
        cover_cont / n_cont.max(1) as f64,
        base_cont / n_cont.max(1) as f64,
        dip_cont / n_cont.max(1) as f64,
    );
    println!(
        "  oceanic     ({n_ocean}): {non_empty_ocean} non-empty, mean {:.2} layers, cover {:.0} m, basement {:.0} m, mean dip {:.1}°",
        layers_ocean as f64 / n_ocean.max(1) as f64,
        cover_ocean / n_ocean.max(1) as f64,
        base_ocean / n_ocean.max(1) as f64,
        dip_ocean / n_ocean.max(1) as f64,
    );
    println!(
        "  columns RAM: {:.2} MB ({} slots × {} B); at 150k particles: {:.1} MB",
        cols_ram_bytes as f64 / (1024.0 * 1024.0),
        p.len() * cap,
        std::mem::size_of::<sim_space::columns::RockLayer>(),
        projected_150k_mb
    );

    let mut ranked: Vec<(u16, f64)> = mat_thickness.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total_thick: f64 = ranked.iter().map(|x| x.1).sum::<f64>().max(1.0);
    print!("  top materials:");
    for (id, t) in ranked.iter().take(8) {
        let name = w.material_names.get(*id as usize).map_or("?", String::as_str);
        print!(" {} {:.1}%", name.strip_prefix("core:").unwrap_or(name), 100.0 * t / total_thick);
    }
    println!();

    for (label, idx) in [("platform", sample_cont), ("orogen", sample_orogen), ("oceanic", sample_ocean)] {
        if let Some(k) = idx {
            let col = cols.get(k);
            print!(
                "  sample {label} (p#{k}, plate {}, total {:.0} m, base {:.0} m, dip {:.1}°, strike {:.0}°, joint {:.0}°): ",
                p.plates()[k],
                thicks[k],
                w.plates.particle_basement_m(k),
                dips[k].to_degrees(),
                strikes[k].to_degrees(),
                joints[k].to_degrees(),
            );
            let parts: Vec<String> = col
                .iter()
                .rev()
                .map(|l| {
                    let name = w.material_names.get(l.material as usize).map_or("?", String::as_str);
                    format!("{}({:.0}m)", name.strip_prefix("core:").unwrap_or(name), l.thickness)
                })
                .collect();
            println!("{}", parts.join(" / "));
        }
    }
}

fn measure_snapshot(tag: &str, w: &World) {
    let raw = w.snapshot_bytes().expect("snapshot_bytes");
    let path = std::env::temp_dir().join(format!("planetsim-column-{tag}-{}.psnap", std::process::id()));
    w.save(&path).expect("save");
    let disk = std::fs::metadata(&path).expect("metadata").len();
    let loaded = World::load(&path).expect("load");
    std::fs::remove_file(&path).ok();
    assert_eq!(loaded.digest(), w.digest(), "digest mismatch after snapshot round-trip");
    assert_eq!(loaded.plates.particles.columns(), w.plates.particles.columns(), "columns mismatch after snapshot round-trip");
    println!(
        "  snapshot {tag}: {:.2} MB raw, {:.2} MB deflated (.psnap), round-trip OK",
        raw.len() as f64 / (1024.0 * 1024.0),
        disk as f64 / (1024.0 * 1024.0),
    );
}

fn run_drift(level: u32, myr: f64) {
    let dt = 5e5; // 0.5 Myr/tick -> 100 ticks for 50 Myr
    let steps = (myr * 1e6 / dt).round() as usize;
    println!("=== E2 3-seed drift check: level={level}, {myr:.0} Myr ({steps} ticks @ 0.5 Myr) ===");
    println!("seed | mode    | T_mean_C | land_% | land_elev_m | sed_sea_e15 | budget_rel_err | time_s");
    for seed in [1u32, 2, 3] {
        for (label, w_erod, w_alb) in [("off", 0.0, 0.0), ("default", 0.5, 0.35)] {
            let mut params = Params::default();
            params.rock_erodibility_weight = w_erod;
            params.climate.rock_albedo_weight = w_alb;
            let t0 = Instant::now();
            let mut w = World::new(level, seed, params);
            for _ in 0..steps {
                w.step(dt);
            }
            let s = w.stats();
            let actual = w.total_column_volume_m3() + w.total_regolith_volume_m3();
            let rel_err = w.rock_budget.residual_m3(actual).abs() / w.rock_budget.scale_m3();
            println!(
                "{seed:4} | {label:7} | {:8.3} | {:6.2} | {:11.1} | {:11.3} | {:14.3e} | {:6.2}",
                w.climate_grid.climate.global_mean_c,
                s.land_fraction * 100.0,
                s.mean_land_elevation_m,
                w.sediment_to_deep_ocean_m3 / 1e15,
                rel_err,
                t0.elapsed().as_secs_f64()
            );
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("drift") {
        let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(7);
        let myr: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(50.0);
        run_drift(level, myr);
        return;
    }
    let level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(6);
    let seed: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let myr: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(500.0);

    let t0 = Instant::now();
    let mut w = World::new(level, seed, Params::default());
    println!("World::new(level={level}, seed={seed}) in {:.2} s", t0.elapsed().as_secs_f64());
    report("0 Myr", &w);
    measure_snapshot("0myr", &w);

    // Step to target Myr (dt = 0.5 Myr -> 1000 steps for 500 Myr).
    let dt = 5e5;
    let steps = (myr * 1e6 / dt).round() as usize;
    let t_step = Instant::now();
    for _ in 0..steps {
        w.step(dt);
    }
    let elapsed = t_step.elapsed().as_secs_f64();
    println!(
        "Stepped {steps} ticks ({myr:.0} Myr, dt={:.1} Myr) in {:.2} s ({:.2} ms/step)",
        dt / 1e6,
        elapsed,
        elapsed * 1e3 / steps.max(1) as f64
    );
    report(&format!("{myr:.0} Myr"), &w);
    measure_snapshot("end", &w);
}
