//! Where the window opens (monitors are only known once the app runs).
//!
//! * `PLANETSIM_FULLSCREEN=1`: borderless on the chosen screen, covering its
//!   exact bounds.
//! * An explicit `PLANETSIM_WINDOW=WxH` that does not fit the screen is shrunk
//!   (same aspect) so the whole frame, title bar included, fits, and the
//!   window is centred on the screen with its frame counted.
//! * No size given and no fullscreen: left to the window manager, as before.
//!
//! The screen is `PLANETSIM_SCREEN` (see [`Screen`]). Bevy has no work-area
//! query, so "fits" leaves a margin ([`FIT_W`], [`FIT_H`]) for the taskbar and
//! title bar instead of reading the work area.

use bevy::prelude::*;
use bevy::window::{Monitor, MonitorSelection, PrimaryMonitor, PrimaryWindow, WindowMode, WindowPosition};

use super::config::AppConfig;

/// Which screen a run opens on (`PLANETSIM_SCREEN`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Screen {
    /// The primary screen (the owner works there): the default.
    #[default]
    Primary,
    /// A screen that is not the primary one, if there is one, else the primary.
    Other,
    /// The n-th screen counted from 0, left to right then top to bottom.
    Index(usize),
}

impl Screen {
    /// `primary`, `other` or a number; anything else is `None`.
    pub(crate) fn parse(s: &str) -> Option<Screen> {
        match s.trim().to_ascii_lowercase().as_str() {
            "primary" | "main" => Some(Screen::Primary),
            "other" | "secondary" => Some(Screen::Other),
            n => n.parse().ok().map(Screen::Index),
        }
    }
}

/// Share of the screen's width and height a decorated window may use: leaves
/// room for the taskbar and the title bar.
const FIT_W: f64 = 0.98;
const FIT_H: f64 = 0.90;

/// The size (physical px) to open at: `want` shrunk to fit `screen`, aspect kept.
pub(crate) fn fit_size(want: (u32, u32), screen: (u32, u32)) -> (u32, u32) {
    let k = (FIT_W * screen.0 as f64 / want.0 as f64).min(FIT_H * screen.1 as f64 / want.1 as f64).min(1.0);
    (((want.0 as f64 * k).floor() as u32).max(1), ((want.1 as f64 * k).floor() as u32).max(1))
}

/// A monitor's rectangle in physical pixels (x may be negative: a screen to
/// the left of the primary).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mon {
    pub(crate) pos: (i32, i32),
    pub(crate) size: (u32, u32),
    pub(crate) primary: bool,
}

/// The monitor a run opens on: `list` is in any order; the result indexes it.
pub(crate) fn choose(list: &[Mon], screen: Screen) -> usize {
    let primary = list.iter().position(|m| m.primary).unwrap_or(0);
    match screen {
        Screen::Primary => primary,
        Screen::Other => list.iter().position(|m| !m.primary).unwrap_or(primary),
        Screen::Index(n) => {
            let mut order: Vec<usize> = (0..list.len()).collect();
            order.sort_by_key(|&i| list[i].pos);
            order.get(n).copied().unwrap_or(primary)
        }
    }
}

/// The client size to open with and the outer window's top-left corner:
/// `want` shrunk to fit `mon` (see [`fit_size`]) and the whole frame
/// (`frame` = outer minus client size) centred on it.
pub(crate) fn window_rect(mon: &Mon, want: (u32, u32), frame: (u32, u32)) -> ((u32, u32), (i32, i32)) {
    let (fw, fh) = fit_size(want, mon.size);
    let (ow, oh) = (fw + frame.0, fh + frame.1);
    ((fw, fh), centre(mon, (ow, oh)))
}

/// The top-left corner that centres an outer window of `outer` size on `mon`.
fn centre(mon: &Mon, outer: (u32, u32)) -> (i32, i32) {
    (mon.pos.0 + (mon.size.0 as i32 - outer.0 as i32) / 2, mon.pos.1 + (mon.size.1 as i32 - outer.1 as i32) / 2)
}

/// A window placed but not yet centred with its real frame.
#[derive(Clone, Copy)]
pub(crate) struct Recentre {
    pub(crate) frames: u32,
    pub(crate) mon: Mon,
    pub(crate) size: (u32, u32),
}

/// The frame around the client area (outer minus client size), physical px.
fn frame_of(win_entity: Entity) -> (u32, u32) {
    bevy::winit::WINIT_WINDOWS.with_borrow(|ww| {
        ww.get_window(win_entity).map_or((0, 0), |win| {
            let (o, c) = (win.outer_size(), win.inner_size());
            (o.width.saturating_sub(c.width), o.height.saturating_sub(c.height))
        })
    })
}

pub(crate) fn place_window(
    // Winit's window table is thread-local: run on the main thread.
    _main: bevy::ecs::system::NonSendMarker,
    mut done: Local<bool>,
    mut again: Local<Option<Recentre>>,
    cfg: Res<AppConfig>,
    monitors: Query<(Entity, &Monitor, Has<PrimaryMonitor>)>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
) {
    if *done {
        // Winit reports the frame (title bar, borders) only a few frames
        // after the window exists: centre again with the real one.
        if let Some(Recentre { frames, mon, size }) = again.take() {
            if frames > 0 {
                *again = Some(Recentre { frames: frames - 1, mon, size });
            } else if let Ok((e, mut window)) = windows.single_mut() {
                let frame = frame_of(e);
                let (x, y) = centre(&mon, (size.0 + frame.0, size.1 + frame.1));
                window.position = WindowPosition::At(IVec2::new(x, y));
                info!("window: re-centred with frame {}x{} at ({x}, {y})", frame.0, frame.1);
            }
        }
        return;
    }
    // The owner's own start (no run name, demo or bench, no size) is left to
    // the window manager.
    if !cfg.fullscreen && cfg.window.is_none() && !cfg.automated() {
        *done = true;
        return;
    }
    let list: Vec<_> = monitors.iter().collect();
    if list.is_empty() {
        return;
    }
    let Ok((win_entity, mut window)) = windows.single_mut() else { return };
    let mons: Vec<Mon> = list
        .iter()
        .map(|(_, m, p)| Mon { pos: (m.physical_position.x, m.physical_position.y), size: (m.physical_width, m.physical_height), primary: *p })
        .collect();
    let i = choose(&mons, cfg.screen);
    let (mon_entity, monitor, _) = list[i];
    let mon = mons[i];
    *done = true;
    if cfg.fullscreen {
        window.mode = WindowMode::BorderlessFullscreen(MonitorSelection::Entity(mon_entity));
        info!("window: borderless fullscreen on {:?} {}x{} at {:?}", monitor.name, mon.size.0, mon.size.1, mon.pos);
        return;
    }
    // Wanted physical size: the given one (logical, times the screen's scale),
    // else what the window opened with.
    let want = cfg.window.map_or((window.physical_width(), window.physical_height()), |(w, h)| {
        ((w as f64 * monitor.scale_factor) as u32, (h as f64 * monitor.scale_factor) as u32)
    });
    // The frame around the client area, from the live window.
    let frame = frame_of(win_entity);
    let ((fw, fh), (x, y)) = window_rect(&mon, want, frame);
    window.resolution.set_physical_resolution(fw, fh);
    window.position = WindowPosition::At(IVec2::new(x, y));
    *again = Some(Recentre { frames: 10, mon, size: (fw, fh) });
    info!("window: {fw}x{fh} (wanted {}x{}) frame {}x{} at ({x}, {y}) on {:?} {}x{}", want.0, want.1, frame.0, frame.1, monitor.name, mon.size.0, mon.size.1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversize_shrinks_to_fit_and_keeps_aspect() {
        let (w, h) = fit_size((3840, 2160), (3840, 2160));
        assert!(w <= 3840 && (h as f64) <= 0.9 * 2160.0);
        assert!((w as f64 / h as f64 - 16.0 / 9.0).abs() < 0.01);
        assert_eq!(fit_size((1280, 720), (3840, 2160)), (1280, 720));
    }

    const A: Mon = Mon { pos: (0, 0), size: (3840, 2160), primary: true };

    #[test]
    fn one_monitor_centres_and_uses_it_for_every_choice() {
        let l = [A];
        for s in [Screen::Primary, Screen::Other, Screen::Index(3)] {
            assert_eq!(choose(&l, s), 0);
        }
        // 1280x720 client, 16 px side frames and a 39 px title bar.
        assert_eq!(window_rect(&A, (1280, 720), (16, 39)), ((1280, 720), ((3840 - 1296) / 2, (2160 - 759) / 2)));
    }

    #[test]
    fn second_monitor_to_the_left_has_negative_x() {
        let b = Mon { pos: (-2560, 120), size: (2560, 1440), primary: false };
        let l = [A, b];
        assert_eq!(choose(&l, Screen::Other), 1);
        assert_eq!(choose(&l, Screen::Primary), 0);
        assert_eq!(choose(&l, Screen::Index(0)), 1, "left to right: the left one is 0");
        let ((w, h), (x, y)) = window_rect(&b, (1280, 720), (16, 39));
        assert_eq!((w, h), (1280, 720));
        assert!(x >= -2560 && x + 1296 <= 0 && y >= 120 && y + 759 <= 120 + 1440, "inside the left monitor: {x},{y}");
        // Too big for it: shrunk, and the frame still fits.
        let ((w, h), (x, y)) = window_rect(&b, (3840, 2160), (16, 39));
        assert!(w + 16 <= 2560 && h + 39 <= 1440 && x >= -2560 && y >= 120);
    }

    #[test]
    fn different_sizes_and_the_right_hand_monitor() {
        let c = Mon { pos: (3840, 0), size: (1920, 1080), primary: false };
        let l = [c, A];
        assert_eq!(choose(&l, Screen::Other), 0);
        let ((w, h), (x, y)) = window_rect(&c, (2560, 1440), (16, 39));
        assert!(w + 16 <= 1920 && h + 39 <= 1080 && x >= 3840 && y >= 0, "{w}x{h} at {x},{y}");
        assert!((w as f64 / h as f64 - 16.0 / 9.0).abs() < 0.01);
    }

    #[test]
    fn screen_parses() {
        assert_eq!(Screen::parse("Other"), Some(Screen::Other));
        assert_eq!(Screen::parse("primary"), Some(Screen::Primary));
        assert_eq!(Screen::parse("1"), Some(Screen::Index(1)));
        assert_eq!(Screen::parse("x"), None);
    }
}
