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
    capacity(p, l, &f, e, o2, p.t_max_c, 1.0, prod, het, Local { wood, ..Local::default() }, (l.t_opt, 0.0))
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
        rich: vec![0.0; evo.space.len()],
        t_mean: vec![0.0; evo.space.len()],
        t_sd: vec![0.0; evo.space.len()],
        apart_myr: 0.0,
        diverged_myr: 0.0,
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

/// A range cut in two becomes two kinds only after it has been apart long
/// enough and a piece has drifted in thermal optimum; pieces that meet
/// again first are one range again.
#[test]
fn isolated_piece_becomes_its_own_order() {
    let (_, mut evo) = world_like(4);
    let p = EvolutionParams { region_level: 3, ..Default::default() };
    let mut l = lineage(&mut evo, Habitat::Sea, Energy::Photo, bit(innov::PHOTOSYNTHESIS));
    // Two patches on opposite sides of the planet.
    let a = evo.region_of([1.0, 0.0, 0.0]);
    let b = evo.region_of([-1.0, 0.0, 0.0]);
    for (r, t) in [(a, 10.0), (b, 10.5)] {
        l.pop[r] = 0.5;
        l.set_stats(r, (1.0, t, 1.0));
        for j in evo.space.adjacent(r) {
            l.pop[j] = 0.5;
            l.set_stats(j, (1.0, t, 1.0));
        }
    }
    evo.lineages.push(l);
    // Apart, but not for long.
    evo.split_ranges(&p, p.isolation_myr * 0.5, p.t_max_c);
    assert_eq!(evo.lineages.len(), 1, "too soon");
    // Long enough, but the pieces have not drifted.
    evo.split_ranges(&p, p.isolation_myr, p.t_max_c);
    assert_eq!(evo.lineages.len(), 1, "no drift, one order");
    // Now one piece has adapted to a different climate.
    let nbs: Vec<usize> = evo.space.adjacent(b).collect();
    for r in std::iter::once(b).chain(nbs) {
        let st = evo.lineages[0].stats_at(r, &p);
        evo.lineages[0].set_stats(r, (st.0, 20.0, st.2));
    }
    evo.split_ranges(&p, 1.0, p.t_max_c);
    assert_eq!(evo.lineages.len(), 2);
    let (p0, p1) = (&evo.lineages[0], &evo.lineages[1]);
    assert!((p0.pop[a] > 0.0) != (p1.pop[a] > 0.0), "each patch belongs to one kind");
    assert_eq!(evo.tree[p1.node as usize].parent, p0.node);
    assert!((p1.t_mean[b] - 20.0).abs() < 1e-3 || (p0.t_mean[b] - 20.0).abs() < 1e-3, "statistics move with the piece");
    assert_eq!(evo.counters.split, 1);
}

/// Pieces that meet again before they have drifted apart are one range
/// again: the timer resets.
#[test]
fn rejoined_pieces_reset_the_clock() {
    let (_, mut evo) = world_like(4);
    let p = EvolutionParams { region_level: 3, ..Default::default() };
    let mut l = lineage(&mut evo, Habitat::Sea, Energy::Photo, bit(innov::PHOTOSYNTHESIS));
    let a = evo.region_of([1.0, 0.0, 0.0]);
    let b = evo.region_of([-1.0, 0.0, 0.0]);
    l.pop[a] = 0.5;
    l.pop[b] = 0.5;
    evo.lineages.push(l);
    evo.split_ranges(&p, 5.0, p.t_max_c);
    assert_eq!(evo.lineages[0].apart_myr, 5.0);
    // A bridge appears.
    evo.lineages[0].pop.iter_mut().for_each(|x| *x = 0.5);
    evo.split_ranges(&p, 5.0, p.t_max_c);
    assert_eq!(evo.lineages[0].apart_myr, 0.0);
    assert_eq!(evo.lineages.len(), 1);
}

/// A part of the range that sits far from the rest in thermal optimum,
/// for long enough, becomes its own order; a kind that is one band does not.
#[test]
fn diverged_part_becomes_its_own_order() {
    let (_, mut evo) = world_like(3);
    let p = EvolutionParams::default();
    let mut l = lineage(&mut evo, Habitat::Sea, Energy::Photo, bit(innov::PHOTOSYNTHESIS));
    let n = evo.space.len();
    // One connected band, cold on one side and warm on the other.
    for r in 0..n {
        l.pop[r] = 0.5;
        l.set_stats(r, (1.0, if r < n / 3 { 0.0 } else { 20.0 }, 1.0));
    }
    evo.lineages.push(l);
    for _ in 0..3 {
        evo.split_ranges(&p, p.diverge_myr * 0.4, p.t_max_c);
    }
    assert_eq!(evo.lineages.len(), 2, "the cold third has diverged");
    assert_eq!(evo.counters.diverge, 1);
    // A kind within its own spread does not split.
    let mut evo2 = world_like(3).1;
    let mut m = lineage(&mut evo2, Habitat::Sea, Energy::Photo, bit(innov::PHOTOSYNTHESIS));
    for r in 0..n {
        m.pop[r] = 0.5;
        m.set_stats(r, (1.0, 15.0 + (r % 3) as f64, 1.0));
    }
    evo2.lineages.push(m);
    for _ in 0..10 {
        evo2.split_ranges(&p, p.diverge_myr, p.t_max_c);
    }
    assert_eq!(evo2.lineages.len(), 1);
}

/// A smaller trait loss changes the kind itself instead of making a new one;
/// going back to the sea founds a daughter.
#[test]
fn small_losses_stay_in_the_kind() {
    let (_, mut evo) = world_like(3);
    let p = EvolutionParams::default();
    let mut l = lineage(&mut evo, Habitat::Land, Energy::Photo, bit(innov::MULTICELLULAR) | bit(innov::ANTIFREEZE));
    l.pop[3] = 0.5;
    evo.lineages.push(l);
    evo.found_without(&p, 0, innov::ANTIFREEZE, p.t_max_c);
    assert_eq!(evo.lineages.len(), 1);
    assert!(!evo.lineages[0].has(innov::ANTIFREEZE));
    assert_eq!(evo.losses[innov::ANTIFREEZE], 1);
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

/// Unneeded traits with upkeep get lost (by the kind itself); traits others depend on, and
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
    assert_eq!(evo.lineages.len(), 1, "a smaller loss changes the kind, it founds nothing");
    let d = &evo.lineages[0];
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
    assert!(capacity(&p, &land, &f, &warm, 0.0, p.max_temp_c(1.01325), 1.0, [0.0; 2], [0.0; 2], Local::default(), (land.t_opt, 0.0)) > 0.0);
    assert_eq!(
        capacity(&p, &land, &f, &warm, 0.0, p.max_temp_c(0.05), 1.0, [0.0; 2], [0.0; 2], Local::default(), (land.t_opt, 0.0)),
        0.0,
        "50 °C water boils at 0.05 bar"
    );
    assert!(capacity(&p, &land, &f, &cool, 0.0, p.max_temp_c(0.05), 1.0, [0.0; 2], [0.0; 2], Local::default(), (land.t_opt, 0.0)) > 0.0);
    // Near-vacuum kills even 20 °C and never panics when adapting t_opt.
    assert_eq!(
        capacity(&p, &land, &f, &cool, 0.0, p.max_temp_c(0.0005), 1.0, [0.0; 2], [0.0; 2], Local::default(), (land.t_opt, 0.0)),
        0.0,
        "vacuum has no liquid water"
    );
    evo.lineages.push(land);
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

/// A land plant on every region of a warm, wet world, for the species
/// tests (life-orders plan O1). Region 1 is poor ground, the rest rich.
fn orchard() -> (Evolution, EvolutionParams) {
    let (_, mut evo) = world_like(3);
    let p = EvolutionParams::default();
    for (r, e) in evo.env.iter_mut().enumerate() {
        *e = RegionEnv {
            land: 1.0,
            temp_c: 15.0,
            precip_m_yr: 1.5,
            soil_fertility: if r == 1 { 0.05 } else { 0.9 },
            light: 1.0,
            ..Default::default()
        };
    }
    let hands = bit(innov::MULTICELLULAR) | bit(innov::DESICCATION) | bit(innov::ROOTS) | bit(innov::PHOTOSYNTHESIS);
    let mut l = lineage(&mut evo, Habitat::Land, Energy::Photo, hands);
    l.pop[0] = 0.3;
    l.pop[1] = 0.3;
    l.t_opt = 15.0;
    evo.lineages.push(l);
    (evo, p)
}

/// Richness grows with the density a region holds (species–area), levels
/// off there, and a crash in density cuts it back within Myr.
#[test]
fn richness_follows_density_and_crashes_cut_it() {
    let (mut evo, p) = orchard();
    for _ in 0..600 {
        evo.ecology(&p, 0.1, 0.21, p.t_max_c, 1.0);
    }
    let l = &evo.lineages[0];
    let (rich, poor) = (l.rich[0] as f64, l.rich[1] as f64);
    assert!(rich > 2.0, "a rich region holds several species: {rich}");
    assert!(poor >= 1.0 && poor < rich, "poor ground holds fewer: {poor} vs {rich}");
    let cap = 1.0 + p.rich_per_density * (evo.area[0] / (4.0 * std::f64::consts::PI / evo.space.len() as f64) * l.pop[0] as f64).powf_d(p.rich_area_exp);
    assert!(rich <= cap + 1e-3, "{rich} over the cap {cap}");
    assert!(l.t_sd[0] > p.spread_min_k as f32, "species spread widens with richness");
    // A crash.
    evo.lineages[0].pop[0] *= 0.01;
    for _ in 0..20 {
        evo.ecology(&p, 0.1, 0.21, p.t_max_c, 1.0);
    }
    let after = evo.lineages[0].rich[0] as f64;
    assert!(after < 1.0 + 0.5 * (rich - 1.0), "a crash cuts richness: {rich} → {after}");
}

/// Local adaptation is faster where the species are more varied
/// (the breeder's equation).
#[test]
fn wide_spread_adapts_faster() {
    let (mut evo, p) = orchard();
    evo.env[0].temp_c = 30.0;
    let mut wide = evo.lineages[0].clone();
    wide.pop = vec![0.0; evo.space.len()];
    wide.pop[0] = 0.3;
    evo.lineages[0].pop = vec![0.0; evo.space.len()];
    evo.lineages[0].pop[0] = 0.3;
    evo.lineages[0].set_stats(0, (1.0, 10.0, 0.5));
    wide.set_stats(0, (6.0, 10.0, 4.0));
    wide.node += 1;
    evo.lineages.push(wide);
    evo.ecology(&p, 0.1, 0.21, p.t_max_c, 1.0);
    let (narrow, wide) = (evo.lineages[0].t_mean[0], evo.lineages[1].t_mean[0]);
    assert!(wide > narrow && narrow > 10.0, "narrow {narrow}, wide {wide}");
}

/// Founders arriving by dispersal carry only part of the richness and
/// spread; the source keeps its own.
#[test]
fn dispersal_mixes_statistics_by_biomass() {
    let (mut evo, p) = orchard();
    let l = &mut evo.lineages[0];
    l.pop = vec![0.0; evo.space.len()];
    l.pop[5] = 1.0;
    l.set_stats(5, (5.0, 12.0, 3.0));
    evo.disperse(&p, 1.0);
    let l = &evo.lineages[0];
    let nb = evo.space.adjacent(5).next().unwrap();
    assert!(l.pop[nb] > 0.0);
    assert!((l.rich[5] - 5.0).abs() < 1e-3, "the source keeps its species");
    let (r, s) = (l.rich[nb], l.t_sd[nb]);
    assert!(r > 1.0 && r < 5.0, "founders carry part of the richness: {r}");
    assert!(s < 3.0 && s >= p.spread_min_k as f32, "and of the spread: {s}");
    assert!((l.t_mean[nb] - 12.0).abs() < 1e-3);
    assert!(l.species(&p) > 1.0);
}

/// Kinds that have become copies of each other and touch merge into the
/// larger; copies that are apart, or differ in climate, do not.
#[test]
fn touching_copies_merge() {
    let (_, mut evo) = world_like(3);
    let p = EvolutionParams::default();
    let hands = bit(innov::MULTICELLULAR) | bit(innov::DESICCATION);
    let make = |evo: &mut Evolution, t: f64, regions: &[usize], pop: f32| {
        let mut l = lineage(evo, Habitat::Land, Energy::Hetero, hands);
        l.t_opt = t;
        for &r in regions {
            l.pop[r] = pop;
            l.set_stats(r, (3.0, t, 2.0));
        }
        l.biomass = pop as f64 * regions.len() as f64;
        l
    };
    let nb = evo.space.adjacent(3).next().unwrap();
    let a = make(&mut evo, 15.0, &[3], 0.5);
    let b = make(&mut evo, 17.0, &[nb], 0.2);
    let far = evo.region_of([-1.0, 0.0, 0.0]);
    let c = make(&mut evo, 15.0, &[far], 0.5);
    let d = make(&mut evo, 30.0, &[3], 0.5);
    evo.lineages = vec![a, b, c, d];
    evo.merge_copies(&p);
    assert_eq!(evo.lineages.len(), 3, "a and b merged; c is apart, d is warmer");
    let big = &evo.lineages[0];
    assert!(big.pop[nb] > 0.0 && big.pop[3] > 0.0, "the bigger kind holds both");
    assert!(big.rich[nb] >= 3.0);
    assert_eq!(evo.counters.merged, 1);
}

/// Species are drawn from a kind's statistics by (kind, region, rank): the
/// same each time, different between ranks, none beyond the count.
#[test]
fn species_draw_is_stable() {
    let (mut evo, p) = orchard();
    evo.lineages[0].set_stats(0, (6.0, 12.0, 3.0));
    assert_eq!(evo.species_in(0, 0, &p), 6);
    assert_eq!(evo.species_in(0, 2, &p), 0, "absent where it does not live");
    let first = evo.species_draw(0, 0, 0, &p).unwrap();
    assert_eq!(first.name, evo.lineages[0].name, "the first species is the kind's own");
    let again: Vec<_> = (0..6).map(|k| evo.species_draw(0, 0, k, &p).unwrap()).collect();
    let twice: Vec<_> = (0..6).map(|k| evo.species_draw(0, 0, k, &p).unwrap()).collect();
    assert_eq!(again, twice, "the same place gives the same species");
    let names: std::collections::BTreeSet<&str> = again.iter().map(|d| d.name.as_str()).collect();
    assert!(names.len() >= 4, "{names:?}");
    assert!(again.iter().skip(1).all(|d| (d.t_opt_c - 12.0).abs() < 20.0));
    assert!(evo.species_draw(0, 0, 6, &p).is_none());
}

/// A tier opens when the one below holds enough of its potential.
#[test]
fn tiers_open_bottom_up() {
    let (_, mut evo) = world_like(3);
    let p = EvolutionParams::default();
    let tiers = crate::realms::tiers();
    let id = |s: &str| tiers.iter().position(|t| t.id == s).unwrap();
    assert!(evo.tier_open(&p, Habitat::Sea, id("producer")));
    assert!(!evo.tier_open(&p, Habitat::Sea, id("grazer")), "nothing to graze");
    assert!(!evo.tier_open(&p, Habitat::Sea, id("predator")));
    let mut prod = lineage(&mut evo, Habitat::Sea, Energy::Photo, bit(innov::PHOTOSYNTHESIS));
    prod.biomass = 1.0;
    let mut graze = lineage(&mut evo, Habitat::Sea, Energy::Hetero, bit(innov::MULTICELLULAR));
    graze.biomass = 0.0;
    evo.lineages = vec![prod, graze];
    assert!(evo.tier_open(&p, Habitat::Sea, id("grazer")));
    assert!(!evo.tier_open(&p, Habitat::Sea, id("predator")), "grazers too few");
    evo.lineages[1].biomass = 0.5 * p.trophic_efficiency;
    assert!(evo.tier_open(&p, Habitat::Sea, id("predator")));
}

/// Over its slots a group's kinds press harder on each other.
#[test]
fn crowded_groups_compete_harder() {
    let run = |harsh: f64| {
        let (_, mut evo) = world_like(3);
        let p = EvolutionParams { slot_harshness: harsh, ..Default::default() };
        for e in &mut evo.env {
            *e = RegionEnv { land: 0.0, temp_c: 15.0, sea_fertility: 0.8, light: 1.0, depth_m: 50.0, ..Default::default() };
        }
        // Many near-identical producers, over the tier's slots.
        for k in 0..30 {
            let mut l = lineage(&mut evo, Habitat::Sea, Energy::Photo, bit(innov::PHOTOSYNTHESIS));
            l.t_opt = 15.0 + 0.1 * k as f64;
            l.pop[3] = 0.1;
            l.node += k;
            evo.lineages.push(l);
        }
        for _ in 0..50 {
            evo.ecology(&p, 0.1, 0.21, p.t_max_c, 1.0);
        }
        evo.lineages.iter().map(|l| l.pop[3] as f64).sum::<f64>()
    };
    let (calm, harsh) = (run(0.0), run(2.0));
    assert!(harsh < calm, "slots press: {calm} → {harsh}");
}

/// A family-rank gain that changes neither habitat nor energy source
/// changes the kind itself.
#[test]
fn family_rank_gains_stay_in_the_kind() {
    let (_, mut evo) = world_like(3);
    let p = EvolutionParams::default();
    assert!(evo.spec(innov::ANTIFREEZE).founds > Rank::Order, "antifreeze is a family-rank gain");
    let mut l = lineage(&mut evo, Habitat::Sea, Energy::Photo, bit(innov::PHOTOSYNTHESIS) | bit(innov::MULTICELLULAR));
    l.pop[3] = 0.5;
    let tol = l.t_tol;
    evo.lineages.push(l);
    evo.found_with(&p, 0, innov::ANTIFREEZE, p.t_max_c);
    assert_eq!(evo.lineages.len(), 1, "no new kind");
    assert!(evo.lineages[0].has(innov::ANTIFREEZE));
    assert!((evo.lineages[0].t_tol - tol * evo.spec(innov::ANTIFREEZE).gain.tolerance_mul).abs() < 1e-9);
    assert_eq!(evo.origins[innov::ANTIFREEZE], 1);
    assert!(evo.discovered & bit(innov::ANTIFREEZE) != 0);
    assert!(evo.lineages[0].radiation >= 1.0);
}

#[test]
fn uv_stress_sea_and_modern_earth_unaffected() {
    for &uv in &[0.0, 0.5, 1.0, 1.05, 10.0, 50.0] {
        assert_eq!(uv_stress_multiplier(uv, 0.0, Habitat::Sea), 1.0);
        assert_eq!(uv_stress_multiplier(uv, 1.0, Habitat::Sea), 1.0);
    }
    for &uv in &[0.0, 0.7, 1.0, -2.0, f64::NAN] {
        assert_eq!(uv_stress_multiplier(uv, 0.0, Habitat::Land), 1.0);
        assert_eq!(uv_stress_multiplier(uv, 0.5, Habitat::Land), 1.0);
    }
    // Capacity gate at 1.05 leaves modern Earth worlds untouched.
    let (_, mut evo) = world_like(3);
    let p = EvolutionParams::default();
    let l = lineage(&mut evo, Habitat::Land, Energy::Photo, bit(innov::PHOTOSYNTHESIS));
    let f = crate::traits::base().fold(l.innov, l.habitat, l.energy, &p.trait_upkeep);
    let env = RegionEnv { land: 1.0, temp_c: 15.0, precip_m_yr: 1.0, soil_fertility: 0.8, light: 1.0, ..Default::default() };
    let c1 = capacity(&p, &l, &f, &env, 0.21, p.t_max_c, 1.0, [0.0; 2], [0.0; 2], Local::default(), (l.t_opt, 0.0));
    let c105 = capacity(&p, &l, &f, &env, 0.21, p.t_max_c, 1.05, [0.0; 2], [0.0; 2], Local::default(), (l.t_opt, 0.0));
    assert_eq!(c1.to_bits(), c105.to_bits());
}

#[test]
fn uv_stress_gates_anoxic_land_by_tolerance() {
    let uv = 12.0;
    let low = uv_stress_multiplier(uv, 0.0, Habitat::Land);
    let mid = uv_stress_multiplier(uv, 0.5, Habitat::Land);
    let high = uv_stress_multiplier(uv, 1.0, Habitat::Land);
    assert!((0.1..=0.15).contains(&low), "low tol under high UV: {low}");
    assert!(mid > low && high > mid, "monotonic in tolerance: {low} < {mid} < {high}");
    assert!(high > 0.4, "high tol survives much better: {high}");

    // End-to-end capacity check: pigment/armor/burrowing raise UV tolerance on land.
    let (_, mut evo) = world_like(3);
    let p = EvolutionParams::default();
    let env = RegionEnv { land: 1.0, temp_c: 15.0, precip_m_yr: 1.0, soil_fertility: 0.8, light: 1.0, ..Default::default() };
    let bare = lineage(&mut evo, Habitat::Land, Energy::Photo, bit(innov::PHOTOSYNTHESIS));
    let mut shielded = lineage(&mut evo, Habitat::Land, Energy::Photo, bit(innov::PHOTOSYNTHESIS) | bit(innov::HARD_PARTS) | bit(innov::BURROWING));
    shielded.pigment = -0.8;
    let f_bare = crate::traits::base().fold(bare.innov, bare.habitat, bare.energy, &p.trait_upkeep);
    let f_sh = crate::traits::base().fold(shielded.innov, shielded.habitat, shielded.energy, &p.trait_upkeep);
    assert!(uv_tolerance(&shielded, &f_sh) > uv_tolerance(&bare, &f_bare));

    let c_bare_mod = capacity(&p, &bare, &f_bare, &env, 0.0, p.t_max_c, 1.0, [0.0; 2], [0.0; 2], Local::default(), (bare.t_opt, 0.0));
    let c_bare_uv = capacity(&p, &bare, &f_bare, &env, 0.0, p.t_max_c, uv, [0.0; 2], [0.0; 2], Local::default(), (bare.t_opt, 0.0));
    let c_sh_mod = capacity(&p, &shielded, &f_sh, &env, 0.0, p.t_max_c, 1.0, [0.0; 2], [0.0; 2], Local::default(), (shielded.t_opt, 0.0));
    let c_sh_uv = capacity(&p, &shielded, &f_sh, &env, 0.0, p.t_max_c, uv, [0.0; 2], [0.0; 2], Local::default(), (shielded.t_opt, 0.0));
    assert!(c_sh_uv / c_sh_mod > 3.0 * (c_bare_uv / c_bare_mod), "shielded retains much more capacity under anoxic UV");
}

#[test]
fn uv_stress_multiplier_is_deterministic() {
    let a = uv_stress_multiplier(8.7, 0.42, Habitat::Land);
    let b = uv_stress_multiplier(8.7, 0.42, Habitat::Land);
    assert_eq!(a.to_bits(), b.to_bits());
}
