//! The globe mesh: a refined render mesh over the simulation mesh, fed by
//! simulation frames and blended between them so steps glide.

use std::time::Instant;

use bevy::prelude::*;
use sim::render::Layer;

use crate::camera::{DayNight, Orbit, shown_exaggeration};
use crate::effects::{AtmosphereShell, FlowField, NightGlow};
use crate::simthread::Link;
use crate::{Exaggeration, refine, to_bevy, ui};

#[derive(Resource)]
pub(crate) struct Globe {
    pub(crate) mesh: Handle<Mesh>,
    pub(crate) topology: sim::mesh::Mesh,
    pub(crate) radius_m: f32,
    /// Latest elevation and sea level, kept so the shape can be rebuilt when
    /// the zoom changes the relief exaggeration.
    pub(crate) elevation: Vec<f32>,
    pub(crate) sea_level: f32,
    /// Exaggeration the mesh was last built with.
    pub(crate) shown_exaggeration: f32,
    /// The finer render mesh over `topology`.
    pub(crate) refined: refine::Refined,
    /// Same shape, a hair above, carrying the volcanic glow.
    pub(crate) glow_mesh: Handle<Mesh>,
    /// The two latest simulation frames per cell, blended for display so
    /// steps glide instead of jumping: linear colour + height code, glow,
    /// elevation and sea level.
    pub(crate) smooth: Smooth,
}

#[derive(Default)]
pub(crate) struct Smooth {
    pub(crate) prev_col: Vec<[f32; 4]>,
    pub(crate) next_col: Vec<[f32; 4]>,
    pub(crate) prev_glow: Vec<f32>,
    pub(crate) next_glow: Vec<f32>,
    pub(crate) prev_elev: Vec<f32>,
    pub(crate) next_elev: Vec<f32>,
    pub(crate) prev_sea: f32,
    pub(crate) next_sea: f32,
    pub(crate) arrived: Option<Instant>,
    /// Typical time between frames, s (smoothed).
    pub(crate) period: f32,
    /// Blend shown last (0 = previous frame, 1 = latest).
    pub(crate) shown_t: f32,
    /// Volcanic glow after its envelope: lava brightens over ~half a second
    /// and smoulders out over a few, instead of blinking with each frame.
    pub(crate) glow_env: Vec<f32>,
}

/// Glow envelope time constants, seconds.
pub(crate) const GLOW_ATTACK_S: f32 = 0.5;

pub(crate) const GLOW_RELEASE_S: f32 = 3.0;

impl Smooth {
    fn push(&mut self, col: Vec<[f32; 4]>, glow: Vec<f32>, elev: Vec<f32>, sea: f32) {
        let now = Instant::now();
        let mut gap = 0.1;
        if let Some(t) = self.arrived {
            gap = (now - t).as_secs_f32().clamp(0.02, 1.0);
            self.period = if self.period > 0.0 { self.period + 0.3 * (gap - self.period) } else { gap };
        }
        if self.glow_env.len() != glow.len() {
            self.glow_env = glow.clone();
        } else {
            let (up, down) = (1.0 - (-gap / GLOW_ATTACK_S).exp(), 1.0 - (-gap / GLOW_RELEASE_S).exp());
            for (e, &g) in self.glow_env.iter_mut().zip(&glow) {
                *e += (g - *e) * if g > *e { up } else { down };
            }
        }
        let glow = self.glow_env.clone();
        // Start the next blend from what is on screen now.
        let t = self.blend_t();
        if !self.next_col.is_empty() && self.next_col.len() == col.len() {
            self.prev_col = lerp_vec(&self.prev_col, &self.next_col, t);
            self.prev_glow = lerp_vec(&self.prev_glow, &self.next_glow, t);
            self.prev_elev = lerp_vec(&self.prev_elev, &self.next_elev, t);
            self.prev_sea += (self.next_sea - self.prev_sea) * t;
        } else {
            (self.prev_col, self.prev_glow, self.prev_elev, self.prev_sea) = (col.clone(), glow.clone(), elev.clone(), sea);
        }
        (self.next_col, self.next_glow, self.next_elev, self.next_sea) = (col, glow, elev, sea);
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

pub(crate) trait Lerp: Copy {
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
    a.iter().zip(b).map(|(&x, &y)| T::lerp(x, y, t)).collect()
}

/// Render vertices to aim for: enough to round the silhouette and blend
/// colours smoothly without slowing frame updates.
pub(crate) const RENDER_VERTEX_BUDGET: usize = 400_000;

/// sRGB component (0–1) to linear, which is what vertex colours expect.
pub(crate) fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Rebuild the globe's shape when new elevation arrives or the zoom changes
/// the shown relief by more than a few percent.
pub(crate) fn reshape_globe(
    mut globe: ResMut<Globe>,
    exaggeration: Res<Exaggeration>,
    orbit: Res<Orbit>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    if globe.smooth.next_col.is_empty() {
        return;
    }
    let x = shown_exaggeration(exaggeration.0, &orbit);
    let last = globe.shown_exaggeration;
    let t = globe.smooth.blend_t();
    let zoomed = last <= 0.0 || (x / last - 1.0).abs() >= 0.03;
    // Rebuild when the blend has moved enough to see, or the relief scale
    // changed; always land exactly on the latest frame.
    let moved = (t - globe.smooth.shown_t).abs() >= 0.12 || (t >= 1.0 && globe.smooth.shown_t < 1.0);
    if !zoomed && !moved {
        return;
    }
    globe.shown_exaggeration = x;
    globe.smooth.shown_t = t;
    let sm = &globe.smooth;
    let col = lerp_vec(&sm.prev_col, &sm.next_col, t);
    let glow = lerp_vec(&sm.prev_glow, &sm.next_glow, t);
    let elev = lerp_vec(&sm.prev_elev, &sm.next_elev, t);
    let sea = sm.prev_sea + (sm.next_sea - sm.prev_sea) * t;

    let k = x / globe.radius_m;
    // The sea surface is the sphere; land stands above it.
    let height = globe.refined.blend(|i| [(elev[i] - sea).max(0.0)]);
    let positions: Vec<Vec3> =
        globe.refined.dir.iter().zip(&height).map(|(&p, h)| to_bevy(p) * (1.0 + k * h[0])).collect();
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for tri in &globe.refined.tris {
        let [a, b, c] = tri.map(|i| i as usize);
        let n = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        for i in [a, b, c] {
            normals[i] += n;
        }
    }
    let normals: Vec<[f32; 3]> = normals.iter().map(|n| n.normalize_or_zero().to_array()).collect();
    let colors = globe.refined.blend(|i| col[i]);
    let glow_colors = globe.refined.blend(|i| [glow[i], 0.0, 0.0, 1.0]);
    if let Some(mut mesh) = meshes.get_mut(&globe.mesh) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions.iter().map(|v| v.to_array()).collect::<Vec<_>>());
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals.clone());
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    }
    if let Some(mut mesh) = meshes.get_mut(&globe.glow_mesh) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions.iter().map(|v| (*v * 1.0004).to_array()).collect::<Vec<_>>());
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, glow_colors);
    }
    globe.elevation = elev;
    globe.sea_level = sea;
}

/// Height code for the globe shader: 0.5 at the coast, 1 at 6 km up, 0 at
/// 6 km down.
pub(crate) fn height_code(h: f32, sea: f32) -> f32 {
    0.5 + 0.5 * ((h - sea) / 6000.0).clamp(-1.0, 1.0)
}

pub(crate) fn apply_frame(
    link: Res<Link>,
    mut globe: ResMut<Globe>,
    mut flow: ResMut<FlowField>,
    mut shell: ResMut<AtmosphereShell>,
    mut glow: ResMut<NightGlow>,
    mut day: ResMut<DayNight>,
    mut latest: ResMut<ui::Latest>,
    ui_state: Res<ui::UiState>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(mut frame) = link.frame.lock().expect("frame lock").take() else { return };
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
    // Blend in linear light so the in-between shades are right; alpha
    // carries the height code for the terrain shader.
    let elev = std::mem::take(&mut frame.elevation);
    let sea = frame.sea_level;
    let mut linear: Vec<[f32; 4]> = frame
        .colors
        .iter()
        .zip(&elev)
        .map(|(c, &h)| [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), height_code(h, sea)])
        .collect();
    if frame.layer == Layer::Terrain {
        // The terrain shader paints the sea itself; give coastal sea cells
        // their land neighbours' colour so land colours run cleanly up to
        // the (fractal) coast instead of blending with water. Ice stays.
        let topo = &globe.topology;
        let source = linear.clone();
        for i in 0..topo.len() {
            let c = source[i];
            let bright = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] > 0.45;
            if elev[i] > sea || bright {
                continue;
            }
            let (mut sum, mut k) = ([0.0f32; 3], 0.0);
            for &j in topo.neighbors(i) {
                let j = j as usize;
                if elev[j] > sea {
                    for d in 0..3 {
                        sum[d] += source[j][d];
                    }
                    k += 1.0;
                }
            }
            if k > 0.0 {
                linear[i] = [sum[0] / k, sum[1] / k, sum[2] / k, c[3]];
            }
        }
    }
    frame.colors = Vec::new();
    let g = std::mem::take(&mut frame.glow);
    if globe.elevation.is_empty() {
        globe.elevation = elev.clone();
        globe.sea_level = sea;
    }
    globe.smooth.push(linear, g, elev, sea);
    if let Some(px) = frame.tree.take() {
        ui::update_tree_image(&ui_state, &mut images, px);
    }
    ui::update_fan_image(&ui_state, &mut images, std::mem::take(&mut frame.fan));
    latest.0 = Some(frame);
}
