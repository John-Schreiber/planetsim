# Worklog 2026-12-18: deprecated-review

Docs only, no cargo. Wrote `docs/deprecated-review.md`, linked under Plans
in `docs/SUMMARY.md`; `scripts/docs.ps1 -NoApi` builds clean.

## Coverage (honest)
The first pass (commit f1c3cd9) claimed all 23 deprecated files read in
full. That could not be verified after a context reset, and the token use
looked too low. Second pass: all 23 files re-read whole.
Live docs: `roadmap.md`, master's "Next steps" (f9a2579),
`replan-human-scale.md`, CLAUDE.md, write-docs skill read in full.
`growth-directions`, `port-plan-0d0e`, `layer1-plan`, `life-roles-spec`,
`frame-time-plan`, `sim-space` read in the parts cited. Band0, band1,
marks, microclimate, pace specs, DESIGN.md, port-plan-0c only skimmed or
grepped.

## What changed in the second pass
- CH4 as a stock is built (`world/mod.rs:673-676`); evidence table for all
  early-earth phase 0-1 pieces with file:line.
- Rock-dependent erodibility is done (`world/mod.rs:915-917`); rock CO2
  weathering is the missing one.
- `plate.rs` is in `crates/sim-lore/src/`; paths rechecked.
- Per-file items with class, step and evidence; old roadmap packages G3-G5,
  S2-S6, U1-U3, R1 and open decisions tabled (the "nothing else" was wrong).
- Cadence: G1 replaced the flow behind the cryosphere cadence comment;
  figures from the G1 worklog (12.37 ms of 141.9 ms); G2 solves ice twice.
- Sampled-grid and one-world sections, including regular-grid candidates in
  code and patch dependents beyond layer1-plan step 9.
- Aurora checked against `atmosphere.wgsl` and the floating origin.
- Steps named by name; aurora is now "Use now".

## Open
- CO2 freeze-out cause is inference. `World::coast` serde-skip not checked.
- `wip-docs-2026-12-18` branch not inspected.
- Cadence-2 drift not run. Backslash mode toggle not found. Whether
  `plant_colours` reads the habitus not confirmed.
- Roadmap edits are proposals; `roadmap.md` was not edited.
- Branch is based on master 0d055be; master is now f9a2579 (read via git show).

## Decisions for review
- Review sits under Plans, not Deprecated. Reverse: move the line in SUMMARY.md.
- Default for the mesher: plain blueprint in `sim-detail`, filled by `sim-lore`.
  Reverse: pick another crate before the 3D producers step.
- Aurora knobs as app settings, not sim knobs (sim knobs are saved in snapshots).
  Reverse: add `star.*`/`planet.magnetic_*` knobs when the field becomes a stock.
- Linked deprecated files at file level, not by anchor, to avoid broken anchors.
