//! Layer 1 Luau hook registration and deterministic data-field write queue
//! (`docs/layer1-plan.md` §2 Step 1e; `docs/data-schemas.md` §4).
//!
//! Hooks registered in Luau via `rules.hook(name, fn)`:
//! - `core:looks.order_born` — per-order derived look parameters & tolerances
//! - `core:looks.role_weights` — edge-case role weight adjustments
//! - `core:marks.from_event` — which sim events become marks
//!
//! Any hook may queue writes to data fields (such as `core:soil_organic`) via
//! `ctx.fields:add(field_id, leaves, value)` or `ctx.fields:set(...)`. Writes
//! are buffered in deterministic call order and drained by the host after the
//! hook finishes; periodic hooks tag their writes with the `schedule.toml`
//! hook name so the host applies them as tendencies via `World::periodic_write`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Function, Lua, LuaSerdeExt, Table, Value};

use crate::SplitMix64;

/// Canonical Layer 1 hook names (`docs/layer1-plan.md` §2 Step 1e).
pub const HOOK_LOOKS_ORDER_BORN: &str = "core:looks.order_born";
pub const HOOK_LOOKS_ROLE_WEIGHTS: &str = "core:looks.role_weights";
pub const HOOK_MARKS_FROM_EVENT: &str = "core:marks.from_event";

/// How a queued Luau write modifies a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldWriteOp {
    /// Add `delta` to each listed leaf.
    Add,
    /// Set each listed leaf to `value`.
    Set,
}

/// One queued write to a data field from a Luau hook.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldWrite {
    /// Namespace that issued the write (`"core"` or a mod id).
    pub namespace: String,
    /// Qualified or bare field id (e.g. `"core:soil_organic"`).
    pub field: String,
    pub op: FieldWriteOp,
    /// `(leaf_index, value)` pairs in deterministic order.
    pub writes: Vec<(u32, f64)>,
    /// When set, the host spreads these writes over the `schedule.toml` hook's
    /// cadence as tendencies (`World::periodic_write`).
    pub periodic_hook: Option<String>,
}

impl FieldWrite {
    /// Convert this write into `(leaf, delta)` pairs suitable for
    /// `World::periodic_write` (tendencies) given the field's current values.
    pub fn to_deltas(&self, current: &[f64]) -> Vec<(u32, f64)> {
        match self.op {
            FieldWriteOp::Add => self.writes.clone(),
            FieldWriteOp::Set => self
                .writes
                .iter()
                .filter_map(|&(leaf, target)| {
                    let cur = *current.get(leaf as usize)?;
                    Some((leaf, target - cur))
                })
                .collect(),
        }
    }
}

/// Shared queue of pending data-field writes accumulated during hook calls.
pub type WriteQueue = Rc<RefCell<Vec<FieldWrite>>>;

/// Install `rules.hook(name, fn)` and the internal `__hooks` registry table on
/// `rules`.
pub(crate) fn install_hook_registry(lua: &Lua, rules: &Table) -> mlua::Result<()> {
    let registry = lua.create_table()?;
    rules.set("__hooks", registry.clone())?;

    let hook_fn = lua.create_function(move |lua, (name, func): (String, Function)| {
        let list: Table = match registry.get::<Value>(name.as_str())? {
            Value::Table(t) => t,
            _ => {
                let t = lua.create_table()?;
                registry.set(name.as_str(), t.clone())?;
                t
            }
        };
        let next = list.raw_len() + 1;
        list.raw_set(next, func)?;
        Ok(())
    })?;
    rules.set("hook", hook_fn)?;
    Ok(())
}

/// Parse a Luau `(leaves, value)` pair into `(leaf_index, f64)` entries.
/// `leaves` may be a single integer leaf index or an array of indices;
/// `value` may be a single number or an array matching `leaves`.
fn parse_leaf_writes(leaves: Value, values: Value) -> mlua::Result<Vec<(u32, f64)>> {
    let leaf_vec: Vec<u32> = match leaves {
        Value::Integer(i) if i >= 0 => vec![i as u32],
        Value::Number(x) if x >= 0.0 && x.is_finite() => vec![x as u32],
        Value::Table(t) => {
            let mut out = Vec::new();
            for pair in t.sequence_values::<i64>() {
                let idx = pair?;
                if idx >= 0 {
                    out.push(idx as u32);
                }
            }
            out
        }
        other => {
            return Err(mlua::Error::RuntimeError(format!(
                "fields write: expected leaf index or array, got {}",
                other.type_name()
            )));
        }
    };

    match values {
        Value::Number(v) if v.is_finite() => Ok(leaf_vec.into_iter().map(|l| (l, v)).collect()),
        Value::Integer(v) => Ok(leaf_vec.into_iter().map(|l| (l, v as f64)).collect()),
        Value::Table(t) => {
            let mut vals = Vec::new();
            for pair in t.sequence_values::<f64>() {
                let v = pair?;
                if !v.is_finite() {
                    return Err(mlua::Error::RuntimeError("fields write: non-finite value".into()));
                }
                vals.push(v);
            }
            if vals.len() != leaf_vec.len() {
                return Err(mlua::Error::RuntimeError(format!(
                    "fields write: {} leaves but {} values",
                    leaf_vec.len(),
                    vals.len()
                )));
            }
            Ok(leaf_vec.into_iter().zip(vals).collect())
        }
        other => Err(mlua::Error::RuntimeError(format!(
            "fields write: expected finite number or array, got {}",
            other.type_name()
        ))),
    }
}

/// Build the `fields` write-queue handle (`fields:add`, `fields:set`) handed
/// to Luau hooks on `ctx.fields`.
pub(crate) fn make_fields_handle(
    lua: &Lua,
    queue: WriteQueue,
    namespace: String,
    periodic_hook: Option<String>,
) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let q_add = queue.clone();
    let ns_add = namespace.clone();
    let per_add = periodic_hook.clone();
    let add_fn = lua.create_function(move |_, (_self, field, leaves, values): (Table, String, Value, Value)| {
        let writes = parse_leaf_writes(leaves, values)?;
        if !writes.is_empty() {
            q_add.borrow_mut().push(FieldWrite {
                namespace: ns_add.clone(),
                field,
                op: FieldWriteOp::Add,
                writes,
                periodic_hook: per_add.clone(),
            });
        }
        Ok(())
    })?;
    t.set("add", add_fn)?;

    let set_fn = lua.create_function(move |_, (_self, field, leaves, values): (Table, String, Value, Value)| {
        let writes = parse_leaf_writes(leaves, values)?;
        if !writes.is_empty() {
            queue.borrow_mut().push(FieldWrite {
                namespace: namespace.clone(),
                field,
                op: FieldWriteOp::Set,
                writes,
                periodic_hook: periodic_hook.clone(),
            });
        }
        Ok(())
    })?;
    t.set("set", set_fn)?;
    Ok(t)
}

/// Invoke all handlers registered for `name` in registration order, injecting
/// deterministic `ctx.random()` and `ctx.fields` write queue.
pub(crate) fn invoke_hooks<C: serde::Serialize, T: serde::de::DeserializeOwned>(
    lua: &Lua,
    rules: &Table,
    queue: &WriteQueue,
    name: &str,
    ctx: &C,
    seed: u64,
    periodic_hook: Option<&str>,
) -> Result<Vec<T>, String> {
    let Ok(registry) = rules.get::<Table>("__hooks") else {
        return Ok(Vec::new());
    };
    let Ok(list) = registry.get::<Table>(name) else {
        return Ok(Vec::new());
    };

    let mut results = Vec::new();
    let state = Rc::new(Cell::new(SplitMix64::new(seed).0));
    let ser_opts = mlua::serde::SerializeOptions::new()
        .serialize_none_to_null(false)
        .serialize_unit_to_null(false);
    let de_opts = mlua::serde::DeserializeOptions::new().deny_unsupported_types(false);

    for func in list.sequence_values::<Function>() {
        let func = func.map_err(|e| format!("hook {name}: {e}"))?;
        let val = lua.to_value_with(ctx, ser_opts).map_err(|e| format!("hook {name}: context: {e}"))?;
        let Value::Table(t) = val else {
            return Err(format!("hook {name}: context must serialise to a table"));
        };
        let st = state.clone();
        let random = lua
            .create_function(move |_, ()| {
                let mut rng = SplitMix64(st.get());
                let v = rng.next_f64();
                st.set(rng.0);
                Ok(v)
            })
            .map_err(|e| e.to_string())?;
        t.set("random", random).map_err(|e| e.to_string())?;
        let fields = make_fields_handle(
            lua,
            queue.clone(),
            "core".to_string(),
            periodic_hook.map(str::to_string),
        )
        .map_err(|e| e.to_string())?;
        t.set("fields", fields).map_err(|e| e.to_string())?;

        let out: Value = func.call(t).map_err(|e| format!("hook {name}: {e}"))?;
        if !out.is_nil() {
            let parsed: T = lua.from_value_with(out, de_opts).map_err(|e| format!("hook {name}: result: {e}"))?;
            results.push(parsed);
        }
    }
    Ok(results)
}
