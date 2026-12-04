//! Map furniture: the active layer's legend, bottom centre (continuous
//! scales as gradient bars with ticks, categories as swatches), and the
//! altimeter, bottom right: a log ladder of camera altitude from the
//! farthest zoom to the lowest, with the band where clouds thin out, and a
//! scale bar under it.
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

/// Height of the altimeter's ladder and its width, pixels.
const LADDER_PX: f32 = 150.0;
const LADDER_W: f32 = 140.0;
/// Where the ladder's line runs, from the left, pixels: tick labels to the
/// left of it, the cloud band to the right.
const TRACK_X: f32 = 66.0;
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
#[derive(Component)]
pub(crate) struct AltLabel;
/// The ladder's ticks and cloud band, rebuilt when the planet's size changes.
#[derive(Component)]
pub(crate) struct AltMarks;
/// Where the camera is on the ladder, and where it is easing to.
#[derive(Component)]
pub(crate) struct AltNow;
#[derive(Component)]
pub(crate) struct AltTarget;

/// Pixels down the ladder for an altitude (globe radii): the farthest zoom
/// at the top, the lowest at the bottom, in log steps like the zoom itself.
fn ladder_y(altitude: f32) -> f32 {
    use crate::camera::{MAX_ALTITUDE, MIN_ALTITUDE};
    let t = (MAX_ALTITUDE / altitude.clamp(MIN_ALTITUDE, MAX_ALTITUDE)).ln() / (MAX_ALTITUDE / MIN_ALTITUDE).ln();
    t * LADDER_PX
}

pub(crate) fn spawn_hud(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{bright, dim, fg, line, panel_bg};
    let small = |size: f32| TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(size), ..default() };
    let mut legend = commands.spawn((crate::windows::Win::new("legend", crate::windows::Dock::Bottom, 1), Node::default()));
    crate::windows::handle(&mut legend);
    legend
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
                p.spawn((
                    LegendTitle,
                    Text::new(""),
                    TextFont { font: fonts.bold.clone().into(), font_size: FontSize::Px(12.0), ..default() },
                    TextColor(bright()),
                ));
                p.spawn((LegendRow, Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(3.0), ..default() }));
                p.spawn((LegendNote, Text::new(""), small(11.0), TextColor(dim())));
            });
        });

    // The altimeter: readout, ladder, scale bar.
    let mut alt = commands.spawn((crate::windows::Win::new("altimeter", crate::windows::Dock::BottomRight, 0), Node::default()));
    crate::windows::handle(&mut alt);
    alt.with_children(|root| {
        root.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)),
                row_gap: Val::Px(6.0),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::px(4.0, 4.0, 4.0, 4.0),
                ..default()
            },
            BackgroundColor(panel_bg()),
            BorderColor::all(line()),
        ))
        .with_children(|p| {
            p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), align_items: AlignItems::Baseline, ..default() })
                .with_children(|row| {
                    row.spawn((Text::new("ALTITUDE"), TextFont { font: fonts.bold.clone().into(), font_size: FontSize::Px(11.0), ..default() }, TextColor(dim())));
                    row.spawn((AltLabel, Text::new(""), small(12.0), TextColor(bright())));
                });
            p.spawn(Node { width: Val::Px(LADDER_W), height: Val::Px(LADDER_PX), ..default() }).with_children(|ladder| {
                // The line, then the marks (filled in by `update_altimeter`),
                // then the markers on top.
                ladder.spawn((
                    Node { position_type: PositionType::Absolute, left: Val::Px(TRACK_X), top: Val::Px(0.0), width: Val::Px(1.0), height: Val::Percent(100.0), ..default() },
                    BackgroundColor(dim()),
                ));
                ladder.spawn((AltMarks, Node { position_type: PositionType::Absolute, left: Val::Px(0.0), top: Val::Px(0.0), width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() }));
                ladder.spawn((
                    AltTarget,
                    Node { position_type: PositionType::Absolute, left: Val::Px(TRACK_X - 5.0), width: Val::Px(11.0), height: Val::Px(1.0), ..default() },
                    BackgroundColor(fg()),
                ));
                ladder.spawn((
                    AltNow,
                    Node { position_type: PositionType::Absolute, left: Val::Px(TRACK_X - 9.0), width: Val::Px(19.0), height: Val::Px(3.0), ..default() },
                    BackgroundColor(bright()),
                ));
            });
            p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), align_items: AlignItems::Center, ..default() })
                .with_children(|row| {
                    row.spawn((ScaleBar, Node { width: Val::Px(BAR_PX), height: Val::Px(3.0), ..default() }, BackgroundColor(bright())));
                    row.spawn((ScaleLabel, Text::new(""), small(12.0), TextColor(fg())));
                });
        });
    });
}

/// Distance in km, to a sensible precision.
fn km_text(km: f32) -> String {
    if km >= 100.0 {
        format!("{km:.0} km")
    } else if km >= 1.0 {
        format!("{km:.1} km")
    } else {
        format!("{:.0} m", km * 1000.0)
    }
}

/// Move the altimeter's markers; rebuild its ticks and cloud band when the
/// planet's size changes (ticks are round kilometres).
pub(crate) fn update_altimeter(
    mut commands: Commands,
    orbit: Res<crate::camera::Orbit>,
    globe: Res<crate::globe::Globe>,
    fonts: Res<crate::ui::UiFonts>,
    mut built_for: Local<f32>,
    marks: Query<Entity, With<AltMarks>>,
    mut now: Query<&mut Node, (With<AltNow>, Without<AltTarget>)>,
    mut target: Query<&mut Node, (With<AltTarget>, Without<AltNow>)>,
    mut label: Query<&mut Text, With<AltLabel>>,
) {
    use crate::camera::{CLOUDS_FULL, CLOUDS_GONE, MAX_ALTITUDE, MIN_ALTITUDE};
    let radius_km = globe.radius_m / 1000.0;
    if let Ok(mut n) = now.single_mut() {
        let top = Val::Px(ladder_y(orbit.altitude) - 1.0);
        if n.top != top {
            n.top = top;
        }
    }
    if let Ok(mut n) = target.single_mut() {
        let top = Val::Px(ladder_y(orbit.target_altitude));
        if n.top != top {
            n.top = top;
        }
    }
    if let Ok(mut t) = label.single_mut() {
        let s = km_text(orbit.altitude * radius_km);
        if t.0 != s {
            t.0 = s;
        }
    }
    if *built_for == radius_km || radius_km <= 0.0 {
        return;
    }
    let Ok(marks) = marks.single() else { return };
    *built_for = radius_km;
    let font = TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(10.0), ..default() };
    commands.entity(marks).despawn_related::<Children>();
    commands.entity(marks).with_children(|m| {
        // The cloud band: slices fading from full cover at the top of the
        // band to none at its foot, as the shader fades them.
        let (y0, y1) = (ladder_y(CLOUDS_FULL), ladder_y(CLOUDS_GONE));
        let n = 12;
        for k in 0..n {
            let a = y0 + (y1 - y0) * k as f32 / n as f32;
            let b = y0 + (y1 - y0) * (k + 1) as f32 / n as f32;
            // The shader's smoothstep, on altitude at the slice's middle.
            let alt = (MAX_ALTITUDE.ln() - (a + b) * 0.5 / LADDER_PX * (MAX_ALTITUDE / MIN_ALTITUDE).ln()).exp();
            let x = ((alt - CLOUDS_GONE) / (CLOUDS_FULL - CLOUDS_GONE)).clamp(0.0, 1.0);
            let cover = x * x * (3.0 - 2.0 * x);
            m.spawn((
                Node { position_type: PositionType::Absolute, left: Val::Px(TRACK_X + 3.0), top: Val::Px(a), width: Val::Px(8.0), height: Val::Px(b - a + 0.5), ..default() },
                BackgroundColor(crate::ui::fg().with_alpha(0.08 + 0.42 * cover)),
            ));
        }
        m.spawn((
            Text::new("clouds"),
            font.clone(),
            TextColor(crate::ui::dim()),
            Node { position_type: PositionType::Absolute, left: Val::Px(TRACK_X + 15.0), top: Val::Px(0.5 * (y0 + y1) - 7.0), ..default() },
        ));
        // Ticks at whole powers of ten km, labelled to the left.
        let lo = (MIN_ALTITUDE * radius_km).log10().ceil() as i32;
        let hi = (MAX_ALTITUDE * radius_km).log10().floor() as i32;
        for e in lo..=hi {
            let km = 10f32.powi(e);
            let y = ladder_y(km / radius_km);
            m.spawn((
                Node { position_type: PositionType::Absolute, left: Val::Px(TRACK_X - 4.0), top: Val::Px(y), width: Val::Px(4.0), height: Val::Px(1.0), ..default() },
                BackgroundColor(crate::ui::dim()),
            ));
            let text = if km >= 1000.0 { format!("{},000 km", km as u32 / 1000) } else { km_text(km) };
            m.spawn((
                Text::new(text),
                font.clone(),
                TextColor(crate::ui::dim()),
                Node { position_type: PositionType::Absolute, right: Val::Px(LADDER_W - TRACK_X + 7.0), top: Val::Px(y - 7.0), ..default() },
            ));
        }
    });
}

/// Rebuild the legend when the layer or the map palette changes.
pub(crate) fn update_legend(
    mut commands: Commands,
    latest: Res<crate::ui::Latest>,
    fonts: Res<crate::ui::UiFonts>,
    mut shown: Local<Option<(Layer, u32)>>,
    mut title: Query<&mut Text, (With<LegendTitle>, Without<LegendNote>)>,
    mut note: Query<&mut Text, (With<LegendNote>, Without<LegendTitle>)>,
    row: Query<Entity, With<LegendRow>>,
) {
    let Some(frame) = &latest.0 else { return };
    let key = (frame.layer, sim::palette::generation());
    if *shown == Some(key) {
        return;
    }
    *shown = Some(key);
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
    let km_per_px = 2.0 * distance * (fov * 0.5).tan() / window.height().max(1.0) * globe.radius_m / 1000.0;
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
        let s = format!("{s} at centre");
        if t.0 != s {
            t.0 = s;
        }
    }
}
