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

use std::sync::{Arc, Mutex};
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
/// Publish at most this often while spinning up (the landscape grows while
/// you watch), and after it, when it changes slowly: each publish uploads
/// a new mesh and textures, which costs the viewer a frame or two.
const PUBLISH_EVERY: Duration = Duration::from_millis(400);
const PUBLISH_EVERY_AFTER: Duration = Duration::from_secs(3);
/// Texture size (texels per side) while spinning up, and after.
const TEX_SPIN_UP: usize = 512;
const TEX_FULL: usize = 1024;
/// Patches kept after you leave a place, so coming back resumes the one
/// you watched grow instead of spinning up a new one.
const CACHE_PATCHES: usize = 4;
/// A request this close to a kept patch's centre (as a share of the
/// patch's half-width) resumes that patch.
const RESUME_WITHIN: f64 = 0.6;

/// A patch's surface as published: the amplified heights and texture
/// (`patchtex::Surface`), with its frame on the globe (simulation
/// coordinates).
pub(crate) struct PatchFrame {
    pub(crate) version: u64,
    pub(crate) n: usize,
    pub(crate) dx: f64,
    pub(crate) center: [f64; 3],
    pub(crate) east: [f64; 3],
    pub(crate) north: [f64; 3],
    pub(crate) surface: crate::patchtex::Surface,
    /// Per patch cell, the near field's detail at the cut (m, before the
    /// coast's fade), and the patch's heights as seeded (m above sea at the
    /// cut). The overlay draws the live cells' surface with this detail,
    /// plus what the patch has changed since its seed (`shore`), so the
    /// patch rides on the live heights and sea level.
    pub(crate) detail: Arc<Vec<f64>>,
    pub(crate) seed: Arc<Vec<f64>>,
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
    ground: Vec<[f32; 3]>,
    detail: Arc<Vec<f64>>,
    weathering: f64,
    half: f64,
}

/// A patch being stepped: its centre, its edges' mean height at the start,
/// its ground colour and half-width in radians.
struct Live {
    patch: Patch,
    center: [f64; 3],
    edge0: f64,
    /// Heights as cut from the world (the near field's surface there).
    h0: Arc<Vec<f64>>,
    ground: Vec<[f32; 3]>,
    detail: Arc<Vec<f64>>,
    weathering: f64,
    half: f64,
}
/// The latest published surface.
pub(crate) static SHOWN: Mutex<Option<Arc<PatchFrame>>> = Mutex::new(None);

/// On the sim thread: cut a patch at `center` (or stop with None).
/// Where to cut a focus patch, and the ground the viewer shows there.
pub(crate) struct Focus {
    pub(crate) at: [f64; 3],
    /// Cell elevations and sea level on screen (m). The viewer plays the
    /// simulation back behind the live world, by up to a Myr or more when
    /// zoomed in (time crawls there while the playback catches up), so the
    /// live world's ground can differ from what was looked at by kilometres
    /// on an active margin; the patch starts from what was on screen.
    pub(crate) elevation: Vec<f32>,
    pub(crate) sea_level: f32,
    /// Terrain colours on screen (linear), for the patch's ground colour.
    pub(crate) colors: Vec<[f32; 3]>,
}

impl Focus {
    pub(crate) fn at(at: [f64; 3], globe: &crate::globe::Globe) -> Focus {
        Focus { at, elevation: globe.elevation.clone(), sea_level: globe.sea_level, colors: globe.terrain_colors.clone() }
    }
}

pub(crate) fn request(world: Option<&sim::World>, focus: Option<Focus>) {
    let next = match (world, focus) {
        (Some(w), Some(f)) => {
            let c = f.at;
            let mut patch = Patch::from_world(w, c, PATCH_N, PATCH_DX, w.seed, PatchParams::default());
            let (ground, detail) = add_near_detail(w, &f, &mut patch);
            // The sea follows the heights as now shaped.
            patch.reset_sea();
            let half = 0.5 * PATCH_N as f64 * PATCH_DX / w.params.radius_m;
            // Chemical weathering where it was cut: warm and wet, as
            // `sim::ground::cell_ground` reckons it for the globe's cells.
            let cell = w.mesh.nearest_fast(c) as usize;
            let (temp, rain) = (w.climate.temperature_c[cell], w.climate.precip_m_yr[cell]);
            let weathering = sim::noise::smoothstep(0.0, 28.0, temp) * sim::noise::smoothstep(0.2, 2.5, rain);
            Some(Request { patch, center: c, ground, detail: Arc::new(detail), weathering, half })
        }
        _ => None,
    };
    if let Ok(mut p) = PENDING.lock() {
        *p = Some(next);
    }
}

/// Give a freshly cut patch the near field's surface there (`shore`): the
/// cells as the globe shows them, its coast, and the near field's fractal
/// detail down to the patch's own spacing, so it starts as the ground looked
/// from above and erosion carves that, rather than the smooth cell surface.
/// Its sea is where that surface is below sea level, so the patch's coast
/// starts on the near field's.
/// Returns the globe's ground colour per patch cell (linear RGB, blended
/// across the cells as the globe blends them), so the patch's rim meets
/// the globe's colours around it and its plants take the local colour; and
/// the near field's detail per cell (m, before the coast's fade), which the
/// overlay draws over the live cells (`PatchFrame::detail`).
fn add_near_detail(w: &sim::World, focus: &Focus, p: &mut Patch) -> (Vec<[f32; 3]>, Vec<f64>) {
    use rayon::prelude::*;
    let center = focus.at;
    let topology = &w.mesh;
    // The ground as shown (see `Focus`), else the live world's.
    let (elevation, sea) = if focus.elevation.len() == w.elevation.len() {
        (focus.elevation.clone(), focus.sea_level as f64)
    } else {
        (w.elevation.iter().map(|&e| e as f32).collect(), w.params.sea_level_m)
    };
    let rough = crate::nearfield::roughness(topology, &elevation, sea as f32);
    let amps = crate::shore::cell_noise_amp(topology, &elevation.iter().map(|&e| e - sea as f32).collect::<Vec<_>>());
    let tris_of = crate::nearfield::tris_of(topology);
    let noise = sim::noise::Noise::new(crate::nearfield::DETAIL_SEED);
    let cell = topology.mean_spacing();
    let radius = w.params.radius_m;
    let (east, north) = sim::mesh::tangent_frame(center);
    let n = p.g.n;
    let half = 0.5 * n as f64 * p.g.dx;
    let min_wavelength = detail_min_wavelength(p.g.dx, radius);
    // The overlay's nodes are half a cell apart (`patchtex::amplify`).
    let node = 0.5 * p.g.dx / radius;
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    // The colours on screen (see `Focus`), else the live world's.
    let colours: Vec<[f32; 3]> = if focus.colors.len() == w.elevation.len() {
        focus.colors.clone()
    } else {
        sim::render::cell_colors(w, sim::render::Layer::Terrain).into_iter().map(|c| c.map(lin)).collect()
    };
    #[allow(clippy::type_complexity)]
    let (detail, (ground, start)): (Vec<f64>, (Vec<[f32; 3]>, Vec<(f64, f64)>)) = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % n) as f64 * p.g.dx - half, (i / n) as f64 * p.g.dx - half);
            let d = sim::mesh::normalize([0, 1, 2].map(|k| center[k] + (x * east[k] + y * north[k]) / radius));
            let (tri, wts) = crate::nearfield::locate(topology, &tris_of, d);
            let r = tri.iter().zip(wts).map(|(&c, w)| rough[c as usize] * w as f64).sum::<f64>();
            let g = [0, 1, 2].map(|k| tri.iter().zip(wts).map(|(&c, w)| colours[c as usize][k] * w).sum::<f32>());
            let above = tri.map(|c| elevation[c as usize] as f64 - sea);
            let up = crate::to_bevy(d).normalize();
            let a = crate::nearfield::detail(&noise, up, r, cell, min_wavelength, 1.0);
            let coast = crate::shore::vertex_noise(up, node) as f64;
            // The near field's surface here, as the overlay draws it at the
            // cut (`Patch::from_world`'s own fine relief is replaced).
            (a, (g, crate::shore::surface(above, tri.map(|c| amps[c as usize]), wts, coast, a, 0.0)))
        })
        .unzip();
    if std::env::var_os("PLANETSIM_DEMO").is_some() {
        let c = topology.nearest_fast(center) as usize;
        let (lo, hi) = detail.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        let sea_share = start.iter().filter(|&&(f, s)| !crate::shore::is_land(f, s)).count() as f64 / start.len().max(1) as f64;
        eprintln!("demo: patch detail {lo:.0}..{hi:.0} m, roughness here {:.0} m, cell spacing {cell:.5}, shortest wavelength {min_wavelength:.6}, sea {:.0} %", rough[c], 100.0 * sea_share);
        eprintln!("demo: cut at cell {c}: shown {:.0} m, live world {:.0} m (at {:.2} Myr)", elevation[c] as f64 - sea, w.elevation[c] - w.params.sea_level_m, w.time_yr / 1e6);
    }
    p.h = start.into_iter().map(|(f, _)| f).collect();
    (ground, detail)
}

/// The shortest wavelength of the patch's starting detail, radians: two
/// cells (the near field uses the same over the patch, so the two meet).
pub(crate) fn detail_min_wavelength(dx: f64, radius_m: f64) -> f64 {
    2.0 * dx / radius_m
}

/// Status for the tool panel: "local landscape 3.2 Myr (spinning up)".
pub(crate) fn status() -> Option<String> {
    let s = SHOWN.lock().ok()?;
    let f = s.as_ref()?;
    Some(format!("local landscape ({}) {:.1} Myr{}", f.setting, f.myr, if f.spinning_up { " (spinning up)" } else { "" }))
}

/// The patch thread: steps whatever patch it was last given. It and its
/// parallel work (stepping, and baking each publish) run in their own pool
/// at the simulation's background priority: on rayon's global pool at
/// normal priority they starved the viewer for 20-40 ms before every
/// publish while the patch spun up.
pub(crate) fn spawn_thread() {
    use crate::simthread::{Background, background_pool, cores, lower_priority};
    std::thread::Builder::new()
        .name("patch".into())
        .spawn(|| {
            lower_priority(Background::Simulation);
            background_pool((cores() / 4).max(2), Background::Simulation).install(run_thread);
        })
        .expect("spawn patch thread");
}

fn run_thread() {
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
                        let h0 = Arc::new(r.patch.h.clone());
                        Live { patch: r.patch, center: r.center, edge0, h0, ground: r.ground, detail: r.detail, weathering: r.weathering, half: r.half }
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
        let Some(Live { patch, center, edge0, h0, ground, detail, weathering, .. }) = current.as_mut() else {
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
        let every = if patch.t / 1e6 < SPIN_UP_MYR { PUBLISH_EVERY } else { PUBLISH_EVERY_AFTER };
        // The first publish after spin-up comes at once (full-size
        // textures replace the spin-up ones).
        let just_spun_up = myr < SPIN_UP_MYR && patch.t / 1e6 >= SPIN_UP_MYR;
        if last_publish.elapsed() >= every || just_spun_up {
            version += 1;
            let frame = publish(patch, h0, *center, *edge0, ground, detail.clone(), *weathering, version);
            if let Ok(mut s) = SHOWN.lock() {
                *s = Some(Arc::new(frame));
            }
            last_publish = Instant::now();
        }
    }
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
/// globe around already has its own), amplified below cell size and baked
/// into a texture (`patchtex`).
#[allow(clippy::too_many_arguments)]
fn publish(p: &Patch, h0: &Arc<Vec<f64>>, center: [f64; 3], edge0: f64, ground: &[[f32; 3]], detail: Arc<Vec<f64>>, weathering: f64, version: u64) -> PatchFrame {
    let shift = edge_mean(p) - edge0;
    let spinning_up = p.t / 1e6 < SPIN_UP_MYR;
    // Coarser while it grows (publishes come often then), full detail after.
    let tex_n = if spinning_up { TEX_SPIN_UP } else { TEX_FULL };
    // The detail is fixed to the place, so it doesn't shimmer between publishes.
    let seed = (center[0] * 7.3e6) as i64 as u32 ^ (center[1] * 3.1e6) as i64 as u32 ^ (center[2] * 1.7e6) as i64 as u32;
    let surface = crate::patchtex::amplify(p, h0, shift, ground, tex_n, seed, weathering);
    let (east, north) = sim::mesh::tangent_frame(center);
    PatchFrame {
        version,
        n: p.g.n,
        dx: p.g.dx,
        center,
        east,
        north,
        surface,
        detail,
        seed: h0.clone(),
        myr: p.t / 1e6,
        spinning_up,
        setting: match p.geo.setting {
            sim::patch::Setting::Platform => "platform",
            sim::patch::Setting::Orogen => "mountain belt",
            sim::patch::Setting::Volcanic => "volcanic",
            sim::patch::Setting::Rift => "rift",
            sim::patch::Setting::BasinRange => "basin and range",
            sim::patch::Setting::FoldThrust => "fold-and-thrust belt",
            sim::patch::Setting::Transform => "strike-slip zone",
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
                let _ = link.tx.send(crate::simthread::Command::FocusPatch(Some(Focus::at(hit.dir, &globe))));
            }
        }
        _ => dwell.at = Some((here, Instant::now())),
    }
}

/// Where a patch's grid lies on the globe: its mesh changes only with this.
type Placement = ([u64; 3], usize, u64, usize);

fn placement(f: &PatchFrame) -> Placement {
    (f.center.map(f64::to_bits), f.n, f.dx.to_bits(), f.surface.mesh_n)
}

/// A patch surface being prepared on a worker thread: its height map and
/// two mip-mapped textures, and the grid mesh when the patch has moved.
/// The relief itself is placed on the GPU (patch.wesl) from the height map
/// at the shown relief scale, so a publish uploads about a megabyte of
/// heights instead of a 12 MB mesh, and zooming rebuilds nothing.
#[derive(Default)]
pub(crate) struct PatchBuild {
    /// Placement and surface version on screen.
    shown: Option<(Placement, u64)>,
    /// What is being built, and where it will arrive.
    #[allow(clippy::type_complexity)]
    pending: Option<((Placement, u64), Arc<Mutex<Option<(Option<Mesh>, [Image; 3])>>>)>,
}

/// Bring a newly published surface on screen, prepared off the main thread.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_mesh(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<PatchMaterial>>,
    mut images: ResMut<Assets<Image>>,
    globe: Res<crate::globe::Globe>,
    map: Res<crate::mapview::MapView>,
    latest: Res<crate::ui::Latest>,
    mut shown: Query<(Entity, &Mesh3d, &MeshMaterial3d<PatchMaterial>, &mut Visibility), With<PatchMesh>>,
    mut state: Local<PatchBuild>,
) {
    // Hold the lock only to take a handle: the patch thread publishes into it.
    // (Only in the old look; see `update_overlay`.)
    let frame = if old_look() { SHOWN.lock().ok().and_then(|s| s.clone()) } else { None };
    let Some(f) = frame else {
        for (e, _, _, _) in &shown {
            commands.entity(e).despawn();
        }
        *state = PatchBuild::default();
        return;
    };
    // Only on the globe's terrain view: other layers colour the ground by
    // data the patch doesn't carry.
    let terrain = latest.0.as_ref().is_none_or(|f| f.layer == sim::render::Layer::Terrain);
    let vis = if map.t < 0.1 && terrain { Visibility::Inherited } else { Visibility::Hidden };
    for (_, _, _, mut v) in &mut shown {
        if *v != vis {
            *v = vis;
        }
    }
    // A finished build goes on screen.
    let done = state.pending.as_ref().and_then(|(_, slot)| slot.lock().ok().and_then(|mut m| m.take()));
    if let Some((mesh, [albedo, surface, height])) = done
        && let Some((key, _)) = state.pending.take()
    {
        state.shown = Some(key);
        match shown.iter().next() {
            Some((_, handle, material, _)) => {
                if let Some(mesh) = mesh {
                    let _ = meshes.insert(&handle.0, mesh);
                }
                if let Some(m) = materials.get(&material.0) {
                    let _ = images.insert(&m.albedo, albedo);
                    let _ = images.insert(&m.surface, surface);
                    let _ = images.insert(&m.height, height);
                }
            }
            None => {
                if let Some(mesh) = mesh {
                    // Lit like the globe (patch.wesl); double-sided: from
                    // inside the square the far skirt is seen from behind.
                    let material = materials.add(PatchMaterial {
                        light: PatchLight::default(),
                        albedo: images.add(albedo),
                        surface: images.add(surface),
                        height: images.add(height),
                    });
                    // The mesh lies on the bare sphere and the relief is
                    // raised on the GPU, so its bounds don't hold it.
                    commands.spawn((
                        PatchMesh,
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(material),
                        Transform::default(),
                        bevy::camera::visibility::NoFrustumCulling,
                        vis,
                    ));
                }
            }
        }
    }
    // A worker that ended without a result (it panicked): build again.
    if let Some((_, slot)) = &state.pending
        && Arc::strong_count(slot) == 1
        && slot.lock().map(|m| m.is_none()).unwrap_or(true)
    {
        state.pending = None;
    }
    if state.pending.is_some() {
        return;
    }
    let key = (placement(&f), f.version);
    if state.shown == Some(key) {
        return;
    }
    let with_mesh = state.shown.is_none_or(|(p, _)| p != key.0) || shown.is_empty();
    let slot = Arc::new(Mutex::new(None));
    let out = slot.clone();
    let radius_m = globe.radius_m as f64;
    std::thread::spawn(move || {
        let mesh = with_mesh.then(|| build_mesh(&f, radius_m));
        let images = [texture(&f.surface, false), texture(&f.surface, true), height_map(&f.surface)];
        if let Ok(mut m) = out.lock() {
            *m = Some((mesh, images));
        }
    });
    state.pending = Some((key, slot));
}

/// The mesh nodes' heights above sea (m), read by patch.wesl's vertex stage.
fn height_map(s: &crate::patchtex::Surface) -> Image {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let m = s.mesh_n as u32;
    let data: Vec<u8> = s.mesh_h.iter().flat_map(|h| h.max(0.0).to_le_bytes()).collect();
    Image::new(
        Extent3d { width: m, height: m, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::R32Float,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// The albedo texture (sRGB), or with `surface` the lighting inputs (linear).
fn texture(s: &crate::patchtex::Surface, surface: bool) -> Image {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let n = s.tex_n as u32;
    // PLANETSIM_PATCH_TINT=1: draw the patch magenta, to find it on screen.
    let data = if surface {
        s.surf.clone()
    } else if std::env::var_os("PLANETSIM_PATCH_TINT").is_some() {
        [255u8, 0, 255, 255].repeat(s.tex_n * s.tex_n)
    } else {
        s.tex.clone()
    };
    // A full mip chain, sampled with anisotropic filtering: from afar the
    // fine slopes average out (as the near field's do) instead of
    // aliasing into speckle, and grazing views stay sharp along the view.
    let (data, levels) = mip_chain(data, s.tex_n, !surface);
    let mut image = Image::new(
        Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        if surface { TextureFormat::Rgba8Unorm } else { TextureFormat::Rgba8UnormSrgb },
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.mip_level_count = levels;
    image.sampler = bevy::image::ImageSampler::Descriptor(bevy::image::ImageSamplerDescriptor {
        mag_filter: bevy::image::ImageFilterMode::Linear,
        min_filter: bevy::image::ImageFilterMode::Linear,
        mipmap_filter: bevy::image::ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    // PLANETSIM_PATCH_DUMP=1: save the textures as out/patch-albedo.png and
    // out/patch-surface.png (alpha dropped), to check what was baked.
    if std::env::var_os("PLANETSIM_PATCH_DUMP").is_some() {
        let rgba: Vec<u8> = s.tex.chunks(4).zip(s.surf.chunks(4)).flat_map(|(a, b)| if surface { [b[0], b[1], b[2], 255] } else { [a[0], a[1], a[2], 255] }).collect();
        let dump = Image::new(
            Extent3d { width: n, height: n, depth_or_array_layers: 1 },
            TextureDimension::D2,
            rgba,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        if let Ok(img) = dump.try_into_dynamic() {
            let name = if surface { "patch-surface.png" } else { "patch-albedo.png" };
            let _ = img.save(crate::simthread::repo_dir("out").join(name));
        }
    }
    image
}

/// Level 0 followed by each half-size level down to 1x1, box-filtered (in
/// linear light for sRGB colour; the alpha, a material id there, is taken
/// from one texel, not averaged). Returns the data and the level count.
fn mip_chain(base: Vec<u8>, n: usize, srgb: bool) -> (Vec<u8>, u32) {
    let to_lin: Vec<f32> = (0..256)
        .map(|v| {
            let c = v as f32 / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        })
        .collect();
    let to_byte = |c: f32| -> u8 {
        let c = c.clamp(0.0, 1.0);
        let s = if srgb { if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 } } else { c };
        (s * 255.0 + 0.5) as u8
    };
    let mut out = base;
    let (mut start, mut size, mut levels) = (0usize, n, 1u32);
    while size > 1 && size.is_power_of_two() {
        let half = size / 2;
        let mut next = Vec::with_capacity(half * half * 4);
        for y in 0..half {
            for x in 0..half {
                let texel = |dx: usize, dy: usize| start + ((2 * y + dy) * size + 2 * x + dx) * 4;
                let quad = [texel(0, 0), texel(1, 0), texel(0, 1), texel(1, 1)];
                for k in 0..4 {
                    if srgb && k == 3 {
                        next.push(out[quad[0] + 3]);
                    } else if srgb {
                        next.push(to_byte(quad.iter().map(|&q| to_lin[out[q + k] as usize]).sum::<f32>() * 0.25));
                    } else {
                        next.push(((quad.iter().map(|&q| out[q + k] as u32).sum::<u32>() + 2) / 4) as u8);
                    }
                }
            }
        }
        start = out.len();
        out.extend_from_slice(&next);
        size = half;
        levels += 1;
    }
    (out, levels)
}

/// The patch's lighting inputs, copied from the globe's each frame.
#[derive(Clone, Debug, Default, bevy::render::render_resource::ShaderType)]
pub(crate) struct PatchLight {
    /// Toward the sun; w = intensity.
    pub(crate) sun: Vec4,
    /// Camera position; w = ambient light.
    pub(crate) camera: Vec4,
    /// The patch's east (Bevy axes); w = relief exaggeration shown.
    pub(crate) east: Vec4,
    pub(crate) flags: Vec4,
}

#[derive(Asset, TypePath, bevy::render::render_resource::AsBindGroup, Clone, Debug)]
pub(crate) struct PatchMaterial {
    #[uniform(0)]
    pub(crate) light: PatchLight,
    #[texture(1)]
    #[sampler(2)]
    pub(crate) albedo: Handle<Image>,
    #[texture(3)]
    #[sampler(4)]
    pub(crate) surface: Handle<Image>,
    /// Heights above sea (m) at the mesh nodes, R32Float.
    #[texture(5, sample_type = "float", filterable = false, visibility(vertex))]
    pub(crate) height: Handle<Image>,
}

impl Material for PatchMaterial {
    fn vertex_shader() -> bevy::shader::ShaderRef {
        bevy::shader::ShaderRef::Handle(crate::effects::PATCH_SHADER)
    }
    fn fragment_shader() -> bevy::shader::ShaderRef {
        bevy::shader::ShaderRef::Handle(crate::effects::PATCH_SHADER)
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    // The rim fades out over the near field and globe drawn under it
    // (patch.wesl), so the two renderers' textures cross-fade, not cut.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        let vertex = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(2),
        ])?;
        descriptor.vertex.buffers = vec![vertex];
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The patch's grid on the bare unit sphere (patch.wesl raises it by the
/// height map), with skirts: walls from the edge down to sea level, so no
/// gap opens where the patch's edge stands above the globe (which leaves
/// the square to the patch); outside the square the globe hides them. Skirt
/// vertices carry alpha 0 (left at sea level) and the edge's texels, a
/// little darker.
fn build_mesh(f: &PatchFrame, radius_m: f64) -> Mesh {
    let m = f.surface.mesh_n;
    let half = 0.5 * f.n as f64 * f.dx;
    // Mesh nodes span the patch's cells; node spacing in cells.
    let per = (f.n - 1) as f64 / (m - 1) as f64;
    let mut positions: Vec<[f32; 3]> = (0..m * m)
        .map(|i| {
            let (x, y) = ((i % m) as f64 * per * f.dx - half, (i / m) as f64 * per * f.dx - half);
            let d = sim::mesh::normalize([0, 1, 2].map(|c| f.center[c] + (x * f.east[c] + y * f.north[c]) / radius_m));
            crate::to_bevy(d).to_array()
        })
        .collect();
    let mut uvs: Vec<[f32; 2]> = (0..m * m).map(|i| [(i % m) as f32 / (m - 1) as f32, (i / m) as f32 / (m - 1) as f32]).collect();
    let mut colours: Vec<[f32; 4]> = vec![[1.0; 4]; m * m];
    let mut indices = Vec::with_capacity((m - 1) * (m - 1) * 6 + 24 * m);
    for y in 0..m - 1 {
        for x in 0..m - 1 {
            let i = (y * m + x) as u32;
            let (r, d, rd) = (i + 1, i + m as u32, i + m as u32 + 1);
            // Counter-clockwise seen from outside: east × north points out.
            indices.extend_from_slice(&[i, r, rd, i, rd, d]);
        }
    }
    let edge: Vec<usize> = (0..m - 1)
        .chain((0..m - 1).map(|y| y * m + m - 1))
        .chain((1..m).rev().map(|x| (m - 1) * m + x))
        .chain((1..m).rev().map(|y| y * m))
        .collect();
    let base = positions.len() as u32;
    for &i in &edge {
        positions.push(positions[i]);
        uvs.push(uvs[i]);
        colours.push([0.92, 0.92, 0.92, 0.0]);
    }
    let e = edge.len();
    for k in 0..e {
        let (a, b) = (edge[k] as u32, edge[(k + 1) % e] as u32);
        let (a2, b2) = (base + k as u32, base + ((k + 1) % e) as u32);
        // The edge loop runs counter-clockwise seen from outside: the wall
        // faces outward with this order.
        indices.extend_from_slice(&[a, a2, b2, a, b2, b]);
    }
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colours);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Share of the patch's half width the globe leaves to it. Outside this the
/// globe still draws and the patch's rim fades out over it (patch.wesl
/// fades from 0.87 to 0.99; patchtex.rs RIM_FLAT is where the heights
/// have eased to the starting ones; keep the three in step).
pub(crate) const HOLE: f64 = 0.86;

/// Tell the globe shader where the patch is, so it leaves that square to
/// the patch, all but the rim where the two cross-fade.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_hole(
    map: Res<crate::mapview::MapView>,
    globe: Res<crate::globe::Globe>,
    latest: Res<crate::ui::Latest>,
    mut materials: ResMut<Assets<crate::effects::GlobeMaterial>>,
    mut patch_materials: ResMut<Assets<PatchMaterial>>,
    mut overlay_materials: ResMut<Assets<OverlayMaterial>>,
    mut overlays: Query<&mut Visibility, With<OverlayMesh>>,
    orbit: Res<crate::camera::Orbit>,
) {
    let terrain = latest.0.as_ref().is_none_or(|f| f.layer == sim::render::Layer::Terrain);
    let frame = on_screen();
    let hole = match frame.as_deref() {
        Some(f) if map.t < 0.1 && terrain => {
            let half = 0.5 * (f.n - 1) as f64 * f.dx / globe.radius_m as f64;
            crate::to_bevy(f.center).normalize().extend((HOLE * half) as f32)
        }
        _ => Vec4::ZERO,
    };
    for (_, m) in materials.iter_mut() {
        if m.data.focus != hole {
            m.data.focus = hole;
        }
    }
    // The patch is lit as the globe is.
    if hole != Vec4::ZERO
        && let Some((_, g)) = materials.iter().next()
        && let Some(f) = frame.as_deref()
    {
        let light = PatchLight {
            sun: g.data.sun,
            camera: g.data.camera,
            east: crate::to_bevy(f.east).normalize().extend(globe.shown_exaggeration),
            // The relief scale in radii per metre, for the vertex stage.
            flags: Vec4::new(g.data.detail.z, globe.shown_exaggeration / globe.radius_m, 0.0, 0.0),
        };
        for (_, m) in patch_materials.iter_mut() {
            m.light = light.clone();
        }
        // The overlay draws what the near field's copy draws (no holes,
        // the softer bump), and fades at its rim (focus.w < 0: minus its
        // half width).
        let mut data = g.data.clone();
        // x: the near field's finest vertex spacing, radians (the overlay
        // smooths its relief to about that).
        let spacing = (orbit.altitude as f64 * crate::nearfield::SPACING_PER_ALTITUDE).max(2e-6);
        // y: how far the relief has morphed from the one published before.
        let morph = f32::from_bits(MORPH.load(std::sync::atomic::Ordering::Relaxed));
        data.near = Vec4::new(spacing as f32, morph, 0.0, -1.0);
        data.focus = crate::to_bevy(f.center).normalize().extend(-(0.5 * (f.n - 1) as f64 * f.dx / globe.radius_m as f64) as f32);
        for (_, m) in overlay_materials.iter_mut() {
            m.data = data.clone();
        }
    }
    let vis = if hole != Vec4::ZERO && !crate::bench::hides_overlay() { Visibility::Inherited } else { Visibility::Hidden };
    for mut v in &mut overlays {
        if *v != vis {
            *v = vis;
        }
    }
}

// ---------------------------------------------------------------- overlay

/// `PLANETSIM_PATCH_OLD=1`: draw the patch with its own material
/// (`PatchMaterial`, patch.wesl) instead of as part of the near field.
pub(crate) fn old_look() -> bool {
    std::env::var_os("PLANETSIM_PATCH_OLD").is_some()
}

/// The focus patch drawn with the globe's own shaders, as part of the near
/// field (docs/patch-overlay.md): the near field's surface there, plus the
/// near field's detail and the patch's change since its seed over the live
/// cells (`relief`, `shore`), so lighting, colour,
/// snow and rock follow the same rules on both sides of its rim.
#[derive(Asset, TypePath, bevy::render::render_resource::AsBindGroup, Clone, Debug)]
pub(crate) struct OverlayMaterial {
    #[uniform(0)]
    pub(crate) data: crate::effects::GlobeUniform,
    #[storage(1, read_only)]
    pub(crate) cells: Handle<bevy::render::storage::ShaderBuffer>,
    /// Per mesh node (`relief_map`): x the near field's detail at the cut (m),
    /// y the patch's change since its seed (m), zw their gradient
    /// (m per radian along the patch's east and north). Rgba32Float.
    #[texture(2, sample_type = "float", filterable = false, visibility(vertex))]
    pub(crate) relief: Handle<Image>,
    /// The relief published before: the shader blends from it to `relief`
    /// (near.y, 0 … 1), so a publish eases in instead of popping.
    #[texture(7, sample_type = "float", filterable = false, visibility(vertex))]
    pub(crate) relief_prev: Handle<Image>,
    /// The baked noise (`noisetex.rs`), read by globe.wgsl's `tnoise`.
    #[texture(3, dimension = "3d")]
    #[sampler(4)]
    pub(crate) noise: Handle<Image>,
    /// Four independent noises (`noisetex.rs`), read by globe.wgsl's
    /// `fbm_looks` (mottle and snow line in one octave loop).
    #[texture(10, dimension = "3d")]
    pub(crate) noise4: Handle<Image>,
    /// The baked wind waves (`noisetex.rs`), read by globe.wgsl's `wind_waves`.
    #[texture(5, dimension = "3d")]
    #[sampler(6)]
    pub(crate) waves: Handle<Image>,
    /// Per mesh node, the patch's ground (`patchtex::Surface::ground`),
    /// Rgba32Uint, and the one published before (morphed from as `relief`).
    #[texture(8, sample_type = "u_int", visibility(vertex))]
    pub(crate) ground: Handle<Image>,
    #[texture(9, sample_type = "u_int", visibility(vertex))]
    pub(crate) ground_prev: Handle<Image>,
    /// The sky seen from the ground (`skylut.rs`): ambient light and the
    /// sea's reflection.
    #[texture(11, dimension = "3d")]
    #[sampler(12)]
    pub(crate) sky: Handle<Image>,
    /// The baked life tiles (`noisetex.rs`).
    #[texture(13)]
    #[sampler(14)]
    pub(crate) life: Handle<Image>,
    /// The rim's copy: blended, to fade out over the near field. The inner
    /// part is opaque, so it writes depth: its hills hide each other by
    /// distance, not draw order, and hidden pixels skip the shader.
    pub(crate) blend: bool,
}

impl Material for OverlayMaterial {
    fn vertex_shader() -> bevy::shader::ShaderRef {
        bevy::shader::ShaderRef::Handle(crate::effects::GLOBE_VERTEX_SHADER)
    }
    fn fragment_shader() -> bevy::shader::ShaderRef {
        bevy::shader::ShaderRef::Handle(crate::effects::GLOBE_SHADER)
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    // The rim fades out over the near field drawn under it (globe.wgsl).
    fn alpha_mode(&self) -> AlphaMode {
        if self.blend { AlphaMode::Blend } else { AlphaMode::Opaque }
    }
    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        let vertex = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            crate::globe::ATTRIBUTE_CELLS.at_shader_location(1),
            crate::globe::ATTRIBUTE_CELL_WEIGHTS.at_shader_location(2),
            crate::globe::ATTRIBUTE_LON_SHIFT.at_shader_location(3),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(4),
            crate::shore::ATTRIBUTE_COAST_NOISE.at_shader_location(6),
        ])?;
        descriptor.vertex.buffers = vec![vertex];
        descriptor.vertex.shader_defs.push("PATCH_OVERLAY".into());
        Ok(())
    }
}

/// The overlay's two parts: `true` for the blended rim.
#[derive(Component)]
pub(crate) struct OverlayMesh(bool);

/// The overlay being prepared on a worker thread (as `PatchBuild`).
#[derive(Default)]
pub(crate) struct OverlayBuild {
    /// The simulation mesh and triangles per vertex, when the near field
    /// (which shares its own) isn't running.
    #[allow(clippy::type_complexity)]
    topology: Option<(Arc<sim::mesh::Mesh>, Arc<Vec<Vec<u32>>>)>,
    shown: Option<(Placement, u64)>,
    #[allow(clippy::type_complexity)]
    pending: Option<((Placement, u64), Arc<Mutex<Option<(Option<[Mesh; 2]>, Image, Image)>>>)>,
    /// When the relief on screen arrived, and how long it morphs in.
    arrived: Option<(Instant, f32)>,
    /// The frame the pending build is made from.
    building: Option<Arc<PatchFrame>>,
}

/// The patch frame the overlay on screen was built from. The holes the
/// globe and near field leave for the patch, and the near field's sink
/// under it, follow this rather than the latest publish (`SHOWN`): the
/// overlay is built on a worker thread and arrives later, and until then
/// the square would be empty (black), or, when the patch moved, cut where
/// the overlay isn't yet.
static ON_SCREEN: Mutex<Option<Arc<PatchFrame>>> = Mutex::new(None);

/// The frame the patch on screen shows: the overlay's, or the latest
/// publish for the old look (its own material).
pub(crate) fn on_screen() -> Option<Arc<PatchFrame>> {
    let slot = if old_look() { &SHOWN } else { &ON_SCREEN };
    slot.lock().ok().and_then(|s| s.clone())
}

/// Seconds a new relief takes to replace the one before: about the time
/// between publishes, so the landscape grows smoothly while it spins up.
const MORPH_SPIN_UP_S: f32 = 0.4;
const MORPH_AFTER_S: f32 = 1.5;

/// How far the patch's relief has morphed from the one before, 0 … 1
/// (eased), for the overlay's material (`update_hole`).
static MORPH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

/// Bring a newly published patch on screen as part of the near field.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_overlay(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<OverlayMaterial>>,
    globe_materials: Res<Assets<crate::effects::GlobeMaterial>>,
    mut images: ResMut<Assets<Image>>,
    globe: Res<crate::globe::Globe>,
    near: Res<crate::nearfield::NearField>,
    shown: Query<(Entity, &OverlayMesh, &Mesh3d, &MeshMaterial3d<OverlayMaterial>)>,
    mut state: Local<OverlayBuild>,
) {
    let frame = if old_look() { None } else { SHOWN.lock().ok().and_then(|s| s.clone()) };
    let Some(f) = frame else {
        for (e, ..) in &shown {
            commands.entity(e).despawn();
        }
        state.shown = None;
        state.pending = None;
        if let Ok(mut s) = ON_SCREEN.lock() {
            *s = None;
        }
        return;
    };
    let done = state.pending.as_ref().and_then(|(_, slot)| slot.lock().ok().and_then(|mut m| m.take()));
    if let Some((mesh, relief, ground)) = done
        && let Some((key, _)) = state.pending.take()
    {
        state.shown = Some(key);
        let built = state.building.take();
        if !shown.is_empty() {
            // Both parts share one relief and one ground image; those
            // shown so far become the ones to morph from.
            let relief = images.add(relief);
            let ground = images.add(ground);
            for (_, part, handle, material) in &shown {
                if let Some(parts) = &mesh {
                    let _ = meshes.insert(&handle.0, parts[part.0 as usize].clone());
                }
                if let Some(mut m) = materials.get_mut(&material.0) {
                    m.relief_prev = std::mem::replace(&mut m.relief, relief.clone());
                    m.ground_prev = std::mem::replace(&mut m.ground, ground.clone());
                }
            }
            state.arrived = Some((Instant::now(), if f.spinning_up { MORPH_SPIN_UP_S } else { MORPH_AFTER_S }));
            if let Ok(mut s) = ON_SCREEN.lock() {
                *s = built;
            }
        } else if let Some(parts) = mesh
            && let Some((_, g)) = globe_materials.iter().next()
        {
            let relief = images.add(relief);
            let ground = images.add(ground);
            for (rim, part) in parts.into_iter().enumerate() {
                let rim = rim == 1;
                let material = materials.add(OverlayMaterial { data: g.data.clone(), cells: globe.cells.clone(), relief: relief.clone(), relief_prev: relief.clone(), ground: ground.clone(), ground_prev: ground.clone(), noise: crate::noisetex::NOISE_TEXTURE, noise4: crate::noisetex::NOISE4_TEXTURE, waves: crate::noisetex::WAVE_TEXTURE, sky: crate::skylut::SKY_TABLE, life: crate::noisetex::LIFE_TEXTURE, blend: rim });
                // Raised on the GPU, so its bounds don't hold it.
                commands.spawn((
                    OverlayMesh(rim),
                    Mesh3d(meshes.add(part)),
                    MeshMaterial3d(material),
                    Transform::default(),
                    bevy::camera::visibility::NoFrustumCulling,
                ));
            }
            if let Ok(mut s) = ON_SCREEN.lock() {
                *s = built;
            }
        } else {
            // Not ready to show it yet: build it again.
            state.shown = None;
        }
    }
    let t = state.arrived.map_or(1.0, |(at, dur)| (at.elapsed().as_secs_f32() / dur).min(1.0));
    MORPH.store((t * t * (3.0 - 2.0 * t)).to_bits(), std::sync::atomic::Ordering::Relaxed);
    if let Some((_, slot)) = &state.pending
        && Arc::strong_count(slot) == 1
        && slot.lock().map(|m| m.is_none()).unwrap_or(true)
    {
        state.pending = None;
    }
    if state.pending.is_some() {
        return;
    }
    let key = (placement(&f), f.version);
    if state.shown == Some(key) {
        return;
    }
    let (topology, tris_of) = match near.shared() {
        Some(t) => t,
        None => {
            if state.topology.as_ref().is_none_or(|t| t.0.len() != globe.topology.len()) {
                let t = globe.topology.clone();
                let tris = crate::nearfield::tris_of(&t);
                state.topology = Some((Arc::new(t), Arc::new(tris)));
            }
            state.topology.clone().expect("just set")
        }
    };
    let with_mesh = state.shown.is_none_or(|(p, _)| p != key.0) || shown.is_empty();
    let slot = Arc::new(Mutex::new(None));
    let out = slot.clone();
    let radius_m = globe.radius_m as f64;
    state.building = Some(f.clone());
    std::thread::spawn(move || {
        let mesh = with_mesh.then(|| overlay_mesh(&f, radius_m, &topology, &tris_of));
        let relief = relief_map(&f, radius_m);
        let ground = ground_map(&f);
        if let Ok(mut m) = out.lock() {
            *m = Some((mesh, relief, ground));
        }
    });
    state.pending = Some((key, slot));
}

/// Direction (simulation axes) of node `i` of an `m`² grid over the patch.
fn node_dir(f: &PatchFrame, m: usize, i: usize, radius_m: f64) -> [f64; 3] {
    let half = 0.5 * f.n as f64 * f.dx;
    let per = (f.n - 1) as f64 / (m - 1) as f64;
    let (x, y) = ((i % m) as f64 * per * f.dx - half, (i / m) as f64 * per * f.dx - half);
    sim::mesh::normalize([0, 1, 2].map(|c| f.center[c] + (x * f.east[c] + y * f.north[c]) / radius_m))
}

/// Share of the patch's half width inside which the overlay is opaque; the
/// rim's fade starts here (globe.wgsl, 0.87).
const OVERLAY_INNER: f32 = 0.87;

/// The overlay's grid: the patch's mesh nodes on the unit sphere, each with
/// its simulation cells and weights (as the near field's vertices), so the
/// globe's vertex shader blends the cells there and adds the patch's relief.
/// Two meshes: the quads wholly inside `OVERLAY_INNER` (opaque), and the
/// rest (the blended rim), each with only the vertices it uses.
fn overlay_mesh(f: &PatchFrame, radius_m: f64, topology: &sim::mesh::Mesh, tris_of: &[Vec<u32>]) -> [Mesh; 2] {
    use rayon::prelude::*;
    let m = f.surface.mesh_n;
    // The coast noise at the nodes' spacing (`shore`).
    let node = (f.n - 1) as f64 * f.dx / (m - 1) as f64 / radius_m;
    #[allow(clippy::type_complexity)]
    let nodes: Vec<([f32; 3], [u32; 3], [f32; 3], f32)> = (0..m * m)
        .into_par_iter()
        .map(|i| {
            let d = node_dir(f, m, i, radius_m);
            let (tri, w) = crate::nearfield::locate(topology, tris_of, d);
            let up = crate::to_bevy(d);
            (up.to_array(), tri, w, crate::shore::vertex_noise(up.normalize(), node))
        })
        .collect();
    let uv = |i: usize| [(i % m) as f32 / (m - 1) as f32, (i / m) as f32 / (m - 1) as f32];
    let edge = |i: usize| {
        let [u, v] = uv(i);
        (u - 0.5).abs().max((v - 0.5).abs()) * 2.0
    };
    // The opaque part runs one row of quads into the rim, under the rim's
    // first row: meeting edge to edge, the pixels on the shared edge went
    // to the blended draw and showed as a dotted line.
    let overlap = OVERLAY_INNER + 2.0 / (m - 1) as f32;
    let mut parts: [Vec<u32>; 2] = [Vec::new(), Vec::new()];
    for y in 0..m - 1 {
        for x in 0..m - 1 {
            let i = y * m + x;
            let q = [i, i + 1, i + m + 1, i + m];
            let far = q.iter().map(|&k| edge(k)).fold(0.0f32, f32::max);
            let q = q.map(|k| k as u32);
            let tris = [q[0], q[1], q[2], q[0], q[2], q[3]];
            if far <= overlap {
                parts[0].extend_from_slice(&tris);
            }
            if far > OVERLAY_INNER {
                parts[1].extend_from_slice(&tris);
            }
        }
    }
    parts.map(|indices| {
        // Only the vertices this part uses, renumbered.
        let mut map = vec![u32::MAX; m * m];
        let mut used: Vec<usize> = Vec::new();
        let indices: Vec<u32> = indices
            .iter()
            .map(|&k| {
                let k = k as usize;
                if map[k] == u32::MAX {
                    map[k] = used.len() as u32;
                    used.push(k);
                }
                map[k]
            })
            .collect();
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, used.iter().map(|&k| nodes[k].0).collect::<Vec<_>>());
        mesh.insert_attribute(crate::globe::ATTRIBUTE_CELLS, used.iter().map(|&k| nodes[k].1).collect::<Vec<_>>());
        mesh.insert_attribute(crate::globe::ATTRIBUTE_CELL_WEIGHTS, used.iter().map(|&k| nodes[k].2).collect::<Vec<_>>());
        mesh.insert_attribute(crate::globe::ATTRIBUTE_LON_SHIFT, vec![0.0f32; used.len()]);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, used.iter().map(|&k| uv(k)).collect::<Vec<_>>());
        mesh.insert_attribute(crate::shore::ATTRIBUTE_COAST_NOISE, used.iter().map(|&k| nodes[k].3).collect::<Vec<_>>());
        mesh.insert_indices(Indices::U32(indices));
        mesh
    })
}

/// Per mesh node, for globe_vertex.wesl (`shore`): x the near field's
/// detail at the cut (m), y what the patch has changed since its seed (m,
/// its amplified heights less the seed's), zw the gradient of their sum (m
/// per radian along the patch's east and north).
fn relief_map(f: &PatchFrame, radius_m: f64) -> Image {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let m = f.surface.mesh_n;
    let n = f.n;
    let per = (n - 1) as f64 / (m - 1) as f64;
    // A per-cell field, bilinear at a node.
    let bil = |b: &[f64], i: usize| -> f64 {
        if b.len() != n * n {
            return 0.0;
        }
        let (fx, fy) = ((i % m) as f64 * per, (i / m) as f64 * per);
        let (x0, y0) = ((fx.floor() as usize).min(n - 1), (fy.floor() as usize).min(n - 1));
        let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
        let (u, v) = (fx - x0 as f64, fy - y0 as f64);
        let a = b[y0 * n + x0] * (1.0 - u) + b[y0 * n + x1] * u;
        let c = b[y1 * n + x0] * (1.0 - u) + b[y1 * n + x1] * u;
        a * (1.0 - v) + c * v
    };
    let detail: Vec<f64> = (0..m * m).map(|i| bil(&f.detail, i)).collect();
    let delta: Vec<f64> = (0..m * m).map(|i| f.surface.mesh_h[i] as f64 - bil(&f.seed, i)).collect();
    let r: Vec<f64> = detail.iter().zip(&delta).map(|(a, b)| a + b).collect();
    let spacing = per * f.dx;
    let data: Vec<[f32; 4]> = (0..m * m)
        .map(|i| {
            let (x, y) = (i % m, i / m);
            let at = |a: usize, b: usize| r[b * m + a];
            let (xa, xb) = (x.saturating_sub(1), (x + 1).min(m - 1));
            let (ya, yb) = (y.saturating_sub(1), (y + 1).min(m - 1));
            // m per m, then per radian of arc.
            let gx = (at(xb, y) - at(xa, y)) / ((xb - xa).max(1) as f64 * spacing) * radius_m;
            let gy = (at(x, yb) - at(x, ya)) / ((yb - ya).max(1) as f64 * spacing) * radius_m;
            [detail[i] as f32, delta[i] as f32, gx as f32, gy as f32]
        })
        .collect();
    let levels = mips(m, data);
    let count = levels.len() as u32;
    let bytes: Vec<u8> = levels.iter().flat_map(|(_, l)| l.iter().flatten().flat_map(|v| v.to_le_bytes())).collect();
    let mut image = Image::new(
        Extent3d { width: m as u32, height: m as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba32Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = count;
    image
}

/// Smoothed copies of an `m`² grid of values, each half the size (m >>
/// level, as wgpu sizes mips), by a tent filter one coarse node wide; level
/// 0 is the grid itself.
fn mips<const K: usize>(m: usize, data: Vec<[f32; K]>) -> Vec<(usize, Vec<[f32; K]>)> {
    let mut levels = vec![(m, data)];
    while levels.last().is_some_and(|l| l.0 > 2) {
        let (mp, parent) = levels.last().expect("a level");
        let (mp, mc) = (*mp, mp / 2);
        let ratio = (mp - 1) as f64 / (mc - 1).max(1) as f64;
        let child: Vec<[f32; K]> = (0..mc * mc)
            .map(|j| {
                let (cx, cy) = ((j % mc) as f64 * ratio, (j / mc) as f64 * ratio);
                let (mut sum, mut wsum) = ([0.0f64; K], 0.0);
                let r = ratio.ceil() as i64;
                for ky in (cy.round() as i64 - r)..=(cy.round() as i64 + r) {
                    for kx in (cx.round() as i64 - r)..=(cx.round() as i64 + r) {
                        if kx < 0 || ky < 0 || kx >= mp as i64 || ky >= mp as i64 {
                            continue;
                        }
                        let w = (1.0 - (kx as f64 - cx).abs() / ratio).max(0.0) * (1.0 - (ky as f64 - cy).abs() / ratio).max(0.0);
                        if w > 0.0 {
                            let p = parent[ky as usize * mp + kx as usize];
                            for c in 0..K {
                                sum[c] += w * p[c] as f64;
                            }
                            wsum += w;
                        }
                    }
                }
                sum.map(|s| (s / wsum.max(1e-12)) as f32)
            })
            .collect();
        levels.push((mc, child));
    }
    levels
}

/// The ground per mesh node (`patchtex::Surface::ground`) as an Rgba32Uint
/// texture, with mips of the unpacked values averaged and packed again.
fn ground_map(f: &PatchFrame) -> Image {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let m = f.surface.mesh_n;
    let unpack = |w: u32| [0, 8, 16, 24].map(|s| ((w >> s) & 0xff) as f32 / 255.0);
    let pack = |v: &[f32]| v.iter().enumerate().fold(0u32, |acc, (i, x)| acc | (((x.clamp(0.0, 1.0) * 255.0 + 0.5) as u32) << (8 * i)));
    let data: Vec<[f32; 16]> = f
        .surface
        .ground
        .iter()
        .map(|g| {
            let mut v = [0.0f32; 16];
            for (k, w) in g.iter().enumerate() {
                v[4 * k..4 * k + 4].copy_from_slice(&unpack(*w));
            }
            v
        })
        .collect();
    let levels = mips(m, data);
    let count = levels.len() as u32;
    let bytes: Vec<u8> = levels
        .iter()
        .flat_map(|(_, l)| l.iter().flat_map(|v| (0..4).flat_map(move |k| pack(&v[4 * k..4 * k + 4]).to_le_bytes())))
        .collect();
    let mut image = Image::new(
        Extent3d { width: m as u32, height: m as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba32Uint,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = count;
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The near field's surface (`shore`) at patch cell `i` from the world's
    /// live cells, with sub-cell detail `detail` and the patch's change
    /// `delta`: what globe_vertex.wesl draws there (near field: delta 0;
    /// overlay: the patch's change since its seed). Returns (surface m,
    /// coast height m).
    #[allow(clippy::too_many_arguments)]
    fn live_surface(w: &sim::World, tris_of: &[Vec<u32>], center: [f64; 3], n: usize, dx: f64, i: usize, detail: f64, delta: f64) -> (f64, f64) {
        let sea = w.params.sea_level_m as f32;
        let above: Vec<f32> = w.elevation.iter().map(|&e| e as f32 - sea).collect();
        let amps = crate::shore::cell_noise_amp(&w.mesh, &above);
        let radius = w.params.radius_m;
        let (east, north) = sim::mesh::tangent_frame(center);
        let half = 0.5 * n as f64 * dx;
        let (x, y) = ((i % n) as f64 * dx - half, (i / n) as f64 * dx - half);
        let d = sim::mesh::normalize([0, 1, 2].map(|k| center[k] + (x * east[k] + y * north[k]) / radius));
        let (tri, wts) = crate::nearfield::locate(&w.mesh, tris_of, d);
        let coast = crate::shore::vertex_noise(crate::to_bevy(d).normalize(), 0.5 * dx / radius) as f64;
        crate::shore::surface(tri.map(|c| above[c as usize] as f64), tri.map(|c| amps[c as usize]), wts, coast, detail, delta)
    }

    /// The patch's coast follows the live sea level and heights (DESIGN 28,
    /// rough coasts): cut at a shore, it starts with the near field's sea;
    /// after the world moves on (isostasy, plates, sea level), the overlay
    /// (live cells plus the patch's change since its seed) and the near
    /// field draw one coast, and the patch's sea lies at the live sea level.
    #[test]
    fn patch_sea_follows_the_live_sea_level() {
        let mut w = sim::World::new(4, 3, sim::Params::default());
        for _ in 0..10 {
            w.step(1e5);
        }
        let sea = w.params.sea_level_m;
        let c = (0..w.mesh.len())
            .find(|&i| w.elevation[i] > sea && w.mesh.neighbors(i).iter().any(|&j| w.elevation[j as usize] < sea))
            .expect("a shore");
        let at = w.mesh.pos[c];
        let focus = Focus { at, elevation: w.elevation.iter().map(|&e| e as f32).collect(), sea_level: sea as f32, colors: Vec::new() };
        let (n, dx) = (48, 4000.0);
        let mut patch = Patch::from_world(&w, at, n, dx, w.seed, PatchParams::default());
        let (ground, detail) = add_near_detail(&w, &focus, &mut patch);
        patch.reset_sea();
        let h0 = patch.h.clone();
        let tris_of = crate::nearfield::tris_of(&w.mesh);
        // At the cut, the patch is the near field's surface, so its sea is
        // the near field's.
        let mut sea_cells = 0;
        for i in 0..n * n {
            let (f, s) = live_surface(&w, &tris_of, at, n, dx, i, detail[i], 0.0);
            assert!((f - h0[i]).abs() < 0.5, "cell {i}: seed {} vs near field {f}", h0[i]);
            if s < crate::shore::EASE_M {
                assert_eq!(h0[i] > 0.0, crate::shore::is_land(f, s), "cell {i}");
            }
            sea_cells += usize::from(h0[i] <= 0.0);
        }
        assert!(sea_cells > 0 && sea_cells < n * n, "the cut should hold land and sea ({sea_cells} sea)");

        // The world moves on, and the patch carves alongside.
        let shown_before: Vec<(f64, f64)> = (0..n * n).map(|i| live_surface(&w, &tris_of, at, n, dx, i, detail[i], 0.0)).collect();
        for _ in 0..30 {
            w.step(1e5);
            for _ in 0..5 {
                patch.step(2000.0);
            }
        }
        let (mut moved, mut flipped) = (0.0f64, 0);
        for i in 0..n * n {
            let delta = patch.h[i] - h0[i];
            let (fo, so) = live_surface(&w, &tris_of, at, n, dx, i, detail[i], delta);
            let (fnear, snear) = live_surface(&w, &tris_of, at, n, dx, i, detail[i], 0.0);
            // One coast height for both: the overlay changes only the height.
            assert_eq!(so.to_bits(), snear.to_bits());
            // Where the patch hasn't changed the ground, one coast.
            if delta.abs() < 1e-9 {
                assert_eq!(crate::shore::is_land(fo, so), crate::shore::is_land(fnear, snear), "cell {i}");
            }
            // The patch's sea lies at the live sea level.
            if !crate::shore::is_land(fo, so) {
                assert_eq!(crate::shore::draw(fo, so), 0.0, "cell {i}");
            }
            moved = moved.max((fnear - shown_before[i].0).abs());
            flipped += usize::from(crate::shore::is_land(fnear, snear) != crate::shore::is_land(shown_before[i].0, shown_before[i].1));
        }
        assert!(moved > 1.0, "the world should have moved the ground (most {moved:.2} m)");
        eprintln!("ground moved by up to {moved:.0} m; {flipped} of {} cells changed between land and sea", n * n);

        // The overlay's relief carries the seed's detail and the patch's
        // change since its seed, so the shader can rebuild both.
        let (h0, detail) = (Arc::new(h0), Arc::new(detail));
        let frame = publish(&patch, &h0, at, edge_mean(&patch), &ground, detail.clone(), 0.5, 1);
        let image = relief_map(&frame, w.params.radius_m);
        let m = frame.surface.mesh_n;
        assert_eq!(m, 2 * n - 1);
        let data = image.data.as_ref().expect("relief data");
        let texel = |k: usize| -> [f32; 4] { [0, 1, 2, 3].map(|c| f32::from_le_bytes(data[16 * k + 4 * c..16 * k + 4 * c + 4].try_into().expect("4 bytes"))) };
        for i in (0..n * n).step_by(37) {
            let k = (i / n) * 2 * m + (i % n) * 2;
            let t = texel(k);
            assert!((t[0] as f64 - detail[i]).abs() < 1e-3 * detail[i].abs().max(1.0), "detail at {i}: {} vs {}", t[0], detail[i]);
            let delta = frame.surface.mesh_h[k] as f64 - h0[i];
            assert!((t[1] as f64 - delta).abs() < 1e-2, "change at {i}: {} vs {delta}", t[1]);
        }
    }
}
