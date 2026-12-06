//! A moon: cratered, with dark maria, tidally locked, on an orbit tilted a
//! few degrees from the equator. Lit by the same sun, so it shows phases.
//! Distance and month are shortened for viewing (the real Moon sits at 60
//! Earth radii and takes 27 days).

use bevy::prelude::*;
use sim::rng::Rng;

/// Moon radius, planet radii (Moon/Earth = 0.27).
const MOON_RADIUS: f32 = 0.27;
/// Orbit radius, planet radii (shortened from 60 so it passes through view).
const ORBIT_RADIUS: f32 = 10.0;
/// Orbital tilt from the equator (Moon: ~5° from the ecliptic).
const INCLINATION_DEG: f32 = 5.1;
/// One visual month, in visual days (see `DayNight::day_seconds`).
const MONTH_DAYS: f32 = 6.0;

#[derive(Component)]
pub struct Moon {
    phase: f32,
}

pub fn spawn_moon(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mut mesh = Sphere::new(1.0).mesh().ico(6).expect("icosphere");
    let positions: Vec<[f32; 3]> = match mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
        Some(bevy::mesh::VertexAttributeValues::Float32x3(v)) => v.clone(),
        _ => return,
    };
    let mut rng = Rng::new(0x5eed_1a2);
    // Craters: many small, few large (cumulative N(>r) ∝ r^-2).
    let craters: Vec<(Vec3, f32)> = (0..260)
        .map(|_| {
            let c = rng.unit_vector();
            let r = 0.03 / (1.0 - 0.97 * rng.f64()).sqrt();
            (Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32), (r as f32).min(0.45))
        })
        .collect();
    // Maria: a few broad basaltic plains, mostly on one hemisphere.
    let maria: Vec<(Vec3, f32)> = (0..7)
        .map(|_| {
            let c = rng.unit_vector();
            let c = Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32 * 0.4 + 0.6).normalize();
            (c, 0.25 + 0.3 * rng.f64() as f32)
        })
        .collect();
    let mut colors = Vec::with_capacity(positions.len());
    let new_positions: Vec<[f32; 3]> = positions
        .iter()
        .map(|&p| {
            let p = Vec3::from(p).normalize();
            let mut h = 0.0;
            for &(c, r) in &craters {
                let d = p.angle_between(c) / r;
                if d < 1.6 {
                    let depth = 0.18 * r;
                    // Bowl inside, raised rim just outside.
                    h += if d < 1.0 { -depth * (1.0 - d * d) } else { 0.0 } + 0.35 * depth * (-((d - 1.0) / 0.2).powi(2)).exp();
                }
            }
            let mare = maria.iter().map(|&(c, r)| (1.0 - p.angle_between(c) / r).clamp(0.0, 1.0)).fold(0.0f32, f32::max);
            // Maria are smooth (lava filled the craters) and dark.
            h *= 1.0 - 0.7 * mare.min(1.0);
            let shade = (0.3 - 0.16 * mare.min(1.0) + 0.8 * h).max(0.04);
            colors.push([shade, shade * 0.98, shade * 0.95, 1.0]);
            (p * (1.0 + h)).to_array()
        })
        .collect();
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, new_positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.compute_smooth_normals();
    commands.spawn((
        Moon { phase: 0.8 },
        crate::input::mapview::HideOnMap,
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(materials.add(StandardMaterial { perceptual_roughness: 1.0, reflectance: 0.05, ..default() })),
        Transform::from_scale(Vec3::splat(MOON_RADIUS)),
    ));
}

pub fn update_moon(mut moon: Query<(&mut Moon, &mut Transform)>, time: Res<Time>, day: Res<crate::input::camera::DayNight>) {
    let Ok((mut m, mut t)) = moon.single_mut() else { return };
    let month_s = MONTH_DAYS * day.day_seconds;
    m.phase = (m.phase + std::f32::consts::TAU * time.delta_secs() / month_s).rem_euclid(std::f32::consts::TAU);
    // Orbit in the planet's equatorial plane (Bevy y is the spin axis),
    // tilted by the inclination.
    let tilt = Quat::from_rotation_x(INCLINATION_DEG.to_radians());
    let pos = tilt * Vec3::new(m.phase.cos(), 0.0, -m.phase.sin()) * ORBIT_RADIUS;
    t.translation = pos;
    // Tidally locked: the same face always toward the planet.
    t.look_at(Vec3::ZERO, tilt * Vec3::Y);
}
