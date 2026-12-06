//! Movable windows that never overlap, and hover tips.
//!
//! Every HUD panel is a `Win`: a top-level node with a home (a dock: the
//! left or right column, the top or bottom bar, a bottom corner, the
//! centre) that the player can override by dragging its title bar
//! (`TitleBar`). Double-clicking a title sends the window home.
//!
//! Each frame `arrange` places the visible windows one at a time:
//!
//! - **Order.** Bars first; then the window the player touched most
//!   recently (opened, clicked or dragged), and so on back; then the rest
//!   in dock order (columns stacked by `order`); the window being dragged
//!   last, so it slides against the others instead of shoving them.
//! - **No overlap.** A window that would overlap one already placed goes to
//!   the free spot nearest its wanted place (`free_spot`). If there is none
//!   anywhere (a small screen), it rolls up to its title bar, like an old
//!   windowshade; it unrolls by itself when room appears, or when the
//!   player clicks its title, which puts it first in line. Only a window
//!   that can't roll up (a bar) or is being dragged may, as a last resort,
//!   overlap, and then as little as possible.
//! - **Feel.** A dragged window snaps to the edges of the others and of the
//!   screen, like a CAD tool; the rest glide to new places instead of
//!   jumping.
//!
//! The side columns start under whatever top bars span them, and the
//! bottom corners above the bottom bars, so homes follow the screen size.
//!
//! A press that starts on a window belongs to the UI: the camera ignores
//! the drag that follows (`UiGrab`), and the wheel over a window scrolls
//! it, not the globe.
//!
//! Where the player puts windows is kept between runs in
//! `saves/windows.txt` (`Places`): each window by its key, measured from
//! the nearer screen edge in each axis, so a window parked in a corner
//! stays there when the screen size changes. Double-clicking a title
//! sends the window home and forgets its place.
//!
//! Chrome (docs/ui-review.md, "Window chrome"): a titled window has three
//! buttons at the right of its title: **−** rolls it up by hand (**+**
//! unrolls), **pin** keeps it placed before every other window so they
//! move around it, and **×** closes it: by its own toggle (`Win::toggle`,
//! the same as its key) or, for panels that are always shown, by shutting
//! it until Window → show closed panels. Window → reset window layout
//! sends every window home and forgets the remembered places.
//!
//! `Tip` puts a hover tip on any node (the field guide's words and links).

use bevy::picking::events::{PointerClick, PointerDrag, PointerDragEnd, PointerDragStart};
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use bevy::window::{CursorIcon, PrimaryWindow, SystemCursorIcon};

/// Space between windows and from the screen edge, logical px.
const GAP: f32 = 6.0;
pub(crate) const EDGE: f32 = 8.0;
/// A dragged window snaps to an edge this close, logical px.
const SNAP: f32 = 10.0;
/// The smallest size a window can be dragged to, logical px.
const MIN_SIZE: Vec2 = Vec2::new(180.0, 90.0);
/// How fast windows glide to a new place, per second.
const GLIDE: f32 = 16.0;
/// Windows first shown this soon after start were there from the start,
/// not opened by the player.
const STARTUP_S: f32 = 2.0;

/// Where a window lives when the player hasn't moved it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Dock {
    /// Top centre, stacked downward.
    Top,
    /// Bottom centre, stacked upward.
    Bottom,
    /// The left column, top down.
    Left,
    /// The right column, top down.
    Right,
    BottomLeft,
    BottomRight,
    /// Centred, under the top bars.
    Centre,
    /// The telemetry strip: left to right along the bottom edge.
    Strip,
}

/// The window layout (`assets/layout.toml`).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layout {
    pub(crate) telemetry_strip: bool,
    pub(crate) life_tab: crate::ui::LifeTab,
    pub(crate) status_line: bool,
    pub(crate) forecast_fans: bool,
}

pub(crate) fn layout() -> &'static Layout {
    static L: std::sync::OnceLock<Layout> = std::sync::OnceLock::new();
    L.get_or_init(|| toml::from_str(include_str!("../../assets/layout.toml")).unwrap_or_else(|e| panic!("assets/layout.toml: {e}")))
}

/// Where a telemetry window lives: in the strip (at `order`) when the
/// layout has one, else its old home.
pub(crate) fn telemetry(order: u8, old: (Dock, u8)) -> (Dock, u8) {
    if layout().telemetry_strip { (Dock::Strip, order) } else { old }
}

/// Where a window the strip displaces lives: `new` with the strip, else
/// its old home.
pub(crate) fn beside_strip(new: (Dock, u8), old: (Dock, u8)) -> (Dock, u8) {
    if layout().telemetry_strip { new } else { old }
}

impl Dock {
    fn group(self) -> u8 {
        match self {
            Dock::Top => 0,
            Dock::Bottom => 1,
            Dock::Left => 2,
            Dock::Right => 3,
            Dock::BottomLeft => 4,
            Dock::BottomRight => 5,
            Dock::Centre => 6,
            Dock::Strip => 7,
        }
    }

    fn is_bar(self) -> bool {
        matches!(self, Dock::Top | Dock::Bottom)
    }
}

/// A window. Its node is positioned by `arrange`; don't set its
/// `left`/`top` elsewhere.
#[derive(Component)]
#[require(Hovered)]
pub(crate) struct Win {
    /// Stable name, for remembering where the player put it.
    pub(crate) key: &'static str,
    pub(crate) dock: Dock,
    /// Order within its dock.
    pub(crate) order: u8,
    /// Where the player put it (top-left, logical px); None: its dock.
    pub(crate) placed: Option<Vec2>,
    /// When the player last touched it (0: never); the latest goes first.
    focus: u32,
    /// Where it is shown now (None: hidden, so it appears in place).
    at: Option<Vec2>,
    /// It has been shown before (only a first showing at startup isn't
    /// a touch).
    seen: bool,
    /// Rolled up to its title bar for want of room.
    rolled: bool,
    /// Its size unrolled, logical px.
    full: Vec2,
    /// Its own width while rolled up (a rolled window shrinks to its title).
    width: Option<Val>,
    /// `placed` as last written to `Places`.
    remembered: Option<Vec2>,
    /// Rolled up by hand (the − button).
    shade: bool,
    /// Placed before every other window (the pin button).
    pinned: bool,
    /// Closed by its × (windows without a toggle).
    shut: bool,
    /// The action that shows and hides it, for its × button.
    toggle: Option<crate::input::keys::Action>,
    /// Its height while rolled up (with `width`).
    height: Option<Val>,
    /// It has a resize grip (`resizable`).
    resizable: bool,
    /// The size the player gave it (logical px; None: its own).
    size: Option<Vec2>,
    /// `size` as last written to `Places`.
    remembered_size: Option<Vec2>,
    /// Its own width and height, from before the player sized it.
    natural: Option<(Val, Val)>,
    /// Its name in the Window menu's show/hide list (None: not listed).
    name: Option<String>,
}

impl Win {
    /// Rolled up to its title for want of room.
    pub(crate) fn is_rolled(&self) -> bool {
        self.rolled
    }

    pub(crate) fn new(key: &'static str, dock: Dock, order: u8) -> Self {
        Win {
            key,
            dock,
            order,
            placed: None,
            focus: 0,
            at: None,
            seen: false,
            rolled: false,
            full: Vec2::ZERO,
            width: None,
            remembered: None,
            shade: false,
            pinned: false,
            shut: false,
            toggle: None,
            height: None,
            resizable: false,
            size: None,
            remembered_size: None,
            natural: None,
            name: None,
        }
    }

    /// Give it a resize grip in its bottom-right corner. Its `WinBody`
    /// child, if any, takes the height and scrolls.
    pub(crate) fn resizable(mut self) -> Self {
        self.resizable = true;
        self
    }

    /// Size it as the player would with its grip (None: its own size).
    pub(crate) fn resize_to(&mut self, size: Option<Vec2>) {
        self.size = size;
    }

    /// List it in the Window menu's show/hide list under `name`.
    pub(crate) fn listed(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Its line in the Window menu: name, shown, and where it sorts.
    pub(crate) fn list_entry(&self, node: &Node) -> Option<(&str, bool, (u8, u8))> {
        self.name.as_deref().map(|n| (n, self.shown(node), (self.dock.group(), self.order)))
    }

    /// Shown: not closed, not hidden by its toggle.
    pub(crate) fn shown(&self, node: &Node) -> bool {
        !self.shut && node.display != Display::None
    }

    /// Show it or hide it: by its toggle where it has one, else by
    /// shutting it (as its ×).
    pub(crate) fn set_shown(&mut self, show: bool, node: &Node) {
        if self.shown(node) == show {
            return;
        }
        match self.toggle {
            // Shift: close at once (see the × button).
            Some(a) => crate::input::keys::press(a, !show),
            None => self.shut = !show,
        }
    }

    /// The action its × presses (else × shuts it).
    pub(crate) fn toggled_by(mut self, a: crate::input::keys::Action) -> Self {
        self.toggle = Some(a);
        self
    }
}

/// The node to drag a window by (its title, or the whole of a small
/// panel). The window is the nearest ancestor with `Win`.
#[derive(Component)]
#[require(Hovered)]
pub(crate) struct TitleBar;

/// The window being dragged and where it was when the drag began, and
/// the clock for `Win::focus`.
#[derive(Resource, Default)]
pub(crate) struct WinDrag {
    win: Option<Entity>,
    from: Vec2,
    clock: u32,
    /// The window being resized, and its size when the drag began.
    sizing: Option<Entity>,
    size_from: Vec2,
}

impl WinDrag {
    fn tick(&mut self) -> u32 {
        self.clock += 1;
        self.clock
    }
}

/// Whether the left button went down over a window (the camera leaves
/// that drag alone), and whether the pointer is over one now (the wheel
/// scrolls the window, not the globe).
#[derive(Resource, Default)]
pub(crate) struct UiGrab {
    pub(crate) pressed: bool,
    pub(crate) hovering: bool,
}

// ------------------------------------------------------- remembered places

/// Where the player put a window: its distance from the left or right
/// screen edge, and from the top or bottom, whichever was nearer; and the
/// size they gave it, if they resized it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    right: bool,
    x: f32,
    bottom: bool,
    y: f32,
    size: Option<Vec2>,
}

impl Place {
    fn of(top_left: Vec2, size: Vec2, screen: Vec2) -> Self {
        let centre = top_left + 0.5 * size;
        let right = centre.x > 0.5 * screen.x;
        let bottom = centre.y > 0.5 * screen.y;
        Place {
            right,
            x: if right { screen.x - (top_left.x + size.x) } else { top_left.x },
            bottom,
            y: if bottom { screen.y - (top_left.y + size.y) } else { top_left.y },
            size: None,
        }
    }

    fn top_left(self, size: Vec2, screen: Vec2) -> Vec2 {
        Vec2::new(
            if self.right { screen.x - self.x - size.x } else { self.x },
            if self.bottom { screen.y - self.y - size.y } else { self.y },
        )
    }

    fn line(self, key: &str) -> String {
        let mut s = format!("{key} {} {:.0} {} {:.0}", if self.right { "R" } else { "L" }, self.x, if self.bottom { "B" } else { "T" }, self.y);
        if let Some(size) = self.size {
            s += &format!(" {:.0} {:.0}", size.x, size.y);
        }
        s
    }

    fn parse(line: &str) -> Option<(String, Self)> {
        let mut w = line.split_whitespace();
        let key = w.next()?.to_string();
        let right = match w.next()? {
            "L" => false,
            "R" => true,
            _ => return None,
        };
        let x = w.next()?.parse().ok()?;
        let bottom = match w.next()? {
            "T" => false,
            "B" => true,
            _ => return None,
        };
        let y = w.next()?.parse().ok()?;
        // An optional size (older files have none).
        let size = match (w.next().map(str::parse::<f32>), w.next().map(str::parse::<f32>)) {
            (Some(Ok(sx)), Some(Ok(sy))) => Some(Vec2::new(sx, sy)),
            (None, _) => None,
            _ => return None,
        };
        Some((key, Place { right, x, bottom, y, size }))
    }
}

/// The places the player chose, by window key, and whether the file is
/// behind.
#[derive(Resource, Default)]
pub(crate) struct Places {
    by_key: Vec<(String, Place)>,
    dirty: bool,
}

const PLACES_FILE: &str = "saves/windows.txt";

impl Places {
    fn load() -> Self {
        let by_key = std::fs::read_to_string(PLACES_FILE)
            .map(|s| s.lines().filter(|l| !l.starts_with('#')).filter_map(Place::parse).collect())
            .unwrap_or_default();
        Places { by_key, dirty: false }
    }

    fn get(&self, key: &str) -> Option<Place> {
        self.by_key.iter().find(|(k, _)| k == key).map(|x| x.1)
    }

    fn set(&mut self, key: &str, place: Option<Place>) {
        self.by_key.retain(|(k, _)| k != key);
        if let Some(p) = place {
            self.by_key.push((key.to_string(), p));
        }
        self.dirty = true;
    }
}

/// Write the places when they change (after a drop or a double-click).
fn save_places(mut places: ResMut<Places>) {
    if !places.dirty {
        return;
    }
    places.dirty = false;
    let mut text = String::from("# Window places (planetsim). Double-click a title in the game to forget one.\n");
    for (k, p) in &places.by_key {
        text += &p.line(k);
        text.push('\n');
    }
    let written = std::fs::create_dir_all("saves").and_then(|_| std::fs::write(PLACES_FILE, text));
    if let Err(e) = written {
        warn!("can't save window places to {PLACES_FILE}: {e}");
    }
}

/// Plugin: resources, the arranging system and tips.
pub(crate) struct WindowsPlugin;

impl Plugin for WindowsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WinDrag>()
            .init_resource::<UiGrab>()
            .insert_resource(Places::load())
            .add_systems(Startup, spawn_tip.after(crate::ui::spawn_ui))
            .add_systems(
                Update,
                (
                    track_grab.before(crate::input::camera::orbit_camera),
                    (window_actions, arrange).chain(),
                    save_places.after(arrange),
                    show_tip.after(crate::ui::lore::tree_hover),
                    title_cursor,
                    chrome_labels,
                    add_grips,
                    hook_bodies,
                    grip_colours,
                ),
            );
    }
}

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
struct Grip;

/// The part of a window that takes its height when the player sizes it,
/// and scrolls with the wheel when its content is longer.
#[derive(Component)]
pub(crate) struct WinBody;

const GRIP_PX: f32 = 11.0;

/// A grip for each new resizable window.
fn add_grips(mut commands: Commands, wins: Query<(Entity, &Win), Added<Win>>) {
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

fn grip_colours(mut grips: Query<(&Hovered, &mut BorderColor), With<Grip>>, drag: Res<WinDrag>) {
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
fn hook_bodies(mut commands: Commands, mut bodies: Query<(Entity, &mut Node), Added<WinBody>>) {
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
enum Chrome {
    Roll,
    Pin,
    Close,
}

/// The chrome buttons' labels: − or +, pin lit when pinned, ×.
fn chrome_labels(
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

/// The toggle actions of pinned windows (`keeps_shown`), from `arrange`.
static PINNED: std::sync::Mutex<Vec<crate::input::keys::Action>> = std::sync::Mutex::new(Vec::new());

/// A pinned window stays shown when its key is pressed (docs/ui-review.md,
/// "Window chrome"): its toggle's handler asks this before hiding it. Its
/// × still closes it (and unpins it).
pub(crate) fn keeps_shown(a: crate::input::keys::Action) -> bool {
    PINNED.lock().is_ok_and(|p| p.contains(&a))
}

fn note_pinned(wins: &Query<(Entity, &mut Win, &mut Node, &ComputedNode, &UiGlobalTransform, &mut Visibility)>) {
    let now: Vec<crate::input::keys::Action> = wins.iter().filter(|w| w.1.pinned).filter_map(|w| w.1.toggle).collect();
    if let Ok(mut p) = PINNED.lock()
        && *p != now
    {
        *p = now;
    }
}

/// Window menu actions: show closed panels; reset the layout.
fn window_actions(keys: Res<ButtonInput<KeyCode>>, mut wins: Query<&mut Win>, mut places: ResMut<Places>) {
    use crate::input::keys::{Action as A, just};
    if just(A::ShowPanels, &keys) {
        for mut w in &mut wins {
            w.shut = false;
        }
    }
    if just(A::ResetLayout, &keys) {
        for mut w in &mut wins {
            places.set(w.key, None);
            w.placed = None;
            w.remembered = None;
            w.size = None;
            w.remembered_size = None;
            w.shade = false;
            w.pinned = false;
            w.shut = false;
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

fn track_grab(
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
fn title_cursor(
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

// ------------------------------------------------------------- placement

/// How far two rectangles, each grown by half a `GAP`, overlap (0: they
/// keep at least `GAP` apart).
fn crowding(a: Rect, b: Rect) -> f32 {
    let g = 0.5 * (GAP - 0.01);
    let i = a.inflate(g).intersect(b.inflate(g));
    if i.is_empty() { 0.0 } else { i.width() * i.height() }
}

/// Keep a window of `size` on screen.
fn clamp(p: Vec2, size: Vec2, screen: Vec2) -> Vec2 {
    let hi = (screen - size - Vec2::splat(EDGE)).max(Vec2::splat(EDGE));
    p.clamp(Vec2::splat(EDGE), hi)
}

/// Candidate top-lefts: `want`, and every position flush against a placed
/// window or the screen edge, in each axis.
fn candidates(want: Vec2, size: Vec2, taken: &[Rect], screen: Vec2) -> impl Iterator<Item = Vec2> {
    let mut xs = vec![want.x, EDGE, screen.x - EDGE - size.x];
    let mut ys = vec![want.y, EDGE, screen.y - EDGE - size.y];
    for t in taken {
        xs.extend([t.max.x + GAP, t.min.x - GAP - size.x]);
        ys.extend([t.max.y + GAP, t.min.y - GAP - size.y]);
    }
    xs.into_iter().flat_map(move |x| ys.clone().into_iter().map(move |y| clamp(Vec2::new(x, y), size, screen)))
}

fn overlap(p: Vec2, size: Vec2, taken: &[Rect]) -> f32 {
    let r = Rect::from_corners(p, p + size);
    taken.iter().map(|t| crowding(r, *t)).sum()
}

/// The free top-left nearest `want` for a window of `size`, clear of
/// `taken`, or None if there is no room anywhere.
pub(crate) fn free_spot(want: Vec2, size: Vec2, taken: &[Rect], screen: Vec2) -> Option<Vec2> {
    let want = clamp(want, size, screen);
    if overlap(want, size, taken) == 0.0 {
        return Some(want);
    }
    candidates(want, size, taken, screen)
        .filter(|&p| overlap(p, size, taken) == 0.0)
        .min_by(|a, b| a.distance_squared(want).total_cmp(&b.distance_squared(want)))
}

/// The spot overlapping least (then nearest), for when nothing is free.
fn least_overlap(want: Vec2, size: Vec2, taken: &[Rect], screen: Vec2) -> Vec2 {
    let want = clamp(want, size, screen);
    candidates(want, size, taken, screen)
        .map(|p| (overlap(p, size, taken), p.distance_squared(want), p))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map_or(want, |c| c.2)
}

/// Pull `p` onto any edge of `taken` or the screen within `SNAP`.
fn snap(p: Vec2, size: Vec2, taken: &[Rect], screen: Vec2) -> Vec2 {
    let mut xs = vec![EDGE, screen.x - EDGE - size.x];
    let mut ys = vec![EDGE, screen.y - EDGE - size.y];
    for t in taken {
        xs.extend([t.min.x, t.max.x + GAP, t.max.x - size.x, t.min.x - GAP - size.x]);
        ys.extend([t.min.y, t.max.y + GAP, t.max.y - size.y, t.min.y - GAP - size.y]);
    }
    let pick = |v: f32, cands: &[f32]| {
        cands.iter().copied().filter(|c| (c - v).abs() < SNAP).min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).unwrap_or(v)
    };
    Vec2::new(pick(p.x, &xs), pick(p.y, &ys))
}

/// One visible window, for placing.
#[derive(Clone, Copy)]
struct Item {
    e: Entity,
    dock: Dock,
    order: u8,
    /// Unrolled size.
    full: Vec2,
    /// Rolled-up size, if it can roll up.
    rolled: Option<Vec2>,
}

/// Homes in each dock: bars stack from the screen's top and bottom edges;
/// columns and corners stack from the bars that span them.
fn homes(items: &[Item], screen: Vec2) -> Vec<Vec2> {
    let mut out = vec![Vec2::ZERO; items.len()];
    let mut by_dock: Vec<usize> = (0..items.len()).collect();
    by_dock.sort_by_key(|&k| (items[k].dock.group(), items[k].order));
    let mut bars: Vec<Rect> = Vec::new();
    let mut run = [0.0f32; 8];
    // Where a column of `width` at `x` may start: under the top bars or
    // above the bottom bars it shares width with.
    let below = |bars: &[Rect], x: f32, w: f32| {
        bars.iter().filter(|b| b.min.y < 0.5 * screen.y && b.min.x < x + w && x < b.max.x).map(|b| b.max.y + GAP).fold(EDGE, f32::max)
    };
    let above = |bars: &[Rect], x: f32, w: f32| {
        bars.iter().filter(|b| b.min.y >= 0.5 * screen.y && b.min.x < x + w && x < b.max.x).map(|b| b.min.y - GAP).fold(screen.y - EDGE, f32::min)
    };
    // Each column's width, so a column starts clear of bars along all of it.
    let mut width = [0.0f32; 8];
    for it in items {
        let g = it.dock.group() as usize;
        width[g] = width[g].max(it.full.x);
    }
    let right_x = |w: f32| screen.x - EDGE - w;
    for k in by_dock {
        let it = items[k];
        let size = it.full;
        let g = it.dock.group() as usize;
        let s = run[g];
        out[k] = match it.dock {
            Dock::Top => Vec2::new(0.5 * (screen.x - size.x), EDGE + s),
            Dock::Bottom => Vec2::new(0.5 * (screen.x - size.x), screen.y - EDGE - size.y - s),
            Dock::Left => Vec2::new(EDGE, below(&bars, EDGE, width[g]) + s),
            Dock::Right => Vec2::new(right_x(size.x), below(&bars, right_x(width[g]), width[g]) + s),
            Dock::BottomLeft => Vec2::new(EDGE, above(&bars, EDGE, width[g]) - size.y - s),
            Dock::BottomRight => Vec2::new(right_x(size.x), above(&bars, right_x(width[g]), width[g]) - size.y - s),
            Dock::Centre => Vec2::new(0.5 * (screen.x - size.x), below(&bars, 0.5 * (screen.x - size.x), size.x) + s),
            // Side by side along the bottom, bottoms aligned, above the
            // bottom bars (the status line).
            Dock::Strip => Vec2::new(EDGE + s, above(&bars, EDGE + s, size.x) - size.y),
        };
        if it.dock.is_bar() {
            bars.push(Rect::from_corners(out[k], out[k] + size));
        }
        run[g] += if it.dock == Dock::Strip { size.x } else { size.y } + GAP;
    }
    out
}

/// Give a window the size the player chose (kept on screen), or its own
/// size back. Clips what doesn't fit; its `WinBody` scrolls.
fn apply_size(win: &mut Win, node: &mut Node, screen: Vec2) {
    match win.size {
        Some(s) => {
            let natural = (node.width, node.height);
            win.natural.get_or_insert(natural);
            let s = s.min(screen - Vec2::splat(2.0 * EDGE)).max(MIN_SIZE);
            let (w, h) = (Val::Px(s.x.round()), Val::Px(s.y.round()));
            if node.width != w || node.height != h {
                node.width = w;
                node.height = h;
            }
            if node.overflow != Overflow::clip() {
                node.overflow = Overflow::clip();
            }
        }
        None => {
            if let Some((w, h)) = win.natural.take() {
                node.width = w;
                node.height = h;
                node.overflow = Overflow::visible();
            }
        }
    }
}

/// Roll a window up to its title bar, or unroll it: show or hide the title
/// bar's siblings.
fn set_rolled(title: Entity, rolled: bool, parents: &Query<&ChildOf>, children: &Query<&Children>, nodes: &mut Query<&mut Node, Without<Win>>) {
    let Ok(parent) = parents.get(title) else { return };
    let Ok(kids) = children.get(parent.parent()) else { return };
    let display = if rolled { Display::None } else { Display::Flex };
    for k in kids.iter().filter(|&k| k != title) {
        if let Ok(mut n) = nodes.get_mut(k)
            && n.display != display
        {
            n.display = display;
        }
    }
}

/// Place every visible window (see the module notes).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn arrange(
    window: Query<&Window, With<PrimaryWindow>>,
    mut wins: Query<(Entity, &mut Win, &mut Node, &ComputedNode, &UiGlobalTransform, &mut Visibility)>,
    titles: Query<(Entity, &ComputedNode, &UiGlobalTransform), (With<TitleBar>, Without<Win>)>,
    sizes: Query<&ComputedNode, Without<Win>>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    mut nodes: Query<&mut Node, Without<Win>>,
    mut drag: ResMut<WinDrag>,
    mut places: ResMut<Places>,
    time: Res<Time>,
) {
    let Ok(window) = window.single() else { return };
    let screen = Vec2::new(window.width(), window.height());
    note_pinned(&wins);
    // Each window's title bar (windows dragged by their whole body have
    // none of their own and can't roll up).
    // (window, title bar, its rectangle, the width of what's in it)
    let mut title_of: Vec<(Entity, Entity, Rect, f32)> = Vec::new();
    for (t, node, at) in &titles {
        let mut e = t;
        for _ in 0..8 {
            let Ok(p) = parents.get(e) else { break };
            e = p.parent();
            if wins.contains(e) {
                let s = node.inverse_scale_factor();
                let half = 0.5 * node.size() * s;
                let c = at.translation * s;
                let kids: Vec<f32> = children
                    .get(t)
                    .map(|k| k.iter().filter_map(|c| sizes.get(c).ok()).map(|n| n.size().x * n.inverse_scale_factor()).collect())
                    .unwrap_or_default();
                let content = kids.iter().sum::<f32>() + 10.0 * kids.len().saturating_sub(1) as f32;
                title_of.push((e, t, Rect::from_corners(c - half, c + half), content));
                break;
            }
        }
    }
    let mut items: Vec<Item> = Vec::new();
    for (e, mut win, mut node, computed, at, mut vis) in &mut wins {
        if win.shut {
            // Closed by its ×: hidden, and out of everyone's way.
            if *vis != Visibility::Hidden {
                *vis = Visibility::Hidden;
            }
            win.at = None;
            continue;
        }
        if node.display == Display::None {
            if win.at.is_some() {
                win.at = None;
                if win.rolled {
                    win.rolled = false;
                    if let Some(w) = win.width.take() {
                        node.width = w;
                    }
                    if let Some(h) = win.height.take() {
                        node.height = h;
                    }
                    if let Some(&(_, t, ..)) = title_of.iter().find(|x| x.0 == e) {
                        set_rolled(t, false, &parents, &children, &mut nodes);
                    }
                }
            }
            continue;
        }
        let s = computed.inverse_scale_factor();
        let size = computed.size() * s;
        if size.x <= 0.0 || size.y <= 0.0 {
            // Not laid out yet: keep it hidden until it has a place.
            if *vis != Visibility::Hidden {
                *vis = Visibility::Hidden;
            }
            continue;
        }
        if win.at.is_none() && (win.seen || time.elapsed_secs() > STARTUP_S) {
            // Opened (not just there from the start): a touch, so the
            // window just opened wins the room.
            win.focus = drag.tick();
        }
        if !win.seen
            && let Some(p) = places.get(win.key)
        {
            // Back where the player left it last time, at the size they
            // gave it.
            let at = p.top_left(p.size.unwrap_or(size), screen);
            win.placed = Some(at);
            win.remembered = Some(at);
            if win.resizable {
                win.size = p.size;
                win.remembered_size = p.size;
            }
        }
        if !win.rolled {
            apply_size(&mut win, &mut node, screen);
        }
        win.seen = true;
        if !win.rolled {
            win.full = size;
        }
        // Remember a drop, a resize or a trip home (not every step of a
        // drag).
        if drag.win != Some(e) && drag.sizing != Some(e) && (win.placed != win.remembered || win.size != win.remembered_size) {
            win.remembered = win.placed;
            win.remembered_size = win.size;
            let place = win.placed.map(|p| Place { size: win.size, ..Place::of(p, win.full, screen) });
            places.set(win.key, place);
        }
        // Rolled up, it keeps only its title and the padding around it.
        let rolled = title_of.iter().find(|x| x.0 == e).map(|&(_, _, r, content)| {
            let corner = at.translation * s - 0.5 * size;
            let pad = (r.min - corner).max(Vec2::ZERO);
            Vec2::new((content + 2.0 * pad.x).min(size.x), r.height() + 2.0 * pad.y)
        });
        items.push(Item { e, dock: win.dock, order: win.order, full: win.full, rolled });
    }
    let home = homes(&items, screen);
    // Bars, then the latest touched, then dock order; the dragged one last.
    let key = |k: usize| -> (u8, std::cmp::Reverse<u32>, u8, u8) {
        let it = items[k];
        let Ok((_, win, ..)) = wins.get(it.e) else { return (9, std::cmp::Reverse(0), 0, 0) };
        let bucket = if drag.win == Some(it.e) {
            3
        } else if it.dock.is_bar() {
            0
        } else if win.pinned || drag.sizing == Some(it.e) {
            1
        } else {
            2
        };
        (bucket, std::cmp::Reverse(win.focus), it.dock.group(), it.order)
    };
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&k| key(k));
    let mut taken: Vec<Rect> = Vec::with_capacity(items.len());
    let glide = 1.0 - (-time.delta_secs() * GLIDE).exp();
    for k in order {
        let it = items[k];
        let Ok((_, mut win, mut node, _, _, mut vis)) = wins.get_mut(it.e) else { continue };
        let dragged = drag.win == Some(it.e);
        let mut want = win.placed.unwrap_or(home[k]);
        if dragged {
            want = snap(want, it.full, &taken, screen);
        }
        // Unrolled if it fits anywhere, else rolled up, else (bars, the
        // dragged window) where it overlaps least.
        let shaded = win.shade && !dragged && it.rolled.is_some();
        let (target, size, rolled) = match free_spot(want, it.full, &taken, screen).filter(|_| !shaded) {
            Some(p) => (p, it.full, false),
            None => match it.rolled.filter(|_| !dragged) {
                Some(small) => (free_spot(want, small, &taken, screen).unwrap_or_else(|| least_overlap(want, small, &taken, screen)), small, true),
                None => (least_overlap(want, it.full, &taken, screen), it.full, win.rolled),
            },
        };
        if rolled != win.rolled {
            win.rolled = rolled;
            if rolled {
                win.width = Some(node.width);
                win.height = Some(node.height);
                node.width = Val::Auto;
                node.height = Val::Auto;
            } else {
                if let Some(w) = win.width.take() {
                    node.width = w;
                }
                if let Some(h) = win.height.take() {
                    node.height = h;
                }
            }
            if let Some(&(_, t, ..)) = title_of.iter().find(|x| x.0 == it.e) {
                set_rolled(t, rolled, &parents, &children, &mut nodes);
            }
        }
        taken.push(Rect::from_corners(target, target + size));
        let at = match win.at {
            Some(at) if !dragged => {
                let next = at + (target - at) * glide;
                if next.distance(target) < 0.3 { target } else { next }
            }
            _ => target,
        };
        win.at = Some(at);
        let (left, top) = (Val::Px(at.x.round()), Val::Px(at.y.round()));
        if node.left != left || node.top != top || node.position_type != PositionType::Absolute {
            node.position_type = PositionType::Absolute;
            node.left = left;
            node.top = top;
            node.right = Val::Auto;
            node.bottom = Val::Auto;
        }
        if *vis == Visibility::Hidden {
            *vis = Visibility::Inherited;
        }
    }
}

// --------------------------------------------------------------- hover tips

/// Hover text for this node.
#[derive(Component)]
#[require(Hovered)]
pub(crate) struct Tip(pub(crate) String);

#[derive(Component)]
struct TipBox;

fn spawn_tip(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{bright, line, panel_bg};
    commands
        .spawn((
            TipBox,
            Node {
                position_type: PositionType::Absolute,
                max_width: Val::Px(460.0),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
                display: Display::None,
                ..default()
            },
            BackgroundColor(panel_bg().with_alpha(0.97)),
            BorderColor::all(line()),
            GlobalZIndex(30),
            bevy::picking::Pickable::IGNORE,
        ))
        .with_children(|t| {
            t.spawn((
                Text::new(""),
                fonts.regular(12.0),
                TextColor(bright()),
                bevy::picking::Pickable::IGNORE,
            ));
        });
}

fn show_tip(
    tips: Query<(&Tip, &Hovered, &InheritedVisibility)>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut tip_box: Query<(&mut Node, &ComputedNode, &Children), With<TipBox>>,
    mut text: Query<&mut Text>,
) {
    let Ok((mut node, computed, children)) = tip_box.single_mut() else { return };
    let hovered = tips.iter().find(|(t, h, v)| h.get() && v.get() && !t.0.is_empty()).map(|(t, ..)| t.0.as_str());
    let (Some(tip), Ok(window)) = (hovered, window.single()) else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    let Some(cursor) = window.cursor_position() else { return };
    if let Some(&child) = children.first()
        && let Ok(mut t) = text.get_mut(child)
        && t.0 != tip
    {
        t.0 = tip.to_string();
    }
    // Below right of the pointer, flipped to stay on screen.
    let size = computed.size() * computed.inverse_scale_factor();
    let screen = Vec2::new(window.width(), window.height());
    let mut p = cursor + Vec2::new(14.0, 16.0);
    if p.x + size.x > screen.x - EDGE {
        p.x = cursor.x - 14.0 - size.x;
    }
    if p.y + size.y > screen.y - EDGE {
        p.y = cursor.y - 10.0 - size.y;
    }
    node.left = Val::Px(p.x.max(EDGE));
    node.top = Val::Px(p.y.max(EDGE));
    node.display = Display::Flex;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_spot_avoids_and_stays_near() {
        let screen = Vec2::new(1000.0, 800.0);
        let taken = [Rect::from_corners(Vec2::new(8.0, 64.0), Vec2::new(358.0, 400.0))];
        let size = Vec2::new(300.0, 200.0);
        // Wanted on top of the column: it moves to the nearest side of it,
        // here just below (342 px) rather than beside (356 px).
        let p = free_spot(Vec2::new(8.0, 64.0), size, &taken, screen).unwrap();
        assert_eq!(p, Vec2::new(8.0, 400.0 + GAP));
        let p = free_spot(Vec2::new(60.0, 64.0), size, &taken, screen).unwrap();
        assert_eq!(p, Vec2::new(358.0 + GAP, 64.0));
        // Free space is kept.
        let q = free_spot(Vec2::new(500.0, 300.0), size, &taken, screen).unwrap();
        assert_eq!(q, Vec2::new(500.0, 300.0));
        // Never off screen.
        let r = free_spot(Vec2::new(900.0, 700.0), size, &taken, screen).unwrap();
        assert!(r.x + size.x <= screen.x - EDGE + 0.01 && r.y + size.y <= screen.y - EDGE + 0.01);
        // No room: None, and the least overlap is on screen.
        let big = Vec2::new(900.0, 700.0);
        assert!(free_spot(Vec2::ZERO, big, &taken, screen).is_none());
        let l = least_overlap(Vec2::ZERO, big, &taken, screen);
        assert!(l.x >= EDGE && l.y >= EDGE);
    }

    #[test]
    fn places_follow_the_nearer_edge() {
        let size = Vec2::new(300.0, 200.0);
        let small = Vec2::new(1280.0, 720.0);
        let big = Vec2::new(2560.0, 1440.0);
        // Parked near the bottom right: it stays that far from that corner.
        let p = Place::of(Vec2::new(950.0, 480.0), size, small);
        assert!(p.right && p.bottom);
        assert_eq!(p.top_left(size, small), Vec2::new(950.0, 480.0));
        assert_eq!(p.top_left(size, big), Vec2::new(2560.0 - 30.0 - 300.0, 1440.0 - 40.0 - 200.0));
        // Written and read back.
        let (k, q) = Place::parse(&p.line("tree")).unwrap();
        assert_eq!((k.as_str(), q), ("tree", p));
        assert!(Place::parse("tree X 1 T 2").is_none());
    }

    #[test]
    fn snaps_to_neighbour_edges() {
        let screen = Vec2::new(1000.0, 800.0);
        let taken = [Rect::from_corners(Vec2::new(8.0, 64.0), Vec2::new(358.0, 400.0))];
        let p = snap(Vec2::new(361.0, 70.0), Vec2::new(100.0, 100.0), &taken, screen);
        assert_eq!(p, Vec2::new(358.0 + GAP, 64.0));
    }

    #[test]
    fn columns_start_under_bars_that_span_them() {
        let screen = Vec2::new(1280.0, 720.0);
        let e = Entity::PLACEHOLDER;
        let items = [
            Item { e, dock: Dock::Top, order: 0, full: Vec2::new(1100.0, 50.0), rolled: None },
            Item { e, dock: Dock::Left, order: 0, full: Vec2::new(350.0, 200.0), rolled: None },
            Item { e, dock: Dock::Left, order: 1, full: Vec2::new(350.0, 100.0), rolled: None },
        ];
        let h = homes(&items, screen);
        assert_eq!(h[1].y, EDGE + 50.0 + GAP);
        assert_eq!(h[2].y, h[1].y + 200.0 + GAP);
    }
}
