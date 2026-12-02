//! The sky behind the planet: a procedural starfield with a faint Milky
//! Way, and a glowing sun disc. Cheap cues for depth and scale: the planet
//! hangs in a real sky instead of a flat void.
//!
//! The planet stays fixed and the sun sweeps round it (`camera::DayNight`),
//! so the stars turn with the sun, as they would seen from the ground.

use bevy::asset::RenderAssetUsages;
use bevy::light::Skybox;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension};

use crate::Sun;
use crate::camera::DayNight;

/// Cube face size, texels.
const FACE: usize = 1024;
const STARS: usize = 9000;
/// Skybox brightness, cd/m² per unit of linear sky value.
const SKY_BRIGHTNESS: f32 = 900.0;
/// Linear sky values are stored as `value / RANGE` in 8-bit sRGB (fine
/// steps at the faint end, where the Milky Way lives).
const RANGE: f32 = 2.5;
/// Sun disc: distance and radius in planet radii (about 1.1° across, a bit
/// larger than our sun, so it reads at a glance).
const SUN_DISTANCE: f32 = 400.0;
const SUN_RADIUS: f32 = 3.8;

#[derive(Resource)]
struct SkyImage(Handle<Image>);

#[derive(Component)]
struct SunDisc;

pub(crate) struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_sky).add_systems(Update, update_sky);
    }
}

/// Direction of cube face `f` at face coordinates `u`, `v` in [−1, 1]
/// (+X, −X, +Y, −Y, +Z, −Z). `to_face` is its inverse; using the pair keeps
/// stars and the Milky Way consistent whatever the sampler's convention.
fn from_face(f: usize, u: f32, v: f32) -> Vec3 {
    match f {
        0 => Vec3::new(1.0, -v, -u),
        1 => Vec3::new(-1.0, -v, u),
        2 => Vec3::new(u, 1.0, v),
        3 => Vec3::new(u, -1.0, -v),
        4 => Vec3::new(u, -v, 1.0),
        _ => Vec3::new(-u, -v, -1.0),
    }
    .normalize()
}

fn to_face(d: Vec3) -> (usize, f32, f32) {
    let a = d.abs();
    if a.x >= a.y && a.x >= a.z {
        if d.x > 0.0 { (0, -d.z / a.x, -d.y / a.x) } else { (1, d.z / a.x, -d.y / a.x) }
    } else if a.y >= a.z {
        if d.y > 0.0 { (2, d.x / a.y, d.z / a.y) } else { (3, d.x / a.y, -d.z / a.y) }
    } else if d.z > 0.0 {
        (4, d.x / a.z, -d.y / a.z)
    } else {
        (5, -d.x / a.z, -d.y / a.z)
    }
}

/// Star colour from a 0–1 temperature: orange through white to blue-white.
fn star_colour(t: f32) -> Vec3 {
    let warm = Vec3::new(1.0, 0.78, 0.55);
    let white = Vec3::new(1.0, 0.97, 0.92);
    let cool = Vec3::new(0.72, 0.82, 1.0);
    if t < 0.5 { warm.lerp(white, t * 2.0) } else { white.lerp(cool, (t - 0.5) * 2.0) }
}

/// The starfield cubemap, linear RGB per face.
fn starfield() -> Vec<Vec<Vec3>> {
    let mut faces = vec![vec![Vec3::ZERO; FACE * FACE]; 6];
    let noise = sim::noise::Noise::new(0x5ca1);
    // The galaxy's plane, tilted against the planet's equator.
    let galaxy = Vec3::new(0.35, 0.82, 0.45).normalize();
    for (f, face) in faces.iter_mut().enumerate() {
        for y in 0..FACE {
            for x in 0..FACE {
                let u = (x as f32 + 0.5) / FACE as f32 * 2.0 - 1.0;
                let v = (y as f32 + 0.5) / FACE as f32 * 2.0 - 1.0;
                let d = from_face(f, u, v);
                let band = (-(d.dot(galaxy) / 0.16).powi(2)).exp();
                if band > 0.01 {
                    let p = [d.x as f64 * 3.0, d.y as f64 * 3.0, d.z as f64 * 3.0];
                    let dust = (0.55 + 0.45 * noise.fbm(p, 4) as f32).clamp(0.0, 1.0);
                    let lane = (1.0 - 0.6 * (-(d.dot(galaxy) / 0.03).powi(2)).exp()).max(0.0);
                    face[y * FACE + x] = Vec3::new(0.9, 0.85, 0.8) * 0.035 * band * dust * lane;
                }
            }
        }
    }
    let mut r = sim::rng::Rng::new(0x57a2);
    for _ in 0..STARS {
        let d = Vec3::new(r.range(-1.0, 1.0) as f32, r.range(-1.0, 1.0) as f32, r.range(-1.0, 1.0) as f32);
        if d.length_squared() < 1e-4 || d.length_squared() > 1.0 {
            continue;
        }
        let d = d.normalize();
        // More stars toward the band; brightness from a steep power law, so
        // most are faint and a few stand out.
        let band = (-(d.dot(galaxy) / 0.25).powi(2)).exp();
        if r.f64() > 0.35 + 0.65 * band as f64 {
            continue;
        }
        let b = (0.04 / (r.f64() as f32).max(1e-3).powf(0.85)).min(2.5);
        let c = star_colour(r.f64() as f32) * b;
        let (f, u, v) = to_face(d);
        let (sx, sy) = ((u + 1.0) * 0.5 * FACE as f32, (v + 1.0) * 0.5 * FACE as f32);
        // A small Gaussian splat; brighter stars spread a little wider.
        let sigma = 0.45 + 0.25 * b.min(1.0);
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                let (px, py) = (sx as i32 + dx, sy as i32 + dy);
                if px < 0 || py < 0 || px >= FACE as i32 || py >= FACE as i32 {
                    continue;
                }
                let (ox, oy) = (px as f32 + 0.5 - sx, py as f32 + 0.5 - sy);
                let w = (-(ox * ox + oy * oy) / (2.0 * sigma * sigma)).exp();
                faces[f][py as usize * FACE + px as usize] += c * w;
            }
        }
    }
    faces
}

fn spawn_sky(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let faces = starfield();
    let srgb = |x: f32| {
        let x = (x / RANGE).clamp(0.0, 1.0);
        let y = if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
        (y * 255.0 + 0.5) as u8
    };
    let mut data = Vec::with_capacity(6 * FACE * FACE * 4);
    for face in &faces {
        for c in face {
            data.extend_from_slice(&[srgb(c.x), srgb(c.y), srgb(c.z), 255]);
        }
    }
    let mut image = Image::new(
        Extent3d { width: FACE as u32, height: FACE as u32, depth_or_array_layers: 6 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_view_descriptor =
        Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..default() });
    commands.insert_resource(SkyImage(images.add(image)));

    // The sun: an unlit disc bright enough to bloom.
    commands.spawn((
        SunDisc,
        Mesh3d(meshes.add(Sphere::new(SUN_RADIUS).mesh().ico(3).expect("sun mesh"))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::BLACK,
            emissive: LinearRgba::rgb(60.0, 52.0, 40.0),
            unlit: true,
            ..default()
        })),
        Transform::from_translation(Vec3::X * SUN_DISTANCE),
        bevy::light::NotShadowCaster,
    ));
}

fn update_sky(
    mut commands: Commands,
    sky: Option<Res<SkyImage>>,
    day: Res<DayNight>,
    mut cameras: Query<(Entity, Option<&mut Skybox>), With<Camera3d>>,
    sun: Query<&Transform, (With<Sun>, Without<SunDisc>)>,
    mut disc: Query<&mut Transform, (With<SunDisc>, Without<Sun>)>,
    map: Res<crate::mapview::MapView>,
) {
    let Some(sky) = sky else { return };
    // The stars turn with the sun around the planet's axis (Bevy's Y).
    let rotation = Quat::from_rotation_y(day.hour_angle);
    // The flat map is not in space: fade the sky out as it unrolls.
    let brightness = SKY_BRIGHTNESS * RANGE * (1.0 - map.t).clamp(0.0, 1.0);
    for (entity, skybox) in &mut cameras {
        match skybox {
            Some(mut s) => {
                s.rotation = rotation;
                s.brightness = brightness;
            }
            None => {
                commands.entity(entity).insert(Skybox { image: Some(sky.0.clone()), brightness, rotation });
            }
        }
    }
    // The disc sits along the light's direction (the sun entity sits on a
    // unit vector toward the sun and looks at the planet).
    if let (Ok(s), Ok(mut d)) = (sun.single(), disc.single_mut()) {
        let toward = s.translation.normalize_or_zero();
        d.translation = toward * SUN_DISTANCE;
        d.scale = Vec3::splat(if map.t > 0.01 { 0.0 } else { 1.0 });
    }
}
