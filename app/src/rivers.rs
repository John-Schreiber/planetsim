//! Rivers on the globe and the flat map: a line from each river cell to the
//! cell it drains into, brighter and bluer with discharge, lying on the
//! shown ground. Reaches come from the simulation's drainage routing
//! (`sim::render::rivers`, carried in each frame, so they move with the
//! smoothed playback). Shown on the terrain and rain layers.

use bevy::prelude::*;

use crate::globe::Globe;
use crate::mapview::MapView;

/// Height above the shown ground, planet radii, so lines don't sink into
/// the faceted surface between cells.
const LIFT: f32 = 0.0012;

pub(crate) fn draw_rivers(
    latest: Res<crate::ui::Latest>,
    globe: Res<Globe>,
    map: Res<MapView>,
    mut gizmos: Gizmos,
) {
    use sim::render::Layer;
    let Some(frame) = &latest.0 else { return };
    if !matches!(frame.layer, Layer::Terrain | Layer::Precipitation) || frame.rivers.is_empty() {
        return;
    }
    let topo = &globe.topology;
    if globe.elevation.len() != topo.len() {
        return;
    }
    let k = globe.shown_exaggeration / globe.radius_m;
    let t = map.t;
    let place = |c: u32| -> (Vec3, f32) {
        let c = c as usize;
        let p = topo.pos[c];
        let dir = crate::to_bevy(p);
        let land = (globe.elevation[c] - globe.sea_level).max(0.0) * k;
        let on_sphere = dir * (1.0 + land + LIFT);
        let lon = p[1].atan2(p[0]) as f32;
        (on_sphere, lon)
    };
    for &(a, b, strength) in &frame.rivers {
        let ((pa, lon_a), (pb, lon_b)) = (place(a), place(b));
        let colour = Color::linear_rgba(0.10 + 0.25 * strength, 0.30 + 0.45 * strength, 0.9 + 0.6 * strength, 0.55 + 0.45 * strength);
        if t <= 0.0 {
            gizmos.line(pa, pb, colour);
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
        gizmos.line(pa.lerp(on_map(pa, lon_a), t), pb.lerp(on_map(pb, lon_b), t), colour);
    }
}
