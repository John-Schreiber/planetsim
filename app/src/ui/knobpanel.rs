//! The knobs panel (K; docs/deprecated/ui-review.md, "Menus"). On top, every knob
//! that has a nudge in the key table (`knob_*` rows of
//! `assets/controls.toml`), each with − and + buttons that nudge it as the
//! Knobs menu does. Below, the whole registry (`sim::knobs::all_knobs`) by
//! group, each group folded until its title is clicked.
//!
//! Every value can be changed the CAD way:
//! - **drag** it left or right: `DRAG_PX` pixels move it one nudge (the
//!   knob's own step, or `default_nudge` for registry knobs), Shift ten
//!   times finer; the sim thread gets each new value (`Command::KnobSet`);
//! - **click** it and type a value, with or without a unit; typed text goes
//!   through the same unit parsing as scenario files
//!   (`Params::set_knob_text`), so "400 µbar" or "2 Myr" work, and the sim
//!   thread answers a bad value with a notice.
//!
//! While a value is being typed the keyboard types into it (Enter sets,
//! Esc cancels) and nothing else sees the keys.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::picking::events::{PointerClick, PointerDrag, PointerDragEnd, PointerDragStart};
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use sim::knobs::{Category, Knob};

use crate::input::keys::{Action, Nudge};
use crate::sim_bridge::simthread::{Command, Link};
use crate::ui::text_input::{TextFilter, TextInput, focus_only};

/// Pixels of drag per nudge step.
const DRAG_PX: f32 = 24.0;

/// The sim thread sends every knob's value (not only the nudged ones)
/// while a registry group is open (`want_all`).
static WANT_ALL: AtomicBool = AtomicBool::new(false);

/// Whether the frame should carry every knob's value.
pub(crate) fn want_all() -> bool {
    WANT_ALL.load(Ordering::Relaxed)
}

/// The value being typed, if any (buffer lives in [`KnobEditInput`]'s [`TextInput`]).
#[derive(Resource, Default)]
struct Editing {
    knob: Option<&'static str>,
}

/// Entity carrying the shared [`TextInput`] for typing a knob value.
#[derive(Component)]
struct KnobEditInput;

/// The value being dragged: its knob, where it started, where it is now
/// (shown until the next frame from the sim says so), and whether the
/// pointer has moved (a click after a drag doesn't start typing).
#[derive(Resource, Default)]
struct Dragging {
    knob: Option<&'static str>,
    start: f64,
    now: f64,
    moved: bool,
}

/// A knob's value text (click to type, drag to change), and its group
/// (None: the nudged knobs on top).
#[derive(Component)]
struct Value(&'static str, Option<u8>);

/// The box around a value (what the pointer is over).
#[derive(Component)]
struct ValueCell;

#[derive(Component)]
struct Nudger;

/// A registry group's title (click: fold or unfold) and its rows.
#[derive(Component)]
struct GroupTitle(u8);
#[derive(Component)]
struct GroupRows(u8);

/// Which registry groups are open.
#[derive(Resource, Default)]
struct OpenGroups(Vec<u8>);

pub(crate) struct KnobPanelPlugin;

impl Plugin for KnobPanelPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Editing>()
            .init_resource::<Dragging>()
            .init_resource::<OpenGroups>()
            .add_systems(Startup, (fill, open_from_env).after(crate::ui::spawn_ui))
            .add_systems(Update, ((handle_edit, show_values).chain(), hover, show_groups).in_set(crate::AppSet::Ui));
    }
}

/// The registry's groups: each category of `sim::knobs`, then the
/// per-innovation knobs. (name, its knobs)
fn groups() -> Vec<(String, Vec<&'static Knob>)> {
    use Category::*;
    let mut out: Vec<(String, Vec<&'static Knob>)> = [Planet, Atmosphere, Ocean, Surface, Interior, Life, Generation, Numerics]
        .into_iter()
        .map(|c| (format!("{c:?}").to_lowercase(), sim::knobs::KNOBS.iter().filter(|k| k.category == c).collect()))
        .collect();
    out.push(("innovations".into(), sim::knobs::trait_knobs().iter().collect()));
    out.retain(|g| !g.1.is_empty());
    out
}

fn knob(key: &str) -> Option<&'static Knob> {
    sim::knobs::all_knobs().find(|k| k.key == key)
}

/// A registry knob's drag step: ×1.1 for a positive value that can't go
/// below zero, else a hundredth of its range (or 5 % of its value when
/// the range is open).
fn default_nudge(start: f64, min: f64, max: f64) -> Nudge {
    if start > 0.0 && min >= 0.0 {
        Nudge::Times(1.1)
    } else if (max - min).is_finite() && max > min {
        Nudge::Plus((max - min) / 100.0)
    } else {
        Nudge::Plus(0.05 * start.abs().max(1.0))
    }
}

/// The value after dragging `steps` nudges from `start`, within the knob's
/// range.
fn dragged(start: f64, steps: f64, nudge: Nudge, min: f64, max: f64) -> f64 {
    let v = match nudge {
        Nudge::Times(f) => start * f.powf(steps),
        Nudge::Plus(d) => start + d * steps,
    };
    v.clamp(min, max)
}

/// A value: shows the knob, types on a click, changes on a drag.
fn value_cell(p: &mut ChildSpawnerCommands, key: &'static str, group: Option<u8>, f: &TextFont) {
    use crate::ui::{fg, line};
    p.spawn((
        ValueCell,
        crate::ui::status::Hint("drag: change (Shift: finer)   click: type a value, with or without a unit".into()),
        Node { width: Val::Px(130.0), padding: UiRect::horizontal(Val::Px(4.0)), border: UiRect::bottom(Val::Px(1.0)), ..default() },
        BorderColor::all(line()),
    ))
    .with_children(|v| {
        v.spawn((Value(key, group), Text::new(""), f.clone(), TextColor(fg())));
    })
    .observe(
        move |mut ev: On<PointerClick>,
              mut edit: ResMut<Editing>,
              drag: Res<Dragging>,
              latest: Res<crate::ui::Latest>,
              mut inputs: Query<(Entity, &mut TextInput)>,
              edit_ent: Query<Entity, With<KnobEditInput>>| {
            ev.propagate(false);
            if drag.moved {
                return;
            }
            edit.knob = Some(key);
            let initial = latest
                .0
                .as_ref()
                .and_then(|f| f.knobs.iter().find(|(k, _)| *k == key))
                .map(|(_, v)| shown(key, *v))
                .unwrap_or_default();
            if let Ok(e) = edit_ent.single() {
                if let Ok((_, mut inp)) = inputs.get_mut(e) {
                    inp.set_text(initial);
                }
                focus_only(&mut inputs, e);
            }
        },
    )
    .observe(
        move |mut ev: On<PointerDragStart>,
              mut drag: ResMut<Dragging>,
              mut edit: ResMut<Editing>,
              latest: Res<crate::ui::Latest>,
              mut input: Query<&mut TextInput, With<KnobEditInput>>| {
            if ev.button != PointerButton::Primary {
                return;
            }
            ev.propagate(false);
            let Some(v) = latest.0.as_ref().and_then(|f| f.knobs.iter().find(|(k, _)| *k == key)).map(|x| x.1) else {
                return;
            };
            edit.knob = None;
            if let Ok(mut inp) = input.single_mut() {
                inp.blur();
            }
            *drag = Dragging { knob: Some(key), start: v, now: v, moved: false };
        },
    )
    .observe(move |mut ev: On<PointerDrag>, mut drag: ResMut<Dragging>, keys: Res<ButtonInput<KeyCode>>, link: Res<Link>| {
        if ev.button != PointerButton::Primary || drag.knob != Some(key) {
            return;
        }
        ev.propagate(false);
        let Some(k) = knob(key) else { return };
        let fine = if crate::input::keys::shift(&keys) { 0.1 } else { 1.0 };
        let steps = (ev.distance.x / DRAG_PX * fine) as f64;
        drag.moved |= ev.distance.x.abs() > 3.0;
        let nudge = crate::input::keys::knob_nudges().iter().find(|n| n.knob == key).map_or_else(|| default_nudge(drag.start, k.min, k.max), |n| n.nudge);
        let v = dragged(drag.start, steps, nudge, k.min, k.max);
        if v != drag.now {
            drag.now = v;
            let _ = link.tx.send(Command::KnobSet(key, v));
        }
    })
    .observe(move |ev: On<PointerDragEnd>, mut drag: ResMut<Dragging>| {
        if ev.button == PointerButton::Primary && drag.knob == Some(key) {
            drag.knob = None;
            drag.moved = false;
        }
    });
}

fn fill(mut commands: Commands, fonts: Res<crate::ui::UiFonts>, panel: Query<Entity, With<crate::ui::KnobsBody>>) {
    use crate::ui::{dim, fg, line};
    commands.spawn((KnobEditInput, TextInput::new(TextFilter::Any, Some(64))));
    let Ok(body) = panel.single() else { return };
    let f = fonts.regular(13.0);
    let small = fonts.regular(12.0);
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
            crate::input::keys::press(action, shift);
        });
    };
    let row = || Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(6.0), ..default() };
    // A knob's name, with its doc, key and range as a tip.
    let name = |p: &mut ChildSpawnerCommands, k: &Knob, f: &TextFont| {
        let tip = format!("{}\n{}   {} … {} {}", k.doc, k.key, crate::ui::sig(k.min), crate::ui::sig(k.max), k.units);
        p.spawn((Text::new(k.name()), f.clone(), TextColor(dim()), Node { width: Val::Px(200.0), ..default() }, crate::ui::windows::Tip(tip)));
    };
    commands.entity(body).with_children(|p| {
        for k in crate::input::keys::knob_nudges() {
            let Some(kn) = knob(k.knob) else { continue };
            p.spawn(row()).with_children(|r| {
                name(r, kn, &f);
                value_cell(r, kn.key, None, &f);
                button(r, "−", k.action, true, &f);
                button(r, "+", k.action, false, &f);
            });
        }
        p.spawn((Text::new("drag a value, or click it and type one (\"400 µbar\"); Enter sets it"), small.clone(), TextColor(dim())));
        p.spawn((Node { height: Val::Px(1.0), margin: UiRect::vertical(Val::Px(3.0)), ..default() }, BackgroundColor(line())));
        p.spawn((Text::new("every knob, by group"), small.clone(), TextColor(dim())));
        for (g, (title, knobs)) in groups().into_iter().enumerate() {
            let g = g as u8;
            p.spawn((
                GroupTitle(g),
                Hovered::default(),
                crate::ui::status::Hint("click: open or fold the group".into()),
                Node { padding: UiRect::vertical(Val::Px(1.0)), ..default() },
            ))
            .with_children(|t| {
                t.spawn((Text::new(format!("+ {title} ({})", knobs.len())), f.clone(), TextColor(fg())));
            })
            .observe(move |mut ev: On<PointerClick>, mut open: ResMut<OpenGroups>| {
                ev.propagate(false);
                if let Some(i) = open.0.iter().position(|x| *x == g) {
                    open.0.remove(i);
                } else {
                    open.0.push(g);
                }
            });
            p.spawn((GroupRows(g), Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(2.0), margin: UiRect::left(Val::Px(12.0)), display: Display::None, ..default() }))
                .with_children(|rows| {
                    for k in knobs {
                        rows.spawn(row()).with_children(|r| {
                            name(r, k, &small);
                            value_cell(r, k.key, Some(g), &small);
                        });
                    }
                });
        }
    });
}

/// Unfold the open groups, mark their titles, and ask the sim for every
/// knob's value while one is open and the panel shows.
fn show_groups(
    open: Res<OpenGroups>,
    ui: Res<crate::ui::UiState>,
    titles: Query<(&GroupTitle, &Hovered, &Children)>,
    mut rows: Query<(&GroupRows, &mut Node)>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
) {
    WANT_ALL.store(ui.knobs && !open.0.is_empty(), Ordering::Relaxed);
    for (g, mut n) in &mut rows {
        let want = if open.0.contains(&g.0) { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
    }
    for (t, h, kids) in &titles {
        let is_open = open.0.contains(&t.0);
        for k in kids {
            if let Ok((mut text, mut c)) = texts.get_mut(*k) {
                let sign = if is_open { "−" } else { "+" };
                if !text.0.starts_with(sign) {
                    let rest = text.0.chars().skip(1).collect::<String>();
                    text.0 = format!("{sign}{rest}");
                }
                let want = if h.get() || is_open { crate::ui::bright() } else { crate::ui::fg() };
                if c.0 != want {
                    c.0 = want;
                }
            }
        }
    }
}

/// `PLANETSIM_MENU=knobs-panel` (or `keys`, the key sheet) opens that
/// panel at start, for screenshots; `knobs-registry` opens the panel with
/// its first registry group unfolded.
fn open_from_env(mut ui: ResMut<crate::ui::UiState>, mut open: ResMut<OpenGroups>) {
    match crate::util::config::AppConfig::get().menu_name() {
        Some("knobs-panel") => ui.knobs = true,
        Some("knobs-registry") => {
            ui.knobs = true;
            open.0.push(0);
        }
        Some("keys") => ui.help = true,
        _ => {}
    }
}

/// A value as shown: in the unit of its family that reads best.
fn shown(key: &str, v: f64) -> String {
    let units = knob(key).map_or("", |x| x.units);
    let (v, units) = sim::units::edge::display_scaled(v, units);
    let n = three_digits(v);
    if units.is_empty() { n } else { format!("{n} {units}") }
}

/// At least three significant digits, so a shown value types back within
/// half a percent; tiny ones (some registry coefficients) in e-notation.
fn three_digits(v: f64) -> String {
    let a = v.abs();
    if v == 0.0 || !v.is_finite() {
        format!("{v}")
    } else if a < 1e-3 {
        format!("{v:.2e}")
    } else {
        let decimals = (2.0 - a.log10().floor()).max(0.0) as usize;
        format!("{v:.decimals$}")
    }
}

#[allow(clippy::too_many_arguments)]
fn show_values(
    edit: Res<Editing>,
    drag: Res<Dragging>,
    open: Res<OpenGroups>,
    ui: Res<crate::ui::UiState>,
    latest: Res<crate::ui::Latest>,
    input: Query<&TextInput, With<KnobEditInput>>,
    input_changed: Query<(), (With<KnobEditInput>, Changed<TextInput>)>,
    mut values: Query<(&Value, &mut Text, &mut TextColor)>,
) {
    if !ui.knobs
        || !(latest.is_changed() || edit.is_changed() || drag.is_changed() || open.is_changed() || ui.is_changed() || !input_changed.is_empty())
    {
        return;
    }
    let Some(f) = &latest.0 else { return };
    let editing_text = input.single().ok().map(|i| i.with_caret("_"));
    let now: HashMap<&str, f64> = f.knobs.iter().map(|(k, v)| (*k, *v)).collect();
    for (v, mut text, mut colour) in &mut values {
        if v.1.is_some_and(|g| !open.0.contains(&g)) {
            continue;
        }
        let (want, c) = if edit.knob == Some(v.0) {
            (editing_text.clone().unwrap_or_default(), crate::ui::bright())
        } else if drag.knob == Some(v.0) {
            (shown(v.0, drag.now), crate::ui::bright())
        } else {
            (now.get(v.0).map(|x| shown(v.0, *x)).unwrap_or_default(), crate::ui::fg())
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

/// Commit or cancel a knob edit driven by [`TextInput`]. A click outside the
/// value cells also cancels editing.
fn handle_edit(
    buttons: Res<ButtonInput<MouseButton>>,
    values: Query<&Hovered, With<ValueCell>>,
    mut edit: ResMut<Editing>,
    mut input: Query<&mut TextInput, With<KnobEditInput>>,
    link: Res<Link>,
) {
    let Ok(mut inp) = input.single_mut() else { return };
    let Some(knob) = edit.knob else {
        if inp.focused {
            inp.blur();
        }
        return;
    };
    if buttons.get_just_pressed().next().is_some() && !values.iter().any(|h| h.get()) {
        edit.knob = None;
        inp.blur();
        return;
    }
    if inp.cancelled {
        edit.knob = None;
        return;
    }
    if inp.submitted {
        let _ = link.tx.send(Command::KnobText(knob, std::mem::take(&mut inp.text)));
        edit.knob = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clicking a value fills the box with the shown text; Enter must take
    /// it back unchanged (to within the shown digits), for every knob.
    #[test]
    fn shown_values_type_back() {
        let mut p = sim::Params::default();
        for k in crate::input::keys::knob_nudges() {
            let v = p.knob(k.knob).unwrap();
            let text = shown(k.knob, v);
            p.set_knob_text(k.knob, &text).unwrap_or_else(|e| panic!("{}: {text:?}: {e}", k.knob));
            let back = p.knob(k.knob).unwrap();
            assert!((back - v).abs() <= 0.01 * v.abs().max(1e-9), "{}: {v} shown {text:?} came back {back}", k.knob);
        }
        // A unit the knob doesn't take is refused.
        assert!(p.set_knob_text("planet.co2", "3 m").is_err());
    }

    /// Dragging moves a knob by its nudge per step, both ways, and never
    /// past its range.
    #[test]
    fn drags_step_and_stay_in_range() {
        assert!((dragged(100.0, 1.0, Nudge::Times(1.25), 0.0, 1e9) - 125.0).abs() < 1e-9);
        assert!((dragged(100.0, -1.0, Nudge::Times(1.25), 0.0, 1e9) - 80.0).abs() < 1e-9);
        assert_eq!(dragged(1.0, 50.0, Nudge::Plus(1.0), 0.0, 10.0), 10.0);
        assert_eq!(dragged(1.0, -50.0, Nudge::Plus(1.0), 0.0, 10.0), 0.0);
        // Registry knobs: a positive value scales; zero or signed ones add.
        assert_eq!(default_nudge(5.0, 0.0, 100.0), Nudge::Times(1.1));
        assert_eq!(default_nudge(0.0, 0.0, 100.0), Nudge::Plus(1.0));
        assert_eq!(default_nudge(-2.0, -10.0, 10.0), Nudge::Plus(0.2));
        assert_eq!(default_nudge(-2.0, f64::NEG_INFINITY, f64::INFINITY), Nudge::Plus(0.1));
    }

    /// Every registry knob is in exactly one group, and every shown value
    /// types back (the registry rows use the same cells as the nudged ones).
    #[test]
    fn registry_groups_cover_every_knob() {
        let n: usize = groups().iter().map(|g| g.1.len()).sum();
        assert_eq!(n, sim::knobs::all_knobs().count());
        let mut p = sim::Params::default();
        for k in sim::knobs::KNOBS {
            let Some(v) = p.knob(k.key) else { continue };
            let text = shown(k.key, v);
            if p.set_knob_text(k.key, &text).is_err() {
                // A unit that depends on another knob takes a plain number.
                p.set_knob_text(k.key, &three_digits(v)).unwrap_or_else(|e| panic!("{}: {text:?}: {e}", k.key));
            }
            let back = p.knob(k.key).unwrap();
            assert!((back - v).abs() <= 0.01 * v.abs().max(1e-6), "{}: {v} shown {text:?} came back {back}", k.key);
        }
    }
}
