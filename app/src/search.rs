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

use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use sim_lore::encyclopedia::{Hit, Topic};

use crate::text_input::{TextFilter, TextInput, TextInputFocus, focus_only};

/// Hits shown at most.
pub(crate) const HITS: usize = 12;

/// Hits for a query: (version, query, hits). The sim thread writes.
pub(crate) type Found = (u64, String, Vec<Hit>);
pub(crate) static FOUND: Mutex<Option<Found>> = Mutex::new(None);

/// The search box's last-sent query (its live text & focus live in [`TextInput`]
/// on [`SearchBox`]).
#[derive(Resource, Default)]
pub(crate) struct Search {
    /// The query last sent to the sim thread.
    sent: String,
}

#[derive(Component)]
pub(crate) struct SearchBox;
#[derive(Component)]
pub(crate) struct SearchResults;

pub(crate) fn spawn_box(p: &mut ChildSpawnerCommands, font: TextFont) {
    use crate::ui::{dim, line};
    p.spawn((
        SearchBox,
        TextInput::new(TextFilter::Any, Some(120)),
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
    .observe(|mut ev: On<PointerClick>, mut inputs: Query<(Entity, &mut TextInput)>, box_ent: Query<Entity, With<SearchBox>>| {
        ev.propagate(false);
        if let Ok(e) = box_ent.single() {
            focus_only(&mut inputs, e);
        }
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

/// `/` focuses the search box (opening the field guide if closed) when no
/// other [`TextInput`] owns the keyboard. Runs after `drive_text_inputs` so
/// the `/` key itself is never typed into the box.
pub(crate) fn search_shortcut(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    focus: Res<TextInputFocus>,
    mut inputs: Query<(Entity, &mut TextInput)>,
    box_ent: Query<Entity, With<SearchBox>>,
    link: Res<crate::simthread::Link>,
) {
    if focus.active {
        return;
    }
    if crate::keys::just(crate::keys::Action::Search, &keys)
        && let Ok(e) = box_ent.single()
    {
        focus_only(&mut inputs, e);
        if !crate::guide::card_open() {
            crate::guide::open(&link, Topic::Contents);
        }
        keys.reset_all();
    }
}

/// The box shows the query with a caret while focused; the hits list
/// follows the latest results for the query.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn update_search(
    mut commands: Commands,
    mut search: ResMut<Search>,
    link: Res<crate::simthread::Link>,
    fonts: Res<crate::ui::UiFonts>,
    mut boxes: Query<(&mut TextInput, &Children), With<SearchBox>>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
    mut results: Query<(Entity, &mut Node), (With<SearchResults>, Without<crate::guide::CardPage>)>,
    mut page: Query<&mut Node, (With<crate::guide::CardPage>, Without<SearchResults>)>,
    card: Query<&crate::windows::Win, With<crate::guide::CardPanel>>,
    mut shown: Local<u64>,
) {
    let Ok((mut input, kids)) = boxes.single_mut() else { return };
    if input.cancelled {
        input.clear();
        input.blur();
    } else if input.submitted {
        let first = FOUND
            .lock()
            .ok()
            .and_then(|f| f.as_ref().and_then(|f| (f.1 == input.text).then(|| f.2.first().map(|h| h.topic)).flatten()));
        if let Some(t) = first {
            crate::guide::open(&link, t);
        }
        input.clear();
        input.blur();
    }
    if input.text != search.sent {
        search.sent = input.text.clone();
        let _ = link.tx.send(crate::simthread::Command::Search(search.sent.clone()));
    }
    if let Some(&t) = kids.first()
        && let Ok((mut text, mut colour)) = texts.get_mut(t)
    {
        let s = input.display_or_placeholder("▏", "/ search");
        let c = if input.focused { crate::ui::bright() } else { crate::ui::dim() };
        if text.0 != s {
            text.0 = s;
        }
        if colour.0 != c {
            colour.0 = c;
        }
    }
    let Ok((list, mut node)) = results.single_mut() else { return };
    // Hits stand in for the page while there are any to show, so the card
    // doesn't grow; a rolled-up card shows neither (`windows.rs`).
    let rolled = card.single().is_ok_and(|w| w.is_rolled());
    let visible = input.focused && !input.text.trim().is_empty();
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
    if *version == *shown || *query != input.text {
        return;
    }
    *shown = *version;
    let font = fonts.regular(12.0);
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
