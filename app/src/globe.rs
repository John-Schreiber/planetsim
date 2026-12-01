//! The globe mesh on the render thread: takes prepared frames from the prep
//! stage without ever blocking, and blends between the last two so steps
//! glide. All per-frame expansion work happens in `prep`; this only blends
//! and uploads.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use bevy::prelude::*;
use rayon::prelude::*;

use crate::camera::{DayNight, Orbit, shown_exaggeration};
use crate::effects::{AtmosphereShell, FlowField, NightGlow};
use crate::prep::{PrepLink, Prepared};
use crate::{Exaggeration, refine, ui};

#[derive(Resource)]
pub(crate) struct Globe {
    pub(crate) mesh: Handle<Mesh>,
    pub(crate) radius_m: f32,
    /// Latest cell elevation and sea level (camera ground, flow particles).
    pub(crate) elevation: Vec<f32>,
    pub(crate) sea_level: f32,
    /// Relief exaggeration currently shown.
    pub(crate) shown_exaggeration: f32,
    pub(crate) topology: sim::mesh::Mesh,
    /// The finer render mesh over `topology`.
    pub(crate) refined: Arc<refine::Refined>,
    /// Same shape, a hair above, carrying the volcanic glow.
    pub(crate) glow_mesh: Handle<Mesh>,
    pub(crate) smooth: Smooth,
}

/// Blending between the last two prepared frames.
#[derive(Default)]
pub(crate) struct Smooth {
    prev_h: Vec<f32>,
    next_h: Vec<f32>,
    prev_col: Vec<[f32; 4]>,
    next_col: Vec<[f32; 4]>,
    prev_glow: Vec<f32>,
    next_glow: Vec<f32>,
    /// Coast weights waiting to be uploaded (change only with new frames).
    pending_coast: Option<(Vec<[f32; 2]>, Vec<[f32; 2]>)>,
    /// Normals waiting to be uploaded, and the relief scale they were made for.
    pending_normals: Option<Vec<[f32; 3]>>,
    normals_k: f32,
    arrived: Option<Instant>,
    /// Typical time between frames, s (smoothed).
    period: f32,
    /// Blend shown last (0 = previous frame, 1 = latest), and when.
    shown_t: f32,
    shown_at: Option<Instant>,
}

/// Shortest interval between blend steps, seconds (each re-uploads the mesh).
const BLEND_INTERVAL_S: f32 = 0.04;

impl Smooth {
    fn push(&mut self, p: &mut Prepared) {
        let now = Instant::now();
        if let Some(t) = self.arrived {
            let gap = (now - t).as_secs_f32().clamp(0.02, 1.0);
            self.period = if self.period > 0.0 { self.period + 0.3 * (gap - self.period) } else { gap };
        }
        let (h, col, glow) = (std::mem::take(&mut p.h), std::mem::take(&mut p.col), std::mem::take(&mut p.glow));
        // Start the next blend from what is on screen now.
        let t = self.blend_t();
        if self.next_h.len() == h.len() {
            self.prev_h = lerp_vec(&self.prev_h, &self.next_h, t);
            self.prev_col = lerp_vec(&self.prev_col, &self.next_col, t);
            self.prev_glow = lerp_vec(&self.prev_glow, &self.next_glow, t);
        } else {
            (self.prev_h, self.prev_col, self.prev_glow) = (h.clone(), col.clone(), glow.clone());
        }
        (self.next_h, self.next_col, self.next_glow) = (h, col, glow);
        self.pending_normals = Some(std::mem::take(&mut p.normals));
        self.pending_coast = Some((std::mem::take(&mut p.coast_a), std::mem::take(&mut p.coast_b)));
        self.normals_k = p.normals_k;
        self.arrived = Some(now);
        self.shown_t = -1.0;
    }

    fn blend_t(&self) -> f32 {
        match self.arrived {
            Some(t) if self.period > 0.0 => (t.elapsed().as_secs_f32() / self.period).clamp(0.0, 1.0),
            _ => 1.0,
        }
    }
}

pub(crate) trait Lerp: Copy + Send + Sync {
    fn lerp(a: Self, b: Self, t: f32) -> Self;
}

impl Lerp for f32 {
    fn lerp(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }
}

impl Lerp for [f32; 4] {
    fn lerp(a: Self, b: Self, t: f32) -> Self {
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
    }
}

pub(crate) fn lerp_vec<T: Lerp>(a: &[T], b: &[T], t: f32) -> Vec<T> {
    a.par_iter().zip(b).map(|(&x, &y)| T::lerp(x, y, t)).collect()
}

/// The simulation mesh at `level` and its render refinement.
pub(crate) fn render_mesh_for(level: u32) -> (sim::mesh::Mesh, Arc<refine::Refined>) {
    let topology = sim::mesh::Mesh::icosphere(level);
    let refined = Arc::new(refine::refine(&topology, refine::factor_for(topology.len(), RENDER_VERTEX_BUDGET)));
    (topology, refined)
}

/// A sphere-shaped placeholder mesh over `refined`, filled in by frames.
pub(crate) fn blank_mesh(refined: &refine::Refined) -> Mesh {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};
    let positions = refined.positions(&vec![0.0; refined.dir.len()], 0.0);
    let normals = positions.clone();
    let colors = vec![[0.3f32, 0.3, 0.35, 1.0]; positions.len()];
    let indices: Vec<u32> = refined.tris.iter().flat_map(|t| t.iter().copied()).collect();
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    // Coast weights ride in the UV slots (the globe shader reads them).
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; refined.dir.len()]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, vec![[0.0f32; 2]; refined.dir.len()]);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Render vertices to aim for: enough to round the silhouette and blend
/// colours smoothly; the terrain shader adds the fine detail. Each blend
/// step re-uploads the mesh, so this is also the per-frame upload size.
pub(crate) const RENDER_VERTEX_BUDGET: usize = 170_000;

/// Show the blend between the last two frames. Positions, colours and glow
/// update at most every `BLEND_INTERVAL_S`; normals come prepared with each
/// frame and are recomputed here only when the relief scale has changed.
pub(crate) fn reshape_globe(
    mut globe: ResMut<Globe>,
    exaggeration: Res<Exaggeration>,
    orbit: Res<Orbit>,
    prep: Res<PrepLinkRes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut telemetry: ResMut<crate::telemetry::Telemetry>,
) {
    let x = shown_exaggeration(exaggeration.0, &orbit);
    prep.0.relief_k.store((x / globe.radius_m).to_bits(), Ordering::Relaxed);
    if globe.smooth.next_h.is_empty() {
        return;
    }
    let t = globe.smooth.blend_t();
    let zoomed = (x / globe.shown_exaggeration.max(1e-6) - 1.0).abs() >= 0.03;
    let recent = globe.smooth.shown_at.is_some_and(|at| at.elapsed().as_secs_f32() < BLEND_INTERVAL_S);
    let landing = t >= 1.0 && globe.smooth.shown_t < 1.0;
    let moved = (t - globe.smooth.shown_t).abs() > 1e-3 && (!recent || landing);
    if !zoomed && !moved && globe.smooth.pending_normals.is_none() {
        return;
    }
    let started = Instant::now();
    if zoomed {
        globe.shown_exaggeration = x;
    }
    let k = globe.shown_exaggeration / globe.radius_m;
    globe.smooth.shown_t = t;
    globe.smooth.shown_at = Some(Instant::now());
    let pending = globe.smooth.pending_normals.take();
    let coast = globe.smooth.pending_coast.take();
    let sm = &globe.smooth;
    let h = lerp_vec(&sm.prev_h, &sm.next_h, t);
    let positions = globe.refined.positions(&h, k);
    let colors = lerp_vec(&sm.prev_col, &sm.next_col, t);
    let glow: Vec<[f32; 4]> =
        sm.prev_glow.par_iter().zip(&sm.next_glow).map(|(&a, &b)| [a + (b - a) * t, 0.0, 0.0, 1.0]).collect();
    // Prepared normals fit if they were made at (about) this relief scale.
    let fits = (sm.normals_k / k.max(1e-12) - 1.0).abs() < 0.03;
    let normals = match pending {
        Some(n) if fits && !zoomed => Some(n),
        Some(_) => Some(globe.refined.normals(&positions)),
        None if zoomed => Some(globe.refined.normals(&positions)),
        None => None,
    };
    let glow_positions: Vec<[f32; 3]> = positions.par_iter().map(|v| v.map(|c| c * 1.0004)).collect();
    if let Some(mut mesh) = meshes.get_mut(&globe.mesh) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
        if let Some(n) = &normals {
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, n.clone());
        }
        if let Some((a, b)) = coast {
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, a);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, b);
        }
    }
    if let Some(mut mesh) = meshes.get_mut(&globe.glow_mesh) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, glow_positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, glow);
        if let Some(n) = normals {
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, n);
        }
    }
    telemetry.reshapes += 1;
    telemetry.reshape_ms += started.elapsed().as_secs_f32() * 1000.0;
}

/// The prep stage's mailbox, as a Bevy resource.
#[derive(Resource)]
pub(crate) struct PrepLinkRes(pub(crate) PrepLink);

/// Take the newest prepared frame, if one is ready, without ever blocking.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_frame(
    prep: Res<PrepLinkRes>,
    mut globe: ResMut<Globe>,
    mut flow: ResMut<FlowField>,
    mut shell: ResMut<AtmosphereShell>,
    mut glow: ResMut<NightGlow>,
    mut day: ResMut<DayNight>,
    mut latest: ResMut<ui::Latest>,
    ui_state: Res<ui::UiState>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let Ok(mut slot) = prep.0.prepared.try_lock() else { return };
    let Some(mut p) = slot.take() else { return };
    drop(slot);
    // A save or scenario at another mesh level: swap in its render mesh.
    if let Some((topology, refined)) = p.new_mesh.take() {
        let mesh = blank_mesh(&refined);
        if let Some(mut m) = meshes.get_mut(&globe.mesh) {
            *m = mesh.clone();
        }
        if let Some(mut m) = meshes.get_mut(&globe.glow_mesh) {
            *m = mesh;
        }
        globe.topology = topology;
        globe.refined = refined;
        globe.smooth = Smooth::default();
        globe.shown_exaggeration = 0.0;
    }
    let frame = &mut p.frame;
    for &(k, v) in &frame.knobs {
        match k {
            "planet.obliquity" => day.obliquity_deg = v as f32,
            "planet.rotation" => day.spin = if v < 0.0 { -1.0 } else { 1.0 },
            _ => {}
        }
    }
    shell.day_night = day.on;
    glow.day_night = day.on;
    flow.wind = std::mem::take(&mut frame.wind);
    flow.current = std::mem::take(&mut frame.current);
    flow.land = std::mem::take(&mut frame.land);
    shell.pressure_bar = frame.pressure_bar as f32;
    if let Some(px) = frame.tree.take() {
        ui::update_tree_image(&ui_state, &mut images, px);
    }
    ui::update_fan_image(&ui_state, &mut images, std::mem::take(&mut frame.fan));
    globe.smooth.push(&mut p);
    globe.elevation = std::mem::take(&mut p.elevation);
    globe.sea_level = p.sea_level;
    latest.0 = Some(p.frame);
}
