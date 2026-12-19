//! Rivers on the globe and the flat map: a line from each river cell to the
//! cell it drains into, brighter and bluer with discharge, lying on the
//! shown ground. Reaches come from the simulation's drainage routing
//! (`sim::render::rivers`, carried in each frame, so they move with the
//! smoothed playback). Shown on the terrain and rain layers.

use bevy::prelude::*;

use crate::input::camera::FloatingOrigin;
use crate::render::globe::Globe;
use crate::input::mapview::MapView;

/// Height above the shown ground, planet radii, so lines don't sink into
/// the faceted surface between cells.
const LIFT: f32 = 0.0012;

pub(crate) fn draw_rivers(
    latest: Res<crate::ui::Latest>,
    globe: Res<Globe>,
    map: Res<MapView>,
    origin: Res<FloatingOrigin>,
    mut gizmos: Gizmos,
) {
    let Some(frame) = &latest.0 else { return };
    if !frame.layer.shows_rivers() || frame.rivers.is_empty() {
        return;
    }
    let topo = &globe.topology;
    if globe.elevation.len() != topo.len() {
        return;
    }
    let t = map.t;
    let place = |c: u32| -> (Vec3, f32) {
        let c = c as usize;
        let p = topo.pos[c];
        let dir = crate::to_bevy(p);
        let on_sphere = dir * (globe.surface_radius(c) + LIFT);
        let lon = p[1].atan2(p[0]) as f32;
        (on_sphere, lon)
    };
    for &(a, b, strength) in &frame.rivers {
        if a as usize >= topo.len() || b as usize >= topo.len() {
            continue;
        }
        let ((pa, lon_a), (pb, lon_b)) = (place(a), place(b));
        let colour = Color::linear_rgba(0.10 + 0.25 * strength, 0.30 + 0.45 * strength, 0.9 + 0.6 * strength, 0.55 + 0.45 * strength);
        if t <= 0.0 {
            gizmos.line(origin.to_drawn(pa), origin.to_drawn(pb), colour);
            continue;
        }
        // On the map: (longitude, latitude, relief), as the globe's vertex
        // shader places the ground. Skip reaches across the date line.
        if (lon_a - lon_b).abs() > std::f32::consts::PI {
            continue;
        }
        let on_map = |p: Vec3, lon: f32| {
            let r = p.length();
            let lat = (p.y / r).clamp(-1.0, 1.0).asin();
            Vec3::new(lon, lat, (r - 1.0).max(0.0))
        };
        gizmos.line(
            origin.to_drawn(pa.lerp(on_map(pa, lon_a), t)),
            origin.to_drawn(pb.lerp(on_map(pb, lon_b), t)),
            colour,
        );
    }
}
