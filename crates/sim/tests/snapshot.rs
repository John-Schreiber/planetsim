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

#[test]
fn particle_columns_round_trip_and_remap_materials_by_name() {
    let mut a = stepped(3, 7, 3);
    let cols = a.plates.particles.columns();
    let non_empty = (0..cols.len()).filter(|&i| !cols.get(i).is_empty()).count();
    assert!(non_empty > 0, "initial rock columns should be populated");

    // Reverse the saved material_names table and rewrite every layer's handle
    // to simulate loading a save from a different mod/material ordering.
    let n_mats = a.material_names.len();
    let orig_layers: Vec<Vec<(String, f32, f32)>> = (0..cols.len())
        .map(|i| {
            cols.get(i)
                .iter()
                .map(|l| (a.material_names[l.material as usize].clone(), l.thickness, l.age))
                .collect()
        })
        .collect();
    let rev_map: Vec<u16> = (0..n_mats).map(|i| (n_mats - 1 - i) as u16).collect();
    a.material_names.reverse();
    a.plates.particles.columns_mut().remap_materials(&rev_map);

    let bytes = a.snapshot_bytes().unwrap();
    let b = World::from_snapshot_bytes(&bytes).unwrap();
    let b_cols = b.plates.particles.columns();
    for (i, expected) in orig_layers.iter().enumerate() {
        let got: Vec<(String, f32, f32)> = b_cols
            .get(i)
            .iter()
            .map(|l| (b.material_names[l.material as usize].clone(), l.thickness, l.age))
            .collect();
        assert_eq!(&got, expected, "column {i} material names diverged after remap");
    }
}
