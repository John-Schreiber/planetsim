//! The globe mesh on the render thread: takes prepared frames and smoothed
//! vertex arrays without ever blocking, and moves them into the meshes. The
//! per-vertex work happens in `prep` and `smooth`.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use bevy::prelude::*;

use crate::camera::{DayNight, Orbit, shown_exaggeration};
use crate::effects::{AtmosphereShell, FlowField};
use crate::prep::PrepLink;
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
/// colours smoothly; the terrain shader adds the fine detail. Each smoothing
/// step re-uploads the mesh, so this is also the per-upload size.
pub(crate) const RENDER_VERTEX_BUDGET: usize = 170_000;

/// Move the smoother's latest vertex arrays into the meshes. All the
/// per-vertex work happens on the smoother thread; this only hands over.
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
    let Ok(mut slot) = prep.0.shown.try_lock() else { return };
    let Some(up) = slot.take() else { return };
    drop(slot);
    // Made for another mesh (a level change in flight): skip it.
    if up.verts != globe.refined.dir.len() {
        return;
    }
    let started = Instant::now();
    globe.shown_exaggeration = up.k * globe.radius_m;
    let _ = meshes.insert(&globe.mesh, up.globe);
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
        let _ = meshes.insert(&globe.mesh, mesh);
        globe.topology = topology;
        globe.refined = refined;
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
    flow.wind = std::mem::take(&mut frame.wind);
    flow.current = std::mem::take(&mut frame.current);
    flow.land = std::mem::take(&mut frame.land);
    shell.pressure_bar = frame.pressure_bar as f32;
    if let Some(px) = frame.tree.take() {
        ui::update_tree_image(&ui_state, &mut images, px);
    }
    ui::update_fan_image(&ui_state, &mut images, std::mem::take(&mut frame.fan));
    globe.elevation = std::mem::take(&mut p.elevation);
    globe.sea_level = p.sea_level;
    latest.0 = Some(p.frame);
}
