//! Bottom-centre map furniture: the active layer's legend (continuous
//! scales as gradient bars with ticks, categories as swatches) and a scale
//! bar.
//!
//! The legend comes from `sim::render::legend`, built from the same colour
//! tables the layer paints with, so the key can't drift from the colours.
//! It is rebuilt only when the layer changes.
//!
//! The scale bar measures the ground under the middle of the screen: the
//! camera's distance to it and the field of view give km per pixel (on the
//! flat map, north–south distance, which is true everywhere on this
//! projection). The bar takes a round length (1, 2 or 5 × 10ⁿ) near
//! `BAR_PX` long.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use sim::render::Layer;

use crate::mapview::MapView;

/// Planet radius, km (the globe has radius 1).
const RADIUS_KM: f32 = 6371.0;
/// About how long the scale bar is drawn, pixels.
const BAR_PX: f32 = 140.0;
/// Length of a legend's colour scales, pixels: a whole number of pixels
/// per slice (`sim::render` uses 48), or rounding leaves seams.
const SCALE_PX: f32 = 384.0;

#[derive(Component)]
pub(crate) struct LegendTitle;
#[derive(Component)]
pub(crate) struct LegendRow;
#[derive(Component)]
pub(crate) struct LegendNote;
#[derive(Component)]
pub(crate) struct ScaleBar;
#[derive(Component)]
pub(crate) struct ScaleLabel;

pub(crate) fn spawn_hud(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{bright, dim, fg, line, panel_bg};
    let small = |size: f32| TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(size), ..default() };
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(96.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_children(|root| {
            root.spawn((
                Node {
                    max_width: Val::Px(640.0),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)),
                    row_gap: Val::Px(4.0),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::px(4.0, 4.0, 4.0, 4.0),
                    ..default()
                },
                BackgroundColor(panel_bg()),
                BorderColor::all(line()),
            ))
            .with_children(|p| {
                // Title, then the scale bar on the same line.
                p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(14.0), align_items: AlignItems::Center, ..default() })
                    .with_children(|row| {
                        row.spawn((
                            LegendTitle,
                            Text::new(""),
                            TextFont { font: fonts.bold.clone().into(), font_size: FontSize::Px(12.0), ..default() },
                            TextColor(bright()),
                        ));
                        row.spawn((ScaleBar, Node { width: Val::Px(BAR_PX), height: Val::Px(3.0), ..default() }, BackgroundColor(bright())));
                        row.spawn((ScaleLabel, Text::new(""), small(12.0), TextColor(fg())));
                    });
                p.spawn((LegendRow, Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(3.0), ..default() }));
                p.spawn((LegendNote, Text::new(""), small(11.0), TextColor(dim())));
            });
        });
}

/// Rebuild the legend when the layer changes.
pub(crate) fn update_legend(
    mut commands: Commands,
    latest: Res<crate::ui::Latest>,
    fonts: Res<crate::ui::UiFonts>,
    mut shown: Local<Option<Layer>>,
    mut title: Query<&mut Text, (With<LegendTitle>, Without<LegendNote>)>,
    mut note: Query<&mut Text, (With<LegendNote>, Without<LegendTitle>)>,
    row: Query<Entity, With<LegendRow>>,
) {
    let Some(frame) = &latest.0 else { return };
    if *shown == Some(frame.layer) {
        return;
    }
    *shown = Some(frame.layer);
    let legend = sim::render::legend(frame.layer);
    if let Ok(mut t) = title.single_mut() {
        t.0 = legend.title.to_string();
    }
    if let Ok(mut t) = note.single_mut() {
        t.0 = legend.note.to_string();
    }
    let Ok(row) = row.single() else { return };
    let font = |size: f32| TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(size), ..default() };
    commands.entity(row).despawn_related::<Children>();
    commands.entity(row).with_children(|r| {
        // Continuous scales: a label, a gradient bar of slices, ticks below.
        for sc in legend.scales {
            r.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(6.0), align_items: AlignItems::FlexStart, ..default() })
                .with_children(|line| {
                    line.spawn((Text::new(sc.label), font(11.0), TextColor(crate::ui::fg()), Node { width: Val::Px(84.0), ..default() }));
                    line.spawn(Node { flex_direction: FlexDirection::Column, width: Val::Px(SCALE_PX), ..default() }).with_children(|col| {
                        col.spawn(Node { flex_direction: FlexDirection::Row, height: Val::Px(9.0), ..default() }).with_children(|bar| {
                            for [cr, cg, cb] in &sc.colours {
                                bar.spawn((Node { flex_grow: 1.0, height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::linear_rgb(*cr, *cg, *cb))));
                            }
                        });
                        // Ticks: absolutely placed under the bar, centred on their
                        // stop (the end ones kept inside).
                        col.spawn(Node { height: Val::Px(13.0), ..default() }).with_children(|ticks| {
                            let n = sc.ticks.len();
                            for (k, (pos, label)) in sc.ticks.into_iter().enumerate() {
                                let mut node = Node { position_type: PositionType::Absolute, top: Val::Px(0.0), ..default() };
                                if k == 0 {
                                    node.left = Val::Px(0.0);
                                } else if k + 1 == n {
                                    node.right = Val::Px(0.0);
                                } else {
                                    node.left = Val::Px(pos * SCALE_PX - 14.0);
                                }
                                ticks.spawn((Text::new(label), font(10.0), TextColor(crate::ui::dim()), node));
                            }
                        });
                    });
                });
        }
        // Categories: swatches that wrap.
        if !legend.swatches.is_empty() {
            r.spawn(Node { flex_direction: FlexDirection::Row, flex_wrap: FlexWrap::Wrap, column_gap: Val::Px(10.0), row_gap: Val::Px(2.0), ..default() })
                .with_children(|wrap| {
                    for (label, [cr, cg, cb]) in legend.swatches {
                        wrap.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(4.0), align_items: AlignItems::Center, ..default() })
                            .with_children(|e| {
                                e.spawn((
                                    Node { width: Val::Px(11.0), height: Val::Px(11.0), border: UiRect::all(Val::Px(1.0)), ..default() },
                                    BackgroundColor(Color::linear_rgb(cr, cg, cb)),
                                    BorderColor::all(crate::ui::line()),
                                ));
                                e.spawn((Text::new(label), font(11.0), TextColor(crate::ui::fg())));
                            });
                    }
                });
        }
    });
}

/// A round length near `target` km: 1, 2 or 5 × 10ⁿ.
fn round_length(target: f32) -> f32 {
    let p = 10f32.powf(target.max(1e-6).log10().floor());
    [5.0, 2.0, 1.0].into_iter().map(|m| m * p).find(|&v| v <= target).unwrap_or(p)
}

pub(crate) fn update_scale(
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform, &Projection), With<Camera3d>>,
    globe: Res<crate::globe::Globe>,
    map: Res<MapView>,
    mut bar: Query<&mut Node, With<ScaleBar>>,
    mut label: Query<&mut Text, With<ScaleLabel>>,
) {
    let (Ok(window), Ok((cam, tf, projection))) = (window.single(), camera.single()) else { return };
    let fov = match projection {
        Projection::Perspective(p) => p.fov,
        _ => std::f32::consts::FRAC_PI_4,
    };
    let eye = tf.translation();
    // Distance to the ground under the middle of the screen.
    let distance = if map.t > 0.5 {
        eye.z.max(1e-6)
    } else {
        let centre = Vec2::new(window.width(), window.height()) * 0.5;
        match crate::pick::surface_under(centre, cam, tf, &globe, map.t) {
            Some(h) => (eye - h.bevy_dir).length(),
            None => (eye.length() - 1.0).max(1e-6),
        }
    };
    let km_per_px = 2.0 * distance * (fov * 0.5).tan() / window.height().max(1.0) * RADIUS_KM;
    let km = round_length(BAR_PX * km_per_px);
    let px = km / km_per_px;
    if let Ok(mut n) = bar.single_mut() {
        let w = Val::Px(px);
        if n.width != w {
            n.width = w;
        }
    }
    if let Ok(mut t) = label.single_mut() {
        let s = if km >= 1.0 { format!("{km:.0} km") } else { format!("{:.0} m", km * 1000.0) };
        if t.0 != s {
            t.0 = s;
        }
    }
}
