//! Click to inspect: what is at a place on the globe. A left click that
//! doesn't drag picks the place (dragging still turns the globe); Esc or a
//! click off the planet closes the panel. The text is written on the sim
//! thread from the live world (`describe_place`) and refreshed with every
//! published frame, so the life listed changes as it lives and dies. Each
//! species listed is a button: clicking it opens its field-guide card
//! (`lore.rs`).

use std::sync::Mutex;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use sim::World;
use sim::evolution::Habitat;

/// What the panel shows: the place, then one line per species (with its
/// tree node, for the field guide), then a closing line.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Place {
    pub(crate) head: String,
    pub(crate) species: Vec<(u32, String)>,
    pub(crate) tail: String,
}

/// The place being inspected, written by the sim thread. Shared directly
/// (not in `Frame`) so it shows at once.
pub(crate) static INSPECTED: Mutex<Option<Place>> = Mutex::new(None);

/// Lineages listed for a place.
const SHOWN: usize = 6;

/// Describe the place in direction `pos` (simulation coordinates).
pub(crate) fn describe_place(world: &World, pos: [f64; 3]) -> Place {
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
        // What the ground is made of, named from the same derivation that
        // colours the globe (sim::ground).
        s += &format!("{}\n", sim::ground::describe(world, i));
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
        return Place { head: s, ..Default::default() };
    }
    s += &format!("\n{} species here, {} era (click one for its field guide)", here.len(), life.current_era().name);
    let species = here
        .iter()
        .take(SHOWN)
        .map(|&(k, pop)| {
            let l = &life.lineages[k];
            let wh = match l.habitat {
                Habitat::Sea => "sea",
                Habitat::Land => "land",
            };
            (l.node, format!("{:>3.0} %  {} ({wh})", 100.0 * pop / total.max(1e-9), life.describe(l)))
        })
        .collect();
    // Where the leading species' genus name comes from.
    let lead = &life.lineages[here[0].0];
    let mut tail = match life.taxa.get(lead.genus as usize) {
        Some(t) if !t.etymology.is_empty() => format!("{}: {}", t.name, t.etymology),
        _ => String::new(),
    };
    if here.len() > SHOWN {
        tail += &format!("\n… and {} more", here.len() - SHOWN);
    }
    Place { head: s, species, tail }
}

/// The place in direction `pos` in one line, for the status line under
/// the pointer (`status.rs`): the cell's climate, ground and how much
/// lives there. Its position and height the status line adds itself.
pub(crate) fn describe_brief(world: &World, pos: [f64; 3]) -> String {
    let i = world.mesh.nearest_fast(pos) as usize;
    let c = &world.climate;
    let temp = c.temperature_c.get(i).copied().unwrap_or(f64::NAN);
    let mut s = format!("{temp:.0} °C");
    if world.elevation[i] >= world.params.sea_level_m {
        let rain = c.precip_m_yr.get(i).copied().unwrap_or(0.0);
        let plants = c.vegetation.get(i).copied().unwrap_or(0.0);
        s += &format!("  ·  rain {rain:.2} m/yr  ·  {}  ·  plants {:.0} %", sim::ground::describe(world, i), plants * 100.0);
    } else {
        let fert = world.sea_fertility.get(i).copied().unwrap_or(0.0);
        s += &format!("  ·  nutrients {:.0} %", fert * 100.0);
    }
    let life = &world.life;
    let r = life.region_of(pos);
    let n = life.lineages.iter().filter(|l| l.pop[r] > 0.0).count();
    s += &match n {
        0 => "  ·  lifeless".to_string(),
        1 => "  ·  1 species".to_string(),
        n => format!("  ·  {n} species"),
    };
    s
}

/// The place under the pointer, described by the sim thread: the cell it
/// was asked about and its line (`describe_brief`).
pub(crate) static HOVERED: Mutex<Option<(u32, String)>> = Mutex::new(None);

// ------------------------------------------------------------------ panel

#[derive(Component)]
pub(crate) struct InspectPanel;

#[derive(Component)]
pub(crate) struct InspectText;

#[derive(Component)]
pub(crate) struct InspectTail;

/// The column of species buttons.
#[derive(Component)]
pub(crate) struct SpeciesList;

/// A species line (its click observer opens the field guide).
#[derive(Component)]
pub(crate) struct SpeciesButton;

/// Where the inspected place is (Bevy direction), for the marker.
#[derive(Resource, Default)]
pub(crate) struct Inspecting(pub(crate) Option<Vec3>);

/// The panel is a window in the right column under LIFE, in place of
/// EVENTS while open (`ui::update_ui` hides those).
pub(crate) fn spawn_inspect_panel(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{bright, fg, line, panel_bg};
    commands
        .spawn((
            InspectPanel,
            crate::windows::Win::new("place", crate::windows::Dock::Right, 0).toggled_by(crate::keys::Action::Close),
            Node { width: Val::Px(420.0), display: Display::None, ..default() },
        ))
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
                crate::windows::title_bar(
                    p,
                    "PLACE   (Esc closes)",
                    TextFont { font: fonts.bold.clone().into(), font_size: FontSize::Px(12.0), ..default() },
                    bright(),
                );
                p.spawn((
                    InspectText,
                    Text::new(""),
                    TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(13.0), ..default() },
                    TextColor(fg()),
                ));
                p.spawn((SpeciesList, Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(2.0), ..default() }));
                p.spawn((
                    InspectTail,
                    Text::new(""),
                    TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(12.0), ..default() },
                    TextColor(crate::ui::dim()),
                ));
            });
        });
}

/// Left click without a drag inspects (not when the click is on a panel);
/// Esc closes (after any open field-guide card).
#[allow(clippy::too_many_arguments)]
pub(crate) fn inspect_controls(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    hit: Res<crate::pick::CursorHit>,
    link: Res<crate::simthread::Link>,
    panels: Query<&Hovered>,
    mut inspecting: ResMut<Inspecting>,
    mut press: Local<Option<Vec2>>,
) {
    let cursor = window.single().ok().and_then(|w| w.cursor_position());
    let over_ui = panels.iter().any(|h| h.get());
    if buttons.just_pressed(MouseButton::Left) {
        *press = if over_ui { None } else { cursor };
    }
    let mut pick: Option<Option<crate::pick::Hit>> = None;
    if buttons.just_released(MouseButton::Left)
        && let (Some(a), Some(b)) = (press.take(), cursor)
        && a.distance(b) < 4.0
    {
        pick = Some(hit.0);
    }
    if crate::keys::just(crate::keys::Action::Close, &keys) && !crate::guide::card_open() {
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

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn update_inspect_panel(
    mut commands: Commands,
    fonts: Res<crate::ui::UiFonts>,
    mut panel: Query<&mut Node, With<InspectPanel>>,
    mut text: Query<&mut Text, (With<InspectText>, Without<InspectTail>)>,
    mut tail: Query<&mut Text, (With<InspectTail>, Without<InspectText>)>,
    list: Query<Entity, With<SpeciesList>>,
    hovered: Query<(&Hovered, &Children), (With<SpeciesButton>, Changed<Hovered>)>,
    mut colours: Query<&mut TextColor>,
    mut shown_species: Local<Vec<(u32, String)>>,
) {
    let shown = INSPECTED.lock().ok().and_then(|t| t.clone());
    if let Ok(mut node) = panel.single_mut() {
        let display = if shown.is_some() { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    // Species lines brighten under the pointer (clicks: the observer below).
    for (hover, children) in &hovered {
        let colour = if hover.get() { crate::ui::bright() } else { crate::ui::fg() };
        for c in children.iter() {
            if let Ok(mut tc) = colours.get_mut(c) {
                tc.0 = colour;
            }
        }
    }
    let Some(place) = shown else { return };
    if let Ok(mut t) = text.single_mut()
        && t.0 != place.head
    {
        t.0 = place.head.clone();
    }
    if let Ok(mut t) = tail.single_mut()
        && t.0 != place.tail
    {
        t.0 = place.tail.clone();
    }
    if *shown_species != place.species
        && let Ok(list) = list.single()
    {
        *shown_species = place.species.clone();
        commands.entity(list).despawn_related::<Children>();
        commands.entity(list).with_children(|l| {
            for (node, line) in &place.species {
                let node = *node;
                l.spawn((SpeciesButton, Hovered::default(), Node::default()))
                    .with_children(|b| {
                        b.spawn((
                            Text::new(line.clone()),
                            TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(13.0), ..default() },
                            TextColor(crate::ui::fg()),
                        ));
                    })
                    .observe(move |_: On<bevy::picking::events::PointerClick>, link: Res<crate::simthread::Link>| {
                        let _ = link.tx.send(crate::simthread::Command::FieldGuide(node));
                    });
            }
        });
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
