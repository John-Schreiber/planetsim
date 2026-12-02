//! The focus patch in the viewer (phases 3 and 4 of "bringing the canyon
//! into the game", docs/rendering-and-lod.md), first version.
//!
//! When the camera stays low over one place (`FOCUS_ALTITUDE`, for
//! `DWELL_S`), the sim thread cuts a patch there (`Patch::from_world`) and
//! hands it to the patch thread. That thread spins it up under the current
//! forcing, visibly, then keeps stepping it slowly, and publishes heights and
//! colours a few times a second (`SHOWN`). The viewer draws it as its own lit
//! mesh laid over the globe at the globe's relief scale: rock colour by the
//! layer at the surface, water blue. Zooming out or opening the map drops
//! it; the last few patches are kept, and coming back to one resumes it.
//! The globe's own shaders are untouched.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use sim::patch::{Patch, PatchParams};

/// Patch grid: cells per side and spacing, m (51 km square: from the low,
/// tilted close-up camera a smaller patch is a sliver near the horizon).
pub(crate) const PATCH_N: usize = 256;
pub(crate) const PATCH_DX: f64 = 200.0;
/// Camera altitude (planet radii) below which a patch starts, and above
/// which (twice this) it is dropped.
const FOCUS_ALTITUDE: f32 = 0.015;
/// How long the camera must stay over a place before a patch starts, s.
const DWELL_S: f32 = 1.5;
/// Spin-up under the current forcing, and the pace after it.
const SPIN_UP_MYR: f64 = 6.0;
const STEP_YR: f64 = 2000.0;
/// After spin-up: simulated Myr per real second.
const AFTER_MYR_S: f64 = 0.05;
/// Publish at most this often.
const PUBLISH_EVERY: Duration = Duration::from_millis(400);
/// Patches kept after you leave a place, so coming back resumes the one
/// you watched grow instead of spinning up a new one.
const CACHE_PATCHES: usize = 4;
/// A request this close to a kept patch's centre (as a share of the
/// patch's half-width) resumes that patch.
const RESUME_WITHIN: f64 = 0.6;

/// A patch's surface as published: heights above sea level (m) and linear
/// RGB per node, with its frame on the globe (simulation coordinates).
pub(crate) struct PatchFrame {
    pub(crate) version: u64,
    pub(crate) n: usize,
    pub(crate) dx: f64,
    pub(crate) center: [f64; 3],
    pub(crate) east: [f64; 3],
    pub(crate) north: [f64; 3],
    pub(crate) h: Vec<f32>,
    pub(crate) rgb: Vec<[f32; 3]>,
    pub(crate) myr: f64,
    pub(crate) spinning_up: bool,
    /// The kind of ground ("platform", "mountain belt", "volcanic").
    pub(crate) setting: &'static str,
}

/// A new patch for the patch thread (Some(None) = stop).
static PENDING: Mutex<Option<Option<Request>>> = Mutex::new(None);

/// A patch cut at `center`, with the globe's ground colour there (linear
/// RGB) for its plant cover, and its half-width in radians.
struct Request {
    patch: Patch,
    center: [f64; 3],
    ground: [f32; 3],
    half: f64,
}

/// A patch being stepped: its centre, its edges' mean height at the start,
/// its ground colour and half-width in radians.
struct Live {
    patch: Patch,
    center: [f64; 3],
    edge0: f64,
    ground: [f32; 3],
    half: f64,
}
/// The latest published surface.
pub(crate) static SHOWN: Mutex<Option<PatchFrame>> = Mutex::new(None);

/// On the sim thread: cut a patch at `center` (or stop with None).
pub(crate) fn request(world: Option<&sim::World>, center: Option<[f64; 3]>) {
    let next = match (world, center) {
        (Some(w), Some(c)) => {
            let patch = Patch::from_world(w, c, PATCH_N, PATCH_DX, w.seed, PatchParams::default());
            let cell = w.mesh.nearest_fast(c) as usize;
            let ground = sim::render::cell_colors(w, sim::render::Layer::Terrain)[cell];
            let half = 0.5 * PATCH_N as f64 * PATCH_DX / w.params.radius_m;
            Some(Request { patch, center: c, ground, half })
        }
        _ => None,
    };
    if let Ok(mut p) = PENDING.lock() {
        *p = Some(next);
    }
}

/// Status for the tool panel: "local landscape 3.2 Myr (spinning up)".
pub(crate) fn status() -> Option<String> {
    let s = SHOWN.lock().ok()?;
    let f = s.as_ref()?;
    Some(format!("local landscape ({}) {:.1} Myr{}", f.setting, f.myr, if f.spinning_up { " (spinning up)" } else { "" }))
}

/// The patch thread: steps whatever patch it was last given.
pub(crate) fn spawn_thread() {
    std::thread::Builder::new()
        .name("patch".into())
        .spawn(|| {
            let mut current: Option<Live> = None;
            // Patches left behind, most recent last.
            let mut kept: Vec<Live> = Vec::new();
            let mut version = 0u64;
            let mut last_publish = Instant::now();
            let mut last_step = Instant::now();
            loop {
                if let Some(next) = PENDING.lock().ok().and_then(|mut p| p.take()) {
                    if let Some(old) = current.take() {
                        kept.push(old);
                        if kept.len() > CACHE_PATCHES {
                            kept.remove(0);
                        }
                    }
                    current = next.map(|r| {
                        match kept.iter().position(|k| angle(k.center, r.center) < RESUME_WITHIN * k.half) {
                            // Back where a patch already grew: resume it,
                            // with today's plant colour.
                            Some(i) => Live { ground: r.ground, ..kept.remove(i) },
                            None => {
                                let edge0 = edge_mean(&r.patch);
                                Live { patch: r.patch, center: r.center, edge0, ground: r.ground, half: r.half }
                            }
                        }
                    });
                    if current.is_none()
                        && let Ok(mut s) = SHOWN.lock()
                    {
                        *s = None;
                    }
                    last_step = Instant::now();
                }
                let Some(Live { patch, center, edge0, ground, .. }) = current.as_mut() else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                let myr = patch.t / 1e6;
                if myr < SPIN_UP_MYR {
                    // As fast as it goes, so the landscape grows while you watch.
                    patch.step(STEP_YR);
                } else {
                    let due = last_step.elapsed().as_secs_f64() * AFTER_MYR_S * 1e6;
                    if due >= STEP_YR {
                        patch.step(STEP_YR);
                        last_step = Instant::now();
                    } else {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
                if last_publish.elapsed() >= PUBLISH_EVERY {
                    version += 1;
                    let frame = publish(patch, *center, *edge0, *ground, version);
                    if let Ok(mut s) = SHOWN.lock() {
                        *s = Some(frame);
                    }
                    last_publish = Instant::now();
                }
            }
        })
        .expect("spawn patch thread");
}

/// sRGB 0–255 to linear 0–1.
fn linear(c: [f64; 3]) -> [f32; 3] {
    c.map(|x| {
        let v = (x / 255.0) as f32;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    })
}

/// Angle between two directions, radians.
fn angle(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (a, b) = (sim::mesh::normalize(a), sim::mesh::normalize(b));
    (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0).acos()
}

/// Mean height of the patch's edge cells, m.
fn edge_mean(p: &Patch) -> f64 {
    let n = p.g.n;
    let edge: Vec<f64> = (0..n * n).filter(|&i| i % n == 0 || i % n == n - 1 || i / n == 0 || i / n == n - 1).map(|i| p.h[i]).collect();
    edge.iter().sum::<f64>() / edge.len().max(1) as f64
}

/// The surface to show: heights shifted so the edges keep their starting
/// level (spin-up packs millions of years of uplift into seconds, and the
/// globe around already has its own), and colours shaded by a relief
/// hillshade from the north-west, as a relief map is.
fn publish(p: &Patch, center: [f64; 3], edge0: f64, ground: [f32; 3], version: u64) -> PatchFrame {
    let n = p.g.n;
    let shift = edge_mean(p) - edge0;
    // Slope per cell (unexaggerated), for where plants can hold on.
    let slope = |i: usize| -> f64 {
        let (x, y) = (i % n, i / n);
        let at = |a: usize, b: usize| p.h[b * n + a];
        let gx = (at((x + 1).min(n - 1), y) - at(x.saturating_sub(1), y)) / (2.0 * p.g.dx);
        let gy = (at(x, (y + 1).min(n - 1)) - at(x, y.saturating_sub(1))) / (2.0 * p.g.dx);
        (gx * gx + gy * gy).sqrt()
    };
    let shade = |i: usize| -> f32 {
        let (x, y) = (i % n, i / n);
        let at = |a: usize, b: usize| p.h[b * n + a];
        let gx = (at((x + 1).min(n - 1), y) - at(x.saturating_sub(1), y)) / (2.0 * p.g.dx);
        let gy = (at(x, (y + 1).min(n - 1)) - at(x, y.saturating_sub(1))) / (2.0 * p.g.dx);
        // Light from the north-west, 45° up; slopes exaggerated ×3 to read.
        let (gx, gy) = (3.0 * gx, 3.0 * gy);
        let l = (gx * gx + gy * gy + 1.0).sqrt();
        let lam = ((gx * 0.5 - gy * 0.5 + 0.707) / l).max(0.0);
        (0.35 + 0.85 * lam) as f32
    };
    let (east, north) = sim::mesh::tangent_frame(center);
    let max_in = p.inflows.iter().map(|x| x.1).fold(0.0, f64::max);
    let river_q = (0.02 * max_in).max(2.0e9);
    let rgb = (0..p.h.len())
        .map(|i| {
            if p.h[i] <= 0.0 {
                return [0.02, 0.07, 0.16];
            }
            if p.flow.q.get(i).is_some_and(|&q| q > river_q) {
                return [0.05, 0.14, 0.22];
            }
            // Plants cover gentle ground as the globe shows them; cliffs
            // stay bare rock.
            let rock = linear(p.rock_at(i, p.h[i] - 1.0).props().col);
            let green = (p.cover[i] * (1.0 - (slope(i) / 0.35).min(1.0))) as f32;
            let c = [0, 1, 2].map(|k| rock[k] + (ground[k] - rock[k]) * green);
            c.map(|c| c * shade(i))
        })
        .collect();
    PatchFrame {
        version,
        n: p.g.n,
        dx: p.g.dx,
        center,
        east,
        north,
        h: p.h.iter().map(|&x| (x - shift) as f32).collect(),
        rgb,
        myr: p.t / 1e6,
        spinning_up: p.t / 1e6 < SPIN_UP_MYR,
        setting: match p.geo.setting {
            sim::patch::Setting::Platform => "platform",
            sim::patch::Setting::Orogen => "mountain belt",
            sim::patch::Setting::Volcanic => "volcanic",
        },
    }
}

// ----------------------------------------------------------------- viewer

#[derive(Component)]
pub(crate) struct PatchMesh;

/// Watch the camera: start a patch when it stays low over a place, drop it
/// when it climbs or the map opens.
#[derive(Default)]
pub(crate) struct Dwell {
    at: Option<(Vec3, Instant)>,
    active: Option<Vec3>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn focus_trigger(
    orbit: Res<crate::camera::Orbit>,
    map: Res<crate::mapview::MapView>,
    link: Res<crate::simthread::Link>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    globe: Res<crate::globe::Globe>,
    mut dwell: Local<Dwell>,
) {
    let low = orbit.altitude < FOCUS_ALTITUDE && map.t < 0.1;
    if !low {
        if dwell.active.is_some() && (orbit.altitude > 2.0 * FOCUS_ALTITUDE || map.t > 0.1) {
            dwell.active = None;
            let _ = link.tx.send(crate::simthread::Command::FocusPatch(None));
        }
        dwell.at = None;
        return;
    }
    let (Ok(window), Ok((cam, tf))) = (window.single(), camera.single()) else { return };
    let centre = Vec2::new(window.width(), window.height()) * 0.5;
    let Some(hit) = crate::pick::surface_under(centre, cam, tf, &globe, map.t) else { return };
    let here = hit.bevy_dir;
    // Half the patch's width, in radians.
    let reach = (0.5 * PATCH_N as f64 * PATCH_DX / globe.radius_m as f64) as f32;
    if dwell.active.is_some_and(|a| a.angle_between(here) < 0.6 * reach) {
        return;
    }
    match dwell.at {
        Some((p, since)) if p.angle_between(here) < 0.2 * reach => {
            if since.elapsed().as_secs_f32() >= DWELL_S {
                dwell.active = Some(here);
                dwell.at = None;
                let _ = link.tx.send(crate::simthread::Command::FocusPatch(Some(hit.dir)));
            }
        }
        _ => dwell.at = Some((here, Instant::now())),
    }
}

/// Rebuild the patch mesh when a new surface is published (or the relief
/// scale changes).
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_mesh(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    globe: Res<crate::globe::Globe>,
    map: Res<crate::mapview::MapView>,
    latest: Res<crate::ui::Latest>,
    mut shown: Query<(Entity, &Mesh3d, &mut Visibility), With<PatchMesh>>,
    mut last: Local<(u64, f32)>,
) {
    let guard = SHOWN.lock();
    let Ok(guard) = guard else { return };
    let Some(f) = guard.as_ref() else {
        for (e, _, _) in &shown {
            commands.entity(e).despawn();
        }
        *last = (0, 0.0);
        return;
    };
    // Only on the globe's terrain view: other layers colour the ground by
    // data the patch doesn't carry.
    let terrain = latest.0.as_ref().is_none_or(|f| f.layer == sim::render::Layer::Terrain);
    let vis = if map.t < 0.1 && terrain { Visibility::Inherited } else { Visibility::Hidden };
    for (_, _, mut v) in &mut shown {
        if *v != vis {
            *v = vis;
        }
    }
    let k = globe.shown_exaggeration / globe.radius_m;
    if last.0 == f.version && (last.1 - k).abs() <= 0.01 * k.max(1e-12) {
        return;
    }
    *last = (f.version, k);
    let mesh = build_mesh(f, k as f64, globe.radius_m as f64);
    match shown.iter().next() {
        Some((_, handle, _)) => {
            let _ = meshes.insert(&handle.0, mesh);
        }
        None => {
            // Unlit: the hillshade is baked into the colours (publish).
            // Double-sided: from inside the square the far skirt is seen
            // from behind, and it must still hide the hole in the globe.
            let material = materials.add(StandardMaterial {
                base_color: Color::WHITE,
                unlit: true,
                double_sided: true,
                cull_mode: None,
                ..default()
            });
            commands.spawn((PatchMesh, Mesh3d(meshes.add(mesh)), MeshMaterial3d(material), Transform::default(), vis));
        }
    }
}

fn build_mesh(f: &PatchFrame, k: f64, radius_m: f64) -> Mesh {
    let n = f.n;
    let half = 0.5 * n as f64 * f.dx;
    // A hair above the globe so the patch wins where both meet.
    let lift = 0.00002;
    let positions: Vec<[f32; 3]> = (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as f64 * f.dx - half, (i / n) as f64 * f.dx - half);
            let d = sim::mesh::normalize([0, 1, 2].map(|c| f.center[c] + (x * f.east[c] + y * f.north[c]) / radius_m));
            let r = 1.0 + k * (f.h[i] as f64).max(0.0) + lift;
            crate::to_bevy(d.map(|c| c * r)).to_array()
        })
        .collect();
    // PLANETSIM_PATCH_TINT=1: draw the patch magenta, to find it on screen.
    let tint = std::env::var_os("PLANETSIM_PATCH_TINT").is_some();
    let colours: Vec<[f32; 4]> = f.rgb.iter().map(|c| if tint { [1.0, 0.0, 1.0, 1.0] } else { [c[0], c[1], c[2], 1.0] }).collect();
    let mut indices = Vec::with_capacity((n - 1) * (n - 1) * 6);
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let i = (y * n + x) as u32;
            let (r, d, rd) = (i + 1, i + n as u32, i + n as u32 + 1);
            // Counter-clockwise seen from outside: east × north points out.
            indices.extend_from_slice(&[i, r, rd, i, rd, d]);
        }
    }
    // Skirts: walls from the edge down to sea level, so no gap opens where
    // the patch's edge stands above the globe (which leaves the square to
    // the patch); outside the square the globe hides them.
    let mut positions = positions;
    let mut colours = colours;
    let edge: Vec<usize> = (0..n - 1)
        .chain((0..n - 1).map(|y| y * n + n - 1))
        .chain((1..n).rev().map(|x| (n - 1) * n + x))
        .chain((1..n).rev().map(|y| y * n))
        .collect();
    let base = positions.len() as u32;
    for &i in &edge {
        let p = Vec3::from_array(positions[i]);
        positions.push((p.normalize() * (1.0 - lift as f32)).to_array());
        let c = colours[i];
        colours.push([c[0] * 0.8, c[1] * 0.8, c[2] * 0.8, 1.0]);
    }
    let m = edge.len();
    for k in 0..m {
        let (a, b) = (edge[k] as u32, edge[(k + 1) % m] as u32);
        let (a2, b2) = (base + k as u32, base + ((k + 1) % m) as u32);
        // The edge loop runs counter-clockwise seen from outside: the wall
        // faces outward with this order.
        indices.extend_from_slice(&[a, a2, b2, a, b2, b]);
    }
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colours);
    mesh.insert_indices(Indices::U32(indices));
    mesh.compute_smooth_normals();
    mesh
}

/// Tell the globe shader where the patch is, so it leaves that square to
/// the patch (slightly inset, so the two overlap rather than gap).
pub(crate) fn update_hole(
    map: Res<crate::mapview::MapView>,
    globe: Res<crate::globe::Globe>,
    latest: Res<crate::ui::Latest>,
    mut materials: ResMut<Assets<crate::effects::GlobeMaterial>>,
) {
    let terrain = latest.0.as_ref().is_none_or(|f| f.layer == sim::render::Layer::Terrain);
    let hole = match SHOWN.lock().ok().as_deref().and_then(|f| f.as_ref()) {
        Some(f) if map.t < 0.1 && terrain => {
            let half = 0.5 * (f.n - 1) as f64 * f.dx / globe.radius_m as f64;
            crate::to_bevy(f.center).normalize().extend((0.97 * half) as f32)
        }
        _ => Vec4::ZERO,
    };
    for (_, m) in materials.iter_mut() {
        if m.data.focus != hole {
            m.data.focus = hole;
        }
    }
}
