//! Simulation thread loop, command dispatch, forecast worker coordination,
//! and frame publication.

use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use sim::World;
use sim::render::Layer;
use sim_lore::encyclopedia::EncyclopediaExt;
use sim_lore::forecast::ForecastExt;

use crate::input::interact::Tool;
use crate::sim_bridge::mailbox::{ShowerSalvo, SimMailbox};
use crate::ui::{self, fan, tree};

use super::economy::{charge, credit, life_pace, new_life, publish_tool_prices, refuse, shower_drops};
use super::io::{fresh_world, open, repo_dir, save_scenario, save_world};
use super::protocol::{Background, Command, FORECAST_EVERY, Frame, KnobOp, Start, background_pool, cores, lower_priority, read_view_time};

/// The player's factor on the automatic pace: `[` and `]` halve and double
/// it within these bounds; doubling past the top runs unthrottled.
const MIN_PACE_BIAS: f64 = 1.0 / 64.0;
const MAX_PACE_BIAS: f64 = 64.0;
/// Time for the pace to settle on a new target, seconds.
const PACE_EASE_S: f64 = 3.0;
/// Time for the zoom factor to settle, seconds.
const VIEW_EASE_S: f64 = 1.0;

/// Show a notice right away, during a long load, by updating the waiting
/// frame if there is one (the viewer keeps drawing meanwhile).
fn publish_notice(out: &Arc<Mutex<Option<Frame>>>, notices: &[(u64, String)]) {
    if let Some(f) = out.lock().expect("frame slot").as_mut() {
        f.notices = notices.to_vec();
    }
}

/// Run the simulation thread. The planet steps in its own rayon pool, and
/// forecasts in another, so neither queues ahead of the render thread's
/// parallel work in the global pool (that stalled frames for ~70 ms).
pub(crate) fn run_sim(start: Start, rx: mpsc::Receiver<Command>, out: Arc<Mutex<Option<Frame>>>, mailbox: SimMailbox) {
    let threads = cores().saturating_sub(cores() / 4 + 2).max(2);
    lower_priority(Background::Simulation);
    let pool = background_pool(threads, Background::Simulation);
    pool.install(move || run_sim_in_pool(start, rx, out, mailbox));
}

/// Uniform display grid cached on the sim thread for D3–D4 (removed in H1):
/// restricts per-leaf fields onto a uniform `level_view(display_level)` so
/// frames and picking stay stable while the sim refines adaptively.
struct DisplayGrid {
    level: u8,
    seed: u64,
    space_gen: u64,
    view: Option<sim_space::CoarseView>,
}

impl DisplayGrid {
    fn new() -> Self {
        DisplayGrid { level: 0, seed: 0, space_gen: u64::MAX, view: None }
    }

    fn ensure(&mut self, world: &World) -> (u8, &sim_space::CoarseView) {
        let disp_level = (world.params.display_level as u8).min(world.level() as u8);
        let seed = world.space.seed();
        let space_gen = world.space_generation();
        if self.view.is_none()
            || self.level != disp_level
            || self.seed != seed
            || self.space_gen != space_gen
            || self.view.as_ref().is_some_and(|v| v.owners().len() != world.space.len())
        {
            self.view = Some(world.space.level_view(disp_level));
            self.level = disp_level;
            self.seed = seed;
            self.space_gen = space_gen;
        }
        (disp_level, self.view.as_ref().expect("built above"))
    }
}

fn restrict_f32(view: &sim_space::CoarseView, space: &sim_space::Space, src: &[f32]) -> Vec<f32> {
    use rayon::prelude::*;
    if view.len() == src.len() {
        return src.to_vec();
    }
    (0..view.len())
        .into_par_iter()
        .map(|n| {
            let r = view.leaves(n);
            if r.len() == 1 {
                return src[r.start];
            }
            let (mut num, mut den) = (0.0f64, 0.0f64);
            for i in r {
                let a = space.area(i);
                num += src[i] as f64 * a;
                den += a;
            }
            (num / den) as f32
        })
        .collect()
}

fn restrict_arr<const N: usize>(view: &sim_space::CoarseView, space: &sim_space::Space, src: &[[f32; N]]) -> Vec<[f32; N]> {
    use rayon::prelude::*;
    if view.len() == src.len() {
        return src.to_vec();
    }
    (0..view.len())
        .into_par_iter()
        .map(|n| {
            let r = view.leaves(n);
            if r.len() == 1 {
                return src[r.start];
            }
            let mut num = [0.0f64; N];
            let mut den = 0.0f64;
            for i in r {
                let a = space.area(i);
                for k in 0..N {
                    num[k] += src[i][k] as f64 * a;
                }
                den += a;
            }
            let inv = 1.0 / den;
            std::array::from_fn(|k| (num[k] * inv) as f32)
        })
        .collect()
}

fn restrict_ground(view: &sim_space::CoarseView, space: &sim_space::Space, src: &[[[f32; 4]; 4]]) -> Vec<[[f32; 4]; 4]> {
    use rayon::prelude::*;
    if view.len() == src.len() {
        return src.to_vec();
    }
    (0..view.len())
        .into_par_iter()
        .map(|n| {
            let r = view.leaves(n);
            if r.len() == 1 {
                return src[r.start];
            }
            let mut num = [[0.0f64; 4]; 4];
            let mut den = 0.0f64;
            for i in r {
                let a = space.area(i);
                for w in 0..4 {
                    for c in 0..4 {
                        num[w][c] += src[i][w][c] as f64 * a;
                    }
                }
                den += a;
            }
            let inv = 1.0 / den;
            std::array::from_fn(|w| std::array::from_fn(|c| (num[w][c] * inv) as f32))
        })
        .collect()
}

fn restrict_rivers(view: &sim_space::CoarseView, src: &[(u32, u32, f32)], leaf_count: usize) -> Vec<(u32, u32, f32)> {
    if view.len() == leaf_count {
        return src.to_vec();
    }
    let mut best: std::collections::HashMap<(u32, u32), f32> = std::collections::HashMap::new();
    for &(a, b, s) in src {
        let na = view.owner(a as usize) as u32;
        let nb = view.owner(b as usize) as u32;
        if na == nb {
            continue;
        }
        best.entry((na, nb)).and_modify(|v| *v = v.max(s)).or_insert(s);
    }
    let mut out: Vec<(u32, u32, f32)> = best.into_iter().map(|((a, b), s)| (a, b, s)).collect();
    out.sort_unstable_by_key(|&(a, b, _)| (a, b));
    out
}

struct SimLoopState {
    world: World,
    display: DisplayGrid,
    /// Changes of the ticks since the last frame (`World::changes`).
    changes: Vec<sim::changes::Change>,
    rules: rules::Rules,
    notices: Vec<(u64, String)>,
    notice_id: u64,
    seed: u32,
    brush_km: f32,
    refusal: Option<String>,
    income_myr: f64,
    paused: bool,
    layer: Layer,
    pace_target: f64,
    pace: f64,
    pace_bias: f64,
    unthrottled: bool,
    view_factor: f64,
    show_tree: bool,
    tree_clades: bool,
    tree_version: u64,
    expanded: Vec<u32>,
    carrying: Option<(u32, String)>,
    inspecting: Option<[f64; 3]>,
    hovering: Option<[f64; 3]>,
    guide_version: u64,
    highlighted_lineage_id: Option<u32>,
    selected_topic: Option<companion::dto::TopicRefDto>,
    generation: u64,
    forecast: Option<sim_lore::forecast::Forecast>,
    history: Vec<sim_lore::forecast::Probe>,
}

impl SimLoopState {
    fn sim_meta(&self, target_myr_s: f64) -> companion::SimMeta {
        companion::SimMeta {
            paused: self.paused,
            pace_bias: self.pace_bias,
            target_myr_s: target_myr_s.is_finite().then_some(target_myr_s),
            unthrottled: self.unthrottled,
            income_myr: self.income_myr,
            highlighted_lineage_id: self.highlighted_lineage_id,
            inspected_pos: self.inspecting,
            selected_topic: self.selected_topic.clone(),
        }
    }

    fn notify(&mut self, text: String) {
        self.notice_id += 1;
        self.notices.push((self.notice_id, text));
        if self.notices.len() > 6 {
            self.notices.remove(0);
        }
    }

    fn handle_command(&mut self, cmd: Command, out: &Arc<Mutex<Option<Frame>>>, mailbox: &SimMailbox) {
        match cmd {
            Command::TogglePause => self.paused = !self.paused,
            Command::Speed(f) => {
                if self.unthrottled {
                    self.unthrottled = f >= 1.0;
                } else if self.pace_bias * f > MAX_PACE_BIAS {
                    self.unthrottled = true;
                } else {
                    self.pace_bias = (self.pace_bias * f).max(MIN_PACE_BIAS);
                }
            }
            Command::Layer(l) => self.layer = l,
            Command::Knob(key, op) => {
                let Some(k) = sim::knobs::KNOBS.iter().find(|k| k.key == key) else { return };
                let v = self.world.params.knob(key).unwrap_or(0.0);
                let v = match op {
                    KnobOp::Scale(f) => v * f,
                    KnobOp::Add(d) => v + d,
                };
                let _ = self.world.params.set_knob(key, v.clamp(k.min, k.max));
            }
            Command::KnobSet(key, v) => {
                if let Some(k) = sim::knobs::all_knobs().find(|k| k.key == key) {
                    let _ = self.world.params.set_knob(key, v.clamp(k.min, k.max));
                }
            }
            Command::KnobText(key, text) => {
                if let Err(e) = self.world.params.set_knob_text(key, &text) {
                    self.notify(format!("{text:?}: {e}"));
                }
            }
            Command::Restart(new_seed) => {
                if new_seed {
                    self.seed = self.seed.wrapping_add(1);
                }
                self.world = fresh_world(self.world.params.leaf_level, self.seed, self.world.params.clone());
                for n in new_life(&mut self.world, &self.rules) {
                    self.notify(n);
                }
                (self.generation, self.forecast, self.history) = (self.generation + 1, None, vec![self.world.probe()]);
            }
            Command::Strike(pos, d, comet, true) => self.world.strike(pos, d, comet),
            Command::Strike(pos, d, comet, false) => {
                let tool = if comet { Tool::Comet } else { Tool::Impact };
                let a = tool.action_for(d, 0.0);
                match charge(&mut self.world, &self.rules, &a, &format!("a {d:.0} km {}", tool.kind_key())) {
                    Ok(()) => self.world.strike(pos, d, comet),
                    Err(m) => refuse(&mut self.refusal, m),
                }
            }
            Command::Shower { center, brush_km: shower_km, seed, free } => {
                let a = Tool::Shower.preview_action(shower_km as f64);
                let ok = if free { Ok(()) } else { charge(&mut self.world, &self.rules, &a, Tool::Shower.name()) };
                match ok {
                    Ok(()) => {
                        let drops = shower_drops(&self.world, &self.rules, seed);
                        mailbox.push_shower(ShowerSalvo { center, brush_km: shower_km, drops });
                    }
                    Err(m) => refuse(&mut self.refusal, m),
                }
            }
            Command::BrushKm(km) => {
                self.brush_km = km;
                publish_tool_prices(&self.world, &self.rules, self.brush_km, mailbox);
            }
            Command::Reshape(pos, radius_m, dh) => {
                let tool = if dh >= 0.0 { Tool::Raise } else { Tool::Lower };
                let a = tool.action_for(radius_m / 1000.0, dh);
                match charge(&mut self.world, &self.rules, &a, tool.name()) {
                    Ok(()) => {
                        self.world.reshape(pos, radius_m, dh);
                    }
                    Err(m) => refuse(&mut self.refusal, m),
                }
            }
            Command::Plume(pos, strength) => {
                let a = Tool::Plume.action_for(0.0, strength);
                match charge(&mut self.world, &self.rules, &a, "a mantle plume") {
                    Ok(()) => self.world.add_plume(pos, strength),
                    Err(m) => refuse(&mut self.refusal, m),
                }
            }
            Command::Ignite(pos, radius) => {
                let km = radius * self.world.params.radius_m / 1000.0;
                let a = Tool::Ignite.action_for(km, 1.0);
                match charge(&mut self.world, &self.rules, &a, "a wildfire") {
                    Ok(()) => {
                        if self.world.ignite(pos, radius) <= 0.0 {
                            self.notify("nothing here will burn".into());
                        }
                    }
                    Err(m) => refuse(&mut self.refusal, m),
                }
            }
            Command::Cull(pos, radius, share) => {
                let km = radius * self.world.params.radius_m / 1000.0;
                let a = Tool::Cull.action_for(km, share);
                match charge(&mut self.world, &self.rules, &a, "a cull") {
                    Ok(()) => {
                        self.world.life.cull(pos, radius, share);
                    }
                    Err(m) => refuse(&mut self.refusal, m),
                }
            }
            Command::Carry(pos, radius) => match self.carrying.take() {
                None => match self.world.life.lineage_at(pos) {
                    Some((node, name)) => {
                        self.notify(format!("picked up {name}: J again to plant it"));
                        self.carrying = Some((node, name));
                    }
                    None => self.notify("nothing lives here to pick up".into()),
                },
                Some((node, name)) => {
                    let a = Tool::Carry.action_for(0.0, 0.0);
                    match charge(&mut self.world, &self.rules, &a, &format!("planting {name}")) {
                        Err(m) => {
                            refuse(&mut self.refusal, m);
                            self.carrying = Some((node, name));
                        }
                        Ok(()) => match self.world.life.plant(node, pos, radius, 0.3) {
                            Some(_) => self.notify(format!("planted {name}")),
                            None => self.notify(format!("{name} died out before it could be planted")),
                        },
                    }
                }
            },
            Command::FocusPatch(at) => crate::render::patchview::request(Some(&self.world), at),
            Command::FieldGuide(_) | Command::Page(_) => {
                let topic = match cmd {
                    Command::FieldGuide(node) => sim_lore::encyclopedia::Topic::Lineage(node),
                    Command::Page(t) => t,
                    _ => unreachable!(),
                };
                self.selected_topic = Some(companion::query::topic_to_ref(topic));
                self.guide_version += 1;
                match crate::ui::guide::build_page(&self.world, topic, self.guide_version) {
                    Some(g) => mailbox.set_guide(Some(g)),
                    None => self.notify("nothing in the field guide on that".into()),
                }
            }
            Command::Search(q) => {
                self.guide_version += 1;
                let hits = self.world.life.search(&q, crate::ui::search::HITS);
                mailbox.set_found((self.guide_version, q, hits));
            }
            Command::ShowRange(node) => {
                self.highlighted_lineage_id = node;
                self.guide_version += 1;
                let data = node.map(|n| {
                    let regions = self.world.life.lineages.first().map_or(1, |l| l.pop.len());
                    (self.guide_version, n, regions, self.world.life.range_of(n))
                });
                mailbox.set_range(data);
            }
            Command::Inspect(pos) => {
                self.inspecting = pos;
                if let Some(p) = pos {
                    mailbox.set_inspected(Some(crate::ui::inspect::describe_place_with_rules(&self.world, p, Some(&self.rules))));
                }
            }
            Command::Hover(pos) => {
                self.hovering = pos;
                let (_, view) = self.display.ensure(&self.world);
                mailbox.set_hovered(pos.map(|p| (view.space().locate(p) as u32, crate::ui::inspect::describe_brief(&self.world, p))));
            }
            Command::Drop => {
                if let Some((_, name)) = self.carrying.take() {
                    self.notify(format!("put {name} down"));
                }
            }
            Command::ShowTree(on) => self.show_tree = on,
            Command::TreeClades(on) => self.tree_clades = on,
            Command::TreeExpand(order) => match self.expanded.iter().position(|&o| o == order) {
                Some(k) => {
                    self.expanded.remove(k);
                }
                None => self.expanded.push(order),
            },
            Command::Save(named) => {
                let msg = save_world(&self.world, named);
                self.notify(msg);
            }
            Command::SaveScenario(name, description) => {
                let note = save_scenario(&self.world, &name, &description);
                self.notify(note);
            }
            Command::LoadQuick | Command::Open(_) => {
                let start = if let Command::Open(start) = cmd {
                    start
                } else {
                    Start::Load(repo_dir("saves").join(format!("quick.{}", sim::snapshot::EXTENSION)))
                };
                self.notify("loading…".into());
                publish_notice(out, &self.notices);
                match open(&start) {
                    Ok((w, note, fresh)) => {
                        self.world = w;
                        if fresh {
                            for n in new_life(&mut self.world, &self.rules) {
                                self.notify(n);
                            }
                        }
                        self.seed = self.world.seed;
                        (self.generation, self.forecast, self.history) = (self.generation + 1, None, vec![self.world.probe()]);
                        self.notify(note);
                    }
                    Err(e) => self.notify(e),
                }
            }
            Command::Notice(m) => self.notify(m),
            Command::Companion(req) => {
                let target_myr_s = if self.unthrottled { f64::INFINITY } else { self.pace * self.pace_bias * self.view_factor };
                let meta = self.sim_meta(target_myr_s);
                let (reply, effect) = companion::execute_query(&mut self.world, &meta, req.query);
                match effect {
                    companion::CompanionEffect::None => {}
                    companion::CompanionEffect::SetPaused(p) => self.paused = p,
                    companion::CompanionEffect::AdjustSpeed(f) => {
                        if self.unthrottled {
                            self.unthrottled = f >= 1.0;
                        } else if self.pace_bias * f > MAX_PACE_BIAS {
                            self.unthrottled = true;
                        } else {
                            self.pace_bias = (self.pace_bias * f).max(MIN_PACE_BIAS);
                        }
                    }
                    companion::CompanionEffect::SetRange(node) => {
                        self.highlighted_lineage_id = node;
                        self.guide_version += 1;
                        let data = node.map(|n| {
                            let regions = self.world.life.lineages.first().map_or(1, |l| l.pop.len());
                            (self.guide_version, n, regions, self.world.life.range_of(n))
                        });
                        mailbox.set_range(data);
                    }
                    companion::CompanionEffect::FocusDir(dir) => mailbox.set_camera_focus(dir),
                    companion::CompanionEffect::SelectTopic(t) => self.selected_topic = Some(t),
                    companion::CompanionEffect::KnobChanged => {}
                }
                let _ = req.reply.send(reply);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_frame(
        &mut self,
        dt: f64,
        steps_per_sec: f64,
        target_myr_s: f64,
        per_step: sim::world::Timings,
        forecasting: bool,
        forecast_secs: Option<f64>,
        fparams: &sim_lore::forecast::ForecastParams,
        mailbox: &SimMailbox,
    ) -> Frame {
        let changes = std::mem::take(&mut self.changes);
        let (disp_level, view) = self.display.ensure(&self.world);
        let world = &self.world;
        let space = &world.space;
        // The ground under every land cell, once: the Terrain colour
        // and the shader's ground words both read it.
        let ground = sim::ground::ground_cells(world);
        let raw_elev: Vec<f32> = world.elevation().iter().map(|&h| h as f32).collect();
        let disp_elev = restrict_f32(view, space, &raw_elev);
        let raw_colors = sim::render::cell_colors_with(world, self.layer, &ground);
        let raw_wind: Vec<[f32; 2]> = world.climate.wind.iter().map(|w| [w[0] as f32, w[1] as f32]).collect();
        let raw_current: Vec<[f32; 2]> = world.climate.current.iter().map(|w| [w[0] as f32, w[1] as f32]).collect();
        let raw_glow = sim::render::volcanic_glow(world);
        let raw_coast = sim::render::coast_weights(world);
        let raw_life = sim::render::life_fields(world);
        let raw_fire = {
            let fire = sim::render::wildfire(world);
            crate::dev::demo::note_fire(world, &fire, mailbox);
            fire
        };
        let raw_climate = sim::render::climate_cells(world);
        let raw_ground: Vec<[[f32; 4]; 4]> = ground.iter().map(sim::ground::ground_words).collect();
        let raw_rivers = sim::render::rivers(world);
        let sea_f32 = world.params.sea_level_m as f32;
        let disp_land: Vec<bool> = disp_elev.iter().map(|&h| h > sea_f32).collect();
        let mut frame = Frame {
            time_myr: world.time_yr / 1e6,
            credits: world.ledger.credits,
            income_myr: self.income_myr,
            burst_myr: world.longest_beat_yr().max(dt) / 1e6,
            seed: self.seed,
            sea_level: sea_f32,
            elevation: disp_elev,
            colors: restrict_arr(view, space, &raw_colors),
            stats: world.stats(),
            plates: world.plates.active_plates(),
            steps_per_sec,
            target_myr_s,
            pace_bias: self.pace_bias,
            view_factor: self.view_factor,
            paused: self.paused,
            layer: self.layer,
            // The nudged knobs, or every knob while the knobs panel
            // shows a registry group.
            knobs: if crate::ui::knobpanel::want_all() {
                sim::knobs::all_knobs().filter_map(|k| world.params.knob(k.key).map(|v| (k.key, v))).collect()
            } else {
                crate::input::keys::knob_nudges().iter().map(|k| (k.knob, world.params.knob(k.knob).unwrap_or(f64::NAN))).collect()
            },
            impacts: world.impacts.len(),
            last_impact: world.impacts.last().map(|imp| {
                ([imp.pos[0] as f32, imp.pos[1] as f32, imp.pos[2] as f32], imp.diameter_km as f32, imp.comet)
            }),
            comet_water_m: world.delivered_water_m3 / world.area_m2.iter().sum::<f64>(),
            pressure_bar: world.params.climate.surface_pressure_bar(),
            dust_g_m2: world.climate_grid.climate.dust_column_g_m2,
            wind: restrict_arr(view, space, &raw_wind),
            current: restrict_arr(view, space, &raw_current),
            land: disp_land,
            co2: world.params.climate.co2_ppm(),
            outgassing: world.geochem.outgassing_now,
            weathering: world.geochem.weathering_now,
            vigor: world.plates.vigor,
            life: life_data(world),
            glow: restrict_f32(view, space, &raw_glow),
            coast: restrict_arr(view, space, &raw_coast),
            life_cells: restrict_arr(view, space, &raw_life),
            fire_cells: restrict_f32(view, space, &raw_fire),
            climate_cells: restrict_arr(view, space, &raw_climate),
            audio_cells: Vec::new(),
            ground_cells: restrict_ground(view, space, &raw_ground),
            fauna: sim::render::fauna(world),
            rivers: restrict_rivers(view, &raw_rivers, space.len()),
            space_keys: if crate::render::spaceview::wanted() { space.keys().to_vec() } else { Vec::new() },
            fan: Vec::new(),
            spark: Vec::new(),
            fan_labels: Vec::new(),
            forecast_from: self.forecast.as_ref().map(|f| f.start_myr),
            forecasting,
            forecast_secs,
            step_ms: per_step,
            level: disp_level as u32,
            space_seed: world.space.seed(),
            notices: self.notices.clone(),
            plate_rotations: world.plate_rotations(),
            changes,
            life_regions: std::sync::Arc::new(world.life.snapshot()),
        };
        mailbox.set_carrying(self.carrying.as_ref().map(|(_, name)| name.clone()));
        if let Some(p) = self.inspecting {
            mailbox.set_inspected(Some(crate::ui::inspect::describe_place_with_rules(world, p, Some(&self.rules))));
        }
        if let Some(p) = self.hovering {
            mailbox.set_hovered(Some((view.space().locate(p) as u32, crate::ui::inspect::describe_brief(world, p))));
        }
        (frame.fan, frame.spark, frame.fan_labels) = fan::draw(&self.history, self.forecast.as_ref(), world.probe(), fparams.horizon_myr);
        if let Some(f) = self.forecast.as_ref() {
            frame.life.milestone_odds = f.milestone_odds().into_iter().map(|o| (o.milestone, o.share, o.median_wait_myr)).collect();
        }
        if self.show_tree {
            // Straight to the panel, not through the playback (which
            // waits on game time, and that crawls when zoomed in).
            self.tree_version += 1;
            let shown = if self.tree_clades {
                let (px, bands) = tree::draw_clades(world, ui::TREE_W, ui::TREE_H, &self.expanded);
                crate::ui::lore::TreeShown { version: self.tree_version, px, rows: Vec::new(), bands, clades: true }
            } else {
                let (px, rows) = tree::draw(world, ui::TREE_W, ui::TREE_H);
                crate::ui::lore::TreeShown { version: self.tree_version, px, rows, bands: Vec::new(), clades: false }
            };
            frame.life.tree_rows = if shown.clades { shown.bands.len() } else { shown.rows.len() };
            frame.life.tree_clades = shown.clades;
            mailbox.set_tree(shown);
        }
        frame
    }
}

type ForecastReq = (World, sim_lore::forecast::ForecastParams, u64, u64);
type ForecastRes = (sim_lore::forecast::Forecast, u64, f64);

fn spawn_forecast_worker() -> (mpsc::Sender<ForecastReq>, mpsc::Receiver<ForecastRes>) {
    // Forecasts run on their own thread and thread pool, so the live
    // planet keeps its pace. Each request carries a generation so results
    // from before a restart are dropped.
    let (req_tx, req_rx) = mpsc::channel::<ForecastReq>();
    let (res_tx, res_rx) = mpsc::channel::<ForecastRes>();
    thread::spawn(move || {
        let threads = (cores() / 4).max(2);
        lower_priority(Background::Forecast);
        let pool = background_pool(threads, Background::Forecast);
        while let Ok((w, fparams, seed, generation)) = req_rx.recv() {
            let t = Instant::now();
            let f = pool.install(|| sim_lore::forecast::run(&w, &fparams, seed));
            if res_tx.send((f, generation, t.elapsed().as_secs_f64())).is_err() {
                return;
            }
        }
    });
    (req_tx, res_rx)
}

fn run_sim_in_pool(start: Start, rx: mpsc::Receiver<Command>, out: Arc<Mutex<Option<Frame>>>, mailbox: SimMailbox) {
    // The game's rules (rules/*.luau), reloaded when a file changes. Loaded
    // first: a new world asks them for its own traits.
    let rules = rules::Rules::load(repo_dir("rules"));
    let (mut world, note, fresh) = match open(&start) {
        Ok(w) => w,
        Err(e) => {
            let (w, _, _) = open(&Start::Generate(sim::Params::default().leaf_level, 1)).expect("generated planet");
            (w, format!("{e} — started a generated planet instead"), true)
        }
    };
    // PLANETSIM_CREDITS=n: start with n credits (testing, the demo script).
    if let Some(c) = crate::util::config::AppConfig::get().credits {
        world.ledger.set_credits(c);
    }
    let seed = world.seed;
    let pace_target = life_pace(&world, &rules);
    let history = vec![world.probe()];
    let mut s = SimLoopState {
        changes: Vec::new(),
        world,
        display: DisplayGrid::new(),
        rules,
        notices: Vec::new(),
        notice_id: 0,
        seed,
        brush_km: crate::input::interact::DEFAULT_BRUSH_KM,
        refusal: None,
        income_myr: 0.0,
        paused: crate::dev::bench::active(),
        layer: Layer::Terrain,
        pace_target,
        pace: pace_target,
        pace_bias: 1.0,
        unthrottled: false,
        view_factor: 1.0,
        show_tree: false,
        tree_clades: false,
        tree_version: 0,
        expanded: Vec::new(),
        carrying: None,
        inspecting: None,
        hovering: None,
        guide_version: 0,
        highlighted_lineage_id: None,
        selected_topic: None,
        generation: 0,
        forecast: None,
        history,
    };
    if !note.is_empty() {
        s.notify(note);
    }
    if fresh {
        for n in new_life(&mut s.world, &s.rules) {
            s.notify(n);
        }
    }
    publish_tool_prices(&s.world, &s.rules, s.brush_km, &mailbox);
    if let Some(e) = &s.rules.error {
        s.notify(format!("rules: {e}"));
    }

    let mut rules_clock = Instant::now();
    let mut last_refusal = (Instant::now() - Duration::from_secs(60), String::new());
    let (mut due, mut clock) = (0.0f64, Instant::now());
    let fparams = sim_lore::forecast::ForecastParams::default();
    let (req_tx, res_rx) = spawn_forecast_worker();
    let mut forecast_seed = 0x5eed_f04e_ca57u64;
    let mut forecasting = false;
    let no_forecast = crate::util::config::AppConfig::get().no_forecast;
    let mut forecast_secs: Option<f64> = None;
    let mut secs_per_branch: Option<f64> = None;
    let (mut last_timings, mut steps_since_frame) = (s.world.timings, 0u32);
    let mut step_ms = sim::world::Timings::default();
    let mut last_request = Instant::now() - Duration::from_secs(60);
    let (mut last_publish, mut last_companion, mut rate_clock, mut rate_steps, mut steps_per_sec) = (
        Instant::now() - Duration::from_secs(1),
        Instant::now() - Duration::from_secs(2),
        Instant::now(),
        0u32,
        0.0,
    );

    loop {
        let mut dirty = false;
        loop {
            match rx.try_recv() {
                Ok(cmd) => {
                    dirty = true;
                    s.handle_command(cmd, &out, &mailbox);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        if let Some(m) = s.refusal.take()
            && (m != last_refusal.1 || last_refusal.0.elapsed() > Duration::from_secs(3))
        {
            s.notify(m.clone());
            last_refusal = (Instant::now(), m);
        }
        if rules_clock.elapsed() > Duration::from_secs(1) {
            rules_clock = Instant::now();
            if s.rules.reload_if_changed() {
                let m = match &s.rules.error {
                    Some(e) => format!("rules: {e} (keeping the last good rules)"),
                    None => "rules reloaded".into(),
                };
                s.notify(m);
                dirty = true;
            }
        }
        if dirty {
            s.pace_target = life_pace(&s.world, &s.rules);
            publish_tool_prices(&s.world, &s.rules, s.brush_km, &mailbox);
        }
        // The base tick (`numerics.step_yr`): read per loop, since a load or
        // a new world may bring other params.
        let dt = s.world.params.step_yr;
        let time_before = s.world.time_yr;
        let now = Instant::now();
        let elapsed = (now - clock).as_secs_f64();
        clock = now;
        // Ease the pace toward life's (in log space, so halving and
        // doubling take equally long).
        let ease = 1.0 - (-elapsed / PACE_EASE_S).exp();
        s.pace = (s.pace.ln() + (s.pace_target.ln() - s.pace.ln()) * ease).exp();
        let view = read_view_time();
        s.view_factor += (view - s.view_factor) * (1.0 - (-elapsed / VIEW_EASE_S).exp());
        let target_myr_s = if s.unthrottled { f64::INFINITY } else { s.pace * s.pace_bias * s.view_factor };
        if s.paused {
            due = 0.0;
            thread::sleep(Duration::from_millis(15));
        } else if target_myr_s.is_infinite() {
            s.world.tick();
            s.changes.append(&mut s.world.changes);
            rate_steps += 1;
            steps_since_frame += 1;
        } else {
            // Never bank more than a few steps, so a slow frame doesn't
            // trigger a burst to catch up.
            due = (due + target_myr_s * 1e6 / dt * elapsed).min(4.0);
            if due >= 1.0 {
                s.world.tick();
                s.changes.append(&mut s.world.changes);
                due -= 1.0;
                rate_steps += 1;
                steps_since_frame += 1;
            } else {
                thread::sleep(Duration::from_millis(2));
            }
        }
        if s.world.time_yr > time_before {
            let notes;
            let dt_myr = (s.world.time_yr - time_before) / 1e6;
            (s.income_myr, notes) = credit(&mut s.world, &s.rules, dt_myr);
            s.pace_target = life_pace(&s.world, &s.rules);
            publish_tool_prices(&s.world, &s.rules, s.brush_km, &mailbox);
            for n in notes {
                s.notify(n);
            }
        }
        if let Some(e) = s.rules.take_runtime_error() {
            refuse(&mut s.refusal, e);
        }
        // History for the fans, every quarter Myr, the last 200 Myr.
        if s.history.last().is_none_or(|p| s.world.time_yr / 1e6 - p.time_myr >= 0.25) {
            s.history.push(s.world.probe());
            let keep_from = s.world.time_yr / 1e6 - 200.0;
            if s.history.first().is_some_and(|p| p.time_myr < keep_from) {
                s.history.retain(|p| p.time_myr >= keep_from);
            }
        }
        // Forecasts: collect results; ask for a fresh one every few seconds
        // (and right after a change), one at a time.
        while let Ok((f, g, secs)) = res_rx.try_recv() {
            forecast_secs = Some(secs);
            secs_per_branch = Some(secs / f.branches.len().max(1) as f64);
            forecasting = false;
            if g == s.generation {
                s.forecast = Some(f);
            }
        }
        if dirty {
            last_request = Instant::now() - Duration::from_secs(60);
        }
        if !forecasting && !s.paused && !no_forecast && last_request.elapsed() >= FORECAST_EVERY {
            forecast_seed = forecast_seed.wrapping_add(0x9e37_79b9);
            let mut fp = fparams.clone();
            fp.branches = fparams.branches_at(steps_per_sec * dt / 1e6, secs_per_branch);
            if req_tx.send((s.world.clone(), fp, forecast_seed, s.generation)).is_ok() {
                forecasting = true;
                last_request = Instant::now();
            }
        }
        if rate_clock.elapsed() >= Duration::from_secs(1) {
            steps_per_sec = rate_steps as f64 / rate_clock.elapsed().as_secs_f64();
            (rate_clock, rate_steps) = (Instant::now(), 0);
        }
        if dirty || last_publish.elapsed() >= Duration::from_millis(100) {
            last_publish = Instant::now();
            // At slow speeds most frames hold no step: keep the last costs.
            if steps_since_frame > 0 {
                step_ms = sim::world::Timings::per_step(&s.world.timings, &last_timings, steps_since_frame);
                (last_timings, steps_since_frame) = (s.world.timings, 0);
            }
            let frame = s.build_frame(dt, steps_per_sec, target_myr_s, step_ms, forecasting, forecast_secs, &fparams, &mailbox);
            *out.lock().expect("frame lock") = Some(frame);
        }
        if mailbox.has_companion() && (dirty || last_companion.elapsed() >= Duration::from_secs(1)) {
            last_companion = Instant::now();
            mailbox.publish_companion_state(companion::build_state_dto(&s.world, &s.sim_meta(target_myr_s)));
        }
    }
}

pub(crate) fn life_data(world: &World) -> ui::LifeData {
    let life = &world.life;
    let t = life.totals;
    ui::LifeData {
        start: world.params.evolution.biosphere.clone(),
        alive: t.alive,
        ever: life.tree.len(),
        biomass: t.biomass,
        land: t.land_biomass,
        discovered: t.discovered,
        traits: life.table().len(),
        o2_bar: world.params.climate.o2_bar.get(),
        ch4_ppm: world.params.climate.ch4_ppm(),
        top: life
            .lineages
            .iter()
            .max_by(|a, b| a.biomass.total_cmp(&b.biomass))
            .map(|l| life.describe(l)),
        events: life.events.iter().rev().take(9).rev().map(|e| (e.time_myr, e.kind, e.text.clone(), e.node)).collect(),
        tree_rows: 0,
        tree_clades: false,
        era: life.current_era().name,
        milestones: crate::ui::lore::milestones(world),
        milestone_odds: Vec::new(),
    }
}
