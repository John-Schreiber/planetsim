# Genesis: the ways life can start

Status: plan only, no code (owner, 2026-12-05). It extends
[early-earth.md](early-earth.md) section 3 and phase 5. Open questions are
in the [roadmap](../roadmap.md).

The early-Earth plan has life start by one rate per region (abiogenesis),
with spontaneous starts and panspermia as modes. The owner wants the whole
range: more birthplaces, more ways to start, aimed panspermia as a player
action, and the weird outcomes. This page plans them as one system, so
each idea is a row of data or a term in the same rate, not a special case.

Rules it keeps:
- **Physics first.** Every path needs a physical cause in the sim's state:
  water, energy, feedstock, temperature, impacts. Nothing is scripted to a
  date. The look comes from the sim state.
- **Weird, not Earth.** Each path leaves its own marks on the first life,
  so worlds differ in how life began, not only when.
- **One origin, unless sterilized** (owner): while anything lives the
  origin rate is off; panspermia arrivals and the special outcomes below
  follow the same rule unless noted.
- **Data and Luau.** Birthplaces, paths and their weights are rows in
  `crates/sim/data/origins.toml`; the quirks of origin are drawn in
  `rules/life.luau`. Rust does the rates over the mesh and the seeding.
- **Deterministic.** Every roll comes from the world's own random stream
  keys, so a seed replays the same genesis on every machine.

## One rate, many terms

The early-Earth rate is

    rate(region) = origin_rate × area × water × energy × chemistry × window

Here it becomes a sum over **birthplaces** (where) times **paths** (how):

    rate(region) = Σ_birthplace weight_b × site_b(region)
                   × Σ_path boost_p(region) × window(region)

Each birthplace has its own site term from the sim state. Each path adds
to the feedstock or energy at that site. When the planet rolls an origin,
it picks the region, then the birthplace and path in proportion to their
share, and the founder lineage carries both as its **origin record**
(shown in the field guide and the tree's root).

## Birthplaces (where)

Each is a row in `origins.toml`: the site term, a default weight, and what
the founder inherits. Earth defaults weight vents and ponds highest.

| Birthplace | Site term from the sim | Founder inherits |
|---|---|---|
| **Hydrothermal vents** | the vent field: spreading ridges, arcs, plumes, heat-pipe volcanism | chemical energy (`chemo`), heat tolerance, impact survival (`impacts.vent_survival`) |
| **Tide pools and hot-spring ponds** | emergent land × wet–dry cycling (runoff, moisture balance) × volcanism; big tides on wide shelves add cycling | soup-eating (`hetero`) or early light use, UV tolerance |
| **Freezing sea ice** | sea ice that freezes and thaws (eutectic veins concentrate the chemistry); needs a cold world with open water nearby | cold optimum, salt tolerance, slow metabolism |
| **Cloud and haze droplets** | the organic haze from early-earth phase 1 × cloud water; reduced air | airborne spores first: wide dispersal, a hazard on the surface |
| **Deep crust** | pore water in thick crust × heat flow; independent of the surface | slow, hidden, survives sterilizing impacts; surfaces later at vents and springs |
| **Mineral surfaces (clay, pyrite)** | weathering clays or vent sulfides × wet–dry | the takeover path below |

A world's geography then decides which births are likely: a cold,
watery world tends to ice births, a volcanic island world to ponds.

## Paths (how)

Paths raise the rate at sites; they are not separate rolls.

- **Plain chemistry** (the baseline): the feedstock term from a reducing
  air, falling as O2 rises.
- **Impact-made chemistry:** an impact into a reducing air makes HCN and
  organics, and its crater holds a hot-water system for 0.1–1 Myr. Each
  crater adds a local boost that decays over that time. Sterile impacts
  still help. This is what makes aimed impacts useful (below).
- **Lightning and UV:** storm activity (from the climate's convection and
  moisture) and the UV reaching the surface (no ozone before oxygen) add
  to the feedstock where water is present. Tied to the air's makeup: a
  CO2–N2 air makes far less than a reducing one.
- **Mineral first, then takeover:** a self-copying mineral system starts
  first at clay or sulfide sites (a "proto-life" stock per region, shown
  as a layer, not as lineages). It raises the rate of a true origin there.
  When the true origin happens, a **takeover** event replaces the mineral
  system: a visible moment in the chronicle and the root of the tree.
- **Panspermia** (natural): an impact carries life with a small chance,
  higher for slow, gentle deliveries (impact speed, angle, size: big hot
  impacts sterilize what they carry). It lands at the impact site and only
  takes if the site is habitable. Its quirks of origin are drawn apart
  from home-grown life, so it can look alien.

## Panspermia as a player action (aimed impacts)

The game already lets the player order impacts: the targeted asteroid,
whose steering nudge scales as 1/lead time (DESIGN, "Targeted asteroid").
Genesis adds a cargo choice, not a new verb:

- **The player chooses** where it lands, and how: a comet or an asteroid,
  slow and shallow (gentle, more survives) or fast (more chemistry, less
  survival), and the lead time (cheaper early, less precise).
- **The sim decides** whether it carries organics or life, from the
  impactor type and a chance, and whether life takes, from the site.
  Even a sterile impactor raises the local origin rate through
  impact-made chemistry.
- **It obeys the origin rule:** on a living world, a life-bearing impact
  adds no new root (the rate is off), but its chemistry boost and any
  damage still apply.
- **Cost and odds** are knobs in `origins.toml` and the rules, so a
  playtest can tune "aim and hope" between too sure and too random.

This replaces decision E5 "no, only conditions": the player still can't
place life, but can aim an impact and hope.

## Weird outcomes

- **Return from the Moon** (ties to DESIGN 23): big impacts throw rock off
  the planet; some carries life (a share by impact size and the life at
  the site). It is kept as an **ejecta reservoir** with a decay time
  (Myr) and a return rate. After a sterilizing event, returning rock can
  reseed the world: a new root marked "returned", with the old lineage's
  traits, not new quirks. The Moon's surface can show the scars.
- **Shadow biosphere:** at a second, rarer origin roll that ignores the
  "rate off" rule, a mirror-chemistry lineage can start. It can't share
  food with the main tree (opposite handedness), stays small in a narrow
  niche, and can break out if the main tree collapses. Off by default in
  Earth scenarios; on in "weird" scenarios. A knob.
- **Other solvents** (later): on cold worlds with liquid ammonia or
  methane and no liquid water, an origin path with its own window. Needs
  the climate to track those liquids first. Listed for later.

## What the player sees

- An **origin potential** map layer: the summed rate per region, split by
  birthplace on hover, so the player can see where life could start and
  why.
- Proto-life (mineral path) as a faint layer; crater hot-water systems as
  a fading glow at the crater (from the sim state, not decoration).
- The chronicle and the tree's root record the birthplace, the path, and
  takeovers, returns or shadow starts.
- Aimed impacts show their predicted landing ellipse and the odds of
  "carries life" and "takes" before the order.

## Phases

Revised phasing (2026-12-05 technical review): fold Phase 1 directly into
[early-earth.md](early-earth.md) Phase 5 so `origins.toml`, `OriginRecord`,
`origin_deck`, `prebiotic_soup`, and snapshot `FORMAT` are built in one pass;
decouple Shadow Biosphere (needs only `biochem: u8`) and Return from the Moon
(needs only `boil_ocean_size`, with Moon scar rendering hooking in whenever
DESIGN 23 lands).

1. **Birthplaces as rows (merged with Early Earth Phase 5):** `origins.toml`
   defines each birthplace as data (`weight`, `energy`, `starter_traits`,
   `hydrostatic` flag — no hardcoded Rust match arms, per Luau+data rule);
   add vents, ponds, sea ice and deep crust; `OriginRecord` on the founder;
   pre-drawn `origin_deck` via `rules.origins(ctx)` at world creation;
   endogenous `prebiotic_soup` stock.
2. **Paths:** impact-made chemistry (crater hydrothermal boost scanned from
   `World::impacts` with exponential decay), lightning and surface UV (from
   climate convection, pressure and O2/ozone).
3. **Panspermia, natural and aimed:** impact speed, angle and cargo on
   `Impact`; scheduled aimed impacts with landing scatter; the "rate off"
   rule; UI showing landing ellipse and odds before ordering.
4. **Mineral takeover:** the proto-life stock, its layer, the takeover
   event.
5. **Return from the Moon (independent after Early Earth Phase 4):**
   `EjectaStock` launched *before* sterilization runs, decaying over Myr;
   reseeding when sterile; `moon_ejecta_hits` counter for DESIGN 23.
6. **Shadow biosphere (independent after Phase 1):** `biochem: u8` on
   `Lineage`, biochem-split `prod`/`het` food web, blocked cross-chirality
   HGT, and `shadow_overlap` competition knob.
7. **Cloud births and other solvents:** after the haze and the climate
   can carry them.

Tests per phase: the rate is zero without its site (no ice births on a
warm world, no deep-crust births in thin crust); a seed replays the same
genesis; the origin record survives save and load; across seeds of
`generated-hadean`, the mix of birthplaces follows the weights and the
geography; aimed impacts change only odds, never force a start.

## Technical notes and code traps (review, 2026-12-05)

Findings from auditing this plan against `crates/sim`, `crates/rules` and
project principles before implementation:

### 1. Quantitative birthplace balance
`vent_field()` (`world.rs`) amplifies ridges/arcs 8× across ~25–35 % of ocean
regions ($I_{\text{vent}} \approx 0.15\text{–}0.25$), while Hadean emergent
volcanic wet–dry land covers ~2–8 % ($I_{\text{pond}} \approx 0.008\text{–}0.025$,
10–30× smaller). Do **not** normalize $\sum_r a_r\,\text{site}_b(r) = 1$ per
world (that would make one ice cell equal Snowball Earth). Keep local
$\text{site}_b(r) \in [0, 1]$ and calibrate `weight_b` in `origins.toml`:

- `vent = 1.0`, `pond = 8.0`, `ice = 3.0`, `crust = 0.5`, `mineral = 1.2`,
  `cloud = 0.4`, with `life.origin_rate = 0.012 /Myr` (~150 Myr mean wait on
  Hadean Earth: ~44 % vent / 36 % pond / 11 % mineral / 9 % crust on a warm
  5 %-land Hadean world; ~45 % ice on a cold 15 %-ice faint-Sun world).
- **Hydrostatic boiling nuance (DESIGN 1):** surface/pond sites use
  $T_{\text{boil}}(P_{\text{air}})$; seafloor vents and deep crust keep
  hydrostatic `life.t_max` (122 °C), declared by a `hydrostatic` flag in
  `origins.toml`.
- **Tidal cycling without `World::coast`:** `World::coast` is `#[serde(skip)]`
  and skipped in forecasts (`skip_coast = true`). Derive `shelf_frac`
  deterministically from `elevation` and `sea` inside `Evolution::update_env`.

### 2. Endogenous `prebiotic_soup` stock (replaces zero-capacity trap)
In `evolution.rs`, `Energy::Hetero` capacity is proportional to `prod[h]`,
which is strictly `0` on a lifeless world — a pond heterotroph founder would
die on tick 1. Rather than a static floor (set-point), track a lightweight
regional **`prebiotic_soup` stock** (fed by reducing-air chemistry, UV,
lightning and impact craters; consumed by heterotrophs and oxidized by O2).
First heterotrophs boom on the soup and face real starvation pressure to
evolve chemo- or photosynthesis once they draw it down or O2 rises.

### 3. Sterilization, aimed panspermia & Moon ejecta
- **Sterilization fix:** `impacts.vent_survival` (0.9) and `microbe_survival`
  (0.6) are currently flat for all sizes, so even a 400 km ocean-boiling
  asteroid cannot sterilize vents. Taper `spared` down to `0` across
  `0.5–1.0 × planet.boil_ocean_size` (deep-crust refuges survive to `1.3×`).
- **Panspermia survival:** extend `Impact` with `speed_km_s`, `angle_deg` and
  `cargo`. Normal-speed survival $S = \exp(-(v\sin\theta / v_{\text{surv}})^2)
  / (1 + (D / D_{\text{surv}})^{1.5})$ (airbursts braked by atmosphere).
  With `aimed_panspermia_carry = 0.30` (rock) / `0.10` (comet), a slow
  shallow 1 km rock gives ~20 % `P(carry) × P(survive)`; fast steep or large
  strikes shift toward crater chemistry. Landing scatter:
  `planet.aim_scatter = 0.03 rad/Myr × lead_myr`.
- **Moon ejecta launch order:** inject `EjectaStock` (`ejecta_min_size = 10 km`,
  `ejecta_yield = 0.4`, `ejecta_decay = 5 Myr`, `ejecta_return_rate = 0.25 /Myr`,
  capped at 8 entries) **before** `life.impact()` / sterilization runs in
  `world.rs`, since real spall escapes before oceans boil.

### 4. Shadow biosphere & multi-origin isolation
- **Cross-root HGT bug:** `Evolution::divergence()` returns `0.0` for separate
  roots, letting unrelated origins swap genes during the first ~100 Myr. Add
  `biochem: u8` (`0` primary, `1` shadow) on `Lineage` and skip HGT whenever
  `a.biochem != b.biochem`.
- **Food-web split (enemy release without scripted caps):** index `prod` and
  `het` by `[habitat][biochem]`, so heterotrophs only eat matching chemistry
  (and `fieldguide.rs` `guide_ecology` filters by `biochem`). Producers still
  compete for light/space/vents scaled by `life.shadow_overlap` (`0.6` chemo,
  `0.9` photo). Keep `dominance = x / total_all` so a lone rare shadow
  lineage is not killed by monoculture disease.
- **Extinct first-genesis tree:** `tree_rows()` currently collapses an
  extinct prior root's descendants to 1 node; reserve subtree slots per root
  so a sterilized first biosphere stays visible after a restart.

### 5. Alien quirks via `origin_deck` (data + Luau, weird-not-Earth)
- Do **not** call Lua inside `World::step()` (keeps `crates/sim` headless and
  parallel forecasts pure Rust). Pre-draw ~10 validated `OriginQuirks` entries
  once at world creation via `rules.origins(ctx)` (same pattern as
  `rules.traits` and `rules.bodies`), stored in `Evolution::origin_deck` and
  serialized in snapshots, with deterministic Rust fallbacks from
  `origins.toml` when running headless without `crates/rules`.
- Quirks follow the *weird-not-Earth* and *no-kingdoms* rules: `base_pigment_rgb`
  (fed into `render.rs`, `stand.rs`, sea blooms and `plate.rs`, so alien or
  panspermia biospheres read from orbit in purple/rust/teal/IR-black instead
  of hardcoded Earth green), `chirality` / incompatible-chemistry lore note,
  initial `form` bias, and a coined phonology stem (15 % coined / 85 %
  Latin–Greek mix) for founding taxa and chronicle entries.
- **Viewer & ledger plumbing:** crater hydrothermal glow and Moon ejecta
  scars must use baked tiles / cell state (no extra per-pixel noise loops)
  with smooth fade-out (no beats/pulses). Sync `ledger.milestones_paid` in
  `World::assemble` so `first_life` can pay real credits on originated worlds
  without paying on tick 1 of `modern` scenarios. Reconcile the `1/lead`
  prose vs `1/sqrt(lead)` formula in `rules/actions.luau` when aimed
  panspermia pricing is wired.

## Open questions (defaults proposed, pending review)

- **G1. Default weights:** `vent = 1.0`, `pond = 8.0`, `ice = 3.0`,
  `crust = 0.5`, `mineral = 1.2`, `cloud = 0.4`, `life.origin_rate = 0.012 /Myr`
  (unnormalized local `site_b ∈ [0, 1]`). Tune from 50-seed `generated-hadean`
  histograms.
- **G2. Shadow biosphere:** `life.shadow_rate_factor = 0.0` in Earth
  scenarios, `0.05` in weird scenarios (`life.shadow_overlap = 0.6` chemo /
  `0.9` photo).
- **G3. Aimed panspermia cost:** targeted asteroid base × gentle-trajectory
  factor `(1 + 1.5 * (1 - sin θ) * (18 / v))` + candidate survey surcharge
  (`+120` rock, `+60` comet); odds and landing ellipse shown before ordering.
- **G4. Return from the Moon:** on by default (`ejecta_min_size = 10 km`,
  `ejecta_yield = 0.4`, `ejecta_decay = 5 Myr`, `ejecta_return_rate = 0.25 /Myr`);
  returns keep the ejected lineage's traits, `biochem` and `base_pigment_rgb`.
