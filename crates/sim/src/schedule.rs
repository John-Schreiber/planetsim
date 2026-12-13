//! The world's processes and their cadences (`data/schedule.toml`,
//! sim-space §7, port plan §2.4 and §3.17).
//!
//! `schedule.toml` is the process list's one source of truth: the sim
//! registers the Rust processes below and fails at load if the table and
//! the list differ (`ScheduleConfig::check_registered`). Each world keeps a
//! [`Scheduler`] (saved), asked every tick which processes are due.
//!
//! Process kinds (port plan §2.4):
//! - **every tick** (`erosion`, `isostasy`, `impacts`, `routing`): cadence
//!   must be 1; they write state directly.
//! - **global, on a cycle** (`tectonics` plate dynamics, `cryosphere`, `climate`,
//!   `gyres`, `life`, `coast`, `data_fields`): `stagger = false`; they run
//!   on the cycle's first tick with `dt = cadence × step_yr`.
//! - **local, staggered** (`fertility`): `1/cadence` of the leaves per tick
//!   in Morton chunks; each solve writes a tendency per leaf,
//!   `(solved − current) / cadence`, applied every tick (cadence 1 writes
//!   the solution directly).

use std::sync::LazyLock;

use sim_space::schedule::ProcessId;
use sim_space::{ScheduleConfig, Scheduler};

/// Every Rust process the sim registers, in the order a tick runs them.
pub const PROCESSES: &[&str] =
    &["erosion", "impacts", "isostasy", "tectonics", "cryosphere", "climate", "gyres", "fertility", "life", "coast", "data_fields", "routing"];

/// Processes that must run every tick (cadence 1).
const EVERY_TICK: &[&str] = &["erosion", "impacts", "isostasy", "routing"];

static CONFIG: LazyLock<Result<ScheduleConfig, String>> = LazyLock::new(|| {
    let c = ScheduleConfig::load().map_err(|e| e.to_string())?;
    c.check_registered(PROCESSES)?;
    for p in EVERY_TICK {
        let s = c.spec(p).expect("registered");
        if s.cadence != 1 {
            return Err(format!("schedule.toml: {p} runs every tick (cadence 1), not {}", s.cadence));
        }
    }
    for p in PROCESSES {
        let s = c.spec(p).expect("registered");
        if !matches!(*p, "fertility" | "coast") && s.stagger && s.cadence > 1 {
            return Err(format!("schedule.toml: {p} is a global solve; it needs stagger = false"));
        }
    }
    Ok(c)
});

/// The loaded table (panics with the table's problem: a world can't run
/// without its schedule).
pub fn config() -> &'static ScheduleConfig {
    CONFIG.as_ref().unwrap_or_else(|e| panic!("schedule.toml: {e}"))
}

/// A fresh scheduler for a new world.
pub fn new_scheduler() -> Scheduler {
    Scheduler::new(config())
}

/// Handles of the scheduled (not every-tick) processes.
#[derive(Clone, Copy, Debug)]
pub struct Procs {
    pub tectonics: ProcessId,
    pub cryosphere: ProcessId,
    pub climate: ProcessId,
    pub gyres: ProcessId,
    pub fertility: ProcessId,
    pub life: ProcessId,
    pub coast: ProcessId,
    pub data_fields: ProcessId,
}

impl Procs {
    pub fn of(s: &Scheduler) -> Procs {
        let id = |n: &str| s.id(n).unwrap_or_else(|| panic!("scheduler has no process {n}"));
        Procs {
            tectonics: id("tectonics"),
            cryosphere: id("cryosphere"),
            climate: id("climate"),
            gyres: id("gyres"),
            fertility: id("fertility"),
            life: id("life"),
            coast: id("coast"),
            data_fields: id("data_fields"),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_table_matches_the_registered_processes() {
        super::config();
    }
}
