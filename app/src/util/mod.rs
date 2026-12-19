//! Shared viewer utilities: startup configuration (`config`), common math and
//! coordinate conversions (`math`), and reusable background workers (`async_job`).

pub(crate) mod async_job;
pub(crate) mod config;
pub(crate) mod math;
pub(crate) mod placement;
pub(crate) mod watch;
