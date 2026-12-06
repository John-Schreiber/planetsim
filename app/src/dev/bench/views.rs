//! Fixed camera bench views, presets, and site selection from world elevations.

use bevy::prelude::*;

use super::Ablate;
use crate::input::camera::MIN_ALTITUDE;
use crate::render::flow::FlowMode;

/// Below this altitude the focus patch triggers (`patchview::FOCUS_ALTITUDE`).
pub(super) const PATCH_ALTITUDE: f32 = 0.015;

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
}

/// What a view hides, to price one part by difference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hide {
    Nothing,
    NearField,
    Overlay,
}

pub(super) struct View {
    pub(super) name: &'static str,
    pub(super) site: Site,
    /// Globe radii above the ground (38 km ≈ 0.006).
    pub(super) altitude: f32,
    /// Camera yaw rate, radians per second: a steady pan (0 = still).
    pub(super) pan: f32,
    pub(super) hide: Hide,
    /// Least settle time, seconds; views low enough for a focus patch also
    /// wait for it (up to `PATCH_WAIT_S`).
    pub(super) settle: f32,
    /// With day and night on and the sun held at (elevation, azimuth from
    /// the camera's forward), degrees; `None`: lit mode, light over the
    /// shoulder, as the bench always had.
    pub(super) sun: Option<(f32, f32)>,
    /// Wind or current streaks shown (F key; `flow.rs`), to price them.
    pub(super) flow: FlowMode,
    /// A cut in the ground shader, to price one part of it.
    pub(super) ablate: Ablate,
    /// Radians added to the automatic horizon tilt (`Orbit::look_pitch`):
    /// the limb view looks up to the horizon.
    pub(super) look_up: f32,
    /// A zoom sweep (`SWEEP_*`) from `altitude` to the lowest camera and
    /// back, every frame logged, instead of a still view.
    pub(super) sweep: bool,
}

/// A still view over the rugged site at 38 km: what the views below differ
/// from (`..STILL`).
const STILL: View = View {
    name: "",
    site: Site::Rugged,
    altitude: 0.006,
    pan: 0.0,
    hide: Hide::Nothing,
    settle: 4.0,
    sun: None,
    flow: FlowMode::Off,
    ablate: Ablate::Nothing,
    look_up: 0.0,
    sweep: false,
};

// ANCHOR: views
const VIEWS: &[View] = &[
    View { name: "globe", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "orbit-150km", site: Site::Rugged, altitude: 0.024, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    // Globe and near field without a focus patch, just above the patch's
    // trigger (0.015). A patch, once made, stays up to twice that height
    // (patchview.rs), so this view comes before any low one.
    View { name: "land-100km", altitude: 0.016, ..STILL },
    View { name: "land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "land-38km-no-overlay", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Overlay, settle: 1.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "land-38km-no-near", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::NearField, settle: 1.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "land-lowest-no-overlay", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Overlay, settle: 1.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "land-38km-pan", site: Site::Rugged, altitude: 0.006, pan: 0.01, hide: Hide::Nothing, settle: 2.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "sea-38km", site: Site::Sea, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    // Day and night on, the sun held (docs/light-weather-water.md): noon
    // prices the real-sky path against the lit-mode views above; the rest
    // are for looks at sunset.
    View { name: "day-globe", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((6.0, 60.0)), flow: FlowMode::Off, ..STILL },
    View { name: "noon-land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((60.0, 150.0)), flow: FlowMode::Off, ..STILL },
    View { name: "dusk-land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((4.0, 30.0)), flow: FlowMode::Off, ..STILL },
    View { name: "dusk-land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((2.0, 150.0)), flow: FlowMode::Off, ..STILL },
    View { name: "afterglow-land-lowest", site: Site::Rugged, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((-1.0, 150.0)), flow: FlowMode::Off, ..STILL },
    View { name: "noon-sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((50.0, 180.0)), flow: FlowMode::Off, ..STILL },
    View { name: "dusk-sea-lowest", site: Site::Sea, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: Some((3.0, 0.0)), flow: FlowMode::Off, ..STILL },
    // Stand-ins (DESIGN item 30): forest canopy (the crown tile), and wind
    // and current streaks, priced against the same views without them.
    View { name: "wind-globe", site: Site::Home, altitude: crate::input::camera::HOME_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Wind, ..STILL },
    View { name: "wind-land-38km", site: Site::Rugged, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Wind, ..STILL },
    View { name: "forest-38km", site: Site::Green, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "forest-lowest", site: Site::Green, altitude: MIN_ALTITUDE, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Off, ..STILL },
    View { name: "currents-sea-38km", site: Site::Sea, altitude: 0.006, pan: 0.0, hide: Hide::Nothing, settle: 4.0, sun: None, flow: FlowMode::Currents, ..STILL },
    // LoD bench (docs/lod-optimization.md §3): the limb at a grazing angle
    // (DESIGN 24); land-100km is after orbit-150km, above.
    View { name: "limb", altitude: 0.3, look_up: 0.45, ..STILL },
    // From the globe to the lowest camera and back (`SWEEP_*`), logging every
    // frame to out/bench-sweep.jsonl.
    View { name: "zoom-sweep", altitude: crate::input::camera::HOME_ALTITUDE, sweep: true, settle: 6.0, ..STILL },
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

/// The views to run: all, or those named in `PLANETSIM_BENCH_VIEWS`
/// (comma-separated, e.g. `globe,land-38km`).
pub(super) fn views() -> Vec<&'static View> {
    let wanted = crate::util::config::AppConfig::get().bench_views.as_deref();
    VIEWS.iter().filter(|v| wanted.is_none_or(|w| w.iter().any(|n| n == v.name))).collect()
}

pub(super) fn site_index(s: Site) -> usize {
    match s {
        Site::Home => 0,
        Site::Rugged => 1,
        Site::Sea => 2,
        Site::Green => 3,
    }
}

/// (pitch, yaw) that put the camera over a Bevy direction.
fn aim(d: Vec3) -> (f32, f32) {
    (d.y.clamp(-1.0, 1.0).asin(), d.x.atan2(d.z))
}

/// The sites, from the world's elevations: the highest land, and the sea
/// cell farthest from any land (sampled, so it costs a few ms once).
pub(super) fn find_sites(globe: &crate::render::globe::Globe) -> Option<[(f32, f32); 4]> {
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
    Some([(crate::input::camera::HOME_PITCH, 0.0), aim(dir(high)), aim(dir(far)), aim(dir(lush))])
}
