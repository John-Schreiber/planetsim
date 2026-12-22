//! Units as types (DESIGN.md 17a, step 2).
//!
//! Two layers, both outside the simulation's arithmetic:
//!
//! - **Core (`uom`, compile time).** A stored quantity is an [`In<U>`]: an
//!   `f64` held in the unit `U`, where `U` is one of the unit types below.
//!   Each unit type names its dimension and SI factor through `uom`, so the
//!   compiler keeps a µbar from being stored where a bar belongs, and a rate
//!   per Myr where a rate per year belongs; changing unit takes a named
//!   method that does the same arithmetic the plain code did.
//!
//!   The value is *not* kept as a `uom::Quantity`. `uom` stores SI base
//!   units, and a round trip through them is not exact: 3 µbar becomes
//!   0.30000000000000004 Pa and comes back as 3.0000000000000004 µbar, and
//!   about one value in ten fails a µbar, bar or Myr round trip. Stored
//!   that way, state that is updated every step (CO2, oxygen) would drift
//!   from what the plain-`f64` code computed. `In<U>` keeps the bits the
//!   plain code had: it is `#[repr(transparent)]`, serializes as a bare
//!   `f64` (snapshots unchanged), and its operators are the `f64` ones.
//!
//! - **Edges (`iridium-units`, run time)**, in [`edge`]: knob units are
//!   checked against these types, values with units in scenario files and
//!   overrides are converted once at load, and the UI scales values for
//!   display. See there.
//!
//! Every knob declares a unit type in the knob table (`knobs.rs`). A knob
//! whose field is an `In<U>` must declare that same `U`, or the table does
//! not compile; a knob whose field is still a plain `f64` declares the unit
//! the field will get when it is typed.

pub mod edge;

use std::fmt;
use std::marker::PhantomData;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

use uom::si::Quantity;
use uom::si::f64 as q;
use uom::typenum::Integer;

// ------------------------------------------------------------ uom side

/// The simulation's year: 365 days, the one year length used everywhere
/// (`uom`'s `year`, `climate::SECONDS_PER_YEAR`, and `yr` in `units::edge`).
pub const SECONDS_PER_YEAR: f64 = 365.0 * 86_400.0;

/// Units `uom` lacks, in the simulation's conventions. A year is 365 days
/// everywhere: `uom`'s `year`, [`SECONDS_PER_YEAR`], and `yr` as
/// `edge` reads it (overriding `iridium-units`' Julian year).
pub mod extra {
    pub mod pressure {
        unit! {
            system: uom::si;
            quantity: uom::si::pressure;
            @microbar: 1.0E-1; "µbar", "microbar", "microbars";
        }
    }
    pub mod time {
        unit! {
            system: uom::si;
            quantity: uom::si::time;
            @kiloyear: 3.1536E10; "kyr", "kiloyear", "kiloyears";
            @megayear: 3.1536E13; "Myr", "megayear", "megayears";
            @gigayear: 3.1536E16; "Gyr", "gigayear", "gigayears";
        }
    }
}

/// What a unit is in SI: dimension exponents and the factor (and offset,
/// for °C) taking a value in the unit to SI base units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiInfo {
    /// Twice the exponents of length, mass, time, current, temperature,
    /// amount and luminous intensity (twice, so square roots fit).
    pub half_dims: [i32; 7],
    pub scale: f64,
    pub offset: f64,
}

impl SiInfo {
    fn of<D: uom::si::Dimension + ?Sized>(one: Quantity<D, uom::si::SI<f64>, f64>) -> SiInfo {
        let dims = [
            D::L::to_i32(),
            D::M::to_i32(),
            D::T::to_i32(),
            D::I::to_i32(),
            D::Th::to_i32(),
            D::N::to_i32(),
            D::J::to_i32(),
        ];
        SiInfo { half_dims: dims.map(|d| 2 * d), scale: one.value, offset: 0.0 }
    }

    /// The square root of a unit, given its square.
    fn sqrt(self) -> SiInfo {
        SiInfo { half_dims: self.half_dims.map(|d| d / 2), scale: self.scale.sqrt(), offset: 0.0 }
    }
}

/// A unit the simulation stores values in.
pub trait SimUnit: 'static {
    /// The unit as the UI shows it and `edge::parse_unit` reads it.
    const SYMBOL: &'static str;
    /// Dimension and SI factor, from `uom`. `None` for a unit that depends
    /// on another knob (the stream-power erodibility).
    fn si() -> Option<SiInfo>;
}

macro_rules! sim_units {
    ($( $(#[$m:meta])* $name:ident = $sym:literal, $how:ident $(($e:expr))?; )*) => {
        $(
            $(#[$m])*
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
            pub struct $name;
            impl SimUnit for $name {
                const SYMBOL: &'static str = $sym;
                fn si() -> Option<SiInfo> {
                    sim_units!(@ $how $($e)?)
                }
            }
        )*
    };
    (@ q $e:expr) => { Some(SiInfo::of($e)) };
    (@ sqrt $e:expr) => { Some(SiInfo::of($e).sqrt()) };
    (@ celsius) => {{
        use uom::si::thermodynamic_temperature::degree_celsius as c;
        let zero = q::ThermodynamicTemperature::new::<c>(0.0);
        let one = q::ThermodynamicTemperature::new::<c>(1.0);
        Some(SiInfo { scale: one.value - zero.value, offset: zero.value, ..SiInfo::of(zero) })
    }};
    (@ unchecked) => { None };
}

// Building blocks for the unit definitions below.
fn ratio() -> q::Ratio {
    q::Ratio::new::<uom::si::ratio::ratio>(1.0)
}
fn m(x: f64) -> q::Length {
    q::Length::new::<uom::si::length::meter>(x)
}
fn km() -> q::Length {
    q::Length::new::<uom::si::length::kilometer>(1.0)
}
fn cm() -> q::Length {
    q::Length::new::<uom::si::length::centimeter>(1.0)
}
fn m2() -> q::Area {
    q::Area::new::<uom::si::area::square_meter>(1.0)
}
fn kg() -> q::Mass {
    q::Mass::new::<uom::si::mass::kilogram>(1.0)
}
fn g() -> q::Mass {
    q::Mass::new::<uom::si::mass::gram>(1.0)
}
fn s() -> q::Time {
    q::Time::new::<uom::si::time::second>(1.0)
}
fn h() -> q::Time {
    q::Time::new::<uom::si::time::hour>(1.0)
}
fn day() -> q::Time {
    q::Time::new::<uom::si::time::day>(1.0)
}
fn yr() -> q::Time {
    q::Time::new::<uom::si::time::year>(1.0)
}
fn kyr(x: f64) -> q::Time {
    q::Time::new::<extra::time::kiloyear>(x)
}
fn myr() -> q::Time {
    q::Time::new::<extra::time::megayear>(1.0)
}
fn gyr() -> q::Time {
    q::Time::new::<extra::time::gigayear>(1.0)
}
fn dk() -> q::TemperatureInterval {
    q::TemperatureInterval::new::<uom::si::temperature_interval::kelvin>(1.0)
}
fn w() -> q::Power {
    q::Power::new::<uom::si::power::watt>(1.0)
}
fn bar() -> q::Pressure {
    q::Pressure::new::<uom::si::pressure::bar>(1.0)
}
fn ubar() -> q::Pressure {
    q::Pressure::new::<extra::pressure::microbar>(1.0)
}
fn deg() -> q::Angle {
    q::Angle::new::<uom::si::angle::degree>(1.0)
}

sim_units! {
    // ------------------------------------------------- dimensionless
    /// A plain number: a fraction, coefficient, exponent or count.
    One = "", q(ratio());
    /// A multiplier relative to something named in the knob's doc.
    Times = "×", q(ratio());
    TimesStart = "× start", q(ratio());
    TimesEarth = "× Earth", q(ratio());
    Cells = "cells", q(ratio());
    Rings = "rings", q(ratio());
    Regions = "regions", q(ratio());
    Steps = "steps", q(ratio());
    PlateSteps = "plate steps", q(ratio());
    Levels = "levels", q(ratio());
    EFolds = "e-folds", q(ratio());
    /// Population density relative to a region's capacity.
    Density = "density", q(ratio());
    /// Base-10 logarithm of a mass in kg.
    Log10Kg = "log10 kg", q(ratio());
    /// A slope.
    MPerM = "m/m", q(m(1.0) / m(1.0));

    // ------------------------------------------------- length, mass
    M = "m", q(m(1.0));
    Km = "km", q(km());
    /// A mass: stock fields (a total per leaf).
    Kg = "kg", q(kg());
    /// A volume: stock fields (a total per leaf).
    M3 = "m³", q(m2() * m(1.0));
    KgPerM2 = "kg/m²", q(kg() / m2());
    KgPerM3 = "kg/m³", q(kg() / (m2() * m(1.0)));
    /// Albedo per areal mass of dust.
    M2PerG = "1/(g/m²)", q(m2() / g());
    PerM = "1/m", q(1.0 / m(1.0));
    PerKm = "1/km", q(1.0 / km());

    // ------------------------------------------------- time and rates
    Sec = "s", q(s());
    Hours = "h", q(h());
    Days = "days", q(day());
    Yr = "yr", q(yr());
    Kyr = "kyr", q(kyr(1.0));
    Myr = "Myr", q(myr());
    Gyr = "Gyr", q(gyr());
    PerS = "1/s", q(1.0 / s());
    PerYr = "1/yr", q(1.0 / yr());
    PerMyr = "1/Myr", q(1.0 / myr());
    SPerM = "s/m", q(s() / m(1.0));
    MPerS = "m/s", q(m(1.0) / s());
    MPerYr = "m/yr", q(m(1.0) / yr());
    CmPerYr = "cm/yr", q(cm() / yr());
    MPerMyr = "m/Myr", q(m(1.0) / myr());
    M2PerYr = "m²/yr", q(m2() / yr());
    M3PerYr = "m³/yr", q(m2() * m(1.0) / yr());
    /// Per unit of rain rate.
    YrPerM = "1/(m/yr)", q(yr() / m(1.0));
    /// Per unit of deposition rate.
    KyrPerM = "1/(m/kyr)", q(kyr(1.0) / m(1.0));
    /// Washout rate per unit of rain rate.
    PerDayPerMPerYr = "(1/d)/(m/yr)", q(yr() / (day() * m(1.0)));
    /// Dust flux per cube of wind speed.
    MPerYrPerMPerS3 = "(m/yr)/(m/s)³", q((m(1.0) / yr()) / ((m(1.0) / s()) * (m(1.0) / s()) * (m(1.0) / s())));
    /// Ocean-floor subsidence ∝ √age.
    MPerSqrtMyr = "m/√Myr", sqrt(m2() / myr());
    /// Random walk of a pole direction.
    DegPerSqrtMyr = "°/√Myr", sqrt(deg() * deg() / myr());
    /// Stream-power erodibility: its unit depends on the discharge exponent.
    StreamPowerK = "m^(1-3m)/yr", unchecked;

    // ------------------------------------------------- temperature
    /// A temperature difference.
    Kelvin = "K", q(dk());
    /// A temperature (thermodynamic, with the 273.15 K offset).
    Celsius = "°C", celsius;
    PerK = "1/K", q(1.0 / dk());
    KPerKm = "K/km", q(dk() / km());
    KPerMPerS = "K/(m/s)", q(dk() / (m(1.0) / s()));
    MPerYrPerK = "m/yr/K", q(m(1.0) / (yr() * dk()));

    // ------------------------------------------------- energy, pressure
    WPerM = "W/m", q(w() / m(1.0));
    WPerM2 = "W/m²", q(w() / m2());
    WPerM2PerK = "W/m²/K", q(w() / (m2() * dk()));
    /// Methane forcing ∝ √pressure.
    WPerM2PerSqrtUbar = "W/m²/√µbar", sqrt((w() / m2()) * (w() / m2()) / ubar());
    Bar = "bar", q(bar());
    Microbar = "µbar", q(ubar());
    MicrobarPerYr = "µbar/yr", q(ubar() / yr());
    KmPerBar = "km/bar", q(km() / bar());

    // ------------------------------------------------- angle
    Deg = "°", q(deg());
}

/// The unit type for a knob's unit text (see `knobs.rs`). Unit text with no
/// type here doesn't compile; add the unit above and an arm here.
#[macro_export]
macro_rules! unit_of {
    ("") => { $crate::units::One };
    ("×") => { $crate::units::Times };
    ("× start") => { $crate::units::TimesStart };
    ("× Earth") => { $crate::units::TimesEarth };
    ("cells") => { $crate::units::Cells };
    ("rings") => { $crate::units::Rings };
    ("regions") => { $crate::units::Regions };
    ("steps") => { $crate::units::Steps };
    ("plate steps") => { $crate::units::PlateSteps };
    ("levels") => { $crate::units::Levels };
    ("e-folds") => { $crate::units::EFolds };
    ("density") => { $crate::units::Density };
    ("log10 kg") => { $crate::units::Log10Kg };
    ("m/m") => { $crate::units::MPerM };
    ("m") => { $crate::units::M };
    ("km") => { $crate::units::Km };
    ("kg") => { $crate::units::Kg };
    ("m³") => { $crate::units::M3 };
    ("kg/m²") => { $crate::units::KgPerM2 };
    ("kg/m³") => { $crate::units::KgPerM3 };
    ("1/(g/m²)") => { $crate::units::M2PerG };
    ("1/m") => { $crate::units::PerM };
    ("1/km") => { $crate::units::PerKm };
    ("h") => { $crate::units::Hours };
    ("days") => { $crate::units::Days };
    ("yr") => { $crate::units::Yr };
    ("kyr") => { $crate::units::Kyr };
    ("Myr") => { $crate::units::Myr };
    ("Gyr") => { $crate::units::Gyr };
    ("1/s") => { $crate::units::PerS };
    ("1/yr") => { $crate::units::PerYr };
    ("1/Myr") => { $crate::units::PerMyr };
    ("s/m") => { $crate::units::SPerM };
    ("m/s") => { $crate::units::MPerS };
    ("m/yr") => { $crate::units::MPerYr };
    ("cm/yr") => { $crate::units::CmPerYr };
    ("m/Myr") => { $crate::units::MPerMyr };
    ("m²/yr") => { $crate::units::M2PerYr };
    ("m³/yr") => { $crate::units::M3PerYr };
    ("1/(m/yr)") => { $crate::units::YrPerM };
    ("1/(m/kyr)") => { $crate::units::KyrPerM };
    ("(1/d)/(m/yr)") => { $crate::units::PerDayPerMPerYr };
    ("(m/yr)/(m/s)³") => { $crate::units::MPerYrPerMPerS3 };
    ("m/√Myr") => { $crate::units::MPerSqrtMyr };
    ("°/√Myr") => { $crate::units::DegPerSqrtMyr };
    ("m^(1-3m)/yr") => { $crate::units::StreamPowerK };
    ("K") => { $crate::units::Kelvin };
    ("°C") => { $crate::units::Celsius };
    ("1/K") => { $crate::units::PerK };
    ("K/km") => { $crate::units::KPerKm };
    ("K/(m/s)") => { $crate::units::KPerMPerS };
    ("m/yr/K") => { $crate::units::MPerYrPerK };
    ("W/m²") => { $crate::units::WPerM2 };
    ("W/m²/K") => { $crate::units::WPerM2PerK };
    ("W/m²/√µbar") => { $crate::units::WPerM2PerSqrtUbar };
    ("bar") => { $crate::units::Bar };
    ("µbar") => { $crate::units::Microbar };
    ("µbar/yr") => { $crate::units::MicrobarPerYr };
    ("km/bar") => { $crate::units::KmPerBar };
    ("°") => { $crate::units::Deg };
}
pub use crate::unit_of;

// ------------------------------------------------------------ In<U>

/// A value stored in the unit `U`. Arithmetic is plain `f64` arithmetic,
/// so typed code computes the same bits as the untyped code it replaces.
/// Adding, subtracting and comparing need the same unit; dividing two of
/// them gives a plain ratio; scaling by a plain number keeps the unit. A
/// change of unit is a named method (e.g. [`In::<Microbar>::in_bar`]).
#[repr(transparent)]
pub struct In<U> {
    v: f64,
    unit: PhantomData<U>,
}

impl<U> In<U> {
    pub const fn new(v: f64) -> Self {
        In { v, unit: PhantomData }
    }

    /// The bare number, in `U`. For DetMath calls and mixed formulas.
    pub const fn get(self) -> f64 {
        self.v
    }

    /// `f64::max` on the values.
    pub fn max(self, o: Self) -> Self {
        In::new(self.v.max(o.v))
    }

    /// `f64::min` on the values.
    pub fn min(self, o: Self) -> Self {
        In::new(self.v.min(o.v))
    }
}

impl In<Microbar> {
    /// The same pressure in bar (× 1e-6, as the untyped code did).
    pub fn in_bar(self) -> In<Bar> {
        In::new(self.v * 1e-6)
    }
}

impl<U> Clone for In<U> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<U> Copy for In<U> {}
impl<U> Default for In<U> {
    fn default() -> Self {
        In::new(0.0)
    }
}
impl<U> PartialEq for In<U> {
    fn eq(&self, o: &Self) -> bool {
        self.v == o.v
    }
}
impl<U> PartialOrd for In<U> {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        self.v.partial_cmp(&o.v)
    }
}
/// Prints like the bare `f64`, so debug output is unchanged.
impl<U> fmt::Debug for In<U> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.v, f)
    }
}
/// The bare number (format options apply to it).
impl<U> fmt::Display for In<U> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.v, f)
    }
}
impl<U> serde::Serialize for In<U> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_f64(self.v)
    }
}
impl<'de, U> serde::Deserialize<'de> for In<U> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        f64::deserialize(d).map(In::new)
    }
}

impl<U> Add for In<U> {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        In::new(self.v + o.v)
    }
}
impl<U> Sub for In<U> {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        In::new(self.v - o.v)
    }
}
impl<U> AddAssign for In<U> {
    fn add_assign(&mut self, o: Self) {
        self.v += o.v;
    }
}
impl<U> SubAssign for In<U> {
    fn sub_assign(&mut self, o: Self) {
        self.v -= o.v;
    }
}
impl<U> Neg for In<U> {
    type Output = Self;
    fn neg(self) -> Self {
        In::new(-self.v)
    }
}
impl<U> Mul<f64> for In<U> {
    type Output = Self;
    fn mul(self, k: f64) -> Self {
        In::new(self.v * k)
    }
}
impl<U> Mul<In<U>> for f64 {
    type Output = In<U>;
    fn mul(self, x: In<U>) -> In<U> {
        In::new(self * x.v)
    }
}
impl<U> Div<f64> for In<U> {
    type Output = Self;
    fn div(self, k: f64) -> Self {
        In::new(self.v / k)
    }
}
impl<U> Div for In<U> {
    type Output = f64;
    fn div(self, o: Self) -> f64 {
        self.v / o.v
    }
}

// ------------------------------------------------------------ knob fields

/// A field a knob reads and writes. Plain numbers accept any declared unit
/// (they are not typed yet); an `In<U>` accepts only its own `U`, so the
/// knob table and the field's type cannot disagree.
pub trait KnobField<U> {
    fn knob_get(&self) -> f64;
    fn knob_set(&mut self, v: f64);
}

impl<U> KnobField<U> for f64 {
    fn knob_get(&self) -> f64 {
        *self
    }
    fn knob_set(&mut self, v: f64) {
        *self = v;
    }
}

macro_rules! int_knob_field {
    ($($t:ty),*) => {$(
        impl<U> KnobField<U> for $t {
            fn knob_get(&self) -> f64 {
                *self as f64
            }
            fn knob_set(&mut self, v: f64) {
                *self = v as $t;
            }
        }
    )*};
}
int_knob_field!(u32, usize);

impl<U: SimUnit> KnobField<U> for In<U> {
    fn knob_get(&self) -> f64 {
        self.v
    }
    fn knob_set(&mut self, v: f64) {
        self.v = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_arithmetic_is_f64_arithmetic() {
        let (a, b) = (In::<Microbar>::new(280.0), In::<Microbar>::new(0.7));
        assert_eq!((a + b).get().to_bits(), (280.0f64 + 0.7).to_bits());
        assert_eq!(((a + b).in_bar()).get().to_bits(), ((280.0f64 + 0.7) * 1e-6).to_bits());
        assert_eq!(a / b, 280.0 / 0.7);
        assert_eq!((a * 8.0).get(), 2240.0);
    }

    #[test]
    fn serializes_as_bare_f64() {
        let x = In::<Bar>::new(0.21);
        assert_eq!(postcard::to_stdvec(&x).unwrap(), postcard::to_stdvec(&0.21f64).unwrap());
        assert_eq!(format!("{x:?}"), format!("{:?}", 0.21f64));
    }

    #[test]
    fn uom_factors() {
        let ub = Microbar::si().unwrap();
        assert_eq!(ub.half_dims, [-2, 2, -4, 0, 0, 0, 0]);
        assert!((ub.scale - 0.1).abs() < 1e-15);
        let c = Celsius::si().unwrap();
        assert_eq!((c.scale, c.offset), (1.0, 273.15));
        let s = MPerSqrtMyr::si().unwrap();
        assert_eq!(s.half_dims, [2, 0, -1, 0, 0, 0, 0]);
        assert!(StreamPowerK::si().is_none());
    }

    /// The reason values are not stored as `uom` quantities.
    #[test]
    fn uom_round_trip_is_not_exact() {
        let x = q::Pressure::new::<extra::pressure::microbar>(3.0);
        assert_ne!(x.get::<extra::pressure::microbar>(), 3.0);
    }
}
