# Life by orders (branch life-orders), 2026-12-18

Plan: `docs/life-orders-plan.md`. Unattended run, steps O0 to O4.

## Measures

`cargo ex life -- <level> <seed> <myr>` prints a `SAMENESS` block at 50, 200
and 500 Myr (`evolution/sameness.rs`, `Evolution::sameness`):

- kinds alive; orders (taxa at order rank) among them;
- ways of life: distinct (habitat, energy, tier, trait set), tier by the
  `tiers.toml` rule (producer, grazer, predator, apex by size) written in
  `sameness::tier_of` until O3 reads the file;
- near-copies: share of kinds with another living kind of the same trait
  set, habitat and energy and a thermal optimum within 5 K;
- range: share of the habitable regions of its medium (land > 5 % land,
  sea < 95 % land) a kind occupies: median, and share of kinds in more
  than half;
- species~: sum over kinds of the species estimate (1 per kind before O1);
- births per Myr by cause, deaths by cause, and the life step in ms
  (averaged over the window; noisy when other jobs share the machine).

**Level used: 4.** The life regions are level 4 (1,536) at any world level
from 4 up, so level 4 changes only the physics resolution under them. Seed 1
at level 5 gave the same picture as level 4 (table). All before/after
numbers use level 4.

## O0: today's model (baseline)

Level 4, seeds 1, 2, 3 (logs kept in the scratchpad, numbers copied here).

| seed | Myr | kinds | orders | ways | near-copies | species~ | range median | in >½ of regions |
|---|---|---|---|---|---|---|---|---|
| 1 | 50 | 230 | 38 | 62 | 77.4 % | 230 | 0.01 | 1.3 % |
| 1 | 200 | 240 | 37 | 89 | 73.8 % | 240 | 0.03 | 0.8 % |
| 1 | 500 | 240 | 35 | 92 | 67.9 % | 240 | 0.03 | 0.0 % |
| 2 | 50 | 231 | 39 | 69 | 79.7 % | 231 | 0.03 | 0.4 % |
| 2 | 200 | 239 | 34 | 118 | 60.3 % | 239 | 0.03 | 0.8 % |
| 2 | 500 | 239 | 37 | 111 | 61.1 % | 239 | 0.03 | 1.3 % |
| 3 | 50 | 238 | 24 | 86 | 73.1 % | 238 | 0.03 | 0.4 % |
| 3 | 200 | 240 | 31 | 98 | 72.5 % | 240 | 0.03 | 0.8 % |
| 3 | 500 | 240 | 32 | 92 | 65.4 % | 240 | 0.04 | 0.8 % |
| 1 (level 5) | 50 | 236 | 37 | 57 | 83.1 % | 236 | 0.03 | 1.3 % |
| 1 (level 5) | 200 | 239 | 40 | 90 | 72.0 % | 239 | 0.03 | 1.7 % |

Births per Myr, seed 1 (0–50 / 50–200 / 200–500 Myr): bud 4.0 / 0.0 / 0.0,
split 8.8 / 3.9 / 2.1, loss 0.24 / 0.18 / 0.09, innovation 3.9 / 2.5 / 1.6.
Deaths per Myr: 12.5 / 6.5 / 3.8. So the world sits at the 240 limit from
about 50 Myr on and only turns over: most births are pieces of broken
ranges (`split`), then innovations. Budding stops once the limit is hit.
The life step is 7–10 ms (seed 3: 16 ms in the first 50 Myr).
Near-copies are 60–80 % of all kinds, as the owner saw.

