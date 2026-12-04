//! The dev-build palette reload (`palette-reload` feature): a replaced
//! palette reaches every thread, and a bad file changes nothing. Its own
//! test binary, since it swaps the palette under any test running beside it.
//!
//!     cargo ftest --features palette-reload --test palette_reload

#![cfg(feature = "palette-reload")]

use sim::palette;

#[test]
fn replace_reaches_every_thread_and_bad_files_change_nothing() {
    let before = palette::get().colour.lake;
    let g0 = palette::generation();
    // A new lake colour, seen here and on a thread that cached the old one.
    let pink = "lake = \"#ff00ff\"";
    let line = palette::TEXT.lines().find(|l| l.trim_start().starts_with("lake = \"#")).expect("a lake colour");
    let text = palette::TEXT.replacen(line.trim_start(), pink, 1);
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let (seen_tx, seen_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        seen_tx.send(palette::get().colour.lake).unwrap();
        go_rx.recv().unwrap();
        seen_tx.send(palette::get().colour.lake).unwrap();
    });
    assert_eq!(seen_rx.recv().unwrap(), before);
    palette::replace(&text).expect("valid palette");
    go_tx.send(()).unwrap();
    assert_eq!(seen_rx.recv().unwrap(), [255.0, 0.0, 255.0]);
    worker.join().unwrap();
    assert_eq!(palette::generation(), g0 + 1);
    assert_eq!(palette::get().colour.lake, [255.0, 0.0, 255.0]);

    // A broken file is refused and the pink palette stays.
    assert!(palette::replace(&text.replace(pink, "lake = \"ff00ff\"")).is_err());
    assert_eq!(palette::generation(), g0 + 1);
    assert_eq!(palette::get().colour.lake, [255.0, 0.0, 255.0]);
    assert_ne!(before, [255.0, 0.0, 255.0]);
}
