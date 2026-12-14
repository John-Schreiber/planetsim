//! The space's tables: `space.toml` (sampling) and `shells.toml` (column
//! sizes), both read through [`sim_core::data`]. Range checks live here, so
//! the app and the headless checker reject the same things.

use sim_core::data::{DataError, DataFile, DataSource, load_core_table};

/// `space.toml`: sampling knobs.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceConfig {
    pub format: u32,
    /// Sample offset from the leaf centre, as a share of the leaf (0–1).
    pub jitter: f64,
    /// [`Space::sample`](crate::Space::sample)'s kernel radius, in leaf sizes.
    pub kernel_radius: f64,
}

impl Default for SpaceConfig {
    /// The embedded `space.toml`.
    fn default() -> Self {
        SpaceConfig::parse(SpaceConfig::file().embedded).expect("embedded space.toml is valid")
    }
}

fn invalid(file: &str, msg: String) -> DataError {
    DataError::new(file, DataSource::Embedded, msg)
}

impl SpaceConfig {
    pub fn file() -> DataFile {
        sim_core::data_file!("space.toml")
    }

    /// Load through the data loader (embedded, or the dev override).
    pub fn load() -> Result<SpaceConfig, DataError> {
        let c: SpaceConfig = load_core_table(&Self::file())?;
        c.check().map_err(|m| invalid("space.toml", m))?;
        Ok(c)
    }

    /// Parse and check a `space.toml` text.
    pub fn parse(text: &str) -> Result<SpaceConfig, String> {
        let c: SpaceConfig = toml::from_str(text).map_err(|e| e.to_string())?;
        c.check()?;
        Ok(c)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.format != 1 {
            return Err(format!("format {} is not 1", self.format));
        }
        if !(0.0..=1.0).contains(&self.jitter) {
            return Err(format!("jitter {} is outside [0, 1]", self.jitter));
        }
        if !(0.5..=3.0).contains(&self.kernel_radius) {
            return Err(format!("kernel_radius {} is outside [0.5, 3]", self.kernel_radius));
        }
        Ok(())
    }

    /// This config with another jitter (tests, the isotropy sweep).
    pub fn with_jitter(mut self, jitter: f64) -> Self {
        self.jitter = jitter;
        self
    }
}

/// A shell Rust knows: its layer type and merge rules are code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellId {
    Rock,
    Ocean,
    Air,
}

impl ShellId {
    pub const ALL: [ShellId; 3] = [ShellId::Rock, ShellId::Ocean, ShellId::Air];

    pub fn name(self) -> &'static str {
        match self {
            ShellId::Rock => "rock",
            ShellId::Ocean => "ocean",
            ShellId::Air => "air",
        }
    }
}

/// One `[[shell]]` row.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellRow {
    pub id: String,
    pub max_layers: u32,
    pub keep_top: u32,
    #[serde(default)]
    pub keep_top_m: f32,
}

/// `shells.toml`: layer counts per shell.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellsConfig {
    pub format: u32,
    pub shell: Vec<ShellRow>,
}

impl Default for ShellsConfig {
    fn default() -> Self {
        ShellsConfig::parse(ShellsConfig::file().embedded).expect("embedded shells.toml is valid")
    }
}

impl ShellsConfig {
    pub fn file() -> DataFile {
        sim_core::data_file!("shells.toml")
    }

    pub fn load() -> Result<ShellsConfig, DataError> {
        let c: ShellsConfig = load_core_table(&Self::file())?;
        c.check().map_err(|m| invalid("shells.toml", m))?;
        Ok(c)
    }

    pub fn parse(text: &str) -> Result<ShellsConfig, String> {
        let c: ShellsConfig = toml::from_str(text).map_err(|e| e.to_string())?;
        c.check()?;
        Ok(c)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.format != 1 {
            return Err(format!("format {} is not 1", self.format));
        }
        for row in &self.shell {
            if !ShellId::ALL.iter().any(|s| s.name() == row.id) {
                return Err(format!("shell '{}' needs Rust (known: rock, ocean, air)", row.id));
            }
            if self.shell.iter().filter(|r| r.id == row.id).count() > 1 {
                return Err(format!("shell '{}' is listed twice", row.id));
            }
            if !(1..=255).contains(&row.max_layers) {
                return Err(format!("shell '{}': max_layers {} is outside 1–255", row.id, row.max_layers));
            }
            if row.keep_top >= row.max_layers {
                return Err(format!("shell '{}': keep_top {} must be below max_layers {}", row.id, row.keep_top, row.max_layers));
            }
            if !row.keep_top_m.is_finite() || row.keep_top_m < 0.0 {
                return Err(format!("shell '{}': keep_top_m {} must be finite and >= 0", row.id, row.keep_top_m));
            }
        }
        for s in ShellId::ALL {
            if !self.shell.iter().any(|r| r.id == s.name()) {
                return Err(format!("shell '{}' has no row", s.name()));
            }
        }
        Ok(())
    }

    /// `(max_layers, keep_top)` for a shell.
    pub fn get(&self, id: ShellId) -> (u8, u8) {
        let r = self.shell.iter().find(|r| r.id == id.name()).expect("checked at load");
        (r.max_layers as u8, r.keep_top as u8)
    }

    /// `(max_layers, keep_top, keep_top_m)` for a shell.
    pub fn spec(&self, id: ShellId) -> (u8, u8, f32) {
        let r = self.shell.iter().find(|r| r.id == id.name()).expect("checked at load");
        (r.max_layers as u8, r.keep_top as u8, r.keep_top_m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_tables_load() {
        let c = SpaceConfig::load().unwrap();
        assert!(c.jitter >= 0.0 && c.kernel_radius > 0.0);
        let s = ShellsConfig::load().unwrap();
        assert_eq!(s.get(ShellId::Rock), (24, 4));
        assert_eq!(s.spec(ShellId::Rock), (24, 4, 100.0));
    }

    #[test]
    fn bad_tables_fail() {
        assert!(SpaceConfig::parse("format = 1\njitter = 1.5\nkernel_radius = 1.25").is_err());
        assert!(SpaceConfig::parse("format = 1\njitter = 0.5\nkernel_radius = 1.25\nmax_stored_level = 3").is_err());
        let rows = |extra: &str| format!("format = 1\n[[shell]]\nid = \"rock\"\nmax_layers = 4\nkeep_top = 1\n[[shell]]\nid = \"ocean\"\nmax_layers = 4\nkeep_top = 0\n{extra}");
        assert!(ShellsConfig::parse(&rows("")).is_err(), "air missing");
        assert!(ShellsConfig::parse(&rows("[[shell]]\nid = \"air\"\nmax_layers = 4\nkeep_top = 0\n")).is_ok());
        assert!(ShellsConfig::parse(&rows("[[shell]]\nid = \"air\"\nmax_layers = 4\nkeep_top = 4\n")).is_err());
        assert!(ShellsConfig::parse(&rows("[[shell]]\nid = \"magma\"\nmax_layers = 4\nkeep_top = 0\n")).is_err());
    }
}
