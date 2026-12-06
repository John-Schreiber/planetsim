//! The player's hand on the planet: aimed events and brushes.
//!
//! Every tool has its own key (bound in `assets/controls.toml`), and one
//! tool at a time is also on the right mouse button (the next-tool key, with
//! Shift going back, chooses it; the TOOL panel shows it):
//!
//! - impact at the cursor (10 km asteroid, Chicxulub-class; Shift: a comet)
//! - meteor shower: a scatter of small impacts around the cursor
//! - raise the ground under the cursor while held (Shift: lower it)
//! - start a mantle plume (hotspot) under the cursor
//! - cull: thin out life under the cursor while held
//! - set the land under the brush alight: plants burn where the air holds
//!   enough oxygen and the country is dry enough
//! - carry life: pick up the species most abundant under the cursor, then
//!   the same key plants it somewhere else (Shift puts it down); the place
//!   decides whether it takes
//! - brush size smaller and larger
//!
//! With the cursor off the globe, an impact strikes a random place. The simulation
//! does the physics (craters, ejecta, water, dust, isostasy, growth and
//! starvation); this module aims, sends the commands, and animates the
//! moment on the globe: the bolide falls in for `FALL_S`, then a flash, a
//! shockwave racing out, and melt glowing in the crater (drawn by the globe
//! shader from `GlobeUniform::impacts`). The landform itself arrives
//! through the viewer's smoothed playback (`smooth.rs`), about when the
//! flash fades.

use bevy::prelude::*;

use crate::render::effects::{GlobeMaterial, IMPACT_SLOTS};
use crate::sim_bridge::mailbox::SimMailbox;
use crate::input::pick::{CursorHit, to_sim};
use crate::sim_bridge::simthread::{Command, Link};

/// Seconds the bolide takes to fall in before it strikes.
pub(crate) const FALL_S: f32 = 0.9;
/// How long a strike's animation lasts after it lands, s.
const AFTERGLOW_S: f32 = 14.0;
/// Planet radius the effects are scaled to, km.
const RADIUS_KM: f32 = 6371.0;
/// Final crater diameter per impactor diameter (sim default, for sizing the
/// animation only).
const CRATER_RATIO: f32 = 15.0;
/// Height the brush adds per second at its centre, m.
const BRUSH_RATE_M_S: f64 = 1500.0;
/// Impactor size for I and the impact/comet tools, km: Chicxulub-class, a
/// mass extinction but not the end of complex life (50 km would be).
const IMPACT_KM: f64 = 10.0;
/// Strength of a player's mantle plume.
const PLUME_STRENGTH: f64 = 1.5;

/// Default brush radius, km.
pub(crate) const DEFAULT_BRUSH_KM: f32 = 500.0;
/// Share of life the cull brush removes per second at its centre.
const CULL_PER_S: f64 = 0.8;

/// The tools, in the order Q steps through them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tool {
    Impact,
    Comet,
    Shower,
    Raise,
    Lower,
    Plume,
    Cull,
    Ignite,
    Carry,
}

impl Tool {
    pub(crate) const ALL: [Tool; 9] = [Tool::Impact, Tool::Comet, Tool::Shower, Tool::Raise, Tool::Lower, Tool::Plume, Tool::Cull, Tool::Ignite, Tool::Carry];

    pub(crate) fn index(self) -> usize {
        Tool::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Tool::Impact => "impact",
            Tool::Comet => "comet",
            Tool::Shower => "meteor shower",
            Tool::Raise => "raise ground",
            Tool::Lower => "lower ground",
            Tool::Plume => "mantle plume",
            Tool::Cull => "cull life",
            Tool::Ignite => "wildfire",
            Tool::Carry => "carry life",
        }
    }

    /// Canonical `rules::Action` key for this tool. Single source of truth used
    /// by both UI price previews and sim-thread charging.
    pub(crate) fn kind_key(self) -> &'static str {
        match self {
            Tool::Impact => "impact",
            Tool::Comet => "comet",
            Tool::Shower => "shower",
            Tool::Raise => "raise",
            Tool::Lower => "lower",
            Tool::Plume => "plume",
            Tool::Cull => "cull",
            Tool::Ignite => "ignite",
            Tool::Carry => "carry",
        }
    }

    /// Build a `rules::Action` for this tool with explicit parameters.
    pub(crate) fn action_for(self, size_km: f64, strength: f64) -> rules::Action {
        rules::Action { kind: self.kind_key().into(), size_km, strength, lead_myr: 0.0 }
    }

    /// The action as the rules price it at `brush_km`. Brushes are priced per
    /// second of use at full strength.
    pub(crate) fn preview_action(self, brush_km: f64) -> rules::Action {
        match self {
            Tool::Impact | Tool::Comet => self.action_for(IMPACT_KM, 0.0),
            Tool::Shower => self.action_for(brush_km, 0.0),
            Tool::Raise => self.action_for(brush_km, BRUSH_RATE_M_S),
            Tool::Lower => self.action_for(brush_km, -BRUSH_RATE_M_S),
            Tool::Plume => self.action_for(0.0, PLUME_STRENGTH),
            Tool::Cull => self.action_for(brush_km, 1.0 - (-CULL_PER_S).exp()),
            Tool::Ignite => self.action_for(brush_km, 1.0),
            Tool::Carry => self.action_for(0.0, 0.0),
        }
    }

    /// One-shot tools: refused up front (no animation) when unaffordable.
    fn one_shot(self) -> bool {
        matches!(self, Tool::Impact | Tool::Comet | Tool::Shower | Tool::Plume | Tool::Ignite)
    }

    /// Tools whose reach is the brush: they show its ring while aimed.
    fn is_brush(self) -> bool {
        matches!(self, Tool::Raise | Tool::Lower | Tool::Cull | Tool::Ignite | Tool::Shower | Tool::Carry)
    }

    /// The key action that uses this tool, and whether with Shift.
    pub(crate) fn key(self) -> (crate::input::keys::Action, bool) {
        use crate::input::keys::Action as A;
        match self {
            Tool::Impact => (A::Impact, false),
            Tool::Comet => (A::Impact, true),
            Tool::Shower => (A::Shower, false),
            Tool::Raise => (A::Raise, false),
            Tool::Lower => (A::Raise, true),
            Tool::Plume => (A::Plume, false),
            Tool::Cull => (A::Cull, false),
            Tool::Ignite => (A::Ignite, false),
            Tool::Carry => (A::Carry, false),
        }
    }

    fn step(self, by: i32) -> Tool {
        let i = Tool::ALL.iter().position(|&t| t == self).unwrap_or(0) as i32;
        Tool::ALL[(i + by).rem_euclid(Tool::ALL.len() as i32) as usize]
    }
}

/// The tool an action (with Shift or not) uses, if it is a tool's key.
/// Shift+carry drops what is carried: not a tool.
pub(crate) fn tool_for(a: crate::input::keys::Action, shift: bool) -> Option<Tool> {
    Tool::ALL.into_iter().find(|t| t.key() == (a, shift))
}

/// Ring colours the shader knows (`cursor_params.w`).
const RING_PLAIN: f32 = 0.0;
const RING_CULL: f32 = 1.0;
const RING_CARRY: f32 = 2.0;
const RING_FIRE: f32 = 3.0;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Impact,
    Plume,
}

#[derive(Clone, Copy)]
struct Effect {
    /// Bevy direction of the spot.
    dir: Vec3,
    /// When it lands (strike) or starts (plume), seconds of app time.
    at: f32,
    /// Size on the globe, planet radii (crater rim or plume head).
    radius: f32,
    comet: bool,
    kind: Kind,
}

/// A strike waiting its turn in a meteor shower.
struct Queued {
    fire_at: f32,
    dir: [f64; 3],
    diameter_km: f64,
}

#[derive(Resource)]
pub(crate) struct Interact {
    /// Brush radius, km.
    pub(crate) brush_km: f32,
    /// The tool on the right mouse button.
    pub(crate) tool: Tool,
    effects: Vec<Effect>,
    queued: Vec<Queued>,
    /// Show the brush ring until this time (after resizing or brushing).
    ring_until: f32,
    /// +1 raising, −1 lowering, 0 idle (ring colour and pulse).
    brushing: f32,
    /// Ring colour (`RING_*`).
    ring_kind: f32,
    /// Why the last action was refused, and until when to say so.
    refused: Option<(String, f32)>,
    rng: sim::rng::Rng,
}

impl Default for Interact {
    fn default() -> Self {
        Interact {
            brush_km: DEFAULT_BRUSH_KM,
            tool: Tool::Impact,
            effects: Vec::new(),
            queued: Vec::new(),
            refused: None,
            ring_until: 0.0,
            brushing: 0.0,
            ring_kind: RING_PLAIN,
            rng: sim::rng::Rng::new(0x2545_f491_4f6c_dd1d),
        }
    }
}

impl Interact {
    fn next_seed(&mut self) -> u64 {
        self.rng.next_u64()
    }

    fn random(&mut self) -> f32 {
        self.rng.f64() as f32
    }

    fn random_dir(&mut self) -> Vec3 {
        let z = 2.0 * self.random() - 1.0;
        let a = std::f32::consts::TAU * self.random();
        let r = (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(r * a.cos(), z, r * a.sin())
    }

    /// A direction offset from `around` by polar `(spread * spread_frac, angle_rad)`.
    fn scatter_at(around: Vec3, spread: f32, spread_frac: f32, angle_rad: f32) -> Vec3 {
        let t = if around.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let e = around.cross(t).normalize();
        let n = around.cross(e);
        let r = spread * spread_frac;
        (around + (e * angle_rad.cos() + n * angle_rad.sin()) * r).normalize()
    }

    fn brush_radians(&self) -> f64 {
        (self.brush_km / RADIUS_KM) as f64
    }

    fn strike(&mut self, link: &Link, now: f32, dir: Vec3, diameter_km: f64, comet: bool, paid: bool) {
        // The sim digs the crater next step; the viewer shows it a playback
        // period later, so the bolide's fall roughly covers the delay.
        let _ = link.tx.send(Command::Strike(Some(to_sim(dir)), diameter_km, comet, paid));
        let radius = 0.5 * diameter_km as f32 * CRATER_RATIO / RADIUS_KM;
        self.push(Effect { dir, at: now + FALL_S, radius, comet, kind: Kind::Impact });
    }

    /// Ask the sim thread's rules VM for a salvo around `center`.
    fn request_shower(&mut self, link: &Link, center: Vec3, free: bool) {
        let seed = self.next_seed();
        let _ = link.tx.send(Command::Shower {
            center: to_sim(center),
            brush_km: self.brush_km,
            seed,
            free,
        });
    }

    /// Queue bolides for a salvo returned by the sim thread.
    fn enqueue_salvo(&mut self, now: f32, salvo: crate::sim_bridge::mailbox::ShowerSalvo) {
        let center = crate::to_bevy(salvo.center).normalize();
        let spread = (salvo.brush_km / RADIUS_KM).max(0.03);
        for drop in salvo.drops {
            let dir = Self::scatter_at(center, spread, drop.spread_frac, drop.angle_rad);
            self.queued.push(Queued {
                fire_at: now + drop.offset_s,
                dir: to_sim(dir),
                diameter_km: drop.diameter_km as f64,
            });
        }
    }

    fn plume(&mut self, link: &Link, now: f32, h: crate::input::pick::Hit) {
        let _ = link.tx.send(Command::Plume(h.dir, PLUME_STRENGTH));
        self.push(Effect { dir: h.bevy_dir, at: now, radius: 600.0 / RADIUS_KM, comet: false, kind: Kind::Plume });
    }

    fn push(&mut self, e: Effect) {
        if self.effects.len() >= IMPACT_SLOTS {
            // Drop the oldest.
            let oldest = (0..self.effects.len()).min_by(|&a, &b| self.effects[a].at.total_cmp(&self.effects[b].at)).unwrap_or(0);
            self.effects.remove(oldest);
        }
        self.effects.push(e);
    }

    /// One frame of a tool: `start` on the frame it is pressed; brushes keep
    /// working while it is held.
    fn apply(&mut self, tool: Tool, start: bool, link: &Link, now: f32, dt: f32, at: Option<crate::input::pick::Hit>) {
        let radius_m = self.brush_km as f64 * 1000.0;
        match tool {
            Tool::Impact | Tool::Comet if start => {
                let dir = at.map(|h| h.bevy_dir).unwrap_or_else(|| self.random_dir());
                self.strike(link, now, dir, IMPACT_KM, tool == Tool::Comet, false);
            }
            Tool::Shower if start => {
                let center = at.map(|h| h.bevy_dir).unwrap_or_else(|| self.random_dir());
                self.request_shower(link, center, false);
            }
            Tool::Raise | Tool::Lower => {
                self.ring_until = now + 0.6;
                if let Some(h) = at {
                    let sign = if tool == Tool::Raise { 1.0 } else { -1.0 };
                    self.brushing = sign as f32;
                    let _ = link.tx.send(Command::Reshape(h.dir, radius_m, sign * BRUSH_RATE_M_S * dt as f64));
                }
            }
            Tool::Plume if start => {
                if let Some(h) = at {
                    self.plume(link, now, h);
                }
            }
            Tool::Cull => {
                self.ring_until = now + 0.6;
                self.ring_kind = RING_CULL;
                if let Some(h) = at {
                    self.brushing = 1.0;
                    let share = 1.0 - (-CULL_PER_S * dt as f64).exp();
                    let _ = link.tx.send(Command::Cull(h.dir, self.brush_radians(), share));
                }
            }
            Tool::Ignite if start => {
                self.ring_until = now + 1.0;
                self.ring_kind = RING_FIRE;
                if let Some(h) = at {
                    let _ = link.tx.send(Command::Ignite(h.dir, self.brush_radians()));
                }
            }
            Tool::Carry if start => {
                self.ring_until = now + 1.0;
                self.ring_kind = RING_CARRY;
                if let Some(h) = at {
                    let _ = link.tx.send(Command::Carry(h.dir, self.brush_radians()));
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn interact_controls(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    time: Res<Time>,
    link: Res<Link>,
    mailbox: Res<SimMailbox>,
    hit: Res<CursorHit>,
    latest: Res<crate::ui::Latest>,
    mut state: ResMut<Interact>,
) {
    let now = time.elapsed_secs();
    let credits = latest.0.as_ref().map_or(f64::INFINITY, |f| f.credits);
    let dt = time.delta_secs().min(0.1);
    use crate::input::keys::{Action as A, held, just};
    let shift = crate::input::keys::shift(&keys);
    let at = hit.0;
    state.brushing = 0.0;
    state.ring_kind = RING_PLAIN;

    // Next tool (Shift: back): the tool on the right mouse button.
    if just(A::NextTool, &keys) {
        state.tool = state.tool.step(if shift { -1 } else { 1 });
        state.ring_until = now + 1.5;
    }
    // Each tool's own key.
    let mut uses: Vec<(Tool, bool)> = Vec::new();
    if just(A::Impact, &keys) {
        uses.push((if shift { Tool::Comet } else { Tool::Impact }, true));
    }
    if just(A::Shower, &keys) {
        uses.push((Tool::Shower, true));
    }
    if held(A::Raise, &keys) {
        uses.push((if shift { Tool::Lower } else { Tool::Raise }, just(A::Raise, &keys)));
    }
    if just(A::Plume, &keys) {
        uses.push((Tool::Plume, true));
    }
    if held(A::Cull, &keys) {
        uses.push((Tool::Cull, just(A::Cull, &keys)));
    }
    if just(A::Ignite, &keys) {
        uses.push((Tool::Ignite, true));
    }
    if just(A::Carry, &keys) {
        if shift {
            let _ = link.tx.send(Command::Drop);
        } else {
            uses.push((Tool::Carry, true));
        }
    }
    // From the menu bar, a tool goes on the right mouse button: the
    // pointer is on the menu, not the globe.
    for (tool, _) in uses.drain(..).filter(|_| crate::input::keys::from_menu_any()) {
        state.tool = tool;
        state.ring_until = now + 1.5;
    }
    // Right mouse: the selected tool.
    if buttons.pressed(MouseButton::Right) {
        uses.push((state.tool, buttons.just_pressed(MouseButton::Right)));
    }
    for (tool, start) in uses {
        // One-shot tools are refused here when the player can't pay, so no
        // bolide falls for an impact that won't happen (the sim thread
        // charges and has the last word).
        if start && tool.one_shot() {
            let refusal = match mailbox.tool_price(tool) {
                rules::CostResult::Forbidden(Some(why)) => Some(format!("{}: {why}", tool.name())),
                rules::CostResult::Forbidden(None) => Some(format!("{}: not allowed by the rules", tool.name())),
                rules::CostResult::Allowed(c) if c > credits => Some(format!("{} costs {c:.0}; you have {credits:.0}", tool.name())),
                rules::CostResult::Allowed(_) => None,
            };
            if let Some(m) = refusal {
                state.refused = Some((m, now + 3.0));
                continue;
            }
        }
        state.apply(tool, start, &link, now, dt, at);
    }
    for salvo in mailbox.take_showers() {
        state.enqueue_salvo(now, salvo);
    }
    // A brush tool on the mouse keeps its ring up while aiming.
    if state.tool.is_brush() && at.is_some() {
        state.ring_until = state.ring_until.max(now + 0.05);
        if state.ring_kind == RING_PLAIN {
            state.ring_kind = match state.tool {
                Tool::Cull => RING_CULL,
                Tool::Ignite => RING_FIRE,
                Tool::Carry => RING_CARRY,
                _ => RING_PLAIN,
            };
        }
    }

    let due: Vec<Queued> = {
        let (due, wait) = std::mem::take(&mut state.queued).into_iter().partition(|q| q.fire_at <= now);
        state.queued = wait;
        due
    };
    for q in due {
        let dir = crate::to_bevy(q.dir);
        state.strike(&link, now, dir, q.diameter_km, false, true);
    }

    // , and .: brush size.
    let mut brush_changed = false;
    if just(A::BrushSmaller, &keys) {
        state.brush_km = (state.brush_km / 1.25).max(100.0);
        state.ring_until = now + 1.5;
        brush_changed = true;
    }
    if just(A::BrushLarger, &keys) {
        state.brush_km = (state.brush_km * 1.25).min(3000.0);
        state.ring_until = now + 1.5;
        brush_changed = true;
    }
    if brush_changed {
        let _ = link.tx.send(Command::BrushKm(state.brush_km));
    }

    state.effects.retain(|e| now - e.at < AFTERGLOW_S);
}

/// The bolides falling in: a bright head and a fading trail along the
/// entry path, which comes in at a slant.
pub(crate) fn draw_bolides(state: Res<Interact>, time: Res<Time>, map: Res<crate::input::mapview::MapView>, mut gizmos: Gizmos) {
    // On the flat map the ground glow under the bolide stands in for it.
    if map.t > 0.1 {
        return;
    }
    let now = time.elapsed_secs();
    for e in &state.effects {
        if e.kind != Kind::Impact {
            continue;
        }
        let left = e.at - now;
        if !(0.0..=FALL_S).contains(&left) {
            continue;
        }
        let t = left / FALL_S; // 1 → 0 as it falls
        let side = e.dir.cross(if e.dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X }).normalize();
        // Entry at ~45°: along a slant line ending at the spot.
        let path = |s: f32| e.dir * (1.0 + 0.5 * s) + side * 0.5 * s;
        let head = path(t);
        let tail = path((t + 0.35).min(1.6));
        let color = if e.comet { Color::linear_rgb(1.2, 1.8, 3.0) } else { Color::linear_rgb(4.0, 2.4, 1.0) };
        gizmos.line_gradient(head, tail, color, color.with_alpha(0.0));
        gizmos.sphere(Isometry3d::from_translation(head), 0.004 + 0.003 * (1.0 - t), color);
    }
}

/// Hand the active effects and brush ring to the globe shader.
pub(crate) fn update_shader(
    state: Res<Interact>,
    hit: Res<CursorHit>,
    time: Res<Time>,
    mut materials: ResMut<Assets<GlobeMaterial>>,
) {
    let now = time.elapsed_secs();
    let mut impacts = [Vec4::new(0.0, 1.0, 0.0, -1.0e4); IMPACT_SLOTS];
    let mut info = [Vec4::ZERO; IMPACT_SLOTS];
    for (k, e) in state.effects.iter().take(IMPACT_SLOTS).enumerate() {
        impacts[k] = e.dir.extend(now - e.at);
        info[k] = Vec4::new(e.radius, if e.comet { 1.0 } else { 0.0 }, if e.kind == Kind::Plume { 1.0 } else { 0.0 }, 0.0);
    }
    let ring = (state.ring_until - now).clamp(0.0, 0.3) / 0.3;
    let cursor = match hit.0 {
        Some(h) if ring > 0.0 => h.bevy_dir.extend(state.brush_km / RADIUS_KM),
        _ => Vec4::ZERO,
    };
    for (_, m) in materials.iter_mut() {
        m.data.impacts = impacts;
        m.data.impact_info = info;
        m.data.cursor = cursor;
        m.data.cursor_params = Vec4::new(ring, state.brushing, now, state.ring_kind);
    }
}

/// `PLANETSIM_DEMO=1`: try every tool at the middle of the screen on a
/// script and save screenshots to `out/demo-*.png`, so the effects can be
/// checked without a mouse. The steps are (time s, what):
const DEMO: &[(f32, &str)] = &[
    (8.0, "impact"),
    (8.4, "shot"),
    (8.9, "shot"),
    (9.3, "shot"),
    (10.5, "shot"),
    (14.0, "shot"),
    (20.0, "raise"),
    (21.0, "shot"),
    (23.0, "shower"),
    (24.5, "shot"),
    (28.0, "plume"),
    (30.0, "shot"),
    (36.0, "shot"),
    (37.0, "life"),
    (39.0, "shot"),
    (39.5, "cull"),
    (42.0, "shot"),
    (43.0, "pick"),
    (44.0, "plant"),
    (45.0, "shot"),
    (52.0, "shot"),
    (53.0, "inspect"),
    (54.5, "shot"),
    (55.0, "guide"),
    (57.0, "shot"),
    (57.05, "range"),
    (57.4, "shot"),
    (57.45, "species"),
    (57.75, "search"),
    (57.95, "shot"),
    (58.0, "zoom"),
    (62.0, "focus"),
    (66.0, "shot"),
    (78.0, "shot"),
    (79.0, "clades"),
    (92.0, "shot"),
];

/// `PLANETSIM_DEMO=ui`: the panels (status line, telemetry strip, knobs
/// panel, forecast fans), with a place inspected.
const UI_DEMO: &[(f32, &str)] = &[
    (8.0, "inspect"),
    (10.0, "shot"),
    (10.1, "knobs"),
    (10.2, "fans"),
    (10.3, "small-knobs"),
    (12.0, "shot"),
];

/// `PLANETSIM_DEMO=focus`: only the focus patch, shot close and low.
const FOCUS_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (6.0, "zoom"),
    (7.5, "uninspect"),
    (7.6, "bare"),
    (8.6, "shot"),
    (9.0, "focus"),
    (14.0, "shot"),
    (24.0, "shot"),
    (25.0, "low"),
    (30.0, "shot"),
    (36.0, "shot"),
];

/// `PLANETSIM_DEMO=coast`: a steep shore (as `PLANETSIM_DEMO_SITE=coast`),
/// patch and all, shot low over a minute while the land and sea move, to
/// see the coast change (DESIGN 28, rough coasts).
const COAST_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (5.5, "zoom"),
    (5.6, "alt=0.03"),
    (5.7, "look=-0.45"),
    (5.8, "uninspect"),
    (5.9, "bare"),
    (9.0, "shot"),
    (9.1, "alt=0.006"),
    (12.0, "shot"),
    (12.5, "focus"),
    (18.0, "shot"),
    (20.0, "alt=0.0045"),
    (26.0, "shot"),
    (34.0, "shot"),
    (42.0, "shot"),
    (50.0, "shot"),
    (60.0, "shot"),
];

/// `PLANETSIM_DEMO=descend`: the most rugged land, shot at a ladder of
/// camera heights (globe radii) on the way down, to compare the look
/// through the close-up range.
const DESCEND_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (5.1, "uninspect"),
    (5.2, "bare"),
    (5.25, "zoom"),
    (5.3, "alt=0.04"),
    (9.0, "shot"),
    (9.1, "alt=0.02"),
    (13.0, "shot"),
    (13.1, "alt=0.012"),
    (17.0, "shot"),
    (24.0, "shot"),
    (24.1, "alt=0.008"),
    (28.0, "shot"),
    (28.1, "alt=0.006"),
    (32.0, "shot"),
    (32.1, "alt=0.004"),
    (36.0, "shot"),
    (44.0, "shot"),
];

#[allow(clippy::too_many_arguments)]
/// `PLANETSIM_DEMO=fire`: the most fire-prone land at midnight, from afar
/// and closer.
const FIRE_DEMO: &[(f32, &str)] = &[
    (6.0, "bare"),
    (6.1, "fire"),
    (10.0, "shot"),
    (11.0, "closer"),
    (16.0, "shot"),
    (17.0, "ignite"),
    (19.0, "shot"),
    (26.0, "shot"),
];

/// Note where fire is fiercest, only when the fire demo runs.
pub(crate) fn note_fire(world: &sim::World, fire: &[f32], mailbox: &SimMailbox) {
    if crate::util::config::AppConfig::get().demo_name() != Some("fire") {
        return;
    }
    if let Some(i) = (0..fire.len()).max_by(|&a, &b| fire[a].total_cmp(&fire[b])) {
        mailbox.set_fire_peak(world.mesh.pos[i]);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn demo(
    mut commands: Commands,
    time: Res<Time>,
    link: Res<Link>,
    mailbox: Res<SimMailbox>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    globe: Res<crate::render::globe::Globe>,
    map: Res<crate::input::mapview::MapView>,
    mut orbit: ResMut<crate::input::camera::Orbit>,
    mut day: ResMut<crate::input::camera::DayNight>,
    mut ui_state: ResMut<crate::ui::UiState>,
    mut state: ResMut<Interact>,
    mut step: Local<usize>,
    mut shots: Local<u32>,
    mut inspected: Local<Option<Vec3>>,
) {
    let cfg = crate::util::config::AppConfig::get();
    if !cfg.is_demo() {
        return;
    }
    let now = time.elapsed_secs();
    let (Ok(window), Ok((cam, tf))) = (window.single(), camera.single()) else { return };
    let Some(h) = crate::input::pick::screen_center(window, cam, tf, &globe, &map) else { return };
    // Keep the brush ring up through the raise step.
    let script = match cfg.demo_name() {
        Some("focus") => FOCUS_DEMO,
        Some("fire") => FIRE_DEMO,
        Some("descend") => DESCEND_DEMO,
        Some("coast") => COAST_DEMO,
        Some("ui") => UI_DEMO,
        _ => DEMO,
    };
    while let Some(&(at, what)) = script.get(*step) {
        if now < at {
            break;
        }
        *step += 1;
        match what {
            "impact" => state.strike(&link, now, h.bevy_dir, IMPACT_KM, false, false),
            "raise" => {
                state.ring_until = now + 2.0;
                state.brushing = 1.0;
                let _ = link.tx.send(Command::Reshape(h.dir, state.brush_km as f64 * 1000.0, 3000.0));
            }
            "shower" => state.request_shower(&link, h.bevy_dir, true),
            "plume" => state.plume(&link, now, h),
            "life" => {
                let _ = link.tx.send(Command::Layer(sim::render::Layer::Life));
            }
            "cull" => {
                let _ = link.tx.send(Command::Cull(h.dir, state.brush_radians() * 2.0, 0.95));
            }
            "inspect" => {
                *inspected = Some(h.bevy_dir);
                let _ = link.tx.send(Command::Inspect(Some(h.dir)));
            }
            "clades" => {
                ui_state.tree = true;
                let _ = link.tx.send(Command::ShowTree(true));
                let _ = link.tx.send(Command::TreeClades(!cfg.demo_rows));
            }
            "zoom" => {
                // Down near the ground, so the focus patch is worth seeing.
                orbit.spin = false;
                orbit.target_altitude = 0.006;
                // Over the place inspected earlier (land, with life).
                if let Some(d) = *inspected {
                    orbit.pitch = d.y.clamp(-1.0, 1.0).asin();
                    orbit.yaw = d.x.atan2(d.z);
                }
                // Lit from over the shoulder, whatever the hour there.
                day.on = false;
                let _ = link.tx.send(Command::Layer(sim::render::Layer::Terrain));
                mailbox.clear_guide();
            }
            "rugged" => {
                // The highest land: mountains, where detail shows best.
                let t = &globe.topology;
                let sea = globe.sea_level;
                // PLANETSIM_DEMO_SITE=tropics: the highest land within 25°
                // of the equator, mostly below the snow, to see rock colours.
                let tropics = cfg.demo_site.as_deref() == Some("tropics");
                let warm = |i: usize| !tropics || crate::to_bevy(t.pos[i]).normalize().y.abs() < 0.42;
                // PLANETSIM_DEMO_SITE=coast: a low shore cell (land with sea
                // beside it) under the highest land, to see the coast.
                let coast = cfg.demo_site.as_deref() == Some("coast") || cfg.demo_name() == Some("coast");
                let e = &globe.elevation;
                let n = t.len().min(e.len());
                let score = |i: usize| -> f32 {
                    if !coast {
                        return e[i];
                    }
                    let nb = t.neighbors(i);
                    // A low shore (within 300 m of the sea), backed by hills.
                    if e[i] > sea + 300.0 || !nb.iter().any(|&j| (j as usize) < n && e[j as usize] < sea) {
                        return f32::MIN;
                    }
                    nb.iter().filter(|&&j| (j as usize) < n).map(|&j| e[j as usize]).fold(e[i], f32::max)
                };
                let best = (0..n).filter(|&i| e[i] > sea && warm(i)).max_by(|&a, &b| score(a).total_cmp(&score(b)));
                if let Some(i) = best {
                    *inspected = Some(crate::to_bevy(t.pos[i]).normalize());
                }
            }
            "bare" => {
                // No panels over the shot (they fill a small window).
                ui_state.help = false;
                commands.queue(|w: &mut World| {
                    let mut q = w.query_filtered::<&mut Node, With<crate::ui::windows::Win>>();
                    for mut n in q.iter_mut(w) {
                        n.display = Display::None;
                    }
                });
            }
            "fire" => {
                // Face the fiercest fire, with the sun behind the planet,
                // and hold the hour still.
                if let Some(p) = mailbox.fire_peak() {
                    let d = crate::to_bevy(p).normalize();
                    orbit.spin = false;
                    orbit.pitch = d.y.clamp(-1.0, 1.0).asin();
                    orbit.yaw = d.x.atan2(d.z);
                    orbit.target_altitude = 0.8;
                    day.on = true;
                    day.season = 0.0;
                    day.day_seconds = 1e9;
                    day.hour_angle = (p[1].atan2(p[0]) as f32 + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU);
                }
            }
            "ignite" => {
                // Beside the fiercest fire (on land, unlike the screen
                // centre, which may be sea).
                let at = mailbox.fire_peak().unwrap_or(h.dir);
                let _ = link.tx.send(Command::Ignite(at, state.brush_radians() * 2.0));
            }
            "closer" => {
                orbit.target_altitude = 0.15;
            }
            "uninspect" => {
                let _ = link.tx.send(Command::Inspect(None));
            }
            _ if what.starts_with("look=") => {
                orbit.look_pitch = what[5..].parse().unwrap_or(orbit.look_pitch);
            }
            _ if what.starts_with("alt=") => {
                orbit.spin = false;
                orbit.target_altitude = what[4..].parse().unwrap_or(orbit.target_altitude);
            }
            "low" => {
                // As low as the camera goes, to see the patch's detail.
                orbit.target_altitude = crate::input::camera::MIN_ALTITUDE;
            }
            "focus" => {
                // Where the camera looks, as the real trigger does.
                let _ = link.tx.send(Command::FocusPatch(Some(crate::render::patchview::Focus::at(h.dir, &globe))));
            }
            "knobs" => ui_state.knobs = true,
            "small-knobs" => commands.queue(|w: &mut World| {
                // As if the player dragged its grip: a short window that scrolls.
                let mut q = w.query::<&mut crate::ui::windows::Win>();
                for mut win in q.iter_mut(w) {
                    if win.key == "knobs" {
                        win.resize_to(Some(Vec2::new(460.0, 180.0)));
                    }
                }
            }),
            "fans" => commands.queue(|w: &mut World| w.resource_mut::<crate::ui::ForecastFans>().0 = true),
            "species" => {
                let _ = link.tx.send(Command::Page(sim_lore::encyclopedia::Topic::Species));
            }
            "range" => {
                let lead = mailbox.inspected().and_then(|p| p.species.first().map(|s| s.0));
                let _ = link.tx.send(Command::ShowRange(lead));
            }
            "search" => {
                commands.queue(|w: &mut World| {
                    let mut q = w.query_filtered::<&mut crate::ui::text_input::TextInput, With<crate::ui::search::SearchBox>>();
                    if let Some(mut inp) = q.iter_mut(w).next() {
                        inp.text = "rhiz".into();
                        inp.focused = true;
                        inp.changed = true;
                    }
                });
            }
            "guide" => {
                let lead = mailbox.inspected().and_then(|p| p.species.first().map(|s| s.0));
                if let Some(node) = lead {
                    let _ = link.tx.send(Command::FieldGuide(node));
                }
            }
            "pick" => {
                let _ = link.tx.send(Command::Carry(h.dir, state.brush_radians()));
            }
            "plant" => {
                // Somewhere else: a stretch east of the centre.
                let there = Quat::from_rotation_y(1.0) * h.bevy_dir;
                let _ = link.tx.send(Command::Carry(to_sim(there), state.brush_radians() * 2.0));
            }
            _ => {
                if let Some(f) = crate::render::patchview::SHOWN.lock().ok().as_deref().and_then(|f| f.as_ref()) {
                    let c = crate::to_bevy(f.center).normalize();
                    eprintln!(
                        "demo: patch {:.1} Myr, {:.2}° from the screen centre, h {:.0}..{:.0} m, altitude {:.4}",
                        f.myr,
                        c.angle_between(h.bevy_dir).to_degrees(),
                        f.surface.mesh_h.iter().cloned().fold(f32::MAX, f32::min),
                        f.surface.mesh_h.iter().cloned().fold(f32::MIN, f32::max),
                        orbit.altitude
                    );
                }
                let path = crate::sim_bridge::simthread::repo_dir("out").join(format!("demo-{:02}-{:.1}s.png", *shots, now));
                *shots += 1;
                commands
                    .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                    .observe(bevy::render::view::screenshot::save_to_disk(path));
            }
        }
    }
    if *step >= script.len() && now > script[script.len() - 1].0 + 2.0 {
        std::process::exit(0);
    }
}

// ------------------------------------------------------------- tool panel

#[derive(Component)]
pub(crate) struct ToolText;

/// A small panel, bottom left: the tool on the right mouse button, the
/// brush size, and the species being carried.
pub(crate) fn spawn_tool_panel(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{bright, fg, line};
    commands
        .spawn(({
            use crate::ui::windows::Dock;
            let (dock, order) = crate::ui::windows::beside_strip((Dock::Left, 0), (Dock::BottomLeft, 0));
            crate::ui::windows::Win::new("tool", dock, order).listed("tool")
        }, Node::default()))
        .with_children(|root| {
            root.spawn(crate::ui::widgets::panel_bundle(None))
            .with_children(|p| {
                crate::ui::windows::title_bar(
                    p,
                    "TOOL",
                    fonts.bold(12.0),
                    bright(),
                );
                // The palette: a row per tool, the one on right-click lit.
                let f = fonts.regular(13.0);
                for tool in Tool::ALL {
                    let (a, shift) = tool.key();
                    let k = crate::input::keys::key_label(a);
                    let k = if shift && !k.is_empty() { format!("Shift+{k}") } else { k };
                    p.spawn((
                        PaletteRow(tool),
                        bevy::picking::hover::Hovered::default(),
                        Node {
                            flex_direction: FlexDirection::Row,
                            justify_content: JustifyContent::SpaceBetween,
                            column_gap: Val::Px(18.0),
                            padding: UiRect::axes(Val::Px(6.0), Val::Px(1.0)),
                            ..default()
                        },
                        BackgroundColor(Color::NONE),
                    ))
                    .with_children(|r| {
                        r.spawn((Text::new(tool.name()), f.clone(), TextColor(fg())));
                        r.spawn((Text::new(k), f.clone(), TextColor(crate::ui::dim())));
                    })
                    .observe(move |mut ev: On<bevy::picking::events::PointerClick>, mut state: ResMut<Interact>, time: Res<Time>| {
                        ev.propagate(false);
                        state.tool = tool;
                        state.ring_until = time.elapsed_secs() + 1.5;
                    });
                }
                p.spawn((Node { height: Val::Px(1.0), margin: UiRect::vertical(Val::Px(2.0)), ..default() }, BackgroundColor(line())));
                p.spawn((ToolText, Text::new(""), f, TextColor(fg())));
            });
        });
}

/// What `tool` costs now, and per what ("" once, "/s" for a brush held down).
pub(crate) fn tool_cost(tool: Tool, mailbox: &SimMailbox) -> (rules::CostResult, &'static str) {
    let per = if matches!(tool, Tool::Raise | Tool::Lower | Tool::Cull) { "/s" } else { "" };
    (mailbox.tool_price(tool), per)
}

/// A row of the tool palette.
#[derive(Component)]
pub(crate) struct PaletteRow(Tool);

pub(crate) fn update_tool_panel(
    time: Res<Time>,
    state: Res<Interact>,
    mailbox: Res<SimMailbox>,
    mut text: Query<&mut Text, With<ToolText>>,
    mut rows: Query<(&PaletteRow, &bevy::picking::hover::Hovered, &mut BackgroundColor)>,
) {
    let (lit, hover) = (crate::ui::line(), crate::ui::line().with_alpha(0.4));
    for (row, h, mut bg) in &mut rows {
        let want = if row.0 == state.tool { lit } else if h.get() { hover } else { Color::NONE };
        if bg.0 != want {
            bg.0 = want;
        }
    }
    let Ok(mut text) = text.single_mut() else { return };
    let carrying = mailbox.carrying();
    use crate::input::keys::{Action as A, key_label};
    let mut s = format!(
        "right-click: {} ({} next)\nbrush {:>5.0} km    {} {} size",
        state.tool.name(),
        key_label(A::NextTool),
        state.brush_km,
        key_label(A::BrushSmaller),
        key_label(A::BrushLarger)
    );
    s += &match tool_cost(state.tool, &mailbox) {
        (rules::CostResult::Allowed(c), per) => format!("\ncost  {c:>5.0}{per} credits"),
        (rules::CostResult::Forbidden(Some(why)), _) => format!("\nnot allowed ({why})"),
        (rules::CostResult::Forbidden(None), _) => "\nnot allowed by the rules".into(),
    };
    if let Some((m, until)) = &state.refused
        && time.elapsed_secs() < *until
    {
        s += &format!("\n{m}");
    }
    if let Some(p) = crate::render::patchview::status() {
        s += &format!("\n{p}");
    }
    if let Some(name) = carrying {
        let j = key_label(A::Carry);
        s += &format!("\ncarrying {name}\n  {j} plants it · Shift+{j} puts it down");
    }
    if text.0 != s {
        text.0 = s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_unique_index_and_action_key() {
        let mut keys = std::collections::HashSet::new();
        for (i, &tool) in Tool::ALL.iter().enumerate() {
            assert_eq!(tool.index(), i);
            let a = tool.preview_action(DEFAULT_BRUSH_KM as f64);
            assert_eq!(a.kind, tool.kind_key());
            assert!(keys.insert(a.kind), "duplicate action key for {tool:?}");
        }
        assert_eq!(keys.len(), Tool::ALL.len());
    }
}
