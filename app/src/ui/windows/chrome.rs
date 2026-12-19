//! Window chrome: title bars (−, pin, ×), drag/resize handles, resize grips,
//! scrollable bodies, and pointer/cursor grab state.

use bevy::picking::events::{PointerClick, PointerDrag, PointerDragEnd, PointerDragStart};
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::window::{CursorIcon, PrimaryWindow, SystemCursorIcon};

use super::{MIN_SIZE, PINNED, TitleBar, UiGrab, Win, WinBody, WinDrag};

/// The window that `e` belongs to.
fn window_of(mut e: Entity, wins: &Query<&mut Win>, parents: &Query<&ChildOf>) -> Option<Entity> {
    for _ in 0..8 {
        if wins.contains(e) {
            return Some(e);
        }
        e = parents.get(e).ok()?.parent();
    }
    None
}

fn on_drag_start(ev: On<PointerDragStart>, mut drag: ResMut<WinDrag>, mut wins: Query<&mut Win>, parents: Query<&ChildOf>) {
    if ev.button != PointerButton::Primary || drag.win.is_some() {
        return;
    }
    let Some(w) = window_of(ev.event_target(), &wins, &parents) else { return };
    let stamp = drag.tick();
    let Ok(mut win) = wins.get_mut(w) else { return };
    let Some(at) = win.at else { return };
    win.focus = stamp;
    drag.win = Some(w);
    drag.from = at;
}

fn on_drag(ev: On<PointerDrag>, drag: Res<WinDrag>, mut wins: Query<&mut Win>) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Some(w) = drag.win else { return };
    if let Ok(mut win) = wins.get_mut(w) {
        win.placed = Some(drag.from + ev.distance);
    }
}

fn on_drag_end(ev: On<PointerDragEnd>, mut drag: ResMut<WinDrag>, mut wins: Query<&mut Win>) {
    if ev.button != PointerButton::Primary {
        return;
    }
    // Where it landed is where it stays (not the raw pointer position,
    // which may sit over another window).
    if let Some(w) = drag.win.take()
        && let Ok(mut win) = wins.get_mut(w)
        && let Some(at) = win.at
    {
        win.placed = Some(at);
    }
}

/// A click on a title puts its window first in line (and unrolls it if
/// there's room); a double-click sends it home.
fn on_title_click(ev: On<PointerClick>, mut drag: ResMut<WinDrag>, mut wins: Query<&mut Win>, parents: Query<&ChildOf>) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Some(w) = window_of(ev.event_target(), &wins, &parents) else { return };
    let stamp = drag.tick();
    if let Ok(mut win) = wins.get_mut(w) {
        win.focus = stamp;
        // A click on a rolled-up title opens the window; some have no + button.
        win.shade = false;
        if ev.count >= 2 {
            win.placed = None;
            win.size = None;
        }
    }
}

/// Make `e` a drag handle for its window.
pub(crate) fn handle(e: &mut EntityCommands) {
    e.insert(TitleBar).observe(on_drag_start).observe(on_drag).observe(on_drag_end).observe(on_title_click);
}

/// A title bar with the window chrome (−, pin, ×) at its right.
pub(crate) fn title_bar<'a>(p: &'a mut ChildSpawnerCommands, title: &str, font: TextFont, colour: Color) -> EntityCommands<'a> {
    let mut row = plain_title_bar(p, title, font.clone(), colour);
    row.with_children(|r| {
        r.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(4.0), ..default() }).with_children(|c| {
            for which in [Chrome::Roll, Chrome::Pin, Chrome::Close] {
                c.spawn((which, Hovered::default(), Node { padding: UiRect::horizontal(Val::Px(4.0)), ..default() }))
                    .with_children(|b| {
                        b.spawn((Text::new(""), font.clone(), TextColor(crate::ui::dim())));
                    })
                    .observe(move |mut ev: On<PointerClick>, mut wins: Query<&mut Win>, parents: Query<&ChildOf>| {
                        if ev.button != PointerButton::Primary {
                            return;
                        }
                        ev.propagate(false);
                        let Some(w) = window_of(ev.event_target(), &wins, &parents) else { return };
                        let Ok(mut win) = wins.get_mut(w) else { return };
                        match which {
                            Chrome::Roll => win.shade = !win.shade,
                            Chrome::Pin => win.pinned = !win.pinned,
                            Chrome::Close => {
                                // × closes a pinned window too, and unpins it
                                // (its key alone wouldn't hide it).
                                win.pinned = false;
                                if let (Some(a), Ok(mut p)) = (win.toggle, PINNED.lock()) {
                                    p.retain(|x| *x != a);
                                }
                                // With Shift: a toggle that cycles (Tab: rows,
                                // clades, off) closes at once.
                                match win.toggle {
                                    Some(a) => crate::input::keys::press(a, true),
                                    None => win.shut = true,
                                }
                            }
                        }
                    });
            }
        });
    });
    row
}

// ------------------------------------------------------------- resizing

/// The resize grip in a resizable window's bottom-right corner.
#[derive(Component)]
pub(super) struct Grip;

const GRIP_PX: f32 = 11.0;

/// A grip for each new resizable window.
pub(super) fn add_grips(mut commands: Commands, wins: Query<(Entity, &Win), Added<Win>>) {
    for (e, win) in &wins {
        if !win.resizable {
            continue;
        }
        commands.entity(e).with_children(|p| {
            p.spawn((
                Grip,
                crate::ui::status::Hint("drag: resize   double-click: its own size".into()),
                Node {
                    position_type: PositionType::Absolute,
                    right: Val::Px(2.0),
                    bottom: Val::Px(2.0),
                    width: Val::Px(GRIP_PX),
                    height: Val::Px(GRIP_PX),
                    border: UiRect { right: Val::Px(2.0), bottom: Val::Px(2.0), ..default() },
                    ..default()
                },
                BorderColor::all(crate::ui::dim()),
            ))
            .observe(on_grip_start)
            .observe(on_grip_drag)
            .observe(on_grip_end)
            .observe(on_grip_click);
        });
    }
}

pub(super) fn grip_colours(mut grips: Query<(&Hovered, &mut BorderColor), With<Grip>>, drag: Res<WinDrag>) {
    for (h, mut b) in &mut grips {
        let want = BorderColor::all(if h.get() || drag.sizing.is_some() { crate::ui::bright() } else { crate::ui::dim() });
        if *b != want {
            *b = want;
        }
    }
}

fn on_grip_start(mut ev: On<PointerDragStart>, mut drag: ResMut<WinDrag>, mut wins: Query<&mut Win>, parents: Query<&ChildOf>) {
    if ev.button != PointerButton::Primary {
        return;
    }
    ev.propagate(false);
    let Some(w) = window_of(ev.event_target(), &wins, &parents) else { return };
    let stamp = drag.tick();
    let Ok(mut win) = wins.get_mut(w) else { return };
    let Some(at) = win.at else { return };
    // It stays where it is and the others make room.
    win.placed = Some(at);
    win.focus = stamp;
    drag.sizing = Some(w);
    drag.size_from = win.size.unwrap_or(win.full);
}

fn on_grip_drag(mut ev: On<PointerDrag>, drag: Res<WinDrag>, mut wins: Query<&mut Win>) {
    if ev.button != PointerButton::Primary {
        return;
    }
    ev.propagate(false);
    let Some(w) = drag.sizing else { return };
    if let Ok(mut win) = wins.get_mut(w) {
        win.size = Some((drag.size_from + ev.distance).max(MIN_SIZE));
    }
}

fn on_grip_end(mut ev: On<PointerDragEnd>, mut drag: ResMut<WinDrag>) {
    if ev.button == PointerButton::Primary {
        ev.propagate(false);
        drag.sizing = None;
    }
}

/// A double-click on the grip gives the window its own size back.
fn on_grip_click(mut ev: On<PointerClick>, mut wins: Query<&mut Win>, parents: Query<&ChildOf>) {
    ev.propagate(false);
    if ev.button != PointerButton::Primary || ev.count < 2 {
        return;
    }
    if let Some(w) = window_of(ev.event_target(), &wins, &parents)
        && let Ok(mut win) = wins.get_mut(w)
    {
        win.size = None;
    }
}

/// Window bodies shrink to the window's height and scroll.
pub(super) fn hook_bodies(mut commands: Commands, mut bodies: Query<(Entity, &mut Node), Added<WinBody>>) {
    for (e, mut n) in &mut bodies {
        n.min_height = Val::Px(0.0);
        n.overflow = Overflow::scroll_y();
        commands.entity(e).insert(ScrollPosition::default()).observe(scroll_body);
    }
}

fn scroll_body(mut ev: On<bevy::picking::events::PointerScroll>, mut body: Query<(&mut ScrollPosition, &ComputedNode), With<WinBody>>) {
    let Ok((mut pos, node)) = body.get_mut(ev.event_target()) else { return };
    let max = ((node.content_size().y - node.size().y) * node.inverse_scale_factor()).max(0.0);
    if max <= 0.0 {
        return;
    }
    ev.propagate(false);
    let px = match ev.unit {
        bevy::input::mouse::MouseScrollUnit::Line => ev.y * 3.0 * 17.0,
        bevy::input::mouse::MouseScrollUnit::Pixel => ev.y,
    };
    pos.y = (pos.y - px).clamp(0.0, max);
}

/// A title-bar button.
#[derive(Component, Clone, Copy, PartialEq)]
pub(super) enum Chrome {
    Roll,
    Pin,
    Close,
}

/// The chrome buttons' labels: − or +, pin lit when pinned, ×.
pub(super) fn chrome_labels(
    buttons: Query<(Entity, &Chrome, &Hovered, &Children)>,
    wins: Query<&Win>,
    parents: Query<&ChildOf>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
) {
    for (e, which, hovered, kids) in &buttons {
        let mut w = e;
        let mut win = None;
        for _ in 0..8 {
            if let Ok(x) = wins.get(w) {
                win = Some(x);
                break;
            }
            let Ok(p) = parents.get(w) else { break };
            w = p.parent();
        }
        let Some(win) = win else { continue };
        let (label, lit) = match which {
            Chrome::Roll => (if win.shade { "+" } else { "−" }, false),
            Chrome::Pin => ("pin", win.pinned),
            Chrome::Close => ("×", false),
        };
        let colour = if lit || hovered.get() { crate::ui::bright() } else { crate::ui::dim() };
        for k in kids {
            if let Ok((mut t, mut c)) = texts.get_mut(*k) {
                if t.0 != label {
                    t.0 = label.to_string();
                }
                if c.0 != colour {
                    c.0 = colour;
                }
            }
        }
    }
}

/// A title bar without chrome (the field guide has its own buttons). Add
/// buttons to the returned row.
pub(crate) fn plain_title_bar<'a>(p: &'a mut ChildSpawnerCommands, title: &str, font: TextFont, colour: Color) -> EntityCommands<'a> {
    let mut row = p.spawn(Node {
        width: Val::Percent(100.0),
        flex_direction: FlexDirection::Row,
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        column_gap: Val::Px(10.0),
        ..default()
    });
    row.with_children(|r| {
        r.spawn((Text::new(title.to_string()), font, TextColor(colour)));
    });
    handle(&mut row);
    row
}

pub(super) fn track_grab(
    buttons: Res<ButtonInput<MouseButton>>,
    wins: Query<(&Hovered, &Node), With<Win>>,
    drag: Res<WinDrag>,
    mut grab: ResMut<UiGrab>,
) {
    let over = wins.iter().any(|(h, n)| n.display != Display::None && h.get());
    grab.hovering = over || drag.win.is_some();
    if buttons.just_pressed(MouseButton::Left) {
        grab.pressed = over;
    }
    if !buttons.pressed(MouseButton::Left) {
        grab.pressed = false;
    }
}

/// A grab hand over title bars, a closed one while dragging.
pub(super) fn title_cursor(
    mut commands: Commands,
    titles: Query<&Hovered, With<TitleBar>>,
    drag: Res<WinDrag>,
    window: Query<Entity, With<PrimaryWindow>>,
    mut shown: Local<Option<SystemCursorIcon>>,
) {
    let want = if drag.win.is_some() {
        Some(SystemCursorIcon::Grabbing)
    } else if titles.iter().any(|h| h.get()) {
        Some(SystemCursorIcon::Grab)
    } else {
        None
    };
    if *shown == want {
        return;
    }
    *shown = want;
    let Ok(w) = window.single() else { return };
    commands.entity(w).insert(CursorIcon::System(want.unwrap_or(SystemCursorIcon::Default)));
}
