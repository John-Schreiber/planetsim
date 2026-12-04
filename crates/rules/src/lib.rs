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

    #[test]
    fn a_broken_rule_is_an_error_not_a_crash() {
        assert!(Rules::from_source("bad", "rules.income = function(").is_err());
        let r = Rules::from_source("throws", "rules.income = function(w) error('boom') end").unwrap();
        assert_eq!(r.income(&World::default()), 0.0);
    }
}
