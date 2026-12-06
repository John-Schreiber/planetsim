//! Field guide card UI: spawning, rich text layout, updates, link hover/clicks,
//! and event-list species links.

use bevy::picking::events::{PointerClick, PointerScroll};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use sim_lore::encyclopedia::{Rich, Style, Topic};

use super::page::{Book, Going, PLATE_PX, THUMB_PX, open};
use super::range::RangeShown;
use crate::sim_bridge::mailbox::SimMailbox;
use crate::ui::windows::{Dock, Tip, Win};

/// Card width, logical px.
const CARD_W: f32 = 780.0;
/// Text sizes.
const BODY_PX: f32 = 13.0;

#[derive(Component)]
pub(crate) struct CardPanel;
#[derive(Component)]
pub(crate) struct CardPlate;
#[derive(Component)]
pub(crate) struct CardName;
#[derive(Component)]
pub(crate) struct CardSubtitle;
#[derive(Component)]
pub(crate) struct CardBody;
/// The page itself (plate and text), which search hits stand in for.
#[derive(Component)]
pub(crate) struct CardPage;
/// A navigation button and what it does.
#[derive(Component, Clone, Copy, PartialEq)]
pub(crate) enum NavButton {
    Back,
    Forward,
    Index(Topic),
    /// Ask for the open page again, written from the world as it is now.
    Refresh,
    /// Show or hide the open species' range on the globe.
    Range,
    Close,
}

/// "Written at 13.9 Myr", with the world's time now when it has moved on.
#[derive(Component)]
pub(crate) struct CardStamp;

/// Where the open page was written, for the stamp.
#[derive(Resource, Default)]
pub(crate) struct PageTime(pub(crate) Option<f64>);

/// Thumbnail images, reused from page to page.
#[derive(Resource, Default)]
pub(crate) struct Thumbs(Vec<Handle<Image>>);

/// The strip of section links under the title.
#[derive(Component)]
pub(crate) struct CardSections;

/// Section `0` of the page, in the body; a jump link to it.
#[derive(Component)]
pub(crate) struct SectionAnchor(usize);
#[derive(Component)]
pub(crate) struct SectionJump(usize);

#[derive(Resource)]
pub(crate) struct CardImage(Handle<Image>);

/// A word of a link: which link (all its words light up together) and its
/// resting colour.
#[derive(Component)]
#[require(Hovered)]
pub(crate) struct LinkWord {
    pub(crate) group: u32,
    pub(crate) base: Color,
}

pub(crate) fn style_colour(s: Style) -> Color {
    use crate::ui::{dim, fg};
    let t = crate::ui::theme::get();
    match s {
        Style::Plain => fg(),
        Style::Dim => dim(),
        Style::Living => t.living.color(),
        Style::Extinct => t.extinct.color(),
        Style::Taxon => t.taxon.color(),
        Style::Trait => t.r#trait.color(),
        Style::Word => t.word.color(),
        Style::Latin => t.latin.color(),
    }
}

fn hover_colour() -> Color {
    crate::ui::theme::get().hover.color()
}

pub(crate) fn spawn_card(mut commands: Commands, fonts: Res<crate::ui::UiFonts>, mut images: ResMut<Assets<Image>>) {
    use crate::ui::{bright, dim, fg, line, panel_bg};
    let image = images.add(crate::ui::widgets::rgba8_blank(PLATE_PX, PLATE_PX, true));
    let mut node = crate::ui::widgets::panel_node(Some(Val::Px(CARD_W)));
    node.row_gap = Val::Px(8.0);
    node.padding = UiRect::all(Val::Px(10.0));
    node.display = Display::None;
    commands
        .spawn((
            CardPanel,
            Win::new("guide", Dock::Centre, 0),
            node,
            BackgroundColor(panel_bg().with_alpha(1.0)),
            BorderColor::all(line()),
            GlobalZIndex(10),
        ))
        .with_children(|card| {
            let mut bar = crate::ui::windows::plain_title_bar(card, "FIELD GUIDE", fonts.bold(11.0), dim());
            bar.with_children(|bar| {
                bar.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), ..default() }).with_children(|b| {
                    for (label, what) in [
                        ("‹ back", NavButton::Back),
                        ("forward ›", NavButton::Forward),
                        ("|", NavButton::Close),
                        ("contents", NavButton::Index(Topic::Contents)),
                        ("species", NavButton::Index(Topic::Species)),
                        ("taxa", NavButton::Index(Topic::Taxa)),
                        ("traits", NavButton::Index(Topic::Traits)),
                        ("glossary", NavButton::Index(Topic::Glossary)),
                        ("fossils", NavButton::Index(Topic::Fossils)),
                        ("|", NavButton::Close),
                        ("× close", NavButton::Close),
                    ] {
                        if label == "|" {
                            b.spawn((Text::new(label), fonts.regular(12.0), TextColor(dim())));
                            continue;
                        }
                        b.spawn((what, Hovered::default(), Text::new(label), fonts.regular(12.0), TextColor(fg()))).observe(nav_click);
                    }
                });
            });
            card.spawn(Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                column_gap: Val::Px(12.0),
                ..default()
            })
            .with_children(|row| {
                row.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), align_items: AlignItems::Center, ..default() })
                    .with_children(|l| {
                        l.spawn((CardStamp, Text::new(""), fonts.regular(12.0), TextColor(dim())));
                        l.spawn((NavButton::Refresh, Hovered::default(), Text::new("↻ refresh"), fonts.regular(12.0), TextColor(fg())))
                            .observe(nav_click);
                        l.spawn((NavButton::Range, Hovered::default(), Text::new("show range"), fonts.regular(12.0), TextColor(fg())))
                            .observe(nav_click);
                    });
                crate::ui::search::spawn_box(row, fonts.regular(12.0));
            });
            crate::ui::search::spawn_results(card);
            card.spawn((CardPage, Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), ..default() })).with_children(|row| {
                row.spawn((
                    CardPlate,
                    ImageNode::new(image.clone()),
                    Node { width: Val::Px(PLATE_PX as f32), height: Val::Px(PLATE_PX as f32), flex_shrink: 0.0, ..default() },
                ));
                row.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(6.0), flex_grow: 1.0, flex_shrink: 1.0, min_width: Val::Px(0.0), ..default() })
                    .with_children(|text| {
                        text.spawn((CardName, Text::new(""), fonts.bold(17.0), TextColor(bright())));
                        text.spawn((CardSubtitle, Node { width: Val::Percent(100.0), flex_direction: FlexDirection::Column, ..default() }));
                        text.spawn((
                            CardSections,
                            Node {
                                width: Val::Percent(100.0),
                                flex_direction: FlexDirection::Row,
                                flex_wrap: FlexWrap::Wrap,
                                column_gap: Val::Px(10.0),
                                padding: UiRect::vertical(Val::Px(3.0)),
                                border: UiRect::vertical(Val::Px(1.0)),
                                ..default()
                            },
                            BorderColor::all(line()),
                        ));
                        text.spawn((
                            CardBody,
                            ScrollPosition::default(),
                            Node {
                                width: Val::Percent(100.0),
                                max_height: Val::Vh(32.0),
                                flex_direction: FlexDirection::Column,
                                row_gap: Val::Px(7.0),
                                overflow: Overflow::scroll_y(),
                                ..default()
                            },
                        ))
                        .observe(scroll_body);
                    });
            });
        });
    commands.insert_resource(CardImage(image));
}

fn nav_click(
    mut ev: On<PointerClick>,
    buttons: Query<&NavButton>,
    mut book: ResMut<Book>,
    mut range: ResMut<RangeShown>,
    link: Res<crate::sim_bridge::simthread::Link>,
    mailbox: Res<SimMailbox>,
) {
    ev.propagate(false);
    let Ok(&b) = buttons.get(ev.event_target()) else { return };
    match b {
        NavButton::Back => book.go(Going::Back, &link),
        NavButton::Forward => book.go(Going::Forward, &link),
        NavButton::Index(t) => open(&link, t),
        NavButton::Refresh => {
            if let Some(t) = book.current {
                open(&link, t);
            }
        }
        NavButton::Range => {
            let here = match book.current {
                Some(Topic::Lineage(n)) => Some(n),
                _ => None,
            };
            range.0 = if range.0.is_some() && range.0 == here { None } else { here };
            let _ = link.tx.send(crate::sim_bridge::simthread::Command::ShowRange(range.0));
        }
        NavButton::Close => close(&mut book, &mut range, &link, &mailbox),
    }
}

fn close(book: &mut Book, range: &mut RangeShown, link: &crate::sim_bridge::simthread::Link, mailbox: &SimMailbox) {
    mailbox.clear_guide();
    *book = Book::default();
    if range.0.take().is_some() {
        let _ = link.tx.send(crate::sim_bridge::simthread::Command::ShowRange(None));
    }
}

/// Scroll the body so section `k` is at the top.
fn jump_to_section(
    mut ev: On<PointerClick>,
    jumps: Query<&SectionJump>,
    anchors: Query<(&SectionAnchor, &ComputedNode, &bevy::ui::UiGlobalTransform)>,
    mut body: Query<(&mut ScrollPosition, &ComputedNode, &bevy::ui::UiGlobalTransform), With<CardBody>>,
) {
    ev.propagate(false);
    let Ok(SectionJump(k)) = jumps.get(ev.event_target()) else { return };
    let Ok((mut pos, node, at)) = body.single_mut() else { return };
    let Some((_, a_node, a_at)) = anchors.iter().find(|(a, ..)| a.0 == *k) else { return };
    let s = node.inverse_scale_factor();
    let body_top = (at.translation.y - 0.5 * node.size().y) * s;
    let anchor_top = (a_at.translation.y - 0.5 * a_node.size().y) * s;
    let max = ((node.content_size().y - node.size().y) * s).max(0.0);
    pos.y = (pos.y + anchor_top - body_top).clamp(0.0, max);
}

fn scroll_body(mut ev: On<PointerScroll>, mut body: Query<(&mut ScrollPosition, &ComputedNode), With<CardBody>>) {
    ev.propagate(false);
    let Ok((mut pos, node)) = body.single_mut() else { return };
    let lines = match ev.unit {
        bevy::input::mouse::MouseScrollUnit::Line => ev.y * 3.0 * (BODY_PX + 6.0),
        bevy::input::mouse::MouseScrollUnit::Pixel => ev.y,
    };
    let max = ((node.content_size().y - node.size().y) * node.inverse_scale_factor()).max(0.0);
    pos.y = (pos.y - lines).clamp(0.0, max);
}

/// Linked text as a flow of words that wraps like a paragraph. Each word
/// is a node; a word that runs into a link ("flabellatum,") keeps its
/// pieces together in a row. Links carry `LinkWord`, a `Tip` and a click
/// observer.
pub(crate) fn spawn_rich(p: &mut ChildSpawnerCommands, rich: &Rich, font: &TextFont, next_group: &mut u32) {
    spawn_rich_painted(p, rich, font, next_group, &style_colour);
}

/// `spawn_rich` with the colours chosen by `paint`.
pub(crate) fn spawn_rich_painted(
    p: &mut ChildSpawnerCommands,
    rich: &Rich,
    font: &TextFont,
    next_group: &mut u32,
    paint: &dyn Fn(Style) -> Color,
) {
    // Words: runs of (text, span) pieces up to a space.
    let mut words: Vec<Vec<(String, usize)>> = vec![Vec::new()];
    for (k, span) in rich.0.iter().enumerate() {
        for piece in span.text.split_inclusive(' ') {
            let (body, ends) = match piece.strip_suffix(' ') {
                Some(b) => (b, true),
                None => (piece, false),
            };
            if !body.is_empty() {
                words.last_mut().expect("never empty").push((body.to_string(), k));
            }
            if ends {
                words.push(Vec::new());
            }
        }
    }
    words.retain(|w| !w.is_empty());
    let groups: Vec<u32> = rich
        .0
        .iter()
        .map(|_| {
            *next_group += 1;
            *next_group
        })
        .collect();
    let n = words.len();
    p.spawn(Node { width: Val::Percent(100.0), flex_direction: FlexDirection::Row, flex_wrap: FlexWrap::Wrap, ..default() }).with_children(|flow| {
        for (wi, word) in words.into_iter().enumerate() {
            let last = word.len() - 1;
            let spawn_piece = |parent: &mut ChildSpawnerCommands, k: usize, text: String, end: bool| {
                let span = &rich.0[k];
                // A no-break space after each word but the last keeps the
                // gap inside the node, which a wrap then hides at line end.
                let text = if end && wi + 1 < n { format!("{text}\u{a0}") } else { text };
                let colour = paint(span.style);
                let mut e = parent.spawn((Text::new(text), font.clone(), TextColor(colour)));
                if span.link.is_some() || span.tip.is_some() {
                    e.insert(LinkWord { group: groups[k], base: colour });
                }
                if let Some(tip) = &span.tip {
                    e.insert(Tip(tip.clone()));
                }
                if let Some(topic) = span.link {
                    e.observe(move |mut ev: On<PointerClick>, link: Res<crate::sim_bridge::simthread::Link>| {
                        ev.propagate(false);
                        if ev.button == bevy::picking::pointer::PointerButton::Primary {
                            open(&link, topic);
                        }
                    });
                }
            };
            if word.len() == 1 {
                let (text, k) = word.into_iter().next().expect("one piece");
                spawn_piece(flow, k, text, true);
            } else {
                flow.spawn(Node { flex_direction: FlexDirection::Row, ..default() }).with_children(|w| {
                    for (pi, (text, k)) in word.into_iter().enumerate() {
                        spawn_piece(w, k, text, pi == last);
                    }
                });
            }
        }
    });
}

/// Show a newly arrived page; Esc and the mouse's side buttons navigate.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn update_card(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    fonts: Res<crate::ui::UiFonts>,
    card_image: Res<CardImage>,
    link: Res<crate::sim_bridge::simthread::Link>,
    mut book: ResMut<Book>,
    (mut range, mut page_time, mut thumbs, mut search_box, mailbox): (
        ResMut<RangeShown>,
        ResMut<PageTime>,
        ResMut<Thumbs>,
        Query<&mut crate::ui::text_input::TextInput, With<crate::ui::search::SearchBox>>,
        Res<SimMailbox>,
    ),
    mut images: ResMut<Assets<Image>>,
    mut panel: Query<&mut Node, (With<CardPanel>, Without<CardPlate>)>,
    mut plate: Query<&mut Node, (With<CardPlate>, Without<CardPanel>)>,
    mut name: Query<&mut Text, With<CardName>>,
    subtitle: Query<Entity, With<CardSubtitle>>,
    sections: Query<Entity, With<CardSections>>,
    mut body: Query<(Entity, &mut ScrollPosition), With<CardBody>>,
    mut shown: Local<u64>,
) {
    let open_now = mailbox.guide_open();
    if open_now && crate::input::keys::just(crate::input::keys::Action::Close, &keys) {
        close(&mut book, &mut range, &link, &mailbox);
    }
    if open_now && mouse.just_pressed(MouseButton::Back) {
        book.go(Going::Back, &link);
    }
    if open_now && mouse.just_pressed(MouseButton::Forward) {
        book.go(Going::Forward, &link);
    }
    mailbox.with_guide(|guide| {
        let display = if guide.is_some() { Display::Flex } else { Display::None };
        if let Ok(mut n) = panel.single_mut()
            && n.display != display
        {
            n.display = display;
        }
        let Some(g) = guide else {
            *shown = 0;
            page_time.0 = None;
            return;
        };
        if *shown == g.version {
            return;
        }
        *shown = g.version;
        let same_page = book.current == Some(g.page.topic);
        book.arrived(g.page.topic);
        page_time.0 = Some(g.page.time_myr);
        // Going somewhere from typed hits ends the search; a page opened by
        // `/` itself keeps the box focused.
        if let Ok(mut s) = search_box.single_mut()
            && !s.text.is_empty()
        {
            s.clear();
            s.blur();
        }
        // The range follows its species' page: redrawn on refresh, dropped
        // when the guide moves on.
        if range.0.is_some() {
            if g.page.plate.is_some() && g.page.plate == range.0 {
                let _ = link.tx.send(crate::sim_bridge::simthread::Command::ShowRange(range.0));
            } else {
                range.0 = None;
                let _ = link.tx.send(crate::sim_bridge::simthread::Command::ShowRange(None));
            }
        }
        // Thumbnails into the pool of images.
        let mut thumb_of: Vec<(u32, String, Handle<Image>)> = Vec::new();
        for (k, (node, name, px)) in g.thumbs.iter().enumerate() {
            if thumbs.0.len() <= k {
                thumbs.0.push(images.add(crate::ui::widgets::rgba8_blank(THUMB_PX, THUMB_PX, true)));
            }
            if let Some(mut img) = images.get_mut(&thumbs.0[k]) {
                img.data = Some(px.clone());
            }
            thumb_of.push((*node, name.clone(), thumbs.0[k].clone()));
        }
        if let Some(px) = &g.plate
            && let Some(mut img) = images.get_mut(&card_image.0)
        {
            img.data = Some(px.clone());
        }
        if let Ok(mut n) = plate.single_mut() {
            n.display = if g.plate.is_some() { Display::Flex } else { Display::None };
        }
        if let Ok(mut t) = name.single_mut() {
            t.0 = g.page.title.clone();
        }
        let body_font = fonts.regular(BODY_PX);
        let small_font = fonts.regular(12.0);
        let head_font = fonts.bold(11.0);
        let mut group = 0u32;
        if let Ok(sub) = subtitle.single() {
            commands.entity(sub).despawn_related::<Children>();
            commands.entity(sub).with_children(|s| spawn_rich(s, &g.page.subtitle, &small_font, &mut group));
        }
        if let Ok(strip) = sections.single() {
            commands.entity(strip).despawn_related::<Children>();
            commands.entity(strip).with_children(|st| {
                for (k, sec) in g.page.sections.iter().enumerate() {
                    st.spawn((
                        SectionJump(k),
                        LinkWord { group: u32::MAX - k as u32, base: crate::ui::fg() },
                        Text::new(format!("§ {}", sec.heading.to_lowercase())),
                        small_font.clone(),
                        TextColor(crate::ui::fg()),
                    ))
                    .observe(jump_to_section);
                }
            });
        }
        if let Ok((b, mut scroll)) = body.single_mut() {
            // A refresh keeps the reader's place.
            if !same_page {
                scroll.y = 0.0;
            }
            commands.entity(b).despawn_related::<Children>();
            commands.entity(b).with_children(|b| {
                for (k, sec) in g.page.sections.iter().enumerate() {
                    b.spawn((SectionAnchor(k), Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(3.0), ..default() })).with_children(|s| {
                        s.spawn((Text::new(sec.heading.to_uppercase()), head_font.clone(), TextColor(crate::ui::dim())));
                        for para in &sec.paras {
                            spawn_rich(s, para, &body_font, &mut group);
                        }
                        if !sec.gallery.is_empty() {
                            s.spawn(Node { flex_direction: FlexDirection::Row, flex_wrap: FlexWrap::Wrap, column_gap: Val::Px(8.0), row_gap: Val::Px(8.0), ..default() })
                                .with_children(|row| {
                                    for node in &sec.gallery {
                                        let Some((_, name, handle)) = thumb_of.iter().find(|t| t.0 == *node) else { continue };
                                        spawn_thumb(row, *node, handle.clone(), name.clone(), &small_font, &mut group);
                                    }
                                });
                        }
                    });
                }
            });
        }
    });
}

/// A plate thumbnail with the species' name under it; both open its page.
fn spawn_thumb(p: &mut ChildSpawnerCommands, node: u32, image: Handle<Image>, name: String, font: &TextFont, group: &mut u32) {
    p.spawn(Node { width: Val::Px(THUMB_PX as f32), flex_direction: FlexDirection::Column, row_gap: Val::Px(2.0), ..default() })
        .with_children(|t| {
            t.spawn((ImageNode::new(image), Tip(name.clone()), Node { width: Val::Px(THUMB_PX as f32), height: Val::Px(THUMB_PX as f32), ..default() }))
                .observe(move |mut ev: On<PointerClick>, link: Res<crate::sim_bridge::simthread::Link>| {
                    ev.propagate(false);
                    open(&link, Topic::Lineage(node));
                });
            let mut r = Rich::new();
            r.link(name, Style::Living, Some(Topic::Lineage(node)), None);
            spawn_rich(t, &r, font, group);
        });
}

/// The stamp: when the page was written, and the time now if the world
/// has moved on (refresh to catch up). The range button shows only on a
/// living species' page and says what it will do.
#[allow(clippy::type_complexity)]
pub(crate) fn update_stamp(
    page_time: Res<PageTime>,
    latest: Res<crate::ui::Latest>,
    book: Res<Book>,
    range: Res<RangeShown>,
    mut stamp: Query<&mut Text, (With<CardStamp>, Without<NavButton>)>,
    mut buttons: Query<(&NavButton, &mut Text, &mut Node), Without<CardStamp>>,
    guide_plate: Query<&Node, (With<CardPlate>, Without<NavButton>)>,
) {
    let Some(written) = page_time.0 else { return };
    let now = latest.0.as_ref().map(|f| f.time_myr);
    let text = match now {
        Some(t) if t - written >= 0.05 => format!("written at {written:.1} Myr · now {t:.1}"),
        _ => format!("written at {written:.1} Myr"),
    };
    if let Ok(mut s) = stamp.single_mut()
        && s.0 != text
    {
        s.0 = text;
    }
    let living = guide_plate.single().is_ok_and(|n| n.display != Display::None) && matches!(book.current, Some(Topic::Lineage(_)));
    let showing = range.0.is_some() && matches!(book.current, Some(Topic::Lineage(n)) if range.0 == Some(n));
    for (b, mut t, mut n) in &mut buttons {
        if *b != NavButton::Range {
            continue;
        }
        let display = if living { Display::Flex } else { Display::None };
        if n.display != display {
            n.display = display;
        }
        let label = if showing { "hide range" } else { "show range" };
        if t.0 != label {
            t.0 = label.into();
        }
    }
}

/// Links light up, all their words together, under the pointer; the
/// navigation buttons too.
#[allow(clippy::type_complexity)]
pub(crate) fn hover_links(
    changed: Query<(), (Changed<Hovered>, Or<(With<LinkWord>, With<NavButton>)>)>,
    words: Query<(&LinkWord, &Hovered)>,
    mut colours: Query<&mut TextColor>,
    all: Query<(Entity, &LinkWord)>,
    nav: Query<(Entity, &NavButton, &Hovered)>,
    book: Res<Book>,
) {
    if changed.is_empty() && !book.is_changed() {
        return;
    }
    let lit: Option<u32> = words.iter().find(|(_, h)| h.get()).map(|(w, _)| w.group);
    for (e, w) in &all {
        let c = if Some(w.group) == lit { hover_colour() } else { w.base };
        if let Ok(mut tc) = colours.get_mut(e)
            && tc.0 != c
        {
            tc.0 = c;
        }
    }
    // Back and forward grey out with nowhere to go; the open index is lit.
    for (e, b, h) in &nav {
        let idle = match b {
            NavButton::Back => book.back.is_empty(),
            NavButton::Forward => book.forward.is_empty(),
            _ => false,
        };
        let here = matches!(b, NavButton::Index(t) if book.current == Some(*t));
        let c = if idle {
            crate::ui::dim().with_alpha(0.5)
        } else if h.get() {
            hover_colour()
        } else if here {
            crate::ui::bright()
        } else {
            crate::ui::fg()
        };
        if let Ok(mut tc) = colours.get_mut(e)
            && tc.0 != c
        {
            tc.0 = c;
        }
    }
}

// ------------------------------------------------------------ event links

/// The EVENTS panel's lines.
#[derive(Component)]
pub(crate) struct EventList;

/// An event's colour by kind.
fn event_colour(kind: sim::evolution::EventKind) -> Color {
    use crate::ui::{bright, err, fg, info, ok};
    use sim::evolution::EventKind;
    match kind {
        EventKind::Innovation => bright(),
        EventKind::Milestone => ok(),
        EventKind::Convergence => info(),
        EventKind::MassExtinction => err(),
        EventKind::Loss => crate::ui::theme::get().loss.color(),
        // Kinds added later (e.g. trait loss) show plain.
        #[allow(unreachable_patterns)]
        _ => fg(),
    }
}

/// Rebuild the EVENTS lines when the events change: the time, then the
/// text in its kind's colour, with the species it names linked to its
/// page.
pub(crate) fn update_event_links(
    mut commands: Commands,
    latest: Res<crate::ui::Latest>,
    fonts: Res<crate::ui::UiFonts>,
    list: Query<Entity, With<EventList>>,
    mut shown: Local<Vec<(f64, String)>>,
) {
    let Some(f) = &latest.0 else { return };
    let events = &f.life.events;
    let key: Vec<(f64, String)> = events.iter().map(|e| (e.0, e.2.clone())).collect();
    if *shown == key {
        return;
    }
    *shown = key;
    let Ok(list) = list.single() else { return };
    let font = fonts.regular(13.0);
    commands.entity(list).despawn_related::<Children>();
    commands.entity(list).with_children(|l| {
        if events.is_empty() {
            l.spawn((Text::new("nothing yet"), font.clone(), TextColor(crate::ui::dim())));
        }
        for (k, (t, kind, text, node)) in events.iter().enumerate() {
            let mut r = Rich::new();
            r.styled(format!("{t:>7.1} "), Style::Dim);
            // The species is named first ("X y evolved flight"), or after
            // the colon of a milestone ("first fliers: X y").
            let (lead, name, rest) = match text.split_once(": ") {
                Some((head, tail)) if *kind == sim::evolution::EventKind::Milestone => (format!("{head}: "), tail.to_string(), String::new()),
                _ => {
                    let mut w = text.splitn(3, ' ');
                    match (w.next(), w.next()) {
                        (Some(g), Some(e)) => (String::new(), format!("{g} {e}"), text[g.len() + e.len() + 1..].to_string()),
                        _ => (String::new(), String::new(), text.clone()),
                    }
                }
            };
            match node {
                Some(n) if !name.is_empty() => {
                    r.push(lead);
                    r.link(name, Style::Living, Some(Topic::Lineage(*n)), Some("open in the field guide".into()));
                    r.push(rest);
                }
                _ => {
                    r.push(text.clone());
                }
            }
            let colour = event_colour(*kind);
            let mut group = 2_000_000 + 100 * k as u32;
            spawn_rich_painted(l, &r, &font, &mut group, &|s| match s {
                Style::Plain => colour,
                other => style_colour(other),
            });
        }
    });
}
