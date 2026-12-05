//! The knobs panel (K; docs/ui-review.md, "Menus"): every knob that has a
//! nudge in the key table (`knob_*` rows of `assets/controls.toml`), each
//! with − and + buttons that nudge it as the Knobs menu does, and a value
//! you can click and type. Typed text goes through the same unit parsing
//! as scenario files (`Params::set_knob_text`), so "400 µbar" or "2 Myr"
//! work; the sim thread answers a bad value with a notice.
//!
//! While a value is being typed the keyboard types into it (Enter sets,
//! Esc cancels) and nothing else sees the keys.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use crate::keys::Action;
use crate::simthread::{Command, Link};

/// The value being typed, if any.
#[derive(Resource, Default)]
struct Editing {
    knob: Option<&'static str>,
    text: String,
}

/// A knob's value text (click to type).
#[derive(Component)]
struct Value(&'static str);

#[derive(Component)]
struct Nudger;

pub(crate) struct KnobPanelPlugin;

impl Plugin for KnobPanelPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Editing>()
            .add_systems(Startup, (fill, open_from_env).after(crate::ui::spawn_ui))
            .add_systems(PreUpdate, type_value.after(bevy::input::InputSystems).before(crate::search::search_keys))
            .add_systems(Update, (show_values, hover));
    }
}

fn fill(mut commands: Commands, fonts: Res<crate::ui::UiFonts>, panel: Query<Entity, With<crate::ui::KnobsBody>>) {
    use crate::ui::{dim, fg, line};
    let Ok(body) = panel.single() else { return };
    let f = TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(13.0), ..default() };
    let button = |p: &mut ChildSpawnerCommands, label: &str, action: Action, shift: bool, f: &TextFont| {
        p.spawn((
            Nudger,
            Hovered::default(),
            Node {
                padding: UiRect::axes(Val::Px(6.0), Val::Px(0.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
                ..default()
            },
            BorderColor::all(line()),
            BackgroundColor(Color::NONE),
        ))
        .with_children(|b| {
            b.spawn((Text::new(label), f.clone(), TextColor(fg())));
        })
        .observe(move |mut ev: On<PointerClick>| {
            ev.propagate(false);
            crate::keys::press(action, shift);
        });
    };
    commands.entity(body).with_children(|p| {
        for k in crate::keys::knob_nudges() {
            let name = sim::knobs::all_knobs().find(|x| x.key == k.knob).map_or_else(|| k.knob.to_string(), |x| x.name());
            p.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(6.0), ..default() }).with_children(|r| {
                r.spawn((Text::new(format!("{name:<16}")), f.clone(), TextColor(dim()), Node { width: Val::Px(150.0), ..default() }));
                let knob = k.knob;
                r.spawn((
                    Hovered::default(),
                    Node { width: Val::Px(120.0), padding: UiRect::horizontal(Val::Px(4.0)), border: UiRect::bottom(Val::Px(1.0)), ..default() },
                    BorderColor::all(line()),
                ))
                .with_children(|v| {
                    v.spawn((Value(knob), Text::new(""), f.clone(), TextColor(fg())));
                })
                .observe(move |mut ev: On<PointerClick>, mut edit: ResMut<Editing>, latest: Res<crate::ui::Latest>| {
                    ev.propagate(false);
                    edit.knob = Some(knob);
                    edit.text = latest.0.as_ref().and_then(|f| f.knobs.iter().find(|(k, _)| *k == knob)).map(|(_, v)| shown(knob, *v)).unwrap_or_default();
                });
                button(r, "−", k.action, true, &f);
                button(r, "+", k.action, false, &f);
            });
        }
        p.spawn((
            Text::new("click a value to type one, with or without a unit (\"400 µbar\"); Enter sets it"),
            f.clone(),
            TextColor(dim()),
        ));
    });
}

/// `PLANETSIM_MENU=knobs-panel` (or `keys`, the key sheet) opens that
/// panel at start, for screenshots.
fn open_from_env(mut ui: ResMut<crate::ui::UiState>) {
    match std::env::var("PLANETSIM_MENU").as_deref() {
        Ok("knobs-panel") => ui.knobs = true,
        Ok("keys") => ui.help = true,
        _ => {}
    }
}

/// A value as shown: in the unit of its family that reads best.
fn shown(knob: &str, v: f64) -> String {
    let units = sim::knobs::all_knobs().find(|x| x.key == knob).map_or("", |x| x.units);
    let (v, units) = sim::units::edge::display_scaled(v, units);
    let n = crate::ui::sig(v);
    if units.is_empty() { n } else { format!("{n} {units}") }
}

fn show_values(edit: Res<Editing>, latest: Res<crate::ui::Latest>, mut values: Query<(&Value, &mut Text, &mut TextColor)>) {
    let Some(f) = &latest.0 else { return };
    for (v, mut text, mut colour) in &mut values {
        let (want, c) = if edit.knob == Some(v.0) {
            (format!("{}_", edit.text), crate::ui::bright())
        } else {
            (f.knobs.iter().find(|(k, _)| *k == v.0).map(|(k, x)| shown(k, *x)).unwrap_or_default(), crate::ui::fg())
        };
        if text.0 != want {
            text.0 = want;
        }
        if colour.0 != c {
            colour.0 = c;
        }
    }
}

fn hover(mut buttons: Query<(&Hovered, &mut BackgroundColor), With<Nudger>>) {
    for (h, mut bg) in &mut buttons {
        let want = if h.get() { crate::ui::line() } else { Color::NONE };
        if bg.0 != want {
            bg.0 = want;
        }
    }
}

/// Typing into a value: Enter sends it to the sim thread, Esc cancels, a
/// click elsewhere cancels. Swallows the keys while typing.
fn type_value(
    mut typed: ResMut<Messages<KeyboardInput>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    values: Query<&Hovered, With<Value>>,
    mut edit: ResMut<Editing>,
    link: Res<Link>,
) {
    let Some(knob) = edit.knob else { return };
    if buttons.get_just_pressed().next().is_some() && !values.iter().any(|h| h.get()) {
        edit.knob = None;
        return;
    }
    let mut send = false;
    for ev in typed.drain() {
        if ev.state != ButtonState::Pressed {
            continue;
        }
        match &ev.logical_key {
            Key::Character(c) => edit.text.extend(c.chars().filter(|c| !c.is_control())),
            Key::Space => edit.text.push(' '),
            Key::Backspace => {
                edit.text.pop();
            }
            Key::Enter => send = true,
            Key::Escape => edit.knob = None,
            _ => {}
        }
    }
    if send {
        let _ = link.tx.send(Command::KnobText(knob, std::mem::take(&mut edit.text)));
        edit.knob = None;
    }
    keys.reset_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clicking a value fills the box with the shown text; Enter must take
    /// it back unchanged (to within the shown digits), for every knob.
    #[test]
    fn shown_values_type_back() {
        let mut p = sim::Params::default();
        for k in crate::keys::knob_nudges() {
            let v = p.knob(k.knob).unwrap();
            let text = shown(k.knob, v);
            p.set_knob_text(k.knob, &text).unwrap_or_else(|e| panic!("{}: {text:?}: {e}", k.knob));
            let back = p.knob(k.knob).unwrap();
            assert!((back - v).abs() <= 0.01 * v.abs().max(1e-9), "{}: {v} shown {text:?} came back {back}", k.knob);
        }
        // A unit the knob doesn't take is refused.
        assert!(p.set_knob_text("planet.co2", "3 m").is_err());
    }
}
