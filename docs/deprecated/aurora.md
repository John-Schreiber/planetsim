# Plan: aurora, when the planet earns it

> **Now (2026-12-19):** Phase 1 is built on branch `aurora-v1` (strip geometry with its own shader, `app/assets/aurora.toml`, `app/src/render/aurora.rs`); see its worklog. The rest is still plan only.
>
> (Earlier note, 2026-12-05:) Open: plan only, nothing built. Decisions A1–A4 are in the roadmap. See the [roadmap](../roadmap.md) for order and open decisions.

Status: plan only, no code (2026-12-03). Owner decisions are at the end (decided 2026-12-05).

Curtains of light that circle the magnetic poles on the night side. They
appear only when the planet meets the physical conditions for them. If the
planet loses those conditions, the aurora fades away.

## Why it fits

DESIGN.md asks each feature to strengthen at least one layer and ideally
tie two together. The aurora ties three:

- **Physics.** It needs a magnetic field (a working core dynamo), an
  active star and an upper atmosphere. All three are planet state.
- **Life.** Its colour comes from the air's chemistry. Before oxygen it is
  violet and blue (nitrogen). After the Great Oxidation it turns green and
  red (atomic oxygen). Life changes the sky you can see.
- **History.** First aurora, dynamo death, field reversals and a colour
  change make good chronicle and field-guide entries.

## Conditions

Each condition multiplies the aurora's strength. If any one is zero, there
is no aurora.

| Condition | Source today | Source after this plan |
|---|---|---|
| Magnetic field | none | `magnetism` stock in sim (phase 2); a knob until then |
| Star activity | none | `star.activity` knob (× Sun), plus app-time storm weather |
| Upper air | `climate` pressure; `n2_bar`, `o2_bar` | same |
| Dark sky at the emission point | sun direction (`DayNight`) | same |
| Real sun mode | `AtmosphereShell.day_night` | same (skip in lit mode, like volcano glow) |

Clouds do not hide it from orbit, because the emission sits at 100–300 km,
far above the weather. From the ground (phase 4) they do.

### Colour from the air

At the emission point, mix three emission lines, weighted by partial
pressure:

- **O 557.7 nm (green).** Low curtains, 100–150 km. Weight ∝ O₂ share
  (atomic O comes from O₂ broken up by UV).
- **O 630 nm (red).** High tops, 200–300 km. The same O₂ share, plus more
  red in strong storms (the red reaches further toward the equator).
- **N₂⁺ 427.8 nm (blue and violet).** Lower edge, about 100 km. Weight ∝
  N₂ share. Shows as pink and violet fringes.
- **N₂ 650–680 nm (deep red to magenta).** A thin lower hem at about 90
  km, only in bright displays, when fast electrons reach that low.

### Why oxygen glows red high and green low

Both oxygen lines come from atomic oxygen, which an incoming electron
excites into one of two states. They differ in how long the atom keeps the
energy before releasing a photon:

- **Red (630.0 nm, the O(¹D) state).** About 110 s. Below about 200 km
  the atom collides with another molecule well before then. The collision
  takes the energy and no light comes out ("quenching"). So red appears
  only where the air is thin enough, about 200–400 km.
- **Green (557.7 nm, the O(¹S) state).** About 0.7 s, fast enough to beat
  collisions at 100–200 km.

So the same gas gives green curtains with red tops, and the colour is set
by height.

What follows for the model:

- **The red layer rises with air density.** The red line sits where the
  collision rate falls below about 1/110 s, so its lower edge should come
  from air density, not a fixed height. Denser air pushes the red layer
  up: in `aurora_params`, raise the red base with surface pressure
  (roughly one scale height per e-fold of pressure). Thin air brings it
  down until it merges with the green.
- **Electron energy sets which colours show.** Slow, low-energy electrons
  stop high up and give mostly red. Fast ones reach the green layer and
  the nitrogen hem. Tie a "hardness" to storm level:
  - Quiet aurora is green with red tops.
  - Large storms add widespread red, extending furthest toward the
    equator.
  - Substorm breakups add the magenta hem.
- **Storms look red from far away.** In big storms, viewers far from the
  pole see only the red tops above their horizon, because the green lies
  below it. Phase 4 (aurora seen from the ground) gets this from the
  geometry for free, as long as the red sits high.
- **Stable red arcs.** These are faint, steady red arcs at mid-latitudes
  in large storms, heated from above rather than fed by particles raining
  in. They are optional, and part of phase 5.
- **Exposure.** Eyes see dim red poorly, while cameras do not. The globe
  is a camera view, so render red at its true strength. Keep it below
  green brightness unless the air has little O₂ high up.

Some examples:
- An Earth-like world gives green curtains with red tops and a violet hem.
- A young world with nitrogen and no oxygen gives dim blue and violet
  curtains.
- A CO₂ world (Mars or Venus-like) gives a very faint glow (its emission is
  mostly ultraviolet), shown as a dim grey-violet haze or left out.
- With no air there is no aurora.

## How it looks

**The oval.** The aurora is a ring around the magnetic pole, not the
geographic pole. The ring is shifted away from the sun: about 67° magnetic
latitude on the midnight side and about 77° on the noon side. It is a few
degrees wide. In storms it widens and moves toward the equator, down to
about 50° in a big storm.

**Curtains.** The ring is made of folded sheets that rise from a sharp
lower edge (about 100 km) and fade upward (about 300 km). They have fine
vertical rays and slow folds that travel along the oval.

**Motion.** This follows the owner's motion-feel rules: no global beat and
no strobing.
- Folds drift slowly along the oval (westward on the evening side).
- Brightness varies with a slow noise along the oval, so different parts
  of the oval never brighten together.
- Substorms are separate events, about one per hemisphere every few
  minutes of app time. A spot near midnight brightens over about 2 s,
  spreads east and west along the oval over about 20 s, then fades.
- Nothing flickers faster than about 0.5 s.

**Scale.** The atmosphere shell has radius 1.06 and real auroral heights
are 0.016–0.047 radii, so the aurora fits at true height without
exaggeration. Seen at the limb from orbit, curtains stand edge-on above
the horizon, which is the classic view from orbit.

## Rendering

The aurora is added to the atmosphere ray march (`atmosphere.wgsl`), not
painted onto the globe surface the way city lights and volcano glow are:

- **Limb views stay correct.** Curtains seen edge-on above the night limb
  only work with volume. A flat overlay on the surface looks painted on.
- **Depth and occlusion come free.** The march already clips at the ground
  and the shell.
- **Cost.**
  - Leave the ray early if the stretch of ray inside the 100–300 km layer
    never comes within the oval's magnetic-latitude band (+ storm margin).
    Most pixels do.
  - Only the remaining pixels take 12–16 extra samples, inside that layer.
  - Budget: under 0.3 ms at 4K on the owner's machine, measured with
    `telemetry`.

**Emission at a sample p:**
1. Magnetic latitude and local time come from `p` relative to the
   magnetic axis (a uniform) and the sun.
2. Distance across the oval sets a soft band. The band's centre is the
   folded line, the oval with slow noise in magnetic longitude and time.
3. Height above ground sets the vertical profile: a sharp lower edge,
   then an exponential fade, with the colour lines weighted by height.
4. A high-frequency ray texture runs along the field line (roughly
   radial at high latitude).
5. Multiply by the darkness at `p` (the sun below the horizon at that
   height, the same planet-shadow test the march already does) and by the
   condition product.
6. Add to `light`, unattenuated by the sun's shadow. It is emission, not
   scatter, so it shows even when no sunlight reaches the sample.

The result is premultiplied and additive, like the existing scatter, and
values above 1 feed bloom.

**Uniforms.** Add one `vec4` pair to `AtmosphereUniform`:
- **`aurora_axis`:** the magnetic pole direction, with strength in `w`.
- **`aurora_params`:** O₂ share, N₂ share, storm level and substorm phase
  seed.

These are set in `update_atmosphere` from a new `AuroraState` resource.

## Phases

1. **Look, using knobs only (app).**
   - Add the `star.activity` and `planet.magnetic_field` knobs (× Earth)
     and a `planet.magnetic_tilt` knob (° from the spin axis, default 10).
   - Add the shader work above.
   - Add storm weather in app time: a slow random walk in storm level and
     the substorm events.
   - Add a debug hotkey or slider to force a storm, for tuning.
   - Done when an Earth preset shows the oval at night from orbit and at
     the limb, its colour follows `o2_bar`, and it is gone in lit mode and
     on the map.
2. **The field as a sim stock (sim).** Replace the field knob with a
   `magnetism` state, following the stock-and-flux feedback memory rather
   than a set point:
   - **Dynamo drive.** It follows core heat flow, tied to
     `interior.mantle_vigor` and its `mantle_heat_decay`. When vigor falls
     below a threshold, the dynamo dies and the field decays over Myr.
   - **Reversals.** Rare, seeded events. During a reversal the field
     weakens and the pole wanders.
   - **Pole position.** It wanders slowly around the spin axis.
   - **Snapshot.** `strength`, `pole` and `reversing` go into the render
     snapshot.

   A planet that loses its field also loses air faster to the stellar wind.
   That loss is a later physics hook (it ties to atmosphere escape) and is
   not part of this plan.
3. **Story hooks (sim and rules).** Add milestones and chronicle entries:
   - First aurora (a field and air both exist).
   - "The aurora turns green" (O₂ share crosses a threshold).
   - Dynamo failure.
   - Each field reversal, during which the aurora is seen at every
     latitude.

   Also add a field-guide plate for the planet's aurora, and a line in the
   inspector at a picked cell: magnetic latitude and "aurora likely
   overhead in storms".
4. **From the ground (close views).**
   - Curtains overhead in the near field and patch sky, hidden by the
     clouds there.
   - Waits on the sky work in the close views: see the pending
     `docs/sea-and-sky.md` on branch `sea-sky`.
5. **Weak-field look (optional).**
   - With little or no global field and an active star, show patchy
     diffuse glow over the whole night side (Mars-like), instead of an
     oval.
   - Only worth doing if phase 2 makes dead-dynamo worlds common.

## Testing

- **Shader.**
  - Take screenshots of fixed scenes using the run skill: Earth preset at
    a quiet level and a forced storm; an O₂-free world; no field; lit mode.
  - For motion, take a short frame sequence and check there is no global
    brightness beat. Sum the aurora luminance per frame; the spectrum
    should show no sharp peak.
- **Sim (phase 2).** Unit tests:
  - The dynamo dies when vigor falls below the threshold.
  - Reversals are deterministic per seed.
  - The field decays rather than switching off.

  Existing worlds may get new histories (allowed by the changing-worlds
  memory).
- **Perf.** Check frame time before and after, at 4K, looking at the night
  pole and at the limb.

## Coordination

`atmosphere.wgsl` and the sky are in active work on `sea-sky`, which has
uncommitted shader changes as of this writing. Ask the session that owns
that branch before starting phase 1 on it, or build phase 1 on its own
branch from master and merge after `sea-sky` lands.

## Owner decisions

1. **Field before phase 2.** Should the field be a plain knob in phase 1
   (recommended: fast to tune the look), or wait for the sim stock?
2. **Star activity.** Should it be a knob only, or should a star-age model
   drive it? Young stars are far more active, so early worlds would have
   brighter, wider aurorae.
3. **CO₂ worlds.** Should they show a faint glow (honest but barely
   visible) or nothing?
4. **Storm control.** Should the player be able to see or schedule storms
   (a space-weather panel in the dashboard style), or should storms stay
   pure ambience?

**Decided 2026-12-05 (owner):** the defaults: 1 a plain knob, 2 a knob
only, 3 a faint glow, 4 pure ambience.
