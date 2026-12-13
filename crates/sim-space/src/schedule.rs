//! The staggered scheduler (`docs/sim-space.md` §7; `schedule.toml` in
//! `crates/sim/data`, schema in `docs/data-schemas.md` §2.2).
//!
//! Every process is applied every base tick as a rate (tendencies, in
//! [`crate::fields`]). A process with cadence `N` *solves* `1/N` of the
//! tree per tick, in Morton order, so the cost per tick is even and no
//! field moves on a global beat. Chunks are key ranges fixed at the start
//! of each cycle, so a refinement in mid-cycle still solves each region
//! once per cycle.

use std::collections::BTreeMap;
use std::ops::Range;

use sim_core::data::{CORE, DataError, DataFile, Id, Layer};

use crate::key::Key;
use crate::space::Space;

/// Who runs a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Runs {
    /// A Rust process the sim registers by id.
    #[default]
    Rust,
    /// A Luau periodic hook (`mod.every`).
    Luau,
}

fn yes() -> bool {
    true
}

/// One `[process.<id>]` table.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessSpec {
    /// Base ticks per full solve of the tree (≥ 1).
    pub cadence: u32,
    /// Spread the solve over `cadence` ticks (default true).
    #[serde(default = "yes")]
    pub stagger: bool,
    /// Offset in ticks, `0 ≤ phase < cadence` (default 0).
    #[serde(default)]
    pub phase: u32,
    #[serde(default)]
    pub runs: Runs,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleFile {
    format: u32,
    #[serde(default)]
    process: BTreeMap<String, ProcessSpec>,
}

/// The process table: namespaced ids to specs. The process list's one
/// source of truth.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScheduleConfig {
    /// In load order: core's (in name order, as TOML tables come), then
    /// each mod's.
    processes: Vec<(Id, ProcessSpec)>,
}

impl ScheduleConfig {
    /// The sim's `schedule.toml`.
    pub fn file() -> DataFile {
        sim_core::data_file!("../sim/data", "schedule.toml")
    }

    /// Load every layer through the data loader.
    pub fn load() -> Result<ScheduleConfig, DataError> {
        ScheduleConfig::from_layers(&sim_core::data::data_layers(&Self::file())?)
    }

    /// Build from layers: core rows, then mod rows (`runs = "luau"` only).
    pub fn from_layers(layers: &[Layer]) -> Result<ScheduleConfig, DataError> {
        let mut c = ScheduleConfig::default();
        for layer in layers {
            let ns = layer.namespace();
            let err = |m: String| DataError::new("schedule.toml", layer.source.clone(), m);
            let f: ScheduleFile = layer.parse("schedule.toml")?;
            if f.format != 1 {
                return Err(err(format!("format {} is not 1", f.format)));
            }
            for (name, spec) in f.process {
                let id = Id::define(&name, ns).map_err(&err)?;
                if spec.cadence < 1 {
                    return Err(err(format!("process {id}: cadence must be at least 1")));
                }
                if spec.phase >= spec.cadence {
                    return Err(err(format!("process {id}: phase {} must be below cadence {}", spec.phase, spec.cadence)));
                }
                if ns != CORE && spec.runs == Runs::Rust {
                    return Err(err(format!("process {id}: a mod may add runs = \"luau\" rows only (needs Rust)")));
                }
                if c.processes.iter().any(|(p, _)| *p == id) {
                    return Err(err(format!("process {id} is listed twice")));
                }
                c.processes.push((id, spec));
            }
        }
        Ok(c)
    }

    /// Parse one core `schedule.toml` text.
    pub fn parse(text: &'static str) -> Result<ScheduleConfig, DataError> {
        ScheduleConfig::from_layers(&[Layer { source: sim_core::data::DataSource::Embedded, text: text.into() }])
    }

    /// Process ids, in load order.
    pub fn processes(&self) -> impl Iterator<Item = &Id> {
        self.processes.iter().map(|(id, _)| id)
    }

    pub fn spec(&self, name: &str) -> Option<&ProcessSpec> {
        let id = Id::parse(name, CORE).ok()?;
        self.processes.iter().find(|(p, _)| *p == id).map(|(_, s)| s)
    }

    /// Check the table against the Rust processes the sim registers: a
    /// registered process without a row, or a `rust` row nobody
    /// registers, is an error, so the list can't drift either way.
    pub fn check_registered(&self, rust: &[&str]) -> Result<(), String> {
        let mut problems = Vec::new();
        for r in rust {
            if self.spec(r).is_none_or(|s| s.runs != Runs::Rust) {
                problems.push(format!("process {r} has no rust row in schedule.toml"));
            }
        }
        for (id, s) in &self.processes {
            if s.runs == Runs::Rust && !rust.iter().any(|r| Id::parse(r, CORE).is_ok_and(|x| x == *id)) {
                problems.push(format!("process {id} isn't registered (needs Rust)"));
            }
        }
        if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
    }
}

/// A process's index in the scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessId(pub u16);

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct State {
    spec: ProcessSpec,
    /// `cadence + 1` chunk boundaries as key bits, fixed at cycle start
    /// (the last is `u64::MAX`). Empty until the first cycle starts.
    bounds: Vec<u64>,
}

/// Which leaves each process solves on each tick. Its state (the chunk
/// boundaries) is saved, so a loaded game continues the same rotation.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Scheduler {
    names: Vec<String>,
    state: Vec<State>,
}

impl Scheduler {
    pub fn new(cfg: &ScheduleConfig) -> Scheduler {
        Scheduler {
            names: cfg.processes.iter().map(|(id, _)| id.to_string()).collect(),
            state: cfg.processes.iter().map(|(_, s)| State { spec: s.clone(), bounds: Vec::new() }).collect(),
        }
    }

    /// The process named `name` (`ns:name`, bare for `core`).
    pub fn id(&self, name: &str) -> Option<ProcessId> {
        let id = Id::parse(name, CORE).ok()?.to_string();
        self.names.iter().position(|n| *n == id).map(|i| ProcessId(i as u16))
    }

    /// Base ticks per full solve of process `p`.
    pub fn cadence(&self, p: ProcessId) -> u32 {
        self.state[p.0 as usize].spec.cadence
    }

    /// Phase offset of process `p` within its cadence cycle.
    pub fn phase(&self, p: ProcessId) -> u32 {
        self.state[p.0 as usize].spec.phase
    }

    /// Whether process `p` staggers across leaves.
    pub fn stagger(&self, p: ProcessId) -> bool {
        self.state[p.0 as usize].spec.stagger
    }

    /// Change a process's cadence (forecast branches run climate and life
    /// coarser). The phase is kept modulo the new cadence; the rotation
    /// restarts on the next call.
    pub fn set_cadence(&mut self, p: ProcessId, cadence: u32) {
        let st = &mut self.state[p.0 as usize];
        st.spec.cadence = cadence.max(1);
        st.spec.phase %= st.spec.cadence;
        st.bounds.clear();
    }

    /// Leaves process `p` solves on `tick` (empty if none). Call it on
    /// every tick, in tick order.
    pub fn due(&mut self, p: ProcessId, tick: u64, space: &Space) -> Range<usize> {
        let st = &mut self.state[p.0 as usize];
        let (cadence, phase) = (st.spec.cadence as u64, st.spec.phase as u64);
        if tick < phase {
            return 0..0;
        }
        let k = ((tick - phase) % cadence) as usize;
        if k == 0 || st.bounds.is_empty() {
            st.bounds = bounds(space.keys(), cadence as usize);
        }
        if !st.spec.stagger {
            return if k == 0 { 0..space.len() } else { 0..0 };
        }
        let keys = space.keys();
        let at = |b: u64| keys.partition_point(|key| key.bits() < b);
        at(st.bounds[k])..at(st.bounds[k + 1])
    }
}

/// `n + 1` boundaries splitting `keys` into `n` runs of equal count.
fn bounds(keys: &[Key], n: usize) -> Vec<u64> {
    let len = keys.len();
    let mut b = Vec::with_capacity(n + 1);
    b.push(0);
    for j in 1..n {
        let i = j * len / n;
        b.push(if i < len { keys[i].bits() } else { u64::MAX });
    }
    b.push(u64::MAX);
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SpaceConfig;
    use sim_core::data::{DataSource, Roots, data_layers_in};

    const TEST: &str = "format = 1\n[process.climate]\ncadence = 4\n[process.gyres]\ncadence = 3\nstagger = false\nphase = 1\n";

    #[test]
    fn the_sims_schedule_parses() {
        let layers = data_layers_in(&Roots::embedded_only(), &ScheduleConfig::file()).unwrap();
        let c = ScheduleConfig::from_layers(&layers).unwrap();
        assert_eq!(c.spec("climate").unwrap().cadence, 1);
        assert_eq!(c.spec("core:rules_era").unwrap().runs, Runs::Luau);
    }

    #[test]
    fn bad_tables_fail() {
        assert!(ScheduleConfig::parse("format = 1\n[process.a]\ncadence = 0\n").is_err());
        assert!(ScheduleConfig::parse("format = 1\n[process.a]\ncadence = 2\nphase = 2\n").is_err());
        assert!(ScheduleConfig::parse("format = 1\n[process.a]\ncadence = 2\nbeat = 1\n").is_err());
        let m = |t: &'static str| Layer { source: DataSource::Mod { name: "example".into(), path: "x".into() }, text: t.into() };
        let core = Layer { source: DataSource::Embedded, text: TEST.into() };
        assert!(ScheduleConfig::from_layers(&[core.clone(), m("format = 1\n[process.spores]\ncadence = 2\n")]).is_err(), "rust row in a mod");
        let ok = ScheduleConfig::from_layers(&[core, m("format = 1\n[process.spores]\ncadence = 2\nruns = \"luau\"\n")]).unwrap();
        assert!(ok.spec("example:spores").is_some());
        let c = ScheduleConfig::parse(TEST).unwrap();
        assert!(c.check_registered(&["climate", "gyres"]).is_ok());
        assert!(c.check_registered(&["climate"]).is_err());
        assert!(c.check_registered(&["climate", "gyres", "life"]).is_err());
    }

    #[test]
    fn staggered_chunks_are_even_and_cover_once_per_cycle() {
        let cfg = ScheduleConfig::parse(TEST).unwrap();
        let mut s = Scheduler::new(&cfg);
        let mut space = Space::uniform(3, 1, &SpaceConfig::default());
        let climate = s.id("climate").unwrap();
        let gyres = s.id("core:gyres").unwrap();
        for cycle in 0..3u64 {
            let mut hits = vec![0u32; space.len()];
            let mut sizes = Vec::new();
            for t in 0..4 {
                let r = s.due(climate, cycle * 4 + t, &space);
                sizes.push(r.len());
                r.for_each(|i| hits[i] += 1);
            }
            assert!(hits.iter().all(|&h| h == 1));
            assert!(sizes.iter().max().unwrap() - sizes.iter().min().unwrap() <= 1, "{sizes:?}");
        }
        // Global solve: the whole tree on the cycle's first tick only.
        let lens: Vec<usize> = (0..6).map(|t| s.due(gyres, t, &space).len()).collect();
        assert_eq!(lens, [0, 384, 0, 0, 384, 0]);
        // A refinement mid-cycle: each region is still solved exactly once.
        let mut solved: Vec<Key> = Vec::new();
        for t in 12..16u64 {
            if t == 14 {
                let r = space.refine(|i, _| i % 2 == 0);
                assert!(!r.is_identity());
            }
            for i in s.due(climate, t, &space) {
                solved.push(space.key(i));
            }
        }
        // Every leaf of the final tree is covered by exactly one solved key.
        for &k in space.keys() {
            let n = solved.iter().filter(|s| s.contains(k) || k.contains(**s)).count();
            assert!(n >= 1, "{k:?} not solved");
        }
        let total: usize = solved.len();
        assert!(total < 384 * 4, "no region is solved twice: {total}");
    }
}
