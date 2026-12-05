# 2026-12-05, branch early-earth

Task: a plan for the formation of the early crust, air and oceans from a
cooling world, and the dawn of life (owner). Plan only, no code.

## What I did

- Surveyed world creation (`world.rs` `noise_fields`/`assemble`),
  `tectonics.rs` (vigor, regimes), `geochem.rs` and `World::carbon_cycle`,
  `World::evolve` (O2 and CH4), `climate.rs` (forcing, OLR), `impacts.rs`,
  `scenario.rs`, `evolution.rs` (`seed`), `biospheres.toml`,
  `milestones.toml`, `knobs.rs`, scenarios `earth-primordial` and
  `generated-*`, docs biospheres, procedural-evolution, rock-to-ground,
  DESIGN (biochemistry limits, life→geology, predictable continents).
- Wrote `docs/early-earth.md` (in SUMMARY under Plans) and DESIGN item 34.
- Docs build: `pwsh -File scripts/docs.ps1 -NoApi` passes.
- Commits: 8ea7c6f (plan + SUMMARY), 253f862 (DESIGN item 34), and this
  worklog.

## Sources read

Literature cited in the doc's References. Checked on the web this
session: Moody et al. 2024 (LUCA ~4.2 Ga), Poulton et al. 2021 (GOE 2.43,
permanent 2.22 Ga), Eulenfeld & Heubeck 2023 (~13 h day at 3.2 Ga),
Krissansen-Totton et al. 2018 (temperate Archean, pH 6.6→7.0), Dong et
al. 2021 (early ocean up to ~2× today), Arney et al. 2016 / Trainer et al.
2006 (haze at CH4:CO2 ~0.1). The rest from standard reviews (Zahnle et al.
2010, Catling & Zahnle 2020, Lyons et al. 2014, Cawood et al. 2018).

## Findings worth knowing

- The carbon and water cycles calibrate on the assumption that the
  starting world is in balance (`weathering_ref`, `co2_ref`,
  `activity_ref`); an early world is not. Phase 1 of the plan replaces it.
- CH4 relaxes to a target in `World::evolve`: a set point (7a audit).
- `mantle_vigor` decays from world creation, not planet age; `epoch_ma`
  is a label only.
- There is no origin of life: a lifeless world stays lifeless.

## Open

- Owner review of the plan and its nine open questions.
- `docs/timescales.md` (branch timescales) should confirm the four pace
  assumptions in section 4.

## Decisions for review

- Magma ocean as a 0-D box model that hands over to the mesh, not on the
  mesh. Why: cheap, its detail can't last. Reverse: plan phase 2 on mesh.
- Lid regime (stagnant/heat-pipe, episodic, plates) set by mantle
  temperature alone, to keep continents predictable. Reverse: let water
  or crust state decide, and drop the forecast rule for the Hadean.
- Life starts by an origin hazard per region, Earth default ~150 Myr mean
  wait; more than one origin allowed; player can't place life.
  Reverse: knobs `life.origin_rate`, or a panspermia action.
- `generated-lifeless` would set `life.origin_rate = 0` to stay sterile.
- `planet.solar_constant` becomes today's value; luminosity follows
  planet age (Gough 1981); `earth-primordial` drops its override.
- Box model, stocks and origin rate in Rust (determinism, DetMath);
  tables (radiogenic isotopes, origin settings) in TOML; frozen accidents
  of first life in `rules/life.luau`.
- Planet milestones pay credits so a lifeless opening isn't income-free.
- DESIGN item number 34 (skipping 33 in case timescales takes it).
