# 2026-12-13 frame-time (close-view frame time: measure and plan)

Branch `frame-time` from `0.2` at 1f910de. Brief: find clear wins for the
close-view frame time after step 0c (C5 bench, port-0c worklog "Merge
prep"). Mid-task the owner changed the scope: **plan, don't build** the
optimisations (and keep what was already built). Result:
`docs/frame-time-plan.md`. No optimisation is switched on in the normal
shader.

## What was done

- Seeded `target/build-local` from port-0c, copied the bench world.
- Bench tooling (`app/src/dev/bench/`): cuts `Ablate::NoWall`, `NoGround`,
  `NoLooks`, `NoHaze`; named-only `EXTRA_VIEWS` (land views with the vertex
  coast, each cut at 38 km and the lowest camera, `-ref` views taken after
  the patch is up). The default bench list is unchanged.
- Pricing prototypes as further bench-only switches (`Ablate::Exp*`):
  coast early stop (`coast_fbm_early`), local band (proxy), same-texel
  lookup path, wall skip, no coast noise, warp stand-in, bump-only wall.
  Built before the scope change; kept and committed as bench-only, per the
  owner. They are not finished optimisations (see the plan's "What is
  built").
- Three bench runs: `ft-base` (release, 26 views, 399 s hold), `ft-exp`
  and `ft-exp2` (fast, 25 and 19 views); one stock check `ft-stock` (fast,
  unmodified 0.2: changes stashed, rebuilt, run, restored). Raw lines in
  `out/bench.jsonl` (not committed), shots in `out/bench/shots/ft-*`.

## Measured

Tables are in `docs/frame-time-plan.md`. Headlines (4K, GPU opaque ms):

- land-lowest (patch up) 17.92: per-pixel coast 6.6, ground patterns 3.7,
  wall read 3.1, haze 1.5, looks 1.1, bump 0.9; flat 0.93.
- The coast band test is always true (0.735 > 0.5 of the code range), so
  every tile pixel runs the pixel coast. Its noise is ~3.9 ms, the cell
  lookup and surface ~2.3 ms (land-38km).
- Early stop + local band + warp stand-in: land-38km 17.20 → 13.38,
  land-lowest 18.82 → 14.30, coast-38km 17.22 → 12.70, globe 3.70 → 2.58;
  sea-lowest 17.10 → 10.54 (without the warp stand-in).
- Bump-only wall: −2.4 / −3.2 ms, but brings back cliff streaks.
- Same-texel path and wall skip: no gain.
- The patch being up adds ~4–5 ms to the same view (not split).

`ft-exp2`: the window was minimised and resized during the run (rows with
window 0x0, then 3840x2089); those 0x0 rows (land-lowest-vertex,
land-lowest-no-wall, land-38km-ref) are discarded.

## Glitch the owner saw

A window from this session's fast pricing run showed, at the lowest
camera over the rugged site, mountains ending in a vertical wall and a
flat sea-coloured surface with straight ruled edges. Reproduced on stock
0.2 (`ft-stock-land-lowest.png`, `PLANETSIM_RUN="frame-time stock 0.2
glitch check"`): it shows when the bench goes straight from the globe to
the lowest camera, before the focus patch arrives. Not caused by this
work; probably tiles missing near the camera. Not fixed (noted in the
plan). The floating fauna glyphs: not looked at (owner: camera angle).

## Checks

- App tests (`cargo test --profile fast -p app --features dev`): 78 pass,
  including the shader validation of every `Ablate` variant.
- `cargo lint`: passes; the same 17 warnings as before (sim 8 + 2 tests,
  examples 3, app 4), none in the bench code.
- `PLANETSIM_DEMO=1` through `cargo fast`: exits 0.
- `scripts/docs.ps1 -NoApi`: builds.
- No sim change, so `ftest-all` was not run.
- Test windows: all runs named with `PLANETSIM_RUN` (`frame-time bench`,
  `frame-time pricing`, `frame-time pricing 2`, `frame-time stock 0.2
  glitch check`, `frame-time demo check`); none open now.

## Decisions for review

- **Scope:** plan only, per the owner; the prototypes stay bench-only.
  Reverse: move `coast_fbm_early` into the normal path (plan item 1).
- **Bench additions kept** (`Ablate` cuts and `Exp*` switches, named-only
  views): they price the plan's items and are what its checks use. They
  recompile only the bench's shader variants. Reverse: drop the `Exp*`
  variants and their views once the plan's items are built.
- **Recommended order:** coast early stop + baked warp (with twins), local
  band, one colour read on walls; cell blending per frame goes with H1.
  Bump-only walls only as a knob (look change).
