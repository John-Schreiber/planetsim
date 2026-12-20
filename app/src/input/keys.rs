//! The key table (DESIGN item 25): `assets/controls.toml` binds every
//! action to its keys and labels it, and holds the camera's feel. Code asks
//! by action (`just(Action::Pause, &keys)`); the help bar is built from the
//! same rows (`help_line`), so a key changes in one place.
//!
//! A binding is a key position (`KeyCode`) with an optional Alt or Ctrl.
//! Shift is not part of a binding: actions read it as a variant (Shift
//! lowers a knob). A binding without Alt doesn't fire while Alt is held, so
//! Alt+R (a knob) doesn't also move the camera back.
//!
//! The action ids are listed once in `actions!`; a test checks that the
//! table has exactly those. The README's key tables are generated from the
//! same rows (`readme_matches_the_table`; `PLANETSIM_BLESS=1` rewrites them).

use std::sync::{Mutex, OnceLock};

use bevy::prelude::*;

macro_rules! actions {
    ($($v:ident = $s:literal),* $(,)?) => {
        /// Everything a key can do.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(crate) enum Action { $($v),* }
        impl Action {
            pub(crate) const ALL: &[Action] = &[$(Action::$v),*];
            pub(crate) fn id(self) -> &'static str {
                match self { $(Action::$v => $s),* }
            }
        }
    };
}

actions! {
    Pause = "pause", Slower = "slower", Faster = "faster",
    MoveForward = "move_forward", MoveLeft = "move_left", MoveBack = "move_back", MoveRight = "move_right",
    AltitudeUp = "altitude_up", AltitudeDown = "altitude_down", HomeView = "home_view", Spin = "spin",
    Focus = "focus", RollLeft = "roll_left", RollRight = "roll_right",
    WalkEye = "walk_eye", Crouch = "crouch",
    View1 = "view_1", View2 = "view_2", View3 = "view_3", View4 = "view_4",
    LayerTerrain = "layer_terrain", LayerPrecipitation = "layer_precipitation", LayerTemperature = "layer_temperature",
    LayerPlates = "layer_plates", LayerFertility = "layer_fertility", LayerLife = "layer_life", LayerCoast = "layer_coast",
    Map = "map", ReliefDown = "relief_down", ReliefUp = "relief_up", DayNight = "day_night", Flow = "flow",
    Animals = "animals", Topo = "topo", SpaceView = "space_view", Fullscreen = "fullscreen", Mute = "mute",
    Impact = "impact", Shower = "shower", Raise = "raise", Plume = "plume", Cull = "cull", Ignite = "ignite",
    Carry = "carry", BrushSmaller = "brush_smaller", BrushLarger = "brush_larger", NextTool = "next_tool",
    KnobRotation = "knob_rotation", KnobCo2 = "knob_co2", KnobObliquity = "knob_obliquity", KnobSolar = "knob_solar",
    KnobPlumes = "knob_plumes", KnobOcean = "knob_ocean", KnobImpacts = "knob_impacts", KnobVigor = "knob_vigor",
    KnobN2 = "knob_n2", KnobsPanel = "knobs_panel",
    ShowPanels = "show_panels", ResetLayout = "reset_layout",
    Tree = "tree", Search = "search", Scenarios = "scenarios", SaveScenario = "save_scenario",
    QuickSave = "quick_save", QuickLoad = "quick_load",
    Close = "close", Help = "help",
    Restart = "restart", NewSeed = "new_seed", OpenScenario = "open_scenario",
}

/// The camera's feel (`[camera]`).
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CameraFeel {
    pub(crate) look_sensitivity: f32,
    pub(crate) invert_y: bool,
    pub(crate) move_speed: f32,
    pub(crate) altitude_rate: f32,
    pub(crate) mouselook_from: f32,
    pub(crate) roll_rate: f32,
    pub(crate) focus_altitude: f32,
    #[serde(default = "default_eye_height_m")]
    pub(crate) eye_height_m: f32,
    #[serde(default = "default_crouch_height_m")]
    pub(crate) crouch_height_m: f32,
    #[serde(default = "default_walk_speed_m_s")]
    pub(crate) walk_speed_m_s: f32,
}

fn default_eye_height_m() -> f32 {
    1.7
}
fn default_crouch_height_m() -> f32 {
    0.4
}
fn default_walk_speed_m_s() -> f32 {
    1.6
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    action: String,
    keys: Vec<String>,
    label: String,
    #[serde(default)]
    help: String,
    #[serde(default)]
    menu_only: bool,
    /// The README section; a row without one is in the previous row's.
    #[serde(default)]
    section: String,
    /// A knob action's sim knob and step ("*1.25", "+3").
    #[serde(default)]
    knob: Option<String>,
    #[serde(default)]
    nudge: Option<String>,
}

/// How a knob action moves its knob; Shift goes the other way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Nudge {
    Times(f64),
    Plus(f64),
}

/// A knob action: which knob, by how much.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KnobNudge {
    pub(crate) action: Action,
    pub(crate) knob: &'static str,
    pub(crate) nudge: Nudge,
}

fn parse_nudge(s: &str) -> Option<Nudge> {
    let s = s.trim();
    let n = |t: &str| t.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    if let Some(t) = s.strip_prefix('*') {
        n(t).filter(|v| *v > 0.0 && *v != 1.0).map(Nudge::Times)
    } else {
        s.strip_prefix('+').and_then(n).filter(|v| *v != 0.0).map(Nudge::Plus)
    }
}

/// A mouse input, listed for the docs only (the camera and tools read the
/// mouse directly).
#[allow(dead_code)]
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pointer {
    pub(crate) input: String,
    pub(crate) label: String,
    pub(crate) section: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    hint_strip: bool,
    section: Vec<SectionTitle>,
    camera: CameraFeel,
    #[serde(default)]
    pointer: Vec<Pointer>,
    key: Vec<Row>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Binding {
    code: KeyCode,
    alt: bool,
    ctrl: bool,
}

/// One action's row, resolved.
#[derive(Clone, Debug)]
pub(crate) struct Bound {
    pub(crate) action: Action,
    bindings: Vec<Binding>,
    names: Vec<String>,
    pub(crate) label: String,
    help: String,
    #[allow(dead_code)]
    pub(crate) menu_only: bool,
    #[allow(dead_code)]
    pub(crate) section: String,
}

#[derive(Debug)]
pub(crate) struct Controls {
    pub(crate) camera: CameraFeel,
    rows: Vec<Bound>,
    #[allow(dead_code)]
    pointers: Vec<Pointer>,
    nudges: Vec<KnobNudge>,
    /// (section id, title), in sheet order.
    sections: Vec<(String, String)>,
    /// Show the one-line hint strip (`help_line`) along the bottom.
    pub(crate) hint_strip: bool,
}

/// A section's title, for the key sheet.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SectionTitle {
    id: String,
    title: String,
}

macro_rules! key_names {
    ($($k:ident),* $(,)?) => {
        fn key_code(name: &str) -> Option<KeyCode> {
            match name { $(stringify!($k) => Some(KeyCode::$k),)* _ => None }
        }
    };
}

key_names! {
    KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM,
    KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
    Space, Tab, Escape, Enter, Backspace, Comma, Period, Minus, Equal, Slash, Backslash,
    Semicolon, Quote, Backquote, BracketLeft, BracketRight,
    Home, End, PageUp, PageDown, Insert, Delete, ArrowUp, ArrowDown, ArrowLeft, ArrowRight,
}

/// How a key is written for the player: `KeyR` → `R`, `Digit1` → `1`,
/// `Comma` → `,`, `PageUp` → `PgUp`.
fn display(name: &str) -> String {
    let short = match name {
        "Space" => "space",
        "Escape" => "Esc",
        "Comma" => ",",
        "Period" => ".",
        "Minus" => "-",
        "Equal" => "=",
        "Slash" => "/",
        "Backslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Backquote" => "`",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "PageUp" => "PgUp",
        "PageDown" => "PgDn",
        "Backspace" => "Bksp",
        _ => "",
    };
    if !short.is_empty() {
        return short.into();
    }
    name.strip_prefix("Key").or_else(|| name.strip_prefix("Digit")).unwrap_or(name).to_string()
}

fn parse_binding(s: &str) -> Result<(Binding, String), String> {
    let (mut alt, mut ctrl, mut rest) = (false, false, s);
    loop {
        if let Some(r) = rest.strip_prefix("Alt+") {
            (alt, rest) = (true, r);
        } else if let Some(r) = rest.strip_prefix("Ctrl+") {
            (ctrl, rest) = (true, r);
        } else {
            break;
        }
    }
    let code = key_code(rest).ok_or_else(|| format!("no key named {rest:?}"))?;
    let shown = format!("{}{}{}", if ctrl { "Ctrl+" } else { "" }, if alt { "Alt+" } else { "" }, display(rest));
    Ok((Binding { code, alt, ctrl }, shown))
}

/// Parse a controls file: every action exactly once, known keys, and no
/// key bound twice (with the same modifiers).
fn parse(text: &str) -> Result<Controls, String> {
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    let mut nudges = Vec::new();
    for r in file.key {
        let action = Action::ALL.iter().copied().find(|a| a.id() == r.action).ok_or_else(|| format!("unknown action {:?}", r.action))?;
        if rows.iter().any(|b: &Bound| b.action == action) {
            return Err(format!("action {:?} appears twice", r.action));
        }
        if r.menu_only && !r.keys.is_empty() {
            return Err(format!("{:?} is menu-only and can't have keys", r.action));
        }
        let mut bindings = Vec::new();
        let mut names = Vec::new();
        for k in &r.keys {
            let (b, shown) = parse_binding(k).map_err(|e| format!("{}: {e}", r.action))?;
            if let Some(other) = rows.iter().find(|o: &&Bound| o.bindings.contains(&b)) {
                return Err(format!("{k} is bound to both {:?} and {:?}", other.action.id(), r.action));
            }
            bindings.push(b);
            names.push(shown);
        }
        match (&r.knob, &r.nudge) {
            (None, None) => {}
            (Some(k), Some(n)) => {
                let knob = sim::knobs::all_knobs().find(|x| x.key == k).ok_or_else(|| format!("{:?}: no knob {k:?}", r.action))?;
                let nudge = parse_nudge(n).ok_or_else(|| format!("{:?}: nudge {n:?} is not \"*factor\" or \"+step\"", r.action))?;
                nudges.push(KnobNudge { action, knob: knob.key, nudge });
            }
            _ => return Err(format!("{:?}: knob and nudge go together", r.action)),
        }
        let section = if !r.section.is_empty() {
            r.section
        } else {
            rows.last().map(|b: &Bound| b.section.clone()).ok_or_else(|| format!("{:?}: the first row needs a section", r.action))?
        };
        rows.push(Bound { action, bindings, names, label: r.label, help: r.help, menu_only: r.menu_only, section });
    }
    if let Some(missing) = Action::ALL.iter().find(|a| !rows.iter().any(|r| r.action == **a)) {
        return Err(format!("action {:?} has no row", missing.id()));
    }
    let c = &file.camera;
    if !(c.look_sensitivity > 0.0
        && c.move_speed > 0.0
        && c.altitude_rate > 0.0
        && c.roll_rate > 0.0
        && c.focus_altitude > 0.0
        && (0.0..1.0).contains(&c.mouselook_from))
    {
        return Err("[camera]: sensitivity, rates and focus_altitude must be positive and mouselook_from in 0..1".into());
    }
    if let Some(p) = file.pointer.iter().find(|p| !rows.iter().any(|r| r.section == p.section)) {
        return Err(format!("pointer {:?}: no key row is in section {:?}", p.input, p.section));
    }
    let mut sections = Vec::new();
    for s in file.section {
        if !rows.iter().any(|r| r.section == s.id) {
            return Err(format!("section {:?}: no row is in it", s.id));
        }
        sections.push((s.id, s.title));
    }
    if let Some(r) = rows.iter().find(|r| !sections.iter().any(|(id, _)| *id == r.section)) {
        return Err(format!("section {:?} has no title (add a [[section]])", r.section));
    }
    Ok(Controls { camera: file.camera, rows, pointers: file.pointer, nudges, sections, hint_strip: file.hint_strip })
}

/// The shipped controls.
pub(crate) fn controls() -> &'static Controls {
    static C: OnceLock<Controls> = OnceLock::new();
    C.get_or_init(|| parse(include_str!("../../assets/controls.toml")).unwrap_or_else(|e| panic!("assets/controls.toml: {e}")))
}

impl Controls {
    fn row(&self, a: Action) -> &Bound {
        self.rows.iter().find(|r| r.action == a).expect("every action has a row (checked at load)")
    }
}

fn mods_match(b: &Binding, keys: &ButtonInput<KeyCode>) -> bool {
    let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    b.alt == alt && b.ctrl == ctrl
}

// Presses from the menus (`menus.rs`): queued by a click, live for the
// whole of the next frame (`advance_presses` runs in `First`), so every
// system that answers the key answers the menu, wherever it runs.
static QUEUED: Mutex<Vec<(Action, bool)>> = Mutex::new(Vec::new());
static NOW: Mutex<Vec<(Action, bool)>> = Mutex::new(Vec::new());

/// Press `a` (with Shift or not) for one frame, as a menu does.
pub(crate) fn press(a: Action, shift: bool) {
    QUEUED.lock().unwrap().push((a, shift));
}

/// Make the queued presses this frame's (a `First` system).
pub(crate) fn advance_presses() {
    let queued = std::mem::take(&mut *QUEUED.lock().unwrap());
    *NOW.lock().unwrap() = queued;
}

/// The menu pressed `a` this frame.
pub(crate) fn from_menu(a: Action) -> bool {
    NOW.lock().unwrap().iter().any(|(x, _)| *x == a)
}

/// A menu pressed anything this frame.
pub(crate) fn from_menu_any() -> bool {
    !NOW.lock().unwrap().is_empty()
}

/// The action's key went down this frame, or a menu pressed it.
pub(crate) fn just(a: Action, keys: &ButtonInput<KeyCode>) -> bool {
    from_menu(a) || controls().row(a).bindings.iter().any(|b| keys.just_pressed(b.code) && mods_match(b, keys))
}

/// The action's key is held (a menu press holds it for one frame).
pub(crate) fn held(a: Action, keys: &ButtonInput<KeyCode>) -> bool {
    from_menu(a) || controls().row(a).bindings.iter().any(|b| keys.pressed(b.code) && mods_match(b, keys))
}

/// Use up the action's press, so later systems don't see it.
pub(crate) fn consume(a: Action, keys: &mut ButtonInput<KeyCode>) {
    NOW.lock().unwrap().retain(|(x, _)| *x != a);
    for b in &controls().row(a).bindings {
        keys.clear_just_pressed(b.code);
    }
}

/// Shift is down (the variant most actions offer), or a menu pressed an
/// action's Shift variant this frame.
pub(crate) fn shift(keys: &ButtonInput<KeyCode>) -> bool {
    keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) || NOW.lock().unwrap().iter().any(|(_, s)| *s)
}

/// The key sheet (H): per section (title, then rows of keys and what they
/// do), mouse inputs first, then every action that has a key.
pub(crate) fn sheet() -> Vec<(String, Vec<(String, String)>)> {
    let c = controls();
    c.sections
        .iter()
        .map(|(id, title)| {
            let mut rows: Vec<(String, String)> = c.pointers.iter().filter(|p| p.section == *id).map(|p| (p.input.clone(), p.label.clone())).collect();
            rows.extend(c.rows.iter().filter(|r| r.section == *id && !r.names.is_empty()).map(|r| (r.names.join(" / "), r.label.clone())));
            (title.clone(), rows)
        })
        .collect()
}

/// The knob actions, in table order: the knobs panel and the knob keys.
pub(crate) fn knob_nudges() -> &'static [KnobNudge] {
    &controls().nudges
}

/// The action's label from the table.
pub(crate) fn label(a: Action) -> &'static str {
    &controls().row(a).label
}

/// The camera's feel.
pub(crate) fn camera() -> &'static CameraFeel {
    &controls().camera
}

/// The action's first key as shown to the player ("Alt+R"), or "".
pub(crate) fn key_label(a: Action) -> String {
    controls().row(a).names.first().cloned().unwrap_or_default()
}

/// Join keys of one help group: "1-7" for a run of digits, "Alt+RCT" for
/// single letters under one modifier, else spaced.
fn join_keys(names: &[String]) -> String {
    let digits: Vec<u32> = names.iter().filter_map(|n| n.parse().ok()).collect();
    if names.len() > 2 && digits.len() == names.len() && digits.windows(2).all(|w| w[1] == w[0] + 1) {
        return format!("{}-{}", digits[0], digits[digits.len() - 1]);
    }
    let split: Vec<(&str, &str)> = names.iter().map(|n| n.rsplit_once('+').map_or(("", n.as_str()), |(m, k)| (m, k))).collect();
    if names.len() > 1 && split.iter().all(|(m, k)| *m == split[0].0 && k.chars().count() == 1) {
        let prefix = if split[0].0.is_empty() { String::new() } else { format!("{}+", split[0].0) };
        return prefix + &split.iter().map(|(_, k)| *k).collect::<String>();
    }
    names.join(" ")
}

/// The hint strip (`hint_strip`): (keys, what) per help group, in table
/// order.
pub(crate) fn help_line() -> Vec<(String, String)> {
    let mut out: Vec<(Vec<String>, String)> = Vec::new();
    for r in &controls().rows {
        if r.help.is_empty() || r.names.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some((names, help)) if *help == r.help => names.push(r.names[0].clone()),
            _ => out.push((vec![r.names[0].clone()], r.help.clone())),
        }
    }
    out.into_iter().map(|(names, help)| (join_keys(&names), help)).collect()
}

/// A README table for one section: the mouse rows, then the key rows in
/// table order. Menu-only actions show "menu".
#[cfg(test)]
fn section_table(c: &Controls, section: &str) -> String {
    let mut s = String::from("| Key | Action |\n|-----|--------|\n");
    for p in c.pointers.iter().filter(|p| p.section == section) {
        s += &format!("| {} | {} |\n", p.input, p.label);
    }
    for r in c.rows.iter().filter(|r| r.section == section) {
        let keys = if r.menu_only || r.names.is_empty() { "menu".to_string() } else { r.names.join(" / ") };
        s += &format!("| {} | {} |\n", keys.replace('|', "\\|"), r.label);
    }
    s
}

/// The README with every `<!-- keys: <section> -->` … `<!-- end keys -->`
/// block regenerated; errors on a section with no block or a block with no
/// section.
#[cfg(test)]
fn readme_with_tables(c: &Controls, readme: &str) -> Result<String, String> {
    const OPEN: &str = "<!-- keys: ";
    const END: &str = "<!-- end keys -->";
    let mut out = String::new();
    let mut rest = readme;
    let mut seen: Vec<String> = Vec::new();
    while let Some(i) = rest.find(OPEN) {
        let head_end = rest[i..].find("-->").ok_or("unclosed keys marker")? + i + 3;
        let section = rest[i + OPEN.len()..head_end - 3].trim().to_string();
        let end = rest[head_end..].find(END).ok_or_else(|| format!("keys: {section} has no end marker"))? + head_end;
        if !c.rows.iter().any(|r| r.section == section) {
            return Err(format!("README block for section {section:?}, which controls.toml doesn't have"));
        }
        out += &rest[..head_end];
        out += "\n";
        out += &section_table(c, &section);
        out += END;
        rest = &rest[end + END.len()..];
        seen.push(section);
    }
    out += rest;
    if let Some(r) = c.rows.iter().find(|r| !seen.contains(&r.section)) {
        return Err(format!("README has no <!-- keys: {} --> block", r.section));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The README's key tables are generated from controls.toml. Run with
    /// `PLANETSIM_BLESS=1` to rewrite them after changing the table.
    #[test]
    fn readme_matches_the_table() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../README.md");
        let raw = std::fs::read_to_string(path).unwrap();
        let crlf = raw.contains("\r\n");
        let readme = raw.replace("\r\n", "\n");
        let want = readme_with_tables(controls(), &readme).unwrap();
        if want == readme {
            return;
        }
        if std::env::var_os("PLANETSIM_BLESS").is_some() {
            std::fs::write(path, if crlf { want.replace('\n', "\r\n") } else { want }).unwrap();
            return;
        }
        panic!("README.md's key tables differ from app/assets/controls.toml; rerun this test with PLANETSIM_BLESS=1 to regenerate them");
    }

    #[test]
    fn shipped_controls_parse() {
        let c = controls();
        assert_eq!(c.rows.len(), Action::ALL.len());
        let help = help_line();
        assert!(help.iter().any(|(k, w)| k == "1-7" && w == "layers"), "{help:?}");
        assert!(help.iter().any(|(k, _)| k == "WARS"), "{help:?}");
        assert_eq!(key_label(Action::QuickSave), "F5");
        // Nothing that discards the world has a key.
        for a in [Action::Restart, Action::NewSeed, Action::OpenScenario] {
            assert!(c.row(a).menu_only && key_label(a).is_empty());
        }
    }

    #[test]
    fn bad_tables_are_refused() {
        let ok = include_str!("../../assets/controls.toml");
        let twice = ok.replace("keys = [\"KeyO\"]", "keys = [\"KeyZ\"]");
        assert!(parse(&twice).unwrap_err().contains("bound to both"));
        let unknown = ok.replace("keys = [\"KeyO\"]", "keys = [\"KeyÖ\"]");
        assert!(parse(&unknown).unwrap_err().contains("no key named"));
        let missing = ok.replace("action = \"spin\"", "action = \"spinn\"");
        assert!(parse(&missing).unwrap_err().contains("unknown action"));
        let knob = ok.replace("knob = \"planet.co2\"", "knob = \"planet.co3\"");
        assert!(parse(&knob).unwrap_err().contains("no knob"));
        let nudge = ok.replace("nudge = \"+3\"", "nudge = \"3\"");
        assert!(parse(&nudge).unwrap_err().contains("is not"));
        assert_eq!(knob_nudges().len(), 9);
        let untitled = ok.replace("id = \"files\"", "id = \"filez\"");
        assert!(parse(&untitled).unwrap_err().contains("no row is in it"));
        // A README missing a section's block, or with a block for no section.
        assert!(readme_with_tables(controls(), "no tables").unwrap_err().contains("no <!-- keys:"));
        let stray = "<!-- keys: nowhere -->\n<!-- end keys -->";
        assert!(readme_with_tables(controls(), stray).unwrap_err().contains("doesn't have"));
    }
}
