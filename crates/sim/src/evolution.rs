//! Life: lineages on ecoregions, a hidden innovation tree, and feedbacks.
//!
//! Fast because it works with lineages, not individuals:
//! - **Ecoregions** are cells of a coarse icosphere. Each gets climate,
//!   light, nutrients, vents and land/sea shares from the physics.
//! - **Lineages** carry a few traits (habitat, energy source, thermal niche,
//!   water need, dispersal, pigment, a hidden body-plan vector) plus a set of
//!   innovations, and a population density in every region.
//! - **Ecology:** each lineage's capacity in a region comes from its energy
//!   source (vents, light, food) and how well it fits there. Lineages in the
//!   same guild share that capacity in proportion to niche overlap, so
//!   specialists win at home and generalists survive anywhere.
//! - **Spread:** dispersal to neighbors, rare long jumps (rafting, flight),
//!   and populations ride the plates with the crust.
//! - **Speciation:** a range split by a barrier (rift, sea, desert) becomes
//!   separate lineages; peripheral populations bud off with drifted niches.
//! - **Innovations** form a hidden tree with prerequisites and upkeep. The
//!   chance of one appearing scales with the pressure it would relieve.
//!   Close relatives share innovations; the same pressure produces the same
//!   innovation in unrelated lineages (convergence). Body plans drift toward
//!   per-world attractors ("carcinization").
//! - **Feedbacks:** oxygen, methane, land cover (vegetation), pigment albedo,
//!   rock-dissolving weathering, shell burial, erosion protection and
//!   burrowing go back to the physics.

use crate::dmath::DetMath;
use rayon::prelude::*;

use crate::mesh::{Mesh, V3, cross, dot, normalize, sub};
use crate::milestones::{self, Reached, Test};
use crate::names;
use crate::rng::Rng;
use crate::units::{In, Kyr, MicrobarPerYr};

// ------------------------------------------------------------- parameters

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct EvolutionParams {
    /// Starting biosphere: a key in `data/biospheres.toml`, chosen by the
    /// scenario (`[life] biosphere`). Used when a planet is created.
    pub biosphere: String,
    /// Ecoregion icosphere level (level 4 = 2562 regions). Fixed at creation.
    pub region_level: u32,
    pub max_lineages: u32,
    /// Population growth rate toward capacity, 1/Myr.
    pub growth_per_myr: f64,
    /// Share of a population that disperses to neighbors, per Myr, at
    /// dispersal trait 1.
    pub dispersal_per_myr: f64,
    /// Long-distance founder jumps (rafting, storms) per lineage per Myr.
    pub jump_per_myr: f64,
    /// Longest jump, in regions.
    pub jump_max_hops: u32,
    pub flight_jump_factor: f64,
    /// Background (peripatric) speciation per lineage per Myr.
    pub speciation_per_myr: f64,
    /// Extra speciation right after a key innovation (adaptive radiation).
    pub radiation_boost: f64,
    pub radiation_decay_myr: f64,
    /// A range fragment needs this share of the lineage's biomass to become
    /// its own lineage.
    pub split_min_share: f64,
    /// Density that counts a region as occupied.
    pub occupancy: f64,
    /// Lineages below this global biomass (fraction of the planet at full
    /// density) die out.
    pub extinction_biomass: f64,
    /// Thermal optimum shift at speciation, K (standard deviation).
    pub mutation_temp_k: f64,
    /// Relative drift of other traits at speciation.
    pub mutation_trait: f64,
    /// Rate a lineage's thermal optimum tracks its range, 1/Myr.
    pub adaptation_per_myr: f64,
    /// Innovation chance per lineage per Myr at full pressure.
    pub innovation_per_myr: f64,
    /// Chance each innovation is locked out on this world.
    pub innovation_lock_chance: f64,
    /// Spread of per-world innovation weights (log-normal sigma).
    pub innovation_weight_sigma: f64,
    /// Innovation transfer between co-occurring lineages per Myr, between
    /// lineages that have just split.
    pub transfer_per_myr: f64,
    /// Transfer falls e-fold per this many Myr since two lineages split.
    pub transfer_distance_myr: f64,
    /// Transfer multiplier for multicellular lineages (microbes swap genes
    /// freely, complex life rarely).
    pub complex_transfer: f64,
    /// Body-plan attractors per world.
    pub attractor_count: u32,
    /// Body plans closer than this to an attractor are pulled toward it.
    pub attractor_capture: f64,
    /// Share of the remaining distance closed per speciation once captured.
    pub attractor_pull: f64,
    /// Capacity bonus for a lineage that has reached an attractor.
    pub attractor_bonus: f64,
    /// Daughters of a genus older than this found a new genus, Myr.
    pub genus_span_myr: f64,
    /// Daughters of a family older than this found a new family, Myr.
    pub family_span_myr: f64,
    /// Share of genus names with a root coined in the world's own sounds
    /// instead of Latin or Greek.
    pub name_coined: f64,
    // --- Energy ---
    /// Chemical energy at hydrothermal vents (spreading ridges, arcs, plumes).
    pub vent_energy: f64,
    /// Chemical energy from rock and sediment everywhere.
    pub rock_energy: f64,
    /// Methanogens' energy in anoxic water and sediment.
    pub methanogen_energy: f64,
    /// Oxygenic photosynthesis yield relative to anoxygenic.
    pub oxygenic_gain: f64,
    /// Oxygen that halves oxygenic yield (photorespiration), bar.
    pub photorespiration_bar: f64,
    /// Above this oxygen, wildfires burn land producers, bar.
    pub fire_o2_bar: f64,
    /// Fire losses rise e-fold per this much extra oxygen, bar.
    pub fire_scale_bar: f64,
    /// Oxygen below which nothing burns, bar. Fires catch above it and
    /// burn freely about 0.06 bar higher (Earth's charcoal record starts
    /// near 0.15 bar).
    pub fire_ignite_o2_bar: f64,
    /// Rain at which fires are a fifth as common as in dry country, m/yr:
    /// wet forests rarely burn.
    pub fire_wet_m_yr: f64,
    /// Land producers without roots (mats, crusts), relative to rooted.
    pub mat_yield: f64,
    /// Share of producer biomass available to consumers.
    pub trophic_efficiency: f64,
    /// How much lineages in a guild draw on one shared resource (1) rather
    /// than on separate niches (0). Niche partitioning lets diversity pack
    /// in more life, but only this far.
    pub shared_resource: f64,
    /// Generalists pay: peak yield ∝ (reference tolerance / tolerance)^this.
    pub generalist_cost: f64,
    /// Thermal tolerance with no generalist cost, K.
    pub reference_tolerance_k: f64,
    /// Share of producers consumers can take at most.
    pub predation: f64,
    /// Predation on shelled lineages, relative.
    pub shell_defense: f64,
    /// Oxygen that halves the capacity of anaerobic life, bar.
    pub o2_poison_bar: f64,
    /// Oxygen complex (multicellular) life needs, bar.
    pub complex_o2_bar: f64,
    /// Rain at which land life gets 63 % of its water, m/yr.
    pub land_water_m_yr: f64,
    // --- Feedbacks to the physics ---
    /// 0 = life has no effect on the planet, 1 = full effect.
    pub coupling: f64,
    /// Steady oxygen per unit of global oxygenic biomass, bar.
    pub o2_bar_per_biomass: f64,
    /// Oxygen residence time (sinks: volcanic gases, weathering), Myr.
    pub o2_residence_myr: f64,
    /// Share of oxygen's sink from reduced volcanic gases on an Earth-like
    /// planet (the rest is weathering of exposed reduced rock).
    pub o2_volcanic_share: f64,
    /// Methane production flux per unit of global methanogen biomass, µbar/yr.
    /// At the default 10 kyr anoxic lifetime this gives 3000 µbar per unit
    /// methanogen biomass in anoxic air (~1000+ ppm) and ~1–2 ppm in oxic air.
    pub ch4_flux_per_biomass: In<MicrobarPerYr>,
    /// Abiotic methane flux from hydrothermal vents / serpentinization, µbar/yr
    /// (scaled by tectonic outgassing; ~10 ppm anoxic, ~0.01 ppm oxic).
    pub ch4_abiotic_flux: In<MicrobarPerYr>,
    /// Photochemical lifetime of atmospheric methane in anoxic air (no O2), kyr.
    /// Oxygen shortens it by `1 + O2 / ch4_o2_half_bar` (~10 yr at 0.21 bar).
    pub ch4_lifetime_anoxic_kyr: In<Kyr>,
    /// Oxygen that halves methane's lifetime, bar.
    pub ch4_o2_half_bar: f64,
    /// Land cover per unit of producer density on land.
    pub cover_per_density: f64,
    /// Albedo change per unit pigment and density.
    pub pigment_albedo: f64,
    /// Extra weathering where rock-dissolving life covers the land.
    pub rock_weathering: f64,
    /// Extra carbon burial at full cover of shelled sea life (relative to
    /// weathering).
    pub shell_burial: f64,
    /// Erosion reduction under full rooted cover.
    pub erosion_protection: f64,
    /// Erodibility increase where burrowers are dense.
    pub burrow_erodibility: f64,
    /// Capacity of woody (lignin) land plants relative to soft ones: they
    /// grow tall and shade out the rest.
    pub lignin_gain: f64,
    /// Decomposers' food per unit of wood density, relative to living prey.
    pub wood_food: f64,
    /// How hard decomposers clear wood: undecayed share = exp(−this ×
    /// decomposer density / wood density).
    pub decay_strength: f64,
    /// Extra carbon burial at full cover of undecayed wood (coal), relative
    /// to weathering.
    pub wood_burial: f64,
    /// Steady oxygen per unit of global undecayed wood (burial frees O2), bar.
    pub o2_per_coal: f64,
    /// Capacity of tool users relative to others (niche construction).
    pub tool_gain: f64,
    // --- Habitability and capacity terms ---
    /// Life needs liquid water: no lineage can use water colder than
    /// `t_min_c` (brines stay liquid well below 0 °C) or hotter than
    /// `t_max_c` (Earth's record is ~122 °C). Thermal niches stay inside.
    pub t_min_c: f64,
    pub t_max_c: f64,
    /// Sea water under ice stays at its freezing point, so sea life sees at
    /// least this temperature however cold the air above it is, °C.
    pub sea_min_temp_c: f64,
    /// Share of light that ice cover takes from producers, and the same for
    /// producers with dark pigment (ice algae).
    pub ice_shading: f64,
    pub dark_ice_shading: f64,
    /// Yield at zero fertility relative to full: producers, and rock-eaters.
    pub photo_floor: f64,
    pub rock_floor: f64,
    /// Extra food from oxygen respiration at today's oxygen, relative.
    pub respiration_gain: f64,
    /// Food of burrowing consumers relative to others.
    pub burrow_food: f64,
    /// Capacity gain of rock-dissolving life on fully infertile ground.
    pub rock_mining: f64,
    /// Capacity of multicellular life with enough oxygen, relative.
    pub complex_gain: f64,
    /// Antifreeze widens the cold side of the niche by this factor.
    pub antifreeze_tolerance: f64,
    // --- Trait loss and disease ---
    /// Trait loss: a lineage paying upkeep for a trait it no longer needs
    /// founds a daughter without it at `loss_per_myr × (1 − upkeep) /
    /// (1 + pressure / loss_pressure)` per Myr. Free traits are never lost.
    pub loss_per_myr: f64,
    pub loss_pressure: f64,
    /// Disease: mortality per Myr of a lineage holding all of its habitat's
    /// biomass in a region, falling with its share as share^disease_exponent.
    /// Monocultures crash; diverse regions barely notice.
    pub disease_per_myr: f64,
    pub disease_exponent: f64,
    /// Reef cover (0–1) per unit density of shelled sea life:
    /// cover = 1 − exp(−reef_cover × density). Feeds the coast classifier.
    pub reef_cover: f64,
    /// Per-innovation upkeep and rarity (knobs `life.trait.<slug>.*`),
    /// defaulting to the innovation table.
    pub trait_upkeep: Vec<f64>,
    pub trait_rarity: Vec<f64>,
    /// What a generated trait must pay: its upkeep is at most
    /// 1 − this × its benefit (`traits::check_generated`).
    pub generated_price: f64,
    /// Warm blood widens the thermal niche on both sides by this factor.
    pub endotherm_tolerance: f64,
    /// Eyes: hunters catch this much more; prey are eaten this much less.
    pub vision_hunt: f64,
    pub vision_defense: f64,
    /// Living in societies: capacity gain.
    pub social_gain: f64,
    /// Language and culture: capacity gain (on top of tool use).
    pub culture_gain: f64,
    /// Capacity of fire-makers relative to others.
    pub fire_use_gain: f64,
    /// Fire that fire-makers add to the land they live on, per unit of
    /// their density, times how readily it burns.
    pub fire_use_burn: f64,
    /// Body size: drift per split (log10 kg, s.d.) and mean trend per split.
    pub size_drift: f64,
    pub size_trend: f64,
    /// Largest body oxygen supports at today's 0.21 bar (log10 kg), and how
    /// it scales with oxygen: + this × log10(O2 / 0.21).
    pub size_cap_log_kg: f64,
    pub size_o2_slope: f64,
    /// Speciation of bodies over 1 kg slows by 10^(−this × log10 kg)
    /// (generation time ∝ mass^¼).
    pub size_speciation_exponent: f64,
}

impl Default for EvolutionParams {
    fn default() -> Self {
        EvolutionParams {
            biosphere: crate::biospheres::DEFAULT.into(),
            region_level: 4,
            max_lineages: 240,
            growth_per_myr: 4.0,
            dispersal_per_myr: 0.6,
            jump_per_myr: 0.05,
            jump_max_hops: 6,
            flight_jump_factor: 10.0,
            speciation_per_myr: 0.08,
            radiation_boost: 6.0,
            radiation_decay_myr: 5.0,
            split_min_share: 0.05,
            occupancy: 1e-3,
            extinction_biomass: 2e-6,
            mutation_temp_k: 4.0,
            mutation_trait: 0.2,
            adaptation_per_myr: 0.05,
            innovation_per_myr: 0.004,
            innovation_lock_chance: 0.1,
            innovation_weight_sigma: 1.0,
            transfer_per_myr: 0.2,
            transfer_distance_myr: 30.0,
            complex_transfer: 0.02,
            attractor_count: 3,
            attractor_capture: 0.9,
            attractor_pull: 0.35,
            attractor_bonus: 0.25,
            genus_span_myr: 15.0,
            family_span_myr: 60.0,
            name_coined: 0.15,
            vent_energy: 1.0,
            rock_energy: 0.04,
            methanogen_energy: 0.15,
            oxygenic_gain: 3.0,
            photorespiration_bar: 0.5,
            fire_o2_bar: 0.25,
            fire_scale_bar: 0.08,
            fire_ignite_o2_bar: 0.15,
            fire_wet_m_yr: 1.2,
            mat_yield: 0.25,
            trophic_efficiency: 0.15,
            shared_resource: 0.85,
            generalist_cost: 0.5,
            reference_tolerance_k: 10.0,
            predation: 0.4,
            shell_defense: 0.3,
            o2_poison_bar: 0.05,
            complex_o2_bar: 0.03,
            land_water_m_yr: 0.5,
            coupling: 1.0,
            o2_bar_per_biomass: 0.6,
            o2_residence_myr: 4.0,
            o2_volcanic_share: 0.5,
            ch4_flux_per_biomass: In::new(0.3),
            ch4_abiotic_flux: In::new(0.001),
            ch4_lifetime_anoxic_kyr: In::new(10.0),
            ch4_o2_half_bar: 2e-4,
            cover_per_density: 4.0,
            pigment_albedo: 0.08,
            rock_weathering: 1.0,
            shell_burial: 0.5,
            erosion_protection: 0.6,
            burrow_erodibility: 0.5,
            lignin_gain: 1.3,
            wood_food: 1.0,
            decay_strength: 20.0,
            wood_burial: 0.6,
            o2_per_coal: 0.3,
            tool_gain: 1.4,
            t_min_c: -20.0,
            t_max_c: 122.0,
            sea_min_temp_c: -1.8,
            ice_shading: 0.85,
            dark_ice_shading: 0.3,
            photo_floor: 0.2,
            rock_floor: 0.3,
            respiration_gain: 1.0,
            burrow_food: 1.2,
            rock_mining: 0.5,
            complex_gain: 1.3,
            antifreeze_tolerance: 2.0,
            loss_per_myr: 0.1,
            loss_pressure: 0.2,
            disease_per_myr: 0.5,
            disease_exponent: 2.0,
            reef_cover: 4.0,
            trait_upkeep: crate::traits::authored().iter().map(|t| t.upkeep).collect(),
            trait_rarity: crate::traits::authored().iter().map(|t| t.rarity).collect(),
            generated_price: 0.15,
            endotherm_tolerance: 2.0,
            vision_hunt: 1.25,
            vision_defense: 0.8,
            social_gain: 1.15,
            culture_gain: 1.5,
            fire_use_gain: 1.3,
            fire_use_burn: 3.0,
            size_drift: 0.35,
            size_trend: 0.04,
            size_cap_log_kg: 3.0,
            size_o2_slope: 6.0,
            size_speciation_exponent: 0.25,
        }
    }
}

/// Liquid-water boiling point (°C) at atmospheric pressure `pressure_bar`
/// (bar), from the Clausius–Clapeyron relation anchored at 100 °C at
/// 1.01325 bar and passing through the triple point (0.01 °C at
/// 0.00611657 bar), capped at the critical point (220.64 bar). Below the
/// triple point it drops smoothly below 0 °C (brine stability) and falls
/// below `t_min_c` near 1 mbar; zero or negative pressure returns −273.15 °C.
pub fn boiling_point_c(pressure_bar: f64) -> f64 {
    if pressure_bar <= 0.0 {
        return -273.15;
    }
    // Physical constants of H2O (not knobs): standard boiling point and
    // mean ΔH_vap / R across 0–100 °C matching the triple point.
    const P_ATM_BAR: f64 = 1.01325;
    const T_BOIL_K: f64 = 373.15;
    const DH_OVER_R_K: f64 = 5209.0;
    const P_CRIT_BAR: f64 = 220.64;
    const T_CRIT_C: f64 = 373.95;
    let p = pressure_bar.min(P_CRIT_BAR);
    let inv_t = 1.0 / T_BOIL_K - (p / P_ATM_BAR).ln_d() / DH_OVER_R_K;
    if inv_t <= 0.0 {
        return T_CRIT_C;
    }
    (1.0 / inv_t - 273.15).clamp(-273.15, T_CRIT_C)
}

impl EvolutionParams {
    /// Upper thermal limit for liquid-water life (°C) at `pressure_bar`:
    /// capped at both the biochemical ceiling (`t_max_c`) and water's
    /// boiling point at the surface pressure.
    pub fn max_temp_c(&self, pressure_bar: f64) -> f64 {
        self.t_max_c.min(boiling_point_c(pressure_bar))
    }

    /// Photochemical lifetime of atmospheric methane (years) at `o2_bar`:
    /// `ch4_lifetime_anoxic_kyr` in anoxic air (~10 kyr), shortened by
    /// `1 + o2_bar / ch4_o2_half_bar` (~10 yr at modern 0.21 bar O2).
    pub fn ch4_lifetime_yr(&self, o2_bar: f64) -> f64 {
        let anoxic_yr = self.ch4_lifetime_anoxic_kyr.get().max(1e-6) * 1e3;
        anoxic_yr / (1.0 + o2_bar.max(0.0) / self.ch4_o2_half_bar.max(1e-12))
    }
}

// ------------------------------------------------------------ innovations

pub use crate::traits::{Mask, TraitSpec, bit};
use crate::traits::{Effect, Fold, Jumps, Pressure, Signal, Table};

/// Indices into the hidden innovation tree.
pub mod innov {
    pub const PHOTOSYNTHESIS: usize = 0;
    pub const OXYGENIC: usize = 1;
    pub const RESPIRATION: usize = 2;
    pub const PREDATION: usize = 3;
    pub const MULTICELLULAR: usize = 4;
    pub const HARD_PARTS: usize = 5;
    pub const DESICCATION: usize = 6;
    pub const ROOTS: usize = 7;
    pub const ROCK_DISSOLVING: usize = 8;
    pub const ANTIFREEZE: usize = 9;
    pub const DARK_PIGMENT: usize = 10;
    pub const REFLECTIVE: usize = 11;
    pub const METHANOGENESIS: usize = 12;
    pub const FLIGHT: usize = 13;
    pub const BURROWING: usize = 14;
    pub const SPORES: usize = 15;
    pub const LIGNIN: usize = 16;
    pub const LIGNIN_DECAY: usize = 17;
    pub const TOOL_USE: usize = 18;
    pub const ENDOTHERMY: usize = 19;
    pub const EYES: usize = 20;
    pub const SOCIALITY: usize = 21;
    pub const LANGUAGE: usize = 22;
    pub const FIRE_USE: usize = 23;
}
use innov::*;

/// Body sizes, log10 kg: a typical single cell, the largest single cell,
/// the smallest many-celled body, and the largest anything can be.
pub const UNICELL_LOG_KG: f64 = -12.0;
pub const UNICELL_MAX_LOG_KG: f64 = -9.0;
pub const MULTICELL_MIN_LOG_KG: f64 = -8.0;
pub const MAX_LOG_KG: f64 = 5.0;

// --------------------------------------------------------------- taxonomy

/// Taxon ranks, broadest first. Species are the lineages themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Rank {
    Class,
    Order,
    Family,
    Genus,
}

/// A named group in the tree of life. Each taxon is founded by one
/// lineage and takes its name from its founding genus, so names trace
/// ancestry: genus Melanorhiza → family Melanorhizaceae → order
/// Melanorhizales (see `names`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Taxon {
    pub rank: Rank,
    pub name: String,
    /// The enclosing taxon (genus → family → order → class); None for
    /// classes.
    pub parent: Option<u32>,
    pub born_myr: f64,
    /// Grammatical gender of the genus name, which epithets agree with
    /// (families and orders share their genus's).
    pub gender: names::Gender,
    /// Where the name comes from: "Greek melas 'black' + Greek rhiza 'root'".
    pub etymology: String,
}

// ---------------------------------------------------------------- lineage

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Habitat {
    Sea = 0,
    Land = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Energy {
    Chemo = 0,
    Photo = 1,
    Hetero = 2,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Lineage {
    /// Node in the tree of life.
    pub node: u32,
    pub habitat: Habitat,
    pub energy: Energy,
    /// Trait bits (rows of the world's trait table).
    pub innov: Mask,
    /// Thermal optimum and tolerance (°C, K).
    pub t_opt: f64,
    pub t_tol: f64,
    /// Water need on land: rain giving 63 % of full yield, relative.
    pub water_need: f64,
    /// Dispersal ability (1 = typical).
    pub dispersal: f64,
    /// −1 dark … +1 reflective.
    pub pigment: f64,
    /// Hidden body-plan vector; attractors pull it.
    pub form: [f64; 4],
    /// Attractor reached, if any.
    pub converged: Option<u8>,
    /// Adaptive-radiation boost, decays.
    pub radiation: f64,
    /// Density per region (capacity units).
    pub pop: Vec<f32>,
    /// Global biomass, fraction of the planet at unit density.
    pub biomass: f64,
    /// Typical adult body mass, log10 kg (−12 ≈ a bacterium, 0 = 1 kg).
    pub size: f64,
    /// Genus taxon (index into `Evolution::taxa`).
    pub genus: u32,
    /// Binomial name: genus and species epithet ("Vashal ornu").
    pub name: String,
}

impl Lineage {
    pub fn has(&self, i: usize) -> bool {
        self.innov & bit(i) != 0
    }

    /// A generated description from the traits.
    pub fn describe(&self, attractors: &[Attractor]) -> String {
        let colour = if self.pigment < -0.4 {
            "dark"
        } else if self.pigment > 0.4 {
            "silvery"
        } else if self.form[3] > 0.3 {
            "ruddy"
        } else if self.form[3] < -0.3 {
            "pale"
        } else {
            "green-grey"
        };
        let place = match self.habitat {
            Habitat::Sea if self.energy == Energy::Chemo => "vent",
            Habitat::Sea if self.t_opt < 5.0 => "polar-sea",
            Habitat::Sea => "sea",
            Habitat::Land if self.water_need < 0.5 => "desert",
            Habitat::Land if self.t_opt < 3.0 => "tundra",
            Habitat::Land => "land",
        };
        let diet = match self.energy {
            Energy::Chemo if self.has(METHANOGENESIS) => "methane-making",
            Energy::Chemo => "rock-eating",
            Energy::Photo => "sun-feeding",
            Energy::Hetero if self.has(LIGNIN_DECAY) => "wood-rotting",
            Energy::Hetero if self.has(MULTICELLULAR) => "predatory",
            Energy::Hetero => "grazing",
        };
        let body = self.body(attractors);
        format!("{}, a {colour} {place} {diet} {body}", self.name)
    }

    /// The body-plan noun: "frond", "shellback", or the attractor's name.
    pub fn body(&self, attractors: &[Attractor]) -> String {
        if let Some(a) = self.converged.and_then(|k| attractors.get(k as usize)) {
            a.name.clone()
        } else if !self.has(MULTICELLULAR) {
            ["film", "mat", "bloom", "lattice"][quadrant(self.form[0], self.form[1])].to_string()
        } else if self.has(FLIGHT) {
            "glider".into()
        } else if self.has(TOOL_USE) {
            "toolmaker".into()
        } else if self.energy == Energy::Photo && self.has(LIGNIN) {
            ["tree", "spire", "canopy", "thicket"][quadrant(self.form[0], self.form[2])].into()
        } else if self.energy == Energy::Photo && self.has(ROOTS) {
            ["frond", "tower", "creeper", "cushion"][quadrant(self.form[0], self.form[2])].into()
        } else if self.has(BURROWING) {
            "burrower".into()
        } else if self.has(HARD_PARTS) {
            "shellback".into()
        } else {
            ["crawler", "drifter", "swimmer", "colony"][quadrant(self.form[1], self.form[2])].into()
        }
    }
}

/// "a" or "an" before `word`.
pub fn article(word: &str) -> &'static str {
    if word.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" }
}

fn quadrant(a: f64, b: f64) -> usize {
    (a > 0.0) as usize + 2 * (b > 0.0) as usize
}

/// A node in the tree of life.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Node {
    pub parent: u32,
    pub born_myr: f64,
    pub died_myr: Option<f64>,
    pub name: String,
    /// Genus taxon of this lineage.
    pub genus: u32,
}

pub const ROOT: u32 = u32::MAX;

/// A body plan that pays off in many niches.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Attractor {
    pub form: [f64; 4],
    pub requires: Mask,
    pub name: String,
    /// Independent arrivals so far.
    pub arrivals: u32,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Event {
    pub time_myr: f64,
    pub kind: EventKind,
    /// The lineage it happened to, if any.
    pub node: Option<u32>,
    pub text: String,
}

/// A closed era of life's history: eras end at mass extinctions and are
/// named after the lineage that dominated them (`names::era`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Era {
    pub start_myr: f64,
    pub end_myr: f64,
    pub name: String,
    pub etymology: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EventKind {
    /// A new innovation, first or independent.
    Innovation,
    /// First life on land and similar milestones.
    Milestone,
    /// A lineage reached a body-plan attractor.
    Convergence,
    /// A lineage lost a trait it no longer needed.
    Loss,
    MassExtinction,
}

/// One row of the tree-of-life view.
#[derive(Clone, Debug)]
pub struct TreeRow {
    pub node: u32,
    /// Row of the parent, if it is shown.
    pub parent_row: Option<usize>,
    pub born_myr: f64,
    pub died_myr: Option<f64>,
    /// Biomass if alive.
    pub biomass: Option<f64>,
}

/// Physical conditions of an ecoregion.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct RegionEnv {
    pub land: f64,
    pub temp_c: f64,
    pub precip_m_yr: f64,
    pub soil_fertility: f64,
    pub sea_fertility: f64,
    /// Hydrothermal activity 0–1.
    pub vent: f64,
    /// Ice-covered share.
    pub ice: f64,
    /// Annual light relative to the equator.
    pub light: f64,
    pub plate: u16,
}

impl RegionEnv {
    /// The temperature life in `habitat` lives at: the surface on land; in
    /// the sea, never below freezing, since water under ice stays liquid.
    pub fn temp_for(&self, habitat: Habitat, p: &EvolutionParams) -> f64 {
        match habitat {
            Habitat::Land => self.temp_c,
            Habitat::Sea => self.temp_c.max(p.sea_min_temp_c),
        }
    }
}

/// Inputs from the physics, on the terrain mesh.
pub struct Environment<'a> {
    pub mesh: &'a Mesh,
    pub elevation: &'a [f64],
    pub sea: f64,
    pub temperature_c: &'a [f64],
    pub precip_m_yr: &'a [f64],
    pub soil_fertility: &'a [f64],
    pub sea_fertility: &'a [f64],
    /// Hydrothermal source per cell (spreading ridges, arcs), 0–1.
    pub vent: &'a [f64],
    /// Mantle plume positions.
    pub plumes: &'a [V3],
    pub plate: &'a [u16],
    /// Angular velocity per plate, rad/yr.
    pub plate_omega: &'a [V3],
    pub ice_temp_c: f64,
    pub o2_bar: f64,
    pub surface_pressure_bar: f64,
    pub radius_m: f64,
}

/// Global indices of life's effect, each a fraction of the planet at unit
/// density.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct LifeTotals {
    pub biomass: f64,
    pub land_biomass: f64,
    pub oxygenic: f64,
    pub methanogens: f64,
    pub shells: f64,
    /// Woody land plants, and the part of them left undecayed (coal).
    pub wood: f64,
    pub coal: f64,
    /// Tool users.
    pub tool_users: f64,
    /// Wildfire activity: the land-area mean of `Evolution::fire`.
    pub fire: f64,
    pub alive: usize,
    pub discovered: u32,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Evolution {
    pub mesh: Mesh,
    /// Terrain cell → region.
    pub owner: Vec<u32>,
    pub env: Vec<RegionEnv>,
    area: Vec<f64>,
    pub lineages: Vec<Lineage>,
    pub tree: Vec<Node>,
    pub events: Vec<Event>,
    pub attractors: Vec<Attractor>,
    /// Per-world innovation weights; 0 = locked.
    weights: Vec<f64>,
    /// Traits that have appeared, and independent origins of each.
    pub discovered: Mask,
    pub origins: Vec<u32>,
    /// Traits some lineage has lost, and how many times.
    pub losses: Vec<u32>,
    /// Traits made for this world by the rules (`rules/life.luau`), after
    /// the authored ones in the table (`Evolution::table`).
    pub generated: Vec<TraitSpec>,
    /// Body plans and trait marks made for this world by the rules
    /// (`rules/bodies.luau`), after the authored ones (`sim::bodies`).
    /// Plates read them; the simulation does not.
    pub bodies: Vec<crate::bodies::Plan>,
    pub body_marks: Vec<crate::bodies::MarkRow>,
    /// Per trait, the traits that meet each capability it needs
    /// (`traits::need_masks`); rebuilt on demand, never saved.
    #[serde(skip)]
    need_cache: std::sync::OnceLock<Vec<Vec<Mask>>>,
    pub time_myr: f64,
    pub totals: LifeTotals,
    /// Per region, 0–1: producer cover on land, rock-dissolving cover,
    /// burrower density; and albedo change.
    pub cover: Vec<f64>,
    pub rock: Vec<f64>,
    pub burrow: Vec<f64>,
    pub albedo: Vec<f64>,
    /// Wood density and its undecayed share per region.
    pub wood: Vec<f64>,
    pub undecayed: Vec<f64>,
    /// Wildfire activity per region, 0–1: fuel (land plant cover), oxygen,
    /// dryness and warmth together (`Evolution::fires`).
    pub fire: Vec<f64>,
    /// Fire the player set per region (`Evolution::ignite`), 0–1, dying
    /// down e-fold per `IGNITED_MYR`; it adds to `fire`.
    pub ignited: Vec<f64>,
    /// Orders, families and genera.
    pub taxa: Vec<Taxon>,
    /// The world's phonology, as indices into `CONSONANTS` and `VOWELS`.
    consonants: Vec<u8>,
    vowels: Vec<u8>,
    rng: Rng,
    /// Names draw from their own stream, so naming never changes the
    /// dynamics.
    name_rng: Rng,
    /// Which synonyms this world prefers (`names::genus`); fixed per world,
    /// so forecast branches name in the same style.
    pub(crate) name_style: u64,
    /// Milestones reached, in order (`milestones::milestones()`).
    pub reached: Vec<Reached>,
    /// Closed eras, oldest first; the present era is `current_era`.
    pub eras: Vec<Era>,
    /// Lineages alive before the last mass extinction, until diversity
    /// gets back there.
    recovery_target: Option<usize>,
}

/// A fire the player sets dies down e-fold over this long, Myr.
const IGNITED_MYR: f64 = 1.0;

const CONSONANTS: [&str; 20] =
    ["b", "d", "f", "g", "h", "k", "l", "m", "n", "p", "r", "s", "t", "v", "z", "th", "sk", "qu", "x", "dr"];
const VOWELS: [&str; 9] = ["a", "e", "i", "o", "u", "ae", "y", "ou", "ia"];

impl Evolution {
    pub fn new(fine: &Mesh, p: &EvolutionParams, seed: u64) -> Self {
        let mesh = Mesh::icosphere(p.region_level.min(fine.level));
        let owner = fine.pos.par_iter().map(|&x| mesh.nearest_fast(x)).collect();
        let mut rng = Rng::new(seed ^ 0x11fe_5eed);
        let mut name_rng = Rng::new(seed ^ 0x7a40_0a3e);
        // A phonology per world: names sound alike within a world.
        let mut consonants: Vec<u8> = (0..CONSONANTS.len() as u8).collect();
        let mut vowels: Vec<u8> = (0..VOWELS.len() as u8).collect();
        shuffle(&mut consonants, &mut name_rng);
        shuffle(&mut vowels, &mut name_rng);
        consonants.truncate(9);
        vowels.truncate(4);
        let mut weights = vec![1.0; crate::traits::authored().len()];
        for w in &mut weights {
            *w = (p.innovation_weight_sigma * gaussian(&mut rng)).exp_d();
            if rng.f64() < p.innovation_lock_chance {
                *w = 0.0;
            }
        }
        let nt = weights.len();
        let n = mesh.len();
        let area = mesh.area.clone();
        let mut evo = Evolution {
            owner,
            env: vec![RegionEnv::default(); n],
            area,
            lineages: Vec::new(),
            tree: Vec::new(),
            events: Vec::new(),
            attractors: Vec::new(),
            weights,
            discovered: 0,
            losses: vec![0; nt],
            origins: vec![0; nt],
            generated: Vec::new(),
            bodies: Vec::new(),
            body_marks: Vec::new(),
            need_cache: std::sync::OnceLock::new(),
            time_myr: 0.0,
            totals: LifeTotals::default(),
            cover: vec![0.0; n],
            rock: vec![0.0; n],
            burrow: vec![0.0; n],
            albedo: vec![0.0; n],
            wood: vec![0.0; n],
            undecayed: vec![0.0; n],
            fire: vec![0.0; n],
            ignited: vec![0.0; n],
            taxa: Vec::new(),
            consonants,
            vowels,
            rng,
            name_rng,
            name_style: seed ^ 0x57e1_e5ee,
            reached: Vec::new(),
            eras: Vec::new(),
            recovery_target: None,
            mesh,
        };
        for _ in 0..p.attractor_count {
            let form = [0; 4].map(|_| evo.rng.range(-1.0, 1.0));
            let requires = match evo.rng.below(3) {
                0 => bit(MULTICELLULAR),
                1 => bit(HARD_PARTS),
                _ => 0,
            };
            let taken: Vec<String> = evo.attractors.iter().map(|a| a.name.clone()).collect();
            let name = names::form_name(form, &taken, &mut evo.name_rng);
            evo.attractors.push(Attractor { form, requires, name, arrivals: 0 });
        }
        evo
    }

    /// Seed the starting biosphere and settle populations to capacity.
    pub fn seed(&mut self, p: &EvolutionParams, env: &Environment) {
        self.update_env(env);
        let founders = crate::biospheres::by_key(&p.biosphere).map_or(&[][..], |b| &b.founders[..]);
        for &crate::biospheres::Founder { habitat, energy, innov, t_opt } in founders {
            let node = self.tree.len() as u32;
            let form = [0; 4].map(|_| self.rng.range(-1.0, 1.0));
            let mut l = Lineage {
                node,
                habitat,
                energy,
                innov,
                t_opt,
                t_tol: 12.0,
                water_need: 1.0,
                dispersal: 1.0,
                pigment: 0.0,
                form,
                converged: None,
                radiation: 0.0,
                pop: vec![0.0; self.mesh.len()],
                biomass: 0.0,
                size: if innov & bit(MULTICELLULAR) != 0 { -1.0 } else { UNICELL_LOG_KG },
                genus: 0,
                name: String::new(),
            };
            let view = names::View::of(&l);
            l.genus = self.found_taxa(p, Rank::Class, None, &view, None);
            l.name = self.binomial(l.genus, &view, None, None, None);
            self.tree.push(Node { parent: ROOT, born_myr: 0.0, died_myr: None, name: l.name.clone(), genus: l.genus });
            for k in 0..self.table().len() {
                if innov & bit(k) != 0 && self.discovered & bit(k) == 0 {
                    self.origins[k] += 1;
                }
            }
            self.discovered |= innov;
            // Start at capacity alone; competition settles the rest.
            let t_max = p.max_temp_c(env.surface_pressure_bar);
            let food = [1.0, 0.5];
            for r in 0..self.mesh.len() {
                let fold = self.fold(p, &l);
                l.pop[r] = capacity(p, &l, &fold, &self.env[r], env.o2_bar, t_max, food, [0.0; 2], Local::default()) as f32;
            }
            self.lineages.push(l);
        }
        let t_max = p.max_temp_c(env.surface_pressure_bar);
        for _ in 0..10 {
            self.ecology(p, 0.5, env.o2_bar, t_max);
        }
        // A starting biosphere arrives with its milestones already behind it.
        if let Some(first) = self.lineages.first() {
            let node = first.node;
            self.mark(milestones::index("first_life"), Some(node));
        }
        for k in 0..self.table().len() {
            if let Some(mi) = milestones::for_innovation(k)
                && let Some(l) = self.lineages.iter().find(|l| l.has(k))
            {
                let node = l.node;
                self.mark(mi, Some(node));
            }
        }
        self.feedbacks(p);
        self.fires(p, env.o2_bar, 0.0);
        self.check_milestones(env.o2_bar, false);
    }

    /// Replace the random streams (forecast branches).
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed ^ 0x11fe_5eed);
        self.name_rng = Rng::new(seed ^ 0x7a40_0a3e);
    }

    /// This world's trait table: the authored rows, then its generated ones.
    /// Per trait, the traits meeting each capability it needs.
    pub fn needs(&self) -> &[Vec<Mask>] {
        self.need_cache.get_or_init(|| crate::traits::need_masks(&self.table()))
    }

    pub fn table(&self) -> Table<'_> {
        Table { authored: crate::traits::authored(), extra: &self.generated }
    }

    /// Row `k` of this world's trait table.
    pub fn spec(&self, k: usize) -> &TraitSpec {
        self.table().get(k)
    }

    /// A lineage as naming sees it, with the themes of this world's own
    /// traits it carries.
    pub fn view_of(&self, l: &Lineage) -> names::View {
        let mut v = names::View::of(l);
        let n = crate::traits::authored().len();
        for (i, t) in self.generated.iter().enumerate() {
            if l.has(n + i)
                && let Some(th) = &t.theme
            {
                v.own_themes |= names::theme_bit(th);
            }
        }
        v
    }

    /// Everything a lineage's traits do, folded (see `traits::Fold`).
    pub fn fold(&self, p: &EvolutionParams, l: &Lineage) -> Fold {
        self.table().fold(l.innov, l.habitat, l.energy, &p.trait_upkeep)
    }

    /// Add traits generated for this world (by the Luau rules, once, when
    /// the world is made). Each is checked (`traits::check_generated`):
    /// rows that break the rules are refused with a reason, and rows that
    /// ask too little upkeep are made to pay. A row may require authored
    /// traits and earlier generated ones. Returns notes for the player.
    pub fn add_generated(&mut self, p: &EvolutionParams, rows: &[crate::traits::TraitRow]) -> Vec<String> {
        let mut notes = Vec::new();
        for row in rows {
            if self.table().len() >= crate::traits::MAX_TRAITS {
                notes.push(format!("generated trait `{}`: the table is full", row.slug));
                break;
            }
            let known: Vec<&str> = self.table().iter().map(|s| s.slug.as_str()).collect();
            if known.contains(&row.slug.as_str()) {
                notes.push(format!("generated trait `{}`: that slug is taken", row.slug));
                continue;
            }
            let mut spec = match crate::traits::resolve(row, &known) {
                Ok(s) => s,
                Err(e) => {
                    notes.push(format!("generated {e}"));
                    continue;
                }
            };
            match crate::traits::check_generated(&mut spec, p.generated_price) {
                Ok(note) => notes.extend(note),
                Err(e) => {
                    notes.push(e);
                    continue;
                }
            }
            // Its weight on this world comes from the slug, so it doesn't
            // disturb the evolution's random stream.
            let mut r = Rng::new(self.name_style ^ crate::rng::hash_str(&spec.slug));
            let mut w = (p.innovation_weight_sigma * gaussian(&mut r)).exp_d();
            if r.f64() < p.innovation_lock_chance {
                w = 0.0;
            }
            self.weights.push(w);
            self.origins.push(0);
            self.losses.push(0);
            self.generated.push(spec);
        }
        self.need_cache = std::sync::OnceLock::new();
        notes
    }

    /// A generated word in this world's phonology, capitalized.
    fn word(&mut self, syllables: usize) -> String {
        let mut s = String::new();
        for _ in 0..syllables {
            s += CONSONANTS[self.consonants[self.name_rng.below(self.consonants.len())] as usize];
            s += VOWELS[self.vowels[self.name_rng.below(self.vowels.len())] as usize];
        }
        if self.name_rng.f64() < 0.5 {
            s += ["n", "r", "s", "x", "l"][self.name_rng.below(5)];
        }
        let mut c = s.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => s,
        }
    }

    /// "Genus epithet" for a new species in `genus` with traits `v`, split
    /// from `parent` at `region`, founded on innovation `key`. The epithet
    /// is a Latin adjective agreeing with the genus, not yet used in it.
    fn binomial(
        &mut self,
        genus: u32,
        v: &names::View,
        parent: Option<&names::View>,
        key: Option<usize>,
        region: Option<usize>,
    ) -> String {
        let place = region.map(|r| {
            let e = &self.env[r];
            names::Place { z: self.mesh.pos[r][2], land: e.land, vent: e.vent, precip: e.precip_m_yr }
        });
        // Epithets already used in this genus: its species are the tree
        // nodes born since it was founded.
        let since = self.taxa[genus as usize].born_myr;
        let taken: Vec<String> = self
            .tree
            .iter()
            .rev()
            .take_while(|n| n.born_myr >= since)
            .filter(|n| n.genus == genus)
            .filter_map(|n| n.name.split_once(' ').map(|x| x.1.to_string()))
            .collect();
        let taken_ref: Vec<&str> = taken.iter().map(String::as_str).collect();
        let gender = self.taxa[genus as usize].gender;
        let genus_name = self.taxa[genus as usize].name.clone();
        let epithet =
            names::epithet(v, parent, key, place, &genus_name, gender, &taken_ref, self.name_style, &mut self.name_rng);
        let epithet = epithet.unwrap_or_else(|| loop {
            let w = self.word(2).to_lowercase();
            if !taken.contains(&w) {
                break w;
            }
        });
        format!("{} {epithet}", self.taxa[genus as usize].name)
    }

    /// Found a new taxon at `rank` and every narrower rank down to a genus,
    /// under `parent` (the taxon one rank up, None for an order), for a
    /// founder with traits `v`, founded on innovation `key`. Names come from
    /// the founder's traits (`names::genus`): the family and order share the
    /// genus's stem. Returns the new genus.
    fn found_taxa(
        &mut self,
        p: &EvolutionParams,
        rank: Rank,
        parent: Option<u32>,
        v: &names::View,
        key: Option<usize>,
    ) -> u32 {
        let coined = if self.name_rng.f64() < p.name_coined {
            // One syllable: coined sounds mix with Latin and Greek roots.
            Some(self.word(1).to_lowercase())
        } else {
            None
        };
        // A genus name not already in use.
        let mut n = names::genus(v, key, self.name_style, coined, &mut self.name_rng);
        for _ in 0..8 {
            if !self.taxa.iter().any(|t| t.name == n.genus) {
                break;
            }
            n = names::genus(v, key, self.name_style, None, &mut self.name_rng);
        }
        // Still taken: a prefix, as taxonomists do (Paraheliella,
        // Pseudoheliella), and a coined syllable only as a last resort.
        if self.taxa.iter().any(|t| t.name == n.genus) {
            let base = n.genus.to_lowercase();
            let free = ["Para", "Pseudo", "Neo", "Proto", "Eu", "Allo", "Meta"]
                .iter()
                .map(|p| format!("{p}{base}"))
                .find(|g| !self.taxa.iter().any(|t| &t.name == g));
            n.genus = match free {
                Some(g) => g,
                None => {
                    let tag = self.word(1).to_lowercase();
                    format!("{}{tag}", n.genus)
                }
            };
        }
        let born_myr = self.time_myr;
        let mut parent = parent;
        for r in [Rank::Class, Rank::Order, Rank::Family, Rank::Genus] {
            if r < rank {
                continue;
            }
            let name = match r {
                Rank::Class if self.taxa.iter().any(|t| t.name == n.class) => n.class_long.clone(),
                Rank::Class => n.class.clone(),
                Rank::Order => n.order.clone(),
                Rank::Family => n.family.clone(),
                Rank::Genus => n.genus.clone(),
            };
            let etymology = n.etymology.clone();
            self.taxa.push(Taxon { rank: r, name, parent, born_myr, gender: n.gender, etymology });
            parent = Some(self.taxa.len() as u32 - 1);
        }
        parent.expect("at least a genus")
    }

    /// The taxon enclosing `genus` at `rank`.
    pub fn taxon_at(&self, genus: u32, rank: Rank) -> u32 {
        let mut t = genus;
        while self.taxa[t as usize].rank > rank {
            match self.taxa[t as usize].parent {
                Some(p) => t = p,
                None => break,
            }
        }
        t
    }

    /// The genus a daughter of `genus` belongs to. Daughters stay in their
    /// parent's genus until it is older than `genus_span_myr`; then they
    /// found a new genus in the same family, or a new family in the same
    /// order if the family is older than `family_span_myr`. Higher ranks
    /// come from key innovations (see `InnovationSpec::founds`).
    fn genus_for_daughter(&mut self, p: &EvolutionParams, genus: u32, v: &names::View) -> u32 {
        let now = self.time_myr;
        if now - self.taxa[genus as usize].born_myr <= p.genus_span_myr {
            return genus;
        }
        let family = self.taxon_at(genus, Rank::Family);
        if now - self.taxa[family as usize].born_myr <= p.family_span_myr {
            return self.found_taxa(p, Rank::Genus, Some(family), v, None);
        }
        let order = self.taxon_at(genus, Rank::Order);
        self.found_taxa(p, Rank::Family, Some(order), v, None)
    }

    /// Reef-building life per terrain cell, 0–1: the density of shelled
    /// (`Armor`) sea lineages in the cell's region, saturating. The coast
    /// classifier turns it into reef coasts where the water is warm,
    /// shallow and clear.
    pub fn reef_life(&self, p: &EvolutionParams) -> Vec<f64> {
        let mut density = vec![0.0; self.mesh.len()];
        for l in &self.lineages {
            if l.habitat != Habitat::Sea || self.table().hooks(l.innov) & Effect::Armor.bit() == 0 {
                continue;
            }
            for (d, &x) in density.iter_mut().zip(&l.pop) {
                *d += x as f64;
            }
        }
        let cover: Vec<f64> = density.iter().map(|&d| 1.0 - (-p.reef_cover * d).exp_d()).collect();
        self.owner.iter().map(|&r| cover[r as usize]).collect()
    }

    /// A lineage's description with its place in the taxonomy:
    /// "Vashal ornu (Vashalales › Vashalidae), a pale sea …".
    pub fn describe(&self, l: &Lineage) -> String {
        let d = l.describe(&self.attractors);
        let rest = d.strip_prefix(l.name.as_str()).unwrap_or(&d);
        format!("{} ({}){rest}", l.name, self.higher_taxa(l.genus))
    }

    /// "Order › Family", for descriptions.
    pub fn higher_taxa(&self, genus: u32) -> String {
        let f = self.taxon_at(genus, Rank::Family);
        let o = self.taxon_at(genus, Rank::Order);
        format!("{} › {}", self.taxa[o as usize].name, self.taxa[f as usize].name)
    }

    pub fn region_of(&self, p: V3) -> usize {
        self.mesh.nearest_fast(p) as usize
    }

    /// Aggregate the physics onto the regions.
    fn update_env(&mut self, env: &Environment) {
        let n = self.mesh.len();
        let mut sum = vec![RegionEnv::default(); n];
        let mut w = vec![0.0; n];
        let mut land_w = vec![0.0; n];
        let mut sea_w = vec![0.0; n];
        for (i, &o) in self.owner.iter().enumerate() {
            let r = o as usize;
            let a = env.mesh.area[i];
            let s = &mut sum[r];
            let is_land = env.elevation[i] > env.sea;
            w[r] += a;
            s.temp_c += a * env.temperature_c[i];
            s.precip_m_yr += a * env.precip_m_yr[i];
            s.vent += a * env.vent[i];
            if env.temperature_c[i] < env.ice_temp_c {
                s.ice += a;
            }
            if is_land {
                s.land += a;
                land_w[r] += a;
                s.soil_fertility += a * env.soil_fertility[i];
            } else {
                sea_w[r] += a;
                s.sea_fertility += a * env.sea_fertility[i];
            }
        }
        let mut vents_from_plumes = vec![0.0; n];
        for &pl in env.plumes {
            vents_from_plumes[self.region_of(pl)] += 0.5;
        }
        for r in 0..n {
            let s = &sum[r];
            let wr = w[r].max(1e-30);
            let z = self.mesh.pos[r][2];
            let centre = env.mesh.nearest_fast(self.mesh.pos[r]) as usize;
            self.env[r] = RegionEnv {
                land: s.land / wr,
                temp_c: s.temp_c / wr,
                precip_m_yr: s.precip_m_yr / wr,
                soil_fertility: if land_w[r] > 0.0 { s.soil_fertility / land_w[r] } else { 0.0 },
                sea_fertility: if sea_w[r] > 0.0 { s.sea_fertility / sea_w[r] } else { 0.0 },
                vent: ((s.vent / wr) * 8.0 + vents_from_plumes[r]).min(1.0),
                ice: s.ice / wr,
                light: 1.0 - 0.6 * z * z,
                plate: env.plate[centre],
            };
        }
    }

    /// One evolutionary step of `dt_yr`.
    pub fn step(&mut self, p: &EvolutionParams, env: &Environment, dt_yr: f64) -> f64 {
        let dt = dt_yr / 1e6;
        self.time_myr += dt;
        let t_max = p.max_temp_c(env.surface_pressure_bar);
        self.update_env(env);
        self.ride_plates(env, dt_yr);
        self.disperse(p, dt);
        let stats = self.ecology(p, dt, env.o2_bar, t_max);
        self.innovate(p, dt, env.o2_bar, t_max, &stats);
        self.lose(p, dt, env.o2_bar, t_max, &stats);
        self.transfer(p, dt);
        self.split_ranges(p, t_max);
        self.bud(p, dt, t_max);
        self.adapt(p, dt, t_max, &stats);
        // Body size follows the body plan, however it was gained or lost
        // (founding, transfer, loss): many cells are at least a speck, a
        // single cell stays microscopic.
        for l in &mut self.lineages {
            l.size = if l.has(MULTICELLULAR) {
                l.size.max(MULTICELL_MIN_LOG_KG)
            } else {
                l.size.min(UNICELL_MAX_LOG_KG)
            };
        }
        self.extinguish(p);
        self.feedbacks(p);
        self.fires(p, env.o2_bar, dt_yr / 1e6);
        self.check_milestones(env.o2_bar, true);
        self.time_myr
    }

    /// Reach milestone `mi` (once per world), with an event naming the
    /// lineage `who` that reached it, if any.
    pub fn reach(&mut self, mi: usize, node: Option<u32>, who: Option<&str>) {
        if self.mark(mi, node) {
            let title = milestones::milestones()[mi].title.as_str();
            let text = match who {
                Some(w) => format!("{title}: {w}"),
                None => title.to_string(),
            };
            self.event(EventKind::Milestone, node, text);
        }
    }

    /// Record milestone `mi` as reached now, without an event. False if it
    /// already was.
    fn mark(&mut self, mi: usize, node: Option<u32>) -> bool {
        if self.reached.iter().any(|r| r.milestone as usize == mi) {
            return false;
        }
        self.reached.push(Reached { milestone: mi as u16, time_myr: self.time_myr, node });
        true
    }

    /// When milestone `key` was reached, if it has been.
    pub fn reached_at(&self, key: &str) -> Option<&Reached> {
        let mi = milestones::index(key);
        self.reached.iter().find(|r| r.milestone as usize == mi)
    }

    /// Reach the threshold milestones that now hold (`emit` false: quietly,
    /// for a starting biosphere).
    fn check_milestones(&mut self, o2_bar: f64, emit: bool) {
        let t = &self.totals;
        let hits: Vec<usize> = milestones::milestones()
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.reached.iter().any(|r| r.milestone as usize == *i))
            .filter(|(_, m)| match m.test {
                Test::O2Above(bar) => !self.lineages.is_empty() && o2_bar > bar,
                Test::Alive(n) => self.lineages.len() >= n,
                Test::Ever(n) => self.tree.len() >= n,
                Test::LandOverSea => t.biomass > 0.0 && t.land_biomass > t.biomass - t.land_biomass,
                Test::CoalAbove(c) => t.coal > c,
                Test::FireAbove(f) => t.fire > f,
                Test::First(_) | Test::Moment => false,
            })
            .map(|(i, _)| i)
            .collect();
        for mi in hits {
            if emit {
                self.reach(mi, None, None);
            } else {
                self.mark(mi, None);
            }
        }
        if let Some(target) = self.recovery_target
            && self.lineages.len() >= target
        {
            self.recovery_target = None;
            self.reach(milestones::index("recovery"), None, None);
        }
    }

    /// The present era: when it began, and a provisional name from the
    /// lineage dominating now (fixed when a mass extinction closes it).
    pub fn current_era(&self) -> Era {
        let start_myr = self.eras.last().map_or(0.0, |e| e.end_myr);
        let dominant = self.lineages.iter().max_by(|a, b| a.biomass.total_cmp(&b.biomass)).map(|l| self.view_of(l));
        let taken: Vec<String> = self.eras.iter().map(|e| e.name.clone()).collect();
        let (name, etymology) = names::era(dominant.as_ref(), &taken, self.name_style);
        Era { start_myr, end_myr: self.time_myr, name, etymology }
    }

    /// Close the present era, named after `dominant`; returns its name.
    fn close_era(&mut self, dominant: Option<&names::View>) -> String {
        let start_myr = self.eras.last().map_or(0.0, |e| e.end_myr);
        let taken: Vec<String> = self.eras.iter().map(|e| e.name.clone()).collect();
        let (name, etymology) = names::era(dominant, &taken, self.name_style);
        self.eras.push(Era { start_myr, end_myr: self.time_myr, name: name.clone(), etymology });
        name
    }

    /// Populations ride the crust: each region passes density downstream to
    /// neighbors on the same plate, in proportion to plate speed.
    fn ride_plates(&mut self, env: &Environment, dt_yr: f64) {
        let n = self.mesh.len();
        let spacing_m = self.mesh.mean_spacing() * env.radius_m;
        let mut moves: Vec<Vec<(u32, f32)>> = vec![Vec::new(); n];
        for r in 0..n {
            let plate = self.env[r].plate as usize;
            let Some(&omega) = env.plate_omega.get(plate) else { continue };
            let x = self.mesh.pos[r];
            let v = crate::mesh::scale(cross(omega, x), env.radius_m);
            for &j in self.mesh.neighbors(r) {
                if self.env[j as usize].plate as usize != plate {
                    continue;
                }
                let d = normalize(sub(self.mesh.pos[j as usize], x));
                let f = (dot(v, d) * dt_yr / spacing_m).max(0.0);
                if f > 0.0 {
                    moves[r].push((j, f.min(0.5) as f32));
                }
            }
        }
        self.lineages.par_iter_mut().for_each(|l| {
            let mut next = l.pop.clone();
            for r in 0..n {
                let n0 = l.pop[r];
                if n0 <= 0.0 {
                    continue;
                }
                for &(j, f) in &moves[r] {
                    let m = n0 * f;
                    next[r] -= m;
                    next[j as usize] += m;
                }
            }
            for x in &mut next {
                *x = x.max(0.0);
            }
            l.pop = next;
        });
    }

    fn disperse(&mut self, p: &EvolutionParams, dt: f64) {
        let mesh = &self.mesh;
        self.lineages.par_iter_mut().for_each(|l| {
            let s = (1.0 - (-p.dispersal_per_myr * l.dispersal * dt).exp_d()) as f32;
            let mut next = l.pop.clone();
            for r in 0..mesh.len() {
                let n0 = l.pop[r];
                if n0 <= 0.0 {
                    continue;
                }
                let nb = mesh.neighbors(r);
                let out = n0 * s;
                next[r] -= out;
                let each = out / nb.len() as f32;
                for &j in nb {
                    next[j as usize] += each;
                }
            }
            l.pop = next;
        });
        // Long jumps: a few founders far away.
        let count = self.lineages.len();
        for li in 0..count {
            let l = &self.lineages[li];
            let mut rate = p.jump_per_myr * l.dispersal;
            let table = Table { authored: crate::traits::authored(), extra: &self.generated };
            for (k, spec) in table.iter().enumerate() {
                if l.has(k) {
                    match spec.jumps {
                        Jumps::Normal => {}
                        Jumps::Flight => rate *= p.flight_jump_factor,
                        Jumps::Times(x) => rate *= x,
                    }
                }
            }
            if self.rng.f64() >= 1.0 - (-rate * dt).exp_d() {
                continue;
            }
            let Some(from) = self.random_occupied(li, p.occupancy) else { continue };
            let mut r = from;
            let hops = 2 + self.rng.below(p.jump_max_hops.max(2) as usize - 1);
            for _ in 0..hops {
                let nb = self.mesh.neighbors(r);
                r = nb[self.rng.below(nb.len())] as usize;
            }
            let founders = (p.occupancy * 3.0) as f32;
            let l = &mut self.lineages[li];
            if l.pop[r] < founders {
                l.pop[r] = founders;
            }
        }
    }

    fn random_occupied(&mut self, li: usize, occupancy: f64) -> Option<usize> {
        let l = &self.lineages[li];
        let total: f64 = l.pop.iter().map(|&x| x as f64).filter(|&x| x > occupancy).sum();
        if total <= 0.0 {
            return None;
        }
        let mut t = self.rng.f64() * total;
        for (r, &x) in l.pop.iter().enumerate() {
            let x = x as f64;
            if x > occupancy {
                t -= x;
                if t <= 0.0 {
                    return Some(r);
                }
            }
        }
        None
    }

    /// Growth and competition. Returns per-lineage pressure statistics.
    fn ecology(&mut self, p: &EvolutionParams, dt: f64, o2: f64, t_max: f64) -> Vec<Pressures> {
        let n = self.mesh.len();
        let count = self.lineages.len();
        // Each region lists its lineages in index order, on its own, in
        // parallel.
        let present: Vec<Vec<u16>> = (0..n)
            .into_par_iter()
            .map(|r| (0..count).filter(|&li| self.lineages[li].pop[r] > 0.0).map(|li| li as u16).collect())
            .collect();
        let phi = 1.0 - (-p.growth_per_myr * dt).exp_d();
        let lineages = &self.lineages;
        let envs = &self.env;
        let wood = &self.wood;
        let undecayed = &self.undecayed;
        let fire = &self.fire;
        let area = &self.area;
        let folds: Vec<Fold> = self.lineages.iter().map(|l| self.fold(p, l)).collect();
        let folds = &folds;
        // How much of a resource two lineages of one guild (habitat and
        // energy source) share depends only on the pair, not the region, so
        // it is worked out once per step: row `a`, column `b` is the share
        // `a` takes in `b`'s demand. Each entry on its own, in parallel.
        let s = p.shared_resource.clamp(0.0, 1.0);
        let mut share = vec![0.0f64; count * count];
        if count > 0 {
            share.par_chunks_mut(count).enumerate().for_each(|(a, row)| {
                let l = &lineages[a];
                for (b, c) in row.iter_mut().enumerate() {
                    let m = &lineages[b];
                    if m.habitat == l.habitat && m.energy == l.energy {
                        // A narrower niche (the overlap channel) shares less
                        // with the rest of its guild.
                        let o = if a == b { overlap(l, m) } else { overlap(l, m) * folds[a].overlap };
                        *c = s + (1.0 - s) * o;
                    }
                }
            });
        }
        let share = &share;
        // Per region: (lineage, new density, pressure sample).
        let results: Vec<Vec<(u16, f32, Sample)>> = present
            .par_iter()
            .enumerate()
            .map(|(r, list)| {
                let e = &envs[r];
                let (mut prod, mut het) = ([0.0f64; 2], [0.0f64; 2]);
                for &li in list {
                    let l = &lineages[li as usize];
                    let x = l.pop[r] as f64;
                    match l.energy {
                        Energy::Hetero => het[l.habitat as usize] += x,
                        _ => prod[l.habitat as usize] += x,
                    }
                }
                // Dryness depends only on the region.
                let arid = (-e.precip_m_yr / p.land_water_m_yr.max(1e-6)).exp_d();
                let local = Local { wood: wood[r], undecayed: undecayed[r], fire: fire.get(r).copied().unwrap_or(0.0) };
                let k: Vec<f64> = list
                    .iter()
                    .map(|&li| capacity(p, &lineages[li as usize], &folds[li as usize], e, o2, t_max, prod, het, local))
                    .collect();
                list.iter()
                    .enumerate()
                    .map(|(a, &li)| {
                        let l = &lineages[li as usize];
                        let f = &folds[li as usize];
                        let mut demand = 0.0;
                        let row = &share[li as usize * count..(li as usize + 1) * count];
                        for &lj in list {
                            let m = &lineages[lj as usize];
                            if m.habitat == l.habitat && m.energy == l.energy {
                                demand += row[lj as usize] * m.pop[r] as f64;
                            }
                        }
                        let x = l.pop[r] as f64;
                        let ratio = (k[a] / demand.max(1e-12)).clamp(1e-3, 1e3);
                        let mut next = x * ratio.powf_d(phi);
                        // Disease spreads best through a dominant host.
                        let total = prod[l.habitat as usize] + het[l.habitat as usize];
                        let dominance = if total > 0.0 { (x / total).min(1.0) } else { 0.0 };
                        if p.disease_per_myr > 0.0 && total > 0.0 {
                            next *= (-p.disease_per_myr * f.disease * dt * dominance.powf_d(p.disease_exponent)).exp_d();
                        }
                        if next < p.occupancy * 0.01 {
                            next = 0.0;
                        }
                        let crowd = if demand > 0.0 { 1.0 - x / demand } else { 0.0 };
                        let t = e.temp_for(l.habitat, p);
                        let w = area[r] * x;
                        let share = |h: usize| if prod[h] + het[h] > 0.0 { het[h] / (prod[h] + het[h]) } else { 0.0 };
                        let sample = Sample {
                            w,
                            wood: undecayed[r],
                            fire: fire.get(r).copied().unwrap_or(0.0),
                            temp: t,
                            crowd,
                            cold: ((5.0 - t) / 15.0).max(0.0),
                            heat: ((t - 28.0) / 10.0).max(0.0),
                            arid,
                            infertile: 1.0
                                - if l.habitat == Habitat::Land { e.soil_fertility } else { e.sea_fertility },
                            coast: (2.0 * e.land.min(1.0 - e.land)).clamp(0.0, 1.0),
                            ice: e.ice,
                            predation: share(l.habitat as usize),
                            dark: 1.0 - e.light,
                            vent: e.vent,
                            dominance,
                        };
                        (li, next as f32, sample)
                    })
                    .collect()
            })
            .collect();
        let mut stats = vec![Pressures::default(); count];
        for (r, list) in results.into_iter().enumerate() {
            for (li, x, s) in list {
                self.lineages[li as usize].pop[r] = x;
                stats[li as usize].add(&s);
            }
        }
        for (l, s) in self.lineages.iter_mut().zip(&mut stats) {
            l.biomass = l.pop.iter().zip(area).map(|(&x, &a)| x as f64 * a).sum::<f64>() / (4.0 * std::f64::consts::PI);
            s.finish();
        }
        stats
    }

    /// Pressure-driven innovations: each founds a new lineage where the
    /// pressure is felt, with an adaptive-radiation boost.
    fn innovate(&mut self, p: &EvolutionParams, dt: f64, o2: f64, t_max: f64, stats: &[Pressures]) {
        let count = self.lineages.len();
        let o2_ratio = (o2 / 0.21).min(1.0);
        for li in 0..count {
            if self.lineages.len() >= p.max_lineages as usize {
                return;
            }
            let l = &self.lineages[li];
            let s = &stats[li];
            if s.w <= 0.0 {
                continue;
            }
            let mut candidates: Vec<(usize, f64)> = Vec::new();
            let table = self.table();
            let needs = self.needs();
            for (k, spec) in table.iter().enumerate() {
                if l.has(k) || !crate::traits::ready(l.innov, spec.requires, &needs[k]) || self.weights[k] == 0.0 {
                    continue;
                }
                let pressure = pressure_on(&spec.pressure, l, s, o2, o2_ratio, p);
                if pressure > 0.0 {
                    candidates.push((k, pressure * self.weights[k] * table.rarity(k, &p.trait_rarity)));
                }
            }
            let total: f64 = candidates.iter().map(|c| c.1).sum();
            if total <= 0.0 {
                continue;
            }
            let chance = 1.0 - (-p.innovation_per_myr * total * dt).exp_d();
            if self.rng.f64() >= chance {
                continue;
            }
            let mut t = self.rng.f64() * total;
            let mut pick = candidates[0].0;
            for &(k, w) in &candidates {
                t -= w;
                if t <= 0.0 {
                    pick = k;
                    break;
                }
            }
            self.found_with(p, li, pick, t_max);
        }
    }

    /// Trait loss: traits that cost upkeep but relieve little pressure are
    /// dropped by a daughter lineage. A trait another trait depends on is
    /// kept, as are traits that set the energy source (losing them would
    /// leave the lineage with no way to live). Losing a habitat shift goes
    /// back (desiccation tolerance lost: a return to the sea).
    fn lose(&mut self, p: &EvolutionParams, dt: f64, o2: f64, t_max: f64, stats: &[Pressures]) {
        // Lineages founded by `innovate` this step have no stats yet.
        let count = stats.len().min(self.lineages.len());
        let o2_ratio = (o2 / 0.21).min(1.0);
        for li in 0..count {
            if self.lineages.len() >= p.max_lineages as usize {
                return;
            }
            let l = &self.lineages[li];
            let s = &stats[li];
            if s.w <= 0.0 {
                continue;
            }
            let table = self.table();
            // Needed: what a carried trait requires, and the only carrier of
            // a capability a carried trait needs.
            let needs = self.needs();
            let mut needed: Mask = table.iter().enumerate().filter(|&(k, _)| l.has(k)).fold(0, |m, (_, t)| m | t.requires);
            for (k, ms) in needs.iter().enumerate() {
                if l.has(k) {
                    for &m in ms {
                        let have = l.innov & m;
                        if have.count_ones() == 1 {
                            needed |= have;
                        }
                    }
                }
            }
            let mut candidates: Vec<(usize, f64)> = Vec::new();
            for (k, spec) in table.iter().enumerate() {
                let cost = 1.0 - table.upkeep(k, &p.trait_upkeep);
                if !l.has(k) || needed & bit(k) != 0 || spec.gain.energy.is_some() || cost <= 0.0 {
                    continue;
                }
                let pressure = pressure_on(&spec.pressure, l, s, o2, o2_ratio, p);
                candidates.push((k, cost / (1.0 + pressure / p.loss_pressure.max(1e-9))));
            }
            let total: f64 = candidates.iter().map(|c| c.1).sum();
            if total <= 0.0 || self.rng.f64() >= 1.0 - (-p.loss_per_myr * total * dt).exp_d() {
                continue;
            }
            let mut t = self.rng.f64() * total;
            let mut pick = candidates[0].0;
            for &(k, w) in &candidates {
                t -= w;
                if t <= 0.0 {
                    pick = k;
                    break;
                }
            }
            self.found_without(p, li, pick, t_max);
        }
    }

    /// A daughter lineage that has lost innovation `k`, undoing what gaining
    /// it did.
    fn found_without(&mut self, p: &EvolutionParams, li: usize, k: usize, t_max: f64) {
        let gain = self.spec(k).gain;
        // A lineage returning to the sea starts where land meets water.
        let back = gain.habitat.is_some();
        let region = if back {
            let l = &self.lineages[li];
            (0..self.mesh.len())
                .filter(|&r| l.pop[r] as f64 > p.occupancy && self.env[r].land < 0.95)
                .min_by(|&a, &b| (self.env[a].land - 0.5).abs().total_cmp(&(self.env[b].land - 0.5).abs()))
        } else {
            self.random_occupied(li, p.occupancy)
        };
        let Some(region) = region else { return };
        let mut d = self.daughter(p, li, region, 0.3, t_max);
        d.innov &= !bit(k);
        d.radiation = 0.5;
        if back {
            d.habitat = Habitat::Sea;
        }
        if gain.pigment.is_some() {
            d.pigment = 0.0;
        }
        if gain.tolerance_mul != 1.0 {
            d.t_tol /= gain.tolerance_mul;
        }
        if gain.water_need_mul != 1.0 {
            d.water_need /= gain.water_need_mul;
        }
        if gain.dispersal_mul != 1.0 {
            d.dispersal /= gain.dispersal_mul;
        }
        let first = self.losses[k] == 0;
        self.losses[k] += 1;
        let what = self.spec(k).name.clone();
        if self.losses[k] <= 3 {
            let text = if back {
                format!("{} lost {what} and returned to the sea", d.name)
            } else {
                format!("{} lost {what}", d.name)
            };
            self.event(EventKind::Loss, Some(d.node), text);
        }
        if first && back {
            self.reach(milestones::index("return_to_sea"), Some(d.node), Some(&d.name));
        }
        self.lineages.push(d);
    }

    /// A daughter lineage carrying innovation `k`.
    fn found_with(&mut self, p: &EvolutionParams, li: usize, k: usize, t_max: f64) {
        let (gain, founds) = (self.spec(k).gain, self.spec(k).founds);
        // Land founders start on the most coastal occupied region.
        let region = if gain.at_coast {
            let l = &self.lineages[li];
            (0..self.mesh.len())
                .filter(|&r| l.pop[r] as f64 > p.occupancy && self.env[r].land > 0.05)
                .max_by(|&a, &b| self.env[a].land.min(0.5).total_cmp(&self.env[b].land.min(0.5)))
        } else {
            self.random_occupied(li, p.occupancy)
        };
        let Some(region) = region else { return };
        // A key innovation founds a new order or family, named for the
        // energy source the founder will have.
        let energy = gain.energy.unwrap_or(self.lineages[li].energy);
        let parent = match founds {
            Rank::Class => None,
            Rank::Order => Some(self.taxon_at(self.lineages[li].genus, Rank::Class)),
            Rank::Family => Some(self.taxon_at(self.lineages[li].genus, Rank::Order)),
            Rank::Genus => Some(self.taxon_at(self.lineages[li].genus, Rank::Family)),
        };
        let view = self.view_of(&self.lineages[li]).gained(k, &gain).founding_on(self.spec(k));
        let genus = self.found_taxa(p, founds, parent, &view, Some(k));
        let founded = self.taxa[self.taxon_at(genus, founds) as usize].name.clone();
        let mut d = self.daughter_in(p, li, region, 0.3, Some((genus, k)), t_max);
        d.innov |= bit(k);
        if k == MULTICELLULAR {
            d.size = d.size.max(MULTICELL_MIN_LOG_KG);
        }
        d.radiation = 1.0;
        d.energy = energy;
        if let Some((habitat, founders)) = gain.habitat {
            d.habitat = habitat;
            d.pop[region] = (p.occupancy * founders) as f32;
        }
        if let Some(pigment) = gain.pigment {
            d.pigment = pigment;
        }
        // Multipliers of exactly 1 change nothing, so they are skipped.
        if gain.tolerance_mul != 1.0 {
            d.t_tol *= gain.tolerance_mul;
        }
        if gain.water_need_mul != 1.0 {
            d.water_need *= gain.water_need_mul;
        }
        if gain.dispersal_mul != 1.0 {
            d.dispersal *= gain.dispersal_mul;
        }
        let first = self.discovered & bit(k) == 0;
        self.discovered |= bit(k);
        self.origins[k] += 1;
        let what = self.spec(k).name.clone();
        let rank = match founds {
            Rank::Class => "class",
            Rank::Order => "order",
            _ => "family",
        };
        let text = if first {
            format!("{} evolved {what}: a new branch of life, the {rank} {founded}", d.name)
        } else {
            let n = self.origins[k];
            format!("{} evolved {what} independently (origin {n}), founding the {rank} {founded}", d.name)
        };
        if first || self.origins[k] <= 5 {
            self.event(EventKind::Innovation, Some(d.node), text);
        }
        if first && let Some(mi) = milestones::for_innovation(k) {
            self.reach(mi, Some(d.node), Some(&d.name));
        }
        self.lineages.push(d);
    }

    /// A new lineage budded from `li` in `region`, taking `share` of the
    /// population there, with drifted traits.
    fn daughter(&mut self, p: &EvolutionParams, li: usize, region: usize, share: f32, t_max: f64) -> Lineage {
        self.daughter_in(p, li, region, share, None, t_max)
    }

    /// As `daughter`; `founding` is the genus and innovation of a daughter
    /// founded on an innovation. Otherwise it goes in the parent's genus or a
    /// new one by age (`genus_for_daughter`). The name is chosen after the
    /// traits drift, so the epithet can describe how it differs.
    fn daughter_in(
        &mut self,
        p: &EvolutionParams,
        li: usize,
        region: usize,
        share: f32,
        founding: Option<(u32, usize)>,
        t_max: f64,
    ) -> Lineage {
        let parent_genus = self.lineages[li].genus;
        let parent_node = self.lineages[li].node;
        let node = self.tree.len() as u32;
        let local_t = self.env[region].temp_for(self.lineages[li].habitat, p);
        let g = [0; 8].map(|_| gaussian(&mut self.rng));
        let mut d = self.lineages[li].clone();
        let parent = &mut self.lineages[li];
        d.pop = vec![0.0; self.mesh.len()];
        let take = parent.pop[region] * share;
        parent.pop[region] -= take;
        d.pop[region] = take;
        d.node = node;
        d.radiation = 0.0;
        // Peripheral populations start adapted to where they split off.
        let t_hi = t_max.max(p.t_min_c);
        d.t_opt = (0.5 * (d.t_opt + local_t) + p.mutation_temp_k * g[0]).clamp(p.t_min_c, t_hi);
        d.t_tol = (d.t_tol * (p.mutation_trait * g[1]).exp_d()).clamp(2.0, 40.0);
        d.water_need = (d.water_need * (p.mutation_trait * g[2]).exp_d()).clamp(0.1, 5.0);
        d.dispersal = (d.dispersal * (p.mutation_trait * g[3]).exp_d()).clamp(0.05, 20.0);
        d.pigment = (d.pigment + 0.5 * p.mutation_trait * g[4]).clamp(-1.0, 1.0);
        for k in 0..4 {
            d.form[k] = (d.form[k] + p.mutation_trait * g[4 + k]).clamp(-1.5, 1.5);
        }
        // Body size drifts at each split, a little upward on average (Cope's
        // rule). Its noise comes from the node, so the evolution's random
        // stream, and everything drawn from it, is unchanged.
        let mut size_rng = Rng::new((node as u64 + 1).wrapping_mul(0x5851_f42d_4c95_7f2d) ^ 0x51ce);
        let cap = if d.has(MULTICELLULAR) { MAX_LOG_KG } else { UNICELL_MAX_LOG_KG };
        d.size = (d.size + p.size_drift * gaussian(&mut size_rng) + p.size_trend).clamp(UNICELL_LOG_KG - 3.0, cap);
        let parent_view = self.view_of(&self.lineages[li]);
        let key = founding.map(|f| f.1);
        let view = match key {
            Some(k) => {
                let gain = self.spec(k).gain;
                self.view_of(&d).gained(k, &gain).founding_on(self.spec(k))
            }
            None => self.view_of(&d),
        };
        d.genus = match founding {
            Some((g, _)) => g,
            None => self.genus_for_daughter(p, parent_genus, &view),
        };
        d.name = self.binomial(d.genus, &view, Some(&parent_view), key, Some(region));
        self.tree.push(Node {
            parent: parent_node,
            born_myr: self.time_myr,
            died_myr: None,
            name: d.name.clone(),
            genus: d.genus,
        });
        self.pull_to_attractor(p, &mut d);
        d
    }

    /// Carcinization: body plans near an attractor fall into it.
    fn pull_to_attractor(&mut self, p: &EvolutionParams, d: &mut Lineage) {
        let was = d.converged;
        let mut best: Option<(usize, f64)> = None;
        for (k, a) in self.attractors.iter().enumerate() {
            if d.innov & a.requires != a.requires {
                continue;
            }
            let dist = (0..4).map(|i| (d.form[i] - a.form[i]).powi(2)).sum::<f64>().sqrt();
            if dist < p.attractor_capture && best.is_none_or(|b| dist < b.1) {
                best = Some((k, dist));
            }
        }
        let Some((k, _)) = best else {
            d.converged = None;
            return;
        };
        let a = &self.attractors[k];
        for i in 0..4 {
            d.form[i] += (a.form[i] - d.form[i]) * p.attractor_pull;
        }
        let dist = (0..4).map(|i| (d.form[i] - a.form[i]).powi(2)).sum::<f64>().sqrt();
        d.converged = if dist < 0.25 { Some(k as u8) } else { None };
        if d.converged.is_some() && was != d.converged {
            let a = &mut self.attractors[k];
            a.arrivals += 1;
            let (n, name) = (a.arrivals, a.name.clone());
            if n == 2 {
                self.reach(milestones::index("convergence"), Some(d.node), Some(&d.name));
            }
            if n >= 2 && n <= 6 {
                self.event(
                    EventKind::Convergence,
                    Some(d.node),
                    format!("{} became {} {name}: the {} lineage to take that form independently", d.name, article(&name), ordinal(n)),
                );
            } else if n == 1 {
                self.event(EventKind::Convergence, Some(d.node), format!("{} took a new body plan: the {name}", d.name));
            }
        }
    }

    /// Close relatives that share a region share transferable innovations.
    fn transfer(&mut self, p: &EvolutionParams, dt: f64) {
        let count = self.lineages.len();
        for li in 0..count {
            let Some(r) = self.random_occupied(li, p.occupancy) else { continue };
            let others: Vec<usize> =
                (0..count).filter(|&j| j != li && self.lineages[j].pop[r] as f64 > p.occupancy).collect();
            if others.is_empty() {
                continue;
            }
            let lj = others[self.rng.below(others.len())];
            let (a, b) = (&self.lineages[li], &self.lineages[lj]);
            let novel = b.innov & !a.innov;
            let a_innov = a.innov;
            if novel == 0 {
                continue;
            }
            let split = self.time_myr - self.divergence(a.node, b.node);
            let complex = if (self.table().hooks(a.innov) | self.table().hooks(b.innov)) & Effect::Complex.bit() != 0 {
                p.complex_transfer
            } else {
                1.0
            };
            let rate = p.transfer_per_myr * complex * (-split / p.transfer_distance_myr.max(1e-6)).exp_d();
            for k in 0..self.table().len() {
                let spec = self.spec(k);
                if novel & bit(k) == 0 || !spec.transferable || !crate::traits::ready(a_innov, spec.requires, &self.needs()[k]) {
                    continue;
                }
                let transfer_pigment = spec.transfer_pigment;
                if self.rng.f64() < 1.0 - (-rate * dt).exp_d() {
                    let a = &mut self.lineages[li];
                    a.innov |= bit(k);
                    match transfer_pigment {
                        Some(x) if x < 0.0 => a.pigment = a.pigment.min(x),
                        Some(x) => a.pigment = a.pigment.max(x),
                        None => {}
                    }
                }
            }
        }
    }

    /// Time two tree nodes last shared a lineage, Myr.
    pub fn divergence(&self, a: u32, b: u32) -> f64 {
        // Ancestors of a with the time each branch left its parent.
        let mut path_a: Vec<(u32, f64)> = Vec::new();
        let mut x = a;
        let mut leave = f64::INFINITY;
        while x != ROOT {
            path_a.push((x, leave));
            leave = self.tree[x as usize].born_myr;
            x = self.tree[x as usize].parent;
        }
        let mut x = b;
        let mut leave_b = f64::INFINITY;
        while x != ROOT {
            if let Some(&(_, leave_a)) = path_a.iter().find(|(n, _)| *n == x) {
                // Before both branches left, they were the same lineage.
                return leave_a.min(leave_b).min(self.time_myr);
            }
            leave_b = self.tree[x as usize].born_myr;
            x = self.tree[x as usize].parent;
        }
        0.0 // separate origins
    }

    /// Allopatric speciation: a range broken into separate pieces becomes
    /// separate lineages.
    fn split_ranges(&mut self, p: &EvolutionParams, t_max: f64) {
        let n = self.mesh.len();
        let count = self.lineages.len();
        let mut comp = vec![u32::MAX; n];
        for li in 0..count {
            if self.lineages.len() >= p.max_lineages as usize {
                return;
            }
            comp.iter_mut().for_each(|c| *c = u32::MAX);
            let mut pieces: Vec<(f64, Vec<usize>)> = Vec::new();
            let l = &self.lineages[li];
            for start in 0..n {
                if comp[start] != u32::MAX || (l.pop[start] as f64) <= p.occupancy {
                    continue;
                }
                let id = pieces.len() as u32;
                let mut stack = vec![start];
                comp[start] = id;
                let mut cells = Vec::new();
                let mut mass = 0.0;
                while let Some(r) = stack.pop() {
                    cells.push(r);
                    mass += l.pop[r] as f64 * self.area[r];
                    for &j in self.mesh.neighbors(r) {
                        let j = j as usize;
                        if comp[j] == u32::MAX && l.pop[j] as f64 > p.occupancy {
                            comp[j] = id;
                            stack.push(j);
                        }
                    }
                }
                pieces.push((mass, cells));
            }
            if pieces.len() < 2 {
                continue;
            }
            let total: f64 = pieces.iter().map(|x| x.0).sum();
            pieces.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (mass, cells) in pieces.into_iter().skip(1) {
                if mass < p.split_min_share * total || self.lineages.len() >= p.max_lineages as usize {
                    continue;
                }
                let mut d = self.daughter(p, li, cells[0], 1.0, t_max);
                // `daughter` already moved cells[0]; take the rest of the piece.
                for &r in &cells {
                    d.pop[r] += self.lineages[li].pop[r];
                    self.lineages[li].pop[r] = 0.0;
                }
                // Isolated populations drift from where they are, not toward it.
                d.t_opt = (self.lineages[li].t_opt + p.mutation_temp_k * 0.5 * gaussian(&mut self.rng))
                    .clamp(p.t_min_c, t_max.max(p.t_min_c));
                self.lineages.push(d);
            }
        }
    }

    /// Background (peripatric) speciation, faster during radiations.
    fn bud(&mut self, p: &EvolutionParams, dt: f64, t_max: f64) {
        let count = self.lineages.len();
        for li in 0..count {
            let room = 1.0 - self.lineages.len() as f64 / p.max_lineages.max(1) as f64;
            if room <= 0.0 {
                return;
            }
            let l = &self.lineages[li];
            // Big bodies breed slowly (generation time grows about as
            // mass^¼), so they split into new species more slowly too.
            let generations = 10f64.powf_d(-p.size_speciation_exponent * l.size.max(0.0));
            let speciation = self.fold(p, l).speciation;
            let rate = p.speciation_per_myr * speciation * (1.0 + p.radiation_boost * l.radiation) * room * generations;
            if self.rng.f64() >= 1.0 - (-rate * dt).exp_d() {
                continue;
            }
            let Some(r) = self.random_occupied(li, p.occupancy) else { continue };
            let d = self.daughter(p, li, r, 0.5, t_max);
            self.lineages.push(d);
        }
    }

    fn adapt(&mut self, p: &EvolutionParams, dt: f64, t_max: f64, stats: &[Pressures]) {
        let f = 1.0 - (-p.adaptation_per_myr * dt).exp_d();
        let decay = (-dt / p.radiation_decay_myr.max(1e-6)).exp_d();
        let t_hi = t_max.max(p.t_min_c);
        for (l, s) in self.lineages.iter_mut().zip(stats) {
            if s.w > 0.0 {
                l.t_opt = (l.t_opt + (s.temp - l.t_opt) * f).clamp(p.t_min_c, t_hi);
            }
            l.radiation *= decay;
        }
    }

    fn extinguish(&mut self, p: &EvolutionParams) {
        let before = self.lineages.len();
        let now = self.time_myr;
        let dominant = self.lineages.iter().max_by(|a, b| a.biomass.total_cmp(&b.biomass)).map(|l| self.view_of(l));
        let mut lost = Vec::new();
        self.lineages.retain(|l| {
            let alive = l.biomass >= p.extinction_biomass && l.pop.iter().any(|&x| x as f64 > p.occupancy);
            if !alive {
                lost.push(l.node);
            }
            alive
        });
        for node in lost {
            self.tree[node as usize].died_myr = Some(now);
        }
        let died = before - self.lineages.len();
        let mass = before >= 20 && died as f64 > 0.25 * before as f64;
        let gone = before > 0 && self.lineages.is_empty();
        if mass || gone {
            let era = self.close_era(dominant.as_ref());
            if mass {
                self.recovery_target = Some(before);
                let text = format!("mass extinction ends the {era}: {died} of {before} lineages lost");
                self.event(EventKind::MassExtinction, None, text);
            }
            if gone {
                self.recovery_target = None;
                self.event(EventKind::MassExtinction, None, format!("life is extinct; the {era} is over"));
            }
        }
    }

    /// Life's footprint on the physics, per region and globally.
    fn feedbacks(&mut self, p: &EvolutionParams) {
        let n = self.mesh.len();
        let (mut cover, mut rock, mut burrow, mut albedo) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
        let (mut wood, mut decomposers) = (vec![0.0; n], vec![0.0; n]);
        let mut t = LifeTotals::default();
        let total_area = 4.0 * std::f64::consts::PI;
        for l in &self.lineages {
            let f = self.fold(p, l);
            let has = |e: Effect| f.has(e);
            let photo = l.energy == Energy::Photo;
            let land = l.habitat == Habitat::Land;
            for r in 0..n {
                let x = l.pop[r] as f64;
                if x <= 0.0 {
                    continue;
                }
                let a = self.area[r] / total_area;
                t.biomass += x * a;
                if land {
                    t.land_biomass += x * a;
                    if photo {
                        cover[r] += x * if has(Effect::Rooted) { 1.0 } else { p.mat_yield };
                    }
                    if has(Effect::RockMining) {
                        rock[r] += x;
                    }
                    if photo && has(Effect::Canopy) {
                        wood[r] += x;
                    }
                    if has(Effect::WoodEating) {
                        decomposers[r] += x;
                    }
                    if has(Effect::NicheConstruction) {
                        t.tool_users += x * a;
                    }
                }
                if photo {
                    albedo[r] += x * l.pigment;
                    if has(Effect::Oxygenic) {
                        t.oxygenic += x * a;
                    }
                }
                if has(Effect::AnoxicEnergy) {
                    t.methanogens += x * a;
                }
                if !land && has(Effect::Armor) {
                    t.shells += x * a;
                }
                if has(Effect::Burrowing) {
                    burrow[r] += x;
                }
                // Channel footprints, beside the hooks' own.
                if f.weathering != 0.0 && land {
                    rock[r] += x * f.weathering;
                }
                if f.bioturbation != 0.0 {
                    burrow[r] += x * f.bioturbation;
                }
                if f.carbonate != 0.0 && !land {
                    t.shells += x * a * f.carbonate;
                }
                if f.cover != 0.0 && land {
                    cover[r] += x * f.cover;
                }
                if f.albedo != 0.0 {
                    albedo[r] += x * f.albedo;
                }
                if f.methane != 0.0 {
                    t.methanogens += x * a * f.methane;
                }
            }
        }
        for r in 0..n {
            let land = self.env[r].land.max(0.05);
            cover[r] = 1.0 - (-p.cover_per_density * cover[r].max(0.0) / land).exp_d();
            rock[r] = 1.0 - (-2.0 * rock[r].max(0.0) / land).exp_d();
            burrow[r] = 1.0 - (-2.0 * burrow[r].max(0.0)).exp_d();
            albedo[r] = (p.pigment_albedo * albedo[r]).clamp(-0.2, 0.2);
        }
        // Wood nobody can digest is buried: coal.
        let mut undecayed = vec![0.0; n];
        for r in 0..n {
            if wood[r] > 0.0 {
                let left = (-p.decay_strength * decomposers[r] / wood[r].max(1e-9)).exp_d();
                undecayed[r] = left;
                let a = self.area[r] / total_area;
                t.wood += wood[r] * a;
                t.coal += wood[r] * left * a;
            }
        }
        self.wood = wood;
        self.undecayed = undecayed;
        t.alive = self.lineages.len();
        t.discovered = self.discovered.count_ones();
        t.shells = t.shells.max(0.0);
        t.methanogens = t.methanogens.max(0.0);
        self.cover = cover;
        self.rock = rock;
        self.burrow = burrow;
        self.albedo = albedo;
        self.totals = t;
    }

    /// How readily region `r` burns given fuel, 0–1: enough oxygen to
    /// catch (more in oxygen-rich air), a dry season, warmth, and no ice.
    fn flammability(&self, p: &EvolutionParams, r: usize, o2: f64) -> f64 {
        use crate::noise::smoothstep;
        // Fires catch above the ignition level and burn more readily in
        // oxygen-rich air, up to twice as often.
        let catch = smoothstep(p.fire_ignite_o2_bar, p.fire_ignite_o2_bar + 0.06, o2);
        let rich = 1.0 + ((o2 - 0.21).max(0.0) / p.fire_scale_bar.max(1e-9)).min(1.0);
        let e = &self.env[r];
        let wet = e.precip_m_yr / p.fire_wet_m_yr.max(1e-9);
        let dry = 1.0 / (1.0 + wet * wet);
        let warm = smoothstep(-5.0, 15.0, e.temp_c);
        (catch * rich * dry * warm * (1.0 - e.ice)).clamp(0.0, 1.0)
    }

    /// Wildfire activity per region, 0–1, and its land-area mean in
    /// `totals.fire`: fuel (land plant cover) times flammability, plus any
    /// fire the player set, which dies down over `dt_myr`. It is a picture
    /// of the land, not yet a force on it: the oxygen ceiling on land
    /// producers (`fire_o2_bar`) is still the only standing fire feedback.
    fn fires(&mut self, p: &EvolutionParams, o2: f64, dt_myr: f64) {
        let fade = (-dt_myr / IGNITED_MYR).exp_d();
        // Fire-makers' density per region (of the land's area).
        let n = self.mesh.len();
        let mut makers = vec![0.0; n];
        for l in &self.lineages {
            if self.table().hooks(l.innov) & Effect::FireMaking.bit() != 0 {
                for (r, &x) in l.pop.iter().enumerate() {
                    makers[r] += x as f64;
                }
            }
        }
        let (mut burning, mut land) = (0.0, 0.0);
        for r in 0..n {
            self.ignited[r] *= fade;
            let flam = self.flammability(p, r, o2);
            // Fire-makers set fires where there is fuel to carry them.
            let kept = p.fire_use_burn * makers[r] / self.env[r].land.max(0.05) * flam * self.cover[r].max(0.1);
            let f = (self.cover[r] * flam + self.ignited[r] + kept).clamp(0.0, 1.0);
            self.fire[r] = f;
            let a = self.area[r] * self.env[r].land;
            burning += f * a;
            land += a;
        }
        self.totals.fire = if land > 0.0 { burning / land } else { 0.0 };
    }

    /// The player sets land within `radius` (radians) of `center` alight.
    /// Plants burn by how readily the place burns (none in air too thin
    /// for fire, little in wet forest), animals on land lose a third as
    /// much, and the fire glows for a while after. Returns the biomass
    /// lost.
    pub fn ignite(&mut self, p: &EvolutionParams, center: V3, radius: f64, o2: f64) -> f64 {
        let regions = self.regions_near(center, radius);
        let flame: Vec<(usize, f64)> = regions.iter().map(|&(r, w)| (r, w * self.flammability(p, r, o2))).collect();
        let before = self.totals_biomass();
        for li in 0..self.lineages.len() {
            let l = &self.lineages[li];
            if l.habitat != Habitat::Land {
                continue;
            }
            let share = if l.energy == Energy::Photo { 0.9 } else { 0.3 };
            let mut touched = false;
            for &(r, f) in &flame {
                let pop = &mut self.lineages[li].pop[r];
                if *pop > 0.0 && f > 0.0 {
                    *pop *= (1.0 - share * f).clamp(0.0, 1.0) as f32;
                    touched = true;
                }
            }
            if touched {
                self.recount(li);
            }
        }
        for &(r, f) in &flame {
            if self.env[r].land > 0.0 {
                self.ignited[r] = self.ignited[r].max(f);
                self.fire[r] = self.fire[r].max(f);
            }
        }
        before - self.totals_biomass()
    }

    fn event(&mut self, kind: EventKind, node: Option<u32>, text: String) {
        self.events.push(Event { time_myr: self.time_myr, kind, node, text });
    }

    /// The tree of life as rows, top to bottom: every lineage alive now and
    /// its ancestors, plus the longest-lived extinct side branches, up to
    /// `max_rows`. Each subtree is contiguous, children ordered by birth.
    pub fn tree_rows(&self, max_rows: usize) -> Vec<TreeRow> {
        let n = self.tree.len();
        let mut keep = vec![false; n];
        let mut alive = vec![None; n];
        for l in &self.lineages {
            alive[l.node as usize] = Some(l.biomass);
            let mut x = l.node;
            while x != ROOT && !keep[x as usize] {
                keep[x as usize] = true;
                x = self.tree[x as usize].parent;
            }
        }
        let mut shown = keep.iter().filter(|&&k| k).count();
        // Extinct side branches off the kept tree, longest-lived first.
        let mut side: Vec<(f64, usize)> = (0..n)
            .filter(|&i| !keep[i])
            .filter(|&i| {
                let p = self.tree[i].parent;
                p == ROOT || keep[p as usize]
            })
            .map(|i| {
                let t = &self.tree[i];
                (t.died_myr.unwrap_or(self.time_myr) - t.born_myr, i)
            })
            .collect();
        side.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, i) in side {
            if shown >= max_rows {
                break;
            }
            keep[i] = true;
            shown += 1;
        }
        let mut children: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut roots = Vec::new();
        for i in 0..n {
            if !keep[i] {
                continue;
            }
            match self.tree[i].parent {
                ROOT => roots.push(i as u32),
                p if keep[p as usize] => children[p as usize].push(i as u32),
                _ => roots.push(i as u32),
            }
        }
        let by_birth = |a: &u32, b: &u32| self.tree[*a as usize].born_myr.total_cmp(&self.tree[*b as usize].born_myr);
        roots.sort_by(by_birth);
        for c in &mut children {
            c.sort_by(by_birth);
        }
        let mut rows = Vec::with_capacity(shown);
        // Depth-first, iteratively: (node, parent row).
        let mut stack: Vec<(u32, Option<usize>)> = roots.iter().rev().map(|&r| (r, None)).collect();
        while let Some((x, parent_row)) = stack.pop() {
            let t = &self.tree[x as usize];
            let row = rows.len();
            rows.push(TreeRow { node: x, parent_row, born_myr: t.born_myr, died_myr: t.died_myr, biomass: alive[x as usize] });
            for &c in children[x as usize].iter().rev() {
                stack.push((c, Some(row)));
            }
        }
        rows.truncate(max_rows.max(1));
        rows
    }

    /// The lineage with the most biomass in each region, if any.
    pub fn dominant(&self) -> Vec<Option<usize>> {
        (0..self.mesh.len())
            .map(|r| {
                let mut best: Option<(usize, f32)> = None;
                for (li, l) in self.lineages.iter().enumerate() {
                    if l.pop[r] > 0.0 && best.is_none_or(|b| l.pop[r] > b.1) {
                        best = Some((li, l.pop[r]));
                    }
                }
                best.map(|b| b.0)
            })
            .collect()
    }

    // ------------------------------------------------ the player's hand

    /// Regions whose centres lie within `radius` (radians) of `center`, with
    /// weights from 1 at the centre to 0 at the edge. Always includes the
    /// nearest region, so a brush smaller than a region still does
    /// something.
    fn regions_near(&self, center: V3, radius: f64) -> Vec<(usize, f64)> {
        let nearest = self.region_of(center);
        let cos_r = radius.min(std::f64::consts::PI).cos_d();
        let mut out: Vec<(usize, f64)> = (0..self.mesh.len())
            .filter_map(|r| {
                let c = dot(self.mesh.pos[r], center);
                (c > cos_r).then(|| {
                    let x = c.clamp(-1.0, 1.0).acos_d() / radius.max(1e-9);
                    (r, 0.5 * (1.0 + (std::f64::consts::PI * x).cos_d()))
                })
            })
            .collect();
        if !out.iter().any(|&(r, _)| r == nearest) {
            out.push((nearest, 1.0));
        }
        out
    }

    fn recount(&mut self, li: usize) {
        let l = &mut self.lineages[li];
        l.biomass = l.pop.iter().zip(&self.area).map(|(&x, &a)| x as f64 * a).sum::<f64>() / (4.0 * std::f64::consts::PI);
    }

    /// Thin out all life around `center` (radius in radians): each region
    /// loses up to `fraction` of every population, tapering to the brush
    /// edge. Returns the biomass removed (fraction of the planet at unit
    /// density). Lineages left too sparse go extinct on the next step.
    pub fn cull(&mut self, center: V3, radius: f64, fraction: f64) -> f64 {
        let regions = self.regions_near(center, radius);
        let before = self.totals_biomass();
        for li in 0..self.lineages.len() {
            let mut touched = false;
            for &(r, w) in &regions {
                let pop = &mut self.lineages[li].pop[r];
                if *pop > 0.0 {
                    *pop *= (1.0 - fraction * w).clamp(0.0, 1.0) as f32;
                    touched = true;
                }
            }
            if touched {
                self.recount(li);
            }
        }
        before - self.totals_biomass()
    }

    fn totals_biomass(&self) -> f64 {
        self.lineages.iter().map(|l| l.biomass).sum()
    }

    /// An impact's toll on life, at once (the years of fire, darkness and
    /// cold that follow are far shorter than a step). Near the strike,
    /// `p.local_kill` of everything out to `local_radius` (radians),
    /// tapering; everywhere, `p.global_kill` of exposed life by impactor
    /// size, spared in part for vent chemotrophs and single-celled life.
    /// Returns the share of biomass lost (logged as an event from 10 %).
    /// Lineages left too sparse die out on the next step, and a large
    /// enough loss is a mass extinction there, as with any other cause.
    pub fn impact(&mut self, center: V3, diameter_km: f64, comet: bool, local_radius: f64, p: &crate::impacts::ImpactParams) -> f64 {
        let (local_kill, global_kill) = (p.local_kill, p.global_kill(diameter_km));
        let before = self.totals_biomass();
        if before <= 0.0 {
            return 0.0;
        }
        let near = self.regions_near(center, local_radius);
        let mut local = vec![0.0f64; self.mesh.len()];
        for &(r, w) in &near {
            local[r] = local_kill * w;
        }
        for li in 0..self.lineages.len() {
            let l = &self.lineages[li];
            let spared = if l.energy == Energy::Chemo {
                p.vent_survival
            } else if !l.has(MULTICELLULAR) {
                p.microbe_survival
            } else if l.has(BURROWING) || l.has(SPORES) {
                // Underground, or waiting it out as spores and seeds.
                p.microbe_survival
            } else {
                // Small bodies find refuges and need little food: from none
                // at 1 kg to microbes' odds at the smallest many-celled size.
                p.microbe_survival * (l.size / MULTICELL_MIN_LOG_KG).clamp(0.0, 1.0)
            };
            // Big bodies starve first when the light goes (bigger than 1 kg:
            // the survival odds shrink by `impact_size_exponent` per order).
            let exposure = 1.0 + p.impact_size_exponent * l.size.max(0.0);
            let global = (1.0 - (1.0 - global_kill).powf_d(exposure)) * (1.0 - spared.clamp(0.0, 1.0));
            let l = &mut self.lineages[li];
            for (r, pop) in l.pop.iter_mut().enumerate() {
                if *pop > 0.0 {
                    let kill = global.max(local[r]).clamp(0.0, 1.0);
                    *pop *= (1.0 - kill) as f32;
                }
            }
            self.recount(li);
        }
        let lost = 1.0 - self.totals_biomass() / before;
        if lost >= 0.1 {
            let body = if comet { "comet" } else { "asteroid" };
            let text = format!("a {diameter_km:.0} km {body} struck: {:.0} % of all life lost", lost * 100.0);
            self.event(EventKind::Milestone, None, text);
        }
        lost
    }

    /// Short-term impact-winter extinction pulse driven by peak airborne
    /// impact dust (`dust_kg_m2`, kg/m²). Because a dust winter lasts years—
    /// far shorter than a 100 kyr climate step—its bite on life runs here
    /// rather than as a climate swing. Photosynthetic surface producers,
    /// large bodies, and thermal specialists are hit hardest; vent
    /// chemotrophs, burrowers, spore/seed-formers, and thermal generalists
    /// survive best. Returns the share of global biomass lost.
    pub fn impact_winter(&mut self, p: &EvolutionParams, ip: &crate::impacts::ImpactParams, dust_kg_m2: f64) -> f64 {
        let severity = ip.winter_severity(dust_kg_m2);
        let base_kill = (ip.winter_kill * severity).clamp(0.0, 0.999);
        if base_kill <= 1e-6 {
            return 0.0;
        }
        let before = self.totals_biomass();
        if before <= 0.0 {
            return 0.0;
        }
        for li in 0..self.lineages.len() {
            let l = &self.lineages[li];
            let fold = self.fold(p, l);
            let has = |e: Effect| fold.has(e);
            let spared = if l.energy == Energy::Chemo {
                ip.vent_survival
            } else if !l.has(MULTICELLULAR) || has(Effect::Burrowing) || l.has(SPORES) {
                ip.microbe_survival
            } else {
                ip.microbe_survival * (l.size / MULTICELL_MIN_LOG_KG).clamp(0.0, 1.0)
            };
            let photo = if l.energy == Energy::Photo {
                let f = ip.winter_photo_factor.max(0.0);
                if l.has(SPORES) { 1.0 + 0.5 * (f - 1.0) } else { f }
            } else {
                1.0
            };
            let mut eff_tol = l.t_tol * fold.cold_tolerance;
            if has(Effect::ColdTolerance) {
                eff_tol *= p.antifreeze_tolerance;
            }
            if has(Effect::Endothermy) {
                eff_tol *= p.endotherm_tolerance;
            }
            let specialist = (p.reference_tolerance_k / eff_tol.max(1.0)).powf_d(ip.winter_specialist_exponent);
            let size = 1.0 + ip.impact_size_exponent * l.size.max(0.0);
            let exposure = (photo * specialist * size).max(0.0);
            let kill = ((1.0 - (1.0 - base_kill).powf_d(exposure)) * (1.0 - spared.clamp(0.0, 1.0))).clamp(0.0, 1.0);
            let l = &mut self.lineages[li];
            for pop in &mut l.pop {
                if *pop > 0.0 {
                    *pop *= (1.0 - kill) as f32;
                }
            }
            self.recount(li);
        }
        let lost = (1.0 - self.totals_biomass() / before).clamp(0.0, 1.0);
        if lost >= 0.1 {
            let text = format!("impact winter darkened the sky: {:.0} % of life lost", lost * 100.0);
            self.event(EventKind::Milestone, None, text);
        }
        lost
    }

    /// The lineage most abundant at `center`: its tree node (stable while it
    /// lives) and name.
    pub fn lineage_at(&self, center: V3) -> Option<(u32, String)> {
        let r = self.region_of(center);
        self.lineages
            .iter()
            .filter(|l| l.pop[r] > 0.0)
            .max_by(|a, b| a.pop[r].total_cmp(&b.pop[r]))
            .map(|l| (l.node, l.name.clone()))
    }

    /// Plant the lineage at tree node `node` around `center` (radius in
    /// radians) at up to `density`, as if carried there. Whether it takes
    /// is up to the place: the next steps grow or starve it like any
    /// population. Returns its name, or None if it has died out.
    pub fn plant(&mut self, node: u32, center: V3, radius: f64, density: f32) -> Option<String> {
        let li = self.lineages.iter().position(|l| l.node == node)?;
        for (r, w) in self.regions_near(center, radius) {
            let pop = &mut self.lineages[li].pop[r];
            *pop = pop.max(density * w as f32);
        }
        self.recount(li);
        let name = self.lineages[li].name.clone();
        let text = format!("{name} carried to new ground");
        self.events.push(Event { time_myr: self.time_myr, kind: EventKind::Milestone, node: Some(node), text });
        Some(name)
    }

    /// Total density per region.
    pub fn density(&self) -> Vec<f64> {
        let mut d = vec![0.0; self.mesh.len()];
        for l in &self.lineages {
            for (x, &y) in d.iter_mut().zip(&l.pop) {
                *x += y as f64;
            }
        }
        d
    }
}

/// Carrying capacity of lineage `l` in a region with producer and consumer
/// densities `prod`, `het` (by habitat).
#[allow(clippy::too_many_arguments)]
/// Per-region state besides `RegionEnv` that capacity reads: wood
/// density, its undecayed share, and wildfire activity.
#[derive(Clone, Copy, Default)]
struct Local {
    wood: f64,
    undecayed: f64,
    fire: f64,
}

/// A pressure signal's value in one region, for capacity channels that
/// scale with it. The formulas are the ones `ecology` samples.
#[allow(clippy::too_many_arguments)]
fn regional_signal(x: Signal, p: &EvolutionParams, l: &Lineage, e: &RegionEnv, o2_ratio: f64, prod: [f64; 2], het: [f64; 2], local: Local) -> f64 {
    let h = l.habitat as usize;
    let t = e.temp_for(l.habitat, p);
    match x {
        Signal::Cold => ((5.0 - t) / 15.0).max(0.0),
        Signal::Heat => ((t - 28.0) / 10.0).max(0.0),
        Signal::Arid => (-e.precip_m_yr / p.land_water_m_yr.max(1e-6)).exp_d(),
        Signal::Infertile => 1.0 - if l.habitat == Habitat::Land { e.soil_fertility } else { e.sea_fertility },
        Signal::Coast => (2.0 * e.land.min(1.0 - e.land)).clamp(0.0, 1.0),
        Signal::Ice => e.ice,
        Signal::Predation => {
            if prod[h] + het[h] > 0.0 {
                het[h] / (prod[h] + het[h])
            } else {
                0.0
            }
        }
        Signal::Wood => local.undecayed,
        Signal::Fire => local.fire,
        Signal::Oxygen => o2_ratio,
        Signal::Anoxia => 1.0 - o2_ratio,
        Signal::Dark => 1.0 - e.light,
        Signal::Vent => e.vent,
        Signal::Crowd | Signal::Dominance => 0.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn capacity(p: &EvolutionParams, l: &Lineage, f: &Fold, e: &RegionEnv, o2: f64, t_max: f64, prod: [f64; 2], het: [f64; 2], local: Local) -> f64 {
    let h = l.habitat as usize;
    let wood = local.wood;
    let has = |e: Effect| f.has(e);
    let room = match l.habitat {
        Habitat::Sea => 1.0 - e.land,
        Habitat::Land => e.land,
    };
    if room <= 1e-6 {
        return 0.0;
    }
    // No liquid water, no life.
    let temp = e.temp_for(l.habitat, p);
    if temp < p.t_min_c || temp > t_max {
        return 0.0;
    }
    let water = match l.habitat {
        Habitat::Sea => 1.0,
        Habitat::Land => 1.0 - (-e.precip_m_yr / (p.land_water_m_yr * l.water_need).max(1e-6)).exp_d(),
    };
    let fert = match l.habitat {
        Habitat::Sea => e.sea_fertility,
        Habitat::Land => e.soil_fertility,
    };
    let o2_ratio = (o2 / 0.21).min(1.0);
    let anoxia = 1.0 - o2_ratio;
    let resource = match l.energy {
        Energy::Chemo => {
            let vent = if l.habitat == Habitat::Sea { p.vent_energy * e.vent } else { 0.0 };
            let methane = if has(Effect::AnoxicEnergy) { p.methanogen_energy * anoxia } else { 0.0 };
            vent + p.rock_energy * (p.rock_floor + fert) + methane
        }
        Energy::Photo => {
            let ice = if has(Effect::IceAlgae) { p.dark_ice_shading } else { p.ice_shading };
            let mut y = e.light * (p.photo_floor + fert) * water * (1.0 - ice * e.ice);
            if has(Effect::Oxygenic) {
                // Oxygen competes with CO2 at the carbon-fixing enzyme.
                y *= p.oxygenic_gain / (1.0 + f.photorespiration * o2 / p.photorespiration_bar.max(1e-9));
            }
            if l.habitat == Habitat::Land {
                y *= (-f.fire_loss * (o2 - p.fire_o2_bar).max(0.0) / p.fire_scale_bar.max(1e-9)).exp_d();
            }
            if l.habitat == Habitat::Land && !has(Effect::Rooted) {
                y *= p.mat_yield;
            }
            if l.habitat == Habitat::Land && has(Effect::Canopy) {
                y *= p.lignin_gain;
            }
            y
        }
        Energy::Hetero => {
            let breath = if has(Effect::Respiration) { 1.0 + p.respiration_gain * o2_ratio } else { 1.0 };
            let soil = if has(Effect::Burrowing) { p.burrow_food } else { 1.0 };
            // Decomposers that can break down lignin also eat wood.
            let rot = if l.habitat == Habitat::Land && has(Effect::WoodEating) { p.wood_food * wood } else { 0.0 };
            let sight = if has(Effect::Vision) { p.vision_hunt } else { 1.0 };
            p.trophic_efficiency * (prod[h] + rot) * breath * soil * sight * f.hunting
        }
    };
    let rock = if has(Effect::RockMining) { 1.0 + p.rock_mining * (1.0 - fert) } else { 1.0 };
    // Thermal fit; antifreeze widens the cold side.
    let dt = temp - l.t_opt;
    let mut tol = if dt < 0.0 && has(Effect::ColdTolerance) { l.t_tol * p.antifreeze_tolerance } else { l.t_tol };
    // Warm blood: the body holds its own temperature, on both sides.
    if has(Effect::Endothermy) {
        tol *= p.endotherm_tolerance;
    }
    // Channels widen one side of the niche.
    tol *= if dt < 0.0 { f.cold_tolerance } else { f.heat_tolerance };
    let thermal = (-0.5 * (dt / tol).powi(2)).exp_d()
        * (p.reference_tolerance_k / l.t_tol.max(1e-6)).powf_d(p.generalist_cost).min(1.5);
    let poison = if has(Effect::Respiration) { 1.0 } else { 1.0 / (1.0 + o2 / p.o2_poison_bar.max(1e-9)) };
    let complex = if has(Effect::Complex) { p.complex_gain * (o2 / p.complex_o2_bar.max(1e-9)).min(1.0) } else { 1.0 };
    let eaten = if l.energy != Energy::Hetero && prod[h] + het[h] > 0.0 {
        let mut defense = if has(Effect::Armor) { p.shell_defense } else { 1.0 };
        if has(Effect::Vision) {
            defense *= p.vision_defense;
        }
        1.0 - p.predation * defense * f.predation * het[h] / (prod[h] + het[h])
    } else {
        1.0
    };
    let upkeep = f.upkeep;
    let form = if l.converged.is_some() { 1.0 + p.attractor_bonus } else { 1.0 };
    let tools = if has(Effect::NicheConstruction) { p.tool_gain } else { 1.0 };
    let social = if has(Effect::Cooperation) { p.social_gain } else { 1.0 };
    // Many-celled bodies bigger than the air can feed with oxygen struggle:
    // each order of magnitude past the cap costs a factor e. (Single cells
    // don't depend on oxygen reaching tissues.)
    let oversize = if l.has(MULTICELLULAR) {
        let size_cap = p.size_cap_log_kg + p.size_o2_slope * (o2 / 0.21).max(1e-6).log10_d() + f.size_cap;
        (-(l.size - size_cap).max(0.0)).exp_d()
    } else {
        1.0
    };
    let culture = if has(Effect::Culture) { p.culture_gain } else { 1.0 };
    let hearth = if has(Effect::FireMaking) { p.fire_use_gain } else { 1.0 };
    let base = tools * social * culture * hearth * oversize * resource * rock * thermal * poison * complex * eaten * upkeep * form * room;
    // Channel capacity: a constant factor, and terms that scale with where
    // it lives (nitrogen fixers gain most on poor ground).
    let mut chan = f.capacity;
    for &(x, k) in &f.cap {
        chan *= 1.0 + k * regional_signal(x, p, l, e, o2_ratio, prod, het, local);
    }
    (base * chan).max(0.0)
}

/// Niche overlap: thermal niches compared as Gaussians.
fn overlap(a: &Lineage, b: &Lineage) -> f64 {
    let d = a.t_opt - b.t_opt;
    let s2 = a.t_tol * a.t_tol + b.t_tol * b.t_tol;
    let water = (a.water_need.ln_d() - b.water_need.ln_d()).abs();
    (-d * d / (2.0 * s2.max(1e-9))).exp_d() * (-0.5 * water).exp_d()
}

/// Per-region sample for a lineage's pressure statistics.
#[derive(Clone, Copy, Default)]
struct Sample {
    w: f64,
    wood: f64,
    fire: f64,
    temp: f64,
    crowd: f64,
    cold: f64,
    heat: f64,
    arid: f64,
    infertile: f64,
    coast: f64,
    ice: f64,
    predation: f64,
    dark: f64,
    vent: f64,
    dominance: f64,
}

/// Biomass-weighted pressures across a lineage's range.
#[derive(Clone, Copy, Default)]
struct Pressures {
    w: f64,
    wood: f64,
    fire: f64,
    temp: f64,
    crowd: f64,
    cold: f64,
    heat: f64,
    arid: f64,
    infertile: f64,
    coast: f64,
    ice: f64,
    predation: f64,
    dark: f64,
    vent: f64,
    dominance: f64,
}

impl Pressures {
    fn add(&mut self, s: &Sample) {
        let w = s.w;
        self.w += w;
        self.wood += w * s.wood;
        self.fire += w * s.fire;
        self.temp += w * s.temp;
        self.crowd += w * s.crowd;
        self.cold += w * s.cold;
        self.heat += w * s.heat;
        self.arid += w * s.arid;
        self.infertile += w * s.infertile;
        self.coast += w * s.coast;
        self.ice += w * s.ice;
        self.predation += w * s.predation;
        self.dark += w * s.dark;
        self.vent += w * s.vent;
        self.dominance += w * s.dominance;
    }

    fn finish(&mut self) {
        if self.w <= 0.0 {
            return;
        }
        let w = self.w;
        for x in [
            &mut self.temp,
            &mut self.wood,
            &mut self.fire,
            &mut self.crowd,
            &mut self.cold,
            &mut self.heat,
            &mut self.arid,
            &mut self.infertile,
            &mut self.coast,
            &mut self.ice,
            &mut self.predation,
            &mut self.dark,
            &mut self.vent,
            &mut self.dominance,
        ] {
            *x /= w;
        }
    }
}

/// How strongly a lineage is pushed toward an innovation (0 if it can't
/// evolve it): `times × (bias + Σ weight·signal) × scale`, evaluated in
/// that order.
fn pressure_on(pr: &Pressure, l: &Lineage, s: &Pressures, o2: f64, o2_ratio: f64, p: &EvolutionParams) -> f64 {
    let g = &pr.gate;
    let open = g.habitat.is_none_or(|h| l.habitat == h)
        && g.energy.is_none_or(|e| l.energy == e)
        && g.not_energy.is_none_or(|e| l.energy != e)
        && l.innov & g.has == g.has
        && l.innov & g.lacks == 0
        && (!g.complex_o2 || o2 > p.complex_o2_bar);
    if !open {
        return 0.0;
    }
    let signal = |x: Signal| match x {
        Signal::Crowd => s.crowd,
        Signal::Cold => s.cold,
        Signal::Heat => s.heat,
        Signal::Arid => s.arid,
        Signal::Infertile => s.infertile,
        Signal::Coast => s.coast,
        Signal::Ice => s.ice,
        Signal::Predation => s.predation,
        Signal::Wood => s.wood,
        Signal::Fire => s.fire,
        Signal::Oxygen => o2_ratio,
        Signal::Anoxia => 1.0 - o2_ratio,
        Signal::Dark => s.dark,
        Signal::Vent => s.vent,
        Signal::Dominance => s.dominance,
    };
    let mut inner = pr.bias;
    for &(x, w) in &pr.terms {
        inner += w * signal(x);
    }
    let times = pr.times.map_or(1.0, signal);
    times * inner * pr.scale
}

fn gaussian(rng: &mut Rng) -> f64 {
    let u = rng.f64().max(1e-12);
    let v = rng.f64();
    (-2.0 * u.ln_d()).sqrt() * (2.0 * std::f64::consts::PI * v).cos_d()
}

fn shuffle<T>(v: &mut [T], rng: &mut Rng) {
    for i in (1..v.len()).rev() {
        let j = rng.below(i + 1);
        v.swap(i, j);
    }
}

fn ordinal(n: u32) -> String {
    let suffix = match (n % 10, n % 100) {
        (1, 11) | (2, 12) | (3, 13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world_like(level: u32) -> (Mesh, Evolution) {
        let fine = Mesh::icosphere(level);
        let evo = Evolution::new(&fine, &EvolutionParams::default(), 7);
        (fine, evo)
    }

    /// Capacity with the shipped table and no wood or fire, at high enough
    /// pressure that `p.t_max_c` is the binding ceiling.
    fn cap(p: &EvolutionParams, l: &Lineage, e: &RegionEnv, o2: f64, prod: [f64; 2], het: [f64; 2], wood: f64) -> f64 {
        let f = crate::traits::base().fold(l.innov, l.habitat, l.energy, &p.trait_upkeep);
        capacity(p, l, &f, e, o2, p.t_max_c, prod, het, Local { wood, ..Local::default() })
    }

    fn lineage(evo: &mut Evolution, habitat: Habitat, energy: Energy, innov: Mask) -> Lineage {
        let node = evo.tree.len() as u32;
        let view = names::View {
            habitat,
            energy,
            innov,
            t_opt: 15.0,
            water_need: 1.0,
            dispersal: 1.0,
            pigment: 0.0,
            form: [0.0; 4],
            size: if innov & bit(MULTICELLULAR) != 0 { -1.0 } else { UNICELL_LOG_KG },
            own_themes: 0,
            key_theme: 0,
        };
        let genus = evo.found_taxa(&EvolutionParams::default(), Rank::Class, None, &view, None);
        evo.tree.push(Node { parent: ROOT, born_myr: 0.0, died_myr: None, name: "Test".into(), genus });
        Lineage {
            node,
            habitat,
            energy,
            innov,
            t_opt: 15.0,
            t_tol: 10.0,
            water_need: 1.0,
            dispersal: 1.0,
            pigment: 0.0,
            form: [0.0; 4],
            converged: None,
            radiation: 0.0,
            pop: vec![0.0; evo.mesh.len()],
            biomass: 0.0,
            size: if innov & bit(MULTICELLULAR) != 0 { -1.0 } else { UNICELL_LOG_KG },
            genus,
            name: "Test".into(),
        }
    }

    /// Daughters stay in the genus while it is young; an old genus spawns a
    /// new genus in the same family; an innovation founds a new order or
    /// family; names carry the founding stem up the ranks.
    #[test]
    fn taxonomy_traces_lineages() {
        let (_, mut evo) = world_like(3);
        let p = EvolutionParams::default();
        let mut l = lineage(&mut evo, Habitat::Sea, Energy::Chemo, 0);
        let r = 5;
        l.pop[r] = 1.0;
        evo.lineages.push(l);
        let g0 = evo.lineages[0].genus;
        let fam0 = evo.taxon_at(g0, Rank::Family);

        let young = evo.daughter(&p, 0, r, 0.5, p.t_max_c);
        assert_eq!(young.genus, g0, "a young genus keeps its daughters");
        assert!(young.name.starts_with(&evo.taxa[g0 as usize].name));

        evo.time_myr = p.genus_span_myr + 1.0;
        let old = evo.daughter(&p, 0, r, 0.5, p.t_max_c);
        assert_ne!(old.genus, g0, "an old genus founds a new one");
        assert_eq!(evo.taxon_at(old.genus, Rank::Family), fam0, "in the same family");

        evo.time_myr = p.family_span_myr + 1.0;
        let older = evo.daughter(&p, 0, r, 0.5, p.t_max_c);
        assert_ne!(evo.taxon_at(older.genus, Rank::Family), fam0, "an old family founds a new one");
        assert_eq!(evo.taxon_at(older.genus, Rank::Order), evo.taxon_at(g0, Rank::Order));

        // Photosynthesis is a major transition: a new order, named from
        // the same stem as its founding genus.
        let before = evo.lineages.len();
        evo.found_with(&p, 0, PHOTOSYNTHESIS, p.t_max_c);
        let d = &evo.lineages[before];
        let order = &evo.taxa[evo.taxon_at(d.genus, Rank::Order) as usize];
        let family = &evo.taxa[evo.taxon_at(d.genus, Rank::Family) as usize];
        let genus = &evo.taxa[d.genus as usize];
        assert_ne!(evo.taxon_at(d.genus, Rank::Order), evo.taxon_at(g0, Rank::Order));
        assert_eq!(order.name[..3], genus.name[..3]);
        assert!(["ales", "ida", "iformes"].iter().any(|e| order.name.ends_with(e)), "{}", order.name);
        assert!(!genus.etymology.is_empty());
        assert!(evo.describe(d).contains(&family.name), "{}", evo.describe(d));
        assert!(evo.reached_at("photosynthesis").is_some_and(|r| r.node == Some(d.node)));
        // The epithet is a Latin adjective agreeing with the genus.
        let epithet = d.name.split_once(' ').unwrap().1;
        if let Some(a) = names::adjective(epithet) {
            assert_eq!(a.form(genus.gender), epithet, "{}", d.name);
        }
    }

    /// A mass extinction closes an era, named after the lineage that
    /// dominated it; diversity regained reaches the recovery milestone.
    #[test]
    fn mass_extinction_closes_an_era() {
        let (_, mut evo) = world_like(3);
        let p = EvolutionParams::default();
        for i in 0..28 {
            let mut l = lineage(&mut evo, Habitat::Sea, Energy::Hetero, bit(MULTICELLULAR) | bit(PREDATION));
            if i < 20 {
                l.pop[i] = 1.0;
                l.biomass = 0.01 + i as f64 * 0.001;
            }
            evo.lineages.push(l);
        }
        evo.time_myr = 50.0;
        evo.extinguish(&p);
        assert_eq!(evo.lineages.len(), 20);
        assert_eq!(evo.eras.len(), 1);
        let era = &evo.eras[0];
        assert_eq!((era.start_myr, era.end_myr), (0.0, 50.0));
        assert!(era.name.ends_with("zoic"), "a predator's era: {}", era.name);
        let last = evo.events.last().unwrap();
        assert!(last.text.contains(&era.name), "{}", last.text);
        // The present era never reuses a closed era's name.
        assert_ne!(evo.current_era().name, era.name);

        evo.check_milestones(0.2, true);
        assert!(evo.reached_at("recovery").is_none());
        for _ in 0..8 {
            let l = evo.lineages[0].clone();
            evo.lineages.push(l);
        }
        evo.check_milestones(0.2, true);
        assert!(evo.reached_at("recovery").is_some());
    }

    /// Fires need fuel and oxygen: none below the ignition level, none
    /// without land plants, and the wildfire milestone once both are there.
    #[test]
    fn wildfires_need_plants_and_oxygen() {
        let (_, mut evo) = world_like(3);
        let p = EvolutionParams::default();
        for e in &mut evo.env {
            (e.land, e.temp_c, e.precip_m_yr, e.ice) = (1.0, 20.0, 0.6, 0.0);
        }
        evo.fires(&p, 0.3, 0.0);
        assert_eq!(evo.totals.fire, 0.0, "no fuel, no fire");
        evo.cover.iter_mut().for_each(|c| *c = 0.8);
        evo.fires(&p, 0.12, 0.0);
        assert_eq!(evo.totals.fire, 0.0, "too little oxygen to burn");
        evo.check_milestones(0.12, true);
        assert!(evo.reached_at("wildfire").is_none());
        evo.fires(&p, 0.21, 0.0);
        let modern = evo.totals.fire;
        assert!(modern > 0.3, "{modern}");
        evo.check_milestones(0.21, true);
        assert!(evo.reached_at("wildfire").is_some());
        // Oxygen-rich air burns more; wet country less.
        evo.fires(&p, 0.30, 0.0);
        assert!(evo.totals.fire > modern);
        evo.env.iter_mut().for_each(|e| e.precip_m_yr = 3.0);
        evo.fires(&p, 0.21, 0.0);
        assert!(evo.totals.fire < 0.3 * modern);
    }

    /// A fire the player sets burns plants where the air allows, not in
    /// thin air, and glows for a while after.
    #[test]
    fn ignite_burns_plants_in_oxygen() {
        let (_, mut evo) = world_like(3);
        let p = EvolutionParams::default();
        for e in &mut evo.env {
            (e.land, e.temp_c, e.precip_m_yr, e.ice) = (1.0, 20.0, 0.6, 0.0);
        }
        let mut plant = lineage(&mut evo, Habitat::Land, Energy::Photo, bit(PHOTOSYNTHESIS));
        plant.pop.iter_mut().for_each(|x| *x = 1.0);
        evo.lineages.push(plant);
        evo.recount(0);
        let r = 5;
        let at = evo.mesh.pos[r];
        assert_eq!(evo.ignite(&p, at, 0.05, 0.10), 0.0, "nothing burns in thin air");
        assert!(evo.ignite(&p, at, 0.05, 0.21) > 0.0);
        assert!(evo.lineages[0].pop[r] < 0.5);
        assert!(evo.ignited[r] > 0.5);
        evo.fires(&p, 0.21, 3.0);
        assert!(evo.ignited[r] < 0.05, "the fire dies down");
    }

    /// Fire-making: only tool users who live with wildfire are pushed to it,
    /// it pays in capacity, and its makers set their land alight.
    #[test]
    fn fire_makers_learn_from_wildfire_and_burn_the_land() {
        let (_, mut evo) = world_like(3);
        let p = EvolutionParams::default();
        for e in &mut evo.env {
            (e.land, e.temp_c, e.precip_m_yr, e.ice) = (1.0, 20.0, 0.6, 0.0);
        }
        evo.cover.iter_mut().for_each(|c| *c = 0.3);
        let hands = bit(MULTICELLULAR) | bit(DESICCATION) | bit(TOOL_USE);
        let mut l = lineage(&mut evo, Habitat::Land, Energy::Hetero, hands);
        let spec = &crate::traits::authored()[FIRE_USE].pressure;
        let calm = Pressures::default();
        let burning = Pressures { fire: 0.5, ..Default::default() };
        assert_eq!(pressure_on(spec, &l, &calm, 0.21, 1.0, &p), 0.0, "no wildfire, nothing to learn from");
        assert!(pressure_on(spec, &l, &burning, 0.21, 1.0, &p) > 0.0);
        // Prerequisites are checked by the caller (`innovate`).
        assert_eq!(crate::traits::authored()[FIRE_USE].requires & bit(TOOL_USE), bit(TOOL_USE), "needs tools");

        let e = evo.env[0];
        let before = cap(&p, &l, &e, 0.21, [1.0, 1.0], [0.0; 2], 0.0);
        l.innov |= bit(FIRE_USE);
        assert!(cap(&p, &l, &e, 0.21, [1.0, 1.0], [0.0; 2], 0.0) > before);

        let r = 4;
        evo.fires(&p, 0.21, 0.0);
        let wild = evo.fire[r];
        l.pop[r] = 0.2;
        evo.lineages.push(l);
        evo.fires(&p, 0.21, 0.0);
        assert!(evo.fire[r] > wild + 0.05, "{wild} → {}", evo.fire[r]);
        evo.fires(&p, 0.10, 0.0);
        assert_eq!(evo.fire[r], 0.0, "not even fire-makers can burn in thin air");
    }

    /// A range cut in two becomes two lineages, each keeping its own half.
    #[test]
    fn split_range_speciates() {
        let (_, mut evo) = world_like(4);
        let p = EvolutionParams { region_level: 3, ..Default::default() };
        let mut l = lineage(&mut evo, Habitat::Sea, Energy::Photo, bit(PHOTOSYNTHESIS));
        // Two patches on opposite sides of the planet.
        let a = evo.region_of([1.0, 0.0, 0.0]);
        let b = evo.region_of([-1.0, 0.0, 0.0]);
        for r in [a, b] {
            l.pop[r] = 0.5;
            for &j in evo.mesh.neighbors(r) {
                l.pop[j as usize] = 0.5;
            }
        }
        evo.lineages.push(l);
        evo.split_ranges(&p, p.t_max_c);
        assert_eq!(evo.lineages.len(), 2);
        let (p0, p1) = (&evo.lineages[0], &evo.lineages[1]);
        assert!((p0.pop[a] > 0.0) != (p1.pop[a] > 0.0), "each patch belongs to one lineage");
        assert_eq!(evo.tree[p1.node as usize].parent, p0.node);
    }

    /// Relatives that split long ago diverged long ago.
    #[test]
    fn divergence_follows_the_tree() {
        let (_, mut evo) = world_like(3);
        let root = Node { parent: ROOT, born_myr: 0.0, died_myr: None, name: "R".into(), genus: 0 };
        evo.tree = vec![
            root.clone(),
            Node { parent: 0, born_myr: 10.0, ..root.clone() },
            Node { parent: 0, born_myr: 40.0, ..root.clone() },
            Node { parent: 1, born_myr: 60.0, ..root.clone() },
        ];
        evo.time_myr = 100.0;
        assert_eq!(evo.divergence(1, 2), 10.0);
        assert_eq!(evo.divergence(3, 1), 60.0);
        assert_eq!(evo.divergence(3, 2), 10.0);
        assert_eq!(evo.divergence(2, 0), 40.0);
    }

    /// Reef life comes from shelled sea lineages only, saturates, and is
    /// spread to terrain cells through their regions.
    #[test]
    fn reef_life_from_shelled_sea_life() {
        let (fine, mut evo) = world_like(4);
        let p = EvolutionParams::default();
        let shelled = bit(RESPIRATION) | bit(MULTICELLULAR) | bit(HARD_PARTS);
        let mut reef = lineage(&mut evo, Habitat::Sea, Energy::Hetero, shelled);
        let mut land = lineage(&mut evo, Habitat::Land, Energy::Hetero, shelled);
        let mut soft = lineage(&mut evo, Habitat::Sea, Energy::Hetero, bit(RESPIRATION) | bit(MULTICELLULAR));
        reef.pop[2] = 0.5;
        land.pop[3] = 5.0;
        soft.pop[4] = 5.0;
        evo.lineages = vec![reef, land, soft];
        let r = evo.reef_life(&p);
        assert_eq!(r.len(), fine.len());
        let cell_in = |region: u32| r[evo.owner.iter().position(|&o| o == region).unwrap()];
        let expect = 1.0 - (-p.reef_cover * 0.5).exp_d();
        assert!((cell_in(2) - expect).abs() < 1e-12);
        assert_eq!(cell_in(3), 0.0, "land life builds no reefs");
        assert_eq!(cell_in(4), 0.0, "soft-bodied sea life builds no reefs");
    }

    /// Unneeded traits with upkeep get lost; traits others depend on, and
    /// traits that set the energy source, never are.
    #[test]
    fn unneeded_traits_are_lost() {
        let (_, mut evo) = world_like(3);
        let p = EvolutionParams { loss_per_myr: 1e6, ..Default::default() };
        let innov = bit(PHOTOSYNTHESIS) | bit(DESICCATION) | bit(ROOTS) | bit(ANTIFREEZE);
        let mut l = lineage(&mut evo, Habitat::Land, Energy::Photo, innov);
        l.pop[3] = 1.0;
        evo.lineages.push(l);
        let stats = vec![Pressures { w: 1.0, ..Default::default() }];
        evo.lose(&p, 1.0, 0.21, p.t_max_c, &stats);
        assert_eq!(evo.lineages.len(), 2, "a daughter dropped a trait");
        let d = &evo.lineages[1];
        // Roots (nothing here needs them) and antifreeze carry the same
        // upkeep and, with no pressures, the same odds; photosynthesis and
        // desiccation are needed by roots, so they stay.
        let lost = innov & !d.innov;
        assert!(lost == bit(ANTIFREEZE) || lost == bit(ROOTS), "only roots or antifreeze are free to go: {lost:b}");
        assert_eq!(evo.losses[lost.trailing_zeros() as usize], 1);
    }

    /// No liquid water, no life: land beyond the window is dead, but sea
    /// life under a frozen sky still lives at the water's freezing point.
    #[test]
    fn habitability_window() {
        let (_, mut evo) = world_like(3);
        let p = EvolutionParams::default();
        let mut sea = lineage(&mut evo, Habitat::Sea, Energy::Chemo, 0);
        let mut land = lineage(&mut evo, Habitat::Land, Energy::Chemo, 0);
        sea.t_opt = 0.0;
        land.t_opt = 0.0;
        let k = |l: &Lineage, land_share: f64, t: f64| {
            let e = RegionEnv { land: land_share, temp_c: t, vent: 0.5, soil_fertility: 0.5, sea_fertility: 0.5, ..Default::default() };
            cap(&p, l, &e, 0.0, [0.0; 2], [0.0; 2], 0.0)
        };
        assert!(k(&land, 1.0, -10.0) > 0.0);
        assert_eq!(k(&land, 1.0, p.t_min_c - 1.0), 0.0, "frozen land is dead");
        assert_eq!(k(&land, 1.0, p.t_max_c + 1.0), 0.0, "boiling land is dead");
        assert!(k(&sea, 0.0, -40.0) > 0.0, "the sea under ice stays liquid");
        assert_eq!(k(&sea, 0.0, -40.0), k(&sea, 0.0, p.sea_min_temp_c), "at its freezing point");
    }

    /// Surface pressure sets water's boiling point and caps upper thermal
    /// habitability at `min(life.t_max, boiling_point_c(pressure))`.
    #[test]
    fn boiling_point_and_pressure_cap() {
        let p = EvolutionParams::default();
        // 1 atm = 100 °C; triple point (~0.006117 bar) ≈ 0 °C.
        assert!((boiling_point_c(1.01325) - 100.0).abs() < 1e-9);
        assert!((boiling_point_c(0.00611657) - 0.01).abs() < 0.05);
        assert!(boiling_point_c(0.0) < p.t_min_c);
        // Low pressure (0.05 bar ≈ 33–34 °C) lowers cap well below 122 °C.
        let low_bp = boiling_point_c(0.05);
        assert!((30.0..38.0).contains(&low_bp), "0.05 bar boiling point: {low_bp:.2} °C");
        assert_eq!(p.max_temp_c(0.05), low_bp);
        // High pressure stays capped at life.t_max (122 °C).
        assert!(boiling_point_c(10.0) > p.t_max_c);
        assert_eq!(p.max_temp_c(10.0), p.t_max_c);
        assert_eq!(p.max_temp_c(500.0), p.t_max_c);

        // Lineages respect the pressure-lowered cap in capacity and adaptation.
        let (_, mut evo) = world_like(3);
        let mut land = lineage(&mut evo, Habitat::Land, Energy::Chemo, 0);
        land.t_opt = 30.0;
        let f = crate::traits::base().fold(land.innov, land.habitat, land.energy, &p.trait_upkeep);
        let warm = RegionEnv { land: 1.0, temp_c: 50.0, soil_fertility: 0.5, ..Default::default() };
        let cool = RegionEnv { land: 1.0, temp_c: 20.0, soil_fertility: 0.5, ..Default::default() };
        assert!(capacity(&p, &land, &f, &warm, 0.0, p.max_temp_c(1.01325), [0.0; 2], [0.0; 2], Local::default()) > 0.0);
        assert_eq!(
            capacity(&p, &land, &f, &warm, 0.0, p.max_temp_c(0.05), [0.0; 2], [0.0; 2], Local::default()),
            0.0,
            "50 °C water boils at 0.05 bar"
        );
        assert!(capacity(&p, &land, &f, &cool, 0.0, p.max_temp_c(0.05), [0.0; 2], [0.0; 2], Local::default()) > 0.0);
        // Near-vacuum kills even 20 °C and never panics when adapting t_opt.
        assert_eq!(
            capacity(&p, &land, &f, &cool, 0.0, p.max_temp_c(0.0005), [0.0; 2], [0.0; 2], Local::default()),
            0.0,
            "vacuum has no liquid water"
        );
        evo.lineages.push(land);
        let stats = vec![Pressures { w: 1.0, temp: 80.0, ..Default::default() }];
        evo.adapt(&p, 100.0, p.max_temp_c(0.05), &stats);
        assert!(evo.lineages[0].t_opt <= p.max_temp_c(0.05) + 1e-12);
        evo.adapt(&p, 100.0, p.max_temp_c(0.0), &stats);
        assert!((evo.lineages[0].t_opt - p.t_min_c).abs() < 1e-12);
    }

    /// Oxygen poisons anaerobes; respiration protects; complex life needs it.
    #[test]
    fn oxygen_gates_life() {
        let (_, mut evo) = world_like(3);
        let p = EvolutionParams::default();
        let e = RegionEnv { land: 0.0, temp_c: 15.0, sea_fertility: 0.5, vent: 0.5, light: 1.0, ..Default::default() };
        let anaerobe = lineage(&mut evo, Habitat::Sea, Energy::Chemo, 0);
        let aerobe = lineage(&mut evo, Habitat::Sea, Energy::Chemo, bit(RESPIRATION));
        let complex = lineage(&mut evo, Habitat::Sea, Energy::Chemo, bit(RESPIRATION) | bit(MULTICELLULAR));
        let k = |l: &Lineage, o2| cap(&p, l, &e, o2, [0.0; 2], [0.0; 2], 0.0);
        assert!(k(&anaerobe, 0.21) < 0.3 * k(&anaerobe, 0.0));
        assert!(k(&aerobe, 0.21) > 0.9 * k(&aerobe, 0.0));
        assert!(k(&complex, 0.0) == 0.0 && k(&complex, 0.21) > 0.0);
    }
}
