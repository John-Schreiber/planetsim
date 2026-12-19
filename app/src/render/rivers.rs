//! Rivers on the globe and the flat map: a line from each river cell to the
//! cell it drains into, brighter and bluer with discharge, lying on the
//! shown ground. Reaches come from the simulation's drainage routing
//! (`sim::render::rivers`, carried in each frame, so they move with the
//! smoothed playback). Shown on the terrain and rain layers.

use bevy::prelude::*;

use crate::input::camera::FloatingOrigin;
use crate::render::globe::Globe;
use crate::input::mapview::MapView;
use crate::util::math::{horizon_fade, smoothstep};

/// Height above the shown ground, planet radii, so lines don't sink into
/// the faceted surface between cells.
const LIFT: f32 = 0.0012;

/// How strongly a reach shows, 0–1, from an eye `altitude` above the
/// surface and `distance` away (planet radii). The lines float `LIFT` above
/// the ground, so near the horizon they would stand against the sky, and
/// from low down they would pass overhead: both fade out.
fn visibility(altitude: f32, distance: f32) -> f32 {
    smoothstep(4.0 * LIFT, 10.0 * LIFT, altitude) * horizon_fade(altitude, LIFT, distance)
}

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
    let altitude = origin.origin.length() as f32 - 1.0;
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
            // Drawn points are relative to the eye.
            let (a, b) = (origin.to_drawn(pa), origin.to_drawn(pb));
            let shown = visibility(altitude, a.length().max(b.length()));
            if shown > 0.0 {
                gizmos.line(a, b, colour.with_alpha(colour.alpha() * shown));
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// No river stands against the sky: a lifted point that clears the limb
    /// is faded out, and from near the ground none are drawn at all.
    #[test]
    fn rivers_never_stand_against_the_sky() {
        for i in 0..200 {
            let altitude = 1e-6 * 10f32.powf(i as f32 * 0.035);
            let eye = 1.0 + altitude as f64;
            for k in 0..2000 {
                let angle = k as f64 * 1e-3;
                let r = 1.0 + LIFT as f64;
                let (x, y) = (r * angle.sin(), r * angle.cos() - eye);
                let distance = x.hypot(y);
                // Above the line of sight that just touches the sphere?
                let dip = (1.0 / eye).acos();
                let in_sky = y.atan2(x) > -dip;
                if in_sky {
                    assert_eq!(visibility(altitude, distance as f32), 0.0, "altitude {altitude}, angle {angle}");
                }
            }
        }
        // From far out, the rivers below show in full.
        assert_eq!(visibility(0.3, 0.35), 1.0);
    }
}
