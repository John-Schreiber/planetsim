//! Picking: which place on the globe is under the mouse.
//!
//! A ray from the camera through the cursor meets the shown surface: first
//! the unit sphere, then the sphere through the shown ground at that spot
//! (relief is exaggerated on screen), twice, which is plenty for aiming.
//! On the flat map (`mapview.rs`) the ray meets the plane z = 0 instead,
//! where x is longitude (wrapping round, for the scrolling copies) and y
//! latitude; relief is ignored there. `CursorHit` holds this frame's answer
//! for anything that wants it; the function behind it works for any screen
//! point.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::render::globe::Globe;

/// A place on the globe.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    /// Direction from the centre, simulation coordinates (z = polar axis).
    pub(crate) dir: [f64; 3],
    /// The same direction in Bevy coordinates.
    pub(crate) bevy_dir: Vec3,
    /// Adaptive leaf key under the pointer (stable across refinement passes).
    pub(crate) key: sim_space::Key,
    /// Current leaf index in `Globe::topology` (for local elevation lookup).
    pub(crate) cell: u32,
}

/// The place under the mouse this frame, if the cursor is over the globe.
#[derive(Resource, Default)]
pub(crate) struct CursorHit(pub(crate) Option<Hit>);

/// Bevy coordinates to simulation coordinates (inverse of `crate::to_bevy`).
pub(crate) use crate::util::math::to_sim;

/// Where the ray first meets a sphere of radius `r` about the origin.
pub(crate) fn ray_sphere(origin: Vec3, dir: Vec3, r: f32) -> Option<Vec3> {
    let b = origin.dot(dir);
    let c = origin.length_squared() - r * r;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let t = -b - disc.sqrt();
    (t > 0.0).then(|| origin + dir * t)
}

/// Where the ray first meets a sphere of radius `r` about the origin (f64 for
/// sub-millimetre precision at 1.7 m eye height).
pub(crate) fn ray_sphere_f64(origin: bevy::math::DVec3, dir: bevy::math::DVec3, r: f64) -> Option<bevy::math::DVec3> {
    let b = origin.dot(dir);
    let c = origin.length_squared() - r * r;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let t = -b - disc.sqrt();
    (t > 0.0).then(|| origin + dir * t)
}

/// The place on the shown globe under screen point `cursor` (logical
/// pixels), if any. `map_t` is `MapView::t` (0 globe … 1 flat map).
pub(crate) fn surface_under(
    cursor: Vec2,
    camera: &Camera,
    camera_tf: &GlobalTransform,
    floating_origin: &crate::input::camera::FloatingOrigin,
    globe: &Globe,
    map_t: f32,
) -> Option<Hit> {
    let ray = camera.viewport_to_world(camera_tf, cursor).ok()?;
    let (origin_w, dir_w) = (ray.origin, *ray.direction);
    if map_t > 0.5 {
        return map_under(origin_w, dir_w, globe);
    }
    let origin = floating_origin.origin + origin_w.as_dvec3();
    let dir = dir_w.as_dvec3().normalize();
    let has_elevation = globe.elevation.len() == globe.topology.len();
    let mut point = ray_sphere_f64(origin, dir, floating_origin.surface_r.max(1.0))
        .or_else(|| ray_sphere_f64(origin, dir, 1.0))?;
    let mut cell = globe.topology.nearest_fast(to_sim(point.normalize().as_vec3()));
    if has_elevation {
        for _ in 0..4 {
            // Missing the raised sphere at the limb: keep the previous hit.
            let p_dir = point.normalize().as_vec3();
            let v_spacing = (((origin - point).length() as f32) * 0.004).max(1e-7);
            let r = 1.0 + globe.ground_height_radii_at(p_dir, v_spacing) as f64;
            let Some(p) = ray_sphere_f64(origin, dir, r) else { break };
            point = p;
        }
        cell = globe.topology.nearest(to_sim(point.normalize().as_vec3()), cell);
    }
    let bevy_dir = point.normalize().as_vec3();
    let key = globe.topology.key(cell as usize);
    Some(Hit { dir: to_sim(bevy_dir), bevy_dir, key, cell })
}

/// The place on the shown globe under the centre of `window`, if any.
pub(crate) fn screen_center(
    window: &Window,
    camera: &Camera,
    camera_tf: &GlobalTransform,
    floating_origin: &crate::input::camera::FloatingOrigin,
    globe: &Globe,
    map: &crate::input::mapview::MapView,
) -> Option<Hit> {
    surface_under(Vec2::new(window.width(), window.height()) * 0.5, camera, camera_tf, floating_origin, globe, map.t)
}

/// The place on the flat map under a ray.
fn map_under(origin: Vec3, dir: Vec3, globe: &Globe) -> Option<Hit> {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};
    if dir.z.abs() < 1e-6 {
        return None;
    }
    let t = -origin.z / dir.z;
    if t <= 0.0 {
        return None;
    }
    let p = origin + dir * t;
    if p.y.abs() > FRAC_PI_2 {
        return None;
    }
    let lon = (p.x + PI).rem_euclid(TAU) - PI;
    let lat = p.y;
    let sim = [(lat.cos() * lon.cos()) as f64, (lat.cos() * lon.sin()) as f64, lat.sin() as f64];
    let bevy_dir = crate::to_bevy(sim).normalize();
    let cell = globe.topology.nearest_fast(sim);
    let key = globe.topology.key(cell as usize);
    Some(Hit { dir: sim, bevy_dir, key, cell })
}

pub(crate) fn update_cursor(
    mut hit: ResMut<CursorHit>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    globe: Res<Globe>,
    map: Res<crate::input::mapview::MapView>,
) {
    hit.0 = None;
    let (Ok(window), Ok((camera, tf))) = (window.single(), camera.single()) else { return };
    let Some(cursor) = window.cursor_position() else { return };
    hit.0 = surface_under(cursor, camera, tf, &floating_origin, &globe, map.t);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::topology::Topology;

    #[test]
    fn adaptive_pick_resolves_refined_leaf_key() {
        let mut space = sim::grid::uniform(4, 1);
        // Refine leaves near the +X equator to level 7.
        for _ in 0..3 {
            let split: Vec<bool> = (0..space.len())
                .map(|i| space.centre(i)[0] > 0.92 && space.key(i).level() < 7)
                .collect();
            if !split.iter().any(|&b| b) {
                break;
            }
            space.refine(|i, _| split[i]);
        }
        let topo = Topology::from_space(space);
        let p = [1.0, 0.0, 0.0];
        let cell = topo.nearest_fast(p);
        let key = topo.key(cell as usize);
        assert_eq!(key.level(), 7, "pick should resolve the refined level-7 leaf");
        assert_eq!(topo.index_of_key(key), Some(cell as usize));
        assert!(key.contains(sim_space::Key::at(p, sim_space::MAX_LEVEL)));
    }
}
