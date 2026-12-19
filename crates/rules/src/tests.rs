use super::*;

const SRC: &str = r#"
    rules.income = function(w) return 10 * w.biomass * math.log(1 + w.alive) end
    rules.bonus = function(m) if m.slug == "flight" then return 120 end return 50 end
    rules.cost.impact = function(a) return 40 * a.size_km / math.max(a.lead_myr, 1) end
    rules.cost.forbidden = function(a) return nil end
    rules.cost.ignite = function(a, w)
        if w.o2_bar < 0.15 then return nil, "needs oxygen >= 0.15 bar" end
        return 60
    end
    rules.pace = function(w, mode)
        if mode == "snowglobe" then return 5.0 end
        if w.alive == 0 then return 4.0 end
        return 2.0
    end
"#;

#[test]
fn prices_and_income_come_from_luau() {
    let r = Rules::from_source("test", SRC).unwrap();
    let w = World { biomass: 0.5, alive: 99.0, ..Default::default() };
    assert!((r.income(&w) - 5.0 * 100f64.ln()).abs() < 1e-9);
    assert_eq!(r.bonus(&Milestone { slug: "flight".into(), myr: 3.0 }), 120.0);
    assert_eq!(r.bonus(&Milestone { slug: "x".into(), myr: 3.0 }), 50.0);
    let a = Action { kind: "impact".into(), size_km: 10.0, ..Default::default() };
    assert_eq!(r.cost(&a, &w), CostResult::Allowed(400.0));
    assert_eq!(r.cost(&a, &w).cost(), Some(400.0));
    assert_eq!(r.cost(&a, &w).reason(), None);
    let early = Action { lead_myr: 4.0, ..a.clone() };
    assert_eq!(r.cost(&early, &w), CostResult::Allowed(100.0));
    let forb = r.cost(&Action { kind: "forbidden".into(), ..Default::default() }, &w);
    assert_eq!(forb, CostResult::Forbidden(None));
    assert_eq!(forb.cost(), None);
    assert_eq!(forb.reason(), None);
    assert_eq!(r.cost(&Action { kind: "unknown".into(), ..Default::default() }, &w), CostResult::Allowed(0.0));
    // A cost may depend on the world and explain why it refused.
    let fire = Action { kind: "ignite".into(), ..Default::default() };
    let denied = r.cost(&fire, &World { o2_bar: 0.05, ..w.clone() });
    assert_eq!(denied, CostResult::Forbidden(Some("needs oxygen >= 0.15 bar".into())));
    assert_eq!(denied.reason(), Some("needs oxygen >= 0.15 bar"));
    assert_eq!(r.cost(&fire, &World { o2_bar: 0.21, ..w.clone() }), CostResult::Allowed(60.0));
    // Pace follows mode and world state.
    assert_eq!(r.pace(&World::default(), "gameplay"), 4.0);
    assert_eq!(r.pace(&w, "gameplay"), 2.0);
    assert_eq!(r.pace(&w, "snowglobe"), 5.0);
    assert_eq!(r.runtime_error(), None);
}

#[test]
fn pace_clamps_and_shower_falls_back_deterministically() {
    let r = Rules::from_source(
        "pace_bounds",
        r#"
            rules.pace = function(w, mode)
                if mode == "slow" then return 0.0001 end
                if mode == "fast" then return 9999.0 end
                return 1.5
            end
        "#,
    )
    .unwrap();
    let w = World::default();
    assert_eq!(r.pace(&w, "slow"), 0.01);
    assert_eq!(r.pace(&w, "fast"), 100.0);
    assert_eq!(r.pace(&w, "gameplay"), 1.5);
    // No rules.shower defined: deterministic fallback of 7-10 drops.
    let a = r.shower(&w, 42);
    let b = r.shower(&w, 42);
    assert_eq!(a, b);
    assert!((7..=10).contains(&a.len()), "len {}", a.len());
    for d in &a {
        assert!(d.diameter_km >= 4.0 && d.diameter_km <= 18.0);
        assert!(d.spread_frac >= 0.0 && d.spread_frac <= 1.0);
    }
}

#[test]
fn underscore_files_load_before_other_scripts() {
    let dir = std::env::temp_dir().join(format!("planetsim_rules_order_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("_util.luau"), "rules.util = { factor = 7 }").unwrap();
    // Uppercase A sorts before '_' in ASCII, so explicit prefix ordering matters.
    std::fs::write(dir.join("A_first.luau"), "rules.income = function(w) return rules.util.factor * w.biomass end").unwrap();
    std::fs::write(dir.join("z_last.luau"), "rules.bonus = function(m) return rules.util.factor * 10 end").unwrap();
    let r = Rules::load(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(r.error, None);
    assert_eq!(r.income(&World { biomass: 3.0, ..Default::default() }), 21.0);
    assert_eq!(r.bonus(&Milestone::default()), 70.0);
}

/// The shipped rules (`rules/*.luau`) load, pay, and price fire by the
/// air.
#[test]
fn shipped_rules_load() {
    let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    assert_eq!(r.error, None);
    let lush = World { biomass: 1.0, land_biomass: 0.4, alive: 200.0, ways: 200.0, o2_bar: 0.21, fire: 0.4, ..Default::default() };
    let income = r.income(&lush);
    assert!(income > 400.0 && income < 800.0, "{income}");
    assert_eq!(r.bonus(&Milestone { slug: "wildfire".into(), myr: 1.0 }), 80.0);
    let fire = Action { kind: "ignite".into(), size_km: 500.0, strength: 1.0, ..Default::default() };
    assert_eq!(r.cost(&fire, &World { o2_bar: 0.1, ..lush.clone() }).cost(), None, "too little oxygen to burn");
    let c = r.cost(&fire, &lush).cost().unwrap();
    assert!(c > 20.0 && c < 100.0, "{c}");
    assert_eq!(r.runtime_error(), None);
}

/// The shipped `rules.traits` makes rows the sim accepts as they are:
/// adaptive, without hooks, and paying for themselves; the same seed
/// makes the same rows. Across seeds and climates.
#[test]
fn shipped_world_traits_pass_the_sim_checks() {
    use sim::traits::{LifeContext, TraitName, TraitRow, WorldAtBirth, authored, capabilities, check_generated, resolve};
    let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    assert_eq!(r.error, None);
    let mut made = 0;
    for seed in 0..40u64 {
        let ctx = LifeContext {
            seed,
            count: 16,
            generated_price: 0.15,
            world: WorldAtBirth { temperature_c: -10.0 + seed as f64, o2_bar: if seed % 3 == 0 { 0.0 } else { 0.21 }, co2_ppm: 280.0, land: 0.3, biosphere: if seed % 2 == 0 { "modern".into() } else { "primordial".into() } },
            traits: authored().iter().map(TraitName::of).collect(),
            capabilities: capabilities().to_vec(),
        };
        let rows: Vec<TraitRow> = r.generate("traits", &ctx, seed).unwrap().expect("rules.traits is defined");
        let again: Vec<TraitRow> = r.generate("traits", &ctx, seed).unwrap().unwrap();
        assert_eq!(format!("{rows:?}"), format!("{again:?}"), "seed {seed}: not deterministic");
        assert!(!rows.is_empty() && rows.len() <= 16, "seed {seed}: {} rows", rows.len());
        let mut known: Vec<String> = ctx.traits.iter().map(|t| t.slug.clone()).collect();
        for row in &rows {
            assert!(!known.contains(&row.slug), "seed {seed}: slug {} repeats", row.slug);
            known.push(row.slug.clone());
            let names: Vec<&str> = known.iter().map(|s| s.as_str()).collect();
            let mut spec = resolve(row, &names).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            let note = check_generated(&mut spec, 0.15).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            assert_eq!(note, None, "seed {seed}: the script should price its rows itself");
            made += 1;
        }
    }
    assert!(made > 400, "{made}");
    // Some of a world's traits are its own capabilities.
    let mut tags_made = std::collections::BTreeSet::new();
    let caps = (0..40u64).filter(|&seed| {
        let ctx = LifeContext { seed, count: 16, generated_price: 0.15, world: WorldAtBirth { temperature_c: 10.0, o2_bar: 0.21, co2_ppm: 280.0, land: 0.3, biosphere: "modern".into() }, traits: authored().iter().map(TraitName::of).collect(), capabilities: capabilities().to_vec() };
        let rows: Vec<TraitRow> = r.generate("traits", &ctx, seed).unwrap().unwrap();
        tags_made.extend(rows.iter().flat_map(|row| row.provides.clone()));
        rows.iter().any(|row| !row.provides.is_empty())
    }).count();
    assert!(caps >= 35, "{caps} of 40 worlds have a capability of their own");
    // rules/life.luau grows every capability of data/capabilities.toml.
    let tags: std::collections::BTreeSet<String> = capabilities().iter().map(|c| c.slug.clone()).collect();
    assert_eq!(tags_made, tags, "rules/life.luau left capabilities out");
    // Discoveries pay, a world's own traits more.
    let own = Discovery { slug: "w_x".into(), name: "x".into(), generated: true, myr: 1.0 };
    assert!(r.discovery(&own) > r.discovery(&Discovery { generated: false, ..own.clone() }));
}

/// rules.bodies makes plans and marks the sim accepts, the same way
/// twice, and plates draw with them.
#[test]
fn shipped_world_bodies_pass_the_sim_checks() {
    let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    assert_eq!(r.error, None);
    let mut plans = 0;
    for seed in 1..9u32 {
        let mut w = sim::World::new(3, seed, sim::Params::default());
        let rows: Vec<sim::traits::TraitRow> = r.generate("traits", &w.life_context(16), seed as u64).unwrap().unwrap();
        assert!(w.add_generated_traits(&rows).is_empty());
        let ctx = w.body_context(4);
        let b: sim::bodies::WorldBodies = r.generate("bodies", &ctx, seed as u64).unwrap().expect("rules.bodies is defined");
        let again: sim::bodies::WorldBodies = r.generate("bodies", &ctx, seed as u64).unwrap().unwrap();
        assert_eq!(format!("{b:?}"), format!("{again:?}"), "seed {seed}: not deterministic");
        let notes = w.add_bodies(b);
        assert!(notes.is_empty(), "seed {seed}: {notes:?}");
        assert!(!w.life.bodies.is_empty(), "seed {seed}: no plans");
        assert!(!w.life.body_marks.is_empty(), "seed {seed}: no marks for its own traits");
        plans += w.life.bodies.len();
        for _ in 0..10 {
            w.step(1e5);
        }
        for l in w.life.lineages.iter().take(4) {
            use sim_lore::PlateExt;
            assert_eq!(w.life.plate(l, 64).rgba.len(), 64 * 64 * 4);
        }
        let bytes = w.snapshot_bytes().unwrap();
        let back = sim::World::from_snapshot_bytes(&bytes).unwrap();
        assert_eq!(back.life.bodies, w.life.bodies, "saved with the world");
    }
    assert!(plans >= 24, "{plans}");
}

#[test]
fn a_broken_rule_is_an_error_not_a_crash() {
    assert!(Rules::from_source("bad", "rules.income = function(").is_err());
    let r = Rules::from_source("throws", "rules.income = function(w) error('boom') end").unwrap();
    assert_eq!(r.income(&World::default()), 0.0);
    let err = r.runtime_error().expect("runtime error should be recorded");
    assert!(err.contains("boom"), "{err}");
    assert!(r.take_runtime_error().is_some());
    assert_eq!(r.runtime_error(), None);
}

#[test]
fn credits_milestones_match_sim_milestones() {
    let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    assert_eq!(r.error, None);
    let bonuses: Table = r.rules().unwrap().get("bonuses").expect("rules.bonuses table");
    let valid: std::collections::BTreeSet<&str> =
        sim::milestones::milestones().iter().map(|m| m.key.as_str()).collect();
    let mut count = 0usize;
    for pair in bonuses.pairs::<String, f64>() {
        let (key, val) = pair.unwrap();
        assert!(valid.contains(key.as_str()), "rules/credits.luau milestone `{key}` missing from crates/sim/data/milestones.toml");
        assert!(val >= 0.0, "milestone `{key}` bonus must be non-negative");
        count += 1;
    }
    assert!(count > 0, "rules.bonuses should not be empty");
}

#[test]
fn bodies_frames_and_marks_match_sim_bodies() {
    let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    assert_eq!(r.error, None);
    let tables: Table = r.rules().unwrap().get("body_tables").expect("rules.body_tables");
    let nouns: Table = tables.get("nouns").expect("nouns");
    let valid_frames: std::collections::BTreeSet<&str> = sim::bodies::FRAMES.iter().map(|f| f.name).collect();
    let mut lua_frames = std::collections::BTreeSet::new();
    for pair in nouns.pairs::<String, String>() {
        let (frame, noun) = pair.unwrap();
        assert!(valid_frames.contains(frame.as_str()), "rules/bodies.luau noun for unknown frame `{frame}`");
        assert!(!noun.is_empty(), "empty noun for frame `{frame}`");
        lua_frames.insert(frame);
    }
    for frame in &valid_frames {
        assert!(lua_frames.contains(*frame), "sim::bodies::FRAMES entry `{frame}` missing from rules/bodies.luau nouns");
    }
    let valid_marks: std::collections::BTreeSet<&str> = sim::bodies::MARKS.iter().map(|(m, _)| *m).collect();
    for table_name in ["decorations", "uncanny"] {
        let by_kind: Table = tables.get(table_name).unwrap_or_else(|_| panic!("missing {table_name}"));
        for pair in by_kind.pairs::<String, Vec<String>>() {
            let (kind, marks) = pair.unwrap();
            assert!(!marks.is_empty(), "rules/bodies.luau {table_name}.{kind} is empty");
            for m in marks {
                assert!(
                    valid_marks.contains(m.as_str()),
                    "rules/bodies.luau {table_name}.{kind} mark `{m}` missing from sim::bodies::MARKS"
                );
            }
        }
    }
}

#[test]
fn actions_all_nine_evaluate_and_ignite_explains_refusal() {
    let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    assert_eq!(r.error, None);
    let costs: Table = r.rules().unwrap().get("cost").expect("rules.cost");
    let lush = World { biomass: 1.0, land_biomass: 0.4, alive: 200.0, ways: 200.0, o2_bar: 0.21, fire: 0.4, ..Default::default() };
    let actions = [
        Action { kind: "impact".into(), size_km: 10.0, strength: 0.0, lead_myr: 0.0 },
        Action { kind: "comet".into(), size_km: 10.0, strength: 0.0, lead_myr: 0.0 },
        Action { kind: "shower".into(), size_km: 500.0, strength: 0.0, lead_myr: 0.0 },
        Action { kind: "raise".into(), size_km: 500.0, strength: 1500.0, lead_myr: 0.0 },
        Action { kind: "lower".into(), size_km: 500.0, strength: -1500.0, lead_myr: 0.0 },
        Action { kind: "plume".into(), size_km: 0.0, strength: 1.5, lead_myr: 0.0 },
        Action { kind: "cull".into(), size_km: 500.0, strength: 0.5, lead_myr: 0.0 },
        Action { kind: "carry".into(), size_km: 0.0, strength: 0.0, lead_myr: 0.0 },
        Action { kind: "ignite".into(), size_km: 500.0, strength: 1.0, lead_myr: 0.0 },
    ];
    for a in &actions {
        assert!(costs.get::<Function>(a.kind.as_str()).is_ok(), "rules.cost.{} must be defined", a.kind);
        let res = r.cost(a, &lush);
        match res {
            CostResult::Allowed(c) => assert!(c > 0.0 && c.is_finite(), "{}: cost {c}", a.kind),
            CostResult::Forbidden(why) => panic!("{} unexpectedly forbidden on lush world: {why:?}", a.kind),
        }
    }
    let ignite = &actions[8];
    let denied = r.cost(ignite, &World { o2_bar: 0.05, ..lush });
    assert!(matches!(denied, CostResult::Forbidden(Some(ref s)) if !s.is_empty()), "expected reason, got {denied:?}");
    assert_eq!(r.runtime_error(), None);
}

#[test]
fn shipped_pace_covers_eras_and_modes() {
    let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    assert_eq!(r.error, None);
    let lifeless = World::default();
    let early = World { biomass: 0.2, alive: 5.0, ..Default::default() };
    let modern = World {
        biomass: 1.0,
        alive: 200.0,
        oxygenic_share: 0.5,
        multicellular_share: 0.5,
        land_share: 0.4,
        flight_share: 0.05,
        tool_user_share: 0.05,
        ..Default::default()
    };
    let (gl, ge, gm) = (r.pace(&lifeless, "gameplay"), r.pace(&early, "gameplay"), r.pace(&modern, "gameplay"));
    let (sl, se, sm) = (r.pace(&lifeless, "snowglobe"), r.pace(&early, "snowglobe"), r.pace(&modern, "snowglobe"));
    assert!((gl - 4.0).abs() < 1e-9, "lifeless gameplay pace {gl}");
    assert!((ge - 2.0).abs() < 1e-9, "early gameplay pace {ge}");
    let expected_modern = 2.0 * 0.5 * 0.5 * 0.5 * 0.7 * 0.3;
    assert!((gm - expected_modern).abs() < 1e-9, "modern gameplay pace {gm} vs {expected_modern}");
    assert!(gl > ge && ge > gm && gm > 0.01);
    assert!(sl > se && se > sm && sm > 0.01);
    assert!(sl > gl && se > ge && sm > gm, "snowglobe should run brisker than gameplay");
    assert_eq!(r.runtime_error(), None);
}

#[test]
fn shipped_shower_is_deterministic_and_valid() {
    let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    assert_eq!(r.error, None);
    assert!(r.rules().unwrap().get::<Function>("shower").is_ok(), "rules.shower must be defined");
    let w = World::default();
    for seed in 0..20u64 {
        let drops = r.shower(&w, seed);
        let again = r.shower(&w, seed);
        assert_eq!(drops, again, "seed {seed}: rules.shower must be deterministic");
        assert!((7..=10).contains(&drops.len()), "seed {seed}: {} drops", drops.len());
        for d in &drops {
            assert!(d.offset_s >= 0.0 && d.offset_s < 4.0, "offset_s {}", d.offset_s);
            assert!((0.0..=1.0).contains(&d.spread_frac), "spread_frac {}", d.spread_frac);
            assert!((0.0..=std::f32::consts::TAU + 1e-5).contains(&d.angle_rad), "angle_rad {}", d.angle_rad);
            assert!((4.0..=18.0).contains(&d.diameter_km), "diameter_km {}", d.diameter_km);
        }
    }
    assert_eq!(r.runtime_error(), None);
}

#[test]
fn shipped_world_traits_respect_generated_price() {
    use sim::traits::{LifeContext, TraitName, TraitRow, WorldAtBirth, authored, capabilities, check_generated, resolve};
    let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    assert_eq!(r.error, None);
    for price in [0.05, 0.15, 0.35, 0.60] {
        for seed in 0..8u64 {
            let ctx = LifeContext {
                seed,
                count: 16,
                generated_price: price,
                world: WorldAtBirth { temperature_c: 14.0, o2_bar: 0.21, co2_ppm: 280.0, land: 0.3, biosphere: "modern".into() },
                traits: authored().iter().map(TraitName::of).collect(),
                capabilities: capabilities().to_vec(),
            };
            let rows: Vec<TraitRow> = r.generate("traits", &ctx, seed).unwrap().unwrap();
            let mut known: Vec<String> = ctx.traits.iter().map(|t| t.slug.clone()).collect();
            for row in &rows {
                known.push(row.slug.clone());
                let names: Vec<&str> = known.iter().map(|s| s.as_str()).collect();
                let mut spec = resolve(row, &names).unwrap_or_else(|e| panic!("price {price} seed {seed}: {e}"));
                let note = check_generated(&mut spec, price).unwrap_or_else(|e| panic!("price {price} seed {seed}: {e}"));
                assert_eq!(note, None, "price {price} seed {seed}: unexpected repricing for {}", row.slug);
            }
        }
    }
}

#[test]
fn shipped_ui_specs_evaluate_and_deserialize() {
    #[derive(serde::Serialize)]
    struct InspectSpecies<'a> {
        name: &'a str,
        kind: &'a str,
        share_pct: f64,
        lineage_id: u32,
    }
    #[derive(serde::Serialize)]
    struct InspectCtx<'a> {
        lat_lon: &'a str,
        elevation_m: f64,
        is_land: bool,
        temp_c: f64,
        precip_m_yr: f64,
        ground: &'a str,
        fertility: f64,
        species: Vec<InspectSpecies<'a>>,
    }
    #[derive(serde::Serialize)]
    struct StatusCtx<'a> {
        where_text: &'a str,
        altitude_km: f64,
        layer: &'a str,
        tool: &'a str,
        cost: &'a str,
        paused: bool,
        mouselook: bool,
    }

    let r = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules"));
    assert_eq!(r.error, None);

    let inspect_ctx = InspectCtx {
        lat_lon: "12.0° N  34.0° E",
        elevation_m: 420.0,
        is_land: true,
        temp_c: 18.5,
        precip_m_yr: 1.25,
        ground: "loam soil",
        fertility: 0.72,
        species: vec![
            InspectSpecies { name: "reed-like grazers", kind: "land", share_pct: 64.0, lineage_id: 7 },
            InspectSpecies { name: "burrowing detritivores", kind: "land", share_pct: 36.0, lineage_id: 12 },
        ],
    };
    let inspect_spec = r.ui_panel("inspect", &inspect_ctx).expect("rules.ui.inspect returned None");
    assert_eq!(inspect_spec.title.as_deref(), Some("12.0° N  34.0° E"));
    assert!(!inspect_spec.nodes.is_empty());
    let has_button = inspect_spec.nodes.iter().any(|n| match n {
        UiNode::Col { children, .. } => children.iter().any(|c| matches!(c, UiNode::Button { action, .. } if action == "guide_lineage:7")),
        _ => false,
    });
    assert!(has_button, "expected species guide button in inspect spec: {inspect_spec:?}");
    assert!(inspect_spec.nodes.iter().any(|n| matches!(n, UiNode::Divider)));

    let status_ctx = StatusCtx {
        where_text: "12.0° N   34.0° E  420 m up",
        altitude_km: 1200.0,
        layer: "Terrain",
        tool: "raise",
        cost: "40 credits",
        paused: true,
        mouselook: false,
    };
    let status_spec = r.ui_panel("status", &status_ctx).expect("rules.ui.status returned None");
    assert_eq!(status_spec.nodes.len(), 1);
    let UiNode::Row { children, .. } = &status_spec.nodes[0] else {
        panic!("expected top-level Row in status spec: {status_spec:?}");
    };
    assert!(children.iter().any(|c| matches!(c, UiNode::Text { text, role: Some(UiRole::Warn), .. } if text == "PAUSED")));
    assert_eq!(r.runtime_error(), None);
}

#[test]
fn ui_panel_returns_none_and_records_errors_cleanly() {
    let r = Rules::from_source(
        "ui_err",
        r#"
            rules.ui.broken = function(ctx) error("ui boom") end
            rules.ui.bad_shape = function(ctx) return { nodes = { { kind = "unknown_widget" } } } end
            rules.ui.empty = function(ctx) return nil end
        "#,
    )
    .unwrap();
    let ctx = World::default();
    assert_eq!(r.ui_panel("missing", &ctx), None);
    assert_eq!(r.runtime_error(), None);
    assert_eq!(r.ui_panel("empty", &ctx), None);
    assert_eq!(r.runtime_error(), None);
    assert_eq!(r.ui_panel("broken", &ctx), None);
    assert!(r.take_runtime_error().is_some_and(|e| e.contains("ui boom")));
    assert_eq!(r.ui_panel("bad_shape", &ctx), None);
    assert!(r.take_runtime_error().is_some());
}

#[test]
fn layer1_hooks_register_and_queue_data_field_writes() {
    #[derive(serde::Serialize)]
    struct Ev {
        leaves: Vec<u32>,
        intensity: f64,
    }
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct MarkOut {
        kind: String,
        severity: f64,
    }

    let r = Rules::from_source(
        "l1_hooks",
        r#"
            rules.hook("core:looks.order_born", function(ctx)
                return { frost = 0.25 + 0.1 * ctx.random() }
            end)
            rules.hook("core:looks.role_weights", function(ctx)
                return { harvester = 1.0 }
            end)
            rules.hook("core:marks.from_event", function(ctx)
                ctx.fields:add("core:soil_organic", ctx.leaves, 2.5 * ctx.intensity)
                return { kind = "core:burn", severity = ctx.intensity }
            end)
        "#,
    )
    .unwrap();

    assert!(r.has_hook(HOOK_LOOKS_ORDER_BORN));
    assert!(r.has_hook(HOOK_LOOKS_ROLE_WEIGHTS));
    assert!(r.has_hook(HOOK_MARKS_FROM_EVENT));
    assert_eq!(
        r.hook_names(),
        vec![
            HOOK_LOOKS_ORDER_BORN.to_string(),
            HOOK_LOOKS_ROLE_WEIGHTS.to_string(),
            HOOK_MARKS_FROM_EVENT.to_string(),
        ]
    );

    let ev = Ev { leaves: vec![4, 9], intensity: 0.8 };
    let marks: Vec<MarkOut> = r.call_hook(HOOK_MARKS_FROM_EVENT, &ev, 42).unwrap();
    assert_eq!(marks, vec![MarkOut { kind: "core:burn".into(), severity: 0.8 }]);

    let writes = r.drain_field_writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].field, "core:soil_organic");
    assert_eq!(writes[0].op, FieldWriteOp::Add);
    assert_eq!(writes[0].writes, vec![(4, 2.0), (9, 2.0)]);
    assert_eq!(writes[0].periodic_hook, None);
    assert!(r.drain_field_writes().is_empty());

    // Periodic hook tags writes so the host spreads them as tendencies.
    let _: Vec<MarkOut> = r.call_periodic_hook(HOOK_MARKS_FROM_EVENT, "core:life", &ev, 42).unwrap();
    let pwrites = r.drain_field_writes();
    assert_eq!(pwrites.len(), 1);
    assert_eq!(pwrites[0].periodic_hook.as_deref(), Some("core:life"));
    assert_eq!(pwrites[0].to_deltas(&[0.0; 12]), vec![(4, 2.0), (9, 2.0)]);
}


