//! The game layer's rules, written in Luau (`rules/*.luau` at the repo
//! root) and hot-reloadable: what the biosphere pays per Myr, what a
//! milestone is worth, and what each player action costs.
//!
//! The rules see plain numbers (`World`, `Action`), not the simulation, so
//! they can't change it: they only price. The ledger they feed lives with
//! the world (`sim::game::Ledger`), so it is saved and replayed with it.
//!
//! The files fill one global table, `rules`:
//!
//! ```lua
//! rules.income = function(w) return 10 * w.biomass end   -- credits per Myr
//! rules.bonus = function(m) return 50 end                -- per milestone
//! rules.cost = { impact = function(a) return 40 * a.size_km end }
//! -- A cost function also gets the world, and may forbid by it:
//! rules.cost.ignite = function(a, w) if w.o2_bar < 0.15 then return nil end return 60 end
//! ```

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mlua::{Function, Lua, Table, Value};

/// What the rules see of the world when they set income.
#[derive(Clone, Copy, Debug, Default)]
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
}

/// An action the player asks for, for pricing.
#[derive(Clone, Debug, Default)]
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

/// A milestone reached, for its bonus.
#[derive(Clone, Debug, Default)]
pub struct Milestone {
    /// Its slug ("first_fliers").
    pub slug: String,
    /// When, Myr.
    pub myr: f64,
}

/// A trait's first appearance on a world, for `rules.discovery`.
#[derive(Clone, Debug, Default)]
pub struct Discovery {
    pub slug: String,
    pub name: String,
    /// Made for this world by `rules.traits`.
    pub generated: bool,
    /// When, Myr.
    pub myr: f64,
}

pub struct Rules {
    lua: Lua,
    dir: PathBuf,
    stamp: Option<SystemTime>,
    /// The last load error, shown to the player instead of crashing.
    pub error: Option<String>,
}

impl Rules {
    /// Load every `*.luau` file in `dir`, in name order.
    pub fn load(dir: impl AsRef<Path>) -> Rules {
        let mut r = Rules { lua: Lua::new(), dir: dir.as_ref().to_path_buf(), stamp: None, error: None };
        r.reload();
        r
    }

    /// Rules from source text (tests, and a fallback when no folder exists).
    pub fn from_source(name: &str, source: &str) -> Result<Rules, String> {
        let lua = Lua::new();
        fresh_table(&lua).map_err(|e| e.to_string())?;
        lua.load(source).set_name(name).exec().map_err(|e| e.to_string())?;
        Ok(Rules { lua, dir: PathBuf::new(), stamp: None, error: None })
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
            files.sort();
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
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn rules(&self) -> Option<Table> {
        self.lua.globals().get::<Table>("rules").ok()
    }

    /// The world as the rules see it, as a Lua table.
    fn world_table(&self, w: &World) -> mlua::Result<Table> {
        let t = self.lua.create_table()?;
        t.set("myr", w.myr)?;
        t.set("biomass", w.biomass)?;
        t.set("alive", w.alive)?;
        t.set("complex", w.complex)?;
        t.set("temperature_c", w.temperature_c)?;
        t.set("o2_bar", w.o2_bar)?;
        t.set("co2_ppm", w.co2_ppm)?;
        t.set("land_biomass", w.land_biomass)?;
        t.set("fire", w.fire)?;
        t.set("tool_users", w.tool_users)?;
        Ok(t)
    }

    /// Credits per Myr from the world as it is.
    pub fn income(&self, w: &World) -> f64 {
        let Some(f) = self.rules().and_then(|r| r.get::<Function>("income").ok()) else { return 0.0 };
        let Ok(t) = self.world_table(w) else { return 0.0 };
        number(f.call::<Value>(t)).max(0.0)
    }

    /// Call `rules.<name>(ctx)` once, for rare events like making a world:
    /// `ctx` is any serialisable context, given a `ctx.random()` that draws
    /// 0–1 from `seed` (so the same world always gets the same answer;
    /// Luau's own `math.random` is not seeded by the world). The result
    /// is deserialised into `T`. `Ok(None)` when the rules don't define
    /// `name`; `Err` says what went wrong in the script or its result.
    pub fn generate<C: serde::Serialize, T: serde::de::DeserializeOwned>(&self, name: &str, ctx: &C, seed: u64) -> Result<Option<T>, String> {
        use mlua::LuaSerdeExt;
        let Some(f) = self.rules().and_then(|r| r.get::<Function>(name).ok()) else { return Ok(None) };
        let options = mlua::serde::SerializeOptions::new().serialize_none_to_null(false).serialize_unit_to_null(false);
        let value = self.lua.to_value_with(ctx, options).map_err(|e| format!("rules.{name}: context: {e}"))?;
        let Value::Table(t) = value else { return Err(format!("rules.{name}: context must be a table")) };
        let state = std::cell::Cell::new(seed ^ 0x9e37_79b9_7f4a_7c15);
        let random = self
            .lua
            .create_function(move |_, ()| {
                // splitmix64
                let mut z = state.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
                state.set(z);
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                z ^= z >> 31;
                Ok((z >> 11) as f64 / (1u64 << 53) as f64)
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
        let Ok(t) = self.lua.create_table() else { return 0.0 };
        let _ = t.set("slug", d.slug.as_str());
        let _ = t.set("name", d.name.as_str());
        let _ = t.set("generated", d.generated);
        let _ = t.set("myr", d.myr);
        number(f.call::<Value>(t)).max(0.0)
    }

    /// Credits for reaching a milestone.
    pub fn bonus(&self, m: &Milestone) -> f64 {
        let Some(f) = self.rules().and_then(|r| r.get::<Function>("bonus").ok()) else { return 0.0 };
        let t = self.lua.create_table().expect("table");
        let _ = t.set("slug", m.slug.as_str());
        let _ = t.set("myr", m.myr);
        number(f.call::<Value>(t)).max(0.0)
    }

    /// What an action costs in world `w`; None when the rules forbid it (a
    /// cost function returning nil). An action the rules don't mention is
    /// free.
    pub fn cost(&self, a: &Action, w: &World) -> Option<f64> {
        let Some(costs) = self.rules().and_then(|r| r.get::<Table>("cost").ok()) else { return Some(0.0) };
        let Ok(f) = costs.get::<Function>(a.kind.as_str()) else { return Some(0.0) };
        let t = self.lua.create_table().ok()?;
        let _ = t.set("size_km", a.size_km);
        let _ = t.set("strength", a.strength);
        let _ = t.set("lead_myr", a.lead_myr);
        let world = self.world_table(w).ok()?;
        match f.call::<Value>((t, world)) {
            Ok(Value::Nil) => None,
            v => Some(number(v).max(0.0)),
        }
    }
}

fn fresh_table(lua: &Lua) -> mlua::Result<()> {
    let r = lua.create_table()?;
    r.set("cost", lua.create_table()?)?;
    lua.globals().set("rules", r)
}

fn number(v: mlua::Result<Value>) -> f64 {
    match v {
        Ok(Value::Number(x)) => x,
        Ok(Value::Integer(x)) => x as f64,
        _ => 0.0,
    }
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
        rules.bonus = function(m) if m.slug == "first_fliers" then return 120 end return 50 end
        rules.cost.impact = function(a) return 40 * a.size_km / math.max(a.lead_myr, 1) end
        rules.cost.forbidden = function(a) return nil end
        rules.cost.ignite = function(a, w) if w.o2_bar < 0.15 then return nil end return 60 end
    "#;

    #[test]
    fn prices_and_income_come_from_luau() {
        let r = Rules::from_source("test", SRC).unwrap();
        let w = World { biomass: 0.5, alive: 99.0, ..Default::default() };
        assert!((r.income(&w) - 5.0 * 100f64.ln()).abs() < 1e-9);
        assert_eq!(r.bonus(&Milestone { slug: "first_fliers".into(), myr: 3.0 }), 120.0);
        assert_eq!(r.bonus(&Milestone { slug: "x".into(), myr: 3.0 }), 50.0);
        let a = Action { kind: "impact".into(), size_km: 10.0, ..Default::default() };
        assert_eq!(r.cost(&a, &w), Some(400.0));
        let early = Action { lead_myr: 4.0, ..a.clone() };
        assert_eq!(r.cost(&early, &w), Some(100.0));
        assert_eq!(r.cost(&Action { kind: "forbidden".into(), ..Default::default() }, &w), None);
        assert_eq!(r.cost(&Action { kind: "unknown".into(), ..Default::default() }, &w), Some(0.0));
        // A cost may depend on the world: no fire in thin air.
        let fire = Action { kind: "ignite".into(), ..Default::default() };
        assert_eq!(r.cost(&fire, &World { o2_bar: 0.05, ..w }), None);
        assert_eq!(r.cost(&fire, &World { o2_bar: 0.21, ..w }), Some(60.0));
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
        assert_eq!(r.cost(&fire, &World { o2_bar: 0.1, ..lush }), None, "too little oxygen to burn");
        let c = r.cost(&fire, &lush).unwrap();
        assert!(c > 20.0 && c < 100.0, "{c}");
    }

    /// The shipped `rules.traits` makes rows the sim accepts as they are:
    /// adaptive, without hooks, and paying for themselves; the same seed
    /// makes the same rows. Across seeds and climates.
    #[test]
    fn shipped_world_traits_pass_the_sim_checks() {
        use sim::traits::{LifeContext, TraitName, TraitRow, WorldAtBirth, authored, check_generated, resolve};
        let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
        assert_eq!(r.error, None);
        let mut made = 0;
        for seed in 0..40u64 {
            let ctx = LifeContext {
                seed,
                count: 16,
                world: WorldAtBirth { temperature_c: -10.0 + seed as f64, o2_bar: if seed % 3 == 0 { 0.0 } else { 0.21 }, co2_ppm: 280.0, land: 0.3, biosphere: if seed % 2 == 0 { "modern".into() } else { "primordial".into() } },
                traits: authored().iter().map(|t| TraitName { slug: t.slug.clone(), name: t.name.clone(), provides: t.provides.clone() }).collect(),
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
            let ctx = LifeContext { seed, count: 16, world: WorldAtBirth { temperature_c: 10.0, o2_bar: 0.21, co2_ppm: 280.0, land: 0.3, biosphere: "modern".into() }, traits: authored().iter().map(|t| TraitName { slug: t.slug.clone(), name: t.name.clone(), provides: t.provides.clone() }).collect() };
            let rows: Vec<TraitRow> = r.generate("traits", &ctx, seed).unwrap().unwrap();
            tags_made.extend(rows.iter().flat_map(|row| row.provides.clone()));
            rows.iter().any(|row| !row.provides.is_empty())
        }).count();
        assert!(caps >= 35, "{caps} of 40 worlds have a capability of their own");
        // rules/life.luau makes every capability tag sim::traits::TAGS has,
        // and no other (resolve would refuse an unknown one).
        let tags: std::collections::BTreeSet<String> = sim::traits::TAGS.iter().map(|(t, _)| t.to_string()).collect();
        assert_eq!(tags_made, tags, "rules/life.luau capabilities differ from sim::traits::TAGS");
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
                assert_eq!(w.life.plate(l, 64).rgba.len(), 64 * 64 * 4);
            }
            let bytes = w.snapshot_bytes().unwrap();
            let back = sim::World::from_snapshot_bytes(&bytes).unwrap();
            assert_eq!(back.life.bodies, w.life.bodies, "saved with the world");
        }
        assert!(plans >= 24, "{plans}");
        // rules/bodies.luau gives every capability tag of sim::traits::TAGS
        // marks the sim knows, and names no other tag.
        let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules/bodies.luau")).unwrap();
        let start = src.find("local capability_marks = {").expect("capability_marks in bodies.luau");
        let block = &src[start..start + src[start..].find("\n}").unwrap()];
        let mut keys = std::collections::BTreeSet::new();
        for line in block.lines().skip(1) {
            let Some((key, rest)) = line.trim().split_once(" = {") else { continue };
            keys.insert(key.to_string());
            for m in rest.split('"').skip(1).step_by(2) {
                assert!(sim::bodies::MARKS.iter().any(|(n, _)| *n == m), "bodies.luau: {key} mark {m} is not in sim::bodies::MARKS");
            }
        }
        let tags: std::collections::BTreeSet<String> = sim::traits::TAGS.iter().map(|(t, _)| t.to_string()).collect();
        assert_eq!(keys, tags, "rules/bodies.luau capability_marks differ from sim::traits::TAGS");
    }

    #[test]
    fn a_broken_rule_is_an_error_not_a_crash() {
        assert!(Rules::from_source("bad", "rules.income = function(").is_err());
        let r = Rules::from_source("throws", "rules.income = function(w) error('boom') end").unwrap();
        assert_eq!(r.income(&World::default()), 0.0);
    }
}
