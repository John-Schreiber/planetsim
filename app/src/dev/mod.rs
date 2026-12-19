//! Developer & verification tools: frame benchmarking, demo automation,
//! telemetry logging, and CPU/GPU shader parity tests.

pub(crate) mod bench;
pub(crate) mod demo;
pub(crate) mod parity;
pub(crate) mod telemetry;

use bevy::prelude::*;

/// Registers frame benchmarking (`PLANETSIM_BENCH`), scripted demos
/// (`PLANETSIM_DEMO`), and telemetry logging (`out/viewer.jsonl`).
pub(crate) struct DevPlugin;

impl Plugin for DevPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(bench::DiagnosticsPlugin)
            .init_resource::<telemetry::Telemetry>()
            .add_systems(
                Update,
                (
                    demo::demo.after(crate::ui::inspect::inspect_controls),
                    bench::run.after(demo::demo),
                    bench::note_sim_time,
                    bench::visible_report.after(bench::run),
                )
                    .in_set(crate::AppSet::Camera),
            )
            .add_systems(Update, crate::util::watch::check)
            .add_systems(Update, telemetry::write_telemetry.in_set(crate::AppSet::PostUi));
    }
}
