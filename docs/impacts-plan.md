# Impacts plan

DESIGN item 30, the third part: impacts and the other player effects as
better stand-ins. Written 2026-12-05 on branch `standins2`, while the owner
was away; the open questions are marked **Decide** and have a default.

## Today

- The sim does the physics (`crates/sim/src/impacts.rs`): a crater bowl and
  an ejecta blanket dug into `elevation` (`apply_crater`, out to three
  crater radii), comet water, dust lofted into the air column
  (`impact_dust_kg`, which the sky's haze already shows through
  `dust_g_m2`), kills near and far. `World::impacts` keeps every impact
  (place, size, comet, airburst, time). Recent impact melt glows on the
  night side for 2 Myr of sim time (`render::volcanic_glow`).
- The viewer animates only the player's strikes (`app/src/interact.rs`):
  the bolide falls for 0.9 s (gizmo lines), then for 14 s the globe shader
  (`globe.wgsl` `player_effects`, 8 slots in `GlobeUniform::impacts`)
  draws a flash, a shockwave ring, a dust pall, an ejecta-blanket darkening
  and a melt sheet whose cracks are two value-noise taps. Every size runs
  the same 14 s, with the ring's speed in crater radii, so a 1 km strike
  and a 300 km one look alike, scaled.
- Plumes use the same slots: heat in outward-moving rings.
- The sim's own random impacts are not animated at all; they appear as a
  landform change in the playback.

Known hand-sync: `interact.rs` `CRATER_RATIO` (15) copies the sim's
`ImpactParams::crater_ratio` default; a knob change desyncs the animation
from the crater. Step 1 removes it.

## Aims (from the item)

1. A shockwave driven by size: a real expanding ring speed and an ejecta
   curtain.
2. The dust pall carried by the wind field.
3. A melt sheet cooling, with a baked crack tile.
4. A sky flash that lights the atmosphere shell.
5. Impacts mark the ground through the sim's crater state, not only for
   14 s.
6. Then the brush ring and the plume in the same style.

Rules that apply: looks from physics and sim state, baked tiles rather
than per-pixel noise, motion eased (no pulses), every step priced in
`scripts/bench-frame.ps1`.

## The time-lapse

Real impact events run minutes (crater formation ~ √(D/g): about 2 min for
a 150 km crater; ejecta flight to three radii about 3.5 min; the air blast
travels at about sound speed after the first seconds). The viewer shows
them sped up by one constant, `IMPACT_LAPSE` (real seconds per app
second), so every part keeps its true proportion and **bigger impacts take
longer**: a meteor shower's 1 km bodies are over in a second, a
Chicxulub-class strike takes about ten.

**Decide:** `IMPACT_LAPSE` = 20 (default). A 150 km crater's ejecta curtain
then lands in about 11 s. It is a knob in the viewer's tuning, not in the
sim.

## Steps

### 1. Size from the sim, timing from physics (small)

- The effect carries the impactor diameter and the crater radius from
  `ImpactParams` (sent back from the sim thread with the strike, or read
  from the knob snapshot the frame carries), removing `CRATER_RATIO`.
- `impact_info.w` = the effect's own time scale (s per app s, from
  `IMPACT_LAPSE` and √(D/g)); the shader reads ages in that time.
- Ring: the **ejecta curtain**, an inverted cone whose foot moves out as
  ballistic ejecta land, r(t) for launch at 45° (range v²/g), drawn as a
  bright rim where it meets the ground with darkening (fresh ejecta)
  behind it. The **air blast** ahead of it: a faint pale ring at
  `max(fireball speed, sound speed)`, only with air (`air.x` > 0), fading
  with distance as 1/r. No air (or thin air): no blast ring.
- Cost: none beyond today (same loop, same slots).

### 2. Melt sheet with a baked crack tile (small)

- A Voronoi edge tile (polygonal cooling joints, as on lava lakes) baked
  into the free blue channel of the life tile (`noisetex.rs`
  `life_image`), read with `life_tile` at an absolute scale (joints of a
  few km on a big sheet).
- Colour from a cooling temperature, T(t) from ~2000 K down, through a
  blackbody ramp baked into a small 1D table (the same table can serve
  lava and plume heat): the crust goes dark first, the cracks glow
  longest. Replaces the two `vnoise` taps (cheaper).

### 3. Sky flash (small to medium)

- `AtmosphereUniform` gains a flash: direction, brightness, colour (from
  the fireball's temperature), set from the strongest live effect.
- `atmosphere.wgsl` adds the flash scattered toward the camera with the
  same phase function and column it uses for the sun, so the shell glows
  around the strike and the glow is seen from orbit as a halo at the
  limb. The ground under it is already lit by the shader's `flash` term;
  that term takes the same brightness so the two agree.
- Cost: one more phase/column evaluation per sky pixel while a flash
  lives (a few frames to a second).

### 4. Dust pall on the wind (medium)

- Puffs: a few hundred soft sprites per strike (one mesh, as the wind
  streaks and the animal glyphs: `flow.rs`, `fauna.rs`), spawned at the
  curtain's foot as it passes, advected by the sim's wind field
  (`FlowField::wind`, the same time-lapse), growing and thinning as they
  spread. Baked puff texture; shaded on the CPU per sprite by the sun
  (lit side bright ochre, night side dark).
- The pall hands over to the sim's own dust: as the sprites thin out, the
  global haze (`dust_g_m2`) takes over, so nothing pops.
- **Decide:** sprites rather than a GPU-advected pall texture (default).
  Sprites reuse what is built, and the pall is a short event; a texture
  would only pay off for long-lived global dust, which the sky already
  shows.
- Cost to price: up to a few thousand blended quads while a pall lives.

### 5. Craters that stay (medium)

- The crater landform already stays (it is in `elevation`). What fades
  after 14 s is the look of a fresh crater: bright ejecta and rays, dark
  melt.
- The frame carries the most recent impacts (up to 16, from
  `World::impacts`: place, crater radius, age in years), filled in by the
  prep thread, and the shader tints a fresh crater: a pale ejecta blanket
  out to three radii, rays (a baked 1D angular noise, so the rays are
  stable), dark melt on the floor.
- They fade with sim time: on airless worlds over ~1 Gyr (space
  weathering, as lunar rays), with air and water much faster, and under
  plant cover faster still. **Decide:** a knob,
  `impacts.ejecta_fade_yr` (default from Earth: 1e5 yr with air and
  water; 1e9 yr airless, interpolated by pressure), in the sim's knob
  table so the sim and viewer read one value.
- The sim's own random impacts get the same animation: the frame lists
  the impacts since the last frame, and the viewer starts an effect for
  each in view, so a natural strike is seen, not just found later.
- Cost: one loop over up to 16 craters per ground pixel, culled by a
  bounding test first (most pixels skip all). Price it.

### 6. Brush ring and plume (small)

- Brush ring: a baked ring tile, drawn as a decal of constant on-screen
  width (`footprint`), no sine pulse (the "soft pulse" today goes).
- Plume: heat welling as rings is a pulse by design; replace with an
  eased, spreading heat field from the plume's own strength and the same
  blackbody ramp as step 2.

## Order and size

| step | size | depends on |
|---|---|---|
| 1 size and timing | small | – |
| 2 melt crack tile | small | life tile (on `standins2`) |
| 3 sky flash | small–medium | 1 |
| 4 dust on the wind | medium | 1, `flow.rs` |
| 5 lasting craters | medium | sim frame change, knob |
| 6 brush and plume | small | 2 |

Each step is priced with `scripts/bench-frame.ps1` and a view that holds a
strike in frame (a bench view that fires one, like the flow views, is the
first thing to add).
