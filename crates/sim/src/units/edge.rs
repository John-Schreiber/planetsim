//! Runtime units at the edges (`iridium-units`): reading values with
//! units, checking knob units, and scaling values for display.
//!
//! Nothing here runs in the simulation's arithmetic. `iridium-units` checks
//! dimensions at run time, carries a unit per value and scales composite
//! units with platform `powf`, so values are converted once, at load, to
//! the plain `f64` the knob stores (`tests/units.rs` pins the bits).
//!
//! Units the simulation uses that `iridium-units` 0.2.1 lacks are added
//! here: bar, mbar, µbar, kyr, Myr, Gyr. A year is 365 days, as in the
//! simulation and `uom`, so `yr`, `year` and `years` are redefined (the
//! library's are Julian, 365.25 days; `julian_year` still is). Unit
//! text also allows `√x` for `x^1/2`, and the plain-number labels the knob
//! table uses ("× start", "cells", …).
//!
//! Two parser pitfalls of `iridium-units` 0.2.1 are refused rather than
//! misread: with parentheses, a chain of divisions is read right to left
//! (`m/yr/(m/s)³` becomes `m/yr·(m/s)³`), so write one top-level division,
//! `(m/yr)/(m/s)³`; and `per a/b` is read as `per a, per b`.

use std::sync::OnceLock;

use iridium_units::{BaseUnit, Dimension, Quantity, Unit, UnitRegistry};

use super::SiInfo;

#[derive(Clone, Debug, PartialEq)]
pub enum UnitTextError {
    /// Unit text that doesn't parse.
    Unit { text: String, why: String },
    /// Value text without a number in front.
    Number(String),
    /// A value whose unit has another dimension than the knob's.
    Mismatch { value: String, unit: String },
    /// The knob's unit depends on another knob, so values with units can't
    /// be converted to it.
    Unchecked(String),
}

impl std::fmt::Display for UnitTextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UnitTextError::Unit { text, why } => write!(f, "unit {text:?}: {why}"),
            UnitTextError::Number(t) => write!(f, "{t:?} does not start with a number"),
            UnitTextError::Mismatch { value, unit } => write!(f, "{value:?} cannot be converted to {unit}"),
            UnitTextError::Unchecked(u) => write!(f, "unit {u:?} depends on another knob; give a plain number"),
        }
    }
}

impl std::error::Error for UnitTextError {}

/// The year: 365 days (`climate::SECONDS_PER_YEAR`).
const YEAR_S: f64 = crate::climate::SECONDS_PER_YEAR;

/// Knob units that label what a plain number counts.
const LABELS: &[&str] =
    &["×", "× start", "× Earth", "cells", "rings", "regions", "steps", "plate steps", "levels", "e-folds", "density", "log10 kg"];

fn registry() -> &'static UnitRegistry {
    static REG: OnceLock<UnitRegistry> = OnceLock::new();
    REG.get_or_init(|| {
        let pressure = iridium_units::parse_unit("Pa").expect("Pa").dimension();
        let unit = |name: &'static str, dim: Dimension, scale: f64| Unit::from(BaseUnit::new(name, name, &[], dim, scale));
        UnitRegistry::with_builtins()
            .with_unit(&["bar"], unit("bar", pressure, 1e5))
            .with_unit(&["mbar"], unit("mbar", pressure, 1e2))
            .with_unit(&["ubar", "µbar", "μbar"], unit("µbar", pressure, 1e-1))
            .with_unit(&["yr", "year", "years"], unit("yr", Dimension::TIME, YEAR_S))
            .with_unit(&["kyr"], unit("kyr", Dimension::TIME, YEAR_S * 1e3))
            .with_unit(&["Myr"], unit("Myr", Dimension::TIME, YEAR_S * 1e6))
            .with_unit(&["Gyr"], unit("Gyr", Dimension::TIME, YEAR_S * 1e9))
    })
}

/// `√x` → `x^1/2`.
fn expand_roots(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '√' {
            out.push(c);
            continue;
        }
        while let Some(&n) = chars.peek() {
            if n.is_alphanumeric() || n == 'µ' || n == 'μ' || n == '_' {
                out.push(n);
                chars.next();
            } else {
                break;
            }
        }
        out.push_str("^1/2");
    }
    out
}

/// Divisions outside parentheses and outside exponents (`^1/2`).
fn top_level_divisions(text: &str) -> usize {
    let (mut depth, mut count, mut in_exponent) = (0i32, 0, false);
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '^' => {
                in_exponent = true;
                continue;
            }
            '/' if depth == 0 && !in_exponent => count += 1,
            _ => {}
        }
        if !(c.is_ascii_digit() || c == '-' || (in_exponent && c == '/')) {
            in_exponent = false;
        }
    }
    count
}

/// Read a unit: a knob's unit or the unit part of a value.
pub fn parse_unit(text: &str) -> Result<Unit, UnitTextError> {
    let t = text.trim();
    let err = |why: &str| UnitTextError::Unit { text: t.to_string(), why: why.to_string() };
    if t.is_empty() || LABELS.contains(&t) {
        return Ok(Unit::dimensionless());
    }
    match t {
        "per 100 kyr" => return Ok(Unit::from(BaseUnit::new("100 kyr", "100 kyr", &[], Dimension::TIME, YEAR_S * 1e5)).inv()),
        "m per 60 km" => return Ok(Unit::dimensionless_scaled(1.0 / 60_000.0)),
        "m^(1-3m)/yr" => return Err(UnitTextError::Unchecked(t.to_string())),
        _ => {}
    }
    if t.contains(" per ") || t.starts_with("per ") && t.contains('/') {
        return Err(err("write 'per a/b' as 1/(a/b)"));
    }
    let t = expand_roots(t);
    if t.contains('(') && top_level_divisions(&t) > 1 {
        return Err(err("more than one division outside parentheses is misread; write (a/b)/(c)"));
    }
    registry().parse_unit(&t).map_err(|e| err(&e.to_string()))
}

/// Split value text into its number and its unit text.
fn split_number(text: &str) -> Option<(f64, &str)> {
    let t = text.trim();
    let end = t.find(|c: char| !(c.is_ascii_digit() || "+-.eE".contains(c))).unwrap_or(t.len());
    // Back off over a trailing 'e' or sign that belongs to the unit.
    (1..=end).rev().find_map(|n| t[..n].parse::<f64>().ok().map(|v| (v, t[n..].trim())))
}

fn same_unit(a: &Unit, b: &Unit) -> bool {
    a.dimension() == b.dimension() && a.scale() == b.scale() && a.offset() == b.offset()
}

/// Convert value text (`"400 µbar"`, `"0.05 /Myr"`, `"2"`) to a plain
/// number in `unit`. A value without a unit is taken to be in `unit`; one in
/// `unit` itself keeps its exact bits.
pub fn value_in(text: &str, unit: &str) -> Result<f64, UnitTextError> {
    let (v, rest) = split_number(text).ok_or_else(|| UnitTextError::Number(text.to_string()))?;
    if rest.is_empty() {
        return Ok(v);
    }
    let to = parse_unit(unit)?;
    let from = parse_unit(rest)?;
    if same_unit(&from, &to) {
        return Ok(v);
    }
    let mismatch = || UnitTextError::Mismatch { value: text.to_string(), unit: if unit.is_empty() { "a plain number".into() } else { unit.to_string() } };
    if from.dimension() != to.dimension() {
        return Err(mismatch());
    }
    Quantity::new(v, from).to(to).map(|q| q.value()).map_err(|_| mismatch())
}

/// Dimension and SI factor of a unit, in the core's terms (see
/// [`SiInfo`]). Angles count as plain numbers, as in `uom`, so ° differs
/// from a plain number only by its factor.
pub fn si_info(u: &Unit) -> Result<SiInfo, String> {
    let d = u.dimension();
    let half = |r: iridium_units::Rational16| -> Result<i32, String> {
        let (n, m) = (r.numer() as i32, r.denom() as i32);
        if (2 * n) % m != 0 {
            return Err(format!("exponent {n}/{m} is not a multiple of 1/2"));
        }
        Ok(2 * n / m)
    };
    for (name, r) in [("solid angle", d.solid_angle), ("magnitude", d.magnitude), ("photon", d.photon)] {
        if r != iridium_units::Rational16::ZERO {
            return Err(format!("has a {name} dimension"));
        }
    }
    Ok(SiInfo {
        half_dims: [
            half(d.length)?,
            half(d.mass)?,
            half(d.time)?,
            half(d.current)?,
            half(d.temperature)?,
            half(d.amount)?,
            half(d.luminous_intensity)?,
        ],
        scale: u.scale(),
        offset: u.offset(),
    })
}

/// Units a display may switch between, smallest first. Hours stay hours
/// (a 24 h day reads better than "1 days").
const FAMILIES: &[&[&str]] = &[
    &["days", "yr", "kyr", "Myr", "Gyr"],
    &["µbar", "mbar", "bar"],
    &["m", "km"],
    &["1/Myr", "1/kyr", "1/yr"],
];

/// A value in `unit`, rescaled to the unit of its family that reads best:
/// the largest one in which it is still at least 1 (`3.2e7 yr` → `32 Myr`).
/// Units outside the families, zero and non-finite values are returned as
/// they are. For display only.
pub fn display_scaled(value: f64, unit: &str) -> (f64, &str) {
    static PARSED: OnceLock<Vec<Vec<(&'static str, Unit)>>> = OnceLock::new();
    let families = PARSED.get_or_init(|| {
        FAMILIES.iter().map(|f| f.iter().map(|&s| (s, parse_unit(s).expect("display unit parses"))).collect()).collect()
    });
    let Some(family) = families.iter().find(|f| f.iter().any(|(s, _)| *s == unit)) else {
        return (value, unit);
    };
    if value == 0.0 || !value.is_finite() {
        return (value, unit);
    }
    let from = &family.iter().find(|(s, _)| *s == unit).expect("found above").1;
    let mut best = None;
    for (s, u) in family {
        let Ok(factor) = from.conversion_factor(u) else { continue };
        let v = value * factor;
        if best.is_none() || v.abs() >= 1.0 {
            best = Some((v, *s));
        }
    }
    best.unwrap_or((value, unit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_with_units() {
        assert_eq!(value_in("400 µbar", "µbar"), Ok(400.0));
        assert_eq!(value_in("400", "µbar"), Ok(400.0));
        assert_eq!(value_in("0.4 mbar", "µbar"), Ok(400.0));
        assert_eq!(value_in("0.05 /Myr", "1/Myr"), Ok(0.05));
        assert_eq!(value_in("1 Myr", "yr"), Ok(1e6));
        // One year length: 365 days, not iridium's Julian year.
        assert_eq!(value_in("1 yr", "days"), Ok(365.0));
        assert_eq!(value_in("1 julian_year", "days"), Ok(365.25));
        assert_eq!(value_in("288.15 K", "°C"), Ok(15.0));
        assert!(matches!(value_in("3 m", "bar"), Err(UnitTextError::Mismatch { .. })));
        assert!(matches!(value_in("3 m", ""), Err(UnitTextError::Mismatch { .. })));
        assert!(matches!(value_in("µbar", "µbar"), Err(UnitTextError::Number(_))));
        assert!(matches!(value_in("1 m/yr", "m^(1-3m)/yr"), Err(UnitTextError::Unchecked(_))));
    }

    #[test]
    fn parser_pitfalls_are_refused() {
        assert!(parse_unit("m/yr/(m/s)^3").is_err());
        assert!(parse_unit("1/day per m/yr").is_err());
        let ok = parse_unit("(m/yr)/(m/s)³").unwrap();
        assert_eq!(si_info(&ok).unwrap().half_dims, [-4, 0, 4, 0, 0, 0, 0]);
        let root = parse_unit("W/m²/√µbar").unwrap();
        assert_eq!(si_info(&root).unwrap().half_dims, [1, 1, -4, 0, 0, 0, 0]);
    }

    #[test]
    fn display_scales_within_a_family() {
        assert_eq!(display_scaled(3.2e7, "yr"), (32.0, "Myr"));
        assert_eq!(display_scaled(3650.0, "days"), (10.0, "yr"));
        assert_eq!(display_scaled(0.5, "yr"), (182.5, "days"));
        assert_eq!(display_scaled(400.0, "µbar"), (400.0, "µbar"));
        assert_eq!(display_scaled(2e5, "µbar"), (200.0, "mbar"));
        assert_eq!(display_scaled(1e-9, "yr"), (1e-9 * 365.0, "days"));
        assert_eq!(display_scaled(24.0, "h"), (24.0, "h"));
        assert_eq!(display_scaled(7.0, "cells"), (7.0, "cells"));
    }
}
