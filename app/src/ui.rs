//! Heads-up display: panels in a muted amber phosphor palette, Monaspace
//! Neon, labels dim and values bright.
//!
//!   top centre   time, speed, layer, seed
//!   left         Planet (climate, sea, air, carbon), Forecast fans, Knobs (K)
//!   right        Life (lineages, biomass, gases, most abundant) and Events
//!   bottom       key help (H hides it)
//!   bottom right tree of life (Tab shows it)
//!
//! Each panel is a window (`windows.rs`): drag it by its title, double-click
//! the title to send it home; windows never overlap.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use sim::evolution::EventKind;

use crate::simthread::Frame;

pub(crate) fn hex(rgb: u32) -> Color {
    Color::srgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}
// The theme's roles (app/assets/theme.toml, read by `theme`).
pub(crate) fn panel_bg() -> Color {
    crate::theme::get().panel()
}
pub(crate) fn line() -> Color {
    crate::theme::get().line.color()
}
pub(crate) fn fg() -> Color {
    crate::theme::get().fg.color()
}
pub(crate) fn dim() -> Color {
    crate::theme::get().dim.color()
}
pub(crate) fn bright() -> Color {
    crate::theme::get().bright.color()
}
pub(crate) fn ok() -> Color {
    crate::theme::get().ok.color()
}
pub(crate) fn err() -> Color {
    crate::theme::get().err.color()
}
pub(crate) fn info() -> Color {
    crate::theme::get().info.color()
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
    /// The starting biosphere's key.
    pub start: String,
    pub alive: usize,
    pub ever: usize,
    pub biomass: f64,
    pub land: f64,
    pub discovered: u32,
    /// Rows in the world's trait table (authored and generated).
    pub traits: usize,
    pub o2_bar: f64,
    pub ch4_ppm: f64,
    pub top: Option<String>,
    /// (time, kind, text, the lineage's tree node)
    pub events: Vec<(f64, EventKind, String, Option<u32>)>,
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
    Life,
    TreeAxis,
    /// The one-line hint strip.
    Hints,
}

#[derive(Component)]
pub struct HelpPanel;

#[derive(Component)]
pub struct KnobsPanel;

#[derive(Component)]
pub struct TreePanel;

/// Where the knobs panel's rows go (`knobpanel.rs`).
#[derive(Component)]
pub struct KnobsBody;

/// The LIFE window's tab shown.
#[derive(Resource, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LifeTab {
    Biosphere,
    Events,
}

/// A tab's button and its body, in the LIFE window.
#[derive(Component)]
pub struct LifeTabButton(LifeTab);
#[derive(Component)]
pub struct LifeTabBody(LifeTab);

/// Show the chosen LIFE tab, and mark its button.
pub fn life_tabs(
    shown: Res<LifeTab>,
    mut bodies: Query<(&LifeTabBody, &mut Node)>,
    buttons: Query<(Entity, &LifeTabButton, &bevy::picking::hover::Hovered, &Children)>,
    mut borders: Query<&mut BorderColor, With<LifeTabButton>>,
    mut colours: Query<&mut TextColor>,
) {
    for (b, mut n) in &mut bodies {
        let want = if b.0 == *shown { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
    }
    for (e, b, h, kids) in &buttons {
        let on = b.0 == *shown;
        let c = if on || h.get() { bright() } else { dim() };
        for k in kids {
            if let Ok(mut t) = colours.get_mut(*k)
                && t.0 != c
            {
                t.0 = c;
            }
        }
        if let Ok(mut border) = borders.get_mut(e) {
            let want = BorderColor::all(if on { bright() } else { Color::NONE });
            if *border != want {
                *border = want;
            }
        }
    }
}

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
    let body = |b: Body| (b, Text::new(""), TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(13.0), ..default() }, TextColor(fg()));

    use crate::windows::{Dock, Win, handle, title_bar};
    let title_font = TextFont { font: fonts.bold.clone().into(), font_size: FontSize::Px(12.0), ..default() };
    let small_font = TextFont { font: fonts.regular.clone().into(), font_size: FontSize::Px(12.0), ..default() };
    // A window with a draggable title.
    let mut window = |key: &'static str, dock: Dock, order: u8, width: f32, title: &str, fill: &dyn Fn(&mut ChildSpawnerCommands)| -> Entity {
        let mut win = Win::new(key, dock, order);
        // × presses the window's own toggle where it has one.
        let toggle = match key {
            "knobs" => Some(crate::keys::Action::KnobsPanel),
            "tree" => Some(crate::keys::Action::Tree),
            "help" => Some(crate::keys::Action::Help),
            _ => None,
        };
        if let Some(a) = toggle {
            win = win.toggled_by(a);
        }
        let mut e = commands.spawn((win, panel(width)));
        e.with_children(|p| {
            if !title.is_empty() {
                title_bar(p, title, title_font.clone(), bright());
            }
            fill(p);
        });
        if title.is_empty() {
            // Title-less bars drag by their whole body.
            handle(&mut e);
        }
        e.id()
    };

    // The time line is on the menu bar (`menus.rs`).

    // Left column.
    let (dock, order) = crate::windows::telemetry(0, (Dock::Left, 0));
    window("planet", dock, order, 350.0, "PLANET", &|p| {
        p.spawn(body(Body::Planet));
    });
    let (dock, order) = crate::windows::telemetry(1, (Dock::Left, 1));
    window("forecast", dock, order, 350.0 + 120.0, "FORECAST", &|p| {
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
    // Rows filled by `knobpanel.rs`.
    let knobs = window("knobs", Dock::Left, 2, 420.0, "KNOBS", &|p| {
        p.spawn((KnobsBody, Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(3.0), ..default() }));
    });

    // Right column: PLACE on top when a place is inspected (`inspect.rs`),
    // then LIFE with its two tabs, the biosphere and the events.
    window("life", Dock::Right, 1, 420.0, "LIFE", &|p| {
        p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(4.0), ..default() }).with_children(|tabs| {
            for (tab, label) in [(LifeTab::Biosphere, "biosphere"), (LifeTab::Events, "events")] {
                tabs.spawn((
                    LifeTabButton(tab),
                    bevy::picking::hover::Hovered::default(),
                    Node { padding: UiRect::axes(Val::Px(8.0), Val::Px(1.0)), border: UiRect::bottom(Val::Px(1.0)), ..default() },
                    BorderColor::all(Color::NONE),
                ))
                .with_children(|b| {
                    b.spawn((Text::new(label), small_font.clone(), TextColor(dim())));
                })
                .observe(move |mut ev: On<bevy::picking::events::PointerClick>, mut shown: ResMut<LifeTab>| {
                    ev.propagate(false);
                    *shown = tab;
                });
            }
        });
        p.spawn((LifeTabBody(LifeTab::Biosphere), Node { flex_direction: FlexDirection::Column, ..default() })).with_children(|b| {
            b.spawn(body(Body::Life));
        });
        p.spawn((LifeTabBody(LifeTab::Events), crate::guide::EventList, Node { flex_direction: FlexDirection::Column, display: Display::None, ..default() }));
    });

    // Tree of life, bottom right (Tab).
    let tree = window("tree", Dock::BottomRight, 0, TREE_W as f32 + 22.0, "TREE OF LIFE", &|p| {
        p.spawn((
            crate::lore::TreeImage,
            bevy::picking::hover::Hovered::default(),
            ImageNode::new(tree_image.clone()),
            Node { width: Val::Px(TREE_W as f32), height: Val::Px(TREE_H as f32), ..default() },
        ));
        p.spawn(body(Body::TreeAxis));
    });

    // Key help, bottom (H).
    // The hint strip, if the key table asks for it (`hint_strip`).
    if crate::keys::controls().hint_strip {
        window("hints", Dock::Bottom, 0, 1180.0, "", &|p| {
            p.spawn(body(Body::Hints));
        });
    }

    // The key sheet (H): every key by section, from the key table.
    let help = window("help", Dock::Centre, 0, 1100.0, "KEYS", &|p| {
        p.spawn(Node { flex_direction: FlexDirection::Row, flex_wrap: FlexWrap::Wrap, column_gap: Val::Px(28.0), row_gap: Val::Px(10.0), ..default() })
            .with_children(|cols| {
                for (title, rows) in crate::keys::sheet() {
                    cols.spawn(Node { flex_direction: FlexDirection::Column, width: Val::Px(330.0), ..default() }).with_children(|col| {
                        col.spawn((Text::new(title), title_font.clone(), TextColor(bright())));
                        for (k, what) in rows {
                            col.spawn((Text::new(format!("{k:<12}")), small_font.clone(), TextColor(bright()))).with_children(|t| {
                                t.spawn((TextSpan::new(what), small_font.clone(), TextColor(dim())));
                            });
                        }
                    });
                }
            });
    });
    commands.entity(knobs).insert(KnobsPanel);
    commands.entity(tree).insert(TreePanel);
    commands.entity(help).insert(HelpPanel);

    // The key sheet starts closed (docs/ui-review.md decision 3); H opens it.
    commands.insert_resource(UiState { help: false, tree: false, knobs: false, tree_image, fan_image });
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

pub(crate) fn sig(x: f64) -> String {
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
    mut help: Query<&mut Node, (With<HelpPanel>, Without<TreePanel>, Without<KnobsPanel>)>,
    mut tree: Query<&mut Node, (With<TreePanel>, Without<HelpPanel>, Without<KnobsPanel>)>,
    mut knobs: Query<&mut Node, (With<KnobsPanel>, Without<HelpPanel>, Without<TreePanel>)>,
) {
    if let Ok(mut n) = knobs.single_mut() {
        n.display = if state.knobs { Display::Flex } else { Display::None };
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
                        sp.push((format!("→{} ", short(mid)), crate::theme::get().future.color()));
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
            Body::Life => {
                let l = &f.life;
                kv(&mut sp, "biosphere", format!("{} start", l.start));
                kv(&mut sp, "lineages", format!("{} alive   {} ever", l.alive, l.ever));
                kv(&mut sp, "biomass", format!("{:.2}   land {:.2}", l.biomass, l.land));
                kv(&mut sp, "innovated", format!("{} of {}", l.discovered, l.traits));
                kv(&mut sp, "O2", format!("{:.3} bar", l.o2_bar));
                kv(&mut sp, "CH4", format!("{} ppm", sig(l.ch4_ppm)));
                if let Some(top) = &l.top {
                    sp.push(("dominant  ".into(), dim()));
                    sp.push((top.clone(), ok()));
                }
            }
            Body::Hints => {
                for (k, what) in crate::keys::help_line() {
                    sp.push((k, bright()));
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
