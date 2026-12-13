use super::ecology::{Local, Pressures, capacity, pressure_on};
use super::*;
use crate::dmath::DetMath;
use crate::names;

fn world_like(level: u32) -> (Space, Evolution) {
    let fine = crate::grid::uniform(level as u8, 0);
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
        size: if innov & bit(innov::MULTICELLULAR) != 0 { -1.0 } else { UNICELL_LOG_KG },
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
        pop: vec![0.0; evo.space.len()],
        biomass: 0.0,
        size: if innov & bit(innov::MULTICELLULAR) != 0 { -1.0 } else { UNICELL_LOG_KG },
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
    evo.found_with(&p, 0, innov::PHOTOSYNTHESIS, p.t_max_c);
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
        let mut l = lineage(&mut evo, Habitat::Sea, Energy::Hetero, bit(innov::MULTICELLULAR) | bit(innov::PREDATION));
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
    let mut plant = lineage(&mut evo, Habitat::Land, Energy::Photo, bit(innov::PHOTOSYNTHESIS));
    plant.pop.iter_mut().for_each(|x| *x = 1.0);
    evo.lineages.push(plant);
    evo.recount(0);
    let r = 5;
    let at = evo.space.sample_pos(r);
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
    let hands = bit(innov::MULTICELLULAR) | bit(innov::DESICCATION) | bit(innov::TOOL_USE);
    let mut l = lineage(&mut evo, Habitat::Land, Energy::Hetero, hands);
    let spec = &crate::traits::authored()[innov::FIRE_USE].pressure;
    let calm = Pressures::default();
    let burning = Pressures { fire: 0.5, ..Default::default() };
    assert_eq!(pressure_on(spec, &l, &calm, 0.21, 1.0, &p), 0.0, "no wildfire, nothing to learn from");
    assert!(pressure_on(spec, &l, &burning, 0.21, 1.0, &p) > 0.0);
    // Prerequisites are checked by the caller (`innovate`).
    assert_eq!(crate::traits::authored()[innov::FIRE_USE].requires & bit(innov::TOOL_USE), bit(innov::TOOL_USE), "needs tools");

    let e = evo.env[0];
    let before = cap(&p, &l, &e, 0.21, [1.0, 1.0], [0.0; 2], 0.0);
    l.innov |= bit(innov::FIRE_USE);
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
    let mut l = lineage(&mut evo, Habitat::Sea, Energy::Photo, bit(innov::PHOTOSYNTHESIS));
    // Two patches on opposite sides of the planet.
    let a = evo.region_of([1.0, 0.0, 0.0]);
    let b = evo.region_of([-1.0, 0.0, 0.0]);
    for r in [a, b] {
        l.pop[r] = 0.5;
        for j in evo.space.adjacent(r) {
            l.pop[j] = 0.5;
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
    let shelled = bit(innov::RESPIRATION) | bit(innov::MULTICELLULAR) | bit(innov::HARD_PARTS);
    let mut reef = lineage(&mut evo, Habitat::Sea, Energy::Hetero, shelled);
    let mut land = lineage(&mut evo, Habitat::Land, Energy::Hetero, shelled);
    let mut soft = lineage(&mut evo, Habitat::Sea, Energy::Hetero, bit(innov::RESPIRATION) | bit(innov::MULTICELLULAR));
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
    let innov = bit(innov::PHOTOSYNTHESIS) | bit(innov::DESICCATION) | bit(innov::ROOTS) | bit(innov::ANTIFREEZE);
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
    assert!(lost == bit(innov::ANTIFREEZE) || lost == bit(innov::ROOTS), "only roots or antifreeze are free to go: {lost:b}");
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
    let aerobe = lineage(&mut evo, Habitat::Sea, Energy::Chemo, bit(innov::RESPIRATION));
    let complex = lineage(&mut evo, Habitat::Sea, Energy::Chemo, bit(innov::RESPIRATION) | bit(innov::MULTICELLULAR));
    let k = |l: &Lineage, o2| cap(&p, l, &e, o2, [0.0; 2], [0.0; 2], 0.0);
    assert!(k(&anaerobe, 0.21) < 0.3 * k(&anaerobe, 0.0));
    assert!(k(&aerobe, 0.21) > 0.9 * k(&aerobe, 0.0));
    assert!(k(&complex, 0.0) == 0.0 && k(&complex, 0.21) > 0.0);
}
