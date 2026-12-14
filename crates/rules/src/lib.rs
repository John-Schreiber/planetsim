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

pub mod hooks;
mod types;
pub mod ui;

#[cfg(test)]
mod tests;

pub use hooks::{
    FieldWrite, FieldWriteOp, HOOK_LOOKS_ORDER_BORN, HOOK_LOOKS_ROLE_WEIGHTS, HOOK_MARKS_FROM_EVENT,
};
pub use types::{Action, CostResult, Discovery, Milestone, ShowerDrop, World};
pub use ui::{UiNode, UiPanelSpec, UiRole};

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use mlua::{Function, Lua, LuaSerdeExt, MultiValue, Table, Value};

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
    /// Deterministic queue of data-field writes issued by Luau hooks.
    write_queue: hooks::WriteQueue,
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
            write_queue: Rc::new(RefCell::new(Vec::new())),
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
            write_queue: Rc::new(RefCell::new(Vec::new())),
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

    /// Evaluate `rules.ui.<panel>(ctx)` into a declarative [`UiPanelSpec`].
    ///
    /// Returns `None` when `rules.ui.<panel>` is absent, returns `nil`, or
    /// fails (recording any runtime error via [`Self::runtime_error`]), so
    /// callers always have a clean Rust fallback.
    pub fn ui_panel<C: serde::Serialize>(&self, panel: &str, ctx: &C) -> Option<UiPanelSpec> {
        let ui = self.rules().and_then(|r| r.get::<Table>("ui").ok())?;
        let label = format!("ui.{panel}");
        let f = match ui.get::<Value>(panel) {
            Ok(Value::Function(f)) => f,
            Ok(Value::Nil) | Err(_) => return None,
            Ok(other) => {
                self.record_runtime_error(&label, format!("expected function, got {}", other.type_name()));
                return None;
            }
        };
        let ctx_val = self.to_lua(&label, ctx)?;
        match f.call::<Value>(ctx_val) {
            Ok(Value::Nil) => None,
            Ok(out) => {
                let options = mlua::serde::DeserializeOptions::new().deny_unsupported_types(false);
                match self.lua.from_value_with(out, options) {
                    Ok(spec) => Some(spec),
                    Err(e) => {
                        self.record_runtime_error(&label, e);
                        None
                    }
                }
            }
            Err(e) => {
                self.record_runtime_error(&label, e);
                None
            }
        }
    }

    /// Whether at least one Luau handler is registered for `name` (e.g.
    /// [`HOOK_LOOKS_ORDER_BORN`], [`HOOK_LOOKS_ROLE_WEIGHTS`],
    /// [`HOOK_MARKS_FROM_EVENT`]).
    pub fn has_hook(&self, name: &str) -> bool {
        self.rules()
            .and_then(|r| r.get::<Table>("__hooks").ok())
            .and_then(|reg| reg.get::<Table>(name).ok())
            .is_some_and(|list| list.raw_len() > 0)
    }

    /// Names of all registered Luau hooks, sorted alphabetically.
    pub fn hook_names(&self) -> Vec<String> {
        let Some(reg) = self.rules().and_then(|r| r.get::<Table>("__hooks").ok()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = reg
            .pairs::<String, Table>()
            .filter_map(|p| p.ok())
            .filter(|(_, list)| list.raw_len() > 0)
            .map(|(k, _)| k)
            .collect();
        names.sort();
        names
    }

    /// Call every handler registered for `name` in registration order with
    /// deterministic `ctx.random()` and the `ctx.fields` write queue.
    pub fn call_hook<C: serde::Serialize, T: serde::de::DeserializeOwned>(
        &self,
        name: &str,
        ctx: &C,
        seed: u64,
    ) -> Result<Vec<T>, String> {
        let Some(r) = self.rules() else { return Ok(Vec::new()) };
        hooks::invoke_hooks(&self.lua, &r, &self.write_queue, name, ctx, seed, None)
    }

    /// Call a periodic hook whose `ctx.fields` writes should be applied as
    /// tendencies spread over `schedule_hook`'s cadence (`World::periodic_write`).
    pub fn call_periodic_hook<C: serde::Serialize, T: serde::de::DeserializeOwned>(
        &self,
        name: &str,
        schedule_hook: &str,
        ctx: &C,
        seed: u64,
    ) -> Result<Vec<T>, String> {
        let Some(r) = self.rules() else { return Ok(Vec::new()) };
        hooks::invoke_hooks(&self.lua, &r, &self.write_queue, name, ctx, seed, Some(schedule_hook))
    }

    /// Drain all queued data-field writes in deterministic call order.
    pub fn drain_field_writes(&self) -> Vec<FieldWrite> {
        std::mem::take(&mut *self.write_queue.borrow_mut())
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
    r.set("ui", lua.create_table()?)?;
    hooks::install_hook_registry(lua, &r)?;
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
