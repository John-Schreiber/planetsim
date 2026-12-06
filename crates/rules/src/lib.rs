//! The game layer's rules, written in Luau (`rules/*.luau` at the repo
//! root) and hot-reloadable: what the biosphere pays per Myr, what a
//! milestone is worth, what each player action costs, how fast time runs,
//! and how each world's own traits, bodies, and meteor showers are shaped.
//!
//! The rules see plain numbers (`World`, `Action`), not the simulation, so
//! they can't change it: they only price and pace. The ledger they feed
//! lives with the world (`sim::game::Ledger`), so it is saved and replayed
//! with it.
//!
//! The files fill one global table, `rules` (files starting with `_` load
//! first so shared helpers in `_util.luau` are ready for all other scripts):
//!
//! ```lua
//! rules.income = function(w) return 10 * w.biomass end   -- credits per Myr
//! rules.bonus = function(m) return 50 end                -- per milestone
//! rules.pace = function(w, mode) return 2.0 end          -- Myr per second
//! rules.cost = { impact = function(a) return 40 * a.size_km end }
//! -- A cost function also gets the world, and may forbid with a reason:
//! rules.cost.ignite = function(a, w)
//!     if w.o2_bar < 0.15 then return nil, "needs oxygen >= 0.15 bar" end
//!     return 60
//! end
//! ```

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mlua::{Function, Lua, LuaSerdeExt, MultiValue, Table, Value};

/// What the rules see of the world when they set income, prices, or pace.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct World {
    /// Simulated time, Myr.
    pub myr: f64,
    /// Total biomass (the sim's index, about 1 for a lush planet).
    pub biomass: f64,
    /// Living lineages.
    pub alive: f64,
    /// Living many-celled lineages.
    pub complex: f64,
    /// Mean surface temperature, °C.
    pub temperature_c: f64,
    /// Oxygen, bar (Earth today: 0.21).
    pub o2_bar: f64,
    /// Carbon dioxide, ppm (Earth before industry: 280).
    pub co2_ppm: f64,
    /// Biomass on land (same index as `biomass`).
    pub land_biomass: f64,
    /// Wildfire activity, 0–1: the land-area mean (a lush, dry, oxygenated
    /// planet reads about 0.3–0.5).
    pub fire: f64,
    /// Tool users (same index as `biomass`).
    pub tool_users: f64,
    /// Share of biomass with oxygenic photosynthesis (0–1).
    pub oxygenic_share: f64,
    /// Share of biomass that is multicellular (0–1).
    pub multicellular_share: f64,
    /// Share of biomass with flight (0–1).
    pub flight_share: f64,
    /// Share of biomass living on land (0–1).
    pub land_share: f64,
    /// Share of biomass using tools (0–1).
    pub tool_user_share: f64,
    /// Keys of milestones already reached on this world.
    pub reached_milestones: Vec<String>,
}

/// An action the player asks for, for pricing.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Action {
    /// Tool name: "impact", "comet", "shower", "raise", "lower", "plume",
    /// "cull", "carry", "ignite".
    pub kind: String,
    /// Body or brush size, km.
    pub size_km: f64,
    /// Strength (brush height in m, plume strength, cull share).
    pub strength: f64,
    /// How far ahead the action is ordered, Myr (0 = now).
    pub lead_myr: f64,
}

/// Result of pricing an action (`rules.cost.<kind>(a, w)`).
#[derive(Clone, Debug, PartialEq)]
pub enum CostResult {
    /// The action is allowed and costs this many credits (>= 0).
    Allowed(f64),
    /// The rules forbid the action (returned `nil`), with an optional reason.
    Forbidden(Option<String>),
}

impl CostResult {
    /// The credit cost if the action is allowed, or `None` if forbidden.
    pub fn cost(&self) -> Option<f64> {
        match self {
            CostResult::Allowed(c) => Some(*c),
            CostResult::Forbidden(_) => None,
        }
    }

    /// The refusal reason if forbidden with an explanation.
    pub fn reason(&self) -> Option<&str> {
        match self {
            CostResult::Forbidden(Some(r)) => Some(r.as_str()),
            _ => None,
        }
    }
}

/// One impactor in a meteor shower salvo, from `rules.shower(ctx)`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
pub struct ShowerDrop {
    /// Delay after the shower begins, seconds.
    pub offset_s: f32,
    /// Radial offset as a fraction of the brush spread (0–1).
    pub spread_frac: f32,
    /// Azimuth angle around the target centre, radians (0–2π).
    pub angle_rad: f32,
    /// Impactor diameter, km.
    pub diameter_km: f32,
}

/// A milestone reached, for its bonus.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Milestone {
    /// Its slug ("flight").
    pub slug: String,
    /// When, Myr.
    pub myr: f64,
}

/// A trait's first appearance on a world, for `rules.discovery`.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Discovery {
    pub slug: String,
    pub name: String,
    /// Made for this world by `rules.traits`.
    pub generated: bool,
    /// When, Myr.
    pub myr: f64,
}

#[derive(serde::Serialize)]
struct ShowerCtx<'a> {
    seed: u64,
    world: &'a World,
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    fn next_f64(&mut self) -> f64 {
        let mut z = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        self.0 = z;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub struct Rules {
    lua: Lua,
    dir: PathBuf,
    stamp: Option<SystemTime>,
    /// The last load error, shown to the player instead of crashing.
    pub error: Option<String>,
    /// The last runtime error from calling a Luau rule function.
    runtime_error: RefCell<Option<String>>,
}

impl Rules {
    /// Load every `*.luau` file in `dir`, loading `_*.luau` helpers first
    /// (each group sorted alphabetically by file name).
    pub fn load(dir: impl AsRef<Path>) -> Rules {
        let mut r = Rules {
            lua: Lua::new(),
            dir: dir.as_ref().to_path_buf(),
            stamp: None,
            error: None,
            runtime_error: RefCell::new(None),
        };
        r.reload();
        r
    }

    /// Rules from source text (tests, and a fallback when no folder exists).
    pub fn from_source(name: &str, source: &str) -> Result<Rules, String> {
        let lua = Lua::new();
        fresh_table(&lua).map_err(|e| e.to_string())?;
        lua.load(source).set_name(name).exec().map_err(|e| e.to_string())?;
        Ok(Rules {
            lua,
            dir: PathBuf::new(),
            stamp: None,
            error: None,
            runtime_error: RefCell::new(None),
        })
    }

    /// The last runtime error raised by a Luau rule call, if any.
    pub fn runtime_error(&self) -> Option<String> {
        self.runtime_error.borrow().clone()
    }

    /// Take and clear the last runtime error, if any.
    pub fn take_runtime_error(&self) -> Option<String> {
        self.runtime_error.borrow_mut().take()
    }

    /// Clear any recorded runtime error.
    pub fn clear_runtime_error(&self) {
        *self.runtime_error.borrow_mut() = None;
    }

    fn record_runtime_error(&self, where_: &str, err: impl std::fmt::Display) {
        *self.runtime_error.borrow_mut() = Some(format!("rules.{where_}: {err}"));
    }

    /// Reload when any file changed since the last load. True if reloaded.
    pub fn reload_if_changed(&mut self) -> bool {
        if self.dir.as_os_str().is_empty() {
            return false;
        }
        let stamp = newest(&self.dir);
        if stamp == self.stamp {
            return false;
        }
        self.reload();
        true
    }

    fn reload(&mut self) {
        self.stamp = newest(&self.dir);
        let lua = Lua::new();
        let result = (|| -> Result<(), String> {
            fresh_table(&lua).map_err(|e| e.to_string())?;
            let mut files: Vec<PathBuf> = std::fs::read_dir(&self.dir)
                .map_err(|e| format!("{}: {e}", self.dir.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "luau"))
                .collect();
            files.sort_by(|a, b| {
                let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let (na, nb) = (name(a), name(b));
                (!na.starts_with('_')).cmp(&!nb.starts_with('_')).then_with(|| na.cmp(&nb))
            });
            for f in files {
                let src = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                lua.load(&src).set_name(name).exec().map_err(|e| e.to_string())?;
            }
            Ok(())
        })();
        match result {
            // A broken edit keeps the last good rules running.
            Ok(()) => {
                self.lua = lua;
                self.error = None;
                self.clear_runtime_error();
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn rules(&self) -> Option<Table> {
        self.lua.globals().get::<Table>("rules").ok()
    }

    fn to_lua<T: serde::Serialize>(&self, where_: &str, value: &T) -> Option<Value> {
        let options = mlua::serde::SerializeOptions::new()
            .serialize_none_to_null(false)
            .serialize_unit_to_null(false);
        match self.lua.to_value_with(value, options) {
            Ok(v) => Some(v),
            Err(e) => {
                self.record_runtime_error(where_, e);
                None
            }
        }
    }

    fn call_number(&self, where_: &str, result: mlua::Result<Value>) -> f64 {
        match result {
            Ok(Value::Number(x)) if x.is_finite() => x,
            Ok(Value::Integer(x)) => x as f64,
            Ok(Value::Nil) => 0.0,
            Ok(other) => {
                self.record_runtime_error(where_, format!("expected finite number, got {}", other.type_name()));
                0.0
            }
            Err(e) => {
                self.record_runtime_error(where_, e);
                0.0
            }
        }
    }

    /// Credits per Myr from the world as it is.
    pub fn income(&self, w: &World) -> f64 {
        let Some(f) = self.rules().and_then(|r| r.get::<Function>("income").ok()) else { return 0.0 };
        let Some(t) = self.to_lua("income", w) else { return 0.0 };
        self.call_number("income", f.call::<Value>(t)).max(0.0)
    }

    /// Call `rules.<name>(ctx)` once, for rare events like making a world:
    /// `ctx` is any serialisable context, given a `ctx.random()` that draws
    /// 0–1 from `seed` (so the same world always gets the same answer;
    /// Luau's own `math.random` is not seeded by the world). The result
    /// is deserialised into `T`. `Ok(None)` when the rules don't define
    /// `name`; `Err` says what went wrong in the script or its result.
    pub fn generate<C: serde::Serialize, T: serde::de::DeserializeOwned>(&self, name: &str, ctx: &C, seed: u64) -> Result<Option<T>, String> {
        let Some(f) = self.rules().and_then(|r| r.get::<Function>(name).ok()) else { return Ok(None) };
        let options = mlua::serde::SerializeOptions::new().serialize_none_to_null(false).serialize_unit_to_null(false);
        let value = self.lua.to_value_with(ctx, options).map_err(|e| format!("rules.{name}: context: {e}"))?;
        let Value::Table(t) = value else { return Err(format!("rules.{name}: context must be a table")) };
        let state = Cell::new(SplitMix64::new(seed).0);
        let random = self
            .lua
            .create_function(move |_, ()| {
                let mut rng = SplitMix64(state.get());
                let v = rng.next_f64();
                state.set(rng.0);
                Ok(v)
            })
            .map_err(|e| e.to_string())?;
        t.set("random", random).map_err(|e| e.to_string())?;
        let out: Value = f.call(t).map_err(|e| format!("rules.{name}: {e}"))?;
        if out.is_nil() {
            return Ok(None);
        }
        let options = mlua::serde::DeserializeOptions::new().deny_unsupported_types(false);
        self.lua.from_value_with(out, options).map(Some).map_err(|e| format!("rules.{name}: result: {e}"))
    }

    /// Credits for a trait's first appearance (`rules.discovery`; 0 when
    /// the rules don't define it).
    pub fn discovery(&self, d: &Discovery) -> f64 {
        let Some(f) = self.rules().and_then(|r| r.get::<Function>("discovery").ok()) else { return 0.0 };
        let Some(t) = self.to_lua("discovery", d) else { return 0.0 };
        self.call_number("discovery", f.call::<Value>(t)).max(0.0)
    }

    /// Credits for reaching a milestone.
    pub fn bonus(&self, m: &Milestone) -> f64 {
        let Some(f) = self.rules().and_then(|r| r.get::<Function>("bonus").ok()) else { return 0.0 };
        let Some(t) = self.to_lua("bonus", m) else { return 0.0 };
        self.call_number("bonus", f.call::<Value>(t)).max(0.0)
    }

    /// What an action costs in world `w`; `CostResult::Forbidden(reason)` when
    /// the rules forbid it (a cost function returning `nil[, reason]`). An
    /// action the rules don't mention is free.
    pub fn cost(&self, a: &Action, w: &World) -> CostResult {
        let Some(costs) = self.rules().and_then(|r| r.get::<Table>("cost").ok()) else {
            return CostResult::Allowed(0.0);
        };
        let Ok(f) = costs.get::<Function>(a.kind.as_str()) else {
            return CostResult::Allowed(0.0);
        };
        let label = format!("cost.{}", a.kind);
        let Some(action) = self.to_lua(&label, a) else {
            return CostResult::Allowed(0.0);
        };
        let Some(world) = self.to_lua(&label, w) else {
            return CostResult::Allowed(0.0);
        };
        match f.call::<MultiValue>((action, world)) {
            Ok(mut mv) => match mv.pop_front().unwrap_or(Value::Nil) {
                Value::Nil => {
                    let reason = match mv.pop_front() {
                        Some(Value::String(s)) => s.to_str().ok().map(|s| s.to_string()).filter(|s| !s.is_empty()),
                        _ => None,
                    };
                    CostResult::Forbidden(reason)
                }
                Value::Number(x) if x.is_finite() => CostResult::Allowed(x.max(0.0)),
                Value::Integer(x) => CostResult::Allowed((x as f64).max(0.0)),
                other => {
                    self.record_runtime_error(&label, format!("expected number or nil, got {}", other.type_name()));
                    CostResult::Allowed(0.0)
                }
            },
            Err(e) => {
                self.record_runtime_error(&label, e);
                CostResult::Allowed(0.0)
            }
        }
    }

    /// Automatic simulation pace (Myr per real second) from `rules.pace(w, mode)`,
    /// clamped to `[0.01, 100.0]`. Falls back to `1.0` when `rules.pace` is
    /// absent or raises an error.
    pub fn pace(&self, w: &World, mode: &str) -> f64 {
        let Some(f) = self.rules().and_then(|r| r.get::<Function>("pace").ok()) else { return 1.0 };
        let Some(wt) = self.to_lua("pace", w) else { return 1.0 };
        match f.call::<Value>((wt, mode)) {
            Ok(Value::Number(x)) if x.is_finite() => x.clamp(0.01, 100.0),
            Ok(Value::Integer(x)) => (x as f64).clamp(0.01, 100.0),
            Ok(other) => {
                self.record_runtime_error("pace", format!("expected finite number, got {}", other.type_name()));
                1.0
            }
            Err(e) => {
                self.record_runtime_error("pace", e);
                1.0
            }
        }
    }

    /// Generate a meteor shower salvo via `rules.shower(ctx)`. Falls back to
    /// a deterministic 7–10 drop salvo when `rules.shower` is absent or errors.
    pub fn shower(&self, w: &World, seed: u64) -> Vec<ShowerDrop> {
        let ctx = ShowerCtx { seed, world: w };
        match self.generate::<_, Vec<ShowerDrop>>("shower", &ctx, seed) {
            Ok(Some(drops)) if !drops.is_empty() => drops
                .into_iter()
                .map(|d| ShowerDrop {
                    offset_s: if d.offset_s.is_finite() { d.offset_s.max(0.0) } else { 0.0 },
                    spread_frac: if d.spread_frac.is_finite() { d.spread_frac.clamp(0.0, 2.0) } else { 0.0 },
                    angle_rad: if d.angle_rad.is_finite() { d.angle_rad } else { 0.0 },
                    diameter_km: if d.diameter_km.is_finite() { d.diameter_km.clamp(0.5, 200.0) } else { 4.0 },
                })
                .collect(),
            Ok(_) => fallback_shower(seed),
            Err(e) => {
                *self.runtime_error.borrow_mut() = Some(e);
                fallback_shower(seed)
            }
        }
    }
}

fn fallback_shower(seed: u64) -> Vec<ShowerDrop> {
    let mut rng = SplitMix64::new(seed);
    let count = 7 + (rng.next_f64() * 4.0) as usize;
    let mut drops = Vec::with_capacity(count);
    for k in 0..count {
        let spread_frac = rng.next_f64().sqrt() as f32;
        let angle_rad = (std::f64::consts::TAU * rng.next_f64()) as f32;
        let u = rng.next_f64();
        let diameter_km = (4.0 + 14.0 * u * u) as f32;
        let offset_s = 0.25 * k as f32 + 0.2 * rng.next_f64() as f32;
        drops.push(ShowerDrop { offset_s, spread_frac, angle_rad, diameter_km });
    }
    drops
}

fn fresh_table(lua: &Lua) -> mlua::Result<()> {
    let r = lua.create_table()?;
    r.set("cost", lua.create_table()?)?;
    lua.globals().set("rules", r)
}

fn newest(dir: &Path) -> Option<SystemTime> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "luau"))
        .filter_map(|e| e.metadata().ok()?.modified().ok())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"
        rules.income = function(w) return 10 * w.biomass * math.log(1 + w.alive) end
        rules.bonus = function(m) if m.slug == "flight" then return 120 end return 50 end
        rules.cost.impact = function(a) return 40 * a.size_km / math.max(a.lead_myr, 1) end
        rules.cost.forbidden = function(a) return nil end
        rules.cost.ignite = function(a, w)
            if w.o2_bar < 0.15 then return nil, "needs oxygen >= 0.15 bar" end
            return 60
        end
        rules.pace = function(w, mode)
            if mode == "snowglobe" then return 5.0 end
            if w.alive == 0 then return 4.0 end
            return 2.0
        end
    "#;

    #[test]
    fn prices_and_income_come_from_luau() {
        let r = Rules::from_source("test", SRC).unwrap();
        let w = World { biomass: 0.5, alive: 99.0, ..Default::default() };
        assert!((r.income(&w) - 5.0 * 100f64.ln()).abs() < 1e-9);
        assert_eq!(r.bonus(&Milestone { slug: "flight".into(), myr: 3.0 }), 120.0);
        assert_eq!(r.bonus(&Milestone { slug: "x".into(), myr: 3.0 }), 50.0);
        let a = Action { kind: "impact".into(), size_km: 10.0, ..Default::default() };
        assert_eq!(r.cost(&a, &w), CostResult::Allowed(400.0));
        assert_eq!(r.cost(&a, &w).cost(), Some(400.0));
        assert_eq!(r.cost(&a, &w).reason(), None);
        let early = Action { lead_myr: 4.0, ..a.clone() };
        assert_eq!(r.cost(&early, &w), CostResult::Allowed(100.0));
        let forb = r.cost(&Action { kind: "forbidden".into(), ..Default::default() }, &w);
        assert_eq!(forb, CostResult::Forbidden(None));
        assert_eq!(forb.cost(), None);
        assert_eq!(forb.reason(), None);
        assert_eq!(r.cost(&Action { kind: "unknown".into(), ..Default::default() }, &w), CostResult::Allowed(0.0));
        // A cost may depend on the world and explain why it refused.
        let fire = Action { kind: "ignite".into(), ..Default::default() };
        let denied = r.cost(&fire, &World { o2_bar: 0.05, ..w.clone() });
        assert_eq!(denied, CostResult::Forbidden(Some("needs oxygen >= 0.15 bar".into())));
        assert_eq!(denied.reason(), Some("needs oxygen >= 0.15 bar"));
        assert_eq!(r.cost(&fire, &World { o2_bar: 0.21, ..w.clone() }), CostResult::Allowed(60.0));
        // Pace follows mode and world state.
        assert_eq!(r.pace(&World::default(), "gameplay"), 4.0);
        assert_eq!(r.pace(&w, "gameplay"), 2.0);
        assert_eq!(r.pace(&w, "snowglobe"), 5.0);
        assert_eq!(r.runtime_error(), None);
    }

    #[test]
    fn pace_clamps_and_shower_falls_back_deterministically() {
        let r = Rules::from_source(
            "pace_bounds",
            r#"
                rules.pace = function(w, mode)
                    if mode == "slow" then return 0.0001 end
                    if mode == "fast" then return 9999.0 end
                    return 1.5
                end
            "#,
        )
        .unwrap();
        let w = World::default();
        assert_eq!(r.pace(&w, "slow"), 0.01);
        assert_eq!(r.pace(&w, "fast"), 100.0);
        assert_eq!(r.pace(&w, "gameplay"), 1.5);
        // No rules.shower defined: deterministic fallback of 7-10 drops.
        let a = r.shower(&w, 42);
        let b = r.shower(&w, 42);
        assert_eq!(a, b);
        assert!((7..=10).contains(&a.len()), "len {}", a.len());
        for d in &a {
            assert!(d.diameter_km >= 4.0 && d.diameter_km <= 18.0);
            assert!(d.spread_frac >= 0.0 && d.spread_frac <= 1.0);
        }
    }

    #[test]
    fn underscore_files_load_before_other_scripts() {
        let dir = std::env::temp_dir().join(format!("planetsim_rules_order_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("_util.luau"), "rules.util = { factor = 7 }").unwrap();
        // Uppercase A sorts before '_' in ASCII, so explicit prefix ordering matters.
        std::fs::write(dir.join("A_first.luau"), "rules.income = function(w) return rules.util.factor * w.biomass end").unwrap();
        std::fs::write(dir.join("z_last.luau"), "rules.bonus = function(m) return rules.util.factor * 10 end").unwrap();
        let r = Rules::load(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(r.error, None);
        assert_eq!(r.income(&World { biomass: 3.0, ..Default::default() }), 21.0);
        assert_eq!(r.bonus(&Milestone::default()), 70.0);
    }

    /// The shipped rules (`rules/*.luau`) load, pay, and price fire by the
    /// air.
    #[test]
    fn shipped_rules_load() {
        let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
        assert_eq!(r.error, None);
        let lush = World { biomass: 1.0, land_biomass: 0.4, alive: 200.0, o2_bar: 0.21, fire: 0.4, ..Default::default() };
        let income = r.income(&lush);
        assert!(income > 400.0 && income < 800.0, "{income}");
        assert_eq!(r.bonus(&Milestone { slug: "wildfire".into(), myr: 1.0 }), 80.0);
        let fire = Action { kind: "ignite".into(), size_km: 500.0, strength: 1.0, ..Default::default() };
        assert_eq!(r.cost(&fire, &World { o2_bar: 0.1, ..lush.clone() }).cost(), None, "too little oxygen to burn");
        let c = r.cost(&fire, &lush).cost().unwrap();
        assert!(c > 20.0 && c < 100.0, "{c}");
        assert_eq!(r.runtime_error(), None);
    }

    /// The shipped `rules.traits` makes rows the sim accepts as they are:
    /// adaptive, without hooks, and paying for themselves; the same seed
    /// makes the same rows. Across seeds and climates.
    #[test]
    fn shipped_world_traits_pass_the_sim_checks() {
        use sim::traits::{LifeContext, TraitName, TraitRow, WorldAtBirth, authored, capabilities, check_generated, resolve};
        let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
        assert_eq!(r.error, None);
        let mut made = 0;
        for seed in 0..40u64 {
            let ctx = LifeContext {
                seed,
                count: 16,
                generated_price: 0.15,
                world: WorldAtBirth { temperature_c: -10.0 + seed as f64, o2_bar: if seed % 3 == 0 { 0.0 } else { 0.21 }, co2_ppm: 280.0, land: 0.3, biosphere: if seed % 2 == 0 { "modern".into() } else { "primordial".into() } },
                traits: authored().iter().map(TraitName::of).collect(),
                capabilities: capabilities().to_vec(),
            };
            let rows: Vec<TraitRow> = r.generate("traits", &ctx, seed).unwrap().expect("rules.traits is defined");
            let again: Vec<TraitRow> = r.generate("traits", &ctx, seed).unwrap().unwrap();
            assert_eq!(format!("{rows:?}"), format!("{again:?}"), "seed {seed}: not deterministic");
            assert!(!rows.is_empty() && rows.len() <= 16, "seed {seed}: {} rows", rows.len());
            let mut known: Vec<String> = ctx.traits.iter().map(|t| t.slug.clone()).collect();
            for row in &rows {
                assert!(!known.contains(&row.slug), "seed {seed}: slug {} repeats", row.slug);
                known.push(row.slug.clone());
                let names: Vec<&str> = known.iter().map(|s| s.as_str()).collect();
                let mut spec = resolve(row, &names).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
                let note = check_generated(&mut spec, 0.15).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
                assert_eq!(note, None, "seed {seed}: the script should price its rows itself");
                made += 1;
            }
        }
        assert!(made > 400, "{made}");
        // Some of a world's traits are its own capabilities.
        let mut tags_made = std::collections::BTreeSet::new();
        let caps = (0..40u64).filter(|&seed| {
            let ctx = LifeContext { seed, count: 16, generated_price: 0.15, world: WorldAtBirth { temperature_c: 10.0, o2_bar: 0.21, co2_ppm: 280.0, land: 0.3, biosphere: "modern".into() }, traits: authored().iter().map(TraitName::of).collect(), capabilities: capabilities().to_vec() };
            let rows: Vec<TraitRow> = r.generate("traits", &ctx, seed).unwrap().unwrap();
            tags_made.extend(rows.iter().flat_map(|row| row.provides.clone()));
            rows.iter().any(|row| !row.provides.is_empty())
        }).count();
        assert!(caps >= 35, "{caps} of 40 worlds have a capability of their own");
        // rules/life.luau grows every capability of data/capabilities.toml.
        let tags: std::collections::BTreeSet<String> = capabilities().iter().map(|c| c.slug.clone()).collect();
        assert_eq!(tags_made, tags, "rules/life.luau left capabilities out");
        // Discoveries pay, a world's own traits more.
        let own = Discovery { slug: "w_x".into(), name: "x".into(), generated: true, myr: 1.0 };
        assert!(r.discovery(&own) > r.discovery(&Discovery { generated: false, ..own.clone() }));
    }

    /// rules.bodies makes plans and marks the sim accepts, the same way
    /// twice, and plates draw with them.
    #[test]
    fn shipped_world_bodies_pass_the_sim_checks() {
        let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
        assert_eq!(r.error, None);
        let mut plans = 0;
        for seed in 1..9u32 {
            let mut w = sim::World::new(3, seed, sim::Params::default());
            let rows: Vec<sim::traits::TraitRow> = r.generate("traits", &w.life_context(16), seed as u64).unwrap().unwrap();
            assert!(w.add_generated_traits(&rows).is_empty());
            let ctx = w.body_context(4);
            let b: sim::bodies::WorldBodies = r.generate("bodies", &ctx, seed as u64).unwrap().expect("rules.bodies is defined");
            let again: sim::bodies::WorldBodies = r.generate("bodies", &ctx, seed as u64).unwrap().unwrap();
            assert_eq!(format!("{b:?}"), format!("{again:?}"), "seed {seed}: not deterministic");
            let notes = w.add_bodies(b);
            assert!(notes.is_empty(), "seed {seed}: {notes:?}");
            assert!(!w.life.bodies.is_empty(), "seed {seed}: no plans");
            assert!(!w.life.body_marks.is_empty(), "seed {seed}: no marks for its own traits");
            plans += w.life.bodies.len();
            for _ in 0..10 {
                w.step(1e5);
            }
            for l in w.life.lineages.iter().take(4) {
                use sim_lore::PlateExt;
                assert_eq!(w.life.plate(l, 64).rgba.len(), 64 * 64 * 4);
            }
            let bytes = w.snapshot_bytes().unwrap();
            let back = sim::World::from_snapshot_bytes(&bytes).unwrap();
            assert_eq!(back.life.bodies, w.life.bodies, "saved with the world");
        }
        assert!(plans >= 24, "{plans}");
    }

    #[test]
    fn a_broken_rule_is_an_error_not_a_crash() {
        assert!(Rules::from_source("bad", "rules.income = function(").is_err());
        let r = Rules::from_source("throws", "rules.income = function(w) error('boom') end").unwrap();
        assert_eq!(r.income(&World::default()), 0.0);
        let err = r.runtime_error().expect("runtime error should be recorded");
        assert!(err.contains("boom"), "{err}");
        assert!(r.take_runtime_error().is_some());
        assert_eq!(r.runtime_error(), None);
    }

    #[test]
    fn credits_milestones_match_sim_milestones() {
        let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
        assert_eq!(r.error, None);
        let bonuses: Table = r.rules().unwrap().get("bonuses").expect("rules.bonuses table");
        let valid: std::collections::BTreeSet<&str> =
            sim::milestones::milestones().iter().map(|m| m.key.as_str()).collect();
        let mut count = 0usize;
        for pair in bonuses.pairs::<String, f64>() {
            let (key, val) = pair.unwrap();
            assert!(valid.contains(key.as_str()), "rules/credits.luau milestone `{key}` missing from crates/sim/data/milestones.toml");
            assert!(val >= 0.0, "milestone `{key}` bonus must be non-negative");
            count += 1;
        }
        assert!(count > 0, "rules.bonuses should not be empty");
    }

    #[test]
    fn bodies_frames_and_marks_match_sim_bodies() {
        let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
        assert_eq!(r.error, None);
        let tables: Table = r.rules().unwrap().get("body_tables").expect("rules.body_tables");
        let nouns: Table = tables.get("nouns").expect("nouns");
        let valid_frames: std::collections::BTreeSet<&str> = sim::bodies::FRAMES.iter().map(|f| f.name).collect();
        let mut lua_frames = std::collections::BTreeSet::new();
        for pair in nouns.pairs::<String, String>() {
            let (frame, noun) = pair.unwrap();
            assert!(valid_frames.contains(frame.as_str()), "rules/bodies.luau noun for unknown frame `{frame}`");
            assert!(!noun.is_empty(), "empty noun for frame `{frame}`");
            lua_frames.insert(frame);
        }
        for frame in &valid_frames {
            assert!(lua_frames.contains(*frame), "sim::bodies::FRAMES entry `{frame}` missing from rules/bodies.luau nouns");
        }
        let valid_marks: std::collections::BTreeSet<&str> = sim::bodies::MARKS.iter().map(|(m, _)| *m).collect();
        for table_name in ["decorations", "uncanny"] {
            let by_kind: Table = tables.get(table_name).unwrap_or_else(|_| panic!("missing {table_name}"));
            for pair in by_kind.pairs::<String, Vec<String>>() {
                let (kind, marks) = pair.unwrap();
                assert!(!marks.is_empty(), "rules/bodies.luau {table_name}.{kind} is empty");
                for m in marks {
                    assert!(
                        valid_marks.contains(m.as_str()),
                        "rules/bodies.luau {table_name}.{kind} mark `{m}` missing from sim::bodies::MARKS"
                    );
                }
            }
        }
    }

    #[test]
    fn actions_all_nine_evaluate_and_ignite_explains_refusal() {
        let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
        assert_eq!(r.error, None);
        let costs: Table = r.rules().unwrap().get("cost").expect("rules.cost");
        let lush = World { biomass: 1.0, land_biomass: 0.4, alive: 200.0, o2_bar: 0.21, fire: 0.4, ..Default::default() };
        let actions = [
            Action { kind: "impact".into(), size_km: 10.0, strength: 0.0, lead_myr: 0.0 },
            Action { kind: "comet".into(), size_km: 10.0, strength: 0.0, lead_myr: 0.0 },
            Action { kind: "shower".into(), size_km: 500.0, strength: 0.0, lead_myr: 0.0 },
            Action { kind: "raise".into(), size_km: 500.0, strength: 1500.0, lead_myr: 0.0 },
            Action { kind: "lower".into(), size_km: 500.0, strength: -1500.0, lead_myr: 0.0 },
            Action { kind: "plume".into(), size_km: 0.0, strength: 1.5, lead_myr: 0.0 },
            Action { kind: "cull".into(), size_km: 500.0, strength: 0.5, lead_myr: 0.0 },
            Action { kind: "carry".into(), size_km: 0.0, strength: 0.0, lead_myr: 0.0 },
            Action { kind: "ignite".into(), size_km: 500.0, strength: 1.0, lead_myr: 0.0 },
        ];
        for a in &actions {
            assert!(costs.get::<Function>(a.kind.as_str()).is_ok(), "rules.cost.{} must be defined", a.kind);
            let res = r.cost(a, &lush);
            match res {
                CostResult::Allowed(c) => assert!(c > 0.0 && c.is_finite(), "{}: cost {c}", a.kind),
                CostResult::Forbidden(why) => panic!("{} unexpectedly forbidden on lush world: {why:?}", a.kind),
            }
        }
        let ignite = &actions[8];
        let denied = r.cost(ignite, &World { o2_bar: 0.05, ..lush });
        assert!(matches!(denied, CostResult::Forbidden(Some(ref s)) if !s.is_empty()), "expected reason, got {denied:?}");
        assert_eq!(r.runtime_error(), None);
    }

    #[test]
    fn shipped_pace_covers_eras_and_modes() {
        let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
        assert_eq!(r.error, None);
        let lifeless = World::default();
        let early = World { biomass: 0.2, alive: 5.0, ..Default::default() };
        let modern = World {
            biomass: 1.0,
            alive: 200.0,
            oxygenic_share: 0.5,
            multicellular_share: 0.5,
            land_share: 0.4,
            flight_share: 0.05,
            tool_user_share: 0.05,
            ..Default::default()
        };
        let (gl, ge, gm) = (r.pace(&lifeless, "gameplay"), r.pace(&early, "gameplay"), r.pace(&modern, "gameplay"));
        let (sl, se, sm) = (r.pace(&lifeless, "snowglobe"), r.pace(&early, "snowglobe"), r.pace(&modern, "snowglobe"));
        assert!((gl - 4.0).abs() < 1e-9, "lifeless gameplay pace {gl}");
        assert!((ge - 2.0).abs() < 1e-9, "early gameplay pace {ge}");
        let expected_modern = 2.0 * 0.5 * 0.5 * 0.5 * 0.7 * 0.3;
        assert!((gm - expected_modern).abs() < 1e-9, "modern gameplay pace {gm} vs {expected_modern}");
        assert!(gl > ge && ge > gm && gm > 0.01);
        assert!(sl > se && se > sm && sm > 0.01);
        assert!(sl > gl && se > ge && sm > gm, "snowglobe should run brisker than gameplay");
        assert_eq!(r.runtime_error(), None);
    }

    #[test]
    fn shipped_shower_is_deterministic_and_valid() {
        let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
        assert_eq!(r.error, None);
        assert!(r.rules().unwrap().get::<Function>("shower").is_ok(), "rules.shower must be defined");
        let w = World::default();
        for seed in 0..20u64 {
            let drops = r.shower(&w, seed);
            let again = r.shower(&w, seed);
            assert_eq!(drops, again, "seed {seed}: rules.shower must be deterministic");
            assert!((7..=10).contains(&drops.len()), "seed {seed}: {} drops", drops.len());
            for d in &drops {
                assert!(d.offset_s >= 0.0 && d.offset_s < 4.0, "offset_s {}", d.offset_s);
                assert!((0.0..=1.0).contains(&d.spread_frac), "spread_frac {}", d.spread_frac);
                assert!((0.0..=std::f32::consts::TAU + 1e-5).contains(&d.angle_rad), "angle_rad {}", d.angle_rad);
                assert!((4.0..=18.0).contains(&d.diameter_km), "diameter_km {}", d.diameter_km);
            }
        }
        assert_eq!(r.runtime_error(), None);
    }

    #[test]
    fn shipped_world_traits_respect_generated_price() {
        use sim::traits::{LifeContext, TraitName, TraitRow, WorldAtBirth, authored, capabilities, check_generated, resolve};
        let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
        assert_eq!(r.error, None);
        for price in [0.05, 0.15, 0.35, 0.60] {
            for seed in 0..8u64 {
                let ctx = LifeContext {
                    seed,
                    count: 16,
                    generated_price: price,
                    world: WorldAtBirth { temperature_c: 14.0, o2_bar: 0.21, co2_ppm: 280.0, land: 0.3, biosphere: "modern".into() },
                    traits: authored().iter().map(TraitName::of).collect(),
                    capabilities: capabilities().to_vec(),
                };
                let rows: Vec<TraitRow> = r.generate("traits", &ctx, seed).unwrap().unwrap();
                let mut known: Vec<String> = ctx.traits.iter().map(|t| t.slug.clone()).collect();
                for row in &rows {
                    known.push(row.slug.clone());
                    let names: Vec<&str> = known.iter().map(|s| s.as_str()).collect();
                    let mut spec = resolve(row, &names).unwrap_or_else(|e| panic!("price {price} seed {seed}: {e}"));
                    let note = check_generated(&mut spec, price).unwrap_or_else(|e| panic!("price {price} seed {seed}: {e}"));
                    assert_eq!(note, None, "price {price} seed {seed}: unexpected repricing for {}", row.slug);
                }
            }
        }
    }
}
