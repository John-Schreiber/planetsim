//! Planet rendering: globe mesh & shaders, atmosphere & sky LUT, moon,
//! atmospheric/ocean flow, fauna, rivers, coastal noise, near-field LoD, and
//! focus patch overlay.

pub(crate) mod effects;
pub(crate) mod fauna;
pub(crate) mod flow;
pub(crate) mod globe;
pub(crate) mod moon;
pub(crate) mod nearfield;
pub(crate) mod noisetex;
pub(crate) mod patchtex;
pub(crate) mod patchview;
pub(crate) mod refine;
pub(crate) mod rivers;
pub(crate) mod shader_defs;
pub(crate) mod shore;
pub(crate) mod sky;
pub(crate) mod skylut;
pub(crate) mod tiles;

use bevy::prelude::*;

/// Registers globe, atmosphere, sky, moon, flow, fauna, near-field LoD, and
/// focus-patch rendering assets and systems in [`crate::AppSet::Render`].
pub(crate) struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&self, app: &mut App) {
        patchview::spawn_thread();

        app.insert_resource(crate::Exaggeration(15.0))
            .init_resource::<fauna::Fauna>()
            .init_resource::<nearfield::NearField>()
            .init_resource::<flow::FlowField>()
            .init_resource::<skylut::SkyTableState>()
            .add_plugins((
                MaterialPlugin::<effects::AtmosphereMaterial>::default(),
                MaterialPlugin::<effects::GlobeMaterial>::default(),
                MaterialPlugin::<moon::MoonMaterial>::default(),
                MaterialPlugin::<tiles::TileMaterial>::default(),
                MaterialPlugin::<nearfield::NearMaterial>::default(),
                MaterialPlugin::<patchview::OverlayMaterial>::default(),
                sky::SkyPlugin,
            ))
            .add_systems(
                Startup,
                (
                    effects::register_shaders,
                    noisetex::register,
                    skylut::register,
                    globe::setup,
                    tiles::setup.after(globe::setup),
                    moon::spawn_moon,
                    effects::spawn_atmosphere,
                    fauna::spawn_glyphs,
                    flow::spawn_streaks,
                ),
            )
            .add_systems(
                Update,
                (
                    (globe::reshape_globe, effects::update_atmosphere, skylut::update, effects::update_globe_material).chain(),
                    // Preserve GlobeMaterial::data update order:
                    // update_globe_material -> interact::update_shader -> patchview::update_hole -> nearfield::update_near
                    (
                        patchview::focus_trigger,
                        patchview::update_overlay,
                        patchview::update_hole,
                        nearfield::update_near,
                        tiles::update_tiles,
                    )
                        .chain()
                        .after(crate::input::interact::update_shader),
                    rivers::draw_rivers,
                    moon::update_moon,
                    flow::update_flow,
                    fauna::update_fauna,
                )
                    .in_set(crate::AppSet::Render),
            );
    }
}
