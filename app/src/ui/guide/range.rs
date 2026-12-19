//! Globe range gizmo/overlay drawing for the open field-guide species.

use bevy::prelude::*;

use crate::sim_bridge::mailbox::SimMailbox;

/// The living species whose range is drawn on the globe, if any.
#[derive(Resource, Default)]
pub(crate) struct RangeShown(pub(crate) Option<u32>);

/// A range as the sim thread hands it over: (version, tree node, how many
/// regions the planet has, occupied region centres and population shares).
pub(crate) type RangeData = (u64, u32, usize, Vec<([f64; 3], f32)>);

/// The drawn range: (version, ring centres on the ground and shares, ring
/// radius).
type RangeCache = (u64, Vec<(Vec3, f32)>, f32);

/// The open species' range on the globe: a ring on each region it lives
/// in, brighter where it is more abundant (globe view only).
pub(crate) fn draw_range(
    map: Res<crate::input::mapview::MapView>,
    globe: Res<crate::render::globe::Globe>,
    mailbox: Res<SimMailbox>,
    origin: Res<crate::input::camera::FloatingOrigin>,
    mut gizmos: Gizmos,
    mut cache: Local<RangeCache>,
) {
    mailbox.with_range(|slot| match slot {
        Some((v, _, count, regions)) if *v != cache.0 => {
            cache.0 = *v;
            // A ring about a region wide, lifted onto the ground.
            cache.2 = 0.5 * (4.0 * std::f32::consts::PI / (*count).max(1) as f32).sqrt();
            cache.1 = regions
                .iter()
                .map(|&(p, w)| {
                    let dir = crate::to_bevy(p).normalize();
                    let cell = globe.topology.nearest_fast(crate::input::pick::to_sim(dir)) as usize;
                    (dir * (globe.surface_radius(cell) + 0.003), w)
                })
                .collect();
        }
        None => {
            cache.1.clear();
            cache.0 = 0;
        }
        _ => {}
    });
    if map.t > 0.1 {
        return;
    }
    for &(at, w) in &cache.1 {
        let rot = Quat::from_rotation_arc(Vec3::Z, at.normalize());
        let colour = Color::linear_rgba(0.7, 1.5, 0.6, 0.25 + 0.75 * w);
        gizmos.circle(Isometry3d::new(origin.to_drawn(at), rot), cache.2 * (0.5 + 0.5 * w), colour);
    }
}
