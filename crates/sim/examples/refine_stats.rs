//! Measure live refinement (0d plan §3.3 & §5 D3):
//! floor & budget held, stocks & crust volume conserved, and apply time vs
//! median tick time.
//!
//! Usage: `cargo ex refine_stats -- [level=7] [seed=1] [steps=24]`

use std::time::Instant;

use sim::changes::Ease;
use sim::{Params, World};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(7);
    let seed: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let steps: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(24);

    let t_init = Instant::now();
    let mut w = World::new(level, seed, Params::default());
    let init_s = t_init.elapsed().as_secs_f64();
    let budget = w.active_refine_budget();
    let floor = w.level() as u8;

    println!(
        "refine_stats: level={level} seed={seed} steps={steps} init={init_s:.2}s leaves={} budget={budget} levels={:?}",
        w.space.len(),
        w.space.level_counts()
    );

    let mut tick_ms = Vec::with_capacity(steps);
    let mut apply_ms = Vec::with_capacity(steps);
    let mut max_leaves = w.space.len();
    let mut min_level_seen = w.space.keys().iter().map(|k| k.level()).min().unwrap_or(0);
    let mut max_crust_gap = 0.0f64;
    let mut total_splits = 0usize;
    let mut total_merges = 0usize;
    let mut balanced_ok = w.space.is_balanced();

    let region_keys_0 = w.life.space.keys().to_vec();

    for step in 0..steps {
        let apply_before = w.timings.refine_apply;
        let t0 = Instant::now();
        w.tick();
        let dt_ms = t0.elapsed().as_secs_f64() * 1e3;
        let ap_ms = (w.timings.refine_apply - apply_before).as_secs_f64() * 1e3;

        tick_ms.push(dt_ms);
        if ap_ms > 0.0 {
            apply_ms.push(ap_ms);
        }

        let splits = w.changes.iter().filter(|c| c.class == Ease::Refine).count();
        let merges = w.changes.iter().filter(|c| c.class == Ease::Coarsen).count();
        total_splits += splits;
        total_merges += merges;

        max_leaves = max_leaves.max(w.space.len());
        let lo = w.space.keys().iter().map(|k| k.level()).min().unwrap_or(0);
        min_level_seen = min_level_seen.min(lo);
        balanced_ok &= w.space.is_balanced();

        let tr = w.crust_grid.transfer(&w.space);
        let leaf_vol = tr.leaf_total(&w.crust.thickness_m);
        let grid_vol = tr.grid_total(&w.plates.thickness_m);
        let gap = (leaf_vol - grid_vol).abs() / grid_vol.max(1e-30);
        max_crust_gap = max_crust_gap.max(gap);

        if step < 8 || step + 1 == steps || splits > 0 || merges > 0 {
            println!(
                "  tick {:>2}: leaves={:>6} (+{:>3} / -{:>3}) tick={:>6.1} ms  apply={:>5.1} ms  crust_gap={:.2e}  levels={:?}",
                step + 1,
                w.space.len(),
                splits,
                merges,
                dt_ms,
                ap_ms,
                gap,
                w.space.level_counts()
            );
        }
    }

    // Isolated stock + crust-volume conservation test across a remap pass on the live world:
    let mut stock_gap = 0.0f64;
    let mut crust_remap_gap = 0.0f64;
    if let Some(ice_f) = w.fields.find("core:ice") {
        let before_ice = w.fields.total_raw(ice_f, &w.space);
        let reg_f = w.fields.find("core:regolith").unwrap();
        let before_reg = w.fields.total_raw(reg_f, &w.space);
        let before_crust: f64 = w.crust.thickness_m.iter().zip(w.space.areas()).map(|(t, a)| t * a).sum();
        let mut clone = w.clone();
        let r = clone.space.refine(|i, k| i % 97 == 0 && k.level() < 12);
        clone.fields.remap(&r, &clone.space);
        let remapped_crust = sim_space::fields::remap_intensive(&clone.crust.thickness_m, &r, &clone.space);
        let after_ice = clone.fields.total_raw(ice_f, &clone.space);
        let after_reg = clone.fields.total_raw(reg_f, &clone.space);
        let after_crust: f64 = remapped_crust.iter().zip(clone.space.areas()).map(|(t, a)| t * a).sum();
        let g_ice = (after_ice - before_ice).abs() / before_ice.abs().max(1.0);
        let g_reg = (after_reg - before_reg).abs() / before_reg.abs().max(1.0);
        stock_gap = g_ice.max(g_reg);
        crust_remap_gap = (after_crust - before_crust).abs() / before_crust.abs().max(1.0);
    }

    tick_ms.sort_by(f64::total_cmp);
    apply_ms.sort_by(f64::total_cmp);
    let median_tick = tick_ms[tick_ms.len() / 2];
    let median_apply = if apply_ms.is_empty() { 0.0 } else { apply_ms[apply_ms.len() / 2] };
    let mean_apply = if apply_ms.is_empty() { 0.0 } else { apply_ms.iter().sum::<f64>() / apply_ms.len() as f64 };
    let apply_pct = if median_tick > 0.0 { 100.0 * median_apply / median_tick } else { 0.0 };
    let region_keys_ok = w.life.space.keys() == region_keys_0.as_slice();

    println!("\nSummary:");
    println!("  floor held      : {} (min level seen = {min_level_seen}, floor = {floor})", min_level_seen >= floor);
    println!("  budget held     : {} (max leaves = {max_leaves} / budget = {budget})", max_leaves <= budget);
    println!("  2:1 balanced    : {balanced_ok}");
    println!("  region keys     : {}", if region_keys_ok { "unchanged" } else { "CHANGED" });
    println!("  total changes   : +{total_splits} splits, -{total_merges} merges across {} apply passes", apply_ms.len());
    println!("  crust remap gap : {crust_remap_gap:.3e} (target < 1e-11; live grid/leaf gap = {max_crust_gap:.3e})");
    println!("  stock remap gap : {stock_gap:.3e} (target < 1e-11)");
    println!(
        "  median tick     : {median_tick:.1} ms  |  apply median={median_apply:.1} ms (mean={mean_apply:.1} ms, {apply_pct:.1}% of median tick; target <= 15%)"
    );

    assert!(min_level_seen >= floor, "floor violated");
    assert!(max_leaves <= budget, "budget exceeded");
    assert!(balanced_ok, "tree lost 2:1 balance");
    assert!(region_keys_ok, "region keys changed");
    assert!(crust_remap_gap < 1e-11, "crust volume not conserved on remap: {crust_remap_gap}");
    assert!(stock_gap < 1e-11, "stock remap not conserved: {stock_gap}");
}
