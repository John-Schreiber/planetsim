//! Core parameters, data structures, and constants for the evolution subsystem.

use crate::dmath::DetMath;
use crate::geom::V3;
use sim_space::Space;
use crate::names;
use crate::units::{In, Kyr, MicrobarPerYr};
pub use crate::traits::{Mask, TraitSpec, bit};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct EvolutionParams {
    /// Starting biosphere: a key in `data/biospheres.toml`, chosen by the
    /// scenario (`[life] biosphere`). Used when a planet is created.
    pub biosphere: String,
    /// Ecoregion level: the level view of the world's space whose nodes are
    /// the regions (level 4 = 1536). Fixed at creation.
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
    /// Fire return interval of the most fire-prone ground (activity 1), yr;
    /// a leaf at activity `a` burns every `fire_return_yr / a` years.
    pub fire_return_yr: f64,
    /// Longest fire return interval reported (ground that never burns), yr.
    pub fire_return_max_yr: f64,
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
    /// Smallest land share a region's cover is spread over, so a region
    /// with a sliver of land does not get full cover from a few plants.
    pub cover_land_floor: f64,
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
    // --- Variation inside a kind (orders; life-orders plan O1) ---
    /// Species a region holds per unit of a kind's density, beyond the
    /// first: richness caps at `1 + rich_per_density × (density × region
    /// area / mean area)^rich_area_exp`.
    pub rich_per_density: f64,
    /// Species–area exponent (Earth: 0.15–0.35).
    pub rich_area_exp: f64,
    /// Richness above its cap falls back at this rate, 1/Myr: a crash in
    /// density takes this long to cut the species it can no longer hold.
    pub rich_loss_per_myr: f64,
    /// Share of a source's richness beyond one species, and of its thermal
    /// spread, that founders arriving by dispersal carry.
    pub founder_richness: f64,
    pub founder_spread: f64,
    /// Thermal spread of the species in a region: `spread_min_k +
    /// spread_per_ln_rich × ln(richness)`, K; it relaxes there at
    /// `spread_relax_per_myr`.
    pub spread_min_k: f64,
    pub spread_per_ln_rich: f64,
    pub spread_relax_per_myr: f64,
    /// Local adaptation runs at `adaptation_per_myr × (adapt_floor +
    /// (spread / adapt_ref_spread_k)²)`: the breeder's equation, with a
    /// floor for new mutation.
    pub adapt_floor: f64,
    pub adapt_ref_spread_k: f64,
    /// Innovation chance of a kind scales with its species^this: each
    /// species is a chance to hit on it.
    pub innovation_species_exp: f64,
    /// An innovation arising in a kind whose result would match a living
    /// kind of the same traits, habitat and energy within this many K of
    /// thermal optimum joins that kind instead of founding a copy.
    pub merge_dt_k: f64,
    // --- Realms, tiers and slots (life-orders plan O3) ---
    /// Scale on the tiers' `slots_base`: kinds a region holds per realm and
    /// tier before competition gets harsher.
    pub slots_scale: f64,
    /// Over its slots, the demand of the other kinds of a group grows by
    /// `1 + slot_harshness × (kinds / slots − 1)`.
    pub slot_harshness: f64,
    /// Kinds of different ways of life share a resource less: sharing is
    /// scaled by `way_floor + (1 − way_floor) × exp(−way_of_life_k × traits
    /// they differ in)`.
    pub way_of_life_k: f64,
    pub way_floor: f64,
    // --- When a new order is born (life-orders plan O2) ---
    /// Isolation: a range in separate pieces this long, Myr, and a piece
    /// whose thermal optimum has drifted this far from the main one, K,
    /// becomes its own order.
    pub isolation_myr: f64,
    pub isolation_dt_k: f64,
    /// Divergence: regions whose optimum is further than `max(diverge_min_k,
    /// diverge_sd_mult × spread)` from the kind's mean, for this long, Myr,
    /// become their own order.
    pub diverge_myr: f64,
    pub diverge_min_k: f64,
    pub diverge_sd_mult: f64,
    /// Species of a kind over its whole range: mean richness where it
    /// lives × (regions occupied)^this (turnover between regions).
    pub species_turnover_exp: f64,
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
            fire_return_yr: 2.0,
            fire_return_max_yr: 1e4,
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
            cover_land_floor: 0.05,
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
            rich_per_density: 6.0,
            rich_area_exp: 0.25,
            rich_loss_per_myr: 2.0,
            founder_richness: 0.5,
            founder_spread: 0.6,
            spread_min_k: 0.5,
            spread_per_ln_rich: 2.0,
            spread_relax_per_myr: 0.5,
            adapt_floor: 0.25,
            adapt_ref_spread_k: 3.0,
            species_turnover_exp: 0.3,
            slots_scale: 0.7,
            slot_harshness: 1.0,
            way_of_life_k: 0.5,
            way_floor: 0.6,
            innovation_species_exp: 0.3,
            merge_dt_k: 5.0,
            isolation_myr: 20.0,
            isolation_dt_k: 6.0,
            diverge_myr: 10.0,
            diverge_min_k: 8.0,
            diverge_sd_mult: 2.5,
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

/// Body sizes, log10 kg: a typical single cell, the largest single cell,
/// the smallest many-celled body, and the largest anything can be.
pub const UNICELL_LOG_KG: f64 = -12.0;
pub const UNICELL_MAX_LOG_KG: f64 = -9.0;
pub const MULTICELL_MIN_LOG_KG: f64 = -8.0;
pub const MAX_LOG_KG: f64 = 5.0;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Habitat {
    Sea = 0,
    Land = 1,
}

impl Habitat {
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "sea" => Some(Habitat::Sea),
            "land" => Some(Habitat::Land),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Habitat::Sea => "sea",
            Habitat::Land => "land",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Energy {
    Chemo = 0,
    Photo = 1,
    Hetero = 2,
}

impl Energy {
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "chemo" => Some(Energy::Chemo),
            "photo" => Some(Energy::Photo),
            "hetero" => Some(Energy::Hetero),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Energy::Chemo => "chemo",
            Energy::Photo => "photo",
            Energy::Hetero => "hetero",
        }
    }
}

/// Life per region and lineage, for readers (the app's `LineageOrders`,
/// layer 1). Look words come from `sim-lore`'s habitus by lineage index.
#[derive(Clone, Debug, Default)]
pub struct LifeSnapshot {
    /// Per region (index = region), its stable key and the lineages living
    /// there with their density.
    pub regions: Vec<RegionLife>,
    /// Every living lineage.
    pub lineages: Vec<LineageStats>,
}

#[derive(Clone, Debug, Default)]
pub struct RegionLife {
    /// Morton key bits of the region's cube node (fixed: regions are a
    /// fixed level).
    pub key: u64,
    /// (lineage index, density in capacity units: the share of the region's
    /// carrying capacity, as `Lineage::pop`).
    pub lineages: Vec<(u32, f32)>,
}

#[derive(Clone, Debug)]
pub struct LineageStats {
    pub lineage: u32,
    /// Order taxon id (stable across ticks).
    pub order: u32,
    /// Trait indices (bits of `Lineage::innov`, rows of the traits table).
    pub traits: Vec<u16>,
    pub energy: Energy,
    pub habitat: Habitat,
    /// Body-form axes.
    pub form: [f64; 4],
    /// Typical adult body mass, log10 kg.
    pub log_mass_kg: f64,
    pub pigment: f64,
    /// Thermal optimum, °C, and tolerance, K.
    pub t_opt_c: f64,
    pub t_tol_k: f64,
    pub water_need: f64,
    /// Species in the kind (`Lineage::species`): the kind is an order.
    pub species: f64,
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
    /// Per region where `pop > 0`: the species the kind holds there (a
    /// real number ≥ 1), and the thermal optimum of those species: mean
    /// and spread, °C and K. A value of 0 where `pop > 0` means newly
    /// occupied: it reads as one species at `t_opt`.
    pub rich: Vec<f32>,
    pub t_mean: Vec<f32>,
    pub t_sd: Vec<f32>,
    /// Myr the range has been in separate pieces, and Myr a part of it has
    /// lived at a thermal optimum far from the rest (O2).
    pub apart_myr: f64,
    pub diverged_myr: f64,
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

    /// Region vectors for a kind that lives nowhere yet.
    pub fn empty_regions(n: usize) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        (vec![0.0; n], vec![0.0; n], vec![0.0; n])
    }

    /// Species count, thermal optimum and spread in region `r`; newly
    /// occupied ground reads as one species at `t_opt`.
    pub fn stats_at(&self, r: usize, p: &EvolutionParams) -> (f64, f64, f64) {
        if self.rich[r] >= 1.0 {
            (self.rich[r] as f64, self.t_mean[r] as f64, self.t_sd[r] as f64)
        } else {
            (1.0, self.t_opt, p.spread_min_k)
        }
    }

    /// What founders drawn from region `r` carry to new ground.
    pub fn founder_stats(&self, r: usize, p: &EvolutionParams) -> (f64, f64, f64) {
        let (rich, t, sd) = self.stats_at(r, p);
        (1.0 + (rich - 1.0) * p.founder_richness, t, (sd * p.founder_spread).max(p.spread_min_k))
    }

    /// Set region `r`'s statistics.
    pub fn set_stats(&mut self, r: usize, (rich, t, sd): (f64, f64, f64)) {
        self.rich[r] = rich as f32;
        self.t_mean[r] = t as f32;
        self.t_sd[r] = sd as f32;
    }

    /// Clear region `r`: the kind no longer lives there.
    pub fn clear(&mut self, r: usize) {
        self.pop[r] = 0.0;
        self.rich[r] = 0.0;
        self.t_mean[r] = 0.0;
        self.t_sd[r] = 0.0;
    }

    /// Species in the kind (`Evolution::species_of`).
    pub fn species(&self, p: &EvolutionParams) -> f64 {
        let (mut sum, mut w, mut n) = (0.0, 0.0, 0usize);
        for r in 0..self.pop.len() {
            let x = self.pop[r] as f64;
            if x > p.occupancy {
                sum += x * self.stats_at(r, p).0;
                w += x;
                n += 1;
            }
        }
        if n == 0 { 0.0 } else { sum / w * (n as f64).powf_d(p.species_turnover_exp) }
    }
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
    /// Mean depth of the region's sea leaves and mean height of its land
    /// leaves, m (realm bounds: `realms::region_field`).
    pub depth_m: f64,
    pub height_m: f64,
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

/// Inputs from the physics, on the terrain space.
pub struct Environment<'a> {
    pub space: &'a Space,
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
    /// Ice cover per cell, 0–1 (glaciers, and sea ice: `World::ice_cover`).
    pub ice_cover: &'a [f64],
    pub o2_bar: f64,
    pub surface_pressure_bar: f64,
    /// Relative surface biologically effective UV flux (~1.0 on modern Earth).
    pub surface_uv_factor: f64,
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
    /// Distinct ways of life alive (habitat, energy, tier, trait set) and
    /// the species estimate summed over kinds: what income pays for
    /// (`rules/credits.luau`).
    pub ways: u32,
    pub species: f64,
}

/// Kinds born and lost by cause, since the world began (a diagnostic read
/// by `Sameness`, not part of the saved state).
#[derive(Clone, Copy, Debug, Default)]
pub struct Counters {
    /// Births: budding of near-copies, pieces of a broken range, trait
    /// losses, key innovations, divergence of a range, isolation.
    pub bud: u32,
    pub split: u32,
    pub loss: u32,
    pub innovation: u32,
    pub diverge: u32,
    /// Deaths: biomass under the floor, and range emptied.
    pub merged: u32,
    pub died_small: u32,
    pub died_empty: u32,
}
