//! The flat map view (M): the globe unrolls into an equirectangular map.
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

use crate::camera::Orbit;

#[derive(Resource)]
pub(crate) struct MapView {
    pub(crate) on: bool,
    /// 0 globe … 1 map, eased.
    pub(crate) t: f32,
}

impl Default for MapView {
    /// `PLANETSIM_MAP=1` starts on the map.
    fn default() -> Self {
        MapView { on: std::env::var_os("PLANETSIM_MAP").is_some(), t: 0.0 }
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
    let lon = (orbit.yaw - FRAC_PI_2 + PI).rem_euclid(TAU) - PI;
    (lon, orbit.pitch.clamp(-1.4, 1.4))
}

/// Map camera distance above the plane for a globe altitude: about the same
/// apparent size of ground at the home view, which shows the whole map.
pub(crate) fn map_distance(altitude: f32) -> f32 {
    2.0 * altitude
}

/// M toggles the map; `t` eases toward it on a smoothstep, and sphere-only
/// things hide once the globe has mostly unrolled.
pub(crate) fn update_map(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut map: ResMut<MapView>,
    mut sphere_only: Query<&mut Visibility, (With<HideOnMap>, Without<MapCopy>)>,
    mut copies: Query<&mut Visibility, (With<MapCopy>, Without<HideOnMap>)>,
    mut progress: Local<f32>,
) {
    if keys.just_pressed(KeyCode::KeyM) {
        map.on = !map.on;
    }
    let step = time.delta_secs() / UNROLL_S;
    *progress = if map.on { (*progress + step).min(1.0) } else { (*progress - step).max(0.0) };
    let p = *progress;
    map.t = p * p * (3.0 - 2.0 * p);
    let shown = if map.t < 0.5 { Visibility::Inherited } else { Visibility::Hidden };
    for mut v in &mut sphere_only {
        if *v != shown {
            *v = shown;
        }
    }
    let copies_shown = if map.t > 0.97 { Visibility::Inherited } else { Visibility::Hidden };
    for mut v in &mut copies {
        if *v != copies_shown {
            *v = copies_shown;
        }
    }
}
