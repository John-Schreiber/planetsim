//! The field guide: a linked encyclopedia in a window.
//!
//! The sim thread writes pages (`sim::encyclopedia`, `Evolution::page`) on
//! request and hands them over through `GUIDE`; this module shows them and
//! follows links.
//!
//! - **Pages.** A living species: its specimen plate (`Evolution::plate`)
//!   beside its name and linked taxonomy, then appearance, traits, range,
//!   ecology, history, name, diagnosis and relatives. Extinct species get
//!   their fossil record; taxa, traits and descriptive words have pages too,
//!   and Contents and Traits index them.
//! - **Links.** Names of other creatures, taxa, traits and descriptive
//!   words are coloured links: hover for a definition (a species' one-line
//!   description, a trait's effect, a word's Latin forms and gloss), click
//!   to open its page. The text flows word by word (`spawn_rich`), so
//!   links wrap like the words around them.
//! - **Navigation.** ◂ ▸ go back and forward (also the mouse's back and
//!   forward buttons; greyed with nowhere to go). The header opens the
//!   indexes: contents, species, taxa, traits, glossary, fossils. Under the
//!   title, § links jump to each section of the page. × or Esc closes; the
//!   wheel scrolls a long page. The window is a `Win`: drag it by its title
//!   like any panel.

use std::sync::Mutex;

use bevy::asset::RenderAssetUsages;
use bevy::picking::events::{PointerClick, PointerScroll};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use sim::encyclopedia::{Page, Rich, Style, Topic};

use crate::windows::{Dock, Tip, Win};

/// Plate size, pixels.
pub(crate) const PLATE_PX: u32 = 256;
/// Card width, logical px.
const CARD_W: f32 = 780.0;
/// Text sizes.
const BODY_PX: f32 = 13.0;

/// A page and its plate, built on the sim thread.
pub(crate) struct Guide {
    /// Bumped for each new page, so the app rebuilds it once.
    pub(crate) version: u64,
    pub(crate) page: Page,
    /// RGBA, `PLATE_PX` square, for a living species.
    pub(crate) plate: Option<Vec<u8>>,
}

/// The open page, if any (the sim thread writes, the app reads).
pub(crate) static GUIDE: Mutex<Option<Guide>> = Mutex::new(None);

/// Build the page on `topic`, or None if there's no such thing.
pub(crate) fn build_page(world: &sim::World, topic: Topic, version: u64) -> Option<Guide> {
    let life = &world.life;
    let page = life.page(topic)?;
    let plate = page
        .plate
        .and_then(|n| life.lineages.iter().find(|l| l.node == n))
        .map(|l| life.plate(l, PLATE_PX as usize).rgba);
    Some(Guide { version, page, plate })
}

/// Whether the guide is open (Esc closes it before anything else).
pub(crate) fn card_open() -> bool {
    GUIDE.lock().is_ok_and(|g| g.is_some())
}

/// Ask the sim thread for a page.
fn open(link: &crate::simthread::Link, topic: Topic) {
    let _ = link.tx.send(crate::simthread::Command::Page(topic));
}

/// Pages visited, for back and forward.
#[derive(Resource, Default)]
pub(crate) struct Book {
    back: Vec<Topic>,
    forward: Vec<Topic>,
    current: Option<Topic>,
    /// Set while a back or forward request is on its way.
    going: Option<Going>,
}

#[derive(Clone, Copy, PartialEq)]
enum Going {
    Back,
    Forward,
}

impl Book {
    /// A page arrived: file the one it replaces.
    fn arrived(&mut self, t: Topic) {
        let prev = self.current.replace(t);
        match self.going.take() {
            Some(Going::Back) => self.forward.extend(prev),
            Some(Going::Forward) => self.back.extend(prev),
            None if prev != Some(t) => {
                self.back.extend(prev);
                self.forward.clear();
            }
            None => {}
        }
    }

    fn go(&mut self, way: Going, link: &crate::simthread::Link) {
        let next = match way {
            Going::Back => self.back.pop(),
            Going::Forward => self.forward.pop(),
        };
        if let Some(t) = next {
            self.going = Some(way);
            open(link, t);
        }
    }
}

// ------------------------------------------------------------------- card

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
/// A navigation button and what it does.
#[derive(Component, Clone, Copy, PartialEq)]
pub(crate) enum NavButton {
    Back,
    Forward,
    Index(Topic),
    Close,
}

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
    group: u32,
    base: Color,
}

fn style_colour(s: Style) -> Color {
    use crate::ui::{dim, fg, hex};
    match s {
        Style::Plain => fg(),
        Style::Dim => dim(),
        Style::Living => hex(0xa9c07a),
        Style::Extinct => hex(0xb57d62),
        Style::Taxon => hex(0xd9c28c),
        Style::Trait => hex(0x8fb4c2),
        Style::Word => hex(0xd8ab6c),
        Style::Latin => hex(0xb59468),
    }
}

fn hover_colour() -> Color {
    crate::ui::hex(0xfff0c8)
}

pub(crate) fn spawn_card(mut commands: Commands, fonts: Res<crate::ui::UiFonts>, mut images: ResMut<Assets<Image>>) {
    use crate::ui::{bright, dim, fg, line, panel_bg};
    let image = images.add(Image::new(
        Extent3d { width: PLATE_PX, height: PLATE_PX, depth_or_array_layers: 1 },
        TextureDimension::D2,
        vec![0; (PLATE_PX * PLATE_PX * 4) as usize],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ));
    let font = |bold: bool, size: f32| TextFont {
        font: if bold { fonts.bold.clone() } else { fonts.regular.clone() }.into(),
        font_size: FontSize::Px(size),
        ..default()
    };
    commands
        .spawn((
            CardPanel,
            Win::new(Dock::Centre, 0),
            Node {
                width: Val::Px(CARD_W),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                padding: UiRect::all(Val::Px(10.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::px(4.0, 4.0, 4.0, 4.0),
                display: Display::None,
                ..default()
            },
            BackgroundColor(panel_bg().with_alpha(0.96)),
            BorderColor::all(line()),
            GlobalZIndex(10),
        ))
        .with_children(|card| {
            let mut bar = crate::windows::title_bar(card, "FIELD GUIDE", font(true, 11.0), dim());
            bar.with_children(|bar| {
                bar.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), ..default() }).with_children(|b| {
                    for (label, what) in [
                        ("◂ back", NavButton::Back),
                        ("forward ▸", NavButton::Forward),
                        ("│", NavButton::Close),
                        ("contents", NavButton::Index(Topic::Contents)),
                        ("species", NavButton::Index(Topic::Species)),
                        ("taxa", NavButton::Index(Topic::Taxa)),
                        ("traits", NavButton::Index(Topic::Traits)),
                        ("glossary", NavButton::Index(Topic::Glossary)),
                        ("fossils", NavButton::Index(Topic::Fossils)),
                        ("│", NavButton::Close),
                        ("× close", NavButton::Close),
                    ] {
                        if label == "│" {
                            b.spawn((Text::new(label), font(false, 12.0), TextColor(dim())));
                            continue;
                        }
                        b.spawn((what, Hovered::default(), Text::new(label), font(false, 12.0), TextColor(fg()))).observe(nav_click);
                    }
                });
            });
            card.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), ..default() }).with_children(|row| {
                row.spawn((
                    CardPlate,
                    ImageNode::new(image.clone()),
                    Node { width: Val::Px(PLATE_PX as f32), height: Val::Px(PLATE_PX as f32), flex_shrink: 0.0, ..default() },
                ));
                row.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(6.0), flex_grow: 1.0, flex_shrink: 1.0, min_width: Val::Px(0.0), ..default() })
                    .with_children(|text| {
                        text.spawn((CardName, Text::new(""), font(true, 17.0), TextColor(bright())));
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
                                max_height: Val::Vh(35.0),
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
    link: Res<crate::simthread::Link>,
) {
    ev.propagate(false);
    let Ok(&b) = buttons.get(ev.event_target()) else { return };
    match b {
        NavButton::Back => book.go(Going::Back, &link),
        NavButton::Forward => book.go(Going::Forward, &link),
        NavButton::Index(t) => open(&link, t),
        NavButton::Close => close(&mut book),
    }
}

fn close(book: &mut Book) {
    if let Ok(mut g) = GUIDE.lock() {
        *g = None;
    }
    *book = Book::default();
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
fn spawn_rich(p: &mut ChildSpawnerCommands, rich: &Rich, font: &TextFont, next_group: &mut u32) {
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
                let colour = style_colour(span.style);
                let mut e = parent.spawn((Text::new(text), font.clone(), TextColor(colour)));
                if span.link.is_some() || span.tip.is_some() {
                    e.insert(LinkWord { group: groups[k], base: colour });
                }
                if let Some(tip) = &span.tip {
                    e.insert(Tip(tip.clone()));
                }
                if let Some(topic) = span.link {
                    e.observe(move |mut ev: On<PointerClick>, link: Res<crate::simthread::Link>| {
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
    link: Res<crate::simthread::Link>,
    mut book: ResMut<Book>,
    mut images: ResMut<Assets<Image>>,
    mut panel: Query<&mut Node, (With<CardPanel>, Without<CardPlate>)>,
    mut plate: Query<&mut Node, (With<CardPlate>, Without<CardPanel>)>,
    mut name: Query<&mut Text, With<CardName>>,
    subtitle: Query<Entity, With<CardSubtitle>>,
    sections: Query<Entity, With<CardSections>>,
    mut body: Query<(Entity, &mut ScrollPosition), With<CardBody>>,
    mut shown: Local<u64>,
) {
    let open_now = card_open();
    if open_now && keys.just_pressed(KeyCode::Escape) {
        close(&mut book);
    }
    if open_now && mouse.just_pressed(MouseButton::Back) {
        book.go(Going::Back, &link);
    }
    if open_now && mouse.just_pressed(MouseButton::Forward) {
        book.go(Going::Forward, &link);
    }
    let Ok(guide) = GUIDE.lock() else { return };
    let display = if guide.is_some() { Display::Flex } else { Display::None };
    if let Ok(mut n) = panel.single_mut()
        && n.display != display
    {
        n.display = display;
    }
    let Some(g) = guide.as_ref() else {
        *shown = 0;
        return;
    };
    if *shown == g.version {
        return;
    }
    *shown = g.version;
    book.arrived(g.page.topic);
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
    let body_font = TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(BODY_PX), ..default() };
    let small_font = TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(12.0), ..default() };
    let head_font = TextFont { font: fonts.bold.clone().into(), font_size: FontSize::Px(11.0), ..default() };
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
        scroll.y = 0.0;
        commands.entity(b).despawn_related::<Children>();
        commands.entity(b).with_children(|b| {
            for (k, sec) in g.page.sections.iter().enumerate() {
                b.spawn((SectionAnchor(k), Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(3.0), ..default() })).with_children(|s| {
                    s.spawn((Text::new(sec.heading.to_uppercase()), head_font.clone(), TextColor(crate::ui::dim())));
                    for para in &sec.paras {
                        spawn_rich(s, para, &body_font, &mut group);
                    }
                });
            }
        });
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
