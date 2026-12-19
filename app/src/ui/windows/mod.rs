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
//! Chrome (docs/deprecated/ui-review.md, "Window chrome"): a titled window has three
//! buttons at the right of its title: **−** rolls it up by hand (**+**
//! unrolls), **pin** keeps it placed before every other window so they
//! move around it, and **×** closes it: by its own toggle (`Win::toggle`,
//! the same as its key) or, for panels that are always shown, by shutting
//! it until Window → show closed panels. Window → reset window layout
//! sends every window home and forgets the remembered places.
//!
//! `Tip` puts a hover tip on any node (the field guide's words and links).

pub(crate) mod chrome;
pub(crate) mod layout;
pub(crate) mod tip;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

pub(crate) use chrome::{handle, plain_title_bar, title_bar};
pub(crate) use layout::{beside_strip, layout, telemetry};
pub(crate) use tip::Tip;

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

impl Dock {
    pub(super) fn group(self) -> u8 {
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

    pub(super) fn is_bar(self) -> bool {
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
    /// Rolled up by hand (the − button) or from the start
    /// (`rolled_at_start` in layout.toml).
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
    /// Optional predicate driving `Node::display` from `UiState`.
    visible: Option<fn(&crate::ui::UiState) -> bool>,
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
            shade: layout().starts_rolled(key),
            pinned: false,
            shut: false,
            toggle: None,
            height: None,
            resizable: false,
            size: None,
            remembered_size: None,
            natural: None,
            name: None,
            visible: None,
        }
    }

    /// Drive this window's `Node::display` from `UiState` (`Display::Flex`
    /// when true, `Display::None` when false).
    pub(crate) fn visible_when(mut self, f: fn(&crate::ui::UiState) -> bool) -> Self {
        self.visible = Some(f);
        self
    }

    /// Update `node.display` from `UiState` if this window has a visibility
    /// predicate.
    pub(crate) fn sync_display(&self, ui: &crate::ui::UiState, node: &mut Node) {
        if let Some(f) = self.visible {
            let want = if f(ui) { Display::Flex } else { Display::None };
            if node.display != want {
                node.display = want;
            }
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

/// The part of a window that takes its height when the player sizes it,
/// and scrolls with the wheel when its content is longer.
#[derive(Component)]
pub(crate) struct WinBody;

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
    pub(super) fn tick(&mut self) -> u32 {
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

/// The toggle actions of pinned windows (`keeps_shown`), from `arrange`.
static PINNED: std::sync::Mutex<Vec<crate::input::keys::Action>> = std::sync::Mutex::new(Vec::new());

/// A pinned window stays shown when its key is pressed (docs/deprecated/ui-review.md,
/// "Window chrome"): its toggle's handler asks this before hiding it. Its
/// × still closes it (and unpins it).
pub(crate) fn keeps_shown(a: crate::input::keys::Action) -> bool {
    PINNED.lock().is_ok_and(|p| p.contains(&a))
}

pub(super) fn note_pinned(wins: &Query<(Entity, &mut Win, &mut Node, &ComputedNode, &UiGlobalTransform, &mut Visibility)>) {
    let now: Vec<crate::input::keys::Action> = wins.iter().filter(|w| w.1.pinned).filter_map(|w| w.1.toggle).collect();
    if let Ok(mut p) = PINNED.lock()
        && *p != now
    {
        *p = now;
    }
}

/// Plugin: resources, window arrangement, chrome, and hover tips.
pub(crate) struct WindowsPlugin;

impl Plugin for WindowsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WinDrag>()
            .init_resource::<UiGrab>()
            .insert_resource(layout::Places::load())
            .add_systems(Startup, tip::spawn_tip.after(crate::ui::spawn_ui))
            .add_systems(Update, chrome::track_grab.in_set(crate::AppSet::Input))
            .add_systems(
                Update,
                (
                    (layout::window_actions, layout::arrange, layout::save_places).chain(),
                    tip::show_tip.after(crate::ui::lore::tree_hover),
                    chrome::title_cursor,
                    chrome::chrome_labels,
                    chrome::add_grips,
                    chrome::hook_bodies,
                    chrome::grip_colours,
                )
                    .in_set(crate::AppSet::PostUi),
            );
    }
}
