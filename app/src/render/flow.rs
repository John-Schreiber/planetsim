//! Wind and ocean currents as streaks (F key; DESIGN item 30).
//!
//! The simulation's prevailing surface wind and ocean surface current
//! (per cell, [east, north] m/s) carry short-lived tracers. Each tracer
//! leaves a streak: a ribbon through the last half second of its path,
//! drawn with a baked streak texture (bright head, soft edges, a tail that
//! thins and fades), coloured by the local speed (`theme.toml`:
//! `wind_slow` … `wind_fast`, `current_slow` … `current_fast`), and fading
//! in and out with its age. All streaks share one mesh, rebuilt each frame
//! (one ribbon of `TRAIL` segments per tracer), and one unlit, blended
//! material: nothing new runs per pixel on the globe.
//!
//! - **Fixed density on screen.** Tracers spawn at random points of the
//!   screen, cast onto the globe, and die when they leave it or pass the
//!   horizon, so the same number cover the view at any height.
//! - **Steady speed on screen.** A tracer's speed over the ground is the
//!   field's speed times a time-lapse that grows with its distance from the
//!   camera, so a streak at the field's typical speed (`WIND_TYPICAL`,
//!   `CURRENT_TYPICAL`) crosses about `SCREEN_RATE` radians of the view a
//!   second, near or far. In calm views the time-lapse speeds up (down to
//!   `CALM_FLOOR` of the typical speed), so still air shows its drift too.
//!   Colour, not motion, tells fast from slow between views; within one
//!   view faster air still moves faster.
//! - **Where they sit.** Currents lie on the sea surface. The wind (a
//!   surface wind in the sim) rides `WIND_LIFT` above the highest shown
//!   ground of its cell and the neighbours (`WIND_CLEAR` times their shown
//!   height, to clear the near field's sub-cell peaks), eased between
//!   cells, so it passes over ridges and shows a little parallax over the
//!   land as the camera moves.
//!
//! Viewer-only: nothing here touches the simulation.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::render::globe::Globe;
use crate::input::pick::to_sim;
use crate::to_bevy;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowMode {
    #[default]
    Off,
    Wind,
    Currents,
}

/// Tracers on screen at once.
const STREAKS: usize = 2400;
/// Most tracers spawned in one frame, so turning the streaks on or
/// sweeping the view fills in over a few frames instead of at once.
const SPAWN_PER_FRAME: usize = 160;
/// Trail points kept per tracer, and the seconds between them: the streak
/// is the last `TRAIL × TRAIL_DT` seconds of the path.
const TRAIL: usize = 8;
const TRAIL_DT: f32 = 0.09;
/// Seconds over which a wind streak's height follows the ground.
const HEIGHT_EASE: f32 = 0.3;
/// View angle a tracer at the typical speed crosses per second (radians).
const SCREEN_RATE: f32 = 0.05;
/// Typical speeds, m/s: a breeze and a brisk surface current. A streak at
/// twice these takes the fast colour.
const WIND_TYPICAL: f32 = 8.0;
const CURRENT_TYPICAL: f32 = 0.25;
/// The slowest pace the time-lapse follows, as a share of the typical
/// speed (see `update_flow`).
const CALM_FLOOR: f32 = 0.15;
/// Streak half-width as an angle seen from the camera (radians; the ribbon
/// is about eight pixels across on a 4K view: a three-pixel core in its
/// rim).
const HALF_WIDTH_ANGLE: f32 = 0.0022;
/// Height of the wind's streaks above the shown ground, and of the
/// currents' above the sea, planet radii (0.0005 ≈ 3 km, above the
/// boundary layer the surface wind blows in). Over land the wind also
/// clears the shown relief by `WIND_CLEAR` times the cell's height, since
/// the near field's sub-cell peaks rise above the cell's own height.
const WIND_LIFT: f32 = 0.0005;
const WIND_CLEAR: f32 = 1.6;
const CURRENT_LIFT: f32 = 0.00003;
/// Streak texture texels: across and along.
const TEX_W: usize = 16;
const TEX_H: usize = 64;

#[derive(Clone, Copy)]
struct Tracer {
    /// Unit vector, simulation axes.
    pos: [f64; 3],
    cell: u32,
    age: f32,
    life: f32,
    /// Seconds since the last trail point.
    since: f32,
    /// Past drawn positions (Bevy), newest first; `filled` are valid.
    trail: [Vec3; TRAIL],
    filled: usize,
    /// Speed at the head, m/s.
    speed: f32,
    /// Height above the unit sphere, radii, eased toward the ground's.
    height: f32,
}

#[derive(Resource)]
pub struct FlowField {
    pub mode: FlowMode,
    /// Latest wind and current per cell, [east, north] m/s.
    pub wind: Vec<[f32; 2]>,
    pub current: Vec<[f32; 2]>,
    /// Land mask per cell (currents only live at sea).
    pub land: Vec<bool>,
    tracers: Vec<Tracer>,
    /// Mean speed of the tracers on screen, eased (m/s; 0 = not yet seen).
    seen: f32,
    frames: Vec<([f64; 3], [f64; 3])>,
    space_gen: u64,
    rng: sim::rng::Rng,
}

impl Default for FlowField {
    fn default() -> Self {
        FlowField {
            mode: FlowMode::default(),
            wind: Vec::new(),
            current: Vec::new(),
            land: Vec::new(),
            tracers: Vec::new(),
            seen: 0.0,
            frames: Vec::new(),
            space_gen: u64::MAX,
            rng: sim::rng::Rng::new(0x9e37_79b9_7f4a_7c15),
        }
    }
}

/// The camera's lens, enough to cast screen points and test what is on
/// screen.
struct Lens {
    eye: Vec3,
    fwd: Vec3,
    right: Vec3,
    up: Vec3,
    /// tan of half the vertical and horizontal field of view.
    ty: f32,
    tx: f32,
}

impl Lens {
    /// Screen coordinates (−1 … 1 inside the view) of a point in front.
    fn ndc(&self, p: Vec3) -> Option<Vec2> {
        let v = p - self.eye;
        let z = v.dot(self.fwd);
        (z > 0.0).then(|| Vec2::new(v.dot(self.right) / (z * self.tx), v.dot(self.up) / (z * self.ty)))
    }
}

impl FlowField {
    fn random(&mut self) -> f32 {
        self.rng.f64() as f32
    }

    /// A tracer at a random point of the screen that lands on the globe
    /// (and at sea, for currents); `None` if a few tries all miss.
    fn spawn(&mut self, topo: &crate::render::topology::Topology, lens: &Lens) -> Option<Tracer> {
        for _ in 0..6 {
            let (x, y) = (2.0 * self.random() - 1.0, 2.0 * self.random() - 1.0);
            let dir = (lens.fwd + lens.right * (x * lens.tx) + lens.up * (y * lens.ty)).normalize();
            let Some(hit) = crate::input::pick::ray_sphere(lens.eye, dir, 1.0) else { continue };
            let pos = to_sim(hit.normalize());
            let cell = topo.nearest_fast(pos);
            if self.mode == FlowMode::Currents && self.land.get(cell as usize).copied().unwrap_or(true) {
                continue;
            }
            let life = 2.0 + 3.0 * self.random();
            return Some(Tracer { pos, cell, age: 0.0, life, since: 0.0, trail: [Vec3::ZERO; TRAIL], filled: 0, speed: 0.0, height: -1.0 });
        }
        None
    }
}

/// The streak's look, baked once: across (u) a bright core in a dark ink
/// rim, so a streak reads over snow and over deep sea alike; along (v,
/// 0 head … 1 tail end) a rounded head and a tail that thins and fades.
/// The vertex colour tints the core.
fn streak_texture() -> Image {
    let mut px = vec![0u8; TEX_W * TEX_H * 4];
    for y in 0..TEX_H {
        let v = (y as f32 + 0.5) / TEX_H as f32;
        // Width: full just behind the head, thinning to a third at the end.
        let w = 1.0 - 0.65 * v;
        // Opacity: a quick rise over the head, then a long fade.
        let head = (v / 0.06).min(1.0);
        let along = head * (1.0 - v).powf(0.8);
        for x in 0..TEX_W {
            let u = ((x as f32 + 0.5) / TEX_W as f32) * 2.0 - 1.0;
            let core = (-(u / (0.32 * w)).powi(2) * 2.0).exp();
            let body = (-(u / (0.7 * w)).powi(2) * 2.0).exp();
            let a = (0.8 * body + 0.2 * core).min(1.0) * along;
            let lum = 0.12 + 0.88 * core / body.max(1e-3);
            let i = (y * TEX_W + x) * 4;
            let l = (lum.clamp(0.0, 1.0) * 255.0) as u8;
            px[i..i + 4].copy_from_slice(&[l, l, l, (a.clamp(0.0, 1.0) * 255.0) as u8]);
        }
    }
    crate::ui::widgets::rgba8_static(TEX_W as u32, TEX_H as u32, px, true)
}

/// The streaks' mesh.
#[derive(Component)]
pub(crate) struct FlowStreaks(Handle<Mesh>);

/// The streak mesh (empty until the streaks are on) and its material.
pub(crate) fn spawn_streaks(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>, mut images: ResMut<Assets<Image>>) {
    let mesh = meshes.add(Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default()));
    let material = materials.add(StandardMaterial {
        base_color_texture: Some(images.add(streak_texture())),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        ..default()
    });
    commands.spawn((FlowStreaks(mesh.clone()), Mesh3d(mesh), MeshMaterial3d(material), Transform::default(), Visibility::Hidden, bevy::camera::visibility::NoFrustumCulling));
}

/// Advect, respawn and draw the streaks.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_flow(
    mut flow: ResMut<FlowField>,
    globe: Res<Globe>,
    time: Res<Time>,
    map: Res<crate::input::mapview::MapView>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    camera: Query<(&Transform, &Projection), With<Camera3d>>,
    mut streaks: Query<(&FlowStreaks, &mut Visibility, &mut Transform), Without<Camera3d>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let Ok((streak_mesh, mut vis, mut anchor)) = streaks.single_mut() else { return };
    let topo = &globe.topology;
    let field_len = match flow.mode {
        FlowMode::Wind => flow.wind.len(),
        _ => flow.current.len(),
    };
    let eye_planet = floating_origin.cam_pos.as_vec3();
    let lens = camera.single().ok().and_then(|(t, p)| match p {
        Projection::Perspective(p) => {
            let ty = (0.5 * p.fov).tan();
            Some(Lens { eye: eye_planet, fwd: t.forward().as_vec3(), right: t.right().as_vec3(), up: t.up().as_vec3(), ty, tx: ty * p.aspect_ratio })
        }
        _ => None,
    });
    // Streaks ride on the sphere; the flat map doesn't show them.
    let (Some(lens), true) = (lens, flow.mode != FlowMode::Off && map.t <= 0.0 && field_len == topo.len()) else {
        flow.tracers.clear();
        flow.seen = 0.0;
        if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
        return;
    };
    if flow.frames.len() != topo.len() || flow.space_gen != globe.space_gen {
        flow.frames = topo.pos.iter().map(|&p| sim::geom::tangent_frame(p)).collect();
        flow.space_gen = globe.space_gen;
        flow.rng = sim::rng::Rng::new(0x9e37_79b9_7f4a_7c15);
    }
    for _ in 0..SPAWN_PER_FRAME {
        if flow.tracers.len() >= STREAKS {
            break;
        }
        if let Some(t) = flow.spawn(topo, &lens) {
            flow.tracers.push(t);
        }
    }
    let theme = crate::ui::theme::get();
    let (typical, lift, slow, fast) = match flow.mode {
        FlowMode::Wind => (WIND_TYPICAL, WIND_LIFT, theme.wind_slow, theme.wind_fast),
        _ => (CURRENT_TYPICAL, CURRENT_LIFT, theme.current_slow, theme.current_fast),
    };
    let (slow, fast) = (slow.color().to_linear(), fast.color().to_linear());
    let dt = time.delta_secs().min(0.1);
    let wind = flow.mode == FlowMode::Wind;
    // The time-lapse follows the view: in calm air (a still plateau, slack
    // water) it speeds up, to as little as `CALM_FLOOR` of the typical
    // speed, so the streaks still show the way the air moves; never slower
    // than at the typical speed. Eased over about a second.
    let mean = if flow.tracers.is_empty() { typical } else { flow.tracers.iter().map(|t| t.speed).sum::<f32>() / flow.tracers.len() as f32 };
    flow.seen = if flow.seen <= 0.0 { mean } else { flow.seen + (mean - flow.seen) * (dt / 1.0).min(1.0) };
    let pace = flow.seen.clamp(CALM_FLOOR * typical, typical);
    let mut tracers = std::mem::take(&mut flow.tracers);
    let field = if wind { &flow.wind } else { &flow.current };
    tracers.retain_mut(|t| {
        t.age += dt;
        t.cell = topo.nearest(t.pos, t.cell);
        let c = t.cell as usize;
        if t.age > t.life || (!wind && flow.land[c]) {
            return false;
        }
        // The wind rides over the highest shown ground of the cell and its
        // neighbours (so over ridges, not into them), easing between cells.
        let target = lift
            + if wind {
                let shown = |i: usize| WIND_CLEAR * globe.ground_height_radii(i);
                topo.neighbors(c).iter().fold(shown(c), |m, &j| m.max(shown(j as usize)))
            } else {
                0.0
            };
        t.height = if t.height < 0.0 { target } else { t.height + (target - t.height) * (dt / HEIGHT_EASE).min(1.0) };
        let head = to_bevy(t.pos) * (1.0 + t.height);
        // Off screen, or over the horizon: gone.
        let on_screen = lens.ndc(head).is_some_and(|n| n.x.abs() <= 1.1 && n.y.abs() <= 1.1);
        if !on_screen || head.dot(lens.eye - head) < 0.0 {
            return false;
        }
        let v = field[c];
        t.speed = (v[0] * v[0] + v[1] * v[1]).sqrt();
        // Time-lapse by distance, so the view-angle speed is steady.
        let k = (SCREEN_RATE * head.distance(lens.eye) / pace) as f64;
        let (e, n) = flow.frames[c];
        let step = [0, 1, 2].map(|d| (e[d] * v[0] as f64 + n[d] * v[1] as f64) * k * dt as f64);
        t.since += dt;
        if t.since >= TRAIL_DT {
            t.since -= TRAIL_DT;
            t.trail.copy_within(0..TRAIL - 1, 1);
            t.trail[0] = head;
            t.filled = (t.filled + 1).min(TRAIL);
        }
        t.pos = sim::geom::normalize([0, 1, 2].map(|d| t.pos[d] + step[d]));
        true
    });
    // One ribbon per tracer, head first, facing the camera.
    let n = tracers.len();
    let verts = 2 * (TRAIL + 1) * n;
    let (mut pos, mut uv, mut col, mut idx) = (Vec::with_capacity(verts), Vec::with_capacity(verts), Vec::with_capacity(verts), Vec::with_capacity(6 * TRAIL * n));
    // The mesh sits at the camera, its vertices relative to it: blended
    // meshes draw far to near by their origin, and the patch and its rim
    // (blended, at the globe's centre) would otherwise paint over the
    // streaks. Depth still hides them behind the ground.
    let origin = lens.eye;
    anchor.translation = (floating_origin.cam_pos - floating_origin.origin).as_vec3();
    let mut pts = [Vec3::ZERO; TRAIL + 1];
    for t in &tracers {
        if t.filled == 0 {
            continue;
        }
        pts[0] = to_bevy(t.pos) * (1.0 + t.height);
        pts[1..=t.filled].copy_from_slice(&t.trail[..t.filled]);
        let m = t.filled + 1;
        let fade = (t.age / 0.5).min(1.0) * ((t.life - t.age) / 0.7).clamp(0.0, 1.0);
        let s = (t.speed / (2.0 * typical)).clamp(0.0, 1.0);
        let rgb = slow.mix(&fast, crate::util::math::smoothstep01(s));
        let colour = rgb.with_alpha(fade).to_f32_array();
        // The texture's tail end sits at the full trail's length, so a
        // young streak shows only its head part.
        let base = pos.len() as u32;
        for i in 0..m {
            let p = pts[i];
            let along = if i == 0 { pts[0] - pts[1] } else if i + 1 == m { pts[i - 1] - pts[i] } else { pts[i - 1] - pts[i + 1] };
            let side = along.cross(lens.eye - p).normalize_or_zero() * (HALF_WIDTH_ANGLE * p.distance(lens.eye));
            let v = i as f32 / TRAIL as f32;
            pos.push((p - side - origin).to_array());
            pos.push((p + side - origin).to_array());
            uv.push([0.0, v]);
            uv.push([1.0, v]);
            col.push(colour);
            col.push(colour);
        }
        for i in 0..(m - 1) as u32 {
            let a = base + 2 * i;
            idx.extend([a, a + 1, a + 3, a, a + 3, a + 2]);
        }
    }
    // An empty mesh only draws warnings.
    let shown = if idx.is_empty() { Visibility::Hidden } else { Visibility::Inherited };
    if *vis != shown {
        *vis = shown;
    }
    // Hidden when empty; an empty mesh makes Bevy warn every frame.
    if !idx.is_empty()
        && let Some(mut mesh) = meshes.get_mut(&streak_mesh.0)
    {
        let normals: Vec<[f32; 3]> = pos.iter().map(|p| (Vec3::from_array(*p) + origin).normalize_or_zero().to_array()).collect();
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, col);
        mesh.insert_indices(Indices::U32(idx));
    }
    flow.tracers = tracers;
}
