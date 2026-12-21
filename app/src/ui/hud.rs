//! Map furniture: the active layer's legend, bottom centre (continuous
//! scales as gradient bars with ticks, categories as swatches), and the
//! altimeter, bottom right: a log ladder of camera altitude from the
//! farthest zoom to the lowest, and a
//! scale bar under it. Its readout gives the height above sea level (ASL)
//! and above the ground or water below the camera (AGL); the ladder is AGL.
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

use crate::input::mapview::MapView;

/// Height of the altimeter's ladder and its width, pixels.
const LADDER_PX: f32 = 150.0;
const LADDER_W: f32 = 140.0;
/// Where the ladder's line runs, from the left, pixels: tick labels to the
/// left of it.
const TRACK_X: f32 = 66.0;
/// The longest the scale bar is drawn, pixels: `round_length` rounds down.
const BAR_PX: f32 = 140.0;
/// Room for the scale bar's longest label ("10000 km at centre"), pixels.
const SCALE_LABEL_PX: f32 = 136.0;
/// Room for the contour readout's longest text ("0.8 m, heavy 4 m"), pixels:
/// fixed, so the panel keeps its size while the spacing changes.
const CONTOUR_TEXT_PX: f32 = 140.0;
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
/// The relief exaggeration's readout, under the altitude.
#[derive(Component)]
pub(crate) struct ReliefLabel;
/// The contour overlay's line spacing, under the relief readout: a row that
/// shows only while the overlay is on, and its text.
#[derive(Component)]
pub(crate) struct ContourRow;
#[derive(Component)]
pub(crate) struct ContourLabel;
type ContourRowFilter = (With<ContourRow>, Without<AltNow>, Without<AltTarget>);
type ContourLabelFilter = (With<ContourLabel>, Without<AltLabel>, Without<ReliefLabel>);
/// The ladder's ticks, rebuilt when the planet's size changes.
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
    use crate::input::camera::{MAX_ALTITUDE, MIN_ALTITUDE};
    let lo = MIN_ALTITUDE as f32;
    let hi = MAX_ALTITUDE as f32;
    let t = (hi / altitude.clamp(lo, hi)).ln() / (hi / lo).ln();
    t * LADDER_PX
}

pub(crate) fn spawn_hud(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{bright, dim, fg};
    let mut legend = commands.spawn(({
        let (dock, order) = crate::ui::windows::telemetry(2, (crate::ui::windows::Dock::Bottom, 1));
        crate::ui::windows::Win::new("legend", dock, order).listed("legend")
    }, Node::default()));
    crate::ui::windows::handle(&mut legend);
    legend
        .with_children(|root| {
            let (mut node, bg, border) = crate::ui::widgets::panel_bundle(None);
            node.max_width = Val::Px(640.0);
            node.padding = UiRect::axes(Val::Px(10.0), Val::Px(6.0));
            root.spawn((node, bg, border))
            .with_children(|p| {
                // Its title row is a title bar, so the legend can roll up
                // when there's no room for it (the telemetry strip on a
                // small screen).
                let mut title = p.spawn(Node::default());
                title.with_children(|t| {
                    t.spawn((
                        LegendTitle,
                        Text::new(""),
                        fonts.bold(12.0),
                        TextColor(bright()),
                    ));
                });
                crate::ui::windows::handle(&mut title);
                p.spawn((LegendRow, Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(3.0), ..default() }));
                p.spawn((LegendNote, Text::new(""), fonts.regular(11.0), TextColor(dim())));
            });
        });

    // The altimeter: readout, ladder, scale bar.
    let mut alt = commands.spawn(({
        let (dock, order) = crate::ui::windows::telemetry(3, (crate::ui::windows::Dock::BottomRight, 0));
        crate::ui::windows::Win::new("altimeter", dock, order).listed("altimeter")
    }, Node::default()));
    crate::ui::windows::handle(&mut alt);
    alt.with_children(|root| {
        let (mut node, bg, border) = crate::ui::widgets::panel_bundle(None);
        node.padding = UiRect::axes(Val::Px(10.0), Val::Px(6.0));
        node.row_gap = Val::Px(6.0);
        root.spawn((node, bg, border))
        .with_children(|p| {
            // The readout is a title bar: rolled up, the altimeter keeps it.
            let mut title = p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), align_items: AlignItems::Baseline, ..default() });
            title.with_children(|row| {
                row.spawn((Text::new("ALTITUDE"), fonts.bold(11.0), TextColor(dim())));
                row.spawn((AltLabel, Text::new(""), fonts.regular(12.0), TextColor(bright())));
            });
            crate::ui::windows::handle(&mut title);
            p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), align_items: AlignItems::Baseline, ..default() }).with_children(|row| {
                row.spawn((Text::new("RELIEF"), fonts.bold(11.0), TextColor(dim())));
                row.spawn((ReliefLabel, Text::new(""), fonts.regular(12.0), TextColor(bright())));
            });
            p.spawn((ContourRow, Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), align_items: AlignItems::Baseline, display: Display::None, ..default() })).with_children(|row| {
                row.spawn((Text::new("CONTOURS"), fonts.bold(11.0), TextColor(dim())));
                row.spawn(Node { width: Val::Px(CONTOUR_TEXT_PX), flex_shrink: 0.0, ..default() }).with_children(|slot| {
                    slot.spawn((ContourLabel, Text::new(""), TextLayout::no_wrap(), fonts.regular(12.0), TextColor(bright())));
                });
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
                    // Fixed widths, so the panel keeps its size while the bar
                    // and its label change with the zoom (owner, 2026-12-18).
                    row.spawn(Node { width: Val::Px(BAR_PX), flex_shrink: 0.0, ..default() }).with_children(|slot| {
                        slot.spawn((ScaleBar, Node { width: Val::Px(BAR_PX), height: Val::Px(3.0), ..default() }, BackgroundColor(bright())));
                    });
                    row.spawn(Node { width: Val::Px(SCALE_LABEL_PX), flex_shrink: 0.0, ..default() }).with_children(|slot| {
                        slot.spawn((ScaleLabel, Text::new(""), TextLayout::no_wrap(), fonts.regular(12.0), TextColor(fg())));
                    });
                });
        });
    });
}

/// Distance in km or m, to a sensible precision down to eye/crouch height.
fn km_text(km: f32) -> String {
    if km >= 100.0 {
        format!("{km:.0} km")
    } else if km >= 1.0 {
        format!("{km:.1} km")
    } else if km >= 0.01 {
        format!("{:.0} m", km * 1000.0)
    } else {
        format!("{:.1} m", km * 1000.0)
    }
}

/// The camera's height above sea level and above the ground, km, from its
/// radius and the drawn ground's under it (globe radii). The ground counts at
/// its real height, not the exaggerated one it is drawn at, so ASL less AGL is
/// the elevation the inspector and the bottom bar give.
fn heights_km(eye_r: f64, surface_r: f64, exaggeration: f32, radius_km: f32) -> (f32, f32) {
    let agl = (eye_r - surface_r).max(0.0);
    let ground = (surface_r - 1.0) / f64::from(exaggeration.max(1e-3));
    (((ground + agl) * f64::from(radius_km)) as f32, (agl * f64::from(radius_km)) as f32)
}

/// Move the altimeter's markers; rebuild its ticks when the
/// planet's size changes (ticks are round kilometres).
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_altimeter(
    mut commands: Commands,
    orbit: Res<crate::input::camera::Orbit>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    globe: Res<crate::render::globe::Globe>,
    fonts: Res<crate::ui::UiFonts>,
    mut built_for: Local<f32>,
    marks: Query<Entity, With<AltMarks>>,
    mut now: Query<&mut Node, (With<AltNow>, Without<AltTarget>)>,
    mut target: Query<&mut Node, (With<AltTarget>, Without<AltNow>)>,
    mut label: Query<&mut Text, With<AltLabel>>,
    mut relief: Query<&mut Text, (With<ReliefLabel>, Without<AltLabel>)>,
    exaggeration: Res<crate::Exaggeration>,
    topo: Res<crate::render::topo::Topo>,
    mut contour_row: Query<&mut Node, ContourRowFilter>,
    mut contour: Query<&mut Text, ContourLabelFilter>,
) {
    use crate::input::camera::MAX_ALTITUDE;
    // The contour spacing in use, from the same numbers the shader draws by.
    if let Ok(mut n) = contour_row.single_mut() {
        let d = if topo.on { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
    if let Ok(mut t) = contour.single_mut() {
        let s = if topo.on { topo.spacing.text() } else { String::new() };
        if t.0 != s {
            t.0 = s;
        }
    }
    let radius_km = globe.radius_m / 1000.0;
    if let Ok(mut n) = now.single_mut() {
        let top = Val::Px(ladder_y(orbit.altitude as f32) - 1.0);
        if n.top != top {
            n.top = top;
        }
    }
    if let Ok(mut n) = target.single_mut() {
        let top = Val::Px(ladder_y(orbit.target_altitude as f32));
        if n.top != top {
            n.top = top;
        }
    }
    if let Ok(mut t) = label.single_mut() {
        let (asl, agl) = heights_km(floating_origin.cam_pos.length(), floating_origin.surface_r, globe.shown_exaggeration, radius_km);
        let s = format!("{} ASL  {} AGL", km_text(asl), km_text(agl));
        if t.0 != s {
            t.0 = s;
        }
    }
    if let Ok(mut t) = relief.single_mut() {
        let x = exaggeration.scale;
        let s = if x < 10.0 { format!("{x:.1}× height") } else { format!("{x:.0}× height") };
        if t.0 != s {
            t.0 = s;
        }
    }
    if *built_for == radius_km || radius_km <= 0.0 {
        return;
    }
    let Ok(marks) = marks.single() else { return };
    *built_for = radius_km;
    let font = fonts.regular(10.0);
    commands.entity(marks).despawn_related::<Children>();
    commands.entity(marks).with_children(|m| {
        // Ticks at whole powers of ten km, labelled to the left.
        let lo = (crate::input::camera::CROUCH_HEIGHT_M as f32 / 1000.0).log10().ceil() as i32;
        let hi = (MAX_ALTITUDE as f32 * radius_km).log10().floor() as i32;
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
    commands.entity(row).despawn_related::<Children>();
    commands.entity(row).with_children(|r| {
        // Continuous scales: a label, a gradient bar of slices, ticks below.
        for sc in legend.scales {
            r.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(6.0), align_items: AlignItems::FlexStart, ..default() })
                .with_children(|line| {
                    line.spawn((Text::new(sc.label), fonts.regular(11.0), TextColor(crate::ui::fg()), Node { width: Val::Px(84.0), ..default() }));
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
                                ticks.spawn((Text::new(label), fonts.regular(10.0), TextColor(crate::ui::dim()), node));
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
                                e.spawn((Text::new(label), fonts.regular(11.0), TextColor(crate::ui::fg())));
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
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    globe: Res<crate::render::globe::Globe>,
    map: Res<MapView>,
    mut bar: Query<&mut Node, With<ScaleBar>>,
    mut label: Query<&mut Text, With<ScaleLabel>>,
) {
    let (Ok(window), Ok((cam, tf, projection))) = (window.single(), camera.single()) else { return };
    let fov = match projection {
        Projection::Perspective(p) => p.fov,
        _ => std::f32::consts::FRAC_PI_4,
    };
    let eye = if map.t > 0.5 { tf.translation() } else { floating_origin.cam_pos.as_vec3() };
    // Distance to the ground under the middle of the screen.
    let distance = if map.t > 0.5 {
        eye.z.max(1e-6)
    } else {
        match crate::input::pick::screen_center(window, cam, tf, &floating_origin, &globe, &map) {
            Some(h) => (floating_origin.cam_pos - h.bevy_dir.as_dvec3() * floating_origin.surface_r).length().max(1e-8) as f32,
            None => (floating_origin.cam_pos.length() - floating_origin.surface_r).max(1e-8) as f32,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Eye height on a 2 km mountain drawn three times too tall.
    #[test]
    fn heights_use_the_real_ground_not_the_exaggerated_one() {
        let radius_km = 6371.0;
        let surface_r = 1.0 + 3.0 * 2.0 / 6371.0;
        let (asl, agl) = heights_km(surface_r + 0.0017 / 6371.0, surface_r, 3.0, radius_km);
        assert!((agl - 0.0017).abs() < 1e-6, "{agl}");
        assert!((asl - 2.0017).abs() < 1e-5, "{asl}");
        // Over the sea the two agree.
        let (asl, agl) = heights_km(1.05, 1.0, 3.0, radius_km);
        assert_eq!(asl, agl);
    }

    /// The bar never outgrows its slot, or the panel would change size.
    #[test]
    fn the_scale_bar_fits_its_slot_at_every_zoom() {
        for i in 0..400 {
            let km_per_px = 10f32.powf(-8.0 + i as f32 * 0.03);
            let px = round_length(BAR_PX * km_per_px) / km_per_px;
            assert!(px <= BAR_PX * 1.001 && px > BAR_PX * 0.3, "{km_per_px} km/px: {px} px");
        }
    }
}
