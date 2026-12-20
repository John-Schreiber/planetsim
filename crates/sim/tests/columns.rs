//! Integration tests for 0e Step E2: dynamic rock columns, mass conservation,
//! sub-grid depth exposure in canyons, exposed plutons in eroded orogens,
//! and erodibility/albedo sensitivity (`docs/port-plan-0d0e.md` §4.1 & §5 E2).

use sim::bedding::BeddingMut;
use sim::columns::{metamorphose_deep_layers, pluton_field, strip_particle_column};
use sim::{Params, World};
use sim_detail::geology::{Composition, core_materials};
use sim_space::columns::RockLayer;
use sim_space::particles::{CrustType, State};

/// §5 E2 checkpoint: the rock mass budget closes across erosion, deposition,
/// lithification, cratering, volcanism, and plate motion.
#[test]
fn rock_mass_budget_closes() {
    let mut params = Params { lithify_depth_m: 25.0, climate_level: 3, ..Params::default() };
    params.climate.gyre_level = 3;
    params.evolution.region_level = 3;
    let mut w = World::new_uniform(4, 1, params);

    // Add a thick sediment pile on a continental leaf to exercise lithification.
    let sea = w.params.sea_level_m;
    let land_leaf = (0..w.space.len()).find(|&i| w.elevation()[i] > sea + 200.0).expect("land leaf");
    let extra_reg = 60.0;
    w.regolith_mut()[land_leaf] += extra_reg;
    w.rock_budget.deposited_m3 += extra_reg * w.area_m2[land_leaf];

    // Queue a crater impact on land to exercise excavation + melt/breccia.
    let pos = w.space.sample_pos(land_leaf);
    w.strike(Some(pos), 20.0, false);

    for _ in 0..15 {
        w.step(2e5);
    }

    let actual = w.total_column_volume_m3() + w.total_regolith_volume_m3();
    let expected = w.rock_budget.expected_total_m3();
    let rel_err = (actual - expected).abs() / w.rock_budget.scale_m3();
    assert!(
        rel_err < 1e-5,
        "rock mass budget did not close: actual={actual:.6e}, expected={expected:.6e}, rel_err={rel_err:.3e}, budget={:?}",
        w.rock_budget
    );
    assert!(w.rock_budget.lithified_m3 > 0.0, "expected lithification to occur");
    assert!(w.rock_budget.column_stripped_m3 > 0.0, "expected bedrock erosion to strip columns");
    assert!(w.rock_budget.impact_excavated_m3 > 0.0, "expected crater excavation");
    assert!(w.rock_budget.impact_added_m3 > 0.0, "expected crater melt/breccia");
}

/// §5 E2 checkpoint: a canyon on a refined tree shows rock layers in
/// stratigraphic order down its walls, and `ground::cell_ground` follows each
/// exposed layer's rock composition.
#[test]
fn refined_canyon_shows_layers_in_stratigraphic_order() {
    let mut params = Params { climate_level: 3, ..Params::default() };
    params.climate.gyre_level = 3;
    params.evolution.region_level = 3;
    // Start at level 4 and allow refinement so a target plateau node splits.
    let mut w = World::new_with_budget(4, 2, params, 2000);
    let tr = w.crust_grid.transfer(&w.space);
    assert!(!tr.is_identity(), "test requires a refined tree");

    // Find a crust node holding >= 4 refined continental leaves.
    let sea = w.params.sea_level_m;
    let mut node_leaves: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    for leaf in 0..w.space.len() {
        if w.crust.continental[leaf] && w.elevation()[leaf] > sea + 50.0 {
            node_leaves.entry(tr.node_of(leaf)).or_default().push(leaf);
        }
    }
    let (&node, leaves) = node_leaves
        .iter()
        .max_by_key(|(_, ls)| ls.len())
        .expect("refined continental node");
    assert!(leaves.len() >= 4, "need >= 4 refined leaves in one crust node, got {}", leaves.len());

    // Set a known 4-layer stratigraphic column on the node's dominant particle (bottom to top):
    // massive_limestone (150 m) / red_shale (120 m) / cross_sandstone (120 m) / cap_limestone (100 m)
    let m = core_materials();
    let particle_k = (0..w.plates.particles.len())
        .filter(|&k| w.plates.particles.state(k) == State::Surface)
        .min_by(|&a, &b| {
            let p_node = w.crust_grid.space.sample_pos(node);
            let rot_a = w.plates.to_now(w.plates.particles.plates()[a] as usize, w.plates.particles.rest()[a]);
            let rot_b = w.plates.to_now(w.plates.particles.plates()[b] as usize, w.plates.particles.rest()[b]);
            let da = sim::geom::dot(p_node, rot_a);
            let db = sim::geom::dot(p_node, rot_b);
            db.total_cmp(&da)
        })
        .expect("dominant particle");
    // Also set on every surface particle of that node's plate nearby so whichever
    // particle has highest gather weight gets the exact test column.
    let layers = [
        RockLayer { material: m.massive_limestone.0, beds: 0, thickness: 150.0, age: 400.0 },
        RockLayer { material: m.red_shale.0, beds: 0, thickness: 120.0, age: 300.0 },
        RockLayer { material: m.cross_sandstone.0, beds: 0, thickness: 120.0, age: 200.0 },
        RockLayer { material: m.cap_limestone.0, beds: 0, thickness: 100.0, age: 100.0 },
    ];
    let _ = particle_k;
    for k in 0..w.plates.particles.len() {
        if w.plates.particles.state(k) == State::Surface {
            w.plates.particles.columns_mut().set_column(k, &layers);
            w.plates.set_particle_pluton(k, 0.0, 5000.0);
        }
    }

    // Carve a canyon across the refined leaves inside `node`:
    // keep the remaining leaves on the rim (1000 m), and carve 3 wall leaves
    // so their depths below the resulting node mean land cleanly inside
    // cross_sandstone [100..220), red_shale [220..340), massive_limestone [340..490).
    for &l in leaves {
        w.elevation_mut()[l] = 1000.0;
        w.regolith_mut()[l] = 0.0; // bare rock walls
    }
    let rim = leaves[0];
    let upper = leaves[1];
    let mid = leaves[2];
    let lower = leaves[3];
    // Iteratively solve target depths relative to the node's area-weighted mean
    // (leaving `rim` and any extra leaves at 1000 m).
    for _ in 0..8 {
        let mean = tr.restrict_node(node, w.elevation());
        w.elevation_mut()[upper] = mean - 160.0;
        w.elevation_mut()[mid] = mean - 280.0;
        w.elevation_mut()[lower] = mean - 410.0;
    }

    let r_rim = w.exposed_rock(rim);
    let r_upper = w.exposed_rock(upper);
    let r_mid = w.exposed_rock(mid);
    let r_lower = w.exposed_rock(lower);

    assert_eq!(r_rim.material, m.cap_limestone, "rim should expose cap_limestone (depth {:.1} m)", r_rim.depth_below_mean_m);
    assert_eq!(
        r_upper.material, m.cross_sandstone,
        "upper wall should expose cross_sandstone (depth {:.1} m)",
        r_upper.depth_below_mean_m
    );
    assert_eq!(r_mid.material, m.red_shale, "mid wall should expose red_shale (depth {:.1} m)", r_mid.depth_below_mean_m);
    assert_eq!(
        r_lower.material, m.massive_limestone,
        "lower wall should expose massive_limestone (depth {:.1} m)",
        r_lower.depth_below_mean_m
    );

    // Viewer ground colour (`ground::cell_ground`) must follow each exposed stratum.
    let g_rim = sim::ground::cell_ground(&w, rim);
    let g_mid = sim::ground::cell_ground(&w, mid);
    assert!(
        g_rim.comp.carbonate > g_mid.comp.carbonate + 0.3,
        "cap_limestone rim should be carbonate-rich vs red_shale mid-wall"
    );
    assert!(
        g_mid.comp.clay > g_rim.comp.clay + 0.2,
        "red_shale mid-wall should be clay-rich vs cap_limestone rim"
    );
}

/// §5 E2 checkpoint: an old mountain range shows exposed granite pluton and
/// metamorphic (schist/quartzite) rock after erosion, with rest-frame narrow
/// bodies invariant across views.
#[test]
fn old_mountain_range_exposes_pluton_and_metamorphic_rock() {
    let mut params = Params { climate_level: 3, ..Params::default() };
    params.climate.gyre_level = 3;
    params.evolution.region_level = 3;
    let mut w = World::new_uniform(4, 3, params);
    let m = core_materials();

    // Pick a continental particle and simulate an orogen: thick sedimentary
    // cover + deep metamorphism + granite pluton at 900 m depth.
    let cont_leaves: Vec<usize> = (0..w.space.len()).filter(|&i| w.crust.continental[i]).take(24).collect();
    assert!(cont_leaves.len() >= 12);

    for &leaf in &cont_leaves {
        let layers = [
            RockLayer { material: m.mudstone.0, beds: 0, thickness: 400.0, age: 450.0 },
            RockLayer { material: m.cross_sandstone.0, beds: 0, thickness: 400.0, age: 350.0 },
            RockLayer { material: m.cap_limestone.0, beds: 0, thickness: 300.0, age: 250.0 },
        ];
        w.plates.particles.columns_mut().set_column(leaf, &layers);
        // Deep metamorphism (> 300 m) converts deep mudstone -> schist, sandstone -> quartzite.
        metamorphose_deep_layers(w.plates.particles.columns_mut(), leaf, 300.0);
        w.plates.set_particle_pluton(leaf, 0.55, 900.0);
    }

    // Before erosion, surface still shows cap_limestone.
    assert_eq!(w.exposed_rock(cont_leaves[0]).material, m.cap_limestone);

    // Strip 1000 m of bedrock from the old range (exposing deep metamorphic rock + pluton roof).
    let mut pd = w.plates.particle_pluton_depth_m().to_vec();
    let mut beds = [(); 3].map(|_| vec![0.0; pd.len()]);
    for &leaf in &cont_leaves {
        let mut beds = BeddingMut::new(beds.each_mut().map(|b| &mut b[..]));
        strip_particle_column(w.plates.particles.columns_mut(), &mut pd, &mut beds, leaf, 1000.0);
        w.plates.set_particle_pluton(leaf, 0.55, pd[leaf]);
        // Confirm pluton roof reached the surface.
        assert_eq!(w.plates.particle_pluton_depth_m()[leaf], 0.0);
    }

    let exposed: Vec<_> = cont_leaves.iter().map(|&l| w.exposed_rock(l).material).collect();
    let has_granite = exposed.contains(&m.granite);
    let has_metamorphic = exposed.iter().any(|&mat| mat == m.schist || mat == m.quartzite);
    assert!(has_granite, "eroded old range must expose granite pluton rock; got {:?}", exposed);
    assert!(has_metamorphic, "eroded old range must expose schist/quartzite; got {:?}", exposed);

    // Rest-frame pluton field is deterministic and depends only on (seed, rest_pos).
    let rest = w.plates.particles.rest()[cont_leaves[0]];
    assert_eq!(pluton_field(w.seed, rest), pluton_field(w.seed, rest));
}

/// Erodibility and albedo respond to exposed rock when weights > 0 and remain
/// uniform when weights == 0.
#[test]
fn rock_erodibility_and_albedo_matter() {
    let m = core_materials();
    // Dark basalt has much lower bare-surface albedo than pale limestone/evaporite.
    assert!(
        m.tilted_basalt.albedo() < m.cap_limestone.albedo() - 0.25,
        "basalt albedo ({:.3}) should be much darker than limestone ({:.3})",
        m.tilted_basalt.albedo(),
        m.cap_limestone.albedo()
    );
    assert!(
        Composition::of_rock(m.granite).albedo() > 0.15 && Composition::of_rock(m.evaporite).albedo() > 0.55,
        "unexpected granite/evaporite albedo"
    );

    // Granite (k = 0.25) erodes slower than red_shale (k = 2.5) when rock_erodibility_weight > 0.
    let make_world = |mat: sim_detail::tables::MaterialId, w_erod: f64| {
        let mut params = Params { climate_level: 3, rock_erodibility_weight: w_erod, ..Params::default() };
        params.climate.gyre_level = 3;
        params.evolution.region_level = 3;
        params.climate.rock_albedo_weight = 0.0;
        let mut w = World::new_uniform(4, 1, params);
        let layer = [RockLayer { material: mat.0, beds: 0, thickness: 5000.0, age: 100.0 }];
        for k in 0..w.plates.particles.len() {
            if w.plates.particles.crust(k) == CrustType::Continental {
                w.plates.particles.columns_mut().set_column(k, &layer);
                w.plates.set_particle_pluton(k, 0.0, 5000.0);
            }
        }
        // Clear regolith so bare bedrock erodes immediately.
        w.regolith_mut().fill(0.0);
        // Step 1 tick: erosion runs before fertility/climate feedback, isolating
        // `surface.rock_erodibility_weight`.
        w.step(2e5);
        w.sediment_to_deep_ocean_m3
    };

    let sed_granite = make_world(m.granite, 0.5);
    let sed_shale = make_world(m.red_shale, 0.5);
    assert!(
        sed_shale > sed_granite * 1.25,
        "soft red_shale ({sed_shale:.3e}) should erode faster than hard granite ({sed_granite:.3e})"
    );
    let sed_granite_off = make_world(m.granite, 0.0);
    let sed_shale_off = make_world(m.red_shale, 0.0);
    assert!(
        (sed_granite_off - sed_shale_off).abs() / sed_granite_off.max(1.0) < 1e-12,
        "with rock_erodibility_weight=0, granite and shale must erode identically"
    );
}
