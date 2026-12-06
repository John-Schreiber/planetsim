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

use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use crate::sim_bridge::simthread::{Command, Link, Start, repo_dir};
use crate::ui::text_input::{TextFilter, TextInput, focus_only};
use crate::ui::windows::{Dock, Win, title_bar};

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
            .add_systems(PreUpdate, menu_keys.after(crate::ui::text_input::drive_text_inputs).after(crate::ui::menus::MenuClose))
            .add_systems(Update, (show, fill_menu, update_form, update_confirm, hover_colours).in_set(crate::AppSet::Ui));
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
            Some("save") => f.form = Some(Form::open(None)),
            Some("discard") => f.confirm = Some(Discard::Restart(true)),
            _ => {}
        }
        f
    }
}

#[derive(Default)]
struct Form {
    /// Run after saving ("Save first").
    then: Option<Discard>,
    /// Newly opened: reset and focus the name field on the next update.
    fresh: bool,
}

impl Form {
    fn open(then: Option<Discard>) -> Self {
        Self { then, fresh: true }
    }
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

fn panel(width: f32) -> (Node, BackgroundColor, BorderColor) {
    let (mut node, bg, border) = crate::ui::widgets::panel_bundle((width > 0.0).then_some(Val::Px(width)));
    node.row_gap = Val::Px(6.0);
    node.display = Display::None;
    (node, bg, border)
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
fn text_box<M: Component>(
    p: &mut ChildSpawnerCommands,
    marker: M,
    f: TextFont,
    height: f32,
    filter: TextFilter,
    max_len: usize,
) {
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
        b.spawn((marker, TextInput::new(filter, Some(max_len)), Text::new(""), f, TextColor(fg())));
    })
    .observe(|mut ev: On<PointerClick>, mut inputs: Query<(Entity, &mut TextInput)>, target: Query<Entity, With<M>>| {
        ev.propagate(false);
        if let Ok(e) = target.single() {
            focus_only(&mut inputs, e);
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
    let (title, body, small) = (fonts.bold(12.0), fonts.regular(13.0), fonts.regular(12.0));

    // The two buttons.
    let (mut node, bg, border) = panel(0.0);
    node.display = Display::Flex;
    node.flex_direction = FlexDirection::Row;
    node.column_gap = Val::Px(6.0);
    let mut bar = commands.spawn(({
        let (dock, order) = crate::ui::windows::beside_strip((Dock::Left, 1), (Dock::BottomLeft, 1));
        Win::new("files", dock, order).listed("files")
    }, node, bg, border));
    crate::ui::windows::handle(&mut bar);
    bar.with_children(|p| {
        button(p, "Save scenario…", body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>| {
            ev.propagate(false);
            open_menu(&mut files, false);
            files.form = Some(Form::open(None));
        });
        button(p, &format!("Scenarios… ({})", crate::input::keys::key_label(crate::input::keys::Action::Scenarios)), body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>| {
            ev.propagate(false);
            let on = !files.menu;
            open_menu(&mut files, on);
        });
    });

    // The menu.
    commands.spawn((MenuWin, Win::new("scenarios", Dock::Centre, 1).toggled_by(crate::input::keys::Action::Scenarios).listed("scenarios"), panel(620.0))).with_children(|p| {
        use crate::input::keys::{Action, key_label};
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
    commands.spawn((ConfirmWin, Win::new("discard", Dock::Centre, 3).toggled_by(crate::input::keys::Action::Close), panel(460.0))).with_children(|p| {
        title_bar(p, "DISCARD THE CURRENT WORLD?", title.clone(), bright());
        p.spawn((ConfirmText, Text::new(""), body.clone(), TextColor(crate::ui::fg())));
        p.spawn((Text::new("What happened since the last save is lost."), small.clone(), TextColor(dim())));
        p.spawn(row()).with_children(|r| {
            button(r, "Save first…", body.clone()).observe(|mut ev: On<PointerClick>, mut files: ResMut<Files>| {
                ev.propagate(false);
                let then = files.confirm.take();
                files.form = Some(Form::open(then));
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
    commands.spawn((FormWin, Win::new("save-scenario", Dock::Centre, 2).toggled_by(crate::input::keys::Action::Close), panel(520.0))).with_children(|p| {
        title_bar(p, "SAVE SCENARIO", title.clone(), bright());
        p.spawn((Text::new("Name"), small.clone(), TextColor(dim())));
        text_box(p, NameBox, body.clone(), 18.0, TextFilter::Filename, NAME_MAX);
        p.spawn((Text::new("Description (a line or two: what it is, what to try)"), small.clone(), TextColor(dim())));
        text_box(p, DescriptionBox, body.clone(), 54.0, TextFilter::Any, DESCRIPTION_MAX);
        p.spawn((
            Text::new("Saved to scenarios/: exact on this build, editable maps for later ones.  Tab: next field   Enter: save   Esc: cancel"),
            small.clone(),
            TextColor(dim()),
        ));
        p.spawn(row()).with_children(|r| {
            button(r, "Save", body.clone()).insert(SaveButton).observe(
                |mut ev: On<PointerClick>,
                 mut files: ResMut<Files>,
                 link: Res<Link>,
                 name_q: Query<&TextInput, (With<NameBox>, Without<DescriptionBox>)>,
                 desc_q: Query<&TextInput, (With<DescriptionBox>, Without<NameBox>)>| {
                    ev.propagate(false);
                    if let (Ok(name), Ok(desc)) = (name_q.single(), desc_q.single()) {
                        submit(&mut files, &link, &name.text, &desc.text);
                    }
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
/// Returns `true` when the form was submitted and closed.
fn submit(files: &mut Files, link: &Link, name: &str, description: &str) -> bool {
    let Some(form) = &files.form else { return false };
    if name.trim().is_empty() {
        return false;
    }
    let _ = link.tx.send(Command::SaveScenario(name.trim().to_string(), description.trim().to_string()));
    if let Some(d) = form.then.clone() {
        let _ = link.tx.send(d.command());
    }
    files.form = None;
    true
}

/// F3 opens and closes the menu; Esc closes the confirm, then the menu;
/// F9 twice loads the quick save. Esc is used up here, so it doesn't also
/// close the inspect panel.
fn menu_keys(mut keys: ResMut<ButtonInput<KeyCode>>, mut files: ResMut<Files>, link: Res<Link>, mut f9: Local<Option<Instant>>) {
    use crate::input::keys::{Action as A, just};
    if just(A::Scenarios, &keys) && !(files.menu && crate::ui::windows::keeps_shown(A::Scenarios)) {
        let on = !files.menu;
        open_menu(&mut files, on);
    }
    // Menu-bar items (no keys: they discard the world, or open the form).
    if just(A::SaveScenario, &keys) {
        open_menu(&mut files, false);
        files.form = Some(Form::open(None));
    }
    if just(A::Restart, &keys) {
        ask(&mut files, Discard::Restart(false));
    }
    if just(A::NewSeed, &keys) {
        ask(&mut files, Discard::Restart(true));
    }
    // From the menu, quick load asks like any other open; the key takes
    // a double tap instead.
    if crate::input::keys::from_menu(A::QuickLoad) {
        let quick = repo_dir("saves").join(format!("quick.{}", sim::snapshot::EXTENSION));
        ask(&mut files, Discard::Open(Start::Load(quick), "the quick save".into()));
        crate::input::keys::consume(A::QuickLoad, &mut keys);
    }
    if just(A::Close, &keys) && (files.confirm.is_some() || files.form.is_some() || files.menu) {
        if files.confirm.is_some() {
            files.confirm = None;
        } else if files.form.is_some() {
            files.form = None;
        } else {
            files.menu = false;
        }
        crate::input::keys::consume(A::Close, &mut keys);
    }
    if just(A::QuickLoad, &keys) {
        if f9.is_some_and(|t| t.elapsed().as_secs_f32() <= DOUBLE_TAP_S) {
            *f9 = None;
            let _ = link.tx.send(Command::LoadQuick);
        } else {
            *f9 = Some(Instant::now());
            let again = format!("Press {} again to load the quick save", crate::input::keys::key_label(A::QuickLoad));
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
    for dir in crate::sim_bridge::simthread::scenario_dirs() {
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
        let (save, load) = (crate::input::keys::key_label(crate::input::keys::Action::QuickSave), crate::input::keys::key_label(crate::input::keys::Action::QuickLoad));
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
            l.spawn((Text::new("Nothing in scenarios/ or saves/ yet."), fonts.regular(13.0), TextColor(dim())));
        }
        let mut heading = "";
        for e in all {
            let h = if matches!(e.start, Some(Start::Load(_))) { "SAVES" } else { "SCENARIOS" };
            if h != heading {
                heading = h;
                l.spawn((Text::new(h), fonts.bold(12.0), TextColor(dim())));
            }
            let usable = e.start.is_some();
            let mut line = l.spawn((Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(1.0), ..default() }, Hovered::default()));
            if usable {
                line.insert(Choice);
            }
            line.with_children(|r| {
                r.spawn((Text::new(e.name.clone()), fonts.bold(13.0), TextColor(if usable { fg() } else { dim() })));
                r.spawn((Text::new(e.facts.clone()), fonts.regular(12.0), TextColor(if usable { dim() } else { err() })));
                if !e.description.is_empty() {
                    r.spawn((Text::new(e.description.clone()), fonts.regular(12.0), TextColor(dim())));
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
/// dim until there is a name. Also handles Tab / Enter / Esc from [`TextInput`].
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update_form(
    mut files: ResMut<Files>,
    link: Res<Link>,
    mut inputs: Query<(Entity, &mut TextInput)>,
    mut name: Query<(Entity, &mut Text), (With<NameBox>, Without<DescriptionBox>)>,
    mut description: Query<(Entity, &mut Text), (With<DescriptionBox>, Without<NameBox>)>,
    save: Query<&Children, With<SaveButton>>,
    mut colours: Query<&mut TextColor>,
) {
    let (Ok((name_e, mut name_text)), Ok((desc_e, mut desc_text))) = (name.single_mut(), description.single_mut()) else {
        return;
    };
    let Some(form) = &mut files.form else {
        for (e, mut inp) in &mut inputs {
            if (e == name_e || e == desc_e) && inp.focused {
                inp.blur();
            }
        }
        return;
    };
    if form.fresh {
        form.fresh = false;
        if let Ok((_, mut inp)) = inputs.get_mut(name_e) {
            inp.clear();
        }
        if let Ok((_, mut inp)) = inputs.get_mut(desc_e) {
            inp.clear();
        }
        focus_only(&mut inputs, name_e);
    }
    let (n_cancel, n_submit, n_tab) = inputs.get(name_e).map_or((false, false, false), |(_, i)| (i.cancelled, i.submitted, i.tabbed));
    let (d_cancel, d_submit, d_tab) = inputs.get(desc_e).map_or((false, false, false), |(_, i)| (i.cancelled, i.submitted, i.tabbed));
    if n_cancel || d_cancel {
        files.form = None;
        for e in [name_e, desc_e] {
            if let Ok((_, mut inp)) = inputs.get_mut(e) {
                inp.blur();
            }
        }
        return;
    }
    if n_tab {
        focus_only(&mut inputs, desc_e);
    } else if d_tab {
        focus_only(&mut inputs, name_e);
    }
    if n_submit || d_submit {
        let name_val = inputs.get(name_e).map_or_else(|_| String::new(), |(_, i)| i.text.clone());
        let desc_val = inputs.get(desc_e).map_or_else(|_| String::new(), |(_, i)| i.text.clone());
        if submit(&mut files, &link, &name_val, &desc_val) {
            for e in [name_e, desc_e] {
                if let Ok((_, mut inp)) = inputs.get_mut(e) {
                    inp.blur();
                }
            }
            return;
        }
        focus_only(&mut inputs, name_e);
    }
    let (want_name, want_desc, ready) = match (inputs.get(name_e), inputs.get(desc_e)) {
        (Ok((_, n)), Ok((_, d))) => (n.with_caret("▏"), d.with_caret("▏"), !n.text.trim().is_empty()),
        _ => return,
    };
    if name_text.0 != want_name {
        name_text.0 = want_name;
    }
    if desc_text.0 != want_desc {
        desc_text.0 = want_desc;
    }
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
