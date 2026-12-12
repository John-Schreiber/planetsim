# Light, weather and water: plan

> **Now (2026-12-05):** Partly done: phase 0 is in master (a55e82d). Phases 1–7 and the horizon wedge (DESIGN 24) are queued. See the [roadmap](../roadmap.md) for order and open decisions.

Plan only, 2026-12-04. Asked for: cheap, physical-ish and representative
weather and clouds, seen from the ground and from space; alpenglow; terrain
shadows at sunrise and sunset; optical effects in the air (diffraction and
refraction); better fire and lightning glow; rivers that aren't full-bright
straight lines; and an ocean that looks like water in the light. The goal is
the house rule: physically based and driven by the sim, with time and size
scales adjusted until they feel right.

## Ground rules for every phase

- **The sim drives it.** Every effect is gated on sim state: rain, moisture,
  wind, upslope, temperature, fire, discharge, dust, pressure. Nothing is
  decorative noise that ignores the sim. That is why the old clouds were
  removed.
- **Bake, don't compute per pixel.** Use tileable textures from
  `noisetex.rs`, rotated and scaled, plus small lookup tables. Don't stack
  fbm calls. Price each phase with `scripts/bench-frame.ps1` before and
  after it lands. Headroom at 4K is 1–3 ms (p99 14.7–15.6 ms), so the
  budget per phase is in the table at the end.
- **Viewer only.** Nothing here changes the sim or its determinism. The
  cloud cover is derived at frame prep (`prep.rs`) from fields the climate
  already has. The one place a sim change could follow (lightning starting
  fires) is marked as the owner's call.
- **Two clocks.**
  - *Display time* runs the globe's slow processes (cloud drift, fire
    fronts, waves) at the sped-up rate the waves already use.
  - *Wall-clock time* runs fast events (a lightning flash, a flicker), so
    they last about as long as they do in life.
  - Neither clock may beat or pulse: no
    periodic flicker, no regenerating patterns, and handover between
    generations rather than restarts.
- **Scale fudges are named constants** with a comment that gives the real
  value and the shown value: relief exaggeration in shadows, the sun's
  angular size for penumbrae, river width, and cloud height. This keeps
  "physical but adjusted" auditable.

## Phase 0: shared light. Sunlight through the air, and a sky table

Most of the rest depends on this. Today the ground's direct light is
`g.sun.w * diffuse * day`, where `day` is a smoothstep on `dot(up, s)`.
That gives white sunlight at sunset and a hand-made terminator. The
sea reflects a fixed blue `(0.06, 0.12, 0.22)`, and the ambient light is
a hemisphere that doesn't know the sky's colour.

1. **Sunlight reaching each point.** Multiply direct light by the sun's
   transmittance along the ray from the point to the sun. Use
   `air_sun_column`, which is already analytic and within 2 % of a
   numeric integral, plus `air_shadow` for the planet. Evaluate it at the
   point's *shown* height. Low suns then turn the light orange and red
   because the air absorbs the blue, and the terminator comes from physics
   instead of `wrap`/`day`. Cost: one analytic column per pixel. That's a
   few exp() calls, with no march.
2. **Sky table.** A small 3D table of sky radiance for an observer near
   sea level, indexed by (sun elevation, view zenith, azimuth from the
   sun), about 32×32×16 RGBA16F. Rebuild it on the CPU or in a compute
   pass with the existing `air_scatter` whenever the air changes
   (pressure, dust, colour). That happens rarely, so the table is not
   rebuilt per frame. Take a 1D **irradiance** row from it by integrating
   over the upper hemisphere, indexed by sun elevation.
   - Ground ambient = sky irradiance at this point's sun elevation. The
     ambient then goes blue at noon, pink and violet in twilight, and dark
     at night.
   - The sea and wet ground reflect the sky table in the reflected
     direction instead of a constant, so a sunset turns the sea red and
     gold.
   - Clouds (phase 5) use it for their skylight.
3. **Retire the hand knobs** that this replaces, or keep them as artistic
   trims set to 1: the `twilight` red band, the `fill` term in lit mode,
   and `wrap`. Lit mode (no real sun) keeps its own path.

Check: a sunrise sweep from the bench (a new view, "terminator") with
before and after shots. Also check that the noon colour hasn't drifted.

## Phase 1: terrain shadows and alpenglow

**Terrain shadows from horizon maps, not shadow maps.** Bevy's cascades
are disabled on the globe materials and are poor at planet scale. A
horizon map stores, per texel or vertex, how high the horizon rises in N
directions. A point is in shadow when the sun is below its horizon in the
sun's direction. Any sun position works without a rebake, which suits a
sunrise sweeping across.

- **Focus patch:** bake 8 azimuths of horizon elevation (two RGBA8
  textures) from the patch heightmap in `patchtex.rs`, at the shown
  exaggeration, when the patch's relief changes. That's 512² × 8 short
  ray marches on the CPU, well under a second in a background job. The
  shader interpolates the two nearest azimuths. For the penumbra, take
  `smoothstep` over the sun's angular size, widened with footprint so
  far ridges don't alias. Real size 0.53°; shown about 1–2° (a named
  constant).
- **Near field and globe:** the same 8 directions per vertex, computed in
  `prep.rs` from the cell elevations within a few hundred km. Mountain
  ranges then cast long shadows across plains at a low sun, seen from
  orbit. That needs one more packed word per vertex (8 × 4 bits is
  enough, since horizons are small angles).
- **Sky occlusion for free:** the mean of the 8 horizons is a cavity
  term, a better replacement for the current `cavity`. Deep valleys get
  less sky.

**Alpenglow** follows from phase 0 plus the horizons:

- *Low sun:* sunlight reaching a peak has crossed less air than the
  valley's, so it is redder (point 1 of phase 0, evaluated at height).
- *After sunset in the valley:* the peak's own horizon and the planet's
  shadow at its height (`air_shadow` with the shown radius) still let the
  sun through, so the summit stays lit after the valley goes dark. The
  dip of the horizon is about √(2h/R). At the shown exaggeration this
  dip is bigger than real, so summits keep their glow longer than in
  life. That reads right on screen.
- *The second glow* (purple light, after the sun is below the peak's
  horizon too): the twilight sky lights the snow, through the sky
  irradiance of phase 0. Snow's high albedo makes it show, with no
  special case.

Check: a mountain view at sun elevations of +5°, 0°, −2° and −5°, with
shots. Compare the colour sequence (gold → orange-red → pink → violet →
grey) against photographs.

## Phase 2: water that looks like water

Today: depth colours chosen by hand, a GGX glint with F0 0.02, a fixed
sky term, and foam from three noise taps.

1. **Sky reflection** from the phase 0 table, weighted by Fresnel at the
   wave normal. This is the largest single change: grazing views reflect
   the horizon sky, and sunsets colour the sea.
2. **Water colour from absorption and scattering.** Light enters, is
   absorbed per channel, and scatters back. Use pure water's absorption,
   red ≈ 0.45 /m, green ≈ 0.06 /m, blue ≈ 0.02 /m. Add backscatter from
   particles and plankton (`life.z`) and silt (`mud`) as extra
   coefficients, not as colour mixes. In shallows, the bottom albedo
   (sand or rock from the coast weights) shows through, times
   exp(−2·a·depth). This gives turquoise over sand and teal-green in
   blooms, and makes the deep ocean nearly black-blue, from one formula
   and per-channel numbers. The sim's depths are coarse and the shelves
   are wide, so scale shallow depths by a named constant to keep the
   bright band near the coast.
3. **Light through the crests** (subsurface scattering): when looking
   toward a low sun, thin steep crests let green-blue light through.
   Term ∝ `waves.crest` × pow(saturate(dot(v, −s)), 4) × transmitted
   sunlight × a water colour. It costs nothing; the inputs are already
   there.
4. **Glint coloured by the sun's transmittance** (phase 0), so the glint
   is gold and then red at sunset. Include **phase-scaled moonlight on the
   planet's night side and ocean moon glint** (`DESIGN 23` / `G4`), plus
   **daytime moon visibility** through the foreground sky scattering (sunlit
   lunar face visible against the daytime sky, dark side blending into the sky)
   and **lunar phases** driving moonlight, tides (`DESIGN 28`), and a HUD
   phase readout.
5. **Foam:** a baked foam tile (one more `noisetex.rs` layer) instead of
   three value-noise taps, placed by the same wind bins as the waves.
6. **Shallow caustics:** optional and close-up only. Use a baked looping
   caustic tile on the sea floor in depths under about 10 m, faded by
   absorption.

Check: sea views at noon, at sunset with the sun ahead of the camera and
behind it, and over the shallows. Price the frame: this mostly replaces
existing work, so it should cost under 0.5 ms.

## Phase 3: rivers

Today the rivers are `Gizmos` lines from cell to cell. They are unlit,
the same width at every distance, straight between cell centres, and
glow at night.

1. **Ribbons, not lines.** Build a triangle-strip mesh per river from the
   drainage reaches (`frame.rivers`) on the sim's update, not per frame:
   - smooth curves through the cell centres (centripetal Catmull-Rom);
   - meanders on low slopes. Add sinuosity from slope, with amplitude a
     few channel widths and seeded per reach so it never moves;
   - width from discharge by hydraulic geometry, w ≈ a·Q^0.5, where Q is
     the sim's discharge. That sets each river's width *relative to the
     others*, so trunks are wider than tributaries;
   - tributaries taper into their junctions.
2. **Exaggerated width** (owner, 2026-12-04: physically inspired but
   real feeling, so exaggerate). Real rivers vanish from orbit; here the
   drainage should read at every height. Shown width = real width ×
   `RIVER_EXAGGERATION(altitude)`:
   - close up it is near true scale (a factor of 1–2), so rivers sit in
     the patch's channels;
   - it grows with camera height, the same way the relief exaggeration
     does, so from the globe view the big trunks are 2–3 px and the
     smallest drawn tributaries about 1 px. Tune it by eye from the bench
     views, and keep it a named constant with the real width in its
     comment.

   Ramp the factor smoothly with height so widths never jump while zooming
   (see the morphs in `docs/frame-4k.md`). Rivers whose shown width still
   falls under a pixel use coverage alpha (width ÷ pixel width), the same
   trick that keeps the fire fronts' total light. That way exaggerated
   rivers stay lit water rather than full-bright lines, and
   the smallest fade out instead of flickering.
3. **Shaded as water:** the same water function as phase 2 (sky
   reflection, glint, silt colour from the catchment's `mud`), lit by the
   sun. They go dark at night and catch the sunset, and they show where
   the light reflects off them. Use a depth test with a small bias
   instead of `LIFT`. The vertex shader places them on the shown ground
   the way the globe does, so they follow the relief and the map morph.
4. **Hand off to the patch** within the focus patch, where `patchtex.rs`
   already draws its own rivers. Fade the ribbons out over the patch rim,
   in the same cross-fade as the near field.
5. The flat map and the precipitation layer can keep simple lines, but
   with the coverage alpha.

Check: a river basin from orbit, from 150 km and from the lowest camera,
by day and at night.

## Phase 4: fire, lava and lights that glow

Today the glows are additive, colours are chosen by hand, and they only
show at night (`night` mask).

1. **Blackbody colours.** A small 1D table of the blackbody colour
   (normalized) against temperature:
   - flame front about 1200 K, orange-yellow;
   - embers about 900 K, deep red;
   - lava, from 1100–1450 K by composition (basaltic hotter and more
     yellow than felsic) down to its crust;
   - city lights stay sodium and incandescent warm.
2. **Day glow, on a budget** (owner, 2026-12-04: "let's try it, but it's
   not worth much perf overhead"). Drop the night mask and add emission at
   its real-ish brightness. By day the sunlit ground swamps it, as it does
   in life, and dusk shows it gradually. Exposure does the work the mask
   used to do.

   Removing the mask has a cost of its own: today the noise in
   `wildfire()` and the lava field only runs on the night side, and
   without the mask it would run on every sunlit fire pixel too. To keep
   the cost near today's, skip the glow wherever it can't show. Compare
   the cell's *largest* possible emission (fire activity or `glow_raw`,
   from the per-vertex value with no noise) with the sunlight on the pixel
   (`ndl` × the sun's transmittance from phase 0). Run the noise only when
   that ratio is above about 2 %. That limit is a named constant.

   The result:
   - by day, only the hottest lava and the biggest fire fronts are
     evaluated, and they show as faint orange;
   - at dusk the glow comes up gradually;
   - at night the cost is the same as today.

   Price it with the bench: the fire demo at noon should be within 0.1 ms
   of the masked version. If it isn't, keep day glow for lava only, which
   covers far fewer pixels.
3. **Smoke and glow above the fire.** Burning country gets a smoke column:
   an aerosol term added locally to the haze in `air.wgsl`, with fine
   particles (Mie g ~0.6, bluish when thin and brown when thick). That
   ties in with the "dust and smoke coloured by their source" plan in
   `docs/frame-4k.md`. At night the smoke is lit from below by the fronts,
   giving an orange glow that spreads downwind and is wider and softer
   than the fronts. Cheap approximation: in the aerial-perspective step,
   add fire emission × local smoke depth × a wide falloff, taken from the
   same per-vertex fire value.
4. **Lava** the same way: the glow lights its own steam and gas plume.
5. **Bloom:** keep the threshold at 1. Emission above 1 should come from
   temperature, not from a gain knob.

Check: the `PLANETSIM_DEMO=fire` shots at midnight, at dusk and at noon.

## Phase 5: clouds and weather (approved, with a feel and budget gate)

The old clouds were removed because they looked aphysical, expensive and
decorative. Owner, 2026-12-04: yes to sim-driven clouds **if they can be
made to work on a budget and feel good**. If the owner likes them enough,
make room for them with other speedups instead.

**Prototype first, then decide.** Before building the full phase, put
together the cheapest version that answers "does it feel good?":

- cover and type per cell from prep;
- the shell seen from space only;
- one texture read per pixel;
- sunlight through the air (phase 0) and Beer–Lambert, with no ground
  shadows and no view from below.

Show it on the globe view and at the terminator with before and after
shots, and price it with the bench.

- **Feels good and fits** (about 1 ms or less): build the rest of the
  phase.
- **Feels good, too costly:** make room first:
  - the mottle, crowns and snow-line texture merge (about 3 ms, open in
    `docs/frame-4k.md`);
  - fewer haze samples;
  - drawing the cloud shell at half resolution and upscaling it (clouds
    are soft, so this hides well).
- **Doesn't feel good:** stop, and keep phases 6–7 on their cloudless
  fallbacks: lightning lights the haze, and rainbows are gated on rain
  alone.

**Cloud state per cell, derived at frame prep** (no sim change), from what
the climate already has: `precip_m_yr`, `moisture`, `upslope_m_s`,
`blocking`, `temperature_c`, `wind`, `sst` and the Hadley-cell position
(subsidence):

- **cover** 0–1: rises with moisture and rain, with uplift (orographic
  and frontal), and with the ITCZ. Subsidence zones are clear, except for
  the marine stratocumulus decks over cold upwelling sea (`sst_anomaly`
  < 0 and `upwelling_k`), which are the brightest clouds on Earth seen
  from space and come from the sim's own currents;
- **type:**
  - stratus/stratocumulus: stable, cold sea;
  - cumulus: warm, moist, weak uplift;
  - cumulonimbus: warm, very moist, strong uplift (ITCZ, mountain
    storms);
  - cirrus: aloft and downwind of storms, and in the westerlies;
- **optical depth and top height** follow from the type.

Pack these as one more vertex word (cover, type, optical depth, top
height, 8 bits each).

**From space: a single cloud shell.** A thin sphere above the ground with
its own simple shader (the old clouds were in the ground shader and cost
63 ms of 77; a separate, sparse pass costs only where clouds are):

- **Shape from baked tiles:** a small atlas of tileable cloud textures
  (cumulus cells, stratocumulus rolls, stratus sheets, cirrus streaks)
  laid along the wind with the waves' direction bins, so they don't shear
  on the sphere. Cover sets the threshold, so the sim's cover fraction is
  the area covered. Two to four texture reads per pixel.
- **Light:**
  - Beer–Lambert through the optical depth;
  - Henyey–Greenstein forward peak (silver linings when looking toward
    the sun);
  - the "powder" darkening at the lit edges;
  - sunlight through the air from phase 0, so clouds turn pink and
    orange at the terminator and their tops stay lit after the ground
    goes dark. That is the twilight band you see from orbit.
- **Shadows on the ground:** one more read of the same cloud field where
  the sun's ray from the ground pixel meets the cloud height. Clouds
  then cast offset shadows at a low sun.
- **Motion:** drift on display time with the bounded drift and handover
  scheme from `docs/sea-and-sky.md`. Shapes grow and fade with the
  sim's cover. Nothing cycles.

**From the ground:** the same shell seen from below, inside the air:

- the cloud base is darker with optical depth, and lit by the sky table
  (phase 0) and, at a low sun, by the sun from underneath (red
  undersides at sunset);
- the air between the camera and the cloud uses the existing aerial
  perspective, so far clouds fade into haze;
- overcast cuts direct sun on the ground through the cloud shadow above.
  The diffuse light that is left comes from the sky irradiance scaled by
  the cloud's transmittance, so overcast days look flat and grey without
  a special case;
- rain under thick cloud: grey shafts as an extra Mie term in the air
  below the cloud base where `precip` is high. From a distance they show
  as virga and rain curtains.

Scale fudges: real clouds are 1–12 km high. At the shown exaggeration,
use the shown scale for heights so they sit above the shown mountains.
Shown height = real × relief exaggeration, as a named constant.

Cost target: at most 1.5 ms at 4K on the globe view with heavy cloud. The
shell covers the screen only where there are clouds. Past that, the
clouds have to earn their room (see the prototype gate above).

## Phase 6: lightning (needs phase 5)

Lightning is not drawn anywhere today.

- **Where:** flash rate per cell from cumulonimbus cover × an instability
  proxy (warm, moist, strong uplift). Earth averages about 45 flashes/s,
  mostly over tropical land in the afternoon. Scale the rate to the shown
  area so a storm belt seen from orbit has a few flashes on screen at a
  time.
- **When:** a deterministic hash of (cell, wall-clock time slot) gives a
  Poisson process, so flashes are random and never periodic. Each flash
  lasts about 0.2 s, with one to three restrikes in the first 0.1 s, in
  *wall-clock* time even when the globe is sped up.
- **What it looks like from space:** the flash diffuses through the cloud
  (a blue-white blob about 10–30 km across, wider for optically thick
  clouds) and lights the cloud from inside. It doesn't look like a bolt
  from above. Draw it in the cloud shell as emission × the cloud's own
  transmittance profile.
- **From the ground:** the same light on the cloud base, plus a brief lift
  of the ambient light. Bolts as baked branching sprites only close up,
  and only under storm cells.
- **Feel check:** lightning is by nature flicker. Keep it soft, rare on
  screen and not too bright. Never let flashes sync into a rhythm. Add a
  setting to turn it down.
- **Lightning starts fires: later, not part of this plan** (owner,
  2026-12-04). Phase 6 draws lightning and nothing else. Today wildfire is
  fuel × flammability with no ignition source. When this is picked up,
  ignitions come from the storms' flash rate, with oxygen deciding how
  many strikes catch: none below `life.fire_ignite_o2` (0.15 bar), and a
  steep rise above it. The charcoal record shows almost no fire below
  about 15 % O2 and fires that catch even in wet fuel above about 25–30 %.
  The same flash field would serve the viewer and the sim. This is a
  model change, so it needs a regression run.

## Phase 7: optics in the air (diffraction and refraction)

Each of these is cheap, analytic and gated on the state that produces it.
All are evaluated in the sky shader (and in aerial perspective where
noted) as functions of the angle to the sun or the antisolar point.

| Effect | Physics | Gate | Look |
|---|---|---|---|
| Rainbow | refraction in raindrops, about 42° from the antisolar point (secondary at about 51°, with the dark Alexander band between) | rain falling (phase 5 shafts or `precip`), sun behind the viewer, sun below about 42° | a spectral ring from a small table of colour against angle, faint, only where the rain is lit |
| 22° halo | refraction in ice crystals | cirrus cover (phase 5), cold | a thin ring, reddish inside |
| Corona | **diffraction** by small droplets; the ring's angle is about λ/droplet size | thin cloud over the sun or moon | coloured rings a few degrees wide, tighter for bigger droplets |
| Glory | backscatter diffraction at the antisolar point | looking down on cloud tops from above (orbit, or a high camera) | small rings around the camera's shadow point on the clouds |
| Crepuscular rays | shadows in hazy air | phase 1 horizons + phase 5 clouds, low sun, dust or haze | a few shadow samples along the haze march, only when haze is thick and the sun is low |
| Belt of Venus / Earth's shadow | the planet's shadow on the air | already in the physics (`air_shadow`) | verify it shows after phase 0 |
| Diffraction around the sun disc | atmospheric forward scattering (aureole) | always | already the Mie forward peak; tune g by humidity (the open item in `docs/frame-4k.md`) |

Avoid camera artefacts (lens flares, diffraction spikes from an
aperture): they read as a camera, not as the world.

## Order, cost and what to decide

| Phase | What | Rough GPU cost at 4K | Depends on |
|---|---|---|---|
| 0 | sun through the air, sky table | ~0.3 ms (replaces the hand knobs) | — |
| 1 | horizon shadows, alpenglow | ~0.4 ms, plus a CPU bake per patch | 0 |
| 2 | water light | ≤ 0.5 ms (replaces existing work) | 0 |
| 3 | river ribbons | < 0.3 ms | 2 |
| 4 | fire, lava, smoke glow | < 0.3 ms | 0 |
| 5 | clouds and weather | ≤ 1.5 ms | 0, 1 |
| 6 | lightning | < 0.2 ms | 5 |
| 7 | rainbow, halo, corona, glory, rays | < 0.3 ms | 0, 5 |

Order: 0 → 1 → 2 → 3 → 4. After 4, stop and look before 5–7. The total
for 0–4 is about 1.8 ms, which uses the headroom. Phase 0 retires some
work, and the mottle, crowns and snow-line texture merge (open in
`docs/frame-4k.md`, ~3 ms) would pay for 5–7.

Decisions for the owner:

1. ~~Clouds back?~~ Decided 2026-12-04: yes, sim-driven, if a cheap
   prototype feels good. Make room for them if they're loved (phase 5).
2. ~~Lightning lights fires?~~ Decided 2026-12-04: later, probably with
   oxygen deciding how many strikes catch (phase 6). For now, drawing only.
3. ~~Emission by day?~~ Decided 2026-12-04: try it, with an early skip
   wherever sunlight swamps it, and drop it if it costs more than ~0.1 ms
   (phase 4, point 2).
4. ~~Rivers' shown width?~~ Decided 2026-12-04: exaggerated, growing with
   camera height (phase 3, point 2).

Files: `app/assets/shaders/air.wgsl`, `atmosphere.wgsl`, `globe.wgsl`,
`brdf.wgsl`; `app/src/effects.rs`, `prep.rs`, `patchtex.rs`,
`rivers.rs`, `noisetex.rs`; a new `app/src/skylut.rs` and a
`clouds.wgsl`. Check who holds `atmosphere.wgsl` and `globe.wgsl` before
starting; other sessions may own them.

## Status, 2026-12-05 (branch `light`)

### Built

**Phase 0** (c3d8be1, rebased on master after `shade`):

- **Sunlight through the air.** `sun_light` in `globe.wgsl`:
  - The ground's direct light is dimmed and reddened along the sun's ray
    (`air_sun_column`, analytic), evaluated at the pixel's *shown* height.
  - It is normalized to the sun overhead at sea level, so noon looks as
    before and only low suns go gold, then red.
  - The geometric sunset uses the horizon dip at that height (acos 1/r),
    so raised peaks keep the sun after the valleys lose it. That is a
    first alpenglow, before the terrain horizons of phase 1.
- **Sky table** (`app/src/skylut.rs`):
  - A CPU port of `air.wgsl`'s scattering builds, whenever the air
    changes, the sky's irradiance and its radiance at 4 view elevations ×
    3 azimuths, for 64 sun elevations (−15° to 90°).
  - It is bound as a filtered 3D half-float texture at 11/12 on the globe,
    near-field and overlay materials.
  - Ground ambient uses the irradiance: blue by day, pink and violet in
    twilight, nothing at night. The sea reflects the radiance in its
    mirrored direction, so sunsets colour it.
  - The table's layout is generated into the shader (`wgsl_consts`), so
    the shader keeps no copy of it.
- **Lit mode and the flat map** keep the old light.
- **Bench views with day and night on** and a held sun
  (`DayNight::fixed`): `day-globe`, `noon-land-38km`, `dusk-land-38km`,
  `dusk-land-lowest`, `afterglow-land-lowest`, `noon-sea-lowest`,
  `dusk-sea-lowest`.

**DESIGN item 24, part** (4821844): the sky shell discarded every ray that
met the unit sphere, but the faceted meshes leave a sliver inside it, so
dark dashes ran along the horizon. Grazing rays now draw sky up to the
sphere, and the depth test hides it behind real ground.

### Cost

GPU opaque pass at 4K, `fast` profile, RTX 3070, the same build with
`real_sky` forced off:

| View | Off | On | Δ |
|---|---|---|---|
| day-globe | 8.26 | 8.59 | +0.3 |
| noon-land-38km | 11.08 | 10.63 | ≈0 (noise) |
| dusk-land-38km | 13.98 | 15.54 | +1.5 (noisiest view) |
| noon-sea-lowest | 9.52 | 10.15 | +0.6 |
| dusk-sea-lowest | 9.71 | 10.42 | +0.7 |

Other sessions were compiling during these runs. Re-run them under
`cargo-queue.ps1 -Hold` before quoting them. Before the `shade` rebase,
the sea cost +2.2–2.5 ms. Ablations found no single culprit, which fits
pressure on the shader's registers. Moving the table from a storage
buffer to a texture didn't change the cost. It is kept because it is
simpler: one filtered fetch.

### Owner's reaction

"Sunset over calm ocean is fire" (on `dusk-sea-lowest`).

### Left

- **Horizon wedge (DESIGN 24, rest).** In `dusk-land-lowest`, a dark
  wedge remains inside the terrain at the far horizon. It is neither the
  near-field seam (widening the globe's overlap under the near field to
  5 % changed nothing) nor the patch overlay (same count with the overlay
  hidden). Next suspects: back faces or the globe's own skirts at the
  focus square, and grazing depth precision.
- **`dusk-land-38km` +1.5 ms:** re-measure with nothing else running.
- **The old patch shader** (`patch.wesl`, `PatchLight`) still has the old
  light. The overlay that draws the patch now runs `globe.wgsl` and gets
  the new light; `patch.wesl` only matters if the old patch mesh shows.
- **Phase 1** (horizon shadows and alpenglow proper) onward: not started.

### Decisions for review

Each gives the choice, why, and how to reverse it.

1. **Noon white balance.** Sunlight through the air is divided by its
   value overhead at sea level, so noon colours are unchanged and only
   the reddening of a low sun shows. Why: the palettes are tuned under
   white light. Reverse: drop `- zenith` in `sun_light`.
2. **Physical skylight on land and sea** (`SKY_FILL = 1.0`) replaces the
   fixed `0.03 × sun` skylight on land only. Shadows are a little bluer
   and brighter by day and pink at dusk. Reverse: set `SKY_FILL` lower,
   or restore the old `sky_fill` line.
3. **Sunset softness.** `SUN_SOFT = 0.012` rad either side of the
   geometric sunset (the real disc is 0.0047 rad across) and
   `SUN_REFRACT = 0.01` rad (0.57°). Why: a softer line reads as dusk,
   not a cut. Reverse: the constants in `globe.wgsl`.
4. **Hand knobs kept.** The twilight red band (`air_color.w`) and the
   lit-mode fill stay as they are, against the plan's "retire". Why: the
   sky shader still uses them, and ground and sky must match. Reverse:
   remove them in both shaders together.
5. **Sea-level sky only.** The table is for an observer at sea level, and
   mountain tops use it too. Why: it is one table, and the error is a
   slightly paler sky high up. Reverse: add an altitude axis to the
   texture.
6. **Limb slack** `LIMB_SLACK = 2e-4` radii (~1.3 km) in
   `atmosphere.wgsl`. Why: it exceeds the meshes' chord sag and the
   shown sea and relief offsets at the limb. Reverse: set it to 0.
