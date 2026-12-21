//! Fixed camera bench views, presets, and site selection from world elevations.

use bevy::prelude::*;

use super::Ablate;
use crate::input::camera::{EYE_HEIGHT_M, LEGACY_LOW_ALTITUDE as MIN_ALTITUDE};
use crate::render::flow::FlowMode;
use crate::util::config::AppConfig;

/// Band 0 eye height (1.7 m, L1-2g), in metres: a negative `View::altitude`
/// is metres above ground, turned into radii of the shown planet by [`radii`].
pub(super) const EYE_ALTITUDE: f64 = -EYE_HEIGHT_M;
/// Band 1 hover altitude (100 m, L1-2g), in metres as [`EYE_ALTITUDE`].
pub(super) const HOVER_ALTITUDE: f64 = -100.0;

/// The shown planet's radius (m, `f32` bits), set by the runner each frame
/// from `Globe::radius_m`; 0 until then.
static RADIUS_M: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(super) fn set_radius_m(r: f32) {
    RADIUS_M.store(r.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// A view altitude in planet radii: positive values are radii already,
/// negative ones metres (`EYE_ALTITUDE`, `HOVER_ALTITUDE`) over the shown
/// planet's radius (roadmap cleanup 9; the same numbers on Earth).
pub(super) fn radii(altitude: f64) -> f64 {
    if altitude >= 0.0 {
        return altitude;
    }
    let r = f32::from_bits(RADIUS_M.load(std::sync::atomic::Ordering::Relaxed));
    let r = if r > 0.0 { r } else { crate::render::globe::default_radius_m() };
    -altitude / r as f64
}

/// Where a view looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Site {
    /// The home view's direction.
    Home,
    /// The highest land: mountains, where close-up detail costs most.
    Rugged,
    /// The open sea farthest from land: waves and sea glint.
    Sea,
    /// The greenest land: forest canopy (the crown tile only runs there).
    Green,
    /// The barest, driest land that is not under ice: rock and loose ground without plants or snow.
    Dry,
    /// Bare land where two rocks meet: a cell halfway between its darkest and lightest neighbours.
    Rocks,
    /// A coast with land and sea in about equal parts around it: where the
    /// per-pixel coast (`PixelCoast`) works.
    Coast,
}

pub(super) struct View {
    pub(super) name: &'static str,
    pub(super) site: Site,
    /// Globe radii above the ground (38 km ≈ 0.006).
    pub(super) altitude: f64,
    /// Camera yaw rate, radians per second: a steady pan (0 = still).
    pub(super) pan: f32,
    /// Settle time, seconds.
    pub(super) settle: f32,
    /// With day and night on and the sun held at (elevation, azimuth from
    /// the camera's forward), degrees; `None`: lit mode, light over the
    /// shoulder, as the bench always had.
    pub(super) sun: Option<(f32, f32)>,
    /// Wind or current streaks shown (F key; `flow.rs`), to price them.
    pub(super) flow: FlowMode,
    /// A cut in the ground shader, to price one part of it.
    pub(super) ablate: Ablate,
    /// The plants' sway held at this time (ms), for motion frames; below 0 it runs.
    pub(super) sway_ms: i64,
    /// Radians added to the automatic horizon tilt (`Orbit::look_pitch`):
    /// the limb view looks up to the horizon.
    pub(super) look_up: f32,
    /// A zoom sweep (`SWEEP_*`) from `altitude` to `sweep_lo` and
    /// back, every frame logged, instead of a still view.
    pub(super) sweep: bool,
    /// Lowest altitude reached by a zoom sweep (planet radii).
    pub(super) sweep_lo: f64,
    /// Land and sea decided per pixel on the tiles (`PixelCoast`, the
    /// default); off draws the vertex coast, to price it.
    pub(super) pixel_coast: bool,
    /// The aurora's pictures: the camera this many degrees from the magnetic
    /// pole on the midnight side, facing it, the sun held opposite
    /// (`aurora::pole_view`); the site and `sun` are ignored.
    pub(super) pole: Option<f64>,
    /// With `pole`: degrees the sun is tipped below the pole's horizon.
    pub(super) pole_tip: f64,
    /// With `pole`: whether the aurora is drawn (off prices it by difference).
    pub(super) aurora: bool,
}

/// A still view over the rugged site at 38 km: what the views below differ
/// from (`..STILL`).
const STILL: View = View {
    name: "",
    site: Site::Rugged,
    altitude: 0.006,
    pan: 0.0,
    settle: 4.0,
    sun: None,
    flow: FlowMode::Off,
    ablate: Ablate::Nothing,
    sway_ms: -1,
    look_up: 0.0,
    sweep: false,
    sweep_lo: MIN_ALTITUDE,
    pixel_coast: true,
    pole: None,
    pole_tip: 0.0,
    aurora: true,
};

// ANCHOR: views
const VIEWS: &[View] = &[
    View { name: "globe", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, ..STILL },
    View { name: "orbit-150km", site: Site::Rugged, altitude: 0.024, ..STILL },
    // Globe tiles from 100 km (it once sat just above the focus patch's
    // trigger, 0.015; the patch was removed 2026-12-20).
    View { name: "land-100km", altitude: 0.016, ..STILL },
    View { name: "land-38km", site: Site::Rugged, altitude: 0.006, ..STILL },
    View { name: "land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, ..STILL },
    View { name: "land-38km-pan", site: Site::Rugged, altitude: 0.006, pan: 0.01, settle: 2.0, ..STILL },
    View { name: "sea-38km", site: Site::Sea, altitude: 0.006, ..STILL },
    View { name: "sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, ..STILL },
    // Day and night on, the sun held (docs/deprecated/light-weather-water.md): noon
    // prices the real-sky path against the lit-mode views above; the rest
    // are for looks at sunset.
    View { name: "day-globe", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, sun: Some((6.0, 60.0)), ..STILL },
    View { name: "noon-land-38km", site: Site::Rugged, altitude: 0.006, sun: Some((60.0, 150.0)), ..STILL },
    View { name: "dusk-land-38km", site: Site::Rugged, altitude: 0.006, sun: Some((4.0, 30.0)), ..STILL },
    View { name: "dusk-land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, sun: Some((2.0, 150.0)), ..STILL },
    View { name: "afterglow-land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, sun: Some((-1.0, 150.0)), ..STILL },
    View { name: "noon-sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, sun: Some((50.0, 180.0)), ..STILL },
    View { name: "dusk-sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, sun: Some((3.0, 0.0)), ..STILL },
    // Stand-ins (DESIGN item 30): forest canopy (the crown tile), and wind
    // and current streaks, priced against the same views without them.
    View { name: "wind-globe", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, flow: FlowMode::Wind, ..STILL },
    View { name: "wind-land-38km", site: Site::Rugged, altitude: 0.006, flow: FlowMode::Wind, ..STILL },
    View { name: "forest-38km", site: Site::Green, altitude: 0.006, ..STILL },
    View { name: "forest-lowest", site: Site::Green, altitude: MIN_ALTITUDE, ..STILL },
    View { name: "currents-sea-38km", site: Site::Sea, altitude: 0.006, flow: FlowMode::Currents, ..STILL },
    // LoD bench (docs/deprecated/lod-optimization.md §3): the limb at a grazing angle
    // (DESIGN 24); land-100km is after orbit-150km, above.
    View { name: "limb", altitude: 0.3, look_up: 0.45, ..STILL },
    // From the globe to the lowest camera and back (`SWEEP_*`), logging every
    // frame to out/bench-sweep.jsonl.
    View { name: "zoom-sweep", altitude: crate::input::camera::HOME_ALTITUDE, sweep: true, settle: 6.0, ..STILL },
    // L1-2g / K2: fly-in from home view down to 1.7 m eye height, plus band 0 eye & band 1 hover views.
    View { name: "fly-in-eye", altitude: crate::input::camera::HOME_ALTITUDE, sweep: true, sweep_lo: EYE_ALTITUDE, settle: 6.0, ..STILL },
    View { name: "land-hover", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "land-eye", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    // Plants priced: each view with plants off (`Ablate::NoPlants`) beside it.
    View { name: "forest-eye", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "forest-eye-no-plants", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, ablate: Ablate::NoPlants, settle: 6.0, ..STILL },
    View { name: "forest-10m", site: Site::Green, altitude: -10.0, look_up: 0.2, ..STILL },
    View { name: "forest-10m-no-plants", site: Site::Green, altitude: -10.0, look_up: 0.2, ablate: Ablate::NoPlants, settle: 6.0, ..STILL },
    View { name: "forest-hover", site: Site::Green, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "forest-hover-no-plants", site: Site::Green, altitude: HOVER_ALTITUDE, look_up: 0.15, ablate: Ablate::NoPlants, settle: 6.0, ..STILL },
    // Wind sway: the same eye view in a short sequence, half a second of wind apart,
    // for checking there is no shared pulse.
    View { name: "forest-eye-wind-a", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, sway_ms: 100000, ..STILL },
    View { name: "forest-eye-wind-b", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, sway_ms: 100500, ..STILL },
    View { name: "forest-eye-wind-c", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, sway_ms: 101000, ..STILL },
    View { name: "land-eye-no-plants", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ablate: Ablate::NoPlants, settle: 6.0, ..STILL },
    View { name: "land-hover-no-plants", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ablate: Ablate::NoPlants, settle: 6.0, ..STILL },
    View { name: "land-38km-no-plants", site: Site::Rugged, altitude: 0.006, ablate: Ablate::NoPlants, settle: 6.0, ..STILL },
    // The per-pixel coast (`PixelCoast`), priced against the vertex coast
    // on the same views (a uniform switch: no shader rebuild).
    View { name: "coast-globe", site: Site::Coast, altitude: crate::input::camera::HOME_ALTITUDE, ..STILL },
    View { name: "coast-globe-vertex", site: Site::Coast, altitude: crate::input::camera::HOME_ALTITUDE, pixel_coast: false, ..STILL },
    View { name: "coast-38km", site: Site::Coast, altitude: 0.006, ..STILL },
    View { name: "coast-38km-vertex", site: Site::Coast, altitude: 0.006, pixel_coast: false, ..STILL },
    View { name: "coast-lowest", site: Site::Coast, altitude: MIN_ALTITUDE, ..STILL },
    View { name: "coast-lowest-vertex", site: Site::Coast, altitude: MIN_ALTITUDE, pixel_coast: false, ..STILL },
    // The aurora (aurora.rs), each view with and without it, for its cost:
    // the oval over the limb from orbit, the limb edge-on, and the ground
    // under it looking up.
    View { name: "aurora-orbit", altitude: 0.6, look_up: 0.70, pole: Some(62.0), ..STILL },
    View { name: "aurora-orbit-off", altitude: 0.6, look_up: 0.70, pole: Some(62.0), aurora: false, ..STILL },
    View { name: "aurora-limb", altitude: 0.15, look_up: 0.62, pole: Some(55.0), ..STILL },
    View { name: "aurora-limb-off", altitude: 0.15, look_up: 0.62, pole: Some(55.0), aurora: false, ..STILL },
    View { name: "aurora-ground", altitude: EYE_ALTITUDE, look_up: 0.85, pole: Some(30.0), ..STILL },
    View { name: "aurora-ground-off", altitude: EYE_ALTITUDE, look_up: 0.85, pole: Some(30.0), aurora: false, ..STILL },
    // From above the night pole (polar night), looking straight down at the
    // dark disc and the oval round it, and from over the oval's midnight side.
    View { name: "aurora-pole", altitude: 1.0, look_up: 0.0, pole: Some(4.0), pole_tip: 30.0, ..STILL },
    View { name: "aurora-pole-off", altitude: 1.0, look_up: 0.0, pole: Some(4.0), pole_tip: 30.0, aurora: false, ..STILL },
    View { name: "aurora-over", altitude: 0.5, look_up: 0.0, pole: Some(23.0), pole_tip: 30.0, ..STILL },
    View { name: "aurora-over-off", altitude: 0.5, look_up: 0.0, pole: Some(23.0), pole_tip: 30.0, aurora: false, ..STILL },
    // Ablations (`Ablate`): the ground shader cut to flat colour, and the bump
    // noise off. Last and grouped, since each change of ablation recompiles
    // the ground shader (a longer settle covers it).
    View { name: "globe-flat", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, ablate: Ablate::Flat, settle: 6.0, ..STILL },
    View { name: "land-38km-flat", ablate: Ablate::Flat, ..STILL },
    View { name: "land-lowest-flat", altitude: MIN_ALTITUDE, ablate: Ablate::Flat, ..STILL },
    View { name: "land-38km-no-bump", ablate: Ablate::NoBump, settle: 6.0, ..STILL },
    View { name: "land-lowest-no-bump", altitude: MIN_ALTITUDE, ablate: Ablate::NoBump, ..STILL },
];
// ANCHOR_END: views

/// Views run only when named (`PLANETSIM_BENCH_VIEWS`, `bench-frame.ps1
/// -Views`): the land views with the vertex coast, and more cuts of the
/// ground shader, for pricing its parts (worklogs/2026-12-13-frame-time.md).
const EXTRA_VIEWS: &[View] = &[
    // Ground pictures away from the snow: a bare, dry site and a green one.
    View { name: "green-eye-no-bump", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, ablate: Ablate::NoBump, settle: 6.0, ..STILL },
    View { name: "dry-38km-no-bump", site: Site::Dry, altitude: 0.006, ablate: Ablate::NoBump, settle: 6.0, ..STILL },
    // The owner's picture: ~1500 km over land, where single odd rock cells show as spots.
    View { name: "land-1500km", site: Site::Rugged, altitude: 0.233, ..STILL },
    View { name: "land-350km", site: Site::Rugged, altitude: 0.055, ..STILL },
    View { name: "land-1500km-no-bump", site: Site::Rugged, altitude: 0.233, ablate: Ablate::NoBump, settle: 6.0, ..STILL },
    View { name: "dry-hover-no-bump", site: Site::Dry, altitude: HOVER_ALTITUDE, look_up: 0.15, ablate: Ablate::NoBump, settle: 6.0, ..STILL },
    View { name: "green-hover-no-bump", site: Site::Green, altitude: HOVER_ALTITUDE, look_up: 0.15, ablate: Ablate::NoBump, settle: 6.0, ..STILL },
    View { name: "dry-38km", site: Site::Dry, altitude: 0.006, ..STILL },
    View { name: "dry-hover", site: Site::Dry, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "dry-eye", site: Site::Dry, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "rocks-1500km", site: Site::Rocks, altitude: 0.235, ..STILL },
    View { name: "rocks-350km", site: Site::Rocks, altitude: 0.055, ..STILL },
    View { name: "rocks-100km", site: Site::Rocks, altitude: 0.0157, ..STILL },
    View { name: "rocks-38km", site: Site::Rocks, altitude: 0.006, ..STILL },
    View { name: "rocks-hover", site: Site::Rocks, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    // The sea ice by day, from the magnetic pole's far side toward a sun 20 degrees up at the pole.
    View { name: "sea-ice-orbit", altitude: 0.5, look_up: 0.2, pole: Some(12.0), pole_tip: -20.0, aurora: false, ..STILL },
    View { name: "sea-ice-38km", altitude: 0.006, look_up: 0.3, pole: Some(8.0), pole_tip: -20.0, aurora: false, ..STILL },
    View { name: "green-hover", site: Site::Green, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "green-eye", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "globe-vertex", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, pixel_coast: false, ..STILL },
    View { name: "land-38km-vertex", pixel_coast: false, ..STILL },
    View { name: "land-lowest-vertex", altitude: MIN_ALTITUDE, pixel_coast: false, ..STILL },
    View { name: "land-38km-no-wall", ablate: Ablate::NoWall, settle: 6.0, ..STILL },
    View { name: "land-lowest-no-wall", altitude: MIN_ALTITUDE, ablate: Ablate::NoWall, ..STILL },
    View { name: "land-38km-no-haze", ablate: Ablate::NoHaze, settle: 6.0, ..STILL },
    View { name: "land-lowest-no-haze", altitude: MIN_ALTITUDE, ablate: Ablate::NoHaze, ..STILL },
    View { name: "land-38km-ref", ..STILL },
    View { name: "land-lowest-ref", altitude: MIN_ALTITUDE, ..STILL },
    View { name: "land-38km-x-nonoise", ablate: Ablate::NoCoastNoise, settle: 6.0, ..STILL },
    View { name: "land-lowest-x-nonoise", altitude: MIN_ALTITUDE, ablate: Ablate::NoCoastNoise, ..STILL },
    View { name: "coast-38km-x-nonoise", site: Site::Coast, ablate: Ablate::NoCoastNoise, ..STILL },
    // Ground-view pricing (worklogs/2026-12-18-ground-view-speed.md): eye and hover with one cut each.
    View { name: "land-eye-ref", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "land-eye-flat", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ablate: Ablate::Flat, settle: 6.0, ..STILL },
    View { name: "land-eye-no-wall", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ablate: Ablate::NoWall, settle: 6.0, ..STILL },
    View { name: "land-eye-no-haze", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ablate: Ablate::NoHaze, settle: 6.0, ..STILL },
    View { name: "land-eye-no-bump", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ablate: Ablate::NoBump, settle: 6.0, ..STILL },
    View { name: "land-eye-x-nonoise", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ablate: Ablate::NoCoastNoise, settle: 6.0, ..STILL },
    View { name: "land-eye-lit-plain", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ablate: Ablate::LitPlain, settle: 6.0, ..STILL },
    View { name: "land-hover-lit-plain", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ablate: Ablate::LitPlain, settle: 6.0, ..STILL },
    View { name: "land-eye-vertex", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, pixel_coast: false, ..STILL },
    View { name: "land-hover-ref", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "land-hover-flat", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ablate: Ablate::Flat, settle: 6.0, ..STILL },
    View { name: "land-hover-no-wall", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ablate: Ablate::NoWall, settle: 6.0, ..STILL },
    View { name: "land-hover-no-haze", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ablate: Ablate::NoHaze, settle: 6.0, ..STILL },
    View { name: "land-hover-no-bump", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ablate: Ablate::NoBump, settle: 6.0, ..STILL },
    View { name: "land-hover-x-nonoise", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ablate: Ablate::NoCoastNoise, settle: 6.0, ..STILL },
    View { name: "land-hover-vertex", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, pixel_coast: false, ..STILL },
    // L1-2g: band 0 eye view (1.7 m) and band 1 hover view (100 m) per scenes.toml preset (ground only for now).
    View { name: "lava_field-eye", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "lava_field-hover", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "mat_shore-eye", site: Site::Coast, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "mat_shore-hover", site: Site::Coast, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "burned_slope-eye", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "burned_slope-hover", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "weird_forest-eye", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "weird_forest-hover", site: Site::Green, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "karst_upland-eye", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "karst_upland-hover", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "glacier_front-eye", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "glacier_front-hover", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "river_reach-eye", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "river_reach-hover", site: Site::Green, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "surf_coast-eye", site: Site::Coast, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "surf_coast-hover", site: Site::Coast, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "fault_fans-eye", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "fault_fans-hover", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "alpine_slope-eye", site: Site::Rugged, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "alpine_slope-hover", site: Site::Rugged, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "stand_mosaic-eye", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "stand_mosaic-hover", site: Site::Green, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
    View { name: "grazed_plain-eye", site: Site::Green, altitude: EYE_ALTITUDE, look_up: 0.25, ..STILL },
    View { name: "grazed_plain-hover", site: Site::Green, altitude: HOVER_ALTITUDE, look_up: 0.15, ..STILL },
];

/// The views to run: all of `VIEWS`, or those named in
/// `PLANETSIM_BENCH_VIEWS` (comma-separated, e.g. `globe,land-38km`), which
/// may also name `EXTRA_VIEWS`.
pub(super) fn views() -> Vec<&'static View> {
    match AppConfig::get().bench_views.as_deref() {
        None => VIEWS.iter().collect(),
        Some(w) => VIEWS.iter().chain(EXTRA_VIEWS).filter(|v| w.iter().any(|n| n == v.name)).collect(),
    }
}

/// How many sites `find_sites` returns (`Site` and `site_index`).
pub(super) const SITES: usize = 7;

pub(super) fn site_index(s: Site) -> usize {
    match s {
        Site::Home => 0,
        Site::Rugged => 1,
        Site::Sea => 2,
        Site::Green => 3,
        Site::Coast => 4,
        Site::Dry => 5,
        Site::Rocks => 6,
    }
}

/// (pitch, yaw) that put the camera over a Bevy direction.
fn aim(d: Vec3) -> (f32, f32) {
    (d.y.clamp(-1.0, 1.0).asin(), d.x.atan2(d.z))
}

/// The sites, from the world's elevations: the highest land, the sea
/// cell farthest from any land, the greenest land and a coast (sampled, so it costs a few ms once).
pub(super) fn find_sites(globe: &crate::render::globe::Globe) -> Option<[(f32, f32); SITES]> {
    let t = &globe.topology;
    let n = t.len().min(globe.elevation.len());
    // The green site needs the shown colours (sent with every terrain frame).
    if n == 0 || globe.terrain_colors.len() < n {
        return None;
    }
    let sea = globe.sea_level;
    let dir = |i: usize| crate::to_bevy(t.pos[i]).normalize();
    let land: Vec<Vec3> = (0..n).filter(|&i| globe.elevation[i] > sea).map(dir).collect();
    let high = (0..n).filter(|&i| globe.elevation[i] > sea).max_by(|&a, &b| globe.elevation[a].total_cmp(&globe.elevation[b]))?;
    let far = (0..n)
        .step_by(7)
        .filter(|&i| globe.elevation[i] <= sea)
        .map(|i| {
            let d = dir(i);
            let nearest = land.iter().map(|l| l.dot(d)).fold(-1.0f32, f32::max);
            (i, nearest)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(high, |(i, _)| i);
    // Greenest country: green over the mean of red and blue in the shown
    // colour, summed over a cell and two rings of neighbours, all land (so
    // not a green sliver of coast, where the view would look out to sea).
    let green = |i: usize| match globe.terrain_colors.get(i) {
        Some(c) if globe.elevation[i] > sea => c[1] - 0.5 * (c[0] + c[2]),
        _ => f32::NEG_INFINITY,
    };
    let country = |i: usize| {
        let mut sum = green(i);
        for &j in t.neighbors(i) {
            sum += green(j as usize);
            for &k in t.neighbors(j as usize) {
                sum += green(k as usize);
            }
        }
        sum
    };
    let lush = (0..n).filter(|&i| globe.elevation[i] > sea).max_by(|&a, &b| country(a).total_cmp(&country(b))).unwrap_or(high);
    // The coast: a land cell on the sea whose two rings are closest to half
    // land, half sea (a stretch of shore, not a cape or an inlet).
    let is_land = |i: usize| globe.elevation[i] > sea;
    let balance = |i: usize| {
        let mut d = 0i32;
        for &j in t.neighbors(i) {
            for &k in t.neighbors(j as usize) {
                d += if is_land(k as usize) { 1 } else { -1 };
            }
        }
        d.abs()
    };
    let shore = (0..n)
        .step_by(3)
        .filter(|&i| is_land(i) && t.neighbors(i).iter().any(|&j| !is_land(j as usize)))
        .min_by_key(|&i| balance(i))
        .unwrap_or(high);
    // The barest land: the least green country (summed as for `lush`) that is not white (ice, snow) and not
    // a sliver of coast.
    let plain = |i: usize| match globe.terrain_colors.get(i) {
        Some(c) => globe.elevation[i] > sea && c[0] > c[2] && c[0] + c[1] + c[2] < 2.0,
        None => false,
    };
    let bare = (0..n)
        .filter(|&i| plain(i) && t.neighbors(i).iter().all(|&j| plain(j as usize)))
        .min_by(|&a, &b| country(a).total_cmp(&country(b)))
        .unwrap_or(high);
    // Where bare rocks meet: not green, all land around, and the lightness of the country (averaged over a few cells,
    // so a lake or a salt pan does not count) halfway between the darkest and the lightest within six cells.
    let dull = |i: usize| plain(i) && globe.terrain_colors[i][1] < globe.terrain_colors[i][0];
    let mut light: Vec<f32> = (0..n).map(|i| globe.terrain_colors[i].iter().sum()).collect();
    for _ in 0..4 {
        light = (0..n)
            .map(|i| {
                let near: Vec<f32> = t.neighbors(i).iter().map(|&j| j as usize).filter(|&j| is_land(j)).map(|j| light[j]).collect();
                (light[i] + near.iter().sum::<f32>()) / (1 + near.len()) as f32
            })
            .collect();
    }
    let spread = |i: usize| {
        let (mut seen, mut from) = (vec![i], 0);
        for ring in 0..6 {
            let to = seen.len();
            for k in from..to {
                for &j in t.neighbors(seen[k]) {
                    if !seen.contains(&(j as usize)) {
                        if !is_land(j as usize) || (ring < 2 && !dull(j as usize)) {
                            return -1.0;
                        }
                        seen.push(j as usize);
                    }
                }
            }
            from = to;
        }
        let (lo, hi) = seen.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &k| (lo.min(light[k]), hi.max(light[k])));
        (hi - light[i]).min(light[i] - lo)
    };
    let meeting = (0..n).filter(|&i| dull(i)).max_by(|&a, &b| spread(a).total_cmp(&spread(b))).unwrap_or(bare);
    Some([
        (crate::input::camera::HOME_PITCH as f32, 0.0),
        aim(dir(high)),
        aim(dir(far)),
        aim(dir(lush)),
        aim(dir(shore)),
        aim(dir(bare)),
        aim(dir(meeting)),
    ])
}
