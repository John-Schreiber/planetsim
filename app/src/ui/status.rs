//! The status line (docs/deprecated/ui-review.md, "Layout"): a thin bar along the
//! bottom edge. On the left, the place under the pointer: latitude and
//! longitude and the height above or depth below the sea (read here from
//! the shown globe, so they follow the pointer at once), then the cell's
//! key facts (climate, ground, life), which the sim thread writes
//! (`Command::Hover`, `inspect::describe_brief`). On the right, a hint for
//! what the pointer is over: on the globe, what a click and a right-click
//! do there, with the tool's price; on a control, its `Hint`.
//!
//! `status_line = false` in `assets/layout.toml` leaves it out.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::input::keys::{Action, key_label};
use crate::sim_bridge::mailbox::SimMailbox;
use crate::input::pick::{CursorHit, Hit};
use crate::sim_bridge::simthread::{Command, Link};
use crate::ui::windows::{Dock, UiGrab, Win};

/// What the status line says while the pointer is over this node.
#[derive(Component)]
#[require(Hovered)]
pub(crate) struct Hint(pub(crate) String);

/// The status line's texts: the place's position, its facts, the hint.
#[derive(Component, Clone, Copy, PartialEq)]
enum Part {
    Where,
    Facts,
    Hint,
}

#[derive(Component)]
struct StatusBar;

/// The pointer's place is asked of the sim thread at most this often, s.
const ASK_EVERY_S: f32 = 0.06;

pub(crate) struct StatusPlugin;

impl Plugin for StatusPlugin {
    fn build(&self, app: &mut App) {
        if !crate::ui::windows::layout().status_line {
            return;
        }
        app.add_systems(Startup, spawn.after(crate::ui::spawn_ui))
            .add_systems(Update, (ask_place, show, fit_width).in_set(crate::AppSet::Ui));
    }
}

fn spawn(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{bright, dim, fg};
    let f = fonts.regular(12.0);
    let mut bar = commands.spawn((
        StatusBar,
        Win::new("status", Dock::Bottom, 0),
        Node {
            flex_direction: FlexDirection::Row,
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: Val::Px(16.0),
            min_height: Val::Px(20.0),
            padding: UiRect::axes(Val::Px(8.0), Val::Px(2.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
            overflow: Overflow::clip(),
            ..default()
        },
        crate::ui::widgets::panel_colors(),
    ));
    crate::ui::windows::handle(&mut bar);
    bar.with_children(|p| {
        p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(14.0), ..default() }).with_children(|l| {
            l.spawn((Part::Where, Text::new(""), f.clone(), TextColor(bright())));
            l.spawn((Part::Facts, Text::new(""), f.clone(), TextColor(fg())));
        });
        p.spawn((Part::Hint, Text::new(""), f.clone(), TextColor(dim())));
    });
}

/// The status line spans the screen (less the edges), whatever its size.
fn fit_width(window: Query<&Window, With<PrimaryWindow>>, mut bar: Query<(&mut Node, &Win), With<StatusBar>>) {
    let (Ok(window), Ok((mut node, win))) = (window.single(), bar.single_mut()) else { return };
    if win.is_rolled() {
        return;
    }
    let want = Val::Px((window.width() - 2.0 * crate::ui::windows::EDGE).max(100.0).floor());
    if node.width != want {
        node.width = want;
    }
}

/// The place under the pointer, if it is over the planet and not over a
/// window. A demo run (`PLANETSIM_DEMO`) uses the screen's centre, where
/// its tools act, so screenshots show the line filled in.
fn pointer_place(
    hit: &CursorHit,
    grab: &UiGrab,
    window: &Window,
    camera: &Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    floating_origin: &crate::input::camera::FloatingOrigin,
    globe: &crate::render::globe::Globe,
    map: &crate::input::mapview::MapView,
) -> Option<Hit> {
    if !crate::util::config::AppConfig::get().is_demo() {
        return if grab.hovering { None } else { hit.0 };
    }
    let (cam, tf) = camera.single().ok()?;
    crate::input::pick::screen_center(window, cam, tf, floating_origin, globe, map)
}

/// Ask the sim thread about the cell under the pointer when it changes.
#[allow(clippy::too_many_arguments)]
fn ask_place(
    hit: Res<CursorHit>,
    grab: Res<UiGrab>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    globe: Res<crate::render::globe::Globe>,
    map: Res<crate::input::mapview::MapView>,
    link: Res<Link>,
    time: Res<Time>,
    mut asked: Local<(Option<sim_space::Key>, f32)>,
) {
    let Ok(window) = window.single() else { return };
    let place = pointer_place(&hit, &grab, window, &camera, &floating_origin, &globe, &map);
    let key = place.map(|h| h.key);
    let now = time.elapsed_secs();
    if key == asked.0 || now - asked.1 < ASK_EVERY_S {
        return;
    }
    *asked = (key, now);
    let _ = link.tx.send(Command::Hover(place.map(|h| h.dir)));
}

/// Latitude and longitude, and the height above or depth below the sea.
pub(crate) fn where_text(dir: [f64; 3], height_m: f32) -> String {
    let (lat, lon) = crate::util::math::dir_to_lat_lon_deg(dir);
    let h = if height_m >= 0.0 { format!("{height_m:.0} m up") } else { format!("{:.0} m deep", -height_m) };
    format!("{}  {h}", crate::util::math::lat_lon_aligned(lat, lon))
}

/// The hint for the globe: what a click and a right-click do here.
fn globe_hint(state: &crate::input::interact::Interact, mailbox: &SimMailbox) -> String {
    let cost = match crate::input::interact::tool_cost(state.tool, mailbox) {
        (rules::CostResult::Allowed(c), per) => format!("{c:.0}{per} credits"),
        (rules::CostResult::Forbidden(Some(why)), _) => format!("not allowed: {why}"),
        (rules::CostResult::Forbidden(None), _) => "not allowed".into(),
    };
    format!(
        "click: inspect   right-click: {} ({cost}; {} next tool)   drag: turn   scroll: zoom",
        state.tool.name(),
        key_label(Action::NextTool)
    )
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn show(
    hit: Res<CursorHit>,
    grab: Res<UiGrab>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    globe: Res<crate::render::globe::Globe>,
    map: Res<crate::input::mapview::MapView>,
    tools: Res<crate::input::interact::Interact>,
    mailbox: Res<SimMailbox>,
    hints: Query<(&Hint, &Hovered, &ComputedNode, &InheritedVisibility)>,
    mut parts: Query<(&Part, &mut Text, &mut TextColor)>,
) {
    let Ok(window) = window.single() else { return };
    let place = pointer_place(&hit, &grab, window, &camera, &floating_origin, &globe, &map);
    // The sim thread answers between steps, so on a turning globe its
    // facts may be for a cell the pointer has just left: those show dim
    // until the answer for this one comes.
    let (whr, facts, fresh) = match place {
        Some(h) => {
            let idx = globe.topology.index_of_key(h.key).unwrap_or(h.cell as usize);
            let height = globe.elevation.get(idx).map_or(0.0, |e| e - globe.sea_level);
            let (facts, fresh) = mailbox.hovered_for(h.key);
            (where_text(h.dir, height), facts, fresh)
        }
        None => (String::new(), String::new(), false),
    };
    // The innermost control under the pointer: the smallest one hovered.
    let control = hints
        .iter()
        .filter(|(_, h, _, v)| h.get() && v.get())
        .min_by(|a, b| a.2.size().element_product().total_cmp(&b.2.size().element_product()))
        .map(|(t, ..)| t.0.clone());
    let hint = match control {
        Some(t) => t,
        None if place.is_some() => globe_hint(&tools, &mailbox),
        None => String::new(),
    };
    let facts_colour = if fresh { crate::ui::fg() } else { crate::ui::dim() };
    for (p, mut text, mut colour) in &mut parts {
        if *p == Part::Facts && colour.0 != facts_colour {
            colour.0 = facts_colour;
        }
        let want = match p {
            Part::Where => &whr,
            Part::Facts => &facts,
            Part::Hint => &hint,
        };
        if text.0 != *want {
            text.0.clone_from(want);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_reads_as_a_place() {
        // 30° N, 90° W (sim axes: x towards 0°, y towards 90° E, z north).
        let lat = 30f64.to_radians();
        let dir = [0.0, -lat.cos(), lat.sin()];
        assert_eq!(where_text(dir, 1234.4), "30.0°N  90.0°W  1234 m up");
        assert_eq!(where_text([1.0, 0.0, 0.0], -3000.0), " 0.0°N   0.0°E  3000 m deep");
    }
}
