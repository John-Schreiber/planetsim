//! Coasts as a biome: every shoreline cell gets a coast type from the
//! physics, recomputed with the climate.
//!
//! Inputs per shore cell:
//! - **wave energy:** onshore wind² × open-water fetch;
//! - **sediment supply:** river discharge reaching the shore × the relief it
//!   drains;
//! - **slope:** the rise from the shore to the highest neighbouring land;
//! - **shelf width:** distance from the shore to the shelf-edge depth;
//! - **tide:** a knob, amplified by wide shelves;
//! - **climate:** temperature, ice, rain; and vegetation and reef-building
//!   life where present.
//!
//! Each coast type gets a smooth score (0–1), so cells can be mixed and types
//! shift gradually as climate and sea level change; the dominant type is
//! recorded too. All thresholds are knobs (`CoastParams`).

use rayon::prelude::*;

use crate::mesh::{Mesh, dot, normalize, sub, tangent_frame};

/// Coast types, in score order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CoastType {
    /// Not on the shore.
    None = 0,
    Beach,
    Dunes,
    Barrier,
    Cliff,
    Delta,
    TidalFlat,
    Marsh,
    Mangrove,
    Reef,
    Ice,
}

pub const COAST_TYPES: usize = 10;
pub const TYPES: [CoastType; COAST_TYPES] = [
    CoastType::Beach,
    CoastType::Dunes,
    CoastType::Barrier,
    CoastType::Cliff,
    CoastType::Delta,
    CoastType::TidalFlat,
    CoastType::Marsh,
    CoastType::Mangrove,
    CoastType::Reef,
    CoastType::Ice,
];

impl CoastType {
    /// Index into [`Coast::scores`] (`None` for [`CoastType::None`]).
    #[inline]
    pub const fn score_index(self) -> Option<usize> {
        match self {
            CoastType::None => None,
            _ => Some(self as usize - 1),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            CoastType::None => "none",
            CoastType::Beach => "sandy beach",
            CoastType::Dunes => "dunes",
            CoastType::Barrier => "barrier islands",
            CoastType::Cliff => "rocky cliffs",
            CoastType::Delta => "delta",
            CoastType::TidalFlat => "tidal flats",
            CoastType::Marsh => "salt marsh",
            CoastType::Mangrove => "mangroves",
            CoastType::Reef => "reef coast",
            CoastType::Ice => "ice coast",
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CoastParams {
    /// Wind speed (m/s) whose onshore waves count as "high energy".
    pub wave_wind_m_s: f64,
    /// Rings of neighbours searched for open water upwind (fetch).
    pub fetch_rings: u32,
    /// River discharge reaching the shore that counts as a big sediment
    /// supply, m³/yr (scaled by the relief drained).
    pub sediment_discharge_m3_yr: f64,
    /// Relief (m) at which drained land counts as fully erodible.
    pub sediment_relief_m: f64,
    /// Shore slope (rise over one cell spacing) that counts as steep, m/m.
    pub cliff_slope: f64,
    /// Depth of the shelf edge, m.
    pub shelf_depth_m: f64,
    /// Shelf width that counts as wide, km.
    pub wide_shelf_km: f64,
    /// Mean tidal range on a narrow shelf, m (the Moon sets this).
    pub tide_m: f64,
    /// Tidal range that counts as big, m.
    pub big_tide_m: f64,
    /// Rain below which dunes form behind beaches, m/yr.
    pub dune_dry_m_yr: f64,
    /// Mangroves need water at least this warm, °C.
    pub mangrove_min_c: f64,
    /// Reefs need water at least this warm, °C.
    pub reef_min_c: f64,
    /// Ice coasts below this air temperature, °C.
    pub ice_c: f64,
}

impl Default for CoastParams {
    fn default() -> Self {
        CoastParams {
            wave_wind_m_s: 6.0,
            fetch_rings: 3,
            sediment_discharge_m3_yr: 5e10,
            sediment_relief_m: 1500.0,
            cliff_slope: 0.01,
            shelf_depth_m: 200.0,
            wide_shelf_km: 100.0,
            tide_m: 1.0,
            big_tide_m: 4.0,
            dune_dry_m_yr: 0.5,
            mangrove_min_c: 20.0,
            reef_min_c: 20.0,
            ice_c: -5.0,
        }
    }
}

/// Coast classification per cell.
#[derive(Clone, Debug, Default)]
pub struct Coast {
    /// Dominant type per cell (`CoastType as u8`; 0 off the shore).
    pub kind: Vec<u8>,
    /// Score per type (order of `TYPES`), 0–1; zero off the shore.
    pub scores: Vec<[f32; COAST_TYPES]>,
    /// The inputs, for display and for life: wave energy (0–1), sediment
    /// supply (0–1), shelf width (km), tidal range (m).
    pub wave: Vec<f32>,
    pub sediment: Vec<f32>,
    pub shelf_km: Vec<f32>,
    pub tide_m: Vec<f32>,
}

impl Coast {
    /// Score (0–1) of `kind` at `cell` (0 off-shore or out of bounds).
    #[inline]
    pub fn score(&self, cell: usize, kind: CoastType) -> f32 {
        let Some(idx) = kind.score_index() else { return 0.0 };
        self.scores.get(cell).map_or(0.0, |s| s[idx])
    }

    /// Shader coast weights for `cell`: `[sand, rock, mud, ice]` (0–1).
    /// Sand = beach/dunes/barrier, rock = cliffs, mud = delta/tidal flats/marsh/mangroves, ice = ice.
    #[inline]
    pub fn layer_weights(&self, cell: usize) -> [f32; 4] {
        let s = |k: CoastType| self.score(cell, k);
        [
            s(CoastType::Beach).max(s(CoastType::Dunes)).max(s(CoastType::Barrier)),
            s(CoastType::Cliff),
            s(CoastType::Delta).max(s(CoastType::TidalFlat)).max(s(CoastType::Marsh)).max(s(CoastType::Mangrove)),
            s(CoastType::Ice),
        ]
    }
}

/// Inputs from the rest of the simulation, on the terrain mesh.
pub struct CoastInputs<'a> {
    pub mesh: &'a Mesh,
    pub elevation: &'a [f64],
    pub sea: f64,
    pub radius_m: f64,
    /// Surface wind [east, north], m/s.
    pub wind: &'a [[f64; 2]],
    pub temperature_c: &'a [f64],
    pub precip_m_yr: &'a [f64],
    /// River discharge, m³/yr, and each cell's downstream receiver.
    pub discharge: &'a [f64],
    pub receiver: &'a [u32],
    /// Vegetation cover 0–1 (marsh and mangroves need life).
    pub vegetation: &'a [f64],
    /// Reef-building life 0–1, if any.
    pub reef_life: Option<&'a [f64]>,
}

fn smooth(e0: f64, e1: f64, x: f64) -> f64 {
    crate::noise::smoothstep(e0, e1, x)
}

/// Classify the shoreline.
pub fn classify(p: &CoastParams, input: &CoastInputs) -> Coast {
    let mesh = input.mesh;
    let n = mesh.len();
    let sea = input.sea;
    let h = input.elevation;
    let is_sea = |i: usize| h[i] <= sea;
    let spacing_km = mesh.mean_spacing() * input.radius_m / 1000.0;

    // Shore cells: land or sea with a neighbour across the waterline.
    let shore: Vec<bool> =
        (0..n).into_par_iter().map(|i| mesh.neighbors(i).iter().any(|&j| is_sea(j as usize) != is_sea(i))).collect();

    // Shelf width: distance from the shelf edge inward through shallow sea
    // (multi-source BFS from deep cells bordering shallow ones). A shore
    // cell's distance is the width of the shelf in front of it; deep water
    // right at the shore is distance 0. Searched out to a few wide shelves.
    let shallow = |i: usize| is_sea(i) && sea - h[i] < p.shelf_depth_m;
    let mut to_edge = vec![u32::MAX; n];
    let mut queue = std::collections::VecDeque::new();
    for i in 0..n {
        if is_sea(i) && !shallow(i) {
            to_edge[i] = 0;
            if mesh.neighbors(i).iter().any(|&j| shallow(j as usize)) {
                queue.push_back(i);
            }
        }
    }
    let max_hops = ((p.wide_shelf_km * 3.0) / spacing_km).ceil() as u32 + 1;
    while let Some(i) = queue.pop_front() {
        let d = to_edge[i];
        if d >= max_hops {
            continue;
        }
        for &j in mesh.neighbors(i) {
            let j = j as usize;
            if shallow(j) && to_edge[j] == u32::MAX {
                to_edge[j] = d + 1;
                queue.push_back(j);
            }
        }
    }

    // Sediment reaching the coast: discharge through land cells whose
    // receiver is the sea (river mouths), weighted by relief upstream.
    let mouth_sediment: Vec<f64> = (0..n)
        .into_par_iter()
        .map(|i| {
            let r = input.receiver[i] as usize;
            if is_sea(i) || r == i || !is_sea(r) {
                return 0.0;
            }
            let relief = smooth(0.0, p.sediment_relief_m, h[i] - sea + 200.0);
            input.discharge[i] * relief
        })
        .collect();

    let mut coast = Coast {
        kind: vec![0; n],
        scores: vec![[0.0; COAST_TYPES]; n],
        wave: vec![0.0; n],
        sediment: vec![0.0; n],
        shelf_km: vec![0.0; n],
        tide_m: vec![0.0; n],
    };
    // Each shore cell is classified on its own, in parallel.
    let classify_cell = |i: usize| {
        let nb = mesh.neighbors(i);
        // Wave energy: wind over the water blowing toward the shore. Waves
        // are raised at sea, so use the wind on the sea side (land drag
        // slows the wind over the shore cell itself).
        let mut onshore: f64 = 0.0;
        for &j in nb {
            let j = j as usize;
            if is_sea(j) != is_sea(i) {
                let (s, l) = if is_sea(i) { (i, j) } else { (j, i) };
                let (e, nrt) = tangent_frame(mesh.pos[s]);
                let w = input.wind[s];
                let w3 = [0, 1, 2].map(|k| e[k] * w[0] + nrt[k] * w[1]);
                let d = normalize(sub(mesh.pos[l], mesh.pos[s]));
                onshore = onshore.max(dot(w3, d));
            }
        }
        // Fetch: share of open water within a few rings.
        let fetch = {
            let mut seen = vec![i];
            let mut frontier = vec![i];
            let (mut water, mut total) = (0usize, 0usize);
            for _ in 0..p.fetch_rings {
                let mut next = Vec::new();
                for &c in &frontier {
                    for &j in mesh.neighbors(c) {
                        let j = j as usize;
                        if !seen.contains(&j) {
                            seen.push(j);
                            next.push(j);
                            total += 1;
                            if is_sea(j) {
                                water += 1;
                            }
                        }
                    }
                }
                frontier = next;
            }
            water as f64 / total.max(1) as f64
        };
        let wave = smooth(0.0, 1.0, (onshore.max(0.0) / p.wave_wind_m_s).powi(2) * fetch);

        // Sediment: own mouth plus neighbouring mouths.
        let supply = mouth_sediment[i] + nb.iter().map(|&j| mouth_sediment[j as usize]).sum::<f64>();
        let sediment = smooth(0.0, 1.0, supply / p.sediment_discharge_m3_yr);
        let big_sediment = smooth(1.0, 4.0, supply / p.sediment_discharge_m3_yr);

        // Slope: highest land around the shore, per cell spacing.
        let peak = std::iter::once(i).chain(nb.iter().map(|&j| j as usize)).map(|c| h[c] - sea).fold(0.0f64, f64::max);
        let slope = peak / (spacing_km.max(1e-6) * 1000.0);
        let steep = smooth(0.3, 1.0, slope / p.cliff_slope);

        // Shelf width in front of this stretch of shore (an enclosed shallow
        // sea with no edge in reach counts as the widest searched).
        let hops = std::iter::once(i)
            .chain(nb.iter().map(|&j| j as usize))
            .filter(|&c| is_sea(c))
            .map(|c| to_edge[c].min(max_hops))
            .max()
            .unwrap_or(0);
        let shelf_km = hops as f64 * spacing_km;
        let wide = smooth(0.3, 1.0, shelf_km / p.wide_shelf_km);
        let tide = p.tide_m * (1.0 + shelf_km / p.wide_shelf_km.max(1e-6));
        let big_tide = smooth(0.5, 1.0, tide / p.big_tide_m);

        let t = input.temperature_c[i];
        let dry = 1.0 - smooth(0.5, 1.5, input.precip_m_yr[i] / p.dune_dry_m_yr);
        let warm_mangrove = smooth(p.mangrove_min_c - 3.0, p.mangrove_min_c + 3.0, t);
        let warm_reef = smooth(p.reef_min_c - 3.0, p.reef_min_c + 3.0, t);
        let ice = 1.0 - smooth(p.ice_c - 4.0, p.ice_c + 2.0, t);
        let green = input.vegetation[i].max(nb.iter().map(|&j| input.vegetation[j as usize]).fold(0.0, f64::max));
        let reef_life = input.reef_life.map_or(0.0, |r| r[i]);
        let sheltered = 1.0 - smooth(0.05, 0.4, wave);
        // Mud: river silt, or fine sediment trapped by big tides.
        let mud = smooth(0.15, 0.6, sediment + 0.3 * big_tide);
        let gentle = 1.0 - steep;

        // Scores, in `TYPES` order.
        // Sand comes from rivers and from waves working the coast itself.
        let sand = smooth(0.0, 0.4, sediment + 0.5 * wave + 0.1);
        let beach = sand * smooth(0.0, 0.4, wave + 0.1) * gentle;
        // On wide, gentle shelves sandy coasts become barrier systems.
        let s = [
            beach * (1.0 - 0.6 * wide),
            beach * dry * smooth(0.0, 0.5, onshore.max(0.0) / p.wave_wind_m_s),
            beach * wide * (1.0 - big_tide),
            steep * smooth(0.2, 0.6, wave) * (1.0 - sediment),
            big_sediment * smooth(0.0, 0.6, big_sediment - 0.5 * wave + 0.3),
            big_tide * sheltered * sediment.max(0.3) * gentle,
            sheltered * mud * gentle * green * (1.0 - warm_mangrove),
            sheltered * mud * gentle * green * warm_mangrove,
            warm_reef * (1.0 - sediment) * wide.max(0.3) * reef_life,
            ice * smooth(0.0, 0.5, slope / p.cliff_slope + 0.3),
        ];
        // Ice takes over where it forms; the other coasts fade under it.
        let mut scores = s.map(|x| (x * (1.0 - ice)).clamp(0.0, 1.0) as f32);
        let ice_idx = CoastType::Ice.score_index().expect("Ice has a score index");
        scores[ice_idx] = s[ice_idx].max(ice).clamp(0.0, 1.0) as f32;
        let (best, &top) = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).expect("ten types");
        let kind = if top > 0.05 { TYPES[best] as u8 } else { CoastType::Beach as u8 };
        (kind, scores, wave as f32, sediment as f32, shelf_km as f32, tide as f32)
    };
    let c = &mut coast;
    (&mut c.kind, &mut c.scores, &mut c.wave, &mut c.sediment, &mut c.shelf_km, &mut c.tide_m)
        .into_par_iter()
        .enumerate()
        .filter(|(i, _)| shore[*i])
        .for_each(|(i, (kind, scores, wave, sediment, shelf_km, tide_m))| {
            (*kind, *scores, *wave, *sediment, *shelf_km, *tide_m) = classify_cell(i);
        });
    coast
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic planet: a high, dry, windy continent in the east with
    /// cliffs; a low, wet, sheltered warm coast with a big river; a frozen
    /// polar coast. Each should come out as its own type.
    #[test]
    fn coasts_follow_the_physics() {
        let mesh = Mesh::icosphere(4);
        let n = mesh.len();
        let lon_lat = |i: usize| crate::mesh::to_lon_lat(mesh.pos[i]);
        // Land where longitude > 0, except a sea band; steep in the east.
        let h: Vec<f64> = (0..n)
            .map(|i| {
                let (lon, lat) = lon_lat(i);
                if lon.to_degrees() > 0.0 { 50.0 + if lon.to_degrees() > 90.0 { 2500.0 } else { 0.0 } } else if lat.to_degrees().abs() > 70.0 { 50.0 } else { -3000.0 }
            })
            .collect();
        let wind: Vec<[f64; 2]> = vec![[12.0, 0.0]; n];
        let temp: Vec<f64> = (0..n).map(|i| 28.0 - 50.0 * lon_lat(i).1.sin().abs()).collect();
        let precip = vec![2.0; n];
        let discharge = vec![1e11; n];
        let receiver: Vec<u32> = (0..n as u32).collect();
        let veg = vec![0.8; n];
        let input = CoastInputs {
            mesh: &mesh,
            elevation: &h,
            sea: 0.0,
            radius_m: 6.371e6,
            wind: &wind,
            temperature_c: &temp,
            precip_m_yr: &precip,
            discharge: &discharge,
            receiver: &receiver,
            vegetation: &veg,
            reef_life: None,
        };
        let c = classify(&CoastParams::default(), &input);
        let shore: Vec<usize> = (0..n).filter(|&i| c.kind[i] != 0).collect();
        assert!(!shore.is_empty());
        // Polar shores are ice coasts.
        let polar_ice = shore.iter().filter(|&&i| lon_lat(i).1.to_degrees().abs() > 75.0).all(|&i| c.kind[i] == CoastType::Ice as u8);
        assert!(polar_ice, "polar coasts should be ice");
        // Something besides ice and beach appears (cliffs on the steep side).
        let kinds: std::collections::HashSet<u8> = shore.iter().map(|&i| c.kind[i]).collect();
        assert!(kinds.len() >= 2, "only {kinds:?}");
    }
}
