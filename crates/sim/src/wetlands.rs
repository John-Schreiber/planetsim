//! Wetlands and peatlands (0e step W, `docs/port-plan-0d0e.md` §4.5).
//!
//! `wetland_fraction` (0–1 per leaf, derived) comes from:
//! - water surplus (soil wetness / moisture above `moisture_min`),
//! - flatness (`exp(-(slope / slope_ref)^2)`),
//! - low drainage permeability (till and granite hold water; gravel drains),
//! - glacial disruption (inside the glacial record: kettle / inter-drumlin hollows),
//! - lake fringes (leaves holding or bordering lakes).
//!
//! `peat_m` (m per leaf, stored stock) follows Clymo (1984):
//! `dP/dt = growth * wetland_fraction * cover - decay * P`,
//! integrated analytically so large ticks stay stable and depth settles at
//! `growth * wetland_fraction * cover / decay`. Active grounded ice strips
//! peat to `0.0`.

use rayon::prelude::*;
use sim_space::Space;

use crate::cryosphere::GlacialRecord;
use crate::dmath::DetMath;

/// Wetland and peatland parameters (`wetlands.*` knobs in `data/knobs/surface.toml`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WetlandParams {
    /// Reference slope for flatness (`exp(-(slope / slope_ref)^2)`), matching
    /// `microclimate.toml`'s `wetland_slope`.
    pub slope_ref: f64,
    /// Minimum soil moisture / water surplus threshold (0–1).
    pub moisture_min: f64,
    /// Additive wetland boost on glaciated / till-draped flat wet ground (0–1).
    pub glacial_boost: f64,
    /// Additive wetland boost on flat wet ground holding or bordering lakes (0–1).
    pub lake_boost: f64,
    /// Peat accumulation rate at full plant cover and wetland_fraction = 1, m/yr.
    pub peat_growth_m_per_yr: f64,
    /// Clymo (1984) decay rate proportional to peat thickness, 1/yr.
    pub peat_decay_per_yr: f64,
    /// Maximum peat thickness cap, m.
    pub peat_cap_m: f64,
}

impl Default for WetlandParams {
    fn default() -> Self {
        WetlandParams {
            slope_ref: 0.02,
            moisture_min: 0.35,
            glacial_boost: 0.25,
            lake_boost: 0.35,
            peat_growth_m_per_yr: 5.0e-4,
            peat_decay_per_yr: 1.0e-4,
            peat_cap_m: 12.0,
        }
    }
}

/// Read-only inputs to [`update_wetlands`].
pub struct WetlandInputs<'a> {
    pub space: &'a Space,
    pub elevation: &'a [f64],
    pub sea: f64,
    pub radius_m: f64,
    /// Soil moisture / water surplus (0–1) per leaf.
    pub moisture: &'a [f64],
    /// Vegetation cover (0–1) per leaf.
    pub vegetation: &'a [f64],
    /// Drainage permeability (0–1; 0 = impermeable, 1 = free-draining) per leaf.
    pub permeability: &'a [f64],
    /// Grounded ice thickness (m) per leaf.
    pub ice: &'a [f64],
    /// Ice cover threshold (m), matching `IceParams::cover_m`.
    pub ice_cover_m: f64,
    /// Glacial history record per leaf (may be empty if ice has not run).
    pub glacial_record: &'a [GlacialRecord],
    /// Standing lake fraction (0–1) per leaf (may be empty).
    pub lake_fraction: &'a [f64],
}

/// Threshold above which a leaf counts as holding a lake for fringe boosts.
const LAKE_FRINGE_MIN: f64 = 0.05;

/// Update per-leaf `wetland_fraction` and `peat_m` deterministically.
pub fn update_wetlands(
    p: &WetlandParams,
    inp: &WetlandInputs<'_>,
    wetland_fraction: &mut Vec<f64>,
    peat_m: &mut Vec<f64>,
    dt_yr: f64,
) {
    let n = inp.space.len();
    if wetland_fraction.len() != n {
        wetland_fraction.resize(n, 0.0);
    }
    if peat_m.len() != n {
        peat_m.resize(n, 0.0);
    }
    let space = inp.space;
    let elev = inp.elevation;
    let sea = inp.sea;
    let r = inp.radius_m.max(1.0);
    let slope_ref = p.slope_ref.max(1e-6);
    let moist_span = (1.0 - p.moisture_min).max(1e-6);
    let dt = dt_yr.max(0.0);
    let decay = p.peat_decay_per_yr.max(0.0);
    let exp_decay = if decay > 0.0 && dt > 0.0 { (-decay * dt).exp_d() } else { 1.0 };

    wetland_fraction
        .par_iter_mut()
        .zip(peat_m.par_iter_mut())
        .enumerate()
        .for_each(|(i, (wf, peat))| {
            let h = elev[i];
            let ice_h = inp.ice.get(i).copied().unwrap_or(0.0);
            if h <= sea || ice_h > inp.ice_cover_m {
                *wf = 0.0;
                *peat = 0.0;
                return;
            }

            // Maximum local terrain slope to adjacent leaves (m/m).
            let mut max_slope = 0.0f64;
            for nb in space.neighbours(i) {
                let j = nb.leaf as usize;
                let dist_m = nb.dist * r;
                if dist_m > 1e-6 {
                    let s = (h - elev[j]).abs() / dist_m;
                    if s > max_slope {
                        max_slope = s;
                    }
                }
            }

            let ratio = max_slope / slope_ref;
            let flatness = (-(ratio * ratio)).exp_d();

            let m = inp.moisture.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let moist = ((m - p.moisture_min) / moist_span).clamp(0.0, 1.0);

            let perm = inp.permeability.get(i).copied().unwrap_or(0.5).clamp(0.0, 1.0);
            let hold = 1.0 - perm;

            let glaciated = inp
                .glacial_record
                .get(i)
                .is_some_and(|rec| rec.max_ice_m > 0.0 || rec.till_source != 0);
            let g_boost = if glaciated { p.glacial_boost } else { 0.0 };

            let lake_near = !inp.lake_fraction.is_empty()
                && (inp.lake_fraction.get(i).copied().unwrap_or(0.0) > LAKE_FRINGE_MIN
                    || space
                        .neighbours(i)
                        .iter()
                        .any(|nb| inp.lake_fraction.get(nb.leaf as usize).copied().unwrap_or(0.0) > LAKE_FRINGE_MIN));
            let l_boost = if lake_near { p.lake_boost } else { 0.0 };

            let base = moist * flatness * hold;
            let boost = (g_boost + l_boost) * flatness * moist;
            let frac = (base + boost).clamp(0.0, 1.0);
            *wf = frac;

            if dt > 0.0 {
                let cover = inp.vegetation.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                let growth = p.peat_growth_m_per_yr * frac * cover;
                let next = if decay > 0.0 {
                    let eq = growth / decay;
                    eq + (*peat - eq) * exp_decay
                } else {
                    *peat + growth * dt
                };
                *peat = next.clamp(0.0, p.peat_cap_m);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_space() -> Space {
        crate::grid::uniform(3, 0)
    }

    #[test]
    fn wetland_fraction_responds_to_moisture_slope_and_permeability() {
        let space = flat_space();
        let n = space.len();
        let p = WetlandParams::default();

        // Base case: flat, wet, low-permeability land.
        let elev = vec![100.0; n];
        let moisture = vec![0.9; n];
        let veg = vec![1.0; n];
        let perm_low = vec![0.05; n];
        let perm_high = vec![0.98; n];
        let ice = vec![0.0; n];

        let mut wf_good = Vec::new();
        let mut peat_good = Vec::new();
        update_wetlands(
            &p,
            &WetlandInputs {
                space: &space,
                elevation: &elev,
                sea: 0.0,
                radius_m: 6.371e6,
                moisture: &moisture,
                vegetation: &veg,
                permeability: &perm_low,
                ice: &ice,
                ice_cover_m: 1.0,
                glacial_record: &[],
                lake_fraction: &[],
            },
            &mut wf_good,
            &mut peat_good,
            0.0,
        );
        assert!(wf_good[0] > 0.75, "flat wet low-perm should be high wetland: {}", wf_good[0]);

        // High-permeability gravel drains.
        let mut wf_gravel = Vec::new();
        let mut peat_gravel = Vec::new();
        update_wetlands(
            &p,
            &WetlandInputs {
                space: &space,
                elevation: &elev,
                sea: 0.0,
                radius_m: 6.371e6,
                moisture: &moisture,
                vegetation: &veg,
                permeability: &perm_high,
                ice: &ice,
                ice_cover_m: 1.0,
                glacial_record: &[],
                lake_fraction: &[],
            },
            &mut wf_gravel,
            &mut peat_gravel,
            0.0,
        );
        assert!(wf_gravel[0] < 0.05, "free-draining gravel should have ~0 wetland: {}", wf_gravel[0]);

        // Dry land has 0 wetland.
        let dry = vec![0.1; n];
        let mut wf_dry = Vec::new();
        let mut peat_dry = Vec::new();
        update_wetlands(
            &p,
            &WetlandInputs {
                space: &space,
                elevation: &elev,
                sea: 0.0,
                radius_m: 6.371e6,
                moisture: &dry,
                vegetation: &veg,
                permeability: &perm_low,
                ice: &ice,
                ice_cover_m: 1.0,
                glacial_record: &[],
                lake_fraction: &[],
            },
            &mut wf_dry,
            &mut peat_dry,
            0.0,
        );
        assert_eq!(wf_dry[0], 0.0, "dry land should have 0 wetland");

        // Steep spike produces ~0 wetland.
        let mut steep_elev = vec![100.0; n];
        steep_elev[0] = 50_000.0;
        let mut wf_steep = Vec::new();
        let mut peat_steep = Vec::new();
        update_wetlands(
            &p,
            &WetlandInputs {
                space: &space,
                elevation: &steep_elev,
                sea: 0.0,
                radius_m: 6.371e6,
                moisture: &moisture,
                vegetation: &veg,
                permeability: &perm_low,
                ice: &ice,
                ice_cover_m: 1.0,
                glacial_record: &[],
                lake_fraction: &[],
            },
            &mut wf_steep,
            &mut peat_steep,
            0.0,
        );
        assert!(wf_steep[0] < 1e-3, "steep ground should have ~0 wetland: {}", wf_steep[0]);
    }

    #[test]
    fn glacial_and_lake_boosts_raise_wetland_fraction() {
        let space = flat_space();
        let n = space.len();
        let p = WetlandParams::default();
        let elev = vec![100.0; n];
        let moisture = vec![0.8; n];
        let veg = vec![1.0; n];
        let perm = vec![0.6; n];
        let ice = vec![0.0; n];

        let mut wf_base = Vec::new();
        let mut peat = Vec::new();
        update_wetlands(
            &p,
            &WetlandInputs {
                space: &space,
                elevation: &elev,
                sea: 0.0,
                radius_m: 6.371e6,
                moisture: &moisture,
                vegetation: &veg,
                permeability: &perm,
                ice: &ice,
                ice_cover_m: 1.0,
                glacial_record: &[],
                lake_fraction: &[],
            },
            &mut wf_base,
            &mut peat,
            0.0,
        );

        let mut rec = vec![GlacialRecord::default(); n];
        rec[0].max_ice_m = 400.0;
        let mut wf_glac = Vec::new();
        update_wetlands(
            &p,
            &WetlandInputs {
                space: &space,
                elevation: &elev,
                sea: 0.0,
                radius_m: 6.371e6,
                moisture: &moisture,
                vegetation: &veg,
                permeability: &perm,
                ice: &ice,
                ice_cover_m: 1.0,
                glacial_record: &rec,
                lake_fraction: &[],
            },
            &mut wf_glac,
            &mut peat,
            0.0,
        );
        assert!(wf_glac[0] > wf_base[0], "glacial boost should raise wetland fraction: {} vs {}", wf_glac[0], wf_base[0]);

        let mut lakes = vec![0.0; n];
        let nb = space.neighbours(0)[0].leaf as usize;
        lakes[nb] = 0.5;
        let mut wf_lake = Vec::new();
        update_wetlands(
            &p,
            &WetlandInputs {
                space: &space,
                elevation: &elev,
                sea: 0.0,
                radius_m: 6.371e6,
                moisture: &moisture,
                vegetation: &veg,
                permeability: &perm,
                ice: &ice,
                ice_cover_m: 1.0,
                glacial_record: &[],
                lake_fraction: &lakes,
            },
            &mut wf_lake,
            &mut peat,
            0.0,
        );
        assert!(wf_lake[0] > wf_base[0], "lake fringe should raise wetland fraction: {} vs {}", wf_lake[0], wf_base[0]);
    }

    #[test]
    fn peat_approaches_clymo_equilibrium_and_is_stripped_by_ice() {
        let space = flat_space();
        let n = space.len();
        let p = WetlandParams::default();
        let elev = vec![100.0; n];
        let moisture = vec![1.0; n];
        let veg = vec![1.0; n];
        let perm = vec![0.0; n];
        let mut ice = vec![0.0; n];

        let mut wf = Vec::new();
        let mut peat = vec![0.0; n];
        for _ in 0..20 {
            update_wetlands(
                &p,
                &WetlandInputs {
                    space: &space,
                    elevation: &elev,
                    sea: 0.0,
                    radius_m: 6.371e6,
                    moisture: &moisture,
                    vegetation: &veg,
                    permeability: &perm,
                    ice: &ice,
                    ice_cover_m: 1.0,
                    glacial_record: &[],
                    lake_fraction: &[],
                },
                &mut wf,
                &mut peat,
                5_000.0,
            );
        }
        let eq = (p.peat_growth_m_per_yr * wf[0] * veg[0]) / p.peat_decay_per_yr;
        assert!((peat[0] - eq).abs() < 1e-3, "expected equilibrium ~{eq}, got {}", peat[0]);
        assert!(peat[0] <= p.peat_cap_m);

        // Active grounded ice strips peat to 0.
        ice[0] = 50.0;
        update_wetlands(
            &p,
            &WetlandInputs {
                space: &space,
                elevation: &elev,
                sea: 0.0,
                radius_m: 6.371e6,
                moisture: &moisture,
                vegetation: &veg,
                permeability: &perm,
                ice: &ice,
                ice_cover_m: 1.0,
                glacial_record: &[],
                lake_fraction: &[],
            },
            &mut wf,
            &mut peat,
            1_000.0,
        );
        assert_eq!(wf[0], 0.0);
        assert_eq!(peat[0], 0.0);
    }

    #[test]
    fn wetlands_are_deterministic() {
        let space = flat_space();
        let n = space.len();
        let p = WetlandParams::default();
        let elev: Vec<f64> = (0..n).map(|i| if i % 5 == 0 { -20.0 } else { 50.0 + (i % 7) as f64 * 10.0 }).collect();
        let moisture: Vec<f64> = (0..n).map(|i| (i % 10) as f64 / 9.0).collect();
        let veg: Vec<f64> = (0..n).map(|i| (i % 4) as f64 / 3.0).collect();
        let perm: Vec<f64> = (0..n).map(|i| (i % 6) as f64 / 5.0).collect();
        let ice = vec![0.0; n];
        let inp = WetlandInputs {
            space: &space,
            elevation: &elev,
            sea: 0.0,
            radius_m: 6.371e6,
            moisture: &moisture,
            vegetation: &veg,
            permeability: &perm,
            ice: &ice,
            ice_cover_m: 1.0,
            glacial_record: &[],
            lake_fraction: &[],
        };
        let (mut wf1, mut pt1) = (Vec::new(), Vec::new());
        let (mut wf2, mut pt2) = (Vec::new(), Vec::new());
        for _ in 0..5 {
            update_wetlands(&p, &inp, &mut wf1, &mut pt1, 10_000.0);
            update_wetlands(&p, &inp, &mut wf2, &mut pt2, 10_000.0);
        }
        assert_eq!(wf1.iter().map(|v| v.to_bits()).collect::<Vec<_>>(), wf2.iter().map(|v| v.to_bits()).collect::<Vec<_>>());
        assert_eq!(pt1.iter().map(|v| v.to_bits()).collect::<Vec<_>>(), pt2.iter().map(|v| v.to_bits()).collect::<Vec<_>>());
    }
}
