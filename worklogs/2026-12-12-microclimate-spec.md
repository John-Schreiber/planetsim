# Worklog: microclimate-spec, 2026-12-12

Branch `microclimate-spec` from `0.2` (afbd3a0). Build-free: no cargo, no
app. Task: the microclimate spec (layer 1 step 3), and folding band 1
§7's twelve accepted changes into the band 0 spec. Interrupted once by a
usage limit before the first commit; resumed from the coordinator's note.

## Done

- `docs/microclimate-spec.md` (Plans, after the marks spec): scale gap,
  three rules (relative to the leaf, fixed physical scales,
  climatological vs shown), outputs and strata, inputs; terrain inputs
  at fixed scales; twelve terms (lapse, insolation and horizons, diurnal
  and seasonal cycle, pooling and thermal belt, frost and growing season,
  wind exposure and foehn, fog, snow, moisture, spray, canopy floor,
  modifiers), each with inputs, model, stored/derived, cost, continuity,
  determinism; time (presentation time vs the `DayNight` view clock);
  continuity across bands and the aggregate µ for band 4+; determinism;
  cost; data; Rust/TOML/Luau; what it forces on 0c/0d/0e and life
  placement; 20 decisions, 5 open questions.
- `crates/sim/data/microclimate.toml` (DRAFT, read by no code): every
  constant with its Earth source; `[[modifier]]` and `[[life_response]]`
  rows for mods.
- `detail.toml`: `[snow]` moved to `microclimate.toml` (one source).
- `weather.toml`: rain and snow rows read µ's `snow_fraction` instead of a
  copy of the 1.0 °C rain–snow threshold.
- `bands.toml`: anchor `bands` around the band rows.
- `docs/band0-spec.md`: band 1 §7's changes 1–12 applied and marked;
  §2.4 includes `marks.toml`'s kinds; §2.6 and §3.5 point to the
  microclimate spec; §4.3 includes `bands.toml`.
- `docs/band1-spec.md`: §7 notes the changes are applied; §2.6, §6 and
  §7's table point to `microclimate.toml`.
- `docs/data-schemas.md`: a `microclimate.toml` row; `SUMMARY.md` entry.
- Checked: `pwsh -File scripts/docs.ps1 -NoApi` clean; the includes render
  (checked in the built HTML); all edited TOML parses (Python `tomllib`).

## Measured (estimates, no runs)

- Per 150 m context tile: horizon march ~110k height evaluations
  (~17 MFLOP), other terrain inputs ~5 MFLOP, climatology ~1.6 MFLOP;
  upload ~57 KB. ~200 context tiles in view: ~11 MB GPU, 2–4 s of worker
  time at start-up on 8 workers.
- Linear-model seam between neighbouring context tiles: < ~0.01 K for a
  2 K change across a ≥ 1 km leaf.

## Found (one source of truth)

- `weather.toml` copied the rain–snow threshold (fixed: `snow_fraction`).
- `detail.toml` `[snow]` vs the proposed `microclimate.toml` (moved).
- `app/src/input/camera.rs` `DayNight::default()` holds
  `obliquity_deg: 23.44`; overwritten from `planet.obliquity` at load
  (`render/globe.rs`), so only a start value. Should read the knob's
  default once P2 lands.
- `docs/growth-directions.md` §8's scale-ladder table overlaps
  `bands.toml` (scales, made by); it is mostly prose, left alone; it
  could include the `bands` anchor when next edited.

## Decisions for review

All twenty are in [microclimate-spec §12](../docs/microclimate-spec.md#12-decisions-for-review)
with how to reverse each. The ones most worth the owner's eye:
1. µ is stateless; only the app's view clock and caches hold state.
   *Reverse:* store snowpack or soil moisture per leaf.
2. Climatological outputs (placement) vs shown outputs (season, hour):
   toggling the season never moves a plant. *Reverse:* let placement
   read the season.
4. The climatology is computed once per context tile in Rust and
   uploaded; the GPU only does the "now" layer. *Reverse:* GPU compute
   with a readback.
6. No coastal temperature term in µ (continentality is the climate's).
   *Reverse:* add a coastal pull with an "unresolved" weight.
9. One rain–snow partition in `sim-core` for the cryosphere and µ;
   `microclimate.toml` stays in `crates/sim/data`. *Reverse:* separate
   thresholds with a checker test.
10. The view clock is the existing `DayNight`; the season setting is a
    mode of it, default "median". *Reverse:* a separate band 0 clock.
15–16. Dry lapse from g/c_p; diurnal range ∝ √(day length) (a physical
    guess). *Reverse:* fixed knobs.

Also on this branch: band 0's §4.3 table became an include (anchor
`bands` added to `bands.toml`); band 0 §2.6 is now a pointer, so the µ
output list has one description (the microclimate spec §1.3) until Rust
declares the outputs.

## Open

- Open questions 1–5 in the spec (sub-leaf feedback to the sim, order
  tolerances as statistics, `precipitation_phase` in 0c, constants for
  weird worlds, night) go to the roadmap when merged.
- New field asked of 0c: `core:precipitation_phase` (derived). Render
  fields `core:snow_cover`, `core:treeline_share` (app readers, L1).
- Roadmap row for step 1 should gain "microclimate spec done" at merge
  (not edited here: the merging session owns the roadmap).
