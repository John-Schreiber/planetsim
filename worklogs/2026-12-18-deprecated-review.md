# Worklog 2026-12-18: deprecated-review

Docs only, no cargo. Read all 22 deprecated docs plus the old roadmap in
full; live docs roadmap, replan, growth-directions, port-plan-0d0e,
layer1-plan, life-roles-spec, frame-time-plan in full or in the relevant
parts; band0/band1/marks/microclimate/pace specs skimmed or grepped.
Checked claims by search against master 0d055be. Wrote
`docs/deprecated-review.md`, added it under Plans in `docs/SUMMARY.md`;
`scripts/docs.ps1 -NoApi` builds clean.

## Open
- CO2 freeze-out cause is inference. `World::coast` serde-skip not checked.
- `wip-docs-2026-12-18` branch not inspected.
- The review's roadmap edits are proposals; `roadmap.md` was not edited.

## Decisions for review
- Put the review under Plans, not Deprecated (as asked). Reverse: move the line in SUMMARY.md.
- Proposed default for the mesher: plain blueprint in `sim-detail`, filled by `sim-lore`. Reverse: pick another crate before step 8.
- Linked deprecated files at file level, not by anchor, to avoid broken anchors.
