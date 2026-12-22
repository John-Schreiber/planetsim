# Roadmap: plans, work queue and open decisions

The one place to look for what is planned, what comes next, and what waits
on the owner. Version **0.2** (on `master` since 2026-12-18; master before
that is tagged `0.1-alpha`). Detail stays in the linked docs. This page holds the status,
the order and the open questions, and no other page repeats them.

To update: when a step lands, change its row here and in the replan's
status line. When a decision is taken, move it to "Settled" with the date.
Task branches start from `master` and merge back into `master`.

## What 0.2 changed (owner, 2026-12-18)

1. **A sampled grid instead of regular hex cells.** The sim runs on
   irregular sample points whose density adapts to the world
   ([sim-space](sim-space.md)). New work must not count in cells, rings or
   equal neighbours: use km, areas and sampling, and give the same result
   where samples are dense or sparse.
2. **One world, zoomed smoothly down to human scale, instead of a detail
   patch.** Everything seen close up belongs to the same world seen from
   orbit: fixed to the ground, with no separate close-up mesh, sim or
   switch-over. The old patch is off by default; its code goes in
   [layer 1 step 9](layer1-plan.md#step-9-retire-the-focus-patch).

## Plans

| Plan | Status | In one line | Doc |
|---|---|---|---|
| Replan: adaptive samples, human scale first | accepted (the queue) | Layer 0: an adaptive cube-sphere quadtree with shell columns and crust particles (big bang, old saves dropped). Layer 1: human scale and retiring the focus patch. Layers 2–5 (bands outward, game, life, graphics) are provisional. Smooth pacing and the Rust / data / Luau split apply at every step. | [replan-human-scale.md](replan-human-scale.md) |
| Plants in 3D | approved 2026-12-20, steps 1–7 merged | Tufts, cushions and stalks shaped by the lineages, drawn close up at real size and handing over to the cover textures. Steps 1–7 are merged into `master` (awaiting live visual review and 4K timing). | [plants-3d-plan.md](plants-3d-plan.md) |
| Growth directions | ideas | The owner's notes (2026-12-11) sorted and filled out: life with stakes (orders, realms, pyramids), energy-priced and roguelike actions, events, map modes, look. Feeds layers 1–5. | [growth-directions.md](growth-directions.md) |
| Close-view frame time | plan only (bench prototypes on `0.2`) | Where the 4K close-view fragment time goes after 0c and cuts to bring it under 16.7 ms. | [frame-time-plan.md](frame-time-plan.md) |
| Previous plans | deprecated, for review | Every plan from 0.1, with the previous roadmap (packages, open decisions, settled list). Reviewed after layers 0–1; valid items are pulled into the queue as they fit. | [deprecated/](deprecated/roadmap-2026-12-06.md) |

## Next steps (owner, 2026-12-18)

Brought up to date 2026-12-22 (pushed to `origin/master` at `bee1155`):
steps 1, 2, 4, 5, 6 (10a.1, G2, 10a.2, W), 7 (Gough Sun, ozone/UV gating land
life), 9, 10 (plans steps 1–7), and the first batch of step 11 are merged
into `master`. Release tick profile on `master` (level 7, 105k cells): mean
129.4 ms, p50 131.0 ms (target ≤ 145 ms), cryosphere 17.18 ms (target ≤ 20 ms),
p99/p50 1.28 (target ≤ 1.5), followed by `exposed_materials()` reuse
(`bee1155`). Step 3 is in progress (colour bands paused). **Next:** live
visual review & 4K frame-bench timing (plants, boulders/erratics, humus/moss
litter), remaining Step 7 items (space sources of trace elements, then T/V),
and step 8 (**L1-3** pace, **L1-4** drawing).

The order to take work in. The steps' detail and checkpoints are in the
[joint order](port-plan-0d0e.md#5-steps-and-checkpoints) and the
[layer 1 plan](layer1-plan.md#2-steps-and-checkpoints); where those
disagree on order, this list wins.

1. **Housekeeping:** `0.2` becomes `master`; this list. Done 2026-12-18.
2. **`ground-clip-fix`:** done and merged 2026-12-18. The owner accepted the
   3× relief default (was 15×) and asked for the follow-ups in its
   [worklog](../worklogs/2026-12-17-ground-clip-fix.md): the view tilts to
   the zenith, rivers and animals stay out of the sky, the scale panel
   keeps its size, and panels start rolled up.
3. **Make the ground view fast** (widened from "close-view shader cuts",
   owner, 2026-12-18). **First part done, merged 2026-12-19** (worklog
   [2026-12-18](../worklogs/2026-12-18-ground-view-speed.md)): tiles draw
   nearest first, the coast band and early stop, interpolated cell code and a
   narrow steep-face blend are in, the tile-edge cracks are fixed (anchor
   direction, GPU test), and the 30 ms stalls every 100 ms from a paused
   world (the flight-down "pops") are gone. 4K opaque ms at eye height /
   100 m / 38 km: 72 / 52 / 16.5 before, 40 / 24 / 8.7 now (fast profile;
   target 16.7 per frame). Left: 38 km and orbit meet the target; eye and
   hover do not (about 40 and 24 ms), even with ground triangles of 12 px
   instead of 8 (`tile_px` in `app/assets/graphics.toml`, for the owner to
   review). Next candidates: anisotropic tiles (~-10 to -20 ms), baked mineral patterns (~-9 ms), a per-tile
   vertex gather (~-8 ms) or hidden-tile culling (~-4 ms); all in the
   worklog's options list. Also open: partial keyframe upload while the sim
   runs.
   **Second part merged 2026-12-19** (worklog
   [2026-12-19](../worklogs/2026-12-19-ground-hidden-tiles.md), plan
   [real-size textures](ground-textures-plan.md)): the old ground patterns
   are gone, snow follows climate, height and the real slope, and a cap on
   the bump's slope (`bump_slope_cap` in `relief.toml`) ends the zebra
   stripes. Frame at 4K, paused, before and after the pattern removal:
   eye 36.4 to 26.8 ms, 100 m 27.8 to 18.7, 38 km 12.3 to 9.3 (target 16.7).
   Edge smoothing is a setting (`antialiasing`, default `msaa4`; tuning it
   waits, owner). The first real-size textures are in but off
   (`ground_textures`). Open: colour jumps where they begin, dotted lines on
   green ground, rock walls still blank, and the speed of rocky ground up close.
   The crease and saw-toothed shadows are fixed (merged 2026-12-20,
   [worklog](../worklogs/2026-12-20-ground-faults.md)); the planet-scale
   relief (`disp_recipe`) has equally narrow crests, not yet checked from
   high up.
   Owner, 2026-12-19, added to this step:
   - **Drop the old ground patterns entirely: done, merged 2026-12-19** (dunes, mud cracks, salt
     polygons, limestone pits, lava lobes, mineral provinces): a relic of
     the focus patch. They were placed by the minerals in the rock, so
     granite grew dunes, at sizes far too large (dunes 1.6 and 16 km apart).
     Goes before the real-size textures. Any that return do so as features
     with real sizes, placed by loose cover and climate.
   - **Patchy rock edges: done, merged 2026-12-20**
     ([worklog](../worklogs/2026-12-20-rock-edges.md)). Rocks meet in tongues
     and outliers instead of a smooth fade, at half the rocks' true contrast
     (owner's choice, `rock_patch_contrast` in `relief.toml`): at full
     contrast dark rock looked like lakes from high up. Not yet seen: an
     edge at hover height. Soil, salt and lakes still fade cell by cell.
   - **Exposed rock layers with dip** on steep slopes, for scale, right
     after the first real-size textures. The sim already has layers, dip
     and strike. Strike must first turn to follow mountain belts: today it
     is random per ~900 km province.
     Thin beds and joints are sized as drawn on screen; thick formations
     stretch with the relief. Review this when the relief scale is tuned
     again as the terrain improves.
   - **Look for bare land: painted badlands** (owner, 2026-12-19: photos of
     the Painted Desert and Little Painted Desert, Arizona, as the model for
     land before plants). What makes them work, in order:
     1. **Colour in level bands through the hills**, continuing from one
        hill to the next, with soft edges: the exposed layers above, on
        gentle slopes too where nothing covers them.
     2. **Rounded hills cut by close-set gullies** running straight down the
        slope, getting finer towards the crest. The gullies give the scale.
        Soft rock only (shale, mudstone, ash); hard rock keeps cliffs.
     3. **Colour washed downhill** in streaks, and pale flat wash between
        the hills.
     **Measured 2026-12-20: the layers can't carry the bands yet**
     ([worklog](../worklogs/2026-12-20-rock-bands.md), `ex rock_bands`).
     Neighbouring cells share a layer sequence 84 % of the time at the start
     and about 30 % at 300 to 600 Myr, and only about 1 % of land would show
     level bands. First, in the sim:
     a. **Columns lose their base with the crust's root, and no more films:
        merged 2026-12-20**
        ([worklog](../worklogs/2026-12-20-rock-layers2.md)). The thickest
        column went from 2,910 km to 75 km. Neighbours still match about
        30 % of the time, and that is no longer the target (owner,
        2026-12-20: aim for plausibly physical). Mountain belts should be
        jumbled; quiet interiors and basins should have wide, nearly flat
        layers. Judge only the top few hundred metres, belts and interiors
        apart. Crust that flows sideways counts as lost, not moved.
        Branch `rock-merge` (5a2faa0) changed nothing and stays aside.
     a2. **Tilt: done, merged 2026-12-20**
        ([worklog](../worklogs/2026-12-20-rock-tilt.md)). One unconformity per
        particle (`bedding.rs`, knobs in `[bedding]` of `strata.toml`): young
        cover lies flat, erosion uncovers the old tilt, uplift tilts both.
        Worn belts went from a median of 60 degrees to 17-19; land able to
        show level bands from about 0.8 % to 2.1-2.6 % at 600 Myr. Changes
        no world (hash identical); nothing draws tilt yet. Open: what blocks
        the rest is the layers: only 12-29 % of land has two colours in its
        top 300 m, and neighbours share their top rocks 30-43 % of the time.
        Belts as measured cover 64-82 % of land, too much, because the
        pluton share used for "worn" never falls with erosion. Interiors
        went from 0-1 % to 5-8 % over 10 degrees (thrust sheets? untested).
        Dips shown after loading a save differ from before saving (older
        fault).
     a3. **Folds**, after a2 and after strike follows the belts. Folds are
        smaller than a cell, so the sim keeps only how much the rock was
        squeezed, from where, and which layers were there; the ground detail
        bends the layers when drawn (synclines and anticlines), with ridges
        of hard rock and valleys in soft rock, as in the Appalachian Ridge
        and Valley. Drawing cost unknown until tried.
        The same record of layers and tilt should serve (owner, 2026-12-20)
        horst and graben (tilted blocks, basin fill), rivers (following soft
        beds, cutting gaps through hard ones), other erosion landforms, and
        maybe back-arc basins.
     b. **Beds from how each layer was laid down: sim part done, merged
        2026-12-20** ([worklog](../worklogs/2026-12-20-rock-beds.md)):
        rhythm, oxidation, ash and pauses in `RockLayer::beds`, knobs in
        `[beds]` of `strata.toml`; world unchanged (hash). With a first
        guess at when a layer shows beds, hillsides with two or more colours
        in their top 300 m go from about 20 % to 63-68 % of land (seeds
        1-3). Open: ash reaches only lava, since sediment doesn't know its
        distance to volcanoes; step time not measured. Planned as (owner,
        2026-12-20: do it if not too expensive). A layer is about 160 m against 25 to 47 m
        of relief, so a hill shows one colour. The causes are physical, not
        a seed: cycles shorter than a step (orbital rhythms of 20, 41 and
        100 kyr, floods, seasons), colour inside one rock (iron oxidised or
        not, old soils in pauses, ash falls), and breaks where deposition
        paused. Don't store thin beds: each layer keeps four small numbers
        set while it is laid down: how much climate and sea level swung,
        how oxidising the setting was (oxygen and dryness), ash from
        volcanoes near by, and how often deposition paused. They fit the
        layer's two spare bytes (4 bits each), so memory doesn't grow. The
        ground detail draws thin beds from them when seen close, with the
        bands' shader work. Measure in `ex rock_bands` how many hills would
        then show two or more colours.
     c. **Where the grains came from** (owner, 2026-12-20), after b. Loose
        sediment tracks clay, sand, coarse and salt shares, but when it turns
        to rock only the rock's type is kept; its minerals come from a fixed
        table per type (`Composition` in `sim-detail/src/geology.rs`), so
        every sandstone is alike. Real sediment carries its source: sand from
        granite is rich in feldspar and pinkish, sand from basalt dark, mud
        from tropical weathering red. Carry a source signature with the
        sediment as it moves (for example how rich in feldspar and in dark
        minerals the eroded rock was), and keep it in the layer. b uses the
        layer's two spare bytes, so this grows a layer from 12 to 16 bytes
        (about a third more column memory); measure that and the step time.
     Then the shader work: **started, paused 2026-12-20 for the cleanup
     (owner)**, branch `rock-colour-bands`, not merged
     ([worklog](../worklogs/2026-12-20-rock-colour-bands.md)). The beds reach
     the shader and sit at the right heights, but show too faintly to see
     (tints about +-10 %), and every bench spot so far was under plants,
     shore colour or snow. Next try: stronger tints, coarser groups of beds,
     a warm, dry, snow-free, bare, hilly spot seen at 1-5 km.
     Order (owner, 2026-12-19): the bands (1) come next after the rock
     colours, before the lake shores; gullies and wash later.
     Plants hold soil, so all three fade as cover grows.
     Colour by era: rust needs oxygen. Before it, grey, blue-green, buff
     and near-black; red bands only in layers laid down after oxygen rose,
     so a cliff shows when it happened. Today each rock's redness is fixed
     in `materials.toml` and warm soils redden whatever the air
     (`ground.rs`), so this needs a link to oxygen (sim branch).
     The gullies must be real ground or a fixed baked shape, not noise, and
     not move with zoom.
   - **Matte ground: first part done, merged 2026-12-20**
     ([worklog](../worklogs/2026-12-20-matte-ground.md)). The owner wants
     the land matte, realistic and muted. The white sheen now depends on the
     cover (`sheen_*` in `relief.toml`), with none on plants.
   - **Muted greens, matte snow and ice: done, merged 2026-12-20**
     ([worklog](../worklogs/2026-12-20-muted-ground.md)). The owner chose the
     clear muting (`plant_mute = 0.65`) and `sheen_snow = 0.1`; sea ice lost
     the water's shine.
   - **Fine relief on low ground** (owner, 2026-12-19: the base feels
     stronger, but low elevations need more fine detail). Mountains carry
     the shape today and plains are nearly smooth. Give lowlands forms with
     real sizes, not more noise: small stream valleys that join up, low
     divides, terraces and floodplains along rivers, gentle hills. Glacial
     forms (drumlins, eskers, kettles) come with G2. First find out how the
     drawn height fades its detail with elevation.
   - **Shadows filled by the air** (owner): more ambient light on the
     ground, scaled by air density and haze. Near-vacuum gives hard lunar
     shadows, Earth soft blue ones, thick haze a dim, almost shadowless
     Venus. Goes after the snow fix and first textures (same shader).
     The skylight table (`render/skylut.rs`) already has single and
     multiple scattering, but its inputs flatten the extremes
     (`effects.rs`, `update_atmosphere`): the air column goes as the root
     of pressure and stops at 16 bar, so 0.01 bar looks like 0.1 and
     90 bar like 16.
     1. Feed the ground's light the true column; keep the exaggerated
        one for the glow seen from orbit. Check the table stays stable
        and bright enough at 90 bar.
     2. Skylight strength as a knob (`SKY_FILL` is a constant 1), with
        Earth set by eye to fill more than today.
     3. Scale the fixed ambient floor (0.1 to 0.3 with day and night off)
        by the air, down to starlight without any.
     4. Haze beside dust: see "Haze materials" below.
     5. Exposure that adapts slowly, or thick air is only dark.
     Check with pictures of one slope at 0, 0.01, 1, 10 and 90 bar, at
     noon and low sun.
   - **Lakes with real shores** (owner, 2026-12-19, from a screenshot at
     349 km): a lake is drawn by tinting its whole cell blue, or the colour
     of salt where it has dried (`render/colors.rs`), and cells blend, so
     lakes are soft blue smudges. Instead, take water out of the ground
     colour and fill the lowest drawn ground first, up to the share of the
     cell the sim says is lake. Shores then follow the terrain and are
     crisp, as the sea coast is, with the sea's water look. They must not
     move with zoom. Dried basins get the same shore around salt flats.
     Two kinds of blue show today: those soft lakes above sea level, and
     crisp-edged pools inland where the ground lies below sea level, drawn
     as sea. Both should look like one kind of lake. Decide whether a
     closed basin below sea level fills to sea level at all, or only as far
     as its rain and rivers allow (Death Valley, the Dead Sea). Rivers
     should reach the shores, and not run in straight lines from cell to
     cell.
     Wetlands (W) use it later: a ragged, half-wet fringe where water and
     plants mix, darker and greener than open water.
   - **Mountain shadows from horizons** (owner, 2026-12-19), with the item
     above: slopes only darken by facing today, so peaks cast nothing. Work
     out from the terrain how high the horizon stands in each direction,
     and shade where the sun is below it, softly. No ray tracing, so it
     runs on any card. The horizons also say how much sky a spot sees,
     which the skylight can use. Start from phase 1 of the
     [older light plan](deprecated/light-weather-water.md), checked against
     the adaptive grid and the 3x relief. It must not pop as tiles change.
4. **Aurora, first version: done, merged 2026-12-19** (cf12b5a; owner,
   2026-12-18: soon, as spice): phase 1
   of the [aurora plan](deprecated/aurora.md#phases), driven by knobs, plus
   the view from the ground, since there is one world to zoom through now.
   No sim changes. Budget: under 0.3 ms at 4K. The field as a sim stock
   and the story hooks come later. Details
   ([worklog](../worklogs/2026-12-19-aurora-v1.md)): drawn as geometry (strip mesh, no marching): orbit +0.09, limb +0.11, pole +0.24, ground +0.33 and over the oval +0.34 ms at 4K. Ground and over miss the 0.3 budget by a little; open: trim those.
5. **Tick profile and savings: done, merged 2026-12-19** (b16ac65). After G1 the median tick is
   141.9 ms against a limit of 145 ms after W, and G2's cold phase solves
   the ice twice per tick (12.4 ms each, limit 20 ms for ice).
   Done on `tick-savings` (worklog 2026-12-19): results-neutral, 134 → 114 ms
   median (mean of 3 runs; the median run is 115.7). Small-drift options
   (life or ice cadence 2, `ice_iterations` 4) measured and not taken; open
   decisions in the worklog.
6. **Order (owner, 2026-12-20):**
   - [ ] Rock colour bands (step 3, "painted badlands"): paused, retry noted
     there.
   - [x] Cleanup pass, first batch (step 11): done 2026-12-20.
   - [x] Procedural plants (step 10): merged into `master` (plan steps 1–7;
     awaiting live visual review and 4K timing).
   - [x] Rock hardness in the sim (10a, part 1): merged into `master`
     ([worklog](../worklogs/2026-12-22-sim-g2-w.md); reuses existing
     `materials.toml` `k`/`sc`/`joint_m`).
   - [x] **G2**: glacial and river erosion, using that hardness: merged into
     `master` ([worklog](../worklogs/2026-12-22-sim-g2-w.md); includes
     cold-phase deglaciation, margin mask, and fjord/basin connectivity
     helpers; cryosphere 17.18 ms in release vs 20 ms target).
   - [x] Procedural rock faces and erratics (10a, part 2, and the boulders
     of step 8): meshes, scatter, and live `sim_bridge`/`simthread`
     `till_source` wiring merged into `master`
     ([worklog](../worklogs/2026-12-22-sim-g2-w.md); WGSL mirror of
     `bench_relief_factor` still open for L1-4).
   - [x] **W** (wetlands): merged into `master`
     ([worklog](../worklogs/2026-12-22-sim-g2-w.md); `wetland_fraction`,
     Clymo `peat_m`, `ground.rs` switched off legacy estimate, and sim side
     of barrier beaches/spits; barrier strip drawing open).
   - **With W: barrier beaches and spits** (owner, 2026-12-19; New England
     is the target: Cape Cod, Plum Island). The sim already scores each
     shore for barrier islands from sand, waves, gentle slope, a wide shelf
     and small tides (`coast.rs`, `data/coasts.toml`), but the score only
     tints the shore. Use it to shape the ground:
     - long, thin strips of sand, a few hundred metres to a few kilometres
       wide, close to shore and broken by tidal inlets. Real ground, so you
       can zoom down and stand on one; it must not move with zoom;
     - spits growing from headlands the way the waves push the sand (the
       sim has onshore wind, but no transport along the shore yet);
     - a shallow lagoon or salt marsh behind, shared with W;
     - later: they move inland as the sea rises, and are left as beach
       ridges when it falls.
     Needs the lakes' shores first, and land this narrow is far below a
     cell, so it is drawn detail shaped by the cell's score.
7. **Planet age and a brightening Sun** (**in progress** — Gough Sun, O₂-derived
   ozone shield/UV, and land UV stress gating landed 2026-12-22;
   [worklog](../worklogs/2026-12-22-step7-early-earth.md)), before any tuning (owner,
   2026-12-18): the Sun is a fixed 1361 W/m² today, so a young world gets
   modern sunlight. The other missing pieces of early-Earth phases 0–1
   are listed in the
   [review](deprecated-review.md); decide which of them T also needs when
   this step starts. **Ozone goes here** too, since it decides when life
   reaches land, and the **nutrient stocks with their space sources** if
   they are ready, so that T tunes them once (see "Ozone and elements from
   space" below). Check the review's list of regular-grid leftovers
   too, so T doesn't tune rates that depend on sample spacing. Then **T**
   (tuning) and **V** (verification).
8. **L1-3** (pace), then **L1-4** (band 0 and 1 drawing), with boulders
   and glacial erratics: their rock comes from G2's till source record.
   **The ground must give a sense of scale** (owner, 2026-12-18, after
   flying the 3× relief build: decent, but boring, and the octave noise
   gives no sense of scale). Noise summed over octaves looks alike at
   every size. So the look has to come from things with a real size that
   change with distance: pebbles and boulders, sand ripples, cracks,
   talus, rock layers, channels, dunes, valleys. Noise only varies those.
   Check: from screenshots alone, taken at 1.7 m, 100 m, 10 km and
   200 km, a viewer can tell which is which.
9. **Retire the focus patch** (L1-9): done 2026-12-20 in the cleanup pass
   (step 11, changes 1 and 2). L1-4 still needs its own rivers, rock and
   colour up close.
10. **Procedural primary producers in 3D** ([plan](plants-3d-plan.md),
    approved by the owner 2026-12-20 with its defaults). All knobs are in
    `roles.toml` `[plants]` unless named; `on = false` hides the plants.
    - [x] **Plan step 1**, one tuft on screen
      ([worklog](../worklogs/2026-12-20-plants-step1.md)). Owner: "a start,
      but it feels sad", so cheap parts of later steps came forward.
    - [x] **Plan step 2**, placement: fixed to the planet, in clumps of about
      3 m and 1 m, thinning out to 150 m, no rows (owner: "rows in the
      layout"). The order adapter is now in step 3 (merged into `master`).
    - [x] **Ground under plants**: baked ground textures on by default
      (owner, 2026-12-21; `graphics.toml` `ground_textures`)
      ([worklog](../worklogs/2026-12-20-plants-ground.md)).
    - [x] **Colour and tone**, first pass, subtle (owner asked,
      2026-12-21): dark bases, pale tips, dead blades, greener and drier
      patches ([worklog](../worklogs/2026-12-21-plants-life.md));
      `plant_mesh_mute` in `relief.toml`.
    - [x] **Plan step 7**, wind, with arching blades lit mostly as the
      ground ([worklog](../worklogs/2026-12-21-plants-sway.md)).
    - [ ] Owner to watch the motion live: pulses, judder, amount
      (`sway_max`), and whether grass should stop while paused.
    - [x] **Plan step 3** (merged into `master`, not yet visually
      reviewed at 4K; [worklog](../worklogs/2026-12-21-plants-forms.md)):
      shapes from each lineage's own height and form, adding stalk, crown and
      blob blocks with LOD0/LOD1 and order/habitus-driven scatter.
    - [x] **Plan step 4** (merged into `master`, not yet visually
      reviewed at 4K; [worklog](../worklogs/2026-12-21-plants-forms.md)):
      lineage tint, trait marks (`has_flowers`, `has_thorns`, `has_needles`)
      and baked vertex AO replacing `Scatter::base_dark`.
    - [x] **Plan step 5** (merged into `master`, not yet visually
      reviewed at 4K; [worklog](../worklogs/2026-12-21-plants-forms.md)):
      per-form ranges in `roles.toml` and hand-over to lineage-tinted far
      cover (`CellField::plant_rgb`, `PLANT_LINEAGE_TINT`).
    - [x] **Plan step 6** (merged into `master`, not yet visually
      reviewed at 4K; [worklog](../worklogs/2026-12-21-plants-forms.md)):
      mats (`PlantOrders::mat_rgb` fallback for `Layer::Crust` ground cover
      without 3D meshes) and subtle humus/moss tint in the litter.
    - [ ] Cost at 4K. Measured so far at 1600x1000: about 0.4 ms at eye
      height.

    Animals stay with L1-6 ([life roles](life-roles-spec.md)). The owner
    judges the three forms up close before more are added.

10a. **Erosion by rock hardness** (owner, 2026-12-20; order in step 6:
    part 1 after the cleanup and before G2, part 2 after G2). Erosion
    ignores the rock today: granite and mudstone wear at one rate, and
    nothing in the sim reads the beds' tilt; only plants and burrowers
    change erodibility (`update_erodibility`, `erosion.rs`). Two parts:
    1. **In the sim:** each rock type gets a hardness, and river erosion
       uses the exposed rock's; G2's ice uses the same value (plucking of
       hard jointed rock, scour of soft rock into basins). Cheap, but it
       changes worlds (hard regions stand higher).
    2. **In the close-up drawing (rock faces):** hard and soft beds wear apart below a
       cell, from the layers, tilt and hardness: mesas, cliffs and benches
       in flat beds, hogbacks and cuestas in tilted ones, ridge and valley
       in folds (with a3 above). The fine water flow went with the focus
       patch (`patch/landscape/hydrology.rs`, off); close-up rivers are
       still L1-4's to build.

11. **Modular design, library use and interfaces** (owner, 2026-12-18).
    **Moved up** (owner, 2026-12-20), before G2 (step 6). The review is done:
    [cleanup review](cleanup-review.md), 15 ranked changes; numbers below are
    its own. First batch (owner, 2026-12-20: on the roadmap), one small change
    at a time, each with the same worlds and pictures before and after:
    - [x] **1** Remove the focus patch from the viewer: done, merged
      2026-12-20 ([worklog](../worklogs/2026-12-20-cleanup-patch-viewer.md)),
      -1,644 lines, 4 textures and 2 uniforms fewer, same pictures and frame
      times. The bench still writes empty patch fields (item 2 can drop
      them).
    - [x] **3** Name positions and heights by what they are measured from:
      done, merged 2026-12-20 ([worklog](../worklogs/2026-12-20-cleanup-names.md)).
      Suffixes `_w`, `_pc`, `_up`, `_m`, documented in `FRAMES_WGSL`; two
      conversion functions; tests fail on the blue-circle mistake. Open:
      heights (`tex_m`, `g.topo.y`) documented, not renamed; aurora's
      `out.world` is planet-centred; the moon shader not checked.
    - [x] **4** Describe the cell record once, for Rust and the shaders: done,
      merged 2026-12-20 ([worklog](../worklogs/2026-12-20-cell-record.md)).
    - [x] **2** Remove the patch from the simulation: done, merged
      2026-12-20 ([worklog](../worklogs/2026-12-20-cleanup-patch-sim.md)),
      -2,878 lines, world hashes identical. Faults, karst and their grid
      now live in `landforms/`; `setting_at` in `ground.rs`; test
      `no_patch.rs` guards against its return. Open: four tests that built
      a patch went with it, so karst routing, `rock_solubility` and
      strike-slip offsets are untested (restore on a plain
      `local_grid::Grid`); the bench still writes empty patch fields.
    - [x] **5** Split the simulation's step into one function per process:
      done, merged 2026-12-20 ([worklog](../worklogs/2026-12-20-cleanup-step.md)).
      `step_with` 458 -> 81 lines; twelve processes in `world/step.rs`;
      world hashes identical on seeds 1-3; step time unchanged within
      noise (short bench only).
    - [x] **9** The viewer takes the planet's radius from the sim: done,
      merged 2026-12-20 ([worklog](../worklogs/2026-12-20-cleanup-radius.md)).
      `Globe::radius_m` came from no one (always Earth's); now each frame
      carries it, and the brush, crater rings, plumes, glints and aurora
      read it. Earth's pictures unchanged. Open: not yet seen on another
      size (the test world came out Earth-sized: `PLANETSIM_DATA` needs
      `--features sim-core/dev-data`, command in the worklog); the HUD
      altitude ladder's lowest tick still uses Earth's radius.

    **First batch done 2026-12-20.** The review's other changes wait for the
    owner's pick. The aims:
    - **Modules:** one clear job per crate and module. Start with the
      largest: `crates/sim` (about 40,000 lines) and `app` (about
      26,000), and the later crate splits the
      [replan](replan-human-scale.md) leaves to the end of a layer.
    - **Libraries:** list what we wrote ourselves that a maintained
      library does as well. Swap only where it keeps results the same on
      every machine (the sim's own maths is there for that), costs no
      speed, and has a suitable licence. Look for unused dependencies too.
    - **Interfaces:** small, documented public surfaces between crates,
      with everything else private, and dependencies that run one way. The
      viewer should read the sim through a few defined types.
    - **How:** review first, as a short ranked list for the owner, then
      one small change at a time. Behaviour stays the same: world hashes
      and tests before and after, and frame, tick and build times no worse.

Steps 8 and 10 are there to make the close views richer with "plants" and
erratics, without rushing (owner, 2026-12-18). F and the rest of L1-5 to
L1-8 come after, in an order still to be set. Beside it:
port `ui-rules`' seven commits by reapplying them, not by finishing its
half-done merge.

**Life by orders** (owner, 2026-12-18, "less granular and samey"): **first
part done, merged 2026-12-19** ([plan](life-orders-plan.md),
[worklog](../worklogs/2026-12-18-life-orders.md)). The simulation now keeps
orders, with species as numbers below them, drawn by name on demand. At
500 Myr on seeds 1–3: near-copies 2–9 % (were 61–68 %), 60–87 distinct
orders (were 32–37), 106–137 kinds alive (were at the limit of 240). Left:
- No grazers: the trait that makes a consumer is `predation`, so every
  consumer counts as a predator and the pyramid skips a level.
- Own way of life is 74–82 % of kinds; the target is 90 %.
- `deep_sea` is hidden by `sunlit_sea`; shore, fresh water, ice, brine and
  subsurface stay closed until the regions carry their fields.
- Rename `Lineage` to `Order` in the code, as its own commit.

**Graphics settings in one config, then a menu and a launcher** (owner,
2026-12-19). Today `app/assets/graphics.toml` holds only `tile_px`. The
rest is fixed in code (edge smoothing and bloom in `render/globe.rs`) or
reachable only through `PLANETSIM_*` variables (window size, screen,
fullscreen, vsync, frame limits).
1. **Config**, once the ground view branch is merged: it adds the first two
   new settings, `antialiasing` and the ground textures switch. Move the
   rest into `graphics.toml`, through one settings type that states each
   setting's choices, range, default and whether it needs a restart.
   Variables stay as overrides for one run. Content such as `aurora.toml`
   and `theme.toml` stays where it is.
2. **The player's choices** go in a separate file outside the shipped
   assets, so a new build never overwrites them (proposed). Order: shipped
   default, player's file, variable.
3. **Menu** in the app, later: built from the settings type, not from a
   second list, and applied live where that is possible.
4. **Launcher**, after the menu: reads the same type and writes the same
   file. Open: its own program, or a first screen in the app.

**Topographic map view** (owner, 2026-12-19: bumped up; now, beside the
ground work, on its own branch). From
[growth directions §5](growth-directions.md#5-readable-maps-and-modes).
1. **First version: a contour overlay: done, merged 2026-12-20** (4afd68d;
   T, View menu; off by default),
   drawn over whatever layer is showing, on the globe, the flat map and
   down to eye level. Settings in `app/assets/topo.toml`, inks in
   `palette.toml`'s `[contour]`.
   - Heights are the real ones, not the exaggerated drawn ones; lines come
     from the drawn ground's height.
   - Spacing follows the zoom in nested steps (x5: a heavy line every fifth),
     lines are added between old ones and none move; the altimeter names
     the spacing in use.
   - Constant width on screen, faded where crowded (no moiré), the coastline
     as the zero line; land only: no lines over the sea (owner: they
     outlined waves) and none over lakes; ink picked from the ground under
     it, with a floor so the night side reads.
2. **Later:** a map *layer* of its own: height tints in steps, light hill
   shading without textures, clean rivers, ice and lakes; heights written on
   the heavy lines, names of peaks and seas, watersheds, the fully
   schematic mode with plate symbols. Contours that follow the ground
   textures' fine relief at eye level (today they follow the drawn mesh).

**Small fixes seen from space** (owner, 2026-12-19, from a night-side
screenshot at 18,476 km, 4K; none touches the ground shader):
- [ ] **Aurora ends:** the southern ring stops at full height at both ends
  instead of thinning out as it curves behind the planet, and the northern
  one shows some red past the rim at its left end. Check it together with
  the small crumpled end left open when the aurora was merged.
- [x] **Blue step in a circle**: fixed, merged 2026-12-20
  ([worklog](../worklogs/2026-12-20-blue-circle.md)). The sunlight took the
  distance to the camera for the ground's height, so ground more than a
  planet radius away got white light instead of low-sun gold.
- [x] **Square corners in thin sea ice**: fixed, merged 2026-12-20
  ([worklog](../worklogs/2026-12-20-sea-ice.md)). Floes and leads
  (`sea_ice_*` in `relief.toml`), from the sea cells' own temperature and the
  live freezing point; no waves or whitecaps on ice. Not timed yet; the bench
  view `sea-ice-38km` shows snowy land and needs moving.
- [ ] **Stars** look like soft, blurry squares at 4K. They should be sharp
  points, sized by brightness, without flicker as the camera moves.
- [ ] **Panels:** Altitude and Forecast float over space at the lower left,
  with a tiny empty box below them, and the bottom bar is empty when the
  pointer is off the planet. Give rolled-up panels a tidy home at the
  edges and hide the empty ones.

**Stars** (owner, 2026-12-19: start with invented, then consider the
rest). Today about 9,000 invented stars are painted into a cubemap
(`render/sky.rs`), which stretches into squares at 4K.
1. **Invented, realistic, per seed:** each star its own point, with the
   real naked-eye mix of brightness and colour and the band of the galaxy.
   Includes the "Stars" fix above. No real constellations.
2. **Drift** (consider). Nearby stars pass at about 40 km/s, 40 parsecs per
   Myr, so most of the naked-eye sky is replaced within some 10 Myr. At
   0.25 Myr a step, true drift would make stars jump 5 to 20 degrees a
   step: a swarm. So slow it down as a knob, smooth between steps, or let
   stars fade in and out.
3. **Supernovae** (consider). Ordinary ones shine for months, thousands per
   step across the galaxy, so they can't be shown one by one. Close ones
   can be events: within about 10 parsecs perhaps one or a few per Gyr,
   with ozone loss and harm to surface life as a sim decision. Show a
   flash that outshines the stars, then a fading nebula.
   Also a drafted action: [the supernova card](growth-directions.md#9-actions-as-a-roguelike-not-an-rts-budget)
   (owner, 2026-12-19).
4. **Slow change over 4.5 Gyr** (consider, small): about 20 trips round the
   galaxy. The mix of stars hardly changes; passing through star-forming
   regions gives spells with more bright blue stars and nebulae.
The rates are from general knowledge: check them against sources first.

**Ozone and elements from space** (owner, 2026-12-19). Sim work, with the
nutrient stocks (N:P:K plus traces, S4 in the [review](deprecated-review.md));
results change, so each lands as its own step with a drift table.

*Ozone.* **Base built (`f248f64` + `step7-uv-life`, 2026-12-22;
[worklog](../worklogs/2026-12-22-step7-early-earth.md)).** Derive a shield from oxygen: it rises steeply at low oxygen
and is nearly full well before today's level. UV at the ground follows from
it, the star and the air. Bare land feels UV through lineage UV tolerance
(`pigment`, `Armor`, `Burrowing`), gated at `surface_uv > 1.05` so modern-Earth
worlds stay unchanged; shallow water is not yet separated from `Habitat::Sea`. Then
things that damage it for a while: a nearby supernova, big impacts, flood
basalts, flares when the magnetic field is weak. One value for the planet
first, by latitude later.

*Space sources of trace elements*, feeding the same stocks as rock:

| Source | Brings | Pattern |
|---|---|---|
| Cosmic dust | iron, nickel, a little of everything | steady, thin, everywhere; matters most far out at sea, where dust from land is scarce |
| Iron and stony impacts | nickel, cobalt, iridium and other metals, reactive phosphorus | a patch around the crater, a thin layer worldwide for big ones |
| Comets | water, carbon, nitrogen | mostly early |
| Early bombardment | most of the metals left in the crust | the starting stock |
| Nearby supernova | a faint trace only | a marker layer, not food |

- Amounts are tiny beside weathering for phosphorus, so the steady supply
  should stay small; the interesting part is early worlds and big impacts.
- Keep the stocks to a few elements that limit life (iron, molybdenum,
  nickel, cobalt); data in TOML. Iridium is only a marker.
- Big impacts leave a thin layer in the rock columns, so an old impact can
  be found in a cliff later, as with the exposed beds.
- All shares and rates to be checked against sources before coding.

**DLSS as a graphics setting** (owner, 2026-12-19; after the ground is
fast enough without it, with the graphics config): draws at about two
thirds of the resolution and scales up, RTX cards only, off by default.
Bevy has it behind its `dlss` feature. Before starting, check what the
build needs (NVIDIA's SDK), its licence for shipped builds, that it works
on our Vulkan setup, and that it needs MSAA off. Judge trails behind
animals, rivers and the aurora, and the sharpness of the panels. The speed
target (16.7 ms at 4K) must be met without it.

**Haze materials** (owner, 2026-12-19; future, after "Shadows filled by
the air"): dust, smoke, sulphur and water vapour each look different.
Today only dust has its own optics, as constants in `render/skylut.rs`.
- **One table** (TOML), a row per material: scattering and absorption per
  channel, how strongly it scatters forward, layer height, and how it
  swells in humid air. The sky table, the sky, the ground haze and the
  shadows' fill all read that table, so a mod can add a haze.

| Haze | Look | Source in the sim |
|---|---|---|
| Dust | ochre, wide glow round the sun, low | dust field, exists |
| Smoke | brown-grey, darkens, bluish when thin, red sun | wildfires exist; needs a smoke amount that drifts and rains out |
| Sulphate | milky white, high up, vivid sunsets; pale yellow when thick | volcanism exists; needs a sulphur stock |
| Water | white to grey, low, whitens distance in humid air | air moisture, exists |
| Organic | orange, high up | methane and CO2 exist; forms when methane is high against CO2 |

- Sulphur dioxide itself is nearly clear: the haze is the sulphate
  droplets it turns into.
- **Local or global:** today's dust is one value for the whole planet.
  Smoke, dust and fog need a coarse map; sulphate and organic haze can
  stay global or by latitude.
- **Cost:** mix the materials into one set of optics per place before the
  haze march, so the pixel cost stays about what it is now.
- Once the amounts are stocks, they can feed back on climate (volcanic
  winter, smoke cooling), as a separate sim decision.

**Aurora on the sea** (owner, 2026-12-19: "much later", undecided).
Suggested: yes near the water, barely from space.
- **Near the ground:** calm water seen at a low angle mirrors a strong
  aurora as long, blurred green streaks. Wind breaks it up into a faint
  glow. From orbit the sea, seen from above, mirrors only about 2 %.
- **How:** the sea already mirrors the sky table, but the aurora is drawn
  as its own mesh and isn't in it. Look up a small, soft map of the
  aurora's brightness in the mirrored direction, blurred by the waves, on
  night-side sea only. No second drawing of the curtains.
- **Goes with it:** the same map can cast a faint green light on snow and
  ice, which may show more often than the reflection.
- After the real lake shores, so that still lakes mirror it too.

**Music layer** (owner, 2026-12-19; not placed in the order yet): Philip
Glass-style arpeggios steered by walks on a high-rank elliptic curve. See
"Music layer" under sound design in [DESIGN](DESIGN.md). The owner's project
[Infinite Glass](https://github.com/John-Schreiber/infinite-glass) already
plays this music (owner, 2026-12-20), so start from it. First step: a small
bridge that lets the planet steer it over its control port, to judge the
mapping by ear. Then port its composer to `crates/audio`. It needs little
from the rest.

**Unsafe code check** (owner, 2026-12-18; small, any time no other branch
is mid-build): no crate of ours has `unsafe` code (searched 2026-12-18),
and it should stay in libraries. Only `crates/audio` enforces that today.
- Set `unsafe_code = "forbid"` once under `[workspace.lints.rust]`, with
  `[lints] workspace = true` in every crate, and drop audio's own line.
- If a library's macro needs an exception (`forbid` allows none), use
  `deny` for that crate and say why next to it.
- Add a test that fails when a workspace crate doesn't inherit the lints,
  so a new crate can't slip past.
- If we ever need `unsafe`, look for a library first, and otherwise ask
  the owner.

## Work order (from 2026-12-11)

Detail, reasoning and the per-step checklist (maintenance, code
organization, Rust / data / Luau split) are in
[replan-human-scale.md](replan-human-scale.md).

Valid, current items from the previous queue are pulled in where they
fit (owner, 2026-12-11). The rest wait for the review.

| Step | What | Pulls in from the previous queue | Status |
|---|---|---|---|
| **0a** | Baseline fixture on today's master: `compare` statistics on three seeds, step time, frame bench | frame bench views, `perf-baseline`, `tests/earth_baseline.rs` (S1) | done (f0c666c–3179ea7; fixture in `crates/sim/tests/fixtures/`, harness `cargo ex baseline`, [worklog](../worklogs/2026-12-11-baseline.md)) |
| **0b** | `sim-space` crate: adaptive cube-sphere quadtree (Morton keys shared with LoD tiles), shell columns, crust particles, sampling, one declaration per field, tendencies and a staggered scheduler (smooth pacing); runtime data loading (`PLANETSIM_DATA`), a published build and a headless checker, so build-free agents can run against a previous build | crate split (U3), `In<U>` units on every new field (DESIGN 17a), one source of truth (DESIGN 22) for field lists | done (merged 6cad6a2; [sim-space.md](sim-space.md) §15 status, §16 inspector: key B, Shift+B with LoD tiles; isotropy jitter 0.75; 13 decisions in the [worklog](../worklogs/2026-12-11-sim-space-impl.md)); published build and headless checker moved to 0c P1 |
| **0c** | Big-bang port on one branch: tectonics to particles, all sim modules and app readers to `sim-space`, each written as solve → tendency, plates as continuous rotation; delete the icosphere and rest-frame maps | thermostat audit (DESIGN 7a) as modules are rewritten; tectonic landforms B/C and collapse kept; forecast branches (DESIGN 15, F1–F3) and routing (DESIGN 16) ported; companion and audio readers | plan done ([port-plan-0c.md](port-plan-0c.md), merged d9c862f; 17 decisions for review, owner's eye on 1–3 leaf/climate/life levels and 9 Earth-like ocean ages); pre-tasks P1–P3 done (merged 84295cd: sim-space gaps G1–G5, G7–G10; knob defaults in TOML; `coasts.toml`; headless checker `planetsim-check` and published builds `scripts/published.ps1`; 14 decisions in the [worklog](../worklogs/2026-12-12-port-pre.md)); **port done, physics untuned, baseline red** (branch `port-0c`, merge into `0.2` approved by the owner 2026-12-13 with the baseline failing): sim and app on sim-space, icosphere and rest frames gone, tectonics on crust particles with the 5c plate lifecycle, stage 2 fields and schedule, cryosphere, regolith, fire and derived fields, step 10 cleanup and the play-feedback look fixes; snapshot FORMAT 34 with data and mod hashes. Red: `world_matches_baseline` (last full check after step 7, before 5c: 21 of 84 statistics out on seed 1 at 500 Myr; ocean mean age 142 vs 53 Myr, plates slow, 4.4 °C vs 11.7); a level 7 tick costs ~70 ms in release (plates ~22 ms against the plan's "a few", cryosphere ~15 ms), a level 7 forecast ~55 s, and at 4K the frame bench's close views take about twice 0.1's frame time (C5). Next, as task branches from `0.2`: tuning, optimisation (plates, forecast), the leftover 5c rows, and the worklog's other open rows ([what is left](../worklogs/2026-12-12-port-0c.md#what-is-left-of-0c-plan-pass-2026-12-13); [ice-opt](../worklogs/2026-12-13-ice-opt.md)). Open decisions below |
| **0d** | Adaptive stored refinement, tuned to the baseline; determinism and cross-platform hash; pulse test and tick cost spread | climate cadence (T2, T4) and gyre cadence calibrated once here; T11 made moot; cross-platform check (DESIGN 17); Level 7 question answered by refinement | **done** (D1–D4): **D1** (`d1-crust-grid`, merged e814bba; [worklog](../worklogs/2026-12-13-d1-crust-grid.md)), **D2** (`d2-mesh-indep`, merged 6071b1c; [worklog](../worklogs/2026-12-13-d2-mesh-indep.md)), **D3** (`d3-refinement`, merged 0b61568; [worklog](../worklogs/2026-12-13-d3-refinement.md)), **D4** (`d4-pacing`, merged 8adbe8b; [worklog](../worklogs/2026-12-13-d4-pacing.md)). **H1** (globe draws the tree / L1-2b; `h1-globe-tree`, merged 998821c; [worklog](../worklogs/2026-12-13-h1-globe-tree.md)) **done**. **L1-1** (layer 1 foundations; `l1-1-foundations`, [worklog](../worklogs/2026-12-13-l1-1-foundations.md)) **done**. **L1-2** (viewed refinement to ~1 m; `l1-2-ground-view`, [worklog](../worklogs/2026-12-13-l1-2-ground-view.md)) **done**. **E1** (0e materials and rock columns; `e1-materials-columns`, [worklog](../worklogs/2026-12-14-e1-materials-columns.md)) **done**. **E2** (0e columns move and matter; `e2-columns-matter`, [worklog](../worklogs/2026-12-14-e2-columns-matter.md)) **done**. **G1** (0e ice on fine cells; `g1-ice-fine`, [worklog](../worklogs/2026-12-14-g1-ice-fine.md)) **done**. Next: **G2** ([port-plan-0d0e.md](port-plan-0d0e.md)) |
| **0e** | Shell layers: rock columns (with 0c), ocean, air | tier 1 geology record (S6) on the particle columns; data table H as the column generator; rock erodibility and albedo (rock to ground 6) | **in progress**: **E1** (materials permeability & interned `MaterialId` handles, `strata.toml` data table H, particle `Columns<RockLayer>` with `keep_top_m = 100 m`, bedding/joint orientation, `FORMAT 40` name-mapped snapshots, `ex column`; [worklog](../worklogs/2026-12-14-e1-materials-columns.md)) **done**, **E2** (dynamic column updates & closed `RockMassBudget`, `core:regolith_mix_*`, sub-grid depth exposure & rest-frame narrow bodies, `core:exposure_age`, rock erodibility & albedo knobs with 3-seed drift stated, viewer ground colour & `TileCtx` wired, `FORMAT 41`; [worklog](../worklogs/2026-12-14-e2-columns-matter.md)) **done**, **G1** (steady-state balance-flux ice solver passing Vialov dome at 1.83% summit / 5.86% RMS and 1 km valley glacier test, ice directly on adaptive leaves with `<1e-12` ice/ocean water conservation across refinement, `12.37 ms` release timing, `core:ice_margin` refinement criterion, `FORMAT 42`; [worklog](../worklogs/2026-12-14-g1-ice-fine.md)) **done**; next: **G2** ([port-plan-0d0e.md](port-plan-0d0e.md)) |
| **1** | Human scale: band 0 spec and scenes, viewed refinement to ~1 m, microclimate, placeholder life by role, marks (craters first), band 0 bench and planet-size cap, retire the focus patch, interpolation one tick behind with eased discrete changes and a pace controller | display delay and ease (T6, T8), `smooth.rs` cut to a fallback; impacts plan steps 1 and 5 (`CRATER_RATIO`, craters that stay); rock to ground chain re-pointed to samples; close-up look goals; G3's close-up shader budget as the band 0 budget; G0's generated shader constants for the Rust twins; vegetation B as role placeholders; camera keys and feel (DESIGN 25) | specs and build plan done ([layer1-plan.md](layer1-plan.md), 9 steps K1–K9); **in progress**: **H1 / L1-2b** done (998821c), **L1-1** (Foundations: `sim-detail`, Layer 1 tables & checker, `materials.toml`, `scenes.toml` + `ex scenes`, derived fields, Luau hooks; K1 green, [worklog](../worklogs/2026-12-13-l1-1-foundations.md)) **done**, **L1-2** (Viewed refinement to ~1 m, f64 floating origin, 1.7 m/0.4 m camera, split-domain limit surface twin, `TileCtx` cache, patch off by default, band 0/1 bench views; K2 green, [worklog](../worklogs/2026-12-13-l1-2-ground-view.md)) **done**; next: **G2** (0e) / **L1-3** |
| **Mod perms** | Mod permissions pass: which core fields and rows mods may write, `write_policy` default, grants (owner: after the sim core works) | data-schemas decision 9 | after 0d |
| **Review** | Re-evaluate the rest of the previous queue in the new context; rewrite layers 2–5 | everything not pulled in | after 1 |
| 2–5 | Bands outward, game, life, graphics (provisional) | see the replan's layer lists | provisional |
| Parallel | U1 (UI style: `ui-rules`' seven commits still to reapply); Early Earth phases 0–4 and 6 as box models (S2/S3, grid-independent); life measurements; owner actions B1–B6 | U1, S2/S3 box-model parts | as available |

## Open questions for the owner

- **Stored depth: equal cells or equally interesting cells?** (band 0
  [§7 question 1](band0-spec.md#7-open-questions); owner, 2026-12-12,
  unsure.) Uniform stored depth everywhere, or refinement where the
  world is interesting (relief, coasts, rivers, plate boundaries) so
  each leaf carries about the same amount of change. *0d D4 comparison
  done* ([worklog](../worklogs/2026-12-13-d4-pacing.md#equal-vs-adaptive-cells-comparison-baseline----compare-7-300-1)):
  at the same 98,304 leaves, adaptive costs +2.3% median tick
  (`96.90` vs `94.71 ms`), has tighter tail latency (`p99/median` 1.16 vs
  1.50), passes the pulse test, and puts 4.3× more leaves into coastal
  and mountain regions. *Default:* adaptive stands unless the owner
  prefers uniform (one setting in `refinement.toml`).
- Growth directions Q1–11, the replan questions, band 0 §7 and the
  decision lists: defaults accepted (owner, 2026-12-12). Pacing in time
  at band 0 and sound are deferred to later.
- **0c port, open decisions** (each has a default in force; reasons and
  reverses in the [0c worklog](../worklogs/2026-12-12-port-0c.md#owner-decisions-to-review),
  numbers in brackets are its "Decisions for review"):
  1. *Tendencies mostly deferred to 0d* (10, 37, 38): only fertility
     writes tendencies; climate, gyres, coasts, life and the cryosphere
     solve whole; the plate boundary solve isn't staggered. Default: 0d.
  2. *Interim plate rules:* the plate-soup guard stays after 5c (58, 66);
     `pole_alignment` 0, poles from forces (67); lifecycle thresholds are
     first guesses (68). Default: tuning.
  3. *Crust balance knobs* holding land near 0.22–0.24: subduction erosion
     0.0065 (59), hidden crust folds after 1 Myr (27), 1 Myr accretion
     pool (16), rates by node width (15). Default: tuning.
  4. *Rock columns and `materials.toml` handles* (20): done in 0e, E1.
  5. *The crust grid is the leaf space* (11): done in 0d, D1 (plates have
     their own crust grid).
  6. *Milestones and traits saved as indices and a `u128` mask*, not by
     id: with the data-schemas work.
  7. *Baseline level:* `world_matches_baseline` runs level 6, decision 1
     says 7; the ocean max age is still a band, not the `max` near
     280 Myr. Default: re-baseline in tuning or 0d.
  8. *Ice:* the explicit ice flow's 200-substep cap, not the climate, sets
     how much ice there is (100 substeps: −45 to −63 % ice volume,
     [ice-opt](../worklogs/2026-12-13-ice-opt.md)); PDD 1.83 m/K/yr (52);
     sea ice a temperature rule (49); planet cold (4.4 °C, ice 0.17 at
     500 Myr). Default: tuning, and an implicit, multigrid or RKL2 flow.
     ice-opt also took rounding-level drift for the face-once flow
     (revert 673c398 for the bit-identical one), runs the flow on one
     thread below 16k faces, and keeps `numerics.ice_substeps` 200.
  9. *App until layer 1:* the flat map and the globe↔map blend draw
     `refine.rs` over a render-only icosphere (33), lookup texels keep
     three leaves (32), the map keeps the vertex coast.
  10. *Look:* relief one fixed scale, 3× (71; was 15× until 2026-12-18); steep faces read texture
      at the displaced point (63); overhead contrast 1.5 (64); coasts per
      pixel on the tiles (65; at 4K it costs 1.6 ms at the globe and
      6.6–7.3 ms at 38 km and lower: 0c worklog, C5 bench); ground
      looks as shader constants (70).
  11. Accept as is unless the owner objects: clouds at 1 % until the air
      shells (55); scenario `level` is a cube level (2); app default level
      7 with a ~55 s forecast (34, 44); Restart and New seed build at
      `numerics.leaf_level` (72); a save opened with other data or mods
      loads with a notice, not refused (73).
  12. *Hand-synced copies still open* (CLAUDE.md): the 6000 m height
      code span (`shore.rs` and literals in `coast.wgsl`,
      `coast_tiles.wgsl`, `globe_vertex.wesl`, `globe.wgsl`), and the
      step literal `1e5` in tests and examples instead of
      `numerics.step_yr`. (The WGSL cube face table is generated since
      e237cae.)
- **Decisions taken while the owner slept, 2026-12-18/19** (each is in
  force; how to reverse it is in the worklog):
  1. *Pace of life:* the early game is slower. Forests come at 80–120 Myr
     (were 11–21) and fliers at 36–44 (were 10–23). Tool users come at
     359 Myr on seed 3 and not at all by 500 Myr on seeds 1 and 2 (were
     116–405). Is that too late? The knob is
     `life.innovation_species_exp`
     ([life-orders](../worklogs/2026-12-18-life-orders.md)).
  2. *What makes a new order:* only big innovations and changes of habitat
     or energy; small ones change the order in place, and orders that
     became copies merge (`life.merge_dt`). Credits pay for ways of life.
     Saves from before this don't load (format 43).
  3. *Ground triangles of 12 px* instead of 8 (`tile_px` in
     `app/assets/graphics.toml`), steep-face blend narrowed
     ([ground-view-speed](../worklogs/2026-12-18-ground-view-speed.md)).
  4. *Panels start rolled up* except the main ones (`rolled_at_start` in
     `app/assets/layout.toml`).
- Decisions from 0.1 still awaiting review are listed in the
  [previous roadmap](deprecated/roadmap-2026-12-06.md#open-questions-and-decisions-for-the-owner).

## Owner actions

Outward-facing, so agents don't do them:
- **B1. Pushing**: sessions commit locally, and the owner decides when to push.
- **B2. The agent signing key on GitHub**: until it is added, pushed
  commits show as Unverified.
- **B3. Remote builds on the Linux box**: proposed, not built. *Default:*
  not built. [crate-split](deprecated/crate-split-plan.md#open)
- **B4. The Linux half of the cross-platform check** for fb8456d onward:
  waiting for the 1Password SSH agent. *To close:* `pwsh
  scripts/crossplatform.ps1`. [perf-baseline](perf-baseline.md)
- **B5. Pre-push cross-platform hook** *(unattended)*: shipped, not
  turned on. *Turn on:* `git config core.hooksPath scripts/hooks`.
- **B6. The `iridium-units` parser bugs**: report upstream (owner: later).
  [units status](units-as-types-status.md#left-to-do)

## Settled

- 2026-12-18: planet age and a brightening Sun go in before tuning. The
  first 3D producer forms are tuft, branching stalk and cushion; mats are
  ground cover, not bodies.

- 2026-12-18: `0.2` is the main branch: `master` is fast-forwarded to it and
  the `0.2` branch is no longer used. The order is under "Next steps",
  with procedural 3D primary producers last.

- 2026-12-13: 0c merges into `0.2` as "port done, physics untuned" with
  `world_matches_baseline` failing (0c decision 1); tuning comes later.
  0d (adaptive refinement) and 0e (rock layers) come before layer 1.

- 2026-12-12: defaults accepted on all open questions and decision lists
  (growth Q1–11 leanings, replan shell counts 24/4/4, stored depth
  10–14 tuned in 0d, band 0 §6–7, sim-space, data schemas, baseline).
  Band 0 pace and sound wait for later.

- 2026-12-12: the 0c port plan's decisions are accepted as proposed,
  including level 7 leaves with climate at cube level 5 and life regions
  at level 4 (decisions 1–3), and Earth-like ocean ages (decision 9: the
  old-margin subduction backstop goes in if the oldest floor stays above
  300 Myr; the fixture's max-age entry becomes a bound near 280 Myr).
  Agents work overnight unattended: sensible defaults, documented, and
  continue past unknowns.

- 2026-12-11: the replan is the roadmap. Old saves need not load, and the
  migration may be a big bang. Shells, not a volume. Crust particles now,
  SPH later. Smooth pacing is a goal at every step. Valid items from the
  old queue may be pulled in. Branch `0.2`, with master tagged `0.1-alpha`.
- 2026-12-11: the game must be moddable without recompilation. Fields
  Rust needs are declared in Rust; fields only Luau uses are declared in
  TOML. Mods (data and rules) load in release builds too. Every id that
  data or Luau touches is namespaced (`core:`, `<mod>:`), with explicit
  patches for overrides and per-mod Luau environments.
- 2026-12-11: no core Rust field is writable by mods for now. A mod
  permissions pass follows once the sim core works.
- Earlier settled decisions: see the
  [previous roadmap](deprecated/roadmap-2026-12-06.md#settled-kept-for-reference).
