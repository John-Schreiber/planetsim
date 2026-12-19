//! Planet rendering: globe mesh & shaders, CDLOD globe tiles, atmosphere &
//! sky LUT, moon, atmospheric/ocean flow, fauna, rivers, coastal noise, and
//! focus patch overlay.

pub(crate) mod antialiasing;
pub(crate) mod effects;
pub(crate) mod fauna;
pub(crate) mod flow;
pub(crate) mod globe;
pub(crate) mod groundtex;
pub(crate) mod moon;
pub(crate) mod noisetex;
pub(crate) mod patchtex;
pub(crate) mod patchview;
pub(crate) mod refine;
pub(crate) mod rivers;
pub(crate) mod shader_defs;
pub(crate) mod shore;
pub(crate) mod sky;
pub(crate) mod skylut;
pub(crate) mod aurora;
pub(crate) mod spaceview;
pub(crate) mod tiles;
pub(crate) mod topo;
pub(crate) mod topology;

use bevy::prelude::*;

/// Registers globe, CDLOD tiles, atmosphere, sky, moon, flow, fauna, and
/// focus-patch rendering assets and systems in [`crate::AppSet::Render`].
pub(crate) struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&self, app: &mut App) {
        patchview::spawn_thread();

        app.init_resource::<crate::Exaggeration>()
            .init_resource::<effects::PixelCoast>()
            .init_resource::<fauna::Fauna>()
            .init_resource::<flow::FlowField>()
            .init_resource::<skylut::SkyTableState>()
            .init_resource::<aurora::AuroraDebug>()
            .init_resource::<topo::Topo>()
            .insert_resource(antialiasing::AntialiasingSetting::from_config())
            .add_plugins((
                MaterialPlugin::<effects::AtmosphereMaterial>::default(),
                MaterialPlugin::<aurora::AuroraMaterial>::default(),
                MaterialPlugin::<effects::GlobeMaterial>::default(),
                MaterialPlugin::<moon::MoonMaterial>::default(),
                MaterialPlugin::<tiles::TileMaterial>::default(),
                sky::SkyPlugin,
                spaceview::SpaceViewPlugin,
            ))
            .add_systems(
                Startup,
                (
                    effects::register_shaders,
                    noisetex::register,
                    skylut::register,
                    aurora::register,
                    globe::setup,
                    tiles::setup.after(globe::setup),
                    moon::spawn_moon,
                    effects::spawn_atmosphere,
                    aurora::spawn,
                    fauna::spawn_glyphs,
                    flow::spawn_streaks,
                ),
            )
            .add_systems(Update, antialiasing::apply_antialiasing)
            .add_systems(
                Update,
                globe::reshape_globe
                    .after(globe::apply_frame)
                    .in_set(crate::AppSet::SimSync),
            )
            .add_systems(
                Update,
                (
                    (effects::update_atmosphere, skylut::update, effects::update_globe_material).chain(),
                    aurora::update.after(effects::update_atmosphere),
                    // Preserve GlobeMaterial::data update order:
                    // update_globe_material -> interact::update_shader -> patchview::update_patch -> tiles::update_tiles
                    (
                        patchview::focus_trigger,
                        patchview::update_patch,
                        tiles::update_tiles,
                    )
                        .chain()
                        .after(crate::input::interact::update_shader),
                    (topo::toggle, topo::update).chain().before(effects::update_globe_material),
                    rivers::draw_rivers,
                    moon::update_moon,
                    flow::update_flow,
                    fauna::update_fauna,
                )
                    .in_set(crate::AppSet::Render),
            );
    }
}
