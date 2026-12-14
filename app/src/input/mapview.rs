//! The flat map view (M): the globe unrolls into an equirectangular map.
//! Shift+M turns its relief on and off.
//!
//! Nothing new is drawn. The globe's vertex shader blends each vertex from
//! its place on the sphere to (longitude, latitude) on a plane, with relief
//! as height above it, by `MapView::t`; the camera blends from its orbit to
//! a view straight down on the map, over the longitude the globe camera was
//! looking at. Both ease, so the planet visibly unrolls and rolls back up.
//! Two copies of the globe sit one map-width east and west on the flat map
//! (`MapCopy`), so dragging scrolls it without an edge. Lighting and fractal
//! detail stay in sphere space, so the map shows the same terrain, blooms
//! and day/night line as the globe.

use bevy::prelude::*;

use crate::input::camera::Orbit;

#[derive(Resource)]
pub(crate) struct MapView {
    pub(crate) on: bool,
    /// 0 globe … 1 map, eased.
    pub(crate) t: f32,
    /// Relief on the map (Shift+M): raised and shaded, or flat.
    pub(crate) relief: bool,
    /// 0 flat … 1 full relief, eased.
    pub(crate) relief_t: f32,
}

impl Default for MapView {
    /// `PLANETSIM_MAP=1` starts on the map.
    fn default() -> Self {
        MapView { on: crate::util::config::AppConfig::get().start_map, t: 0.0, relief: true, relief_t: 1.0 }
    }
}

/// Things that belong to the sphere (atmosphere shell, moon) and are hidden
/// on the map.
#[derive(Component)]
pub(crate) struct HideOnMap;

/// The globe copies one map-width east and west: shown only once the map
/// is flat, so it scrolls without an edge.
#[derive(Component)]
pub(crate) struct MapCopy;

/// Time for the globe to unroll into the map, seconds.
const UNROLL_S: f32 = 0.6;

/// Longitude and latitude under the globe camera, radians: where the map
/// camera looks.
pub(crate) fn map_center(orbit: &Orbit) -> (f32, f32) {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};
    // The globe camera looks from `rot * Z`; in simulation axes that point
    // is at longitude yaw − 90° and latitude pitch.
    let lon = ((orbit.yaw as f32) - FRAC_PI_2 + PI).rem_euclid(TAU) - PI;
    (lon, (orbit.pitch as f32).clamp(-1.4, 1.4))
}

/// Map camera distance above the plane for a globe altitude: about the same
/// apparent size of ground at the home view, which shows the whole map.
pub(crate) fn map_distance(altitude: f32) -> f32 {
    2.0 * altitude
}

/// Width of map in view, radians of longitude, for a camera `aspect`
/// (Bevy's default 45° vertical field of view).
pub(crate) fn visible_width(altitude: f32, aspect: f32) -> f32 {
    2.0 * map_distance(altitude) * (std::f32::consts::FRAC_PI_8).tan() * aspect
}

/// Where the map camera looks: under the globe camera while zoomed in, but
/// drawn to the map's centre as the view widens toward the whole map, so
/// zoomed out there is one map, centred, not a strip of repeats.
pub(crate) fn map_view_center(orbit: &Orbit, aspect: f32) -> (f32, f32) {
    use std::f32::consts::{PI, TAU};
    let (lon, lat) = map_center(orbit);
    let w = visible_width(orbit.altitude as f32, aspect);
    let h = w / aspect.max(1e-3);
    let fx = ((TAU - w) / (0.3 * TAU)).clamp(0.0, 1.0);
    let fy = ((PI - h) / (0.3 * PI)).clamp(0.0, 1.0);
    (lon * fx, lat * fy)
}

/// M toggles the map; `t` eases toward it on a smoothstep, and sphere-only
/// things hide once the globe has mostly unrolled.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_map(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    orbit: Res<Orbit>,
    mut map: ResMut<MapView>,
    mut sphere_only: Query<&mut Visibility, (With<HideOnMap>, Without<MapCopy>)>,
    mut copies: Query<&mut Visibility, (With<MapCopy>, Without<HideOnMap>)>,
    projection: Query<&Projection, With<Camera3d>>,
    mut progress: Local<f32>,
) {
    let shift = crate::input::keys::shift(&keys);
    if crate::input::keys::just(crate::input::keys::Action::Map, &keys) {
        if shift {
            map.relief = !map.relief;
        } else {
            map.on = !map.on;
        }
    }
    let ease = 1.0 - (-time.delta_secs() * 6.0).exp();
    let goal = if map.relief { 1.0 } else { 0.0 };
    map.relief_t += (goal - map.relief_t) * ease;
    let step = time.delta_secs() / UNROLL_S;
    *progress = if map.on { (*progress + step).min(1.0) } else { (*progress - step).max(0.0) };
    map.t = crate::util::math::smoothstep01(*progress);
    let shown = if map.t < 0.5 { Visibility::Inherited } else { Visibility::Hidden };
    for mut v in &mut sphere_only {
        if *v != shown {
            *v = shown;
        }
    }
    // The copies east and west only fill the edge while scrolling across the
    // date line; once the view takes in the whole map they would repeat it.
    let aspect = match projection.single() {
        Ok(Projection::Perspective(p)) => p.aspect_ratio,
        _ => 16.0 / 9.0,
    };
    let narrow = visible_width(orbit.altitude as f32, aspect) < 0.7 * std::f32::consts::TAU;
    let copies_shown = if map.t > 0.97 && narrow { Visibility::Inherited } else { Visibility::Hidden };
    for mut v in &mut copies {
        if *v != copies_shown {
            *v = copies_shown;
        }
    }
}
