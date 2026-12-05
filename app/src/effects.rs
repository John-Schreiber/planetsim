//! Visual effects: the atmosphere shell, volcanic night glow, and wind /
//! ocean-current flow particles.

use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::{Globe, Sun, to_bevy};

// ---------------------------------------------------------------- shaders

/// Shaders that share `noise.wgsl`. Plain WGSL assets get no `#import`
/// processing in Bevy 0.20, so the noise source is prepended here and the
/// result registered under a fixed handle. (Built in: edit, then rebuild.)
pub const GLOBE_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("5b0c4f4e-6c3e-4a8e-9a57-2f1e0d6c9b11");
/// The globe's vertex shader (WESL, so it can import Bevy's mesh and view
/// functions).
pub const GLOBE_VERTEX_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("2e7d4b61-93a0-4c55-8f1d-6b0a9e3c7f42");
/// The atmosphere shader needs no noise; it is built in the same way so the
/// binary has no files to find at run time.
pub const ATMOSPHERE_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("c3e91f27-4b5d-4a08-8f6e-1d2b7a9c5e33");
/// The focus patch's fragment shader (WESL, for Bevy's vertex output).
pub const PATCH_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("8f3a2c61-5d4e-4b7a-9e21-0c6d3f8a1b57");
const NOISE_WGSL: &str = include_str!("../assets/shaders/noise.wgsl");
/// The air's scattering, shared by the sky and the ground's haze.
const AIR_WGSL: &str = include_str!("../assets/shaders/air.wgsl");
/// The shared lighting model (docs/globe-surface-texture.md §4).
const BRDF_WGSL: &str = include_str!("../assets/shaders/brdf.wgsl");

/// globe.wgsl with the shared sources it uses prepended, as registered.
fn globe_wgsl() -> String {
    // The sky table's layout (skylut.rs) goes in as constants.
    format!("{NOISE_WGSL}
{BRDF_WGSL}
{AIR_WGSL}
{}
{}", crate::skylut::wgsl_consts(), include_str!("../assets/shaders/globe.wgsl"))
}

/// atmosphere.wgsl with the air prepended, as registered.
fn atmosphere_wgsl() -> String {
    format!("{AIR_WGSL}
{}", include_str!("../assets/shaders/atmosphere.wgsl"))
}

pub fn register_shaders(mut shaders: ResMut<Assets<bevy::shader::Shader>>) {
    let _ = shaders.insert(&GLOBE_SHADER, bevy::shader::Shader::from_wgsl(globe_wgsl(), "shaders/globe.wgsl"));
    let _ = shaders.insert(
        &GLOBE_VERTEX_SHADER,
        bevy::shader::Shader::from_wesl(include_str!("../assets/shaders/globe_vertex.wesl"), "shaders/globe_vertex.wesl"),
    );
    let _ = shaders.insert(&PATCH_SHADER, bevy::shader::Shader::from_wesl(include_str!("../assets/shaders/patch.wesl"), "shaders/patch.wesl"));
    let _ = shaders.insert(&ATMOSPHERE_SHADER, bevy::shader::Shader::from_wgsl(atmosphere_wgsl(), "shaders/atmosphere.wgsl"));
}

#[cfg(test)]
mod shader_tests {
    /// Parses and validates a shader as Bevy would, so a WGSL mistake fails
    /// here instead of as a pink globe or a panic at run time. The WESL
    /// shaders import Bevy's modules and are not covered.
    fn validate(name: &str, src: &str) {
        let module = naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name}: parse error
{}", e.emit_to_string(src)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}: validation error
{}", e.emit_to_string(src)));
    }

    #[test]
    fn globe_shader_validates() {
        validate("globe.wgsl", &super::globe_wgsl());
    }

    #[test]
    fn atmosphere_shader_validates() {
        validate("atmosphere.wgsl", &super::atmosphere_wgsl());
    }
}

// ------------------------------------------------------------- atmosphere

#[derive(Clone, Debug, ShaderType)]
pub struct AtmosphereUniform {
    pub color: Vec4,
    /// Camera position; w = shell radius.
    pub camera: Vec4,
    /// x strength, y limb sharpness, z sun-side bias, w twilight strength.
    pub params: Vec4,
    /// Toward the sun; w = haze scale height (planet radii).
    pub sun: Vec4,
}

/// Radius of the atmosphere shell, planet radii. The haze fades out well
/// inside it.
const SHELL_RADIUS: f32 = 1.06;

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct AtmosphereMaterial {
    #[uniform(0)]
    pub data: AtmosphereUniform,
}

impl Material for AtmosphereMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(ATMOSPHERE_SHADER)
    }
    // Scattered light adds; alpha is the air's dimming of what lies behind.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }
    // Both faces: from inside the shell (below ~380 km) only its back faces
    // face the camera, and with them culled the sky was black space even at
    // ground level by day. The shader keeps the front faces from outside
    // and the back faces from inside, so each pixel gets its air once.
    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

#[derive(Resource)]
pub struct AtmosphereShell {
    pub material: Handle<AtmosphereMaterial>,
    /// Surface pressure, bar (set from each sim frame).
    pub pressure_bar: f32,
    /// A real sun: dark night side and a twilight band at the terminator.
    pub day_night: bool,
    /// Dust in the air column, g/m² (set from each sim frame).
    pub dust_g_m2: f32,
}

pub fn spawn_atmosphere(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<AtmosphereMaterial>>,
) {
    let material = materials.add(AtmosphereMaterial {
        data: AtmosphereUniform {
            color: Vec4::new(0.35, 0.6, 1.0, 1.0),
            camera: Vec4::ZERO,
            params: Vec4::new(1.0, 5.0, 0.7, 0.0),
            sun: Vec4::new(1.0, 1.0, 1.0, 0.0),
        },
    });
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(1.0).mesh().ico(5).expect("icosphere"))),
        MeshMaterial3d(material.clone()),
        Transform::from_scale(Vec3::splat(SHELL_RADIUS)),
        crate::mapview::HideOnMap,
    ));
    commands.insert_resource(AtmosphereShell { material, pressure_bar: 1.0, day_night: true, dust_g_m2: 0.0 });
}

/// Optical depth per g/m² of dust in the column (mass extinction of mineral
/// dust, ~0.6 m²/g).
const DUST_DEPTH_PER_G_M2: f32 = 0.6;

pub fn update_atmosphere(
    shell: Res<AtmosphereShell>,
    mut materials: ResMut<Assets<AtmosphereMaterial>>,
    mut globes: ResMut<Assets<GlobeMaterial>>,
    camera: Query<&Transform, With<Camera3d>>,
    sun: Query<&Transform, With<Sun>>,
) {
    let (Ok(cam), Ok(sun)) = (camera.single(), sun.single()) else { return };
    if let Some(mut m) = materials.get_mut(&shell.material) {
        m.data.camera = cam.translation.extend(SHELL_RADIUS);
        // Glow scales with the column of air: thin air barely shows, thick
        // air shows a taller haze (exaggerated so it reads at globe scale).
        let thickness = shell.pressure_bar.max(0.0).sqrt().min(4.0);
        let height = (0.009 * (1.0 + 0.35 * shell.pressure_bar.max(1e-3).ln())).clamp(0.003, 0.018);
        m.data.sun = sun.translation.normalize_or_zero().extend(height);
        m.data.params.x = 0.9 * thickness;
        // With a real sun the night limb goes dark and twilight glows along
        // the terminator; thicker air scatters a broader, brighter band.
        m.data.params.z = if shell.day_night { 1.0 } else { 0.7 };
        m.data.params.w = if shell.day_night { 0.3 * thickness } else { 0.0 };
        // Dust thickens the haze and tints it ochre (air.wgsl).
        m.data.params.y = (DUST_DEPTH_PER_G_M2 * shell.dust_g_m2.max(0.0)).min(4.0);
        // The ground's haze uses the same air.
        let air = Vec4::new(m.data.params.x, m.data.params.y, height, SHELL_RADIUS);
        let color = m.data.color.truncate().extend(m.data.params.w);
        for (_, g) in globes.iter_mut() {
            if g.data.air != air || g.data.air_color != color {
                g.data.air = air;
                g.data.air_color = color;
            }
        }
    }
}

// ----------------------------------------------------------------- globe

#[derive(Clone, Debug, ShaderType)]
pub struct GlobeUniform {
    /// Toward the sun; w = sun intensity.
    pub sun: Vec4,
    /// Camera position; w = ambient light.
    pub camera: Vec4,
    /// x terrain layer, y bump strength, z colour detail, w noise seed.
    pub params: Vec4,
    /// x simulation cell spacing (planet radii), y glow brightness, z 1 with
    /// a real sun (glow shows on the night side), w sub-cell detail's share
    /// of the relief scale (`camera::detail_share`).
    pub detail: Vec4,
    /// Keyframe slots j − 2 … j + 1 in the cell buffer, and their weights
    /// (see `smooth.rs`).
    pub slots: UVec4,
    pub weights: Vec4,
    /// x relief scale, radii per metre; y 0 globe … 1 flat map; z map relief
    /// (1 raised … 0 flat, Shift+M); w this
    /// copy's offset on the map, radians (0, or ±2π for the copies that let
    /// the map scroll endlessly; see `mapview.rs`).
    pub relief: Vec4,
    /// x cells per keyframe slot.
    pub cells: UVec4,
    /// Player effects (see `interact.rs`): xyz direction (Bevy), w seconds
    /// since it landed (negative while the bolide falls; far negative =
    /// unused slot).
    pub impacts: [Vec4; IMPACT_SLOTS],
    /// Per effect: x size (planet radii), y 1 for a comet, z 1 for a plume.
    pub impact_info: [Vec4; IMPACT_SLOTS],
    /// Brush ring: xyz direction, w radius (planet radii; 0 hidden).
    pub cursor: Vec4,
    /// x ring opacity, y +1 raising / −1 lowering / 0 idle, z app time (s),
    /// w ring colour (0 plain, 1 cull, 2 carry, 3 fire).
    pub cursor_params: Vec4,
    /// The focus patch's square: xyz centre direction (Bevy), w half its
    /// width in radians (0 = none; `patchview.rs`). The globe doesn't draw
    /// there.
    pub focus: Vec4,
    /// The near-field terrain's square, as `focus` (`nearfield.rs`); zero
    /// in the near-field's own copy, which draws there.
    pub near: Vec4,
    /// The near field's square on its anchor's tangent plane: xy centre, z
    /// half width (gnomonic units); `near` xyz is the anchor.
    pub near_box: Vec4,
    /// The air, for haze over the ground (air.wgsl): x column strength, y
    /// dust optical depth, z scale height (radii), w shell radius (0 = no
    /// haze). Set with the sky's (`update_atmosphere`).
    pub air: Vec4,
    /// Rayleigh colour (rgb), w twilight strength.
    pub air_color: Vec4,
}

/// Player effects the globe shader animates at once.
pub const IMPACT_SLOTS: usize = 8;

/// The planet surface: simulation colours plus per-pixel fractal detail.
/// Vertices come from per-cell keyframe data in `cells` (see
/// `globe_vertex.wesl`).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct GlobeMaterial {
    #[uniform(0)]
    pub data: GlobeUniform,
    #[storage(1, read_only)]
    pub cells: Handle<bevy::render::storage::ShaderBuffer>,
    /// The baked noise (`noisetex.rs`), read by globe.wgsl's `tnoise`.
    #[texture(3, dimension = "3d")]
    #[sampler(4)]
    pub noise: Handle<Image>,
    /// Four independent noises (`noisetex.rs`), read by globe.wgsl's
    /// `fbm_looks` (mottle, crowns, snow line in one octave loop).
    #[texture(10, dimension = "3d")]
    pub noise4: Handle<Image>,
    /// The baked wind waves (`noisetex.rs`), read by globe.wgsl's `wind_waves`.
    #[texture(5, dimension = "3d")]
    #[sampler(6)]
    pub waves: Handle<Image>,
    /// The sky seen from the ground (`skylut.rs`): ambient light and the
    /// sea's reflection.
    #[texture(11, dimension = "3d")]
    #[sampler(12)]
    pub sky: Handle<Image>,
}

impl GlobeMaterial {
    /// `map_offset`: where this copy sits on the flat map, radians.
    pub fn new(cells: Handle<bevy::render::storage::ShaderBuffer>, map_offset: f32) -> Self {
        GlobeMaterial {
            data: GlobeUniform {
                sun: Vec4::new(1.0, 0.0, 0.0, 3.0),
                camera: Vec4::ZERO,
                params: Vec4::new(1.0, 1.0, 1.0, 0.0),
                detail: Vec4::new(0.0175, 0.0, 0.0, 0.0),
                slots: UVec4::ZERO,
                weights: Vec4::ZERO,
                relief: Vec4::new(0.0, 0.0, 0.0, map_offset),
                cells: UVec4::ZERO,
                impacts: [Vec4::new(0.0, 1.0, 0.0, -1.0e4); IMPACT_SLOTS],
                impact_info: [Vec4::ZERO; IMPACT_SLOTS],
                cursor: Vec4::ZERO,
                cursor_params: Vec4::ZERO,
                focus: Vec4::ZERO,
                near: Vec4::ZERO,
                near_box: Vec4::ZERO,
                air: Vec4::ZERO,
                air_color: Vec4::ZERO,
            },
            noise: crate::noisetex::NOISE_TEXTURE,
            noise4: crate::noisetex::NOISE4_TEXTURE,
            waves: crate::noisetex::WAVE_TEXTURE,
            sky: crate::skylut::SKY_TABLE,
            cells,
        }
    }
}

impl Material for GlobeMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(GLOBE_VERTEX_SHADER)
    }
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(GLOBE_SHADER)
    }
    // The depth prepass and shadow pass would draw the static mesh with
    // Bevy's own vertex shader (a bare sphere); the globe needs neither.
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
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
        ])?;
        descriptor.vertex.buffers = vec![vertex];
        Ok(())
    }
}

pub fn update_globe_material(
    mut materials: ResMut<Assets<GlobeMaterial>>,
    camera: Query<&Transform, With<Camera3d>>,
    sun: Query<&Transform, With<Sun>>,
    day: Res<crate::DayNight>,
    latest: Res<crate::ui::Latest>,
    globe: Option<Res<Globe>>,
    map: Res<crate::mapview::MapView>,
    orbit: Res<crate::camera::Orbit>,
) {
    let (Ok(cam), Ok(sun)) = (camera.single(), sun.single()) else { return };
    let ambient = if day.on { 0.025 } else { crate::camera::lit_ambient(&orbit) };
    let share = globe.as_ref().map_or(1.0, |g| crate::camera::detail_share(g.shown_exaggeration, &orbit));
    let spacing = globe.as_ref().map(|g| g.topology.mean_spacing() as f32);
    let terrain = latest.0.as_ref().is_none_or(|f| f.layer == sim::render::Layer::Terrain);
    for (_, m) in materials.iter_mut() {
        m.data.sun = sun.translation.normalize_or_zero().extend(3.2);
        m.data.camera = cam.translation.extend(ambient);
        // w: sub-cell detail's share of the relief scale (camera.rs).
        m.data.detail.w = share;
        m.data.params.x = if terrain { 1.0 } else { 0.0 };
        // Volcanic glow: brightness (above 1 so the hottest spots bloom),
        // and whether there is a real night side to show it on.
        m.data.detail.y = 3.0;
        m.data.detail.z = if day.on { 1.0 } else { 0.0 };
        if let Some(s) = spacing {
            m.data.detail.x = s;
        }
        if let Some(g) = &globe {
            let b = &g.blend;
            m.data.slots = UVec4::from_array(b.slots);
            m.data.weights = Vec4::from_array(b.weights);
            m.data.cells = UVec4::new(b.n_cells, 0, 0, 0);
            // w is the map copy's offset, fixed per material (see main.rs).
            m.data.relief = Vec4::new(g.shown_exaggeration / g.radius_m, map.t, map.relief_t, m.data.relief.w);
        }
    }
}

// ------------------------------------------------------------------- flow

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowMode {
    #[default]
    Off,
    Wind,
    Currents,
}

#[derive(Clone, Copy)]
struct Particle {
    /// Position on the unit sphere, simulation coordinates.
    pos: [f64; 3],
    cell: u32,
    age: f32,
    life: f32,
}

#[derive(Resource, Default)]
pub struct FlowField {
    pub mode: FlowMode,
    /// Latest wind and current per cell, [east, north] m/s.
    pub wind: Vec<[f32; 2]>,
    pub current: Vec<[f32; 2]>,
    /// Land mask per cell (currents only live at sea).
    pub land: Vec<bool>,
    particles: Vec<Particle>,
    frames: Vec<([f64; 3], [f64; 3])>,
    rng: u64,
}

impl FlowField {
    fn random(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }

    fn spawn(&mut self, topo: &sim::mesh::Mesh) -> Particle {
        loop {
            let z = 2.0 * self.random() - 1.0;
            let a = 2.0 * std::f64::consts::PI * self.random();
            let r = (1.0 - z * z).max(0.0).sqrt();
            let pos = [r * a.cos(), r * a.sin(), z];
            let cell = topo.nearest_fast(pos);
            if self.mode == FlowMode::Currents && self.land.get(cell as usize).copied().unwrap_or(true) {
                continue;
            }
            let life = 2.0 + 3.0 * self.random() as f32;
            return Particle { pos, cell, age: 0.0, life };
        }
    }
}

const PARTICLES: usize = 4000;

pub fn update_flow(
    mut flow: ResMut<FlowField>,
    globe: Res<Globe>,
    time: Res<Time>,
    map: Res<crate::mapview::MapView>,
    mut gizmos: Gizmos,
) {
    // Particles ride on the sphere; the flat map doesn't show them.
    if flow.mode == FlowMode::Off || map.t > 0.0 {
        flow.particles.clear();
        return;
    }
    let topo = &globe.topology;
    if flow.frames.len() != topo.len() {
        flow.frames = topo
            .pos
            .iter()
            .map(|&p| {
                sim::mesh::tangent_frame(p)
            })
            .collect();
        flow.rng = 0x9e37_79b9_7f4a_7c15;
    }
    let field_len = match flow.mode {
        FlowMode::Wind => flow.wind.len(),
        _ => flow.current.len(),
    };
    if field_len != topo.len() {
        return;
    }
    while flow.particles.len() < PARTICLES {
        let p = flow.spawn(topo);
        flow.particles.push(p);
    }
    // Angular speed per m/s, chosen so both fields read well on screen.
    let (k, color) = match flow.mode {
        FlowMode::Wind => (0.004, Color::srgba(1.0, 1.0, 1.0, 0.9)),
        _ => (0.12, Color::srgba(0.4, 1.0, 1.0, 0.95)),
    };
    let dt = time.delta_secs().min(0.1) as f64;
    // Particles skim just above the shown ground.
    let relief = globe.shown_exaggeration / globe.radius_m;
    let has_elevation = globe.elevation.len() == topo.len();
    for idx in 0..flow.particles.len() {
        let mut pt = flow.particles[idx];
        pt.cell = topo.nearest(pt.pos, pt.cell);
        let c = pt.cell as usize;
        let v = match flow.mode {
            FlowMode::Wind => flow.wind[c],
            _ => flow.current[c],
        };
        let (e, n) = flow.frames[c];
        let vel = [0, 1, 2].map(|d| e[d] * v[0] as f64 + n[d] * v[1] as f64);
        let next = sim::mesh::normalize([0, 1, 2].map(|d| pt.pos[d] + vel[d] * k * dt));
        // Streak along the flow, length ∝ speed.
        let tail = sim::mesh::normalize([0, 1, 2].map(|d| pt.pos[d] - vel[d] * k * 0.6));
        let fade = (1.0 - (2.0 * pt.age / pt.life - 1.0).abs()).clamp(0.0, 1.0);
        let ground = if has_elevation { relief * (globe.elevation[c] - globe.sea_level).max(0.0) } else { 0.0 };
        let radius = 1.003 + ground;
        gizmos.line(to_bevy(tail) * radius, to_bevy(pt.pos) * radius, color.with_alpha(color.alpha() * fade));
        pt.pos = next;
        pt.age += dt as f32;
        let dead = pt.age > pt.life || (flow.mode == FlowMode::Currents && flow.land[c]);
        flow.particles[idx] = if dead { flow.spawn(topo) } else { pt };
    }
}
