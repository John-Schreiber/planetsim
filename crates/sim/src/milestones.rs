//! Milestones in the history of life, as data: firsts and thresholds the
//! player can watch for (DESIGN.md, "Planned: scientific names, milestones
//! and an interactive tree", part 4).
//!
//! The table is data (`data/milestones.toml`; saves index it by position,
//! so rows are only added at the end). Each milestone is reached once per
//! world. `Evolution` checks the threshold tests every step, and reaches
//! the `First` and `Moment` ones where they happen in the evolution code.
//! The table is in the order the milestone track shows them: roughly the
//! order they happened on Earth, which need not be the order on another
//! world.

/// What reaches a milestone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Test {
    /// The first lineage to evolve innovation `k`.
    First(usize),
    /// Reached by the evolution code at a named moment (`Evolution::reach`).
    Moment,
    /// Atmospheric O2 above this, bar.
    O2Above(f64),
    /// This many lineages alive at once.
    Alive(usize),
    /// This many lineages ever, living and extinct.
    Ever(usize),
    /// More biomass on land than in the sea.
    LandOverSea,
    /// Undecayed wood (coal in the making) above this share of the planet.
    CoalAbove(f64),
    /// Wildfire activity (`LifeTotals::fire`) above this.
    FireAbove(f64),
}

#[derive(Debug)]
pub struct Milestone {
    /// Stable id, for saves and rules.
    pub key: String,
    /// Event text ("first life on land: <lineage>").
    pub title: String,
    pub test: Test,
}

/// A milestone's test as written in `data/milestones.toml`: innovations by
/// slug.
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum TestRow {
    First(String),
    Moment,
    O2Above(f64),
    Alive(usize),
    Ever(usize),
    LandOverSea,
    CoalAbove(f64),
    FireAbove(f64),
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    key: String,
    title: String,
    test: TestRow,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    milestone: Vec<Row>,
}

/// Parse a milestone table (the shipped one, or one the scripting layer
/// supplies later). Keeps file order: saves store milestones by index.
pub fn parse(text: &str) -> Result<Vec<Milestone>, String> {
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    file.milestone
        .into_iter()
        .map(|r| {
            let test = match r.test {
                TestRow::First(slug) => Test::First(
                    crate::traits::TREE.iter().position(|t| t.slug == slug).ok_or_else(|| format!("milestone {}: unknown innovation {slug:?}", r.key))?,
                ),
                TestRow::Moment => Test::Moment,
                TestRow::O2Above(x) => Test::O2Above(x),
                TestRow::Alive(n) => Test::Alive(n),
                TestRow::Ever(n) => Test::Ever(n),
                TestRow::LandOverSea => Test::LandOverSea,
                TestRow::CoalAbove(x) => Test::CoalAbove(x),
                TestRow::FireAbove(x) => Test::FireAbove(x),
            };
            Ok(Milestone { key: r.key, title: r.title, test })
        })
        .collect()
}

/// The milestones, in the order the track shows them and saves index them
/// (`data/milestones.toml`).
pub fn milestones() -> &'static [Milestone] {
    static TABLE: std::sync::OnceLock<Vec<Milestone>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| parse(include_str!("../data/milestones.toml")).expect("data/milestones.toml parses"))
}

/// Index of the milestone with `key`.
pub fn index(key: &str) -> usize {
    milestones().iter().position(|m| m.key == key).unwrap_or_else(|| panic!("unknown milestone {key}"))
}

/// The milestone for the first appearance of innovation `k`, if any.
pub fn for_innovation(k: usize) -> Option<usize> {
    milestones().iter().position(|m| m.test == Test::First(k))
}

/// A milestone reached: when, and by which lineage (tree node), if one.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Reached {
    pub milestone: u16,
    pub time_myr: f64,
    pub node: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique() {
        for (i, a) in milestones().iter().enumerate() {
            assert_eq!(index(&a.key), i, "duplicate key {}", a.key);
        }
    }
}
