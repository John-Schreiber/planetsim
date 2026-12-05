//! Life's lore on screen: the milestone track and the tree of life's
//! answers to the pointer (DESIGN.md, "scientific names, milestones and an
//! interactive tree"). The field guide itself is in `guide.rs`.
//!
//! - **The tree of life answers the pointer.** Hovering a row of the tree
//!   panel (Tab) names the lineage and its dates; clicking it opens its
//!   field-guide page (extinct lineages get their fossil record).
//! - **Milestone track.** A strip under the time bar: how many milestones
//!   are reached, the latest few with when and by whom, then the likeliest
//!   ones ahead with the forecast's odds ("first forests? 60 % · ~12 Myr"),
//!   then greyed "?"s, which gives the player goals.

use std::sync::Mutex;

use bevy::prelude::*;

// -------------------------------------------------------- milestone track

/// One milestone as shown: its title, and when and by whom it was reached.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MilestoneShown {
    pub(crate) title: &'static str,
    /// (when, by whom, their tree node)
    pub(crate) reached: Option<(f64, Option<String>, Option<u32>)>,
}

/// Every milestone, in table order, for the frame.
pub(crate) fn milestones(world: &sim::World) -> Vec<MilestoneShown> {
    let life = &world.life;
    sim::milestones::milestones()
        .iter()
        .enumerate()
        .map(|(mi, m)| MilestoneShown {
            title: &m.title,
            reached: life.reached.iter().find(|r| r.milestone as usize == mi).map(|r| {
                (r.time_myr, r.node.and_then(|n| life.tree.get(n as usize)).map(|node| node.name.clone()), r.node)
            }),
        })
        .collect()
}

#[derive(Component)]
pub(crate) struct MilestoneRow;

pub(crate) fn spawn_track(mut commands: Commands) {
    let mut row = commands.spawn((
        MilestoneRow,
        crate::windows::Win::new("milestones", crate::windows::Dock::Top, 2),
        Node {
            max_width: Val::Px(980.0),
            flex_direction: FlexDirection::Row,
            // One row; all of them while the pointer is over it
            // (`expand_track`).
            flex_wrap: FlexWrap::NoWrap,
            overflow: Overflow::clip_x(),
            justify_content: JustifyContent::FlexStart,
            column_gap: Val::Px(6.0),
            row_gap: Val::Px(3.0),
            ..default()
        },
    ));
    crate::windows::handle(&mut row);
}

/// The milestone strip is one row, clipped; pointing at it shows every
/// chip (docs/ui-review.md: "one row under the menu bar; it expands on
/// hover").
pub(crate) fn expand_track(mut row: Query<(&bevy::picking::hover::Hovered, &mut Node), With<MilestoneRow>>) {
    for (h, mut n) in &mut row {
        let (wrap, justify) = if h.get() { (FlexWrap::Wrap, JustifyContent::Center) } else { (FlexWrap::NoWrap, JustifyContent::FlexStart) };
        if n.flex_wrap != wrap {
            n.flex_wrap = wrap;
            n.justify_content = justify;
        }
    }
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
        // A chip; one naming who reached a milestone opens their page.
        let chip = |r: &mut ChildSpawnerCommands, text: String, colour: Color, node: Option<u32>| {
            r.spawn((
                Node {
                    padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
                    // Whole chips in one row; the strip clips the rest.
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(panel_bg()),
                BorderColor::all(line()),
            ))
            .with_children(|c| {
                let mut t = c.spawn((Text::new(text), font.clone(), TextColor(colour)));
                if let Some(n) = node {
                    t.insert((
                        crate::guide::LinkWord { group: 3_000_000 + n, base: colour },
                        crate::windows::Tip("open in the field guide".into()),
                    ))
                    .observe(move |mut ev: On<bevy::picking::events::PointerClick>, link: Res<crate::simthread::Link>| {
                        ev.propagate(false);
                        let _ = link.tx.send(crate::simthread::Command::FieldGuide(n));
                    });
                }
            });
        };
        chip(r, format!("milestones {}/{}", reached.len(), ms.len()), dim(), None);
        for m in reached.iter().skip(reached.len().saturating_sub(TRACK_RECENT)) {
            let (t, who, node) = m.reached.as_ref().expect("filtered to reached");
            let by = who.as_deref().map(|w| format!(", {w}")).unwrap_or_default();
            chip(r, format!("{} ({t:.0} Myr{by})", m.title), bright(), *node);
        }
        for &(m, pct, wait) in &odds {
            chip(r, format!("{}? {pct} % · ~{wait} Myr", ms[m as usize].title), fg(), None);
        }
        for _ in 0..ahead.saturating_sub(odds.len()).min(TRACK_AHEAD) {
            chip(r, "?".into(), dim(), None);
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
                None => format!("since {:.1} Myr, alive", row.born_myr),
            };
            format!("{}   {dates}   click: field guide", row.name)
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
            Hit::Row(row) => {
                let _ = link.tx.send(crate::simthread::Command::FieldGuide(row.node));
            }
            Hit::Band(b) => {
                let _ = link.tx.send(crate::simthread::Command::TreeExpand(b.order));
            }
        }
    }
}
