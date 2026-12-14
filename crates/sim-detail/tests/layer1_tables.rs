//! Tests for Layer 1 table loaders, materials handle interning, and the
//! placeholder scene adapter (`docs/layer1-plan.md` §2 Steps 1a–1c).

use sim_detail::scene::{CORE_SCENE_IDS, InputSource, PartialSimInputs, PlaceholderAdapter, ScenesTable};
use sim_detail::tables::materials::REQUIRED_CORE_MATERIALS;
use sim_detail::tables::{Layer1Tables, MaterialId, ValidationContext, marks_vocab_markdown};

#[test]
fn all_layer1_tables_load_and_validate() {
    let tables = Layer1Tables::load_in(sim_core::data::roots()).expect("all 10 Layer 1 tables load");
    let issues = tables.validate(&ValidationContext::default());
    assert!(issues.is_empty(), "unexpected validation issues: {issues:#?}");

    // Every required core rock material resolves to an interned handle in materials.toml.
    for id in REQUIRED_CORE_MATERIALS {
        let h = MaterialId::of(id);
        let row = tables.materials.get(h);
        assert_eq!(row.id, id);
        assert_eq!(h.label(), row.label);
        assert!(row.permeability.is_some_and(|p| (0.0..=1.0).contains(&p)));
    }

    // Materials are sorted deterministically by ns:id.
    for win in tables.materials.rows.windows(2) {
        assert!(win[0].id < win[1].id, "materials not sorted: {} >= {}", win[0].id, win[1].id);
    }

    // Marks vocab markdown lists core and generic features.
    let md = marks_vocab_markdown();
    assert!(md.contains("`crater_bowl`"));
    assert!(md.contains("`fill`"));
}

#[test]
fn scenes_load_and_placeholder_adapter_tracks_provenance() {
    let tables = Layer1Tables::load_in(sim_core::data::roots()).expect("tables load");
    let scenes = ScenesTable::load_in(sim_core::data::roots()).expect("scenes.toml loads");
    assert_eq!(scenes.scenes.len(), CORE_SCENE_IDS.len());

    let mut issues = Vec::new();
    scenes.validate_against(&tables.bands, &tables.materials, &tables.roles, &tables.marks, &tables.weather, &mut issues);
    assert!(issues.is_empty(), "scene validation issues: {issues:#?}");

    let adapter = PlaceholderAdapter::new(&scenes);
    let partial = PartialSimInputs {
        elevation_m: Some(1500.0),
        temperature_c: Some(-2.0),
        ice_m: Some(40.0),
        ..PartialSimInputs::default()
    };
    let resolved = adapter.resolve(&partial, None);
    assert_eq!(resolved.preset_id, "core:glacier_front");
    assert_eq!(resolved.real_count(), 3);
    assert_eq!(resolved.sources.get("ice_m"), Some(&InputSource::Real));
    assert_eq!(
        resolved.sources.get("top_material"),
        Some(&InputSource::Placeholder("core:glacier_front".to_string()))
    );
    assert!(resolved.overlay_summary().contains("3/"));
}
