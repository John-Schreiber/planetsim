//! Stored-refinement criteria (`refinement.toml` in `crates/sim/data`;
//! `docs/sim-space.md` §8, `docs/data-schemas.md` §2.3).
//!
//! The criteria are data; the signals are Rust, registered by id by
//! whoever computes them per leaf. [`RefineConfig::bind`] matches each
//! criterion to a registered signal, and a criterion on an unknown signal
//! fails ("needs Rust"). The decisions are per leaf and order-free, so the
//! result doesn't depend on how leaves are visited.

use sim_core::data::{CORE, DataError, DataFile, Id, Layer};

use crate::key::MAX_LEVEL;

/// One `[[criterion]]` row.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Criterion {
    pub id: String,
    pub signal: String,
    pub refine_above: Option<f64>,
    pub refine_below: Option<f64>,
    pub coarsen_below: Option<f64>,
    pub coarsen_above: Option<f64>,
    pub max_level: u8,
    #[serde(default)]
    pub priority: i32,
}

impl Criterion {
    /// Whether `value` asks a leaf at `level` to split.
    pub fn wants_refine(&self, level: u8, value: f64) -> bool {
        level < self.max_level && (self.refine_above.is_some_and(|t| value > t) || self.refine_below.is_some_and(|t| value < t))
    }

    /// Relative excess past the refine threshold (dimensionless, > 0 when
    /// `wants_refine` is true), used to order splits within a priority tier.
    pub fn excess(&self, value: f64) -> f64 {
        if let Some(t) = self.refine_above {
            (value - t) / t.abs().max(1.0)
        } else if let Some(t) = self.refine_below {
            (t - value) / t.abs().max(1.0)
        } else {
            0.0
        }
    }

    /// Whether `value` lets a node go coarser (hysteresis: outside the
    /// coarsen threshold, or, with none set, not asking to refine).
    pub fn allows_coarsen(&self, level: u8, value: f64) -> bool {
        if level >= self.max_level {
            return true;
        }
        match (self.coarsen_below, self.coarsen_above) {
            (None, None) => !(self.refine_above.is_some_and(|t| value > t) || self.refine_below.is_some_and(|t| value < t)),
            (b, a) => b.is_some_and(|t| value < t) || a.is_some_and(|t| value > t),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RefineFile {
    format: u32,
    max_level: Option<u8>,
    budget: Option<u64>,
    step_every: Option<u32>,
    max_changes: Option<u32>,
    #[serde(default)]
    criterion: Vec<Criterion>,
}

/// The refinement table: depth cap, budget, cadence and criteria.
/// The coarsening floor is the world's stored start level, not in this file.
#[derive(Clone, Debug, PartialEq)]
pub struct RefineConfig {
    /// The stored depth.
    pub max_level: u8,
    /// Most leaves stored (at a level-7 start floor).
    pub budget: u64,
    /// Ticks per full pass over the leaves (1/`step_every` per tick).
    pub step_every: u32,
    /// Most splits and merges decided in one tick (ignored at world creation).
    pub max_changes: u32,
    /// Criteria with namespaced ids and signals, in load order.
    pub criteria: Vec<(Id, Id, Criterion)>,
}

impl RefineConfig {
    pub fn file() -> DataFile {
        sim_core::data_file!("../sim/data", "refinement.toml")
    }

    pub fn load() -> Result<RefineConfig, DataError> {
        RefineConfig::from_layers(&sim_core::data::data_layers(&Self::file())?)
    }

    /// Core sets the depth cap, budget and cadence; mods add criteria in their namespace.
    pub fn from_layers(layers: &[Layer]) -> Result<RefineConfig, DataError> {
        let mut c: Option<RefineConfig> = None;
        for layer in layers {
            let ns = layer.namespace();
            let err = |m: String| DataError::new("refinement.toml", layer.source.clone(), m);
            let f: RefineFile = layer.parse("refinement.toml")?;
            if f.format != 1 {
                return Err(err(format!("format {} is not 1", f.format)));
            }
            let cfg = match c.as_mut() {
                None => {
                    if ns != CORE {
                        return Err(err("the core refinement.toml comes first".into()));
                    }
                    let (Some(max_level), Some(budget), Some(step_every)) = (f.max_level, f.budget, f.step_every) else {
                        return Err(err("core needs max_level, budget and step_every".into()));
                    };
                    let max_changes = f.max_changes.unwrap_or(1024);
                    if max_level > MAX_LEVEL {
                        return Err(err(format!("max_level {max_level} exceeds {MAX_LEVEL}")));
                    }
                    if step_every < 1 {
                        return Err(err("step_every must be at least 1".into()));
                    }
                    if max_changes < 1 {
                        return Err(err("max_changes must be at least 1".into()));
                    }
                    c.insert(RefineConfig { max_level, budget, step_every, max_changes, criteria: Vec::new() })
                }
                Some(cfg) => {
                    if f.max_level.is_some() || f.budget.is_some() || f.step_every.is_some() || f.max_changes.is_some() {
                        return Err(err("only core sets the depth cap, budget and cadence (a mod would need a patch)".into()));
                    }
                    cfg
                }
            };
            for row in f.criterion {
                let id = Id::define(&row.id, ns).map_err(&err)?;
                let signal = Id::parse(&row.signal, ns).map_err(&err)?;
                if row.refine_above.is_none() == row.refine_below.is_none() {
                    return Err(err(format!("criterion {id}: give exactly one of refine_above, refine_below")));
                }
                if row.max_level > cfg.max_level {
                    return Err(err(format!("criterion {id}: max_level {} is deeper than the file's {}", row.max_level, cfg.max_level)));
                }
                if cfg.criteria.iter().any(|(c, ..)| *c == id) {
                    return Err(err(format!("criterion {id} is listed twice")));
                }
                cfg.criteria.push((id, signal, row));
            }
        }
        c.ok_or_else(|| DataError::new("refinement.toml", sim_core::data::DataSource::Embedded, "no layers"))
    }

    /// Match criteria to the signals a caller provides (`signals[k]` is a
    /// namespaced or bare-`core` id). Returns, per criterion, the index of
    /// its signal, or the criteria whose signal isn't there ("needs Rust").
    pub fn bind(&self, signals: &[&str]) -> Result<Vec<usize>, Vec<String>> {
        let ids: Vec<Option<Id>> = signals.iter().map(|s| Id::parse(s, CORE).ok()).collect();
        let mut out = Vec::new();
        let mut missing = Vec::new();
        for (id, signal, _) in &self.criteria {
            match ids.iter().position(|s| s.as_ref() == Some(signal)) {
                Some(k) => out.push(k),
                None => missing.push(format!("criterion {id}: signal {signal} isn't registered (needs Rust)")),
            }
        }
        if missing.is_empty() { Ok(out) } else { Err(missing) }
    }

    /// Whether a leaf at `level` (with coarsening floor `floor`) and these
    /// signal values (per `bind`'s order, `values[signal index]`) should split.
    /// `only` limits which criteria count (`None`: all).
    pub fn wants_refine(&self, binding: &[usize], level: u8, floor: u8, values: &[f64], only: Option<&[bool]>) -> bool {
        if level >= self.max_level {
            return false;
        }
        if level < floor {
            return true;
        }
        self.criteria
            .iter()
            .zip(binding)
            .enumerate()
            .any(|(k, ((_, _, c), &s))| only.is_none_or(|o| o[k]) && c.wants_refine(level, values[s]))
    }

    /// Highest `(priority, excess)` among criteria asking a leaf at `level`
    /// to split, or `None` if no criterion wants to split it.
    pub fn refine_score(&self, binding: &[usize], level: u8, values: &[f64]) -> Option<(i32, f64)> {
        if level >= self.max_level {
            return None;
        }
        let mut best: Option<(i32, f64)> = None;
        for ((_, _, c), &s) in self.criteria.iter().zip(binding) {
            let v = values[s];
            if c.wants_refine(level, v) {
                let ex = c.excess(v);
                best = match best {
                    None => Some((c.priority, ex)),
                    Some((bp, be)) if c.priority > bp || (c.priority == bp && ex > be) => Some((c.priority, ex)),
                    Some(b) => Some(b),
                };
            }
        }
        best
    }

    /// Whether a node at `level` (the merged parent) may be coarser: every
    /// criterion allows it and the level stays at or above `floor`.
    pub fn allows_coarsen(&self, binding: &[usize], level: u8, floor: u8, values: &[f64]) -> bool {
        level >= floor && self.criteria.iter().zip(binding).all(|((_, _, c), &s)| c.allows_coarsen(level, values[s]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::data::{DataSource, Roots, data_layers_in};

    #[test]
    fn the_sims_table_parses_and_binds() {
        let layers = data_layers_in(&Roots::embedded_only(), &RefineConfig::file()).unwrap();
        let c = RefineConfig::from_layers(&layers).unwrap();
        assert!(c.max_level <= MAX_LEVEL);
        assert!(c.criteria.iter().any(|(_, s, _)| s.to_string() == "core:relief"));
        assert!(c.bind(&["relief"]).is_err(), "needs every signal");
        let all: Vec<String> = c.criteria.iter().map(|(_, s, _)| s.to_string()).collect();
        let refs: Vec<&str> = all.iter().map(|s| s.as_str()).collect();
        let b = c.bind(&refs).unwrap();
        assert_eq!(b.len(), c.criteria.len());
    }

    #[test]
    fn decisions_have_hysteresis() {
        let t = "format = 1\nmax_level = 6\nbudget = 100\nstep_every = 1\n[[criterion]]\nid = \"relief\"\nsignal = \"relief\"\nrefine_above = 600.0\ncoarsen_below = 250.0\nmax_level = 5\n";
        let c = RefineConfig::from_layers(&[Layer { source: DataSource::Embedded, text: t.into() }]).unwrap();
        let b = c.bind(&["core:relief"]).unwrap();
        let floor = 2;
        assert!(c.wants_refine(&b, 1, floor, &[0.0], None), "below floor");
        assert!(c.wants_refine(&b, 3, floor, &[700.0], None));
        assert!(!c.wants_refine(&b, 5, floor, &[700.0], None), "criterion max_level");
        assert!(!c.wants_refine(&b, 3, floor, &[400.0], None));
        assert!(!c.allows_coarsen(&b, 3, floor, &[400.0]), "between thresholds: stay");
        assert!(c.allows_coarsen(&b, 3, floor, &[100.0]));
        assert!(!c.allows_coarsen(&b, 1, floor, &[100.0]), "below floor");
        let bad = "format = 1\nmax_level = 6\nbudget = 100\nstep_every = 1\n[[criterion]]\nid = \"x\"\nsignal = \"x\"\nrefine_above = 1.0\nrefine_below = 0.0\nmax_level = 5\n";
        assert!(RefineConfig::from_layers(&[Layer { source: DataSource::Embedded, text: bad.into() }]).is_err());
    }
}
