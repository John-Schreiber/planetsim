//! Click to inspect: what is at a place on the globe. A left click that
//! doesn't drag picks the place (dragging still turns the globe); Esc or a
//! click off the planet closes the panel. The text is written on the sim
//! thread from the live world (`describe_place`) and refreshed with every
//! published frame, so the life listed changes as it lives and dies.

use std::sync::Mutex;

use bevy::prelude::*;
use sim::World;
use sim::evolution::Habitat;

/// The panel's text for the place being inspected, written by the sim
/// thread. Shared directly (not in `Frame`) so it shows at once.
pub(crate) static INSPECTED: Mutex<Option<String>> = Mutex::new(None);

/// Lineages listed for a place.
const SHOWN: usize = 6;

/// Describe the place in direction `pos` (simulation coordinates).
pub(crate) fn describe_place(world: &World, pos: [f64; 3]) -> String {
    let i = world.mesh.nearest_fast(pos) as usize;
    let lat = pos[2].clamp(-1.0, 1.0).asin().to_degrees();
    let lon = pos[1].atan2(pos[0]).to_degrees();
    let ns = if lat >= 0.0 { "N" } else { "S" };
    let ew = if lon >= 0.0 { "E" } else { "W" };
    let sea = world.params.sea_level_m;
    let h = world.elevation[i] - sea;
    let c = &world.climate;
    let mut s = format!("{:.1}°{ns} {:.1}°{ew}\n", lat.abs(), lon.abs());
    let temp = c.temperature_c.get(i).copied().unwrap_or(f64::NAN);
    if h >= 0.0 {
        let rain = c.precip_m_yr.get(i).copied().unwrap_or(0.0);
        let soil = world.soil_fertility.get(i).copied().unwrap_or(0.0);
        let plants = c.vegetation.get(i).copied().unwrap_or(0.0);
        s += &format!("land {h:.0} m   {temp:.0} °C   rain {rain:.2} m/yr\n");
        s += &format!("soil {:.0} %   plant cover {:.0} %\n", soil * 100.0, plants * 100.0);
    } else {
        let fert = world.sea_fertility.get(i).copied().unwrap_or(0.0);
        s += &format!("sea {:.0} m deep   {temp:.0} °C\n", -h);
        s += &format!("nutrients {:.0} %\n", fert * 100.0);
    }

    // Life in the region around the place, most abundant first.
    let life = &world.life;
    let r = life.region_of(pos);
    let mut here: Vec<(usize, f32)> =
        life.lineages.iter().enumerate().filter(|(_, l)| l.pop[r] > 0.0).map(|(k, l)| (k, l.pop[r])).collect();
    here.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total: f32 = here.iter().map(|x| x.1).sum();
    if here.is_empty() {
        s += "\nnothing lives here";
        return s;
    }
    s += &format!("\n{} species here, {} era", here.len(), life.current_era().name);
    for (n, &(k, pop)) in here.iter().take(SHOWN).enumerate() {
        let l = &life.lineages[k];
        let wh = match l.habitat {
            Habitat::Sea => "sea",
            Habitat::Land => "land",
        };
        s += &format!("\n{:>3.0} %  {} ({wh})", 100.0 * pop / total.max(1e-9), life.describe(l));
        // Where the leading species' genus name comes from.
        if n == 0
            && let Some(t) = life.taxa.get(l.genus as usize)
            && !t.etymology.is_empty()
        {
            s += &format!("\n       {}: {}", t.name, t.etymology);
        }
    }
    if here.len() > SHOWN {
        s += &format!("\n       … and {} more", here.len() - SHOWN);
    }
    s
}

// ------------------------------------------------------------------ panel

#[derive(Component)]
pub(crate) struct InspectPanel;

#[derive(Component)]
pub(crate) struct InspectText;

/// Where the inspected place is (Bevy direction), for the marker.
#[derive(Resource, Default)]
pub(crate) struct Inspecting(pub(crate) Option<Vec3>);

/// The panel sits in the right column under LIFE, in place of EVENTS
/// while open (`ui::update_ui` hides those).
pub(crate) fn spawn_inspect_panel(
    mut commands: Commands,
    fonts: Res<crate::ui::UiFonts>,
    column: Query<Entity, With<crate::ui::RightColumn>>,
) {
    use crate::ui::{bright, fg, line, panel_bg};
    let Ok(column) = column.single() else { return };
    commands
        .spawn((InspectPanel, Node { width: Val::Px(420.0), display: Display::None, ..default() }, ChildOf(column)))
        .with_children(|root| {
            root.spawn((
                Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(7.0)),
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
                    Text::new("PLACE   (Esc closes)"),
                    TextFont { font: fonts.bold.clone().into(), font_size: FontSize::Px(12.0), ..default() },
                    TextColor(bright()),
                ));
                p.spawn((
                    InspectText,
                    Text::new(""),
                    TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(13.0), ..default() },
                    TextColor(fg()),
                ));
            });
        });
}

/// Left click without a drag inspects; Esc closes.
pub(crate) fn inspect_controls(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    hit: Res<crate::pick::CursorHit>,
    link: Res<crate::simthread::Link>,
    mut inspecting: ResMut<Inspecting>,
    mut press: Local<Option<Vec2>>,
) {
    let cursor = window.single().ok().and_then(|w| w.cursor_position());
    if buttons.just_pressed(MouseButton::Left) {
        *press = cursor;
    }
    let mut pick: Option<Option<crate::pick::Hit>> = None;
    if buttons.just_released(MouseButton::Left)
        && let (Some(a), Some(b)) = (press.take(), cursor)
        && a.distance(b) < 4.0
    {
        pick = Some(hit.0);
    }
    if keys.just_pressed(KeyCode::Escape) {
        pick = Some(None);
    }
    if let Some(h) = pick {
        inspecting.0 = h.map(|h| h.bevy_dir);
        let _ = link.tx.send(crate::simthread::Command::Inspect(h.map(|h| h.dir)));
        if h.is_none()
            && let Ok(mut t) = INSPECTED.lock()
        {
            *t = None;
        }
    }
}

pub(crate) fn update_inspect_panel(
    mut panel: Query<&mut Node, With<InspectPanel>>,
    mut text: Query<&mut Text, With<InspectText>>,
) {
    let shown = INSPECTED.lock().ok().and_then(|t| t.clone());
    if let Ok(mut node) = panel.single_mut() {
        let display = if shown.is_some() { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    if let (Some(s), Ok(mut t)) = (shown, text.single_mut())
        && t.0 != s
    {
        t.0 = s;
    }
}

/// A small ring on the inspected place (globe view only).
pub(crate) fn draw_marker(
    inspecting: Res<Inspecting>,
    map: Res<crate::mapview::MapView>,
    globe: Res<crate::globe::Globe>,
    mut gizmos: Gizmos,
) {
    let Some(dir) = inspecting.0 else { return };
    if map.t > 0.1 {
        return;
    }
    let cell = globe.topology.nearest_fast(crate::pick::to_sim(dir)) as usize;
    let ground = if globe.elevation.len() == globe.topology.len() {
        globe.shown_exaggeration / globe.radius_m * (globe.elevation[cell] - globe.sea_level).max(0.0)
    } else {
        0.0
    };
    let at = dir * (1.002 + ground);
    let rot = Quat::from_rotation_arc(Vec3::Z, dir);
    gizmos.circle(Isometry3d::new(at, rot), 0.012, Color::linear_rgb(0.9, 1.6, 1.0));
    gizmos.circle(Isometry3d::new(at, rot), 0.004, Color::linear_rgb(0.9, 1.6, 1.0));
}
