//! Life's lore on screen: the field-guide card with its specimen plate, and
//! the milestone track (DESIGN.md, "scientific names, milestones and an
//! interactive tree").
//!
//! - **Field-guide card.** Clicking a species in the inspect panel opens its
//!   entry: the engraved plate (`Evolution::plate`) beside the name,
//!   taxonomy, appearance, range, ecology, history, etymology and Latin
//!   diagnosis (`Evolution::field_guide`). The sim thread builds the card on
//!   request and hands it over through `GUIDE`; Esc closes it.
//! - **The tree of life answers the pointer.** Hovering a row of the tree
//!   panel (Tab) names the lineage and its dates; clicking it opens its
//!   field-guide card (extinct lineages say so).
//! - **Milestone track.** A strip under the time bar: how many milestones
//!   are reached, the latest few with when and by whom, then the likeliest
//!   ones ahead with the forecast's odds ("first forests? 60 % · ~12 Myr"),
//!   then greyed "?"s, which gives the player goals.

use std::sync::Mutex;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

/// Plate size, pixels.
pub(crate) const PLATE_PX: u32 = 256;

/// A field-guide card, built on the sim thread.
pub(crate) struct Guide {
    /// Bumped for each new card, so the app uploads the plate once.
    pub(crate) version: u64,
    pub(crate) name: String,
    pub(crate) taxonomy: String,
    /// Appearance, range, ecology, history, etymology and diagnosis, as
    /// paragraphs.
    pub(crate) body: String,
    /// RGBA, `PLATE_PX` square.
    pub(crate) plate: Vec<u8>,
}

/// The open card, if any (the sim thread writes, the app reads).
pub(crate) static GUIDE: Mutex<Option<Guide>> = Mutex::new(None);

/// Build the card for the living lineage at tree node `node`, or None if it
/// has died out.
pub(crate) fn build_guide(world: &sim::World, node: u32, version: u64) -> Option<Guide> {
    let life = &world.life;
    let l = life.lineages.iter().find(|l| l.node == node)?;
    let e = life.field_guide(l);
    let plate = life.plate(l, PLATE_PX as usize);
    let body = [&e.appearance, &e.range, &e.ecology, &e.history, &e.etymology]
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .chain((!e.diagnosis.is_empty()).then(|| format!("Diagnosis: {}", e.diagnosis)))
        .collect::<Vec<_>>()
        .join("\n\n");
    Some(Guide { version, name: e.name, taxonomy: e.taxonomy, body, plate: plate.rgba })
}

/// Whether a card is open (Esc closes it before anything else).
pub(crate) fn card_open() -> bool {
    GUIDE.lock().is_ok_and(|g| g.is_some())
}

// ------------------------------------------------------------------- card

#[derive(Component)]
pub(crate) struct CardPanel;
#[derive(Component)]
pub(crate) struct CardName;
#[derive(Component)]
pub(crate) struct CardTaxonomy;
#[derive(Component)]
pub(crate) struct CardBody;

#[derive(Resource)]
pub(crate) struct CardImage(Handle<Image>);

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
            bevy::picking::hover::Hovered::default(),
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(64.0),
                left: Val::Px(10.0),
                width: Val::Px(720.0),
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(12.0),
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
            card.spawn((ImageNode::new(image.clone()), Node { width: Val::Px(PLATE_PX as f32), height: Val::Px(PLATE_PX as f32), ..default() }));
            card.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(4.0), flex_grow: 1.0, ..default() }).with_children(|text| {
                text.spawn((Text::new("FIELD GUIDE   (Esc closes)"), font(true, 11.0), TextColor(dim())));
                text.spawn((CardName, Text::new(""), font(true, 16.0), TextColor(bright())));
                text.spawn((CardTaxonomy, Text::new(""), font(false, 12.0), TextColor(dim())));
                text.spawn((CardBody, Text::new(""), font(false, 13.0), TextColor(fg())));
            });
        });
    commands.insert_resource(CardImage(image));
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn update_card(
    keys: Res<ButtonInput<KeyCode>>,
    card_image: Res<CardImage>,
    mut images: ResMut<Assets<Image>>,
    mut panel: Query<&mut Node, With<CardPanel>>,
    mut name: Query<&mut Text, (With<CardName>, Without<CardTaxonomy>, Without<CardBody>)>,
    mut taxonomy: Query<&mut Text, (With<CardTaxonomy>, Without<CardName>, Without<CardBody>)>,
    mut body: Query<&mut Text, (With<CardBody>, Without<CardName>, Without<CardTaxonomy>)>,
    mut shown: Local<u64>,
) {
    let Ok(mut guide) = GUIDE.lock() else { return };
    if keys.just_pressed(KeyCode::Escape) {
        *guide = None;
    }
    let display = if guide.is_some() { Display::Flex } else { Display::None };
    if let Ok(mut n) = panel.single_mut()
        && n.display != display
    {
        n.display = display;
    }
    let Some(g) = guide.as_ref() else { return };
    if *shown == g.version {
        return;
    }
    *shown = g.version;
    if let Some(mut img) = images.get_mut(&card_image.0) {
        img.data = Some(g.plate.clone());
    }
    if let Ok(mut t) = name.single_mut() {
        t.0 = g.name.clone();
    }
    if let Ok(mut t) = taxonomy.single_mut() {
        t.0 = g.taxonomy.clone();
    }
    if let Ok(mut t) = body.single_mut() {
        t.0 = g.body.clone();
    }
}

// -------------------------------------------------------- milestone track

/// One milestone as shown: its title, and when and by whom it was reached.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MilestoneShown {
    pub(crate) title: &'static str,
    pub(crate) reached: Option<(f64, Option<String>)>,
}

/// Every milestone, in table order, for the frame.
pub(crate) fn milestones(world: &sim::World) -> Vec<MilestoneShown> {
    let life = &world.life;
    sim::milestones::MILESTONES
        .iter()
        .enumerate()
        .map(|(mi, m)| MilestoneShown {
            title: m.title,
            reached: life.reached.iter().find(|r| r.milestone as usize == mi).map(|r| {
                (r.time_myr, r.node.and_then(|n| life.tree.get(n as usize)).map(|node| node.name.clone()))
            }),
        })
        .collect()
}

#[derive(Component)]
pub(crate) struct MilestoneRow;

pub(crate) fn spawn_track(mut commands: Commands) {
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Px(48.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_children(|root| {
            root.spawn((
                MilestoneRow,
                Node {
                    max_width: Val::Px(980.0),
                    flex_direction: FlexDirection::Row,
                    flex_wrap: FlexWrap::Wrap,
                    justify_content: JustifyContent::Center,
                    column_gap: Val::Px(6.0),
                    row_gap: Val::Px(3.0),
                    ..default()
                },
            ));
        });
}

/// Milestones reached shown by name on the strip (the latest ones).
const TRACK_RECENT: usize = 4;
/// "?" slots shown for milestones still ahead.
const TRACK_AHEAD: usize = 6;
/// Milestones ahead shown with the forecast's odds.
const TRACK_ODDS: usize = 3;

/// Rebuild the strip when the set of reached milestones changes: the count,
/// the latest few reached (oldest first), then a few "?"s still ahead.
#[allow(clippy::type_complexity)]
pub(crate) fn update_track(
    mut commands: Commands,
    latest: Res<crate::ui::Latest>,
    fonts: Res<crate::ui::UiFonts>,
    row: Query<Entity, With<MilestoneRow>>,
    mut shown: Local<(Vec<MilestoneShown>, Vec<(u16, u32, u32)>)>,
) {
    use crate::ui::{bright, dim, fg, line, panel_bg};
    let Some(f) = &latest.0 else { return };
    let ms = &f.life.milestones;
    // Odds for milestones not yet reached, rounded so the strip only
    // changes when they visibly do.
    let odds: Vec<(u16, u32, u32)> = f
        .life
        .milestone_odds
        .iter()
        .filter(|(m, _, _)| ms.get(*m as usize).is_some_and(|x| x.reached.is_none()))
        .take(TRACK_ODDS)
        .map(|&(m, share, wait)| (m, (share * 100.0).round() as u32, wait.max(0.0).round() as u32))
        .collect();
    if shown.0 == *ms && shown.1 == odds {
        return;
    }
    *shown = (ms.clone(), odds.clone());
    let Ok(row) = row.single() else { return };
    let mut reached: Vec<&MilestoneShown> = ms.iter().filter(|m| m.reached.is_some()).collect();
    reached.sort_by(|a, b| a.reached.as_ref().map(|r| r.0).unwrap_or(0.0).total_cmp(&b.reached.as_ref().map(|r| r.0).unwrap_or(0.0)));
    let ahead = ms.len() - reached.len();
    let font = TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(11.0), ..default() };
    commands.entity(row).despawn_related::<Children>();
    commands.entity(row).with_children(|r| {
        let chip = |r: &mut ChildSpawnerCommands, text: String, colour: Color| {
            r.spawn((
                Node {
                    padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
                    ..default()
                },
                BackgroundColor(panel_bg()),
                BorderColor::all(line()),
            ))
            .with_children(|c| {
                c.spawn((Text::new(text), font.clone(), TextColor(colour)));
            });
        };
        chip(r, format!("milestones {}/{}", reached.len(), ms.len()), dim());
        for m in reached.iter().skip(reached.len().saturating_sub(TRACK_RECENT)) {
            let (t, who) = m.reached.as_ref().expect("filtered to reached");
            let by = who.as_deref().map(|w| format!(", {w}")).unwrap_or_default();
            chip(r, format!("{} ({t:.0} Myr{by})", m.title), bright());
        }
        for &(m, pct, wait) in &odds {
            chip(r, format!("{}? {pct} % · ~{wait} Myr", ms[m as usize].title), fg());
        }
        for _ in 0..ahead.saturating_sub(odds.len()).min(TRACK_AHEAD) {
            chip(r, "?".into(), dim());
        }
    });
}

// ------------------------------------------------------------ tree hover

/// The tree panel's image.
#[derive(Component)]
pub(crate) struct TreeImage;

/// The tree as drawn on the sim thread, with what's where in it.
pub(crate) struct TreeShown {
    pub(crate) version: u64,
    pub(crate) px: Vec<u8>,
    pub(crate) rows: Vec<crate::tree::Row>,
    pub(crate) bands: Vec<crate::tree::Band>,
    pub(crate) clades: bool,
}

/// The latest tree, handed over directly: the panel shouldn't wait for the
/// terrain playback, which follows game time.
pub(crate) static TREE: Mutex<Option<TreeShown>> = Mutex::new(None);

/// The layout of the tree image the panel shows (for hover and click).
#[derive(Resource, Default)]
pub(crate) struct TreeLayout {
    pub(crate) rows: Vec<crate::tree::Row>,
    pub(crate) bands: Vec<crate::tree::Band>,
    pub(crate) clades: bool,
}

/// A band's name drawn over the tree image.
#[derive(Component)]
pub(crate) struct TreeLabel;

/// Upload a newly drawn tree to the panel's image, and label the clade
/// bands that are tall enough to carry a name.
#[allow(clippy::too_many_arguments)]
pub(crate) fn upload_tree(
    mut commands: Commands,
    fonts: Res<crate::ui::UiFonts>,
    ui_state: Res<crate::ui::UiState>,
    mut images: ResMut<Assets<Image>>,
    mut layout: ResMut<TreeLayout>,
    image: Query<Entity, With<TreeImage>>,
    labels: Query<Entity, With<TreeLabel>>,
    mut shown: Local<u64>,
    mut labelled: Local<Vec<(u32, u32, String)>>,
) {
    let Ok(mut slot) = TREE.lock() else { return };
    let Some(t) = slot.as_mut() else { return };
    if t.version == *shown {
        return;
    }
    *shown = t.version;
    crate::ui::update_tree_image(&ui_state, &mut images, std::mem::take(&mut t.px));
    layout.rows = std::mem::take(&mut t.rows);
    layout.bands = std::mem::take(&mut t.bands);
    layout.clades = t.clades;
    // Labels: rebuilt only when the bands that carry one move or change.
    let want: Vec<(u32, u32, String)> = if layout.clades {
        layout.bands.iter().filter(|b| b.y1 - b.y0 >= 12).map(|b| (b.y0, b.y1, b.name.clone())).collect()
    } else {
        Vec::new()
    };
    if *labelled == want {
        return;
    }
    for e in &labels {
        commands.entity(e).despawn();
    }
    *labelled = want;
    let Ok(img) = image.single() else { return };
    let scale = 1.0; // the image is drawn at its own pixel size
    for (y0, y1, name) in labelled.iter() {
        let top = scale * (0.5 * (*y0 + *y1) as f32 - 7.0);
        commands.spawn((
            TreeLabel,
            ChildOf(img),
            Node { position_type: PositionType::Absolute, left: Val::Px(6.0), top: Val::Px(top), ..default() },
            Text::new(name.clone()),
            TextFont { font: fonts.bold.clone().into(), font_size: FontSize::Px(11.0), ..default() },
            TextColor(Color::srgb(0.95, 0.92, 0.85)),
            TextShadow::default(),
        ));
    }
}

#[derive(Component)]
pub(crate) struct TreeTip;

pub(crate) fn spawn_tree_tip(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{bright, line, panel_bg};
    commands
        .spawn((
            TreeTip,
            Node {
                position_type: PositionType::Absolute,
                padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
                display: Display::None,
                ..default()
            },
            BackgroundColor(panel_bg().with_alpha(0.96)),
            BorderColor::all(line()),
            GlobalZIndex(20),
        ))
        .with_children(|t| {
            t.spawn((Text::new(""), TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(12.0), ..default() }, TextColor(bright())));
        });
}

/// The pointer's height over the tree image, in image pixels.
fn image_y(window: &Window, node: &ComputedNode, at: &bevy::ui::UiGlobalTransform) -> Option<f32> {
    let cursor = window.physical_cursor_position()?;
    let size = node.size();
    let local = cursor - (at.translation - 0.5 * size);
    (local.x >= 0.0 && local.y >= 0.0 && local.x <= size.x && local.y <= size.y).then(|| local.y / size.y * crate::ui::TREE_H as f32)
}

/// The tree row under the pointer, if the pointer is over the tree image.
fn row_under(
    window: &Window,
    node: &ComputedNode,
    at: &bevy::ui::UiGlobalTransform,
    rows: &[crate::tree::Row],
) -> Option<usize> {
    let cursor = window.physical_cursor_position()?;
    let size = node.size();
    let top_left = at.translation - 0.5 * size;
    let local = cursor - top_left;
    if rows.is_empty() || local.x < 0.0 || local.y < 0.0 || local.x > size.x || local.y > size.y {
        return None;
    }
    // Image pixels (the image may be drawn scaled).
    let y = local.y / size.y * crate::ui::TREE_H as f32;
    let row_h = (crate::ui::TREE_H as f32 - 4.0) / rows.len() as f32;
    let k = ((y - 2.0) / row_h).floor();
    (k >= 0.0 && (k as usize) < rows.len()).then_some(k as usize)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn tree_hover(
    buttons: Res<ButtonInput<MouseButton>>,
    layout: Res<TreeLayout>,
    link: Res<crate::simthread::Link>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    image: Query<(&ComputedNode, &bevy::ui::UiGlobalTransform, &InheritedVisibility), With<TreeImage>>,
    mut tip: Query<(&mut Node, &Children), With<TreeTip>>,
    mut text: Query<&mut Text>,
) {
    let (Ok(window), Ok((node, at, visible)), Ok((mut tip_node, tip_children))) = (window.single(), image.single(), tip.single_mut()) else {
        return;
    };
    // What's under the pointer: a clade band, or a lineage row.
    enum Hit<'a> {
        Band(&'a crate::tree::Band),
        Row(&'a crate::tree::Row),
    }
    let hit = if !visible.get() {
        None
    } else if layout.clades {
        image_y(window, node, at).and_then(|y| layout.bands.iter().find(|b| (b.y0 as f32..=b.y1 as f32).contains(&y)).map(Hit::Band))
    } else {
        row_under(window, node, at, &layout.rows).map(|k| Hit::Row(&layout.rows[k]))
    };
    let Some(hit) = hit else {
        if tip_node.display != Display::None {
            tip_node.display = Display::None;
        }
        return;
    };
    let label = match &hit {
        Hit::Row(row) => {
            let dates = match row.died_myr {
                Some(d) => format!("{:.1}–{:.1} Myr, extinct", row.born_myr, d),
                None => format!("since {:.1} Myr, alive (click: field guide)", row.born_myr),
            };
            format!("{}   {dates}", row.name)
        }
        Hit::Band(b) => {
            let click = if b.rank == "order" { "click: its families" } else { "click: close the order" };
            let ety = if b.etymology.is_empty() { String::new() } else { format!("
{}", b.etymology) };
            format!("{} ({})   {} alive, {} ever, since {:.1} Myr   {click}{ety}", b.name, b.rank, b.alive, b.ever, b.born_myr)
        }
    };
    if let Some(&child) = tip_children.first()
        && let Ok(mut t) = text.get_mut(child)
        && t.0 != label
    {
        t.0 = label;
    }
    if let Some(cursor) = window.cursor_position() {
        tip_node.left = Val::Px(cursor.x + 14.0);
        tip_node.top = Val::Px(cursor.y + 10.0);
    }
    tip_node.display = Display::Flex;
    if buttons.just_pressed(MouseButton::Left) {
        match hit {
            Hit::Row(row) if row.died_myr.is_none() => {
                let _ = link.tx.send(crate::simthread::Command::FieldGuide(row.node));
            }
            Hit::Band(b) => {
                let _ = link.tx.send(crate::simthread::Command::TreeExpand(b.order));
            }
            _ => {}
        }
    }
}
