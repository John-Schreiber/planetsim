//! Search in the field guide.
//!
//! `/` opens the guide (at Contents if it was closed) with the search box
//! focused; clicking the box focuses it too. While it has focus the
//! keyboard types into it and nothing else sees the keys (the knobs and
//! tools are single letters). Each change asks the sim thread for hits
//! (`Evolution::search`: species living and extinct, taxa, traits and
//! words, by name or meaning), shown as links under the box. Enter opens
//! the first hit, Esc leaves the box; opening any page closes the search.

use std::sync::Mutex;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use sim_lore::encyclopedia::{Hit, Topic};

/// Hits shown at most.
pub(crate) const HITS: usize = 12;

/// Hits for a query: (version, query, hits). The sim thread writes.
pub(crate) type Found = (u64, String, Vec<Hit>);
pub(crate) static FOUND: Mutex<Option<Found>> = Mutex::new(None);

/// The search box's state.
#[derive(Resource, Default)]
pub(crate) struct Search {
    /// The box has the keyboard.
    pub(crate) active: bool,
    pub(crate) query: String,
    /// The query last sent to the sim thread.
    sent: String,
}

impl Search {
    pub(crate) fn close(&mut self) {
        self.active = false;
        self.query.clear();
    }
}

#[derive(Component)]
pub(crate) struct SearchBox;
#[derive(Component)]
pub(crate) struct SearchResults;

pub(crate) fn spawn_box(p: &mut ChildSpawnerCommands, font: TextFont) {
    use crate::ui::{dim, line};
    p.spawn((
        SearchBox,
        Hovered::default(),
        Node {
            min_width: Val::Px(220.0),
            padding: UiRect::axes(Val::Px(6.0), Val::Px(1.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
            ..default()
        },
        BorderColor::all(line()),
    ))
    .with_children(|b| {
        b.spawn((Text::new("/ search"), font, TextColor(dim())));
    })
    .observe(|mut ev: On<PointerClick>, mut search: ResMut<Search>| {
        ev.propagate(false);
        search.active = true;
    });
}

pub(crate) fn spawn_results(p: &mut ChildSpawnerCommands) {
    use crate::ui::line;
    p.spawn((
        SearchResults,
        Node {
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(2.0),
            padding: UiRect::vertical(Val::Px(4.0)),
            border: UiRect::vertical(Val::Px(1.0)),
            display: Display::None,
            ..default()
        },
        BorderColor::all(line()),
    ));
}

/// Keys for the box. Runs before everything else reads the keyboard; while
/// the box is focused it swallows the keys (`ButtonInput::reset_all`).
pub(crate) fn search_keys(
    mut typed: MessageReader<KeyboardInput>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut search: ResMut<Search>,
    link: Res<crate::simthread::Link>,
) {
    let was_active = search.active;
    if !search.active && crate::keys::just(crate::keys::Action::Search, &keys) {
        search.active = true;
        if !crate::guide::card_open() {
            crate::guide::open(&link, Topic::Contents);
        }
        // The key that opened the box isn't typed into it.
        typed.clear();
    }
    for ev in typed.read() {
        if ev.state != ButtonState::Pressed || !search.active {
            continue;
        }
        match &ev.logical_key {
            Key::Character(c) => search.query.extend(c.chars().filter(|c| !c.is_control())),
            Key::Space => search.query.push(' '),
            Key::Backspace => {
                search.query.pop();
            }
            Key::Escape => search.close(),
            Key::Enter => {
                let first = FOUND.lock().ok().and_then(|f| f.as_ref().and_then(|f| (f.1 == search.query).then(|| f.2.first().map(|h| h.topic)).flatten()));
                if let Some(t) = first {
                    crate::guide::open(&link, t);
                }
                search.close();
            }
            _ => {}
        }
    }
    if search.active || was_active {
        keys.reset_all();
    }
    if search.query != search.sent {
        search.sent = search.query.clone();
        let _ = link.tx.send(crate::simthread::Command::Search(search.query.clone()));
    }
}

/// The box shows the query with a caret while focused; the hits list
/// follows the latest results for the query.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn update_search(
    mut commands: Commands,
    search: Res<Search>,
    fonts: Res<crate::ui::UiFonts>,
    boxes: Query<&Children, With<SearchBox>>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
    mut results: Query<(Entity, &mut Node), (With<SearchResults>, Without<crate::guide::CardPage>)>,
    mut page: Query<&mut Node, (With<crate::guide::CardPage>, Without<SearchResults>)>,
    card: Query<&crate::windows::Win, With<crate::guide::CardPanel>>,
    mut shown: Local<u64>,
) {
    if search.is_changed()
        && let Ok(kids) = boxes.single()
        && let Some(&t) = kids.first()
        && let Ok((mut text, mut colour)) = texts.get_mut(t)
    {
        let (s, c) = if search.active {
            (format!("{}▏", search.query), crate::ui::bright())
        } else {
            ("/ search".to_string(), crate::ui::dim())
        };
        if text.0 != s {
            text.0 = s;
        }
        colour.0 = c;
    }
    let Ok((list, mut node)) = results.single_mut() else { return };
    // Hits stand in for the page while there are any to show, so the card
    // doesn't grow; a rolled-up card shows neither (`windows.rs`).
    let rolled = card.single().is_ok_and(|w| w.is_rolled());
    let visible = search.active && !search.query.trim().is_empty();
    if !rolled {
        let (hits, body) = if visible { (Display::Flex, Display::None) } else { (Display::None, Display::Flex) };
        if node.display != hits {
            node.display = hits;
        }
        if let Ok(mut p) = page.single_mut()
            && p.display != body
        {
            p.display = body;
        }
    }
    let Ok(found) = FOUND.lock() else { return };
    let Some((version, query, hits)) = found.as_ref() else { return };
    if *version == *shown || *query != search.query {
        return;
    }
    *shown = *version;
    let font = TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(12.0), ..default() };
    commands.entity(list).despawn_related::<Children>();
    commands.entity(list).with_children(|l| {
        if hits.is_empty() {
            l.spawn((Text::new("nothing by that name"), font.clone(), TextColor(crate::ui::dim())));
        }
        let mut group = 5_000_000u32;
        for h in hits {
            crate::guide::spawn_rich(l, &h.line, &font, &mut group);
        }
    });
}
