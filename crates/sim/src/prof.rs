//! Named wall-clock spans for the tick profile (`examples/profile.rs`).
//!
//! Off by default: a span then costs one relaxed atomic load. The profile
//! example turns it on after its warm-up and prints the totals. Spans may
//! nest (a name with a `/` is a part of its parent by convention) and may be
//! taken on any thread; the totals are timings only and never feed back into
//! the simulation.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static ON: AtomicBool = AtomicBool::new(false);
static COUNTS: Mutex<Vec<(&'static str, u64)>> = Mutex::new(Vec::new());
static TOTALS: Mutex<Vec<(&'static str, Duration)>> = Mutex::new(Vec::new());

/// Start or stop collecting; starting clears the totals.
pub fn enable(on: bool) {
    if on {
        TOTALS.lock().unwrap().clear();
        COUNTS.lock().unwrap().clear();
    }
    ON.store(on, Ordering::Relaxed);
}

/// The totals so far, in the order the names first appeared.
pub fn totals() -> Vec<(&'static str, Duration)> {
    TOTALS.lock().unwrap().clone()
}

/// Time until dropped, added to `name`'s total.
pub struct Span(Option<(&'static str, Instant)>);

#[must_use]
pub fn span(name: &'static str) -> Span {
    Span(ON.load(Ordering::Relaxed).then(|| (name, Instant::now())))
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some((name, t)) = self.0 {
            let d = t.elapsed();
            let mut totals = TOTALS.lock().unwrap();
            match totals.iter_mut().find(|(n, _)| *n == name) {
                Some((_, total)) => *total += d,
                None => totals.push((name, d)),
            }
        }
    }
}

/// Add `n` to the counter `name` (how much work a span did).
pub fn count(name: &'static str, n: u64) {
    if ON.load(Ordering::Relaxed) {
        let mut counts = COUNTS.lock().unwrap();
        match counts.iter_mut().find(|(c, _)| *c == name) {
            Some((_, total)) => *total += n,
            None => counts.push((name, n)),
        }
    }
}

/// The counters so far.
pub fn counts() -> Vec<(&'static str, u64)> {
    COUNTS.lock().unwrap().clone()
}
