//! Animals as moving glyphs on the globe (DESIGN item 30; the key is in
//! the key table).
//!
//! The simulation tracks animal (consumer) lineages as densities per life
//! region, not as individuals, so these are symbols of that life, not
//! simulated creatures: groups of specks, scattered over the regions in
//! proportion to how dense animals are there, each group in its lineage's
//! colour. Herds amble over land, flocks of fliers move faster just above
//! it, shoals drift at sea. Specks live a few seconds and are replaced, so
//! the picture follows the simulation as ranges shift. They fade in as the
//! camera comes down (at globe scale they would only be noise) and hide on
//! the flat map.
//!
//! Each speck is drawn as a small glyph in the field guide's plate style
//! (a pale body with an ink rim, tinted by its lineage): a grazer's oval
//! body and head for herds, a chevron of wings for flocks, a fish for
//! shoals. The glyphs are baked once into a small atlas (`glyph_atlas`)
//! and drawn as sprites facing the camera, turned so the glyph points the
//! way the speck heads on screen, all in one mesh rebuilt each frame (a
//! few thousand quads). A sprite's size follows its distance from the
//! camera, so glyphs keep about the same size on screen at any height
//! (flat on the ground they shrank to slivers in the low, oblique views),
//! and are larger where animals are denser.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use sim::render::FaunaSpot;

use crate::camera::Orbit;
use crate::globe::Globe;
use crate::to_bevy;

/// Most specks at once.
const MAX_SPECKS: usize = 3000;
/// Specks in view where every region in view is at full animal density.
/// Specks spawn only in the regions the camera can see (out to the
/// horizon), so a low view is as lively as a high one.
const SPECKS_IN_VIEW: f32 = 900.0;
/// Speeds over the ground, radians per second, by kind.
const WALK: f64 = 0.0012;
const FLY: f64 = 0.0045;
const SWIM: f64 = 0.0016;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Herd,
    Flock,
    Shoal,
}

#[derive(Clone, Copy)]
struct Speck {
    /// Unit vector, simulation axes.
    pos: [f64; 3],
    /// Unit heading along the surface.
    heading: [f64; 3],
    kind: Kind,
    colour: [f32; 3],
    /// Nearest simulation cell (walk hint).
    cell: u32,
    age: f32,
    life: f32,
    /// Glyph size factor, from the region's animal density.
    size: f32,
}

#[derive(Resource)]
pub(crate) struct Fauna {
    pub(crate) on: bool,
    spots: Vec<FaunaSpot>,
    /// The spots in view, and the cumulative spawn weight over them.
    near: Vec<u32>,
    cumulative: Vec<f32>,
    specks: Vec<Speck>,
    rng: u64,
}

impl Default for Fauna {
    fn default() -> Self {
        Fauna { on: true, spots: Vec::new(), near: Vec::new(), cumulative: Vec::new(), specks: Vec::new(), rng: 0x5eed_fa0a }
    }
}

impl Fauna {
    /// New per-region animal data from a frame.
    pub(crate) fn set_spots(&mut self, spots: Vec<FaunaSpot>) {
        self.spots = spots;
    }

    /// The spots within `reach` (radians) of `below`, with their spawn
    /// weights; returns the mean weight over them.
    fn look_near(&mut self, below: [f64; 3], reach: f64) -> f32 {
        let cos = reach.min(std::f64::consts::PI).cos();
        let mut acc = 0.0;
        self.near.clear();
        self.cumulative.clear();
        for (i, s) in self.spots.iter().enumerate() {
            if s.dir[0] * below[0] + s.dir[1] * below[1] + s.dir[2] * below[2] >= cos {
                acc += s.land_density + 0.5 * s.sea_density;
                self.near.push(i as u32);
                self.cumulative.push(acc);
            }
        }
        if self.near.is_empty() { 0.0 } else { acc / self.near.len() as f32 }
    }

    fn random(&mut self) -> f64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A random unit vector in the tangent plane at `p`.
    fn tangent(&mut self, p: [f64; 3]) -> [f64; 3] {
        let (e, n) = sim::mesh::tangent_frame(p);
        let a = self.random() * std::f64::consts::TAU;
        [0, 1, 2].map(|d| e[d] * a.cos() + n[d] * a.sin())
    }

    /// Spawn a group of specks at a region chosen by animal density: a
    /// herd or flock on land, a shoal at sea, whichever the spot lands on.
    fn spawn_group(&mut self, globe: &Globe, spacing: f64) {
        let Some(&total) = self.cumulative.last() else { return };
        if total <= 0.0 {
            return;
        }
        let x = self.random() as f32 * total;
        let r = self.cumulative.partition_point(|&c| c < x).min(self.near.len() - 1);
        let spot = self.spots[self.near[r] as usize];
        let off = self.tangent(spot.dir);
        let reach = spacing * 0.6 * self.random().sqrt();
        let centre = sim::mesh::normalize([0, 1, 2].map(|d| spot.dir[d] + off[d] * reach));
        let cell = globe.topology.nearest_fast(centre);
        let land = globe.elevation.get(cell as usize).is_some_and(|&e| e > globe.sea_level);
        let (density, colour, kind) = if land {
            (spot.land_density, spot.land_colour, if spot.land_flies { Kind::Flock } else { Kind::Herd })
        } else {
            (spot.sea_density, spot.sea_colour, Kind::Shoal)
        };
        // Sparse animal life spawns rarely.
        if density <= 0.0 || self.random() as f32 > density.min(1.0) {
            return;
        }
        let heading = self.tangent(centre);
        let size = 3 + (self.random() * 6.0) as usize;
        let life = 3.0 + 5.0 * self.random() as f32;
        for _ in 0..size {
            let o = self.tangent(centre);
            let spread = spacing * 0.04 * self.random();
            let pos = sim::mesh::normalize([0, 1, 2].map(|d| centre[d] + o[d] * spread));
            let life = life * (0.8 + 0.4 * self.random() as f32);
            let size = 0.75 + 0.5 * density.min(1.0);
            self.specks.push(Speck { pos, heading, kind, colour, cell, age: 0.0, life, size });
        }
    }
}

/// Glyph texels a side; the atlas is three glyphs in a row.
const GLYPH_PX: usize = 32;
/// Glyph size as an angle seen from the camera (radians; about 30 px
/// across a 4K view), and its limits in radii.
const GLYPH_ANGLE: f32 = 0.016;
const GLYPH_MIN: f32 = 0.00002;
const GLYPH_MAX: f32 = 0.003;

/// The glyphs' mesh and material.
#[derive(Component)]
pub(crate) struct FaunaGlyphs(Handle<Mesh>);

/// The glyph atlas: herd, flock, shoal, each a signed-distance shape
/// (negative inside, in glyph half-widths; the glyph's forward is +y).
fn glyph_atlas() -> Image {
    let capsule = |p: Vec2, a: Vec2, b: Vec2, r: f32| {
        let pa = p - a;
        let ba = b - a;
        let h = (pa.dot(ba) / ba.dot(ba)).clamp(0.0, 1.0);
        (pa - ba * h).length() - r
    };
    let ellipse = |p: Vec2, c: Vec2, r: Vec2| ((p - c) / r).length() * r.min_element() - r.min_element();
    let shapes: [&dyn Fn(Vec2) -> f32; 3] = [
        // Herd: an oval body and a head in front.
        &|p| ellipse(p, Vec2::new(0.0, -0.12), Vec2::new(0.38, 0.62)).min(ellipse(p, Vec2::new(0.0, 0.62), Vec2::splat(0.22))),
        // Flock: a bird from above, wings swept back.
        &|p| capsule(p, Vec2::new(0.0, 0.3), Vec2::new(-0.78, -0.35), 0.13).min(capsule(p, Vec2::new(0.0, 0.3), Vec2::new(0.78, -0.35), 0.13)),
        // Shoal: a fish, body and tail.
        &|p| ellipse(p, Vec2::new(0.0, 0.15), Vec2::new(0.28, 0.6)).min(capsule(p, Vec2::new(0.0, -0.45), Vec2::new(-0.3, -0.85), 0.1).min(capsule(p, Vec2::new(0.0, -0.45), Vec2::new(0.3, -0.85), 0.1))),
    ];
    let w = GLYPH_PX * 3;
    let mut px = vec![0u8; w * GLYPH_PX * 4];
    for (g, shape) in shapes.iter().enumerate() {
        for y in 0..GLYPH_PX {
            for x in 0..GLYPH_PX {
                // Texel centre in [-1, 1], +y up the glyph (forward).
                let p = Vec2::new((x as f32 + 0.5) / GLYPH_PX as f32 * 2.0 - 1.0, 1.0 - (y as f32 + 0.5) / GLYPH_PX as f32 * 2.0);
                let d = shape(p);
                // Ink rim, pale body; soft edge over about a texel.
                let alpha = 1.0 - smooth(-0.04, 0.04, d);
                let shade = 0.3 + 0.7 * smooth(-0.2, -0.1, -d);
                let i = (y * w + g * GLYPH_PX + x) * 4;
                let v = (shade * 255.0) as u8;
                px[i..i + 4].copy_from_slice(&[v, v, v, (alpha * 255.0) as u8]);
            }
        }
    }
    Image::new(Extent3d { width: w as u32, height: GLYPH_PX as u32, depth_or_array_layers: 1 }, TextureDimension::D2, px, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD)
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The glyph mesh (empty until there are specks) and its unlit, blended
/// material.
pub(crate) fn spawn_glyphs(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>, mut images: ResMut<Assets<Image>>) {
    let mesh = meshes.add(Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default()));
    let material = materials.add(StandardMaterial {
        base_color_texture: Some(images.add(glyph_atlas())),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        ..default()
    });
    commands.spawn((FaunaGlyphs(mesh.clone()), Mesh3d(mesh), MeshMaterial3d(material), Transform::default(), Visibility::Hidden, bevy::camera::visibility::NoFrustumCulling));
}

/// Move, respawn and draw the specks.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_fauna(
    mut fauna: ResMut<Fauna>,
    globe: Res<Globe>,
    orbit: Res<Orbit>,
    map: Res<crate::mapview::MapView>,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut glyphs: Query<(&FaunaGlyphs, &mut Visibility, &mut Transform), Without<Camera3d>>,
    mut meshes: ResMut<Assets<Mesh>>,
    camera: Query<&Transform, With<Camera3d>>,
) {
    let Ok((glyph_mesh, mut vis, mut anchor)) = glyphs.single_mut() else { return };
    let Ok(cam) = camera.single() else { return };
    if crate::keys::just(crate::keys::Action::Animals, &keys) {
        fauna.on = !fauna.on;
    }
    // Fade in from 1,000 km up; full below about 300 km.
    let t = ((orbit.altitude - 0.05) / (0.16 - 0.05)).clamp(0.0, 1.0);
    let shown = 1.0 - t * t * (3.0 - 2.0 * t);
    if !fauna.on || map.t > 0.0 || shown <= 0.0 || globe.elevation.len() != globe.topology.len() || fauna.spots.is_empty() {
        fauna.specks.clear();
        if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
        return;
    }
    if *vis != Visibility::Inherited {
        *vis = Visibility::Inherited;
    }
    let spacing = (4.0 * std::f64::consts::PI / fauna.spots.len() as f64).sqrt();
    // What the camera can see: out to the horizon, and a region beyond.
    let below = crate::pick::to_sim(cam.translation.normalize_or_zero());
    let horizon = (1.0 / (1.0 + orbit.altitude.max(0.0) as f64)).acos();
    let reach = horizon + spacing;
    let mean = fauna.look_near(below, reach);
    let target = ((mean.min(1.0) * SPECKS_IN_VIEW) as usize).min(MAX_SPECKS);
    // Specks left behind out of view make way for new ones in view.
    let far = (1.5 * reach).min(std::f64::consts::PI).cos();
    fauna.specks.retain(|s| s.pos[0] * below[0] + s.pos[1] * below[1] + s.pos[2] * below[2] >= far);
    // A few groups per frame, so the specks build up rather than pop in.
    for _ in 0..8 {
        if fauna.specks.len() >= target {
            break;
        }
        fauna.spawn_group(&globe, spacing);
    }
    let dt = time.delta_secs().min(0.1);
    let relief = globe.shown_exaggeration / globe.radius_m;
    let topo = &globe.topology;
    let mut specks = std::mem::take(&mut fauna.specks);
    specks.retain_mut(|s| {
        s.age += dt;
        if s.age > s.life {
            return false;
        }
        let speed = match s.kind {
            Kind::Herd => WALK,
            Kind::Flock => FLY,
            Kind::Shoal => SWIM,
        };
        let step = speed * dt as f64;
        let next = sim::mesh::normalize([0, 1, 2].map(|d| s.pos[d] + s.heading[d] * step));
        let cell = topo.nearest(next, s.cell);
        let land = globe.elevation[cell as usize] > globe.sea_level;
        // Herds keep to land and shoals to the sea: turn back at the shore.
        if (s.kind == Kind::Herd && !land) || (s.kind == Kind::Shoal && land) {
            s.heading = s.heading.map(|c| -c);
        } else {
            s.pos = next;
            s.cell = cell;
        }
        // Keep the heading in the tangent plane as the speck moves.
        let up = s.pos;
        let along = s.heading[0] * up[0] + s.heading[1] * up[1] + s.heading[2] * up[2];
        s.heading = sim::mesh::normalize([0, 1, 2].map(|d| s.heading[d] - along * up[d]));
        true
    });
    // One camera-facing quad per speck, turned to its heading on screen.
    let n = specks.len();
    let (mut pos, mut uv, mut col, mut idx) = (Vec::with_capacity(4 * n), Vec::with_capacity(4 * n), Vec::with_capacity(4 * n), Vec::with_capacity(6 * n));
    let (eye, right, upward) = (cam.translation, cam.right().as_vec3(), cam.up().as_vec3());
    // The mesh sits at the camera, its vertices relative to it, so it draws
    // after the blended patch and rim (at the globe's centre; blended meshes
    // draw far to near by their origin). Depth still hides it behind hills.
    anchor.translation = eye;
    for s in &specks {
        let e = (globe.elevation[s.cell as usize] - globe.sea_level).max(0.0);
        let (lift, g, wide) = match s.kind {
            Kind::Herd => (0.0002, 0.0, 1.0),
            Kind::Flock => (0.0015, 1.0, 1.3),
            Kind::Shoal => (0.0001, 2.0, 1.0),
        };
        let r = 1.0 + relief * e + lift;
        let fade = (s.age / 0.6).min(1.0) * ((s.life - s.age) / 0.8).clamp(0.0, 1.0);
        let up = to_bevy(s.pos);
        let ground = up * r;
        let h = 0.5 * (GLYPH_ANGLE * ground.distance(eye)).clamp(GLYPH_MIN, GLYPH_MAX) * s.size;
        // The heading as seen on screen (straight up the screen if it
        // points at the camera), and the sprite's axes from it.
        let fwd = to_bevy(s.heading);
        let on_screen = Vec2::new(fwd.dot(right), fwd.dot(upward)).try_normalize().unwrap_or(Vec2::Y);
        let ahead = right * on_screen.x + upward * on_screen.y;
        let side = right * on_screen.y - upward * on_screen.x;
        // Lifted by half a glyph so it sits on the ground, not in it.
        let c = ground + up * h;
        let k = pos.len() as u32;
        for (sx, sy, u, v) in [(-1.0, -1.0, 0.0, 1.0), (1.0, -1.0, 1.0, 1.0), (1.0, 1.0, 1.0, 0.0), (-1.0, 1.0, 0.0, 0.0)] {
            pos.push((c + side * (sx * h * wide) + ahead * (sy * h) - eye).to_array());
            uv.push([(g + u) / 3.0, v]);
            col.push(Color::srgba(s.colour[0], s.colour[1], s.colour[2], 0.95 * fade * shown).to_linear().to_f32_array());
        }
        idx.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
    }
    if let Some(mut mesh) = meshes.get_mut(&glyph_mesh.0) {
        let normals: Vec<[f32; 3]> = pos.iter().map(|p| (Vec3::from_array(*p) + eye).normalize_or_zero().to_array()).collect();
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, col);
        mesh.insert_indices(Indices::U32(idx));
    }
    fauna.specks = specks;
}
