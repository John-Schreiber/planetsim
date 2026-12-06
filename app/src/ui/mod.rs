//! User interface: HUD panels, theme, window manager, menus, field guide,
//! tree of life, forecast fans, and dialogs.

pub(crate) mod fan;
pub(crate) mod guide;
pub(crate) mod hud;
pub(crate) mod inspect;
pub(crate) mod knobpanel;
pub(crate) mod lore;
pub(crate) mod luau_ui;
pub(crate) mod menus;
pub(crate) mod notices;
pub(crate) mod panel;
pub(crate) mod raster;
pub(crate) mod scenarios;
pub(crate) mod search;
pub(crate) mod status;
pub(crate) mod text_input;
pub(crate) mod theme;
pub(crate) mod tree;
pub(crate) mod widgets;
pub(crate) mod windows;

pub(crate) use panel::*;

use bevy::prelude::*;

/// Registers all HUD, window-management, menu, field-guide, lore, and inspect
/// UI plugins and systems across [`crate::AppSet`].
pub(crate) struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<panel::Latest>()
            .init_resource::<inspect::Inspecting>()
            .init_resource::<lore::TreeLayout>()
            .init_resource::<guide::Book>()
            .init_resource::<guide::PageTime>()
            .init_resource::<guide::RangeShown>()
            .init_resource::<guide::Thumbs>()
            .init_resource::<search::Search>()
            .insert_resource(windows::layout().life_tab)
            .add_plugins((
                text_input::TextInputPlugin,
                windows::WindowsPlugin,
                scenarios::ScenarioMenuPlugin,
                theme::ThemePlugin,
                menus::MenuBarPlugin,
                status::StatusPlugin,
                knobpanel::KnobPanelPlugin,
            ))
            .add_systems(
                Startup,
                (
                    panel::spawn_ui,
                    notices::spawn_notices,
                    (
                        inspect::spawn_inspect_panel,
                        hud::spawn_hud,
                        guide::spawn_card,
                        lore::spawn_track,
                    )
                        .after(panel::spawn_ui),
                ),
            )
            .add_systems(PreUpdate, search::search_shortcut.after(text_input::drive_text_inputs))
            .add_systems(
                Update,
                inspect::inspect_controls
                    .in_set(crate::AppSet::Camera)
                    .after(crate::input::interact::interact_controls),
            )
            .add_systems(
                Update,
                (inspect::draw_marker, guide::draw_range).in_set(crate::AppSet::Render),
            )
            .add_systems(
                Update,
                (
                    panel::life_tabs,
                    panel::forecast_view,
                    panel::update_ui,
                    notices::update_notices,
                    search::update_search,
                    guide::update_stamp,
                    guide::update_event_links,
                    guide::update_card,
                    guide::hover_links,
                    luau_ui::hover_buttons,
                    inspect::update_inspect_panel,
                    hud::update_legend,
                    hud::update_scale,
                    hud::update_altimeter,
                    (lore::update_track, lore::expand_track, lore::upload_tree, lore::tree_hover).chain(),
                )
                    .in_set(crate::AppSet::Ui),
            );
    }
}
