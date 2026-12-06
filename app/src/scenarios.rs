//! Scenarios: save, open, restart (DESIGN item 26).
//!
//! A small FILES window (bottom left until the menu of item 27 exists)
//! holds two buttons:
//!
//! - **Save scenario…** opens a form asking for a name and a short
//!   description. Saving writes `scenarios/<folder>/`: editable rasters and
//!   `scenario.toml`, plus an exact snapshot that opens the world just as
//!   it was (`sim::scenario::save`). A notice says where it went.
//! - **Scenarios… (F3)** opens the scenario menu: Restart (same seed and
//!   knobs) and New seed, then every scenario in `scenarios/` (Earth maps
//!   and generated starts alike) and every save in `saves/`, each with its
//!   name, description and key facts (start age or time saved, seed, mesh
//!   level, life). Clicking one opens it.
//!
//! **No key throws the world away.** Anything that discards the running
//! world (opening a scenario or save, Restart, New seed) first asks
//! "Discard the current world?" with Save first, Discard and Cancel. Quick
//! load is the one key that loads: F9 shows a notice, and F9 again within
//! `DOUBLE_TAP_S` loads; any other key cancels. F5 (quick save) stays a key.
//! Backspace and Enter no longer restart; L no longer changes the
//! biosphere (a scenario chooses it).
//!
//! The description is each `scenario.toml`'s own `description` field: the
//! one source the menu, `scripts/scenarios.ps1 -List` and the docs read.
//!
//! `PLANETSIM_MENU=scenarios`, `save` or `discard` opens that window at
//! start (screenshots and tests).
//!
//! While the form is open the keyboard types into it and nothing else sees
//! the keys (the tools are single letters). Tab switches field, Enter
//! saves, Esc cancels. Esc also closes the confirm and the menu.

use std::time::Instant;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use crate::simthread::{Command, Link, Start, repo_dir};
use crate::windows::{Dock, Win, title_bar};

/// Longest name and description the form takes, characters.
const NAME_MAX: usize = 60;
const DESCRIPTION_MAX: usize = 400;
/// The second F9 must come this soon after the first, seconds.
const DOUBLE_TAP_S: f32 = 1.5;

pub(crate) struct ScenarioMenuPlugin;

impl Plugin for ScenarioMenuPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Files::from_env())
            .add_systems(Startup, spawn.after(crate::ui::spawn_ui))
            .add_systems(PreUpdate, (form_keys, menu_keys).chain().after(bevy::input::InputSystems).before(crate::search::search_keys))
            .add_systems(Update, (show, fill_menu, update_form, update_confirm, hover_colours));
    }
}

/// What is open.
#[derive(Resource, Default)]
pub(crate) struct Files {
    menu: bool,
    /// The menu's list needs reading again (it was just opened).
    stale: bool,
    form: Option<Form>,
    /// An action waiting for "Discard the current world?".
    confirm: Option<Discard>,
}

impl Files {
    /// Nothing open, or the window `PLANETSIM_MENU` names.
    fn from_env() -> Self {
        let mut f = Files::default();
        match crate::util::config::AppConfig::get().menu_name() {
            Some("scenarios") => open_menu(&mut f, true),
            Some("save") => f.form = Some(Form::default()),
            Some("discard") => f.confirm = Some(Discard::Restart(true)),
            _ => {}
        }
        f
    }
}

#[derive(Default)]
struct Form {
    name: String,
    description: String,
    /// Typing into the description (else the name).
    on_description: bool,
    /// Run after saving ("Save first").
    then: Option<Discard>,
}

/// An action that replaces the running world.
#[derive(Clone, Debug)]
enum Discard {
    /// Rebuild with the current knobs: same seed (false) or a new one.
    Restart(bool),
    /// Open a scenario or save, by name.
    Open(Start, String),
}

impl Discard {
    fn what(&self) -> String {
        match self {
            Discard::Restart(false) => "Restart: the same planet again, from the beginning.".into(),
            Discard::Restart(true) => "New seed: a new planet with the same knobs.".into(),
            Discard::Open(_, name) => format!("Open \"{name}\"."),
        }
    }

    fn command(self) -> Command {
        match self {
            Discard::Restart(new_seed) => Command::Restart(new_seed),
            Discard::Open(start, _) => Command::Open(start),
        }
    }
}

/// One line of the menu: a scenario or a save.
#[derive(Clone, Debug)]
struct Entry {
    name: String,
    description: String,
    facts: String,
    /// What opening it does; None: this build can't open it.
    start: Option<Start>,
}

#[derive(Component)]
struct MenuWin;
#[derive(Component)]
struct MenuList;
#[derive(Component)]
struct FormWin;
#[derive(Component)]
struct NameBox;
#[derive(Component)]
struct DescriptionBox;
#[derive(Component)]
struct SaveButton;
#[derive(Component)]
struct ConfirmWin;
#[derive(Component)]
struct ConfirmText;
/// A clickable line whose text brightens under the pointer.
#[derive(Component)]
struct Choice;

fn font(fonts: &crate::ui::UiFonts, size: f32, bold: bool) -> TextFont {
    let f = if bold { &fonts.bold } else { &fonts.regular };
    TextFont { font: f.clone().into(), font_size: FontSize::Px(size), ..default() }
}

fn panel(width: f32) -> (Node, BackgroundColor, BorderColor) {
    use crate::ui::{line, panel_bg};
    (
        Node {
            width: Val::Px(width),
            flex_direction: FlexDirection::Column,
            padding: UiRect::axes(Val::Px(10.0), Val::Px(7.0)),
            row_gap: Val::Px(6.0),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::px(4.0, 4.0, 4.0, 4.0),
            display: Display::None,
            ..default()
        },
        BackgroundColor(panel_bg()),
        BorderColor::all(line()),
    )
}

fn row() -> Node {
    Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(6.0), ..default() }
}

/// A text button: bordered, brightening under the pointer.
fn button<'a>(p: &'a mut ChildSpawnerCommands, label: &str, f: TextFont) -> EntityCommands<'a> {
    use crate::ui::{fg, line};
    let mut e = p.spawn((
        Choice,
        Hovered::default(),
        Node {
            padding: UiRect::axes(Val::Px(8.0), Val::Px(2.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
            ..default()
        },
        BorderColor::all(line()),
    ));
    e.with_children(|b| {
        b.spawn((Text::new(label), f, TextColor(fg())));
    });
    e
}

/// A text box for the form.
fn text_box(p: &mut ChildSpawnerCommands, marker: impl Component, f: TextFont, height: f32, description: bool) {
    use crate::ui::{fg, line};
    p.spawn((
        Hovered::default(),
        Node {
            width: Val::Percent(100.0),
            min_height: Val::Px(height),
            padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
            ..default()
        },
        BorderColor::all(line()),
    ))
    .with_children(|b| {
        b.spawn((marker, Text::new(""), f, TextColor(fg())));
    })
    .observe(move |mut ev: On<PointerClick>, mut files: ResMut<Files>| {
        ev.propagate(false);
        if let Some(form) = &mut files.form {
            form.on_description = description;
        }
    });
}

/// Ask before discarding the world.
fn ask(files: &mut Files, d: Discard) {
    files.menu = false;
    files.form = None;
    files.confirm = Some(d);
}

fn open_menu(files: &mut Files, on: bool) {
    files.form = None;
    files.confirm = None;
    files.menu = on;
    files.stale = on;
}

fn spawn(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{bright, dim};
    let (title, body, small) = (font(&fonts, 12.0, true), font(&fonts, 13.0, false), font(&fonts, 12.0, false));

    // The two buttons.
    let (mut node, bg, border) = panel(0.0);
    node.width = Val::Auto;
    node.display = Display::Flex;
    node.flex_direction = FlexDirection::Row;
    node.column_gap = Val::Px(6.0);
    let mut bar = commands.spawn(({
        let (dock, order) = crate::windows::beside_strip((Dock::Left, 1), (Dock::BottomLeft, 1));
        Win::new("files", dock, order).listed("files")
    }, node, bg, border));
    crate::windows::handle(&mut bar);
    bar.with_children(|p| {
        button(p, "Save scenario…", body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>| {
            ev.propagate(false);
            open_menu(&mut files, false);
            files.form = Some(Form::default());
        });
        button(p, &format!("Scenarios… ({})", crate::keys::key_label(crate::keys::Action::Scenarios)), body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>| {
            ev.propagate(false);
            let on = !files.menu;
            open_menu(&mut files, on);
        });
    });

    // The menu.
    commands.spawn((MenuWin, Win::new("scenarios", Dock::Centre, 1).toggled_by(crate::keys::Action::Scenarios).listed("scenarios"), panel(620.0))).with_children(|p| {
        use crate::keys::{Action, key_label};
        title_bar(p, &format!("SCENARIOS   ({} or {} closes)", key_label(Action::Scenarios), key_label(Action::Close)), title.clone(), bright());
        p.spawn(row()).with_children(|r| {
            button(r, "Restart", body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>| {
                ev.propagate(false);
                ask(&mut files, Discard::Restart(false));
            });
            button(r, "New seed", body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>| {
                ev.propagate(false);
                ask(&mut files, Discard::Restart(true));
            });
            r.spawn((Text::new("keep the knobs; or pick a start below"), small.clone(), TextColor(dim())));
        });
        p.spawn((
            MenuList,
            Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(8.0), max_height: Val::Px(640.0), overflow: Overflow::scroll_y(), ..default() },
        ));
    });

    // Discard the current world?
    commands.spawn((ConfirmWin, Win::new("discard", Dock::Centre, 3).toggled_by(crate::keys::Action::Close), panel(460.0))).with_children(|p| {
        title_bar(p, "DISCARD THE CURRENT WORLD?", title.clone(), bright());
        p.spawn((ConfirmText, Text::new(""), body.clone(), TextColor(crate::ui::fg())));
        p.spawn((Text::new("What happened since the last save is lost."), small.clone(), TextColor(dim())));
        p.spawn(row()).with_children(|r| {
            button(r, "Save first…", body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>| {
                ev.propagate(false);
                let then = files.confirm.take();
                files.form = Some(Form { then, ..default() });
            });
            button(r, "Discard", body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>, link: Res<Link>| {
                ev.propagate(false);
                if let Some(d) = files.confirm.take() {
                    let _ = link.tx.send(d.command());
                }
            });
            button(r, "Cancel", body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>| {
                ev.propagate(false);
                files.confirm = None;
            });
        });
    });

    // The save form.
    commands.spawn((FormWin, Win::new("save-scenario", Dock::Centre, 2).toggled_by(crate::keys::Action::Close), panel(520.0))).with_children(|p| {
        title_bar(p, "SAVE SCENARIO", title.clone(), bright());
        p.spawn((Text::new("Name"), small.clone(), TextColor(dim())));
        text_box(p, NameBox, body.clone(), 18.0, false);
        p.spawn((Text::new("Description (a line or two: what it is, what to try)"), small.clone(), TextColor(dim())));
        text_box(p, DescriptionBox, body.clone(), 54.0, true);
        p.spawn((
            Text::new("Saved to scenarios/: exact on this build, editable maps for later ones.  Tab: next field   Enter: save   Esc: cancel"),
            small.clone(),
            TextColor(dim()),
        ));
        p.spawn(row()).with_children(|r| {
            button(r, "Save", body.clone()).insert(SaveButton).observe(
                |mut ev: On<PointerClick>, mut files: ResMut<Files>, link: Res<Link>| {
                    ev.propagate(false);
                    submit(&mut files, &link);
                },
            );
            button(r, "Cancel", body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>| {
                ev.propagate(false);
                files.form = None;
            });
        });
    });
}

/// Save if the form has a name, then run what was waiting for it.
fn submit(files: &mut Files, link: &Link) {
    let Some(form) = &files.form else { return };
    if form.name.trim().is_empty() {
        return;
    }
    let _ = link.tx.send(Command::SaveScenario(form.name.trim().to_string(), form.description.trim().to_string()));
    if let Some(d) = form.then.clone() {
        let _ = link.tx.send(d.command());
    }
    files.form = None;
}

/// Typing into the form. Runs before everything else reads the keyboard
/// and swallows every key while the form is open.
fn form_keys(mut typed: ResMut<Messages<KeyboardInput>>, mut keys: ResMut<ButtonInput<KeyCode>>, mut files: ResMut<Files>, link: Res<Link>) {
    if files.form.is_none() {
        return;
    }
    let mut enter = false;
    for ev in typed.drain() {
        if ev.state != ButtonState::Pressed {
            continue;
        }
        let Some(form) = &mut files.form else { break };
        let (text, max) = if form.on_description { (&mut form.description, DESCRIPTION_MAX) } else { (&mut form.name, NAME_MAX) };
        match &ev.logical_key {
            Key::Character(c) => {
                for ch in c.chars().filter(|c| !c.is_control()) {
                    if text.chars().count() < max {
                        text.push(ch);
                    }
                }
            }
            Key::Space if text.chars().count() < max => text.push(' '),
            Key::Backspace => {
                text.pop();
            }
            Key::Tab => form.on_description = !form.on_description,
            Key::Enter => enter = true,
            Key::Escape => files.form = None,
            _ => {}
        }
    }
    if enter {
        submit(&mut files, &link);
    }
    keys.reset_all();
}

/// F3 opens and closes the menu; Esc closes the confirm, then the menu;
/// F9 twice loads the quick save. Esc is used up here, so it doesn't also
/// close the inspect panel.
fn menu_keys(mut keys: ResMut<ButtonInput<KeyCode>>, mut files: ResMut<Files>, link: Res<Link>, mut f9: Local<Option<Instant>>) {
    use crate::keys::{Action as A, just};
    if just(A::Scenarios, &keys) && !(files.menu && crate::windows::keeps_shown(A::Scenarios)) {
        let on = !files.menu;
        open_menu(&mut files, on);
    }
    // Menu-bar items (no keys: they discard the world, or open the form).
    if just(A::SaveScenario, &keys) {
        open_menu(&mut files, false);
        files.form = Some(Form::default());
    }
    if just(A::Restart, &keys) {
        ask(&mut files, Discard::Restart(false));
    }
    if just(A::NewSeed, &keys) {
        ask(&mut files, Discard::Restart(true));
    }
    // From the menu, quick load asks like any other open; the key takes
    // a double tap instead.
    if crate::keys::from_menu(A::QuickLoad) {
        let quick = repo_dir("saves").join(format!("quick.{}", sim::snapshot::EXTENSION));
        ask(&mut files, Discard::Open(Start::Load(quick), "the quick save".into()));
        crate::keys::consume(A::QuickLoad, &mut keys);
    }
    if just(A::Close, &keys) && (files.confirm.is_some() || files.form.is_some() || files.menu) {
        if files.confirm.is_some() {
            files.confirm = None;
        } else if files.form.is_some() {
            files.form = None;
        } else {
            files.menu = false;
        }
        crate::keys::consume(A::Close, &mut keys);
    }
    if just(A::QuickLoad, &keys) {
        if f9.is_some_and(|t| t.elapsed().as_secs_f32() <= DOUBLE_TAP_S) {
            *f9 = None;
            let _ = link.tx.send(Command::LoadQuick);
        } else {
            *f9 = Some(Instant::now());
            let again = format!("Press {} again to load the quick save", crate::keys::key_label(A::QuickLoad));
            let _ = link.tx.send(Command::Notice(again));
        }
    } else if keys.get_just_pressed().next().is_some() {
        *f9 = None;
    }
}

/// Show or hide the menu, the confirm and the form.
#[allow(clippy::type_complexity)]
fn show(
    files: Res<Files>,
    mut menu: Query<&mut Node, (With<MenuWin>, Without<FormWin>, Without<ConfirmWin>)>,
    mut form: Query<&mut Node, (With<FormWin>, Without<MenuWin>, Without<ConfirmWin>)>,
    mut confirm: Query<&mut Node, (With<ConfirmWin>, Without<MenuWin>, Without<FormWin>)>,
) {
    let set = |node: &mut Node, on: bool| {
        let d = if on { Display::Flex } else { Display::None };
        if node.display != d {
            node.display = d;
        }
    };
    if let Ok(mut n) = menu.single_mut() {
        set(&mut n, files.menu);
    }
    if let Ok(mut n) = form.single_mut() {
        set(&mut n, files.form.is_some());
    }
    if let Ok(mut n) = confirm.single_mut() {
        set(&mut n, files.confirm.is_some());
    }
}

fn update_confirm(files: Res<Files>, mut text: Query<&mut Text, With<ConfirmText>>) {
    let Some(d) = &files.confirm else { return };
    let want = d.what();
    if let Ok(mut t) = text.single_mut()
        && t.0 != want
    {
        t.0 = want;
    }
}

/// Facts for a scenario: start age or time saved, seed, level, life.
fn scenario_facts(s: &sim::scenario::Summary) -> String {
    let when = match s.time_myr {
        Some(t) => format!("saved at {t:.1} Myr"),
        None if s.generated => "a new planet".into(),
        None if s.epoch_ma > 0.0 => format!("starts {:.0} Ma", s.epoch_ma),
        None => "starts today".into(),
    };
    let exact = if s.exact { "   exact" } else { "" };
    format!("{when}   seed {}   level {}   life {}{exact}", s.seed, s.level, s.life)
}

/// Every scenario and save, scenarios first, each sorted by folder or file.
fn entries() -> Vec<Entry> {
    let mut out = Vec::new();
    for dir in crate::simthread::scenario_dirs() {
        match sim::scenario::Scenario::read(&dir) {
            Ok(s) => {
                let sum = s.summary();
                out.push(Entry { facts: scenario_facts(&sum), name: sum.name, description: sum.description, start: Some(Start::Scenario(dir)) });
            }
            Err(e) => out.push(Entry {
                name: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                description: String::new(),
                facts: format!("can't be read: {e}"),
                start: None,
            }),
        }
    }
    let mut saves: Vec<_> = std::fs::read_dir(repo_dir("saves"))
        .map(|it| it.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == sim::snapshot::EXTENSION)).collect())
        .unwrap_or_default();
    saves.sort();
    for path in saves {
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (facts, start) = match sim::snapshot::peek(&path) {
            Ok(h) => (
                format!(
                    "saved at {:.1} Myr   seed {}   level {}   life {}",
                    h.time_yr / 1e6,
                    h.seed,
                    h.level,
                    if h.lineages > 0 { "alive" } else { "none" }
                ),
                Some(Start::Load(path)),
            ),
            Err(e) => (format!("can't be opened: {e}"), None),
        };
        let (save, load) = (crate::keys::key_label(crate::keys::Action::QuickSave), crate::keys::key_label(crate::keys::Action::QuickLoad));
        let description = if name == "quick" { format!("The quick save ({save}; {load} twice opens it).") } else { format!("A save (Shift+{save}).") };
        out.push(Entry { name, description, facts, start });
    }
    out
}

/// Read the list when the menu opens.
fn fill_menu(mut commands: Commands, mut files: ResMut<Files>, fonts: Res<crate::ui::UiFonts>, list: Query<Entity, With<MenuList>>) {
    use crate::ui::{dim, err, fg};
    if !files.stale {
        return;
    }
    let Ok(list) = list.single() else { return };
    files.stale = false;
    let all = entries();
    commands.entity(list).despawn_related::<Children>();
    commands.entity(list).with_children(|l| {
        if all.is_empty() {
            l.spawn((Text::new("Nothing in scenarios/ or saves/ yet."), font(&fonts, 13.0, false), TextColor(dim())));
        }
        let mut heading = "";
        for e in all {
            let h = if matches!(e.start, Some(Start::Load(_))) { "SAVES" } else { "SCENARIOS" };
            if h != heading {
                heading = h;
                l.spawn((Text::new(h), font(&fonts, 12.0, true), TextColor(dim())));
            }
            let usable = e.start.is_some();
            let mut line = l.spawn((Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(1.0), ..default() }, Hovered::default()));
            if usable {
                line.insert(Choice);
            }
            line.with_children(|r| {
                r.spawn((Text::new(e.name.clone()), font(&fonts, 13.0, true), TextColor(if usable { fg() } else { dim() })));
                r.spawn((Text::new(e.facts.clone()), font(&fonts, 12.0, false), TextColor(if usable { dim() } else { err() })));
                if !e.description.is_empty() {
                    r.spawn((Text::new(e.description.clone()), font(&fonts, 12.0, false), TextColor(dim())));
                }
            });
            if let Some(start) = e.start {
                let name = e.name.clone();
                line.observe(move |mut ev: On<PointerClick>, mut files: ResMut<Files>| {
                    ev.propagate(false);
                    ask(&mut files, Discard::Open(start.clone(), name.clone()));
                });
            }
        }
    });
}

/// The form's text, with a caret in the field being typed into; Save is
/// dim until there is a name.
#[allow(clippy::type_complexity)]
fn update_form(
    files: Res<Files>,
    mut name: Query<&mut Text, (With<NameBox>, Without<DescriptionBox>)>,
    mut description: Query<&mut Text, (With<DescriptionBox>, Without<NameBox>)>,
    save: Query<&Children, With<SaveButton>>,
    mut colours: Query<&mut TextColor>,
) {
    let Some(form) = &files.form else { return };
    let caret = |s: &str, on: bool| if on { format!("{s}▏") } else { s.to_string() };
    let want = (caret(&form.name, !form.on_description), caret(&form.description, form.on_description));
    if let Ok(mut t) = name.single_mut()
        && t.0 != want.0
    {
        t.0 = want.0;
    }
    if let Ok(mut t) = description.single_mut()
        && t.0 != want.1
    {
        t.0 = want.1;
    }
    let ready = !form.name.trim().is_empty();
    for children in &save {
        for c in children.iter() {
            if let Ok(mut tc) = colours.get_mut(c) {
                let want = if ready { crate::ui::bright() } else { crate::ui::dim() };
                if tc.0 != want {
                    tc.0 = want;
                }
            }
        }
    }
}

/// Clickable lines and buttons brighten under the pointer.
#[allow(clippy::type_complexity)]
fn hover_colours(hovered: Query<(&Hovered, &Children), (With<Choice>, Changed<Hovered>)>, mut colours: Query<&mut TextColor>) {
    for (hover, children) in &hovered {
        // The first text (a name or a button label) carries the highlight.
        if let Some(&first) = children.first()
            && let Ok(mut tc) = colours.get_mut(first)
        {
            tc.0 = if hover.get() { crate::ui::bright() } else { crate::ui::fg() };
        }
    }
}
