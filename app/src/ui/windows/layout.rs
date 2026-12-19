//! Window layout (`layout.toml`), remembered places (`saves/windows.txt`),
//! and non-overlapping placement solver (`arrange`).

use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;

use super::{Dock, EDGE, GAP, GLIDE, MIN_SIZE, STARTUP_S, TitleBar, Win, WinDrag, note_pinned};

/// The window layout (`assets/layout.toml`).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layout {
    pub(crate) telemetry_strip: bool,
    pub(crate) life_tab: crate::ui::LifeTab,
    pub(crate) status_line: bool,
    pub(crate) forecast_fans: bool,
    pub(crate) rolled_at_start: Vec<String>,
}

impl Layout {
    /// Whether the window `key` starts rolled up to its title.
    pub(crate) fn starts_rolled(&self, key: &str) -> bool {
        self.rolled_at_start.iter().any(|k| k == key)
    }
}

pub(crate) fn layout() -> &'static Layout {
    static L: std::sync::OnceLock<Layout> = std::sync::OnceLock::new();
    L.get_or_init(|| toml::from_str(include_str!("../../../assets/layout.toml")).unwrap_or_else(|e| panic!("assets/layout.toml: {e}")))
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
    pub(super) fn load() -> Self {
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
pub(super) fn save_places(mut places: ResMut<Places>) {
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

/// Window menu actions: show closed panels; reset the layout.
pub(super) fn window_actions(keys: Res<ButtonInput<KeyCode>>, mut wins: Query<&mut Win>, mut places: ResMut<Places>) {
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
            w.shade = layout().starts_rolled(w.key);
            w.pinned = false;
            w.shut = false;
        }
    }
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
        cands.iter().copied().filter(|c| (c - v).abs() < super::SNAP).min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).unwrap_or(v)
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
pub(super) fn arrange(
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every window rolled at start exists: its key is spelled as in the
    /// code that makes it.
    #[test]
    fn windows_rolled_at_start_exist() {
        let sources = [include_str!("../hud.rs"), include_str!("../panel.rs"), include_str!("../../input/interact.rs")];
        for k in &layout().rolled_at_start {
            let made = [format!("Win::new(\"{k}\""), format!("window(\"{k}\"")];
            assert!(sources.iter().any(|s| made.iter().any(|m| s.contains(m))), "layout.toml: rolled_at_start names no window {k:?}");
        }
    }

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
