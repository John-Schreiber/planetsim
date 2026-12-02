# Overnight work, 2026-12-02 (planetsim-24)

Work on branch `interact`, one commit per item. Batches go to master by
fast-forward when they are green.

## 1. Impacts hit life directly: done

Big strikes now kill life outright, in `Evolution::impact`, called where
craters are dug. Before this, an impact's only toll on life was its effect
on the 100 kyr climate, which is (correctly) nearly nothing.

- **Near the strike:** 98 % of life dies out to 4 crater radii (fireball,
  ejecta blanket), tapering to the edge.
- **Worldwide:** the die-off grows with impact energy,
  `1 − exp(−(D / 12 km)³)`: about 7 % for a 5 km body, 44 % for a 10 km
  (Chicxulub-class) one, near-total above 30 km.
- **Who survives:** vent chemotrophs are 90 % spared and single-celled life
  60 %; complex life takes the full hit.
- **Event log:** strikes that cost at least 10 % of all life are logged
  ("a 23 km asteroid struck: 60 % of all life lost"). A large enough loss
  ends the era through the existing mass-extinction rule.
- **Knobs:** `life.impact_local_kill`, `life.impact_local_radii`,
  `life.impact_extinction_size`, `life.impact_vent_survival`,
  `life.impact_microbe_survival`. Snapshot `FORMAT` is now 10, so older saves
  won't load.
- **Tests:** `tests/shocks.rs` checks that a 50 km strike leaves less than
  5 % of complex life while microbes ride it out, that a 5 km strike costs
  less than 15 %, and that ground zero is emptied. The climate shock bounds
  still hold.

Check run: `life` example, level 5, seed 1, 400 Myr, default bombardment
(0.1 bodies ≥ 5 km per Myr):

| | mass extinctions | biomass at 400 Myr | land | O2 bar |
|---|---|---|---|---|
| with impact kills | 2 (67 and 130 Myr) | 0.84 | 0.35 | 0.25 |
| without | 0 | 0.86 | 0.40 | 0.27 |

Life recovers each time, and two mass extinctions in 400 Myr is close to
Earth's rate (five big ones in 540 Myr).

## 2. Thermostat audit: findings, no change kept

I looked for "relax toward a computed target" rules in `world.rs`,
`geochem.rs`, `climate.rs` and `evolution.rs`:

| Rule | Verdict |
|---|---|
| Carbon cycle | Fixed earlier (stock and fluxes, 53e0e3e). |
| Sea level | A solve from the conserved ocean water stock. Physical. |
| Isostasy | Relaxes on the mantle's viscous timescale. Physical. |
| Climate precipitation and SST "relaxation" | Damping within the climate iteration, not set points. |
| CH4 | Set to balance each update. Right at 100 kyr steps (methane lives about 10 years). |
| **O2** | The one candidate; see below. |

O2 relaxes toward `o2_bar_per_biomass × oxygenic + o2_per_coal × coal`
with a fixed 4 Myr residence. That is mathematically a stock with a
constant-rate sink, so it can't blow up the way the old carbon rule did. What
isn't endogenous is the sink: it ignores the planet. I tried making it physical,
with half from reduced volcanic gases (following outgassing) and half from
oxidative weathering of exposed reduced rock (following erosion: runoff and
relief), calibrated so the starting planet behaves as before.

It works mechanically, but the starting planet is a poor reference: its
mountains roughly double in height over the first few hundred Myr (peak
relief 2.5 → 4.9 km), so erosion rises and O2 settles about 30 % lower
(0.25 → 0.17 bar at 400 Myr, seed 1, level 5). Keeping it means choosing a
reference state and retuning O2, which is a calibration decision, so I
reverted it. **For you:** should O2's sinks follow volcanism and erosion?
If yes, against what reference: Earth today, or a planet averaged over its
first 100–200 Myr? The change itself is small, about 40 lines.

## 4. Earth-today drift: measured and largely explained (no retuning)

I built the scenario with the repo's own pipeline (`earth_import`: ETOPO
2022 at 1/12°, PB2002 plates, level 6) into the worktree's gitignored
`data/` and `scenarios/`, then ran `scenario load`:

| run | settle (100 kyr) | later | sea level at settle |
|---|---|---|---|
| as built (no life, bare land albedo 0.36) | 11.85 → 8.91 °C | 7.93 °C at 5 Myr, CO2 466 ppm, sea −138 m | −66.6 m |
| (a) bare land at vegetated albedo 0.30 | **15.26** → 14.74 °C | 12.98 °C at 1 Myr | −66.6 m |
| (b) modern biosphere at start | 11.85 → 9.93 °C | 9.84 °C at 1 Myr | −66.6 m |

Findings:

1. **Most of the cold is the missing plants.** The scenario is lifeless, so
   its continents have bare-rock albedo. Given vegetated albedo it starts at
   15.3 °C, about Earth's real value. Run (b) grows plants only after the
   first climate update, so it starts as cold as the bare planet.
2. **The −66.6 m settling drop is not ice.** It is identical at 9 °C and
   15 °C, so it comes from isostatic settling of the basins (elevation moves
   290 m RMS during settling), not from growing ice sheets.
3. **A slower cooling remains:** about −1.8 °C per Myr in run (a), with peaks
   eroding (5489 → 5186 m). That is the part left for calibration.
4. The new carbon cycle behaves as intended here: CO2 rises as the planet
   cools (weathering slows), with no spikes.

**For you:** should the Earth-today scenario start vegetated (a
present-day biosphere, or at least vegetated albedo on land), and should
settling keep sea level fixed by adjusting ocean volume? Both are
scenario-definition choices, so I left them alone.

## Commits are waiting on 1Password

Commits are signed through 1Password's SSH agent (`op-ssh-sign`), and it
refused while you were away ("failed to fill whole buffer"). I didn't bypass
signing. Item 1 is staged in the `interact` worktree; once 1Password is
unlocked, commit it with the message in this doc's item 1.

## 3. Units pass: not started

The rename is mapped out and safe in principle. `co2_ppm` → a µbar
partial-pressure name across 12 files; postcard stores fields by position,
so no FORMAT bump; the knob key `planet.co2` stays. Displays labelled
"ppm" should show the true mixing ratio, partial pressure ÷ total pressure.
I didn't start it, because with commits blocked it would tangle with the
staged item 1 in the same files (`world.rs`, `knobs.rs`, `shocks.rs`), and I
can't create a second worktree from inside this one. It's next once item 1
is committed.

## Still queued

The other thread's open items: stair-stepped continental-shelf edges seen
from ~400 km, and the phase-3 advanced lifeforms.

## Playable build

`play/planetsim-interact-cd19983-dirty-impactlife.exe` includes item 1
(impacts kill life), built from the uncommitted tree.

## When you're back

1. Unlock 1Password, then in `.claude/worktrees/interact` run
   `git commit` (item 1 is staged; its message is in item 1 above).
2. Ask any session in the main checkout to run `git merge --ff-only interact`.
3. Answer the three questions: the I key's size, O2's sinks and reference
   state, and the Earth scenario's start.

**For you to decide:** the I key's 50 km strike now wipes out nearly all
complex life, which is realistic for a body five times Chicxulub's size. Keep
it as the big red button, or make I a 10 km strike and keep 50 km for
Shift or a tool size?
