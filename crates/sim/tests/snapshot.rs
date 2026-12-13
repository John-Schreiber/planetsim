//! Snapshots restore a planet exactly: loading and running on matches never
//! having saved, bit for bit.

use sim::snapshot::{self, FORMAT, MAGIC, SnapshotError};
use sim::{Params, World};

const DT: f64 = 1e5;

fn tmp(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("planetsim-snapshot-{tag}-{}.psnap", std::process::id()))
}

fn stepped(level: u32, seed: u32, steps: usize) -> World {
    let mut w = World::new(level, seed, Params::default());
    for _ in 0..steps {
        w.step(DT);
    }
    w
}

#[test]
fn save_load_replays_exactly() {
    // 1.5 Myr in: a plate step, climate updates and life have all run.
    let mut a = stepped(4, 9, 15);
    let path = tmp("replay");
    a.save(&path).unwrap();
    let mut b = World::load(&path).unwrap();
    let info = snapshot::peek(&path).unwrap();
    let size = std::fs::metadata(&path).unwrap().len();
    std::fs::remove_file(&path).ok();
    assert_eq!((info.seed, info.level, info.time_yr), (9, 4, a.time_yr));
    assert!(!info.data.is_empty(), "the header lists the data files read");
    assert!(info.data_differences().is_empty(), "same process, same data: {:?}", info.data_differences());
    eprintln!("level 4 snapshot: {size} bytes");

    assert!(a.snapshot_bytes().unwrap() == b.snapshot_bytes().unwrap(), "state differs right after load");
    // Long enough for several plate steps, climate updates and speciation.
    for _ in 0..30 {
        a.step(DT);
        b.step(DT);
    }
    assert!(a.snapshot_bytes().unwrap() == b.snapshot_bytes().unwrap(), "futures diverge after load");
}

#[test]
fn clone_round_trip_in_memory() {
    let a = stepped(3, 2, 5);
    let b = World::from_snapshot_bytes(&a.snapshot_bytes().unwrap()).unwrap();
    assert!(a.snapshot_bytes().unwrap() == b.snapshot_bytes().unwrap());
    assert_eq!(b.coast.kind.len(), b.space.len(), "coast restored on load");
    assert_eq!(b.coast.scores.len(), b.space.len(), "coast scores restored on load");
}

#[test]
fn refuses_other_files_and_formats() {
    let path = tmp("bad");
    std::fs::write(&path, b"definitely not a planet").unwrap();
    assert!(matches!(World::load(&path), Err(SnapshotError::NotASnapshot)));
    let mut other = MAGIC.to_vec();
    other.extend_from_slice(&(FORMAT + 1).to_le_bytes());
    std::fs::write(&path, &other).unwrap();
    let err = snapshot::peek(&path).unwrap_err();
    std::fs::remove_file(&path).ok();
    assert!(matches!(err, SnapshotError::Format { found, expected } if found == FORMAT + 1 && expected == FORMAT));
}
