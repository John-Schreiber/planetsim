//! The app's colours, from `app/assets/theme.toml` (docs/deprecated/data-tables.md,
//! step C). The file is compiled in; in dev builds (`--features dev`) it is
//! also watched, and saving it recolours the running app.
//!
//! Callers keep using the role functions in `ui` (`ui::fg()`, …) and
//! `theme::get()` for the rest; nothing caches a colour across frames
//! except spawned UI, which `hot_reload` repaints.

use std::sync::{OnceLock, RwLock};

use serde::Deserialize;

/// The file compiled into every build.
const BUILTIN: &str = include_str!("../../assets/theme.toml");

/// An sRGB colour, `0xRRGGBB`, read from `"#rrggbb"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hex(pub u32);

impl<'de> Deserialize<'de> for Hex {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let digits = s.strip_prefix('#').filter(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()));
        match digits {
            Some(h) => Ok(Hex(u32::from_str_radix(h, 16).map_err(serde::de::Error::custom)?)),
            None => Err(serde::de::Error::custom(format!("colour {s:?} is not \"#rrggbb\""))),
        }
    }
}

impl Hex {
    pub fn color(self) -> bevy::color::Color {
        crate::ui::hex(self.0)
    }
    pub fn rgb(self) -> crate::ui::raster::Rgb {
        crate::ui::raster::hex(self.0)
    }
}

/// Every colour role the app draws with (see the comments in theme.toml).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub panel_bg: Hex,
    pub panel_alpha: f32,
    pub line: Hex,
    pub fg: Hex,
    pub dim: Hex,
    pub bright: Hex,
    pub ok: Hex,
    pub err: Hex,
    pub info: Hex,
    pub future: Hex,
    pub loss: Hex,
    pub milestone_dot: Hex,
    pub tree_gutter: Hex,
    pub living: Hex,
    pub extinct: Hex,
    pub taxon: Hex,
    pub r#trait: Hex,
    pub word: Hex,
    pub latin: Hex,
    pub hover: Hex,
    pub wind_slow: Hex,
    pub wind_fast: Hex,
    pub current_slow: Hex,
    pub current_fast: Hex,
}

impl Theme {
    pub fn parse(text: &str) -> Result<Theme, String> {
        let t: Theme = toml::from_str(text).map_err(|e| e.to_string())?;
        if !(0.0..=1.0).contains(&t.panel_alpha) {
            return Err(format!("panel_alpha {} is outside 0–1", t.panel_alpha));
        }
        Ok(t)
    }

    /// The panel background with its opacity.
    pub fn panel(&self) -> bevy::color::Color {
        use bevy::color::Alpha;
        self.panel_bg.color().with_alpha(self.panel_alpha)
    }

    /// Each role's colour as UI components hold it, for repainting.
    #[cfg(feature = "dev")]
    fn ui_colours(&self) -> Vec<bevy::color::Color> {
        let mut v = vec![self.panel()];
        v.extend(
            [
                self.line, self.fg, self.dim, self.bright, self.ok, self.err, self.info, self.future, self.loss,
                self.milestone_dot, self.tree_gutter, self.living, self.extinct, self.taxon, self.r#trait, self.word,
                self.latin, self.hover,
            ]
            .map(Hex::color),
        );
        v
    }
}

fn cell() -> &'static RwLock<Theme> {
    static CURRENT: OnceLock<RwLock<Theme>> = OnceLock::new();
    CURRENT.get_or_init(|| {
        RwLock::new(Theme::parse(BUILTIN).unwrap_or_else(|e| panic!("app/assets/theme.toml: {e}")))
    })
}

/// The current theme.
pub fn get() -> Theme {
    *cell().read().unwrap_or_else(|p| p.into_inner())
}

/// Adds the theme's hot reload in dev builds; nothing in release.
pub struct ThemePlugin;

impl bevy::app::Plugin for ThemePlugin {
    fn build(&self, _app: &mut bevy::app::App) {
        #[cfg(feature = "dev")]
        {
            use bevy::prelude::IntoScheduleConfigs;
            _app.add_systems(bevy::app::Update, (hot_reload, hot_reload_palette).in_set(crate::AppSet::Ui));
        }
    }
}

/// Dev builds: reload theme.toml when it changes on disk (polled twice a
/// second), and repaint spawned UI by swapping each old role colour for its
/// new one. A file that fails to parse is reported and ignored.
#[cfg(feature = "dev")]
pub fn hot_reload(
    time: bevy::prelude::Res<bevy::prelude::Time>,
    mut state: bevy::prelude::Local<(f32, Option<std::time::SystemTime>)>,
    mut texts: bevy::prelude::Query<&mut bevy::prelude::TextColor>,
    mut backgrounds: bevy::prelude::Query<&mut bevy::prelude::BackgroundColor>,
    mut borders: bevy::prelude::Query<&mut bevy::prelude::BorderColor>,
    mut links: bevy::prelude::Query<&mut crate::ui::guide::LinkWord>,
) {
    const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/theme.toml");
    let now = time.elapsed_secs();
    if now < state.0 {
        return;
    }
    state.0 = now + 0.5;
    let Ok(modified) = std::fs::metadata(PATH).and_then(|m| m.modified()) else { return };
    let first = state.1.is_none();
    if state.1 == Some(modified) {
        return;
    }
    state.1 = Some(modified);
    if first {
        return;
    }
    let new = match std::fs::read_to_string(PATH).map_err(|e| e.to_string()).and_then(|s| Theme::parse(&s)) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("theme: keeping the old colours, theme.toml failed to load: {e}");
            return;
        }
    };
    let old = get();
    if old == new {
        return;
    }
    *cell().write().unwrap_or_else(|p| p.into_inner()) = new;
    let pairs: Vec<_> = old.ui_colours().into_iter().zip(new.ui_colours()).collect();
    let swap = |c: &mut bevy::color::Color| {
        if let Some((_, n)) = pairs.iter().find(|(o, _)| o == c) {
            *c = *n;
        }
    };
    for mut t in &mut texts {
        swap(&mut t.0);
    }
    for mut b in &mut backgrounds {
        swap(&mut b.0);
    }
    for mut b in &mut borders {
        let b = &mut *b;
        for c in [&mut b.top, &mut b.right, &mut b.bottom, &mut b.left] {
            swap(c);
        }
    }
    for mut l in &mut links {
        swap(&mut l.base);
    }
    eprintln!("theme: reloaded theme.toml");
}

/// Dev builds: reload the map palette (`crates/sim/data/palette.toml`)
/// when it changes on disk, polled twice a second. The sim thread colours
/// the next published frame with it (within 0.1 s, paused or not), and the
/// legend rebuilds when `sim::palette::generation` moves. A file that fails
/// to parse is reported and ignored.
#[cfg(feature = "dev")]
pub fn hot_reload_palette(
    time: bevy::prelude::Res<bevy::prelude::Time>,
    mut state: bevy::prelude::Local<(f32, Option<std::time::SystemTime>)>,
) {
    const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../crates/sim/data/palette.toml");
    let now = time.elapsed_secs();
    if now < state.0 {
        return;
    }
    state.0 = now + 0.5;
    let Ok(modified) = std::fs::metadata(PATH).and_then(|m| m.modified()) else { return };
    let first = state.1.is_none();
    if state.1 == Some(modified) {
        return;
    }
    state.1 = Some(modified);
    if first {
        return;
    }
    match std::fs::read_to_string(PATH).map_err(|e| e.to_string()).and_then(|s| sim::palette::replace(&s)) {
        Ok(()) => eprintln!("palette: reloaded palette.toml"),
        Err(e) => eprintln!("palette: keeping the old colours, palette.toml failed to load: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_loads() {
        Theme::parse(BUILTIN).unwrap();
    }

    /// The move out of Rust kept every colour (the values before step C).
    #[test]
    fn builtin_keeps_phosphor_amber() {
        let t = Theme::parse(BUILTIN).unwrap();
        let roles = [
            (t.panel_bg, 0x20190f), (t.line, 0x33281a), (t.fg, 0xc79a5b), (t.dim, 0x80653f),
            (t.bright, 0xe0b97c), (t.ok, 0x9c9f5e), (t.err, 0xc9694a), (t.info, 0xa08560),
            (t.future, 0x9fb57a), (t.loss, 0xa0705a), (t.milestone_dot, 0xf0e8d8), (t.tree_gutter, 0x241c12),
            (t.living, 0xa9c07a), (t.extinct, 0xb57d62), (t.taxon, 0xd9c28c), (t.r#trait, 0x8fb4c2),
            (t.word, 0xd8ab6c), (t.latin, 0xb59468), (t.hover, 0xfff0c8),
        ];
        for (i, (got, want)) in roles.iter().enumerate() {
            assert_eq!(got.0, *want, "role {i}");
        }
        assert_eq!(t.panel_alpha, 1.0);
    }

    #[test]
    fn unknown_or_missing_roles_fail() {
        let extra = format!("{BUILTIN}\nsparkle = \"#ffffff\"\n");
        assert!(Theme::parse(&extra).is_err());
        let missing: String = BUILTIN.lines().filter(|l| !l.starts_with("hover")).collect::<Vec<_>>().join("\n");
        assert!(Theme::parse(&missing).is_err());
    }

    #[test]
    fn bad_colours_fail() {
        for bad in ["\"20190f\"", "\"#20190\"", "\"#2019zz\""] {
            let text = BUILTIN.replace("\"#20190f\"", bad);
            assert!(Theme::parse(&text).is_err(), "{bad}");
        }
    }
}
