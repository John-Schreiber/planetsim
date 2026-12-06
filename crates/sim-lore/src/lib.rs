//! Natural-history lore, specimen plates, vegetation stands, chronicles and
//! ensemble forecasts built on top of [`sim`].
//!
//! Everything here is a read-only view (or cloned-branch forecast) over
//! `sim::World` and `sim::evolution::Evolution`: nothing in `sim` depends on
//! `sim-lore`.

pub mod chronicle;
pub mod encyclopedia;
pub mod fieldguide;
pub mod forecast;
pub mod look;
pub mod plate;
pub mod stand;

pub use encyclopedia::EncyclopediaExt;
pub use fieldguide::FieldGuideExt;
pub use forecast::ForecastExt;
pub use look::LookExt;
pub use plate::PlateExt;
pub use stand::StandExt;

/// Re-export of all extension traits on `sim::evolution::Evolution` and
/// `sim::World`.
pub mod prelude {
    pub use crate::encyclopedia::EncyclopediaExt;
    pub use crate::fieldguide::FieldGuideExt;
    pub use crate::forecast::ForecastExt;
    pub use crate::look::LookExt;
    pub use crate::plate::PlateExt;
    pub use crate::stand::StandExt;
}
