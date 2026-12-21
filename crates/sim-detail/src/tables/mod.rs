//! Typed loaders and validators for the Layer 1 data tables
//! (`docs/layer1-plan.md` §2 Step 1b).
//!
//! Every table loads through [`sim_core::data`] (embedded core copy, dev
//! worktree override, and mod layers in load order).

pub mod bands;
pub mod looks;
pub mod marks;
pub mod materials;
pub mod microclimate;
pub mod pace;
pub mod roles;
pub mod strata;

use std::collections::BTreeSet;
use std::sync::OnceLock;

use sim_core::data::{DataError, Roots};

pub use bands::{BandRow, BandsTable, BlendConfig, DetailTable, MosaicConfig, MosaicProcess};
pub use looks::{LookBinding, LooksTable, WeatherRow, WeatherTable};
pub use marks::{CraterConfig, MARK_FEATURES, MarkFeatureSpec, MarkKindRow, MarksSettings, MarksTable, marks_vocab_markdown};
pub use materials::{MaterialClass, MaterialId, MaterialRow, MaterialTint, MaterialsTable, PATTERN_GENERATORS, PatternRow, PatternsTable};
pub use microclimate::{MU_CLIMATOLOGY_OUTPUTS, MU_OUTPUTS, MicroclimateTable};
pub use pace::{EaseRow, EraRow, PaceTable};
pub use roles::{BudgetRow, FigurePart, FigureRow, PlantsConfig, RoleRow, RolesTable};
pub use strata::{BeddingConfig, GeneratedColumn, NamedColumnRow, NamedLayerRow, ParticleStrataInput, RegionsConfig, StrataCrust, StrataSetting, StrataTable, StratumRuleRow};

/// Process-wide loaded [`MaterialsTable`], used by [`MaterialId::props`].
pub fn materials() -> &'static MaterialsTable {
    static TABLE: OnceLock<MaterialsTable> = OnceLock::new();
    TABLE.get_or_init(|| MaterialsTable::load().unwrap_or_else(|e| panic!("materials.toml: {e}")))
}

/// Process-wide loaded [`StrataTable`], used by initial rock-column generation
/// and the canyon plateau's named column.
pub fn strata() -> &'static StrataTable {
    static TABLE: OnceLock<StrataTable> = OnceLock::new();
    TABLE.get_or_init(|| StrataTable::load().unwrap_or_else(|e| panic!("strata.toml: {e}")))
}

/// All ten Layer 1 tables loaded together from a given [`Roots`].
#[derive(Clone, Debug)]
pub struct Layer1Tables {
    pub bands: BandsTable,
    pub detail: DetailTable,
    pub patterns: PatternsTable,
    pub materials: MaterialsTable,
    pub looks: LooksTable,
    pub weather: WeatherTable,
    pub microclimate: MicroclimateTable,
    pub roles: RolesTable,
    pub marks: MarksTable,
    pub pace: PaceTable,
    pub strata: StrataTable,
}

/// External ids from `sim` / `sim-space` needed for cross-table validation.
#[derive(Clone, Debug, Default)]
pub struct ValidationContext {
    /// Known field ids (Rust fields + data fields from `fields.toml` and mods).
    pub fields: BTreeSet<String>,
    /// Known knob keys (e.g. `core:planet.radius`, `core:surface.crater_ratio`).
    pub knobs: BTreeSet<String>,
    /// Known schedule process ids (e.g. `core:climate`, `core:life`).
    pub processes: BTreeSet<String>,
}

/// A cross-table validation error (or "needs Rust" notice).
#[derive(Clone, Debug)]
pub struct ValidationIssue {
    pub file: &'static str,
    pub needs_rust: bool,
    pub message: String,
}

impl ValidationIssue {
    pub fn error(file: &'static str, message: impl Into<String>) -> Self {
        Self { file, needs_rust: false, message: message.into() }
    }

    pub fn needs_rust(file: &'static str, message: impl Into<String>) -> Self {
        Self { file, needs_rust: true, message: message.into() }
    }
}

impl Layer1Tables {
    /// Load every Layer 1 table from `roots`. Returns all loaded tables or the
    /// first load error.
    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        Ok(Self {
            bands: BandsTable::load_in(roots)?,
            detail: DetailTable::load_in(roots)?,
            patterns: PatternsTable::load_in(roots)?,
            materials: MaterialsTable::load_in(roots)?,
            looks: LooksTable::load_in(roots)?,
            weather: WeatherTable::load_in(roots)?,
            microclimate: MicroclimateTable::load_in(roots)?,
            roles: RolesTable::load_in(roots)?,
            marks: MarksTable::load_in(roots)?,
            pace: PaceTable::load_in(roots)?,
            strata: StrataTable::load_in(roots)?,
        })
    }

    /// Run cross-table validation across all Layer 1 tables plus `ctx`.
    pub fn validate(&self, ctx: &ValidationContext) -> Vec<ValidationIssue> {
        let mut issues = Vec::new();
        self.materials.validate_against(&self.patterns, &mut issues);
        self.strata.validate_against(&self.materials, &mut issues);
        self.looks.validate_against(&self.materials, ctx, &mut issues);
        self.microclimate.validate_against(ctx, &mut issues);
        self.roles.validate_against(&self.bands, &mut issues);
        self.marks.validate_against(&self.bands, &self.materials, ctx, &mut issues);
        self.pace.validate_against(ctx, &mut issues);
        issues
    }
}

/// Validate `#rrggbb` sRGB hex colour strings.
pub(crate) fn is_hex_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s.as_bytes()[1..].iter().all(|b| b.is_ascii_hexdigit())
}

/// Validate a piecewise-linear ramp `[[x, y], ...]`: at least 2 points, finite,
/// strictly increasing `x`, and optional `[0, 1]` check on `y`.
pub(crate) fn validate_ramp(ramp: &[[f64; 2]], unit_y: bool, label: &str) -> Result<(), String> {
    if ramp.len() < 2 {
        return Err(format!("{label}: ramp needs at least 2 points"));
    }
    let mut prev_x = f64::NEG_INFINITY;
    for &[x, y] in ramp {
        if !x.is_finite() || !y.is_finite() {
            return Err(format!("{label}: ramp contains non-finite value"));
        }
        if x <= prev_x {
            return Err(format!("{label}: ramp x values must be strictly increasing"));
        }
        if unit_y && !(0.0..=1.0).contains(&y) {
            return Err(format!("{label}: ramp strength {y} outside 0..=1"));
        }
        prev_x = x;
    }
    Ok(())
}

/// Check `format = 1` on a Layer 1 table.
pub(crate) fn check_format(format: u32) -> Result<(), String> {
    if format != 1 { Err(format!("format {format} is not 1")) } else { Ok(()) }
}
