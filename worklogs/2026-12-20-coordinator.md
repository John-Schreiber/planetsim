# Coordinator, 2026-12-20

## Step-timing test (`sim --test pulse`)

Run in turn under a queue hold, 3 times each, planetsim closed. The limit is
a 99th percentile step of at most 1.5 times the median.

| Code | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| `728007f` (before the ground merge) | pass | pass | pass |
| `topo-map` `877f01f` (ground merge and contours) | 1.99, fail | pass | pass |

- `topo-map` failed every time on 2026-12-19 (1.52 to 1.65) and passed 2 of 3
  today, with the same code. The PC restarted in between. So the test depends
  on the state of the machine.
- The full `ftest-all` on `ground-faults`, which has the ground merge, passed.
- Not proven: that the ground merge adds nothing. Three runs each are too few
  to rule out a small effect, and other programs were using 17 to 62 % of the
  CPU just before the runs. A passing run doesn't print its ratio.
- `pulse.toml` is unchanged.

## Other

- `topo-map` merged (4afd68d), on the owner's word.
- D: wasn't mounted after the restart. `Mount-DiskImage` was refused even as
  administrator; `diskpart` (`select vdisk`, `attach vdisk`) was the suggested
  next step, and D: was back after it. Cause unknown.

## Decisions for review

- None open. `ground-faults` (3f8d1b5) fixes the crease and makes small relief
  12 to 22 % gentler at the mesh's limit; merged on the owner's word. To
  reverse: `HEIGHT_CREST_SPACINGS = 0` in `crates/sim-detail/src/height.rs`.

## Later on 2026-12-20 (into 12-21): rock layers, cleanup, plants

Merged to master, in order: patchy rock edges at half contrast (owner's
choice); rock columns lose their base with the crust's root and no films
(land biomass checked on six seeds to 500 Myr: 0.54 -> 0.49, three seeds
down and three up, not significant); young beds flat on tilted rock (world
hash unchanged); each layer records rhythm, oxidation, ash and pauses (world
hash unchanged with the values left out of the save); the deterministic exp
in those bed functions; cleanups 1, 3, 2, 5 and 9 (patch out of viewer and
sim, shader position names, step split, planet radius from the sim); the
plants plan (owner approved with defaults); plants step 1 and the
feel-alive pass.

Owner decisions today: half-strength rock edges; plausibly physical layers,
not a matching score; folds later (after tilt and strike); beds from how a
layer was laid down; grain source after that; erosion by rock hardness;
order: bands, cleanup, plants, rock hardness, G2 (glacial and river
erosion), rock faces and erratics, then wetlands; bands paused for the
cleanup; plants plan approved; "merge it and keep going" for plants.

Open, not merged:
- `rock-colour-bands`: bands reach the shader but are too faint; plan for
  the next try in its worklog and the roadmap.
- `plants-ground`: fuller tufts break the tuft triangle-cap test; plant
  muting overshot (dark, dead-looking); the baked litter ground does not
  show. A fix agent is running on that branch. Its two fixes (no reshuffle
  at the 2 km anchor jump; fauna and flow no longer upload empty meshes)
  are sound.

Notes for whoever picks this up:
- Run all sim tests without stopping with
  `cargo-queue.ps1 test --profile fast --workspace --exclude app --no-fail-fast`
  (`ftest-all -- --no-fail-fast` passes the flag to the test binaries).
- Bench pictures vary run to run at globe (up to ~250k pixels) and
  orbit-150km (~8k); ground views are identical. Render master twice before
  calling a difference real.
- Bench views often land on snow, coast or plants: pick spots from sim data.
- Agents overran the 25-call budget on look jobs and twice reported without
  looking at their pictures: look at every sheet before reporting.
