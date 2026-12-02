//! Heads-up display: panels in a muted amber phosphor palette, Monaspace
//! Neon, labels dim and values bright.
//!
//!   top centre   time, speed, layer, seed
//!   left         Planet (climate, sea, air, carbon), Forecast fans, Knobs (K)
//!   right        Life (lineages, biomass, gases, most abundant) and Events
//!   bottom       key help (H hides it)
//!   bottom right tree of life (Tab shows it)

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use sim::evolution::EventKind;

use crate::simthread::Frame;

// Phosphor Amber (C:\Users\bzbb4\phosphor_themes\palettes.json).
fn hex(rgb: u32) -> Color {
    Color::srgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}
pub(crate) fn panel_bg() -> Color {
    hex(0x20190f).with_alpha(0.86)
}
pub(crate) fn line() -> Color {
    hex(0x33281a)
}
pub(crate) fn fg() -> Color {
    hex(0xc79a5b)
}
pub(crate) fn dim() -> Color {
    hex(0x80653f)
}
pub(crate) fn bright() -> Color {
    hex(0xe0b97c)
}
fn ok() -> Color {
    hex(0x9c9f5e)
}
fn err() -> Color {
    hex(0xc9694a)
}
fn info() -> Color {
    hex(0xa08560)
}

pub const TREE_W: u32 = 760;
pub const TREE_H: u32 = 300;

#[derive(Resource)]
pub struct UiFonts {
    pub(crate) regular: Handle<Font>,
    pub(crate) bold: Handle<Font>,
}

#[derive(Resource)]
pub struct UiState {
    pub help: bool,
    pub tree: bool,
    pub knobs: bool,
    tree_image: Handle<Image>,
    fan_image: Handle<Image>,
}

/// The latest frame's small fields (big arrays already taken by the globe).
#[derive(Resource, Default)]
pub struct Latest(pub Option<Frame>);

/// Life numbers for the HUD, gathered on the simulation thread.
#[derive(Clone, Default)]
pub struct LifeData {
    pub start: &'static str,
    pub alive: usize,
    pub ever: usize,
    pub biomass: f64,
    pub land: f64,
    pub discovered: u32,
    pub o2_bar: f64,
    pub ch4_ppm: f64,
    pub top: Option<String>,
    pub events: Vec<(f64, EventKind, String)>,
    /// Shown rows and living lineages in the tree image.
    pub tree_rows: usize,
    /// Whether the tree panel shows clade bands (the image and its layout
    /// come through `lore::TREE`).
    pub tree_clades: bool,
    /// The present era's name ("Solibiotic").
    pub era: String,
    /// Every milestone, reached or not (`lore::milestones`).
    pub milestones: Vec<crate::lore::MilestoneShown>,
    /// From the latest forecast: (milestone index, share of futures that
    /// reach it, median wait in Myr), likeliest first.
    pub milestone_odds: Vec<(u16, f64, f64)>,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Body {
    TimeBar,
    /// Label beside forecast row k.
    FanRow(u8),
    FanStatus,
    Planet,
    Knobs,
    Life,
    Events,
    Help,
    TreeAxis,
}

#[derive(Component)]
pub struct HelpPanel;

#[derive(Component)]
pub struct KnobsPanel;

#[derive(Component)]
pub struct TreePanel;

/// Hidden while the tree is open (they share the right side).
#[derive(Component)]
pub struct EventsPanel;

/// The right-hand column of panels (life, events; the inspect panel joins
/// it, see `inspect.rs`).
#[derive(Component)]
pub struct RightColumn;

pub fn spawn_ui(mut commands: Commands, mut font_assets: ResMut<Assets<Font>>, mut images: ResMut<Assets<Image>>) {
    // Built into the binary, so the exe runs from anywhere.
    let mut font = |bytes: &[u8]| font_assets.add(Font::from_bytes(bytes.to_vec()));
    let fonts = UiFonts {
        regular: font(include_bytes!("../assets/fonts/MonaspaceNeon-Regular.otf")),
        bold: font(include_bytes!("../assets/fonts/MonaspaceNeon-SemiBold.otf")),
    };
    let mut canvas = |w: u32, h: u32| {
        images.add(Image::new(
            Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            TextureDimension::D2,
            vec![0; (w * h * 4) as usize],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        ))
    };
    let tree_image = canvas(TREE_W, TREE_H);
    let fan_image = canvas(crate::fan::FAN_W, crate::fan::FAN_H);

    let panel = |width: f32| {
        (
            Node {
                width: Val::Px(width),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(Val::Px(10.0), Val::Px(7.0)),
                row_gap: Val::Px(4.0),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::px(4.0, 4.0, 4.0, 4.0),
                ..default()
            },
            BackgroundColor(panel_bg()),
            BorderColor::all(line()),
        )
    };
    let heading = |text: &str| {
        (
            Text::new(text.to_string()),
            TextFont { font: fonts.bold.clone().into(), font_size: FontSize::Px(12.0), ..default() },
            TextColor(bright()),
        )
    };
    let body = |b: Body| (b, Text::new(""), TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(13.0), ..default() }, TextColor(fg()));

    // Time bar, top centre.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Px(8.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_children(|root| {
            root.spawn(panel(700.0)).with_children(|p| {
                p.spawn(body(Body::TimeBar));
            });
        });

    // Left column.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Px(64.0),
            left: Val::Px(10.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|col| {
            col.spawn(panel(350.0)).with_children(|p| {
                p.spawn(heading("PLANET"));
                p.spawn(body(Body::Planet));
            });
            col.spawn(panel(350.0 + 120.0)).with_children(|p| {
                p.spawn(heading("FORECAST"));
                p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), ..default() }).with_children(|row| {
                    row.spawn(Node { flex_direction: FlexDirection::Column, width: Val::Px(150.0), ..default() }).with_children(|labels| {
                        for k in 0..crate::fan::ROWS.len() {
                            labels
                                .spawn(Node { height: Val::Px(crate::fan::ROW_H as f32), ..default() })
                                .with_children(|cell| {
                                    cell.spawn(body(Body::FanRow(k as u8)));
                                });
                        }
                    });
                    row.spawn((
                        ImageNode::new(fan_image.clone()),
                        Node {
                            width: Val::Px(crate::fan::FAN_W as f32),
                            height: Val::Px(crate::fan::FAN_H as f32),
                            ..default()
                        },
                    ));
                });
                p.spawn(body(Body::FanStatus));
            });
            col.spawn((KnobsPanel, panel(350.0))).with_children(|p| {
                p.spawn(heading("KNOBS"));
                p.spawn(body(Body::Knobs));
            });
        });

    // Right column.
    commands
        .spawn((
            RightColumn,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(64.0),
                right: Val::Px(10.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                ..default()
            },
        ))
        .with_children(|col| {
            col.spawn(panel(420.0)).with_children(|p| {
                p.spawn(heading("LIFE"));
                p.spawn(body(Body::Life));
            });
            col.spawn((EventsPanel, panel(420.0))).with_children(|p| {
                p.spawn(heading("EVENTS"));
                p.spawn(body(Body::Events));
            });
        });

    // Tree of life, bottom right (Tab).
    commands
        .spawn((
            TreePanel,
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(44.0),
                right: Val::Px(10.0),
                display: Display::None,
                ..default()
            },
        ))
        .with_children(|root| {
            root.spawn(panel(TREE_W as f32 + 22.0)).with_children(|p| {
                p.spawn(heading("TREE OF LIFE"));
                p.spawn((
                    crate::lore::TreeImage,
                    bevy::picking::hover::Hovered::default(),
                    ImageNode::new(tree_image.clone()),
                    Node { width: Val::Px(TREE_W as f32), height: Val::Px(TREE_H as f32), ..default() },
                ));
                p.spawn(body(Body::TreeAxis));
            });
        });

    // Key help, bottom (H).
    commands
        .spawn((
            HelpPanel,
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(8.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_children(|root| {
            root.spawn(panel(1180.0)).with_children(|p| {
                p.spawn(body(Body::Help));
            });
        });

    commands.insert_resource(UiState { help: true, tree: false, knobs: false, tree_image, fan_image });
    commands.insert_resource(fonts);
}

type Spans = Vec<(String, Color)>;

/// Smoothed frames per second, and when the panels were last rebuilt.
pub struct Fps(f32, std::time::Instant);

impl Default for Fps {
    fn default() -> Self {
        Fps(0.0, std::time::Instant::now())
    }
}

fn kv(s: &mut Spans, label: &str, value: String) {
    s.push((format!("{label:<10}"), dim()));
    s.push((format!("{value}\n"), bright()));
}

/// Three significant digits at most, for tight columns.
fn short(x: f64) -> String {
    let a = x.abs();
    if a >= 100.0 {
        format!("{x:.0}")
    } else if a >= 10.0 {
        format!("{x:.1}")
    } else {
        format!("{x:.2}")
    }
}

fn sig(x: f64) -> String {
    let a = x.abs();
    if a >= 100.0 {
        format!("{x:.0}")
    } else if a >= 1.0 {
        format!("{x:.2}")
    } else {
        format!("{x:.3}")
    }
}

/// Rewrite every panel from the latest frame.
#[allow(clippy::too_many_arguments)]
pub fn update_ui(
    mut commands: Commands,
    latest: Res<Latest>,
    state: Res<UiState>,
    fonts: Res<UiFonts>,
    orbit: Res<crate::Orbit>,
    exaggeration: Res<crate::Exaggeration>,
    globe: Res<crate::Globe>,
    day: Res<crate::DayNight>,
    bodies: Query<(Entity, &Body)>,
    time: Res<Time>,
    mut fps: Local<Fps>,
    mut telemetry: ResMut<crate::telemetry::Telemetry>,
    mut help: Query<&mut Node, (With<HelpPanel>, Without<TreePanel>, Without<EventsPanel>, Without<KnobsPanel>)>,
    mut tree: Query<&mut Node, (With<TreePanel>, Without<HelpPanel>, Without<EventsPanel>, Without<KnobsPanel>)>,
    mut events: Query<&mut Node, (With<EventsPanel>, Without<HelpPanel>, Without<TreePanel>, Without<KnobsPanel>)>,
    mut knobs: Query<&mut Node, (With<KnobsPanel>, Without<HelpPanel>, Without<TreePanel>, Without<EventsPanel>)>,
) {
    if let Ok(mut n) = knobs.single_mut() {
        n.display = if state.knobs { Display::Flex } else { Display::None };
    }
    if let Ok(mut n) = events.single_mut() {
        // The tree, or a place being inspected, takes the events' room.
        let inspecting = crate::inspect::INSPECTED.lock().is_ok_and(|t| t.is_some());
        n.display = if state.tree || inspecting { Display::None } else { Display::Flex };
    }
    if let Ok(mut n) = help.single_mut() {
        n.display = if state.help { Display::Flex } else { Display::None };
    }
    if let Ok(mut n) = tree.single_mut() {
        n.display = if state.tree { Display::Flex } else { Display::None };
    }
    let dt = time.delta_secs().max(1e-4);
    fps.0 = if fps.0 > 0.0 { fps.0 + 0.05 * (1.0 / dt - fps.0) } else { 1.0 / dt };
    // Rebuild text when there is a new frame or a panel toggled; camera
    // moves (the "view" line) refresh it at most five times a second. The
    // camera touches its state every frame, so its change flag alone would
    // rebuild every panel every frame.
    let camera_due = orbit.is_changed() && fps.1.elapsed().as_secs_f32() > 0.2;
    if !latest.is_changed() && !state.is_changed() && !camera_due {
        return;
    }
    fps.1 = std::time::Instant::now();
    telemetry.ui_rebuilds += 1;
    let Some(f) = &latest.0 else { return };
    let s = &f.stats;
    for (entity, &b) in &bodies {
        let mut sp: Spans = Vec::new();
        match b {
            Body::TimeBar => {
                sp.push((format!("{:.1} Myr", f.time_myr), bright()));
                if !f.life.era.is_empty() {
                    sp.push((format!("  {} era", f.life.era), fg()));
                }
                sp.push((format!("   {:.0} credits", f.credits), bright()));
                sp.push((format!(" +{:.0}/Myr", f.income_myr), dim()));
                sp.push((format!("   {:.0} fps", fps.0), dim()));
                if f.paused {
                    sp.push(("  PAUSED".into(), err()));
                }
                // The pace follows life; `[` / `]` bias it.
                let target = if f.target_myr_s.is_infinite() {
                    "max".to_string()
                } else {
                    let bias = match f.pace_bias {
                        b if (b - 1.0).abs() < 1e-9 => String::new(),
                        b if b > 1.0 => format!(" ×{b:.0}"),
                        b => format!(" ÷{:.0}", 1.0 / b),
                    };
                    let zoom = if f.view_factor < 0.95 { format!(" zoom ÷{:.0}", 1.0 / f.view_factor) } else { String::new() };
                    format!("auto{bias}{zoom}, {}", sig(f.target_myr_s))
                };
                sp.push((format!("   {:.2} Myr/s", f.steps_per_sec * 0.1), fg()));
                sp.push((format!(" ({target}, {:.0} steps/s)", f.steps_per_sec), dim()));
                sp.push((format!("   {:?}", f.layer), bright()));
                sp.push((format!("   seed {}", f.seed), dim()));
                sp.push((if day.on { "   day/night".into() } else { "   lit".into() }, dim()));
            }
            Body::Planet => {
                kv(&mut sp, "temp", format!("{:.1} °C", s.global_mean_temp_c));
                kv(&mut sp, "sea level", format!("{:+.0} m", s.sea_level_m));
                kv(&mut sp, "land", format!("{:.1} %   lakes {:.1} %", 100.0 * s.land_fraction, 100.0 * s.lake_fraction_of_land));
                kv(&mut sp, "relief", format!("mean {:.0} m   peak {:.0} m", s.mean_land_elevation_m, s.max_elevation_m));
                kv(&mut sp, "land rain", format!("{:.2} m/yr", s.mean_land_precip_m_yr));
                kv(&mut sp, "air", format!("{:.3} bar", f.pressure_bar));
                kv(&mut sp, "CO2", format!("{} ppm", sig(f.co2)));
                kv(&mut sp, "carbon", format!("out ×{:.2}  weather ×{:.2}", f.outgassing, f.weathering));
                kv(&mut sp, "mantle", format!("vigor {:.2}   {} plates", f.vigor, f.plates));
                kv(&mut sp, "impacts", format!("{}   comet water {:.0} m", f.impacts, f.comet_water_m));
                let shown = crate::camera::shown_exaggeration(exaggeration.0, &orbit);
                kv(&mut sp, "view", format!("{:.0} km up   relief ×{:.1}", orbit.altitude * globe.radius_m / 1000.0, shown));
            }
            Body::FanRow(k) => {
                let series = &sim::forecast::SERIES[crate::fan::ROWS[k as usize]];
                if let Some(l) = f.fan_labels.get(k as usize) {
                    sp.push((format!("{}\n", series.name), dim()));
                    sp.push((format!("{} {}\n", sig(l.now), series.units), bright()));
                    if let Some([mid, lo, hi]) = l.ahead {
                        sp.push((format!("→{} ", short(mid)), hex(0x9fb57a)));
                        sp.push((format!("{}–{}", short(lo), short(hi)), dim()));
                    }
                }
            }
            Body::FanStatus => {
                let horizon = sim::forecast::ForecastParams::default();
                match f.forecast_from {
                    Some(t) => {
                        sp.push((format!("{} futures, {:.0} Myr ahead, from {:.1} Myr", horizon.branches, horizon.horizon_myr, t), dim()));
                    }
                    None => sp.push(("no forecast yet".into(), dim())),
                }
                if f.forecasting {
                    sp.push(("   computing…".into(), fg()));
                }
            }
            Body::Knobs => {
                for (k, v) in &f.knobs {
                    let knob = sim::knobs::all_knobs().find(|x| x.key == *k);
                    let name = knob.map_or_else(|| k.to_string(), |x| x.name());
                    let units = knob.map_or("", |x| x.units);
                    sp.push((format!("{name:<16}"), dim()));
                    sp.push((sig(*v), fg()));
                    sp.push((if units.is_empty() { "\n".into() } else { format!(" {units}\n") }, dim()));
                }
            }
            Body::Life => {
                let l = &f.life;
                kv(&mut sp, "biosphere", format!("{} start", l.start));
                kv(&mut sp, "lineages", format!("{} alive   {} ever", l.alive, l.ever));
                kv(&mut sp, "biomass", format!("{:.2}   land {:.2}", l.biomass, l.land));
                kv(&mut sp, "innovated", format!("{} of {}", l.discovered, sim::evolution::INNOVATIONS));
                kv(&mut sp, "O2", format!("{:.3} bar", l.o2_bar));
                kv(&mut sp, "CH4", format!("{} ppm", sig(l.ch4_ppm)));
                if let Some(top) = &l.top {
                    sp.push(("dominant  ".into(), dim()));
                    sp.push((top.clone(), ok()));
                }
            }
            Body::Events => {
                if f.life.events.is_empty() {
                    sp.push(("nothing yet".into(), dim()));
                }
                for (t, kind, text) in &f.life.events {
                    let colour = match kind {
                        EventKind::Innovation => bright(),
                        EventKind::Milestone => ok(),
                        EventKind::Convergence => info(),
                        EventKind::MassExtinction => err(),
                        EventKind::Loss => hex(0xa0705a),
                        // Kinds added later (e.g. trait loss) show dimmed.
                        #[allow(unreachable_patterns)]
                        _ => fg(),
                    };
                    sp.push((format!("{t:>7.1} "), dim()));
                    sp.push((format!("{text}\n"), colour));
                }
            }
            Body::Help => {
                let keys = [
                    ("space", "pause"),
                    ("[ ]", "speed"),
                    ("1-7", "layers"),
                    ("RCTSPWBVN", "knobs (Shift lowers)"),
                    ("I", "impact at cursor (Shift comet)"),
                    ("Y", "meteor shower at cursor"),
                    ("U", "raise ground (Shift lowers)"),
                    (", .", "brush size"),
                    ("G", "hotspot plume at cursor"),
                    ("X", "cull life"),
                    ("J", "carry life (Shift drops)"),
                    ("Q", "tool on right-click"),
                    ("F", "wind/currents"),
                    ("D", "day/night"),
                    ("M", "map (Shift: relief)"),
                    ("A", "animals"),
                    ("Tab", "tree of life"),
                    ("L", "next biosphere"),
                    ("Enter", "new seed"),
                    ("Bksp", "restart"),
                    ("- =", "relief"),
                    ("O", "spin"),
                    ("Z", "reset view"),
                    ("K", "knobs"),
                    ("H", "hide help"),
                ];
                for (k, what) in keys {
                    sp.push((k.into(), bright()));
                    sp.push((format!(" {what}   "), dim()));
                }
            }
            Body::TreeAxis => {
                sp.push(("0 Myr".into(), dim()));
                let what = if f.life.tree_clades { "clades (click: families; Tab: off)" } else { "rows (Tab: clades)" };
                sp.push((format!("{:>40}", format!("{} {what}, {} alive", f.life.tree_rows, f.life.alive)), fg()));
                sp.push((format!("{:>37}", format!("now {:.1} Myr", f.time_myr)), dim()));
            }
        }
        // Rebuild the spans under this text.
        let mut e = commands.entity(entity);
        e.despawn_related::<Children>();
        e.insert(Text::new(""));
        e.with_children(|t| {
            for (text, colour) in sp {
                t.spawn((
                    TextSpan::new(text),
                    TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(13.0), ..default() },
                    TextColor(colour),
                ));
            }
        });
    }
}

/// Copy the tree raster into its image.
pub fn update_tree_image(state: &UiState, images: &mut Assets<Image>, rgba: Vec<u8>) {
    if let Some(mut img) = images.get_mut(&state.tree_image) {
        img.data = Some(rgba);
    }
}

/// Copy the forecast raster into its image.
pub fn update_fan_image(state: &UiState, images: &mut Assets<Image>, rgba: Vec<u8>) {
    if let Some(mut img) = images.get_mut(&state.fan_image) {
        img.data = Some(rgba);
    }
}
