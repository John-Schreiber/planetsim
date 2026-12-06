//! Simulation thread bridge: background sim runner, lock-free mailboxes,
//! per-frame GPU preparation, and temporal surface smoothing.

pub(crate) mod mailbox;
pub(crate) mod prep;
pub(crate) mod simthread;
pub(crate) mod smooth;
