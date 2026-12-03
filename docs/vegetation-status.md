# Vegetation: status (2026-12-03)

Branch `vegetation`, from master 16c6cb0. Plan: `docs/procedural-vegetation.md`
(its "Status (2026-12-03)" section has the design notes and the renderer
hookup). Sim crate only; no `app/` file changed.

## Done: Part A

| Step | What | Commit |
|---|---|---|
| A1 | `Look` (size, texture, shape, colour, habit words) stored per lineage; field guide reads it; text byte-identical | 0d028f0 |
| A1b | The epithet wins its group; the Latin diagnosis uses the look's words (guide text changes on purpose) | 6931da1 |
| A2–A4 | `data/habitus.toml`, `stand.rs` (habitus, stand-formers, stands per region), `stand_cells`, `Habitus::to_gpu`, `cargo ex stands` | e84528d |
| docs | This file and the plan's status section | (next commit) |

All commits were signed normally; nothing is left staged.

## Tests

- `cargo ftest`: all pass (lib 60, adjectives 5, determinism 3, ground 2,
  habitus 3, patch 13, player_hand 5, predictable_plates 1 (skipped by its
  gate), rocks 2, shocks 2, snapshot 3).
- New: `look::tests::look_is_stable_and_harmless` (cache = fresh draw,
  unchanged survivors keep their look, the guide uses the look's words and
  the epithet's, world bytes unchanged);
  `stand::tests::words_shape_the_habitus` (ruber red, caeruleus blue,
  conicus vs discoideus crowns, layers, movers/fliers/eaters/sea excluded);
  `stand::tests::stands_follow_climate` (forest when wet, warm and wooded;
  none in desert, cold or ice; grassland, savanna, bare, sea; wood-eater
  gaps); `stand::tests::world_stands_are_deterministic_and_plausible`
  (repeatable, harmless, and with trees planted everywhere: forest in every
  wet warm region and never in deserts or on ice);
  `tests/habitus.rs` (parses, only lexicon words, every lexicon group has a
  rule, every lexicon word covered, every word the namer emits over 4000
  random lineages covered).
- `cargo lint`: no warnings in the new or changed code (the remaining
  warnings are pre-existing, in other files).

## Left

- **Part B (globe shader)**: two-layer stand texture, stochastic ecotones,
  LOD; needs the hookup in the plan's status section (prep.rs `Looks` +
  `stands`, habitus buffer, 10th cell word, colours in `plant_colours`).
  Owned by the planetsim-24 session (`globe.wgsl`, `prep.rs`).
- **Part C (focus patch)**: wetness, tree line, slope, stand choice;
  needs a second canopy lineage per region (not computed yet).
- **B3 swatch / contact sheet image**: `cargo ex stands` prints text only.
- **Parts D, E**: as planned, after B and C.

## For the owner

- Colour follows the colour word, so many grasslands are red, blue or
  purple. Check `cargo ex stands -- 4 1 30` and decide whether producers'
  colour words should lean greener (a weight in `names.rs`).
- Guide text changed where the epithet is a look word, and all Latin
  diagnoses now agree with the English description.
- Pre-existing, not fixed: the guide's article before multi-word size
  glosses reads "An of middle size spire" (`fieldguide.rs`,
  `guide_appearance`).
