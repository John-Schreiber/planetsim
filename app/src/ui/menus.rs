//! The menu bar (docs/ui-review.md, "Menus"): every action in a menu with
//! its key beside it. The menus are data (`assets/menus.toml`); labels and
//! keys come from the key table (`assets/controls.toml`), so menus, the
//! help bar and the README can't drift.
//!
//! Right of the menus sit the time controls (pause, slower, faster) as
//! buttons, then the time, era, credits and speed (`ui::Body::TimeBar`,
//! filled by `ui.rs`): the bar replaces the old time bar.
//!
//! A click on an item presses the action for one frame (`keys::press`), so
//! the systems that answer the key answer the menu too. Tool items put the
//! tool on the right mouse button instead (`interact.rs`), and quick load
//! from the menu asks before discarding the world (`scenarios.rs`).

use std::sync::OnceLock;

use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use crate::input::keys::{Action, key_label};
use crate::ui::windows::{Dock, Win};

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum RawItem {
    Id(String),
    Full {
        action: String,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        label: Option<String>,
    },
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMenu {
    title: String,
    items: Vec<RawItem>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    not_in_menus: Vec<String>,
    menu: Vec<RawMenu>,
}

/// One line of a menu: an action (with Shift or not) and what it says.
#[derive(Clone, Debug)]
pub(crate) enum Item {
    Separator,
    /// "@windows": a line per listed window, to show or hide it.
    Windows,
    Do { action: Action, shift: bool, label: String },
}

#[derive(Debug)]
pub(crate) struct Menu {
    pub(crate) title: String,
    pub(crate) items: Vec<Item>,
}

fn action(id: &str) -> Result<Action, String> {
    Action::ALL.iter().copied().find(|a| a.id() == id).ok_or_else(|| format!("unknown action {id:?}"))
}

/// A tool's own name for a tool key (`interact::Tool::name`), else the
/// key table's label.
fn default_label(a: Action, shift: bool) -> String {
    crate::input::interact::tool_for(a, shift).map_or_else(|| crate::input::keys::label(a).to_string(), |t| t.name().to_string())
}

/// Parse the menus: known actions, and every action in a menu or in
/// `not_in_menus` (not both).
fn parse(text: &str) -> Result<Vec<Menu>, String> {
    let raw: RawFile = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut menus = Vec::new();
    let mut seen: Vec<Action> = Vec::new();
    for m in raw.menu {
        let mut items = Vec::new();
        for it in m.items {
            let item = match it {
                RawItem::Id(s) if s == "-" => Item::Separator,
                RawItem::Id(s) if s == "@windows" => Item::Windows,
                RawItem::Id(s) => {
                    let a = action(&s)?;
                    Item::Do { action: a, shift: false, label: default_label(a, false) }
                }
                RawItem::Full { action: s, shift, label } => {
                    let a = action(&s)?;
                    Item::Do { action: a, shift, label: label.unwrap_or_else(|| default_label(a, shift)) }
                }
            };
            if let Item::Do { action, .. } = &item {
                seen.push(*action);
            }
            items.push(item);
        }
        menus.push(Menu { title: m.title, items });
    }
    let mut outside = Vec::new();
    for s in &raw.not_in_menus {
        let a = action(s)?;
        if seen.contains(&a) {
            return Err(format!("{s:?} is in a menu and in not_in_menus"));
        }
        outside.push(a);
    }
    if let Some(a) = Action::ALL.iter().find(|a| !seen.contains(a) && !outside.contains(a)) {
        return Err(format!("action {:?} is in no menu (add it, or to not_in_menus)", a.id()));
    }
    Ok(menus)
}

/// The shipped menus.
pub(crate) fn menus() -> &'static [Menu] {
    static M: OnceLock<Vec<Menu>> = OnceLock::new();
    M.get_or_init(|| parse(include_str!("../../assets/menus.toml")).unwrap_or_else(|e| panic!("assets/menus.toml: {e}")))
}

/// The open menu, if any.
#[derive(Resource, Default)]
struct OpenMenu(Option<usize>);

impl OpenMenu {
    /// `PLANETSIM_MENU=<title>` (e.g. `knobs`) opens that menu at start, for
    /// screenshots.
    fn from_env() -> Self {
        let want = crate::util::config::AppConfig::get().menu_name().unwrap_or("");
        OpenMenu(menus().iter().position(|m| m.title.eq_ignore_ascii_case(want)))
    }
}

#[derive(Component)]
struct MenuTitle(usize);

#[derive(Component)]
struct Dropdown(usize);

/// System set for [`menu_close`] so other `PreUpdate` Esc handlers can run after it.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct MenuClose;

pub(crate) struct MenuBarPlugin;

impl Plugin for MenuBarPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(OpenMenu::from_env())
            .add_systems(Startup, spawn.after(crate::ui::spawn_ui))
            .add_systems(First, crate::input::keys::advance_presses)
            .add_systems(PreUpdate, menu_close.in_set(MenuClose).after(crate::ui::text_input::drive_text_inputs))
            .add_systems(Update, ((window_list, switch_on_hover, show).chain(), time_buttons));
    }
}

fn spawn(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{dim, fg, line, panel_bg};
    let f = fonts.regular(13.0);
    let mut bar = commands.spawn((
        Win::new("menubar", Dock::Top, 0),
        Node {
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Wrap,
            align_items: AlignItems::Center,
            max_width: Val::Percent(96.0),
            column_gap: Val::Px(2.0),
            padding: UiRect::axes(Val::Px(4.0), Val::Px(2.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::px(4.0, 4.0, 4.0, 4.0),
            ..default()
        },
        crate::ui::widgets::panel_colors(),
    ));
    crate::ui::windows::handle(&mut bar);
    bar.with_children(|p| {
        for (i, m) in menus().iter().enumerate() {
            p.spawn((MenuTitle(i), Hovered::default(), Node { padding: UiRect::axes(Val::Px(8.0), Val::Px(2.0)), ..default() }, BackgroundColor(Color::NONE)))
                .with_children(|t| {
                    t.spawn((Text::new(m.title.clone()), f.clone(), TextColor(fg())));
                    t.spawn((
                        Dropdown(i),
                        Node {
                            position_type: PositionType::Absolute,
                            top: Val::Percent(100.0),
                            left: Val::Px(0.0),
                            min_width: Val::Px(260.0),
                            flex_direction: FlexDirection::Column,
                            padding: UiRect::axes(Val::Px(4.0), Val::Px(4.0)),
                            border: UiRect::all(Val::Px(1.0)),
                            display: Display::None,
                            ..default()
                        },
                        GlobalZIndex(50),
                        BackgroundColor(panel_bg().with_alpha(1.0)),
                        BorderColor::all(line()),
                    ))
                    .with_children(|d| {
                        for item in &m.items {
                            match item {
                                Item::Windows => {
                                    d.spawn((WindowList, Node { flex_direction: FlexDirection::Column, ..default() }));
                                }
                                Item::Separator => {
                                    d.spawn((
                                        Node { height: Val::Px(1.0), margin: UiRect::axes(Val::Px(4.0), Val::Px(3.0)), ..default() },
                                        BackgroundColor(line()),
                                    ));
                                }
                                Item::Do { action, shift, label } => {
                                    let (action, shift) = (*action, *shift);
                                    let key = match key_label(action) {
                                        k if k.is_empty() => String::new(),
                                        k if shift => format!("Shift+{k}"),
                                        k => k,
                                    };
                                    d.spawn((
                                        Hovered::default(),
                                        MenuLine,
                                        Node {
                                            flex_direction: FlexDirection::Row,
                                            justify_content: JustifyContent::SpaceBetween,
                                            column_gap: Val::Px(24.0),
                                            padding: UiRect::axes(Val::Px(8.0), Val::Px(2.0)),
                                            ..default()
                                        },
                                        BackgroundColor(Color::NONE),
                                    ))
                                    .with_children(|r| {
                                        r.spawn((Text::new(label.clone()), f.clone(), TextColor(fg())));
                                        r.spawn((Text::new(key), f.clone(), TextColor(dim())));
                                    })
                                    .observe(move |mut ev: On<PointerClick>, mut open: ResMut<OpenMenu>| {
                                        ev.propagate(false);
                                        open.0 = None;
                                        crate::input::keys::press(action, shift);
                                    });
                                }
                            }
                        }
                    });
                })
                .observe(move |mut ev: On<PointerClick>, mut open: ResMut<OpenMenu>| {
                    ev.propagate(false);
                    open.0 = if open.0 == Some(i) { None } else { Some(i) };
                });
        }
        // The time controls, then the time line.
        p.spawn(Node { width: Val::Px(1.0), height: Val::Px(16.0), margin: UiRect::horizontal(Val::Px(6.0)), ..default() })
            .insert(BackgroundColor(line()));
        for a in [Action::Pause, Action::Slower, Action::Faster] {
            p.spawn((
                TimeButton(a),
                Hovered::default(),
                MenuLine,
                Node {
                    padding: UiRect::axes(Val::Px(7.0), Val::Px(1.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
                    ..default()
                },
                BorderColor::all(line()),
                BackgroundColor(Color::NONE),
            ))
            .with_children(|b| {
                b.spawn((Text::new(time_label(a, false)), f.clone(), TextColor(fg())));
            })
            .insert(crate::ui::windows::Tip(format!("{} ({})", crate::input::keys::label(a), key_label(a))))
            .observe(move |mut ev: On<PointerClick>| {
                ev.propagate(false);
                crate::input::keys::press(a, false);
            });
        }
        p.spawn((
            crate::ui::Body::TimeBar,
            Text::new(""),
            f.clone(),
            TextColor(fg()),
            Node { margin: UiRect::left(Val::Px(8.0)), ..default() },
        ));
    });
}

/// Where the Window menu lists the windows.
#[derive(Component)]
struct WindowList;

/// A line of that list: its window.
#[derive(Component)]
struct WinLine(Entity);

/// The line's "shown" / "hidden".
#[derive(Component)]
struct WinLineState;

/// Fill the Window menu's list once the windows exist, and keep each
/// line's state current while the menu is open.
#[allow(clippy::type_complexity)]
fn window_list(
    mut commands: Commands,
    open: Res<OpenMenu>,
    fonts: Res<crate::ui::UiFonts>,
    lists: Query<(Entity, Option<&Children>), With<WindowList>>,
    wins: Query<(Entity, &Win, &Node)>,
    lines: Query<(&WinLine, &Children)>,
    mut states: Query<(&mut Text, &mut TextColor), With<WinLineState>>,
) {
    let Ok((list, kids)) = lists.single() else { return };
    if kids.is_none_or(|k| k.is_empty()) {
        let mut entries: Vec<(Entity, String, (u8, u8))> =
            wins.iter().filter_map(|(e, w, n)| w.list_entry(n).map(|(name, _, at)| (e, name.to_string(), at))).collect();
        if entries.is_empty() {
            return;
        }
        entries.sort_by_key(|x| x.2);
        let f = fonts.regular(13.0);
        commands.entity(list).with_children(|d| {
            for (e, name, _) in entries {
                d.spawn((
                    WinLine(e),
                    Hovered::default(),
                    MenuLine,
                    Node {
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::SpaceBetween,
                        column_gap: Val::Px(24.0),
                        padding: UiRect::axes(Val::Px(8.0), Val::Px(2.0)),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                ))
                .with_children(|r| {
                    r.spawn((Text::new(name), f.clone(), TextColor(crate::ui::fg())));
                    r.spawn((WinLineState, Text::new(""), f.clone(), TextColor(crate::ui::dim())));
                })
                .observe(move |mut ev: On<PointerClick>, mut wins: Query<(&mut Win, &Node)>| {
                    // The menu stays open, so several can be switched.
                    ev.propagate(false);
                    if let Ok((mut w, n)) = wins.get_mut(e) {
                        let show = !w.shown(n);
                        w.set_shown(show, n);
                    }
                });
            }
        });
        return;
    }
    if open.0.is_none() {
        return;
    }
    for (line, children) in &lines {
        let Ok((_, w, n)) = wins.get(line.0) else { continue };
        let shown = w.shown(n);
        let (label, colour) = if shown { ("shown", crate::ui::bright()) } else { ("hidden", crate::ui::dim()) };
        for c in children {
            if let Ok((mut t, mut col)) = states.get_mut(*c) {
                if t.0 != label {
                    t.0 = label.to_string();
                }
                if col.0 != colour {
                    col.0 = colour;
                }
            }
        }
    }
}

/// A time control on the bar.
#[derive(Component)]
struct TimeButton(Action);

fn time_label(a: Action, paused: bool) -> &'static str {
    match a {
        Action::Pause if paused => "run",
        Action::Pause => "pause",
        Action::Slower => "slower",
        _ => "faster",
    }
}

/// The pause button says what it will do.
fn time_buttons(latest: Res<crate::ui::Latest>, buttons: Query<(&TimeButton, &Children)>, mut texts: Query<&mut Text>) {
    let paused = latest.0.as_ref().is_some_and(|f| f.paused);
    for (b, children) in &buttons {
        let want = time_label(b.0, paused);
        for c in children {
            if let Ok(mut t) = texts.get_mut(*c)
                && t.0 != want
            {
                t.0 = want.to_string();
            }
        }
    }
}

#[derive(Component)]
struct MenuLine;

/// With a menu open, pointing at another title opens that one.
fn switch_on_hover(mut open: ResMut<OpenMenu>, titles: Query<(&MenuTitle, &Hovered)>, lines: Query<&Hovered, With<MenuLine>>) {
    if open.0.is_none() || lines.iter().any(|h| h.get()) {
        return;
    }
    // A title's `Hovered` includes its dropdown; take the title whose own
    // dropdown isn't the one being pointed into.
    if let Some((t, _)) = titles.iter().find(|(t, h)| h.get() && Some(t.0) != open.0) {
        open.0 = Some(t.0);
    }
}

/// A press anywhere but the menus, or Esc, closes the open menu.
fn menu_close(
    mut open: ResMut<OpenMenu>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    titles: Query<&Hovered, With<MenuTitle>>,
) {
    if open.0.is_none() {
        return;
    }
    if buttons.get_just_pressed().next().is_some() && !titles.iter().any(|h| h.get()) {
        open.0 = None;
    }
    if crate::input::keys::just(Action::Close, &keys) {
        open.0 = None;
        crate::input::keys::consume(Action::Close, &mut keys);
    }
}

/// Show the open dropdown, light its title, and light the line under the
/// pointer.
#[allow(clippy::type_complexity)]
fn show(
    open: Res<OpenMenu>,
    mut drops: Query<(&Dropdown, &mut Node)>,
    mut titles: Query<(&MenuTitle, &mut BackgroundColor), Without<MenuLine>>,
    mut lines: Query<(&Hovered, &mut BackgroundColor), With<MenuLine>>,
) {
    let lit = crate::ui::line();
    for (d, mut n) in &mut drops {
        let want = if open.0 == Some(d.0) { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
    }
    for (t, mut bg) in &mut titles {
        let want = if open.0 == Some(t.0) { lit } else { Color::NONE };
        if bg.0 != want {
            bg.0 = want;
        }
    }
    for (h, mut bg) in &mut lines {
        let want = if h.get() { lit } else { Color::NONE };
        if bg.0 != want {
            bg.0 = want;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_menus_parse() {
        let m = menus();
        assert!(m.iter().any(|m| m.title == "Planet"));
        // Lowering a knob is a Shift item with its own label.
        let knobs = m.iter().find(|m| m.title == "Knobs").unwrap();
        assert!(knobs.items.iter().any(|i| matches!(i, Item::Do { action: Action::KnobCo2, shift: true, label } if label == "CO2 down")));
    }

    #[test]
    fn every_action_is_placed() {
        let ok = include_str!("../../assets/menus.toml");
        let dropped = ok.replace("items = [\"tree\", \"search\"]", "items = [\"tree\"]");
        assert!(parse(&dropped).unwrap_err().contains("\"search\" is in no menu"));
        let unknown = ok.replace("items = [\"help\"]", "items = [\"helpp\"]");
        assert!(parse(&unknown).unwrap_err().contains("unknown action"));
        let both = ok.replace("\"close\", \"open_scenario\",", "\"close\", \"open_scenario\", \"help\",");
        assert!(parse(&both).unwrap_err().contains("in a menu and in not_in_menus"));
    }
}
