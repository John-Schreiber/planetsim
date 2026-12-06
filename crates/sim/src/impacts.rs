//! Bombardment: asteroid and comet impacts.
//!
//! Impacts arrive as a Poisson process with a power-law size distribution
//! (cumulative N(>D) ∝ D^−b). Each one digs a crater and lays an ejecta
//! blanket (volume-conserving), and comets deliver water to the oceans.
//! Crater changes are surface loads, so big basins rebound flexurally.

use crate::dmath::DetMath;
use crate::mesh::{Mesh, V3, dot};
use crate::rng::Rng;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ImpactParams {
    /// Impacts per Myr of bodies at least `min_diameter_km` across.
    pub rate_per_myr: f64,
    pub min_diameter_km: f64,
    pub max_diameter_km: f64,
    /// Cumulative size-distribution slope b in N(>D) ∝ D^−b (~2).
    pub size_exponent: f64,
    /// Final crater diameter per impactor diameter (~10–20).
    pub crater_ratio: f64,
    /// Complex-crater depth (Pike): depth_km = a · D_crater_km^b.
    pub depth_coefficient_km: f64,
    pub depth_exponent: f64,
    /// Share of impactors that are comets.
    pub comet_fraction: f64,
    pub comet_density_kg_m3: f64,
    /// Water as a share of comet mass.
    pub comet_water_fraction: f64,
    pub water_density_kg_m3: f64,
    pub asteroid_density_kg_m3: f64,
    /// Bodies smaller than this × surface pressure (bar) break up and
    /// airburst: no crater (Venus at 90 bar has none under ~2 km craters).
    pub shielding_km_per_bar: f64,
    /// Dust lofted per kg of impactor (ejecta fines, vaporized rock).
    pub dust_mass_ratio: f64,
    /// Time impact dust stays aloft.
    pub dust_residence_yr: f64,
    /// Life killed near a strike: share lost at ground zero, out to this
    /// many crater radii (fireball, ejecta blanket), tapering to the edge.
    pub local_kill: f64,
    pub local_kill_radii: f64,
    /// Impactor size whose global die-off is 1 − 1/e (63 %) of exposed
    /// life; the share scales with energy, 1 − exp(−(D / this)³).
    pub extinction_diameter_km: f64,
    /// Shares spared of the global die-off: vent chemotrophs (sheltered,
    /// fed from below) and single-celled life (fast, numerous, dormant).
    pub vent_survival: f64,
    pub microbe_survival: f64,
    /// Large bodies fare worse: survival is raised to the power 1 + this ×
    /// (log10 body mass in kg, above 1 kg).
    pub impact_size_exponent: f64,
    /// Impact dust column (kg/m²) producing a 63 % peak impact winter.
    pub winter_column_kg_m2: f64,
    /// Maximum share of exposed life killed by a saturated impact winter.
    pub winter_kill: f64,
    /// Extra impact-winter exposure of photosynthetic surface producers
    /// (sunlight blockage), relative.
    pub winter_photo_factor: f64,
    /// How much worse thermal specialists fare in an impact winter: exposure
    /// scales as (reference_tolerance_k / effective_tolerance)^this.
    pub winter_specialist_exponent: f64,
}

impl Default for ImpactParams {
    fn default() -> Self {
        ImpactParams {
            rate_per_myr: 0.1,
            min_diameter_km: 5.0,
            max_diameter_km: 300.0,
            size_exponent: 2.0,
            crater_ratio: 15.0,
            depth_coefficient_km: 0.196,
            depth_exponent: 0.301,
            comet_fraction: 0.2,
            comet_density_kg_m3: 600.0,
            comet_water_fraction: 0.4,
            water_density_kg_m3: 1000.0,
            asteroid_density_kg_m3: 3000.0,
            shielding_km_per_bar: 0.05,
            dust_mass_ratio: 5.0,
            dust_residence_yr: 2.0,
            local_kill: 0.98,
            local_kill_radii: 4.0,
            extinction_diameter_km: 12.0,
            vent_survival: 0.9,
            microbe_survival: 0.6,
            impact_size_exponent: 0.3,
            winter_column_kg_m2: 30.0,
            winter_kill: 0.6,
            winter_photo_factor: 1.5,
            winter_specialist_exponent: 0.5,
        }
    }
}

impl ImpactParams {
    /// Share of exposed life an impact of `diameter_km` kills worldwide
    /// (before each lineage's survival), by impact energy ∝ D³.
    pub fn global_kill(&self, diameter_km: f64) -> f64 {
        let x = diameter_km / self.extinction_diameter_km.max(1e-6);
        1.0 - (-x * x * x).exp_d()
    }

    /// Peak impact-winter severity (0–1) from an airborne dust column
    /// (`dust_kg_m2`, kg/m²), saturating exponentially.
    pub fn winter_severity(&self, dust_kg_m2: f64) -> f64 {
        if dust_kg_m2 <= 0.0 || self.winter_kill <= 0.0 {
            return 0.0;
        }
        1.0 - (-dust_kg_m2 / self.winter_column_kg_m2.max(1e-6)).exp_d()
    }
}

/// One impact that happened.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Impact {
    pub pos: V3,
    pub diameter_km: f64,
    pub comet: bool,
    /// Water delivered, m³.
    pub water_m3: f64,
    pub mass_kg: f64,
    /// Broke up in the atmosphere: no crater.
    pub airburst: bool,
    pub time_yr: f64,
}

/// Draw this step's impacts under an atmosphere of `pressure_bar`.
pub fn sample(p: &ImpactParams, rng: &mut Rng, dt_yr: f64, time_yr: f64, pressure_bar: f64) -> Vec<Impact> {
    let mean = p.rate_per_myr * dt_yr / 1e6;
    // Poisson count by inversion (small means) or normal approximation.
    let count = if mean < 30.0 {
        let (limit, mut k, mut prod) = ((-mean).exp_d(), 0usize, rng.f64());
        while prod > limit {
            k += 1;
            prod *= rng.f64();
        }
        k
    } else {
        let z = (-2.0 * rng.f64().max(1e-12).ln_d()).sqrt() * (2.0 * std::f64::consts::PI * rng.f64()).cos_d();
        (mean + mean.sqrt() * z).round().max(0.0) as usize
    };
    (0..count)
        .map(|_| {
            // Truncated power law: invert the cumulative distribution.
            let (lo, hi, b) = (p.min_diameter_km, p.max_diameter_km.max(p.min_diameter_km), p.size_exponent.max(1e-3));
            let (flo, fhi) = (lo.powf_d(-b), hi.powf_d(-b));
            let d = (flo - rng.f64() * (flo - fhi)).powf_d(-1.0 / b);
            impact(p, rng.unit_vector(), d, rng.f64() < p.comet_fraction, time_yr, pressure_bar)
        })
        .collect()
}

/// An impact of a given size at a given place.
pub fn impact(p: &ImpactParams, pos: V3, diameter_km: f64, comet: bool, time_yr: f64, pressure_bar: f64) -> Impact {
    let r = diameter_km * 500.0;
    let volume = 4.0 / 3.0 * std::f64::consts::PI * r * r * r;
    let density = if comet { p.comet_density_kg_m3 } else { p.asteroid_density_kg_m3 };
    // Water arrives either way: an airbursting comet rains it out.
    let water_m3 = if comet { volume * p.comet_density_kg_m3 * p.comet_water_fraction / p.water_density_kg_m3 } else { 0.0 };
    let airburst = diameter_km < p.shielding_km_per_bar * pressure_bar;
    Impact { pos, diameter_km, comet, water_m3, mass_kg: volume * density, airburst, time_yr }
}

/// Dig the crater and lay the ejecta: a parabolic bowl inside the rim and an
/// ejecta blanket thinning as (distance / radius)^−3 out to three radii,
/// which balances the excavated volume.
pub fn apply_crater(mesh: &Mesh, elevation: &mut [f64], p: &ImpactParams, imp: &Impact, radius_m: f64) {
    let crater_km = imp.diameter_km * p.crater_ratio;
    let depth = p.depth_coefficient_km * crater_km.powf_d(p.depth_exponent) * 1000.0;
    let rim_angle = crater_km * 500.0 / radius_m;
    let ejecta = 0.375 * depth;
    let cos_limit = (3.0 * rim_angle).min(std::f64::consts::PI).cos_d();
    for (i, &q) in mesh.pos.iter().enumerate() {
        let c = dot(q, imp.pos);
        if c < cos_limit {
            continue;
        }
        let x = c.clamp(-1.0, 1.0).acos_d() / rim_angle;
        elevation[i] += if x < 1.0 { -depth * (1.0 - x * x) } else { ejecta / (x * x * x) };
    }
}
