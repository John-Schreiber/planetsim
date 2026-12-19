//! Map colours, loaded from `data/palette.toml` (docs/deprecated/data-tables.md, A
//! and B): every layer's ramps and fixed colours, the coast and plate
//! boundary colours, and the plant colours that the maps (`render.rs`) and
//! the stands (`stand.rs`) share.
//!
//! Compiled in and parsed once: no file IO in the sim. Colours are sRGB
//! 0–255 floats here, as `render.rs` mixes them.

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// sRGB, each channel 0–255.
pub type Rgb = [f64; 3];

/// A colour ramp: (value, colour) stops, sorted by value.
pub type Stops = Vec<(f64, Rgb)>;

#[derive(Clone, Debug)]
pub struct Ramp {
    /// Legend title.
    pub label: String,
    /// What the stops' values measure.
    pub unit: String,
    pub stops: Stops,
}

/// Single colours by role.
#[derive(Clone, Debug)]
pub struct Colours {
    pub lake: Rgb,
    pub salt: Rgb,
    pub river: Rgb,
    pub ice: Rgb,
    pub sea_ice: Rgb,
    pub coast_land: Rgb,
    pub coast_sea: Rgb,
    pub lifeless_land: Rgb,
    pub lifeless_sea: Rgb,
}

/// Plate boundary colours (Plates layer).
#[derive(Clone, Debug)]
pub struct Boundaries {
    pub spreading: Rgb,
    pub subduction: Rgb,
    pub collision: Rgb,
    pub island_arc: Rgb,
}

/// Contour-line inks (the topographic overlay): a dark one for light ground
/// and a light one for dark ground, on land and at sea.
#[derive(Clone, Debug)]
pub struct Contour {
    pub land_dark: Rgb,
    pub land_light: Rgb,
    pub sea_dark: Rgb,
    pub sea_light: Rgb,
}

/// Land plant colours by kind and pigment.
#[derive(Clone, Debug)]
pub struct Plants {
    pub forest: Rgb,
    pub herbs: Rgb,
    pub mats: Rgb,
    pub dark: Rgb,
    pub pale: Rgb,
    pub bark: Rgb,
    pub straw: Rgb,
}

#[derive(Clone, Debug)]
pub struct Palette {
    pub ocean: Ramp,
    pub land: Ramp,
    pub precip: Ramp,
    pub temp: Ramp,
    pub soil: Ramp,
    pub sea: Ramp,
    pub colour: Colours,
    pub boundary: Boundaries,
    /// Coast layer colours keyed by coast type id (`coasts.toml`, which
    /// also has the legend labels), in file order.
    pub coast: Vec<(String, Rgb)>,
    pub plants: Plants,
    pub contour: Contour,
}

/// `"#rrggbb"` to 0–255 floats.
pub fn hex(s: &str) -> Result<Rgb, String> {
    let h = s.strip_prefix('#').ok_or_else(|| format!("colour {s:?} must start with #"))?;
    if h.len() != 6 {
        return Err(format!("colour {s:?} must be #rrggbb"));
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).map(f64::from).map_err(|e| format!("colour {s:?}: {e}"));
    Ok([byte(0)?, byte(2)?, byte(4)?])
}

mod raw {
    use std::collections::BTreeMap;

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct File {
        pub ramp: BTreeMap<String, Ramp>,
        pub colour: BTreeMap<String, String>,
        pub boundary: BTreeMap<String, String>,
        pub coast: Vec<Coast>,
        pub plants: BTreeMap<String, String>,
        pub contour: BTreeMap<String, String>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Ramp {
        pub label: String,
        pub unit: String,
        pub stops: Vec<Stop>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Stop {
        pub at: f64,
        pub colour: String,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Coast {
        pub id: String,
        pub colour: String,
    }
}

/// Parse a palette file. Every role must be present and every colour
/// well formed; unknown keys are errors, so a typo can't slip through.
pub fn parse(text: &str) -> Result<Palette, String> {
    let f: raw::File = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut ramps = f.ramp;
    let mut ramp = |name: &str| -> Result<Ramp, String> {
        let r = ramps.remove(name).ok_or_else(|| format!("no [ramp.{name}]"))?;
        let stops = r.stops.iter().map(|s| Ok((s.at, hex(&s.colour)?))).collect::<Result<Stops, String>>()?;
        if stops.is_empty() {
            return Err(format!("[ramp.{name}] has no stops"));
        }
        if stops.windows(2).any(|w| w[0].0 >= w[1].0) {
            return Err(format!("[ramp.{name}] stops must rise"));
        }
        Ok(Ramp { label: r.label, unit: r.unit, stops })
    };
    let (ocean, land, precip, temp, soil, sea) = (ramp("ocean")?, ramp("land")?, ramp("precip")?, ramp("temp")?, ramp("soil")?, ramp("sea")?);
    if let Some(extra) = ramps.keys().next() {
        return Err(format!("unknown ramp [ramp.{extra}]"));
    }
    let take = |table: &mut BTreeMap<String, String>, section: &str, key: &str| -> Result<Rgb, String> {
        hex(&table.remove(key).ok_or_else(|| format!("[{section}] has no {key}"))?)
    };
    let done = |table: &BTreeMap<String, String>, section: &str| match table.keys().next() {
        Some(k) => Err(format!("[{section}] has an unknown key {k}")),
        None => Ok(()),
    };
    let mut c = f.colour;
    let colour = Colours {
        lake: take(&mut c, "colour", "lake")?,
        salt: take(&mut c, "colour", "salt")?,
        river: take(&mut c, "colour", "river")?,
        ice: take(&mut c, "colour", "ice")?,
        sea_ice: take(&mut c, "colour", "sea_ice")?,
        coast_land: take(&mut c, "colour", "coast_land")?,
        coast_sea: take(&mut c, "colour", "coast_sea")?,
        lifeless_land: take(&mut c, "colour", "lifeless_land")?,
        lifeless_sea: take(&mut c, "colour", "lifeless_sea")?,
    };
    done(&c, "colour")?;
    let mut b = f.boundary;
    let boundary = Boundaries {
        spreading: take(&mut b, "boundary", "spreading")?,
        subduction: take(&mut b, "boundary", "subduction")?,
        collision: take(&mut b, "boundary", "collision")?,
        island_arc: take(&mut b, "boundary", "island_arc")?,
    };
    done(&b, "boundary")?;
    let mut p = f.plants;
    let plants = Plants {
        forest: take(&mut p, "plants", "forest")?,
        herbs: take(&mut p, "plants", "herbs")?,
        mats: take(&mut p, "plants", "mats")?,
        dark: take(&mut p, "plants", "dark")?,
        pale: take(&mut p, "plants", "pale")?,
        bark: take(&mut p, "plants", "bark")?,
        straw: take(&mut p, "plants", "straw")?,
    };
    done(&p, "plants")?;
    let mut k = f.contour;
    let contour = Contour {
        land_dark: take(&mut k, "contour", "land_dark")?,
        land_light: take(&mut k, "contour", "land_light")?,
        sea_dark: take(&mut k, "contour", "sea_dark")?,
        sea_light: take(&mut k, "contour", "sea_light")?,
    };
    done(&k, "contour")?;
    let coast = f.coast.into_iter().map(|c| Ok((c.id, hex(&c.colour)?))).collect::<Result<Vec<_>, String>>()?;
    if coast.is_empty() {
        return Err("no [[coast]] colours".into());
    }
    Ok(Palette { ocean, land, precip, temp, soil, sea, colour, boundary, coast, plants, contour })
}

/// The compiled-in palette.
pub const TEXT: &str = include_str!("../../sim/data/palette.toml");

/// The compiled-in palette, parsed once.
fn compiled() -> &'static Palette {
    static P: OnceLock<Palette> = OnceLock::new();
    P.get_or_init(|| parse(TEXT).unwrap_or_else(|e| panic!("data/palette.toml: {e}")))
}

/// The palette.
#[cfg(not(feature = "palette-reload"))]
pub fn get() -> &'static Palette {
    compiled()
}

/// How many times the palette has been replaced: always 0 unless the
/// `palette-reload` feature is on. The app's legend rebuilds when it moves.
#[cfg(not(feature = "palette-reload"))]
pub fn generation() -> u32 {
    0
}

#[cfg(feature = "palette-reload")]
pub use live::{generation, get, replace};

/// Dev builds only (`palette-reload`, switched on by the app's `dev`
/// feature): the app re-reads `data/palette.toml` when it changes on disk
/// and hands the text to [`replace`]. The sim itself never reads files, and
/// every colour here is visual, so a reload can't change a world's history.
///
/// Each replaced palette is leaked (a few KB per save of the file), so
/// `get` can keep returning `&'static`. Readers cache the palette per
/// thread with the generation they saw, so the per-cell calls in
/// `render.rs` read one atomic, not a lock.
#[cfg(feature = "palette-reload")]
mod live {
    use super::{Palette, compiled, parse};
    use std::cell::Cell;
    use std::sync::RwLock;
    use std::sync::atomic::{AtomicU32, Ordering};

    static GENERATION: AtomicU32 = AtomicU32::new(0);
    static CURRENT: RwLock<Option<&'static Palette>> = RwLock::new(None);

    thread_local! {
        static SEEN: Cell<Option<(u32, &'static Palette)>> = const { Cell::new(None) };
    }

    pub fn get() -> &'static Palette {
        let g = GENERATION.load(Ordering::Acquire);
        SEEN.with(|seen| match seen.get() {
            Some((sg, p)) if sg == g => p,
            _ => {
                let p = CURRENT.read().unwrap_or_else(|e| e.into_inner()).unwrap_or_else(compiled);
                seen.set(Some((g, p)));
                p
            }
        })
    }

    pub fn generation() -> u32 {
        GENERATION.load(Ordering::Acquire)
    }

    /// Replace the palette with one parsed from `text`. A file that fails
    /// to parse changes nothing and returns the error.
    pub fn replace(text: &str) -> Result<(), String> {
        let new: &'static Palette = Box::leak(Box::new(parse(text)?));
        *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(new);
        GENERATION.fetch_add(1, Ordering::Release);
        Ok(())
    }
}
