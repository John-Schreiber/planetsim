//! Notice when a background thread has died. The pipeline simulation →
//! prep → smoother → renderer hands data over through mailboxes; if one
//! stage panics the others keep running on stale or empty data and nothing
//! looks wrong in the log (2026-12-19: a panic in the smoother left the cell
//! buffer empty, every bench view drew open sea). [`spawn`] starts a named
//! thread and remembers it; [`check`] (a system) logs an error naming any
//! that has stopped, once, and ends bench and demo runs with a failure.

use std::sync::Mutex;
use std::thread::JoinHandle;

use bevy::prelude::*;

static THREADS: Mutex<Vec<(&'static str, JoinHandle<()>, bool)>> = Mutex::new(Vec::new());

/// Start `f` on a thread called `name` and watch it.
pub(crate) fn spawn(name: &'static str, f: impl FnOnce() + Send + 'static) {
    let handle = std::thread::Builder::new().name(name.into()).spawn(f).expect("spawn thread");
    THREADS.lock().expect("thread list").push((name, handle, false));
}

/// Logs a stopped thread once; bench and demo runs exit with code 4.
pub(crate) fn check() {
    let mut threads = THREADS.lock().expect("thread list");
    for (name, handle, logged) in threads.iter_mut() {
        if handle.is_finished() && !*logged {
            *logged = true;
            error!("the {name} thread has stopped (it panicked or ended): what it feeds is now stale or empty");
            let cfg = crate::util::config::AppConfig::get();
            if cfg.is_bench() || cfg.demo.is_some() {
                eprintln!("FAILED: the {name} thread has stopped during a bench or demo run");
                std::process::exit(4);
            }
        }
    }
}
