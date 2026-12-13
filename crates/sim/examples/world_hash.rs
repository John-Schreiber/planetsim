//! A fingerprint of a world's whole state over time, for the cross-platform
//! check (`scripts/crossplatform.ps1`, DESIGN item 17): steps a world and
//! prints, at evenly spaced checkpoints, the time and a 64-bit FNV-1a hash
//! of `World::snapshot_bytes()`. Two builds or platforms that agree print
//! the same lines; the first line that differs says when they parted.
//! Comparing printed summaries (the `life` example) missed any state the
//! summary doesn't show.
//!
//!     cargo ex world_hash -- [level] [seed] [myr] [checkpoints] [key=value ...]
//!
//! Defaults: level 5, seed 2, 150 Myr, 15 checkpoints (the `life` run the
//! check used before). Knobs as in `life`.

use sim::{Params, World};

/// FNV-1a, 64-bit: tiny, stable across platforms and Rust versions (std's
/// `DefaultHasher` is neither promised).
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let level: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2);
    let myr: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(150.0);
    let checkpoints: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(15).max(1);
    let mut params = Params::default();
    for kv in args.iter().skip(5) {
        let (k, v) = kv.split_once('=').expect("key=value");
        params.set_knob_text(k, v).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut world = World::new(level, seed, params);
    let dt = sim::world::Params::default().step_yr;
    let steps = (myr * 1e6 / dt) as usize;
    let every = (steps / checkpoints).max(1);
    let print = |w: &World| {
        let bytes = w.snapshot_bytes().expect("snapshot");
        // `World::digest` too: it stays equal when only the saved shape
        // changes (a new knob or field), which the byte hash can't.
        println!("{:8.2} Myr  {:016x}  {} bytes  digest {:016x}", w.time_yr / 1e6, fnv1a(&bytes), bytes.len(), w.digest());
    };
    print(&world);
    for s in 1..=steps {
        world.step(dt);
        if s % every == 0 || s == steps {
            print(&world);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fnv1a;

    #[test]
    fn fnv_reference_values() {
        // Published FNV-1a 64 test vectors.
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }
}
