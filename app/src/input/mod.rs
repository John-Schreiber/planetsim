//! Player input & navigation: key bindings, orbit/ground camera, flat map
//! projection, surface picking, and world-editing tools.

pub(crate) mod camera;
pub(crate) mod interact;
pub(crate) mod keys;
pub(crate) mod mapview;
pub(crate) mod pick;

use bevy::prelude::*;
use sim::render::Layer;

use crate::Exaggeration;
use crate::render::flow::{FlowField, FlowMode};
use crate::sim_bridge::simthread::{Command, KnobOp, Link};

/// Registers player controls, camera/map navigation, surface picking, and
/// world-editing tool systems across [`crate::AppSet`].
pub(crate) struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(camera::Orbit {
            yaw: 0.0,
            pitch: camera::HOME_PITCH,
            altitude: camera::HOME_ALTITUDE,
            target_altitude: camera::HOME_ALTITUDE,
            spin: true,
            flying: None,
            roll: 0.0,
            heading: 0.0,
            look_pitch: 0.0,
        })
        .init_resource::<camera::DayNight>()
        .init_resource::<mapview::MapView>()
        .init_resource::<pick::CursorHit>()
        .init_resource::<interact::Interact>()
        .add_systems(First, keys::advance_presses)
        .add_systems(Startup, interact::spawn_tool_panel.after(crate::ui::spawn_ui))
        .add_systems(
            Update,
            (controls, toggle_fullscreen, camera::camera_keys).in_set(crate::AppSet::Input),
        )
        .add_systems(
            Update,
            (
                camera::advance_day,
                mapview::update_map,
                camera::orbit_camera,
                pick::update_cursor,
                interact::interact_controls,
            )
                .chain()
                .in_set(crate::AppSet::Camera),
        )
        .add_systems(
            Update,
            (
                interact::update_shader.after(crate::render::effects::update_globe_material),
                interact::draw_bolides,
            )
                .in_set(crate::AppSet::Render),
        )
        .add_systems(Update, interact::update_tool_panel.in_set(crate::AppSet::Ui));
    }
}

/// F11: borderless fullscreen on the window's current screen, or back to
/// a window.
fn toggle_fullscreen(keys: Res<ButtonInput<KeyCode>>, mut window: Query<&mut Window, With<bevy::window::PrimaryWindow>>) {
    if !keys::just(keys::Action::Fullscreen, &keys) {
        return;
    }
    if let Ok(mut w) = window.single_mut() {
        w.mode = match w.mode {
            bevy::window::WindowMode::Windowed => bevy::window::WindowMode::BorderlessFullscreen(bevy::window::MonitorSelection::Current),
            _ => bevy::window::WindowMode::Windowed,
        };
    }
}

#[allow(clippy::too_many_arguments)]
fn controls(
    keys: Res<ButtonInput<KeyCode>>,
    link: Res<Link>,
    mut orbit: ResMut<camera::Orbit>,
    mut exaggeration: ResMut<Exaggeration>,
    mut flow: ResMut<FlowField>,
    mut day: ResMut<camera::DayNight>,
    mut ui_state: ResMut<crate::ui::UiState>,
    mut tree_clades: Local<bool>,
) {
    // D: day/night with a real sun, or light from over the shoulder.
    use keys::{Action as A, just};
    if just(A::DayNight, &keys) {
        day.on = !day.on;
    }
    // A pinned window stays shown on its key (windows::keeps_shown).
    let keep = |a: A, shown: bool| shown && crate::ui::windows::keeps_shown(a);
    if just(A::Help, &keys) && !keep(A::Help, ui_state.help) {
        ui_state.help = !ui_state.help;
    }
    // Quick save (Shift: a new named save). Opening, quick load and the
    // scenario menu are in scenarios.rs.
    if just(A::QuickSave, &keys) {
        let _ = link.tx.send(Command::Save(keys::shift(&keys)));
    }
    if just(A::KnobsPanel, &keys) && !keep(A::KnobsPanel, ui_state.knobs) {
        ui_state.knobs = !ui_state.knobs;
    }
    // Tab: tree of life off → lineage rows → clade bands → off (pinned:
    // rows ↔ clades, never off). Shift+Tab (and its ×) closes it.
    if just(A::Tree, &keys) {
        let (tree, clades) = match (ui_state.tree, *tree_clades) {
            (true, _) if keys::shift(&keys) => (false, false),
            (false, _) => (true, false),
            (true, false) => (true, true),
            (true, true) if keep(A::Tree, true) => (true, false),
            (true, true) => (false, false),
        };
        ui_state.tree = tree;
        *tree_clades = clades;
        let _ = link.tx.send(Command::ShowTree(tree));
        let _ = link.tx.send(Command::TreeClades(clades));
    }
    // F: flow particles off → wind → ocean currents.
    if just(A::Flow, &keys) {
        flow.mode = match flow.mode {
            FlowMode::Off => FlowMode::Wind,
            FlowMode::Wind => FlowMode::Currents,
            FlowMode::Currents => FlowMode::Off,
        };
    }
    let send = |c: Command| {
        let _ = link.tx.send(c);
    };
    let lower = keys::shift(&keys);
    if just(A::Pause, &keys) {
        send(Command::TogglePause);
    }
    if just(A::Faster, &keys) {
        send(Command::Speed(2.0));
    }
    if just(A::Slower, &keys) {
        send(Command::Speed(0.5));
    }
    if just(A::Spin, &keys) {
        orbit.spin = !orbit.spin;
    }
    // Home view: north up, level, whole globe (keeps the longitude you are over).
    if just(A::HomeView, &keys) {
        orbit.flying = Some(orbit.home());
    }
    // Relief: the close-up setting below the close-up height, else the
    // globe one (`app/assets/relief.toml`).
    let (up, down) = (just(A::ReliefUp, &keys), just(A::ReliefDown, &keys));
    if up || down {
        let cfg = camera::relief_config();
        let ex = &mut *exaggeration;
        let (value, range) = if camera::is_close_up(&orbit) { (&mut ex.close, &cfg.close) } else { (&mut ex.globe, &cfg.globe) };
        let factor = if up { cfg.step } else { 1.0 / cfg.step };
        *value = (*value * factor).clamp(range.min, range.max);
    }
    // Tools and the brush: see interact.rs; moving the camera: camera.rs.
    for (action, layer) in [
        (A::LayerTerrain, Layer::Terrain),
        (A::LayerPrecipitation, Layer::Precipitation),
        (A::LayerTemperature, Layer::Temperature),
        (A::LayerPlates, Layer::Plates),
        (A::LayerFertility, Layer::Fertility),
        (A::LayerLife, Layer::Life),
        (A::LayerCoast, Layer::Coast),
    ] {
        if just(action, &keys) {
            send(Command::Layer(layer));
        }
    }
    // Knob nudges: the knob and step are in the key table.
    for k in keys::knob_nudges() {
        if just(k.action, &keys) {
            let op = match k.nudge {
                keys::Nudge::Times(f) => KnobOp::Scale(if lower { 1.0 / f } else { f }),
                keys::Nudge::Plus(d) => KnobOp::Add(if lower { -d } else { d }),
            };
            send(Command::Knob(k.knob, op));
        }
    }
}
