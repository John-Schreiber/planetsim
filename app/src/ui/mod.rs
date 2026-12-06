//! User interface: HUD panels, theme, window manager, menus, field guide,
//! tree of life, forecast fans, and dialogs.

pub(crate) mod fan;
pub(crate) mod guide;
pub(crate) mod hud;
pub(crate) mod inspect;
pub(crate) mod knobpanel;
pub(crate) mod lore;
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
