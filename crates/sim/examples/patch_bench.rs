//! Time the focus patch's step by phase:
//! `cargo run --release -p sim --example patch_bench -- [n] [myr] [nowind] [nosalt]`.

use std::time::Instant;

use sim::patch::{Patch, PatchParams};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let n: usize = args.first().and_then(|s| s.parse().ok()).unwrap_or(256);
    let myr: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let has = |f: &str| args.iter().any(|a| a == f);
    let params = PatchParams { wind: !has("nowind"), salt: !has("nosalt"), ..PatchParams::default() };
    let mut p = Patch::plateau(n, 1, params);
    let dt = 2000.0;
    let steps = (myr * 1e6 / dt).round() as usize;
    let start = Instant::now();
    for _ in 0..steps {
        p.step(dt);
    }
    let s = start.elapsed().as_secs_f64();
    let l = n as f64 * p.g.dx;
    let (river, rim, width) = p.profile_stats(0.6 * l);
    println!("{n}² for {myr} Myr: {s:.2} s ({:.2} ms/step) | depth {:.0} m, width {:.1} km", 1000.0 * s / steps as f64, rim - river, width / 1000.0);
    println!("phases (ms/step): {}", p.timings.report(steps));
    let ms = |d: std::time::Duration| 1000.0 * d.as_secs_f64() / steps as f64;
    println!("route parts (ms/step): fill {:.2}  receivers {:.2}  order+accumulate {:.2}", ms(p.flow.parts[0]), ms(p.flow.parts[1]), ms(p.flow.parts[2]));
}
