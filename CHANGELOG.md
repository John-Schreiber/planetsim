# Changelog

What changed for someone playing or working on planetsim, newest first.
Commit messages carry the detail; design and plans are in `docs/`.

## 2026-12-05 (branch `standins`)

- **Animals as glyphs** (6e): close to the ground, animals are small
  field-guide glyphs in their lineage's colour (a grazer for herds, a bird
  for flocks, a fish for shoals) pointing the way they move, instead of
  coloured dashes. They keep the same size on screen at any height and
  appear around where you look, so a low view is no longer nearly empty.

## 2026-12-05 (branch `ui-shell`)

- **A menu bar** (6e): Planet, Time, View, Tools, Life, Knobs and Help
  at the top hold every command, each with its key. Picking a tool there
  puts it on the right mouse button. The knobs have no keys any more:
  raise and lower them from the Knobs menu (keys can be given back in
  `app/assets/controls.toml`). Pause, slower and faster are buttons on
  the bar, beside the time and credits; the separate time bar is gone.
  The TOOL window lists every tool: click one to put it on right-click.
  The KNOBS panel (K) has − and + for each knob, and you can click a value
  and type a new one, with a unit if you like ("400 µbar").
- **Window chrome**: every titled window has − (roll up), pin and × in
  its title; Window → show closed panels, reset window layout. Panels are
  opaque now (`panel_alpha` in `app/assets/theme.toml`).
- **H opens a key sheet**: every key by section in one window. The help
  bar along the bottom is gone (`hint_strip = true` in
  `app/assets/controls.toml` brings it back). The milestones are one row;
  point at it to see them all.
- **Telemetry strip**: PLANET, FORECAST, the legend and the altimeter sit
  in a row along the bottom; the tools move to the left
  (`telemetry_strip` in `app/assets/layout.toml`). On the right, PLACE
  sits on top and LIFE has two tabs: biosphere and events.
- **Fly to places** (6e): C flies the camera to the place you clicked.
  Shift+Ctrl+1–4 store the view, Ctrl+1–4 fly back to it (for this
  session). Ctrl+Q and Ctrl+F roll the horizon. Z/Home levels it again.
- The README's key tables are generated from `app/assets/controls.toml`
  and checked by a test.

## 2026-12-05 (branch `scenario-menu`)

- **Walk the ground** (6e): W A R S (key positions, so Colemak's WASD)
  move over the ground the way the view faces, PageUp/PageDown climb and
  descend. Near the ground, dragging looks around instead of orbiting;
  middle drag looks around at any height. Z/Home turns north up again.
- **One key table**: every key is in `app/assets/controls.toml`, with
  the look sensitivity, inverted y and move speed; the help bar reads it.
  Knobs moved to **Alt**+R C T S P W B V N (Shift still lowers), animals
  to **L**.
- **Scenarios from buttons** (6e): *Save scenario…* (bottom left) saves
  the world under a name and description, exactly as it is, in
  `scenarios/`. F3 opens the scenario menu: every scenario and save with
  its description and facts, plus Restart and New seed.
- **No key throws the world away**: opening, Restart and New seed ask
  "Discard the current world?" (Save first, Discard, Cancel). F9 loads the
  quick save only when pressed twice. Backspace, Enter and L no longer
  restart or replace the planet.
- **A scenario chooses the start**: `[life] biosphere = "primordial"` by
  key; generated starts are scenarios too (`generated-lifeless`,
  `-primordial`, `-modern`). The `life.start` knob is gone. Old saves
  don't load (snapshot format 22).

## 2026-12-05 (branch `life`)

- **Evolution follows capabilities, not Earth's order** (81): traits now
  provide and need capabilities (manipulator, skeleton, sensor, lung,
  covering). Tool use needs something to grasp with, which tentacles,
  hands or a jointed shell can give, not a backbone line; each world's
  rules make some capabilities of their own (a world's own manipulator or
  sense) that open the same doors. The capabilities, and how a world
  grows its own, are data (`crates/sim/data/capabilities.toml`) that the
  Luau rules read. Worlds with a given seed tell new histories. Plan in `docs/deprecated/procedural-evolution.md`.

## 2026-12-04 (night, branch `life`)

- **Specimen plates come from data and rules** (81): 29 drawing frames
  (bells, sea lilies, sponges, fish, rays, squid, arthropods, four- and
  two-legged walkers, birds, serpents, palms, conifers, cacti, ferns, kelp,
  grass, diatoms, chalk-plated cells …) instead of three. Which one a genus
  gets is chosen in `crates/sim/data/bodies.toml` from its traits, habitat
  and form; traits add marks (eyes, fur, feathers, armour, hands and
  thumbs, a sting, flowers, fruit, cones, a school or a clutch of eggs).
  Each new world adds plans of its own from `rules/bodies.luau`, leaning
  strange: eyes everywhere, second heads, mouths along the flank, bells
  over land. The field guide names the body plan. Plates only: life evolves
  as before. Try `cargo ex plate_gallery` or `cargo run --profile fast -p
  rules --example world_plates -- 4 3 400`.
- **Six new traits** (81): radial body, sessile life, tentacles, grasping
  hands, opposable thumbs, and feathers (apart from flight, so feathered
  runners exist). *Sim change:* seeds' histories shift again.

## 2026-12-04 (evening, branch `life`, merged)

- **Far more evolution** (81): traits are data (`crates/sim/data/traits.toml`),
  and 57 new ones join the 24 landmarks: nitrogen fixation, sulfur and
  sulfate microbes, glass and chalk shells, root fungi, lichens,
  carbon-concentrating leaves, succulents, needles, thick bark, fire-opened
  seeds, flowers, fruit, grass, toxins, kelp, reefs, filter feeders, living
  light, schooling, jointed armour, backbones, lungs, shelled eggs, fur and
  feathers, metamorphosis, venom, camouflage, migration, fermenting guts
  (methane), parasites, immunity, castes, farming, metalwork, writing,
  medicine. Nine new milestones with bonuses. *Sim change:* every seed's
  history changes; worlds end about 0–20 % richer in biomass.
- **Each world grows traits of its own** (81): `rules/life.luau` makes about
  six per new planet ("gloom night eyes", "starveling iron-gathering
  molecules"); the sim refuses any that don't answer their pressure or don't
  pay for themselves. Each first appearance of a trait pays credits
  (`rules.discovery`). Try `cargo run --profile fast -p rules --example
  world_life -- 5 1 300`.

## 2026-12-04 (overnight, unattended)

Merged from five sessions. **Needs your judgement:** two simulation
changes, both of which shift every seed's history, and three looks.

- **Close-up terrain no longer shimmers** (24): the rings of detail stay
  fixed to the ground as the camera moves, so ridges no longer jump.
- **Lighting** (4f; you OK'd it): one physically based model for land and
  water. Matte sand and soil, a faint sheen and rare glints on snow and
  schist, softer sun glint, sky light shaded in hollows, brightening
  opposite the sun on dry ground. *Judge:* overall brightness and tone,
  and how strong the water glint is.
- **Waves form long crests across the wind** instead of dimples (d5).
  *Judge:* the look up close. GPU cost not measured yet.
- **Altimeter** (ee): a bottom-right gauge with altitude readout, a log
  ladder (cloud band marked) and the scale bar. The zoom floor stays at
  ~25 km; the 64 km stop was withdrawn. ee has written a plan for the look
  below 64 km, with three decisions for you; it isn't merged yet.
- **Fire** (73): wildfires per region with a night-side glow and a "first
  wildfires" milestone; a fire-making trait for tool users ("first
  fire-makers"); E sets land alight. Luau rules see O₂, CO₂, fire and land
  biomass, and cost functions get the world (ignite is refused in thin
  air). *Sim change:* the new innovation changes every seed (you OK'd
  this); income rises slightly for land life and tool users. *Judge:* the
  glow (`PLANETSIM_DEMO=fire`). Fire doesn't feed back on plants yet.
- **Units** (e3): knob units are checked against typed units; scenario
  files and overrides accept values with units (`"planet.co2" = "0.4
  mbar"`); the knobs panel picks readable units (32 Myr). *Sim change:* a
  year is now 365 days everywhere, so CO₂ shifts by under 1% by step 100
  and up to 7% by step 400. `interior.crustal_flow` is now in 1/Myr
  (0.5 → 5.0), and `coast.cliff_rise` is renamed `coast.cliff_slope`
  (m/m).
- **Saves:** the snapshot format is now 18 (fire and units both changed
  it). Older saves won't load.

### 2026-12-04, morning

- **Close-up look** (ee; steps 1–3 of `docs/deprecated/close-up-look.md`, which you
  approved): below 64 km, relief holds at about 3×, the light is lower
  and the shade darker, and the ground keeps its texture: a stronger
  mineral pattern and mottling, and bare rock on steep faces. *Judge:* the
  look below 64 km. Step 3 isn't compared side by side on one site yet.
- **Content tables moved out of Rust into data files**
  (`docs/deprecated/data-tables.md`; names and worlds unchanged except where noted):
  - **Map palettes and plant colours** (4f): every map's colours are in
    `crates/sim/data/palette.toml`, and colours written two or three times
    are now one copy each. In dev builds, saving the file recolours the
    running app.
  - **App theme** (d5): the app's colours are in `app/assets/theme.toml`;
    in dev builds, saving it recolours the app.
  - **Name parts** (e3): Greek and Latin roots and endings are in
    `data/roots.toml`. Fire's four Hearth roots are appended.
  - **Epithet word lists** (73): in `data/epithets.toml`.
  - **Milestones** (ee): in `data/milestones.toml`, with the order frozen
    by a test. Fire's two milestones are appended.
  - **Starting biospheres** (73): in `data/biospheres.toml`.
  - Still to do: platform strata (H) and regolith mixes (I). Both are in
    dd's geology files, so they need dd or your go-ahead.
- **Build cache kept in check:** `scripts/cache-check.ps1` reports the
  build-cache drive and prunes stale build folders when space runs low.
  The play and new-worktree scripts run it before building. D: filled up
  this morning and broke every build.
- **Frame bench, part 1** (4f): `PLANETSIM_BENCH` walks fixed land and
  sea views and logs frame times and GPU time per render pass to
  `out/bench.jsonl`. It hasn't been run yet; see `docs/bench-frame.md`.
- **Plans and notes:**
  - GPU and optimization work: `docs/deprecated/gpu-ports.md` and
    `docs/deprecated/optimization-plan.md`;
  - a performance baseline stub with the commands: `docs/perf-baseline.md`;
  - open items for sea and sky (`docs/sea-and-sky.md`, "Open") and for fire
    (`docs/open-planetsim-73.md`).

## 2026-12-01 to 2026-12-03 (since 0f6f98b, the last push)

### Close-up terrain

- **Near field:** zoomed in, rings of finer ground follow the camera.
  - Heights blend smoothly across the simulation's hex cells.
  - Fractal detail is scaled by how rugged each place is, with more
    octaves as you descend.
  - Near the ground, relief exaggeration eases to 1× and the sun sits low.
- **Focus patch:** hold still below about 95 km and a 51 km square at the
  screen centre is simulated at 200 m.
  - Rivers carve it, carry sediment and drop it where they slow.
  - Rock is made from minerals and weathers into regolith. Wind drifts
    sand into lees, and dry lakes leave salt pans.
  - Plants follow water, soil and slope, and hold the soil in turn.
  - Inland river exits keep their level.
  - Patches you leave are kept, and resume when you come back.
- **The patch starts from what's on screen.** The viewer plays the
  simulation back behind the live world, sometimes by a Myr or more. The
  patch is now cut from the ground, coastline and colours on screen, not
  the live world. This fixed a sunken "sea slab" in the desert, and a
  dark, sea-tinted square at the coast.
- **The patch is drawn as part of the ground around it** (overlay, step 1;
  `docs/deprecated/patch-overlay.md`).
  - It uses the globe's own shaders, so light, colour, coast, snow and
    rock follow one set of rules on both sides of its edge.
  - Its relief is smoothed to the near field's level of detail, so its
    square no longer shows.
  - The patch's own colours (rivers, rock, soil, plant cover) come back in
    step 2. `PLANETSIM_PATCH_OLD=1` shows the old look until then.
  - Its interior is opaque, and only the rim is blended. Before, its hills
    could hide each other in draw order rather than by distance.

### Globe look

- **Ground colour from composition** (globe texture phase 2; 4f): each
  cell has a mix of minerals and soil, and bare ground takes its colour
  from that, replacing the single desert ramp. The legend shows sand, red
  soil, basalt and granite. The surface noise on the planet now has no
  grid-aligned streaks (gradient noise with rotated octaves).
- **Material layers on the ground** (globe texture phase 3; 4f):
  - each mineral draws its own pattern up close: clay cracks, sand, and
    carbonate, blended by height so their edges stay crisp;
  - terrain recipes set the shape of the bump (ridged crests, grit);
  - steep rock shows the cell's own rock, near black for basalt, instead
    of one fixed grey.

  Not yet: per-material roughness, and materials tilting the light.
  Kilometre-wide crack polygons on mountains, and lost ridges, were fixed
  in 599f074: cracks and salt rims are now about 100 m, only on flat, dry,
  fine-grained ground, and the ridges are back. Crests were then made
  crisper and the feldspar mottle quieter in 2af9df4.
- **Ground layers 4–5× cheaper on the GPU** (2fcd4c9; 4f): close up at 4K
  with the frame rate uncapped, ~85 → ~37–40 ms per frame. This morning,
  before the ground layers and the overlay, it was ~21 ms. The rest of the
  gap is the layers themselves, and the patch now running the full ground
  shader instead of its old, cheaper one.
- **Soil colour from leaching** (4f): laterite reds in the wet tropics,
  pale podzols under cool, wet forest, grey gley in waterlogged ground.
- **Soil fertility follows the parent rock** (4f): basalt gives about twice
  granite's nutrients, limestone a little less than granite, and quartz
  sandstone under half, so young volcanic soils are rich and old sandstone
  country is poor. *This changes the simulation, so
  please judge:* over 200 Myr, life shifts within its usual spread, but
  CO₂ ends 27% higher on seed 1 and 47% higher on seed 2 than before.
- **Life you can see:** plankton blooms, forest canopy and night lights.
  Land plants take the colour of the lineages living there.
- **Scattering atmosphere,** wind-driven waves, weather from the climate,
  lightning, and a starry sky.
- **Waves line up with the wind** (`docs/sea-and-sky.md`): wave trains
  with crests across the wind, longer ones faster, wider spread in light
  air. Whitecaps break on the crests and streak downwind. The old waves
  slid noise along the wind and sheared into garbage where it turned.
- **Clouds live and move**: generations that form, drift about 7× faster,
  stretch in the wind's shear and dissolve, with no 60 s pulse. They show
  cloud streets and streaks in strong wind, and cumulus puffs that bubble
  up and melt away in warm, wet air.
- **Dune ripples lie across the wind** (they never lined up before).
- **Rivers** on the globe and the map.
- **Flat map (M):** the globe unrolls into a map, with optional relief
  (Shift+M) and no repeats.
- **Smoother motion:** keyframes are blended on the GPU, the render mesh
  is 9× denser, and landforms move evenly at a steady 60 fps.

### The player's hand

- **Tools aimed at the cursor:** animated impacts and comets, meteor
  showers, hotspot plumes, a brush that raises or lowers the ground, and
  culling or carrying life.
- **Right-click uses the chosen tool** (Q cycles through them). The tool
  panel shows its price.
- **Credits:** the planet pays as it lives, plus milestone bonuses. The
  rules are in `rules/*.luau` and reload when saved (game loop step 1).
- **Impacts hit life directly:** a local wipe-out, and a global die-off
  scaled by size.

### Life and the field guide

- **Species names:** Latin and Greek, chosen by traits, from a lexicon of
  descriptive adjectives. Lineages get a class rank.
- **Milestones and eras:** a milestones table, named eras, and forecast
  odds for each milestone across branches.
- **Field guide:** a linked encyclopedia.
  - Pages for species, taxa, traits and words, with hover definitions.
  - Search (/), back and forward, and section links.
  - Each page records when it was written; ↻ refreshes it.
  - A species' range shows on the globe.
  - The event log and milestone chips link to pages.
- **Specimen plates** as engraved, hand-coloured line art.
- **Click to inspect** a place: its ground, climate and the life living
  there.
- **Animals** as moving specks up close (A).
- **Chronicle export:** a world's history, for an offline LLM write-up.

### Screen

- **Movable windows:** every panel can be dragged by its title, snaps to
  the others and never overlaps them. Windows roll up when space runs
  short and remember where you put them (`saves/windows.txt`).
- **Layer legend** with gradient bars and swatches, and a scale bar.
- **Time follows life and the camera.** Knobs have names and units.

### Simulation

- **Carbon cycle as a stock;** the dust veil from impacts saturates.
- **Endogenous oxygen;** plant growth limited by CO₂.
- **Ocean gyres** update every third step, for speed.
- **Earth scenarios,** built from ETOPO 2022 (`earth_import`).

### Build and tools

- **`fast` profile** for day-to-day work: `cargo fast`, `fast-build`, `ex`,
  `ftest`, `lint`. It is release speed without LTO, and rebuilds in
  seconds. See `.claude/skills/build`.
- **`scripts/play.ps1`** builds release and keeps playable copies in
  `play/`.
- **`scripts/new-worktree.ps1`** seeds a new worktree's build folder: its
  first build takes about 62 s instead of 8.5 min.
- **`predictable_plates`** (about a minute) runs only in release, when
  plate code changed, or with `PLANETSIM_PLATES=1`.
- **The cross-platform check** keeps its build folder between runs.
- **New examples:** `canyon` (a canyon prototype) and `ground` (a
  composition map).
- **Demo switches** for checking the close-up: `PLANETSIM_DEMO=focus`,
  `PLANETSIM_DEMO_SITE=tropics`, `PLANETSIM_PATCH_DUMP=1`.

### Plans written (docs/)

- **Rock-driven ground** (`rock-to-ground.md`): regolith, colour, PBR and
  fertility.
- **Globe surface textured by composition** (`globe-surface-texture.md`).
- **The patch as a near-field overlay** (`patch-overlay.md`).
- **Fractal LOD and landforms from rock and tectonics**
  (`fractal-lod-and-landforms.md`).
- **Tectonic landforms** (`tectonic-landforms.md`): faults, rifts, basin
  and range, karst.
- **Procedural forests and grasslands** (`procedural-vegetation.md`).
- **Design notes:** the concept line, feel and look, sound, declarative
  play, and a units plan.
