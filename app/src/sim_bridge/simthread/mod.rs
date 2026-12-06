//! The simulation thread: owns the planet, steps it at the target game
//! speed, runs forecasts on a separate pool, and publishes frames for the
//! viewer about ten times a second.

pub(crate) mod economy;
pub(crate) mod io;
pub(crate) mod protocol;
pub(crate) mod runner;

use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use crate::sim_bridge::mailbox::SimMailbox;

pub(crate) use io::{repo_dir, scenario_dirs};
pub(crate) use protocol::{
    Background, Command, Frame, KnobOp, Link, Start, VIEW_TIME, background_pool, cores, lower_priority, view_time,
};
pub(crate) use runner::run_sim;

/// Handle to a spawned simulation thread and its latest-frame slot.
pub(crate) struct SimHandle {
    pub(crate) link: Link,
    pub(crate) frame: Arc<Mutex<Option<Frame>>>,
}

/// Spawn the simulation thread for `start` and return the command channel and
/// shared frame slot.
pub(crate) fn spawn(start: Start, mailbox: SimMailbox) -> SimHandle {
    let (tx, rx) = mpsc::channel();
    let frame = Arc::new(Mutex::new(None));
    let out = frame.clone();
    thread::spawn(move || run_sim(start, rx, out, mailbox));
    SimHandle { link: Link { tx }, frame }
}
