//! Click to inspect: what is at a place on the globe. A left click that
//! doesn't drag picks the place (dragging still turns the globe); Esc or a
//! click off the planet closes the panel. The text is written on the sim
//! thread from the live world (`describe_place`) and refreshed with every
//! published frame, so the life listed changes as it lives and dies. Each
//! species listed is a button: clicking it opens its field-guide card
//! (`lore.rs`).

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use sim::World;
use sim::evolution::Habitat;

use crate::sim_bridge::mailbox::SimMailbox;

/// What the panel shows: the place, then one line per species (with its
/// tree node, for the field guide), then a closing line.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Place {
    pub(crate) head: String,
    pub(crate) species: Vec<(u32, String)>,
    pub(crate) tail: String,
    pub(crate) spec: Option<rules::ui::UiPanelSpec>,
}

#[derive(serde::Serialize)]
struct InspectSpeciesCtx {
    name: String,
    kind: &'static str,
    share_pct: f64,
    lineage_id: u32,
    /// Species this order holds here, and a few drawn from it.
    species_here: u32,
    drawn: String,
}

#[derive(serde::Serialize)]
struct InspectCtx {
    lat_lon: String,
    elevation_m: f64,
    is_land: bool,
    temp_c: f64,
    precip_m_yr: f64,
    ground: String,
    fertility: f64,
    vegetation_pct: f64,
    era: String,
    total_species: usize,
    total_orders: usize,
    lead_genus: String,
    lead_etymology: String,
    species: Vec<InspectSpeciesCtx>,
}

/// Orders listed for a place.
const SHOWN: usize = 6;

/// Describe the place in direction `pos` (simulation coordinates), using
/// `rules.ui.inspect(ctx)` when available and keeping Rust text as fallback.
pub(crate) fn describe_place_with_rules(
    world: &World,
    pos: [f64; 3],
    rules: Option<&rules::Rules>,
) -> Place {
    let info = world.inspect_pos(pos);
    let (lat, lon) = crate::util::math::dir_to_lat_lon_deg(pos);
    let lat_lon = crate::util::math::lat_lon_string(lat, lon);
    let mut s = format!("{lat_lon}\n");
    if info.is_land {
        s += &format!(
            "land {:.0} m   {:.0} °C   rain {:.2} m/yr\n",
            info.elevation_m, info.temperature_c, info.precip_m_yr
        );
        s += &format!("soil {:.0} %   plant cover {:.0} %\n", info.soil_fertility * 100.0, info.vegetation * 100.0);
        s += &format!("{}\n", info.ground_description);
    } else {
        s += &format!("sea {:.0} m deep   {:.0} °C\n", -info.elevation_m, info.temperature_c);
        s += &format!("nutrients {:.0} %\n", info.sea_fertility * 100.0);
    }

    let species_ctx: Vec<InspectSpeciesCtx> = info
        .species
        .iter()
        .take(SHOWN)
        .map(|sp| InspectSpeciesCtx {
            name: sp.description.clone(),
            kind: match sp.habitat {
                Habitat::Sea => "sea",
                Habitat::Land => "land",
            },
            share_pct: 100.0 * sp.share as f64,
            lineage_id: sp.node,
            species_here: sp.species_here,
            drawn: sp.drawn.join(", "),
        })
        .collect();
    let (lead_genus, lead_etymology) = info
        .species
        .first()
        .map_or((String::new(), String::new()), |lead| {
            (lead.genus_name.clone(), lead.genus_etymology.clone())
        });
    let spec = rules.and_then(|r| {
        let ctx = InspectCtx {
            lat_lon: lat_lon.clone(),
            elevation_m: info.elevation_m,
            is_land: info.is_land,
            temp_c: info.temperature_c,
            precip_m_yr: info.precip_m_yr,
            ground: if info.is_land { info.ground_description.clone() } else { String::new() },
            fertility: if info.is_land { info.soil_fertility } else { info.sea_fertility },
            vegetation_pct: info.vegetation * 100.0,
            era: info.era.to_string(),
            total_species: info.species.iter().map(|sp| sp.species_here as usize).sum(),
            total_orders: info.species.len(),
            lead_genus,
            lead_etymology,
            species: species_ctx,
        };
        r.ui_panel("inspect", &ctx)
    });

    if info.species.is_empty() {
        s += "\nnothing lives here";
        return Place { head: s, spec, ..Default::default() };
    }
    s += &format!(
        "\n{} species in {} orders here, {} era (click an order for its field guide)",
        info.species.iter().map(|sp| sp.species_here).sum::<u32>(),
        info.species.len(),
        info.era
    );
    let species = info
        .species
        .iter()
        .take(SHOWN)
        .map(|sp| {
            let wh = match sp.habitat {
                Habitat::Sea => "sea",
                Habitat::Land => "land",
            };
            {
                let mut line = format!("{:>3.0} %  {} ({wh}) · {} species", 100.0 * sp.share, sp.description, sp.species_here);
                if !sp.drawn.is_empty() {
                    line += &format!(", e.g. {}", sp.drawn.join(", "));
                }
                (sp.node, line)
            }
        })
        .collect();
    // Where the leading species' genus name comes from.
    let lead = &info.species[0];
    let mut tail = if !lead.genus_etymology.is_empty() {
        format!("{}: {}", lead.genus_name, lead.genus_etymology)
    } else {
        String::new()
    };
    if info.species.len() > SHOWN {
        tail += &format!("\n… and {} more", info.species.len() - SHOWN);
    }
    Place { head: s, species, tail, spec }
}

/// Describe the place in direction `pos` (simulation coordinates).
#[allow(dead_code)]
pub(crate) fn describe_place(world: &World, pos: [f64; 3]) -> Place {
    describe_place_with_rules(world, pos, None)
}

/// The place in direction `pos` in one line, for the status line under
/// the pointer (`status.rs`): the cell's climate, ground and how much
/// lives there. Its position and height the status line adds itself.
pub(crate) fn describe_brief(world: &World, pos: [f64; 3]) -> String {
    let info = world.inspect_pos(pos);
    let mut s = format!("{:.0} °C", info.temperature_c);
    if info.is_land {
        s += &format!(
            "  ·  rain {:.2} m/yr  ·  {}  ·  plants {:.0} %",
            info.precip_m_yr,
            info.ground_description,
            info.vegetation * 100.0
        );
    } else {
        s += &format!("  ·  nutrients {:.0} %", info.sea_fertility * 100.0);
    }
    s += &match info.species.len() {
        0 => "  ·  lifeless".to_string(),
        _ => format!("  ·  {} species", info.species.iter().map(|sp| sp.species_here).sum::<u32>()),
    };
    s
}

// ------------------------------------------------------------------ panel

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InspectPart {
    Panel,
    LuauBody,
    FallbackBody,
}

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
    use crate::ui::{bright, fg};
    commands
        .spawn((
            InspectPart::Panel,
            crate::ui::windows::Win::new("place", crate::ui::windows::Dock::Right, 0).toggled_by(crate::input::keys::Action::Close),
            Node { width: Val::Px(420.0), display: Display::None, ..default() },
        ))
        .with_children(|root| {
            root.spawn(crate::ui::widgets::panel_bundle(Some(Val::Percent(100.0))))
                .with_children(|p| {
                    crate::ui::windows::title_bar(
                        p,
                        "PLACE   (Esc closes)",
                        fonts.bold(12.0),
                        bright(),
                    );
                    p.spawn((
                        InspectPart::LuauBody,
                        Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(4.0), display: Display::None, ..default() },
                    ));
                    p.spawn((
                        InspectPart::FallbackBody,
                        Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(4.0), ..default() },
                    ))
                    .with_children(|fb| {
                        fb.spawn((
                            InspectText,
                            Text::new(""),
                            fonts.regular(13.0),
                            TextColor(fg()),
                        ));
                        fb.spawn((SpeciesList, Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(2.0), ..default() }));
                        fb.spawn((
                            InspectTail,
                            Text::new(""),
                            fonts.regular(12.0),
                            TextColor(crate::ui::dim()),
                        ));
                    });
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
    hit: Res<crate::input::pick::CursorHit>,
    link: Res<crate::sim_bridge::simthread::Link>,
    mailbox: Res<SimMailbox>,
    panels: Query<&Hovered>,
    mut inspecting: ResMut<Inspecting>,
    mut press: Local<Option<Vec2>>,
) {
    let cursor = window.single().ok().and_then(|w| w.cursor_position());
    let over_ui = panels.iter().any(|h| h.get());
    if buttons.just_pressed(MouseButton::Left) {
        *press = if over_ui { None } else { cursor };
    }
    let mut pick: Option<Option<crate::input::pick::Hit>> = None;
    if buttons.just_released(MouseButton::Left)
        && let (Some(a), Some(b)) = (press.take(), cursor)
        && a.distance(b) < 4.0
    {
        pick = Some(hit.0);
    }
    if crate::input::keys::just(crate::input::keys::Action::Close, &keys) && !mailbox.guide_open() {
        pick = Some(None);
    }
    if let Some(h) = pick {
        inspecting.0 = h.map(|h| h.bevy_dir);
        let _ = link.tx.send(crate::sim_bridge::simthread::Command::Inspect(h.map(|h| h.dir)));
        if h.is_none() {
            mailbox.clear_inspected();
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn update_inspect_panel(
    mut commands: Commands,
    fonts: Res<crate::ui::UiFonts>,
    mailbox: Res<SimMailbox>,
    mut parts: Query<(Entity, &InspectPart, &mut Node)>,
    mut text: Query<&mut Text, (With<InspectText>, Without<InspectTail>)>,
    mut tail: Query<&mut Text, (With<InspectTail>, Without<InspectText>)>,
    list: Query<Entity, With<SpeciesList>>,
    hovered: Query<(&Hovered, &Children), (With<SpeciesButton>, Changed<Hovered>)>,
    mut colours: Query<&mut TextColor>,
    mut shown_species: Local<Vec<(u32, String)>>,
    mut shown_spec: Local<Option<rules::ui::UiPanelSpec>>,
) {
    let shown = mailbox.inspected();
    let use_luau = shown.as_ref().is_some_and(|p| p.spec.is_some());
    let mut luau_entity = None;
    for (e, part, mut node) in &mut parts {
        let want = match part {
            InspectPart::Panel => {
                if shown.is_some() { Display::Flex } else { Display::None }
            }
            InspectPart::LuauBody => {
                luau_entity = Some(e);
                if use_luau { Display::Flex } else { Display::None }
            }
            InspectPart::FallbackBody => {
                if !use_luau { Display::Flex } else { Display::None }
            }
        };
        if node.display != want {
            node.display = want;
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
    let Some(place) = shown else {
        *shown_spec = None;
        return;
    };
    if let Some(spec) = &place.spec {
        if shown_spec.as_ref() != Some(spec)
            && let Some(entity) = luau_entity
        {
            *shown_spec = Some(spec.clone());
            crate::ui::luau_ui::render_ui_spec(&mut commands, entity, spec, &fonts);
        }
        return;
    }
    *shown_spec = None;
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
                            fonts.regular(13.0),
                            TextColor(crate::ui::fg()),
                        ));
                    })
                    .observe(move |_: On<bevy::picking::events::PointerClick>, link: Res<crate::sim_bridge::simthread::Link>| {
                        let _ = link.tx.send(crate::sim_bridge::simthread::Command::FieldGuide(node));
                    });
            }
        });
    }
}

/// A small ring on the inspected place (globe view only).
pub(crate) fn draw_marker(
    inspecting: Res<Inspecting>,
    map: Res<crate::input::mapview::MapView>,
    globe: Res<crate::render::globe::Globe>,
    origin: Res<crate::input::camera::FloatingOrigin>,
    mut gizmos: Gizmos,
) {
    let Some(dir) = inspecting.0 else { return };
    if map.t > 0.1 {
        return;
    }
    let cell = globe.topology.nearest_fast(crate::input::pick::to_sim(dir)) as usize;
    let at = origin.to_drawn(dir * (globe.surface_radius(cell) + 0.002));
    let rot = Quat::from_rotation_arc(Vec3::Z, dir);
    gizmos.circle(Isometry3d::new(at, rot), 0.012, Color::linear_rgb(0.9, 1.6, 1.0));
    gizmos.circle(Isometry3d::new(at, rot), 0.004, Color::linear_rgb(0.9, 1.6, 1.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_place_populates_luau_spec_and_falls_back_cleanly() {
        let sim_world = sim::World::new(4, 1, sim::Params::default());
        let pos = [1.0, 0.0, 0.0];
        let fallback = describe_place(&sim_world, pos);
        assert_eq!(fallback.spec, None);
        assert!(!fallback.head.is_empty());

        let r = rules::Rules::load(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rules"));
        assert_eq!(r.error, None);
        let with_rules = describe_place_with_rules(&sim_world, pos, Some(&r));
        assert!(with_rules.spec.is_some());
        assert_eq!(r.runtime_error(), None);
    }
}

