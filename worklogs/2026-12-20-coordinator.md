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
