# Pace spec: smooth time from the sim to the screen

*Status: spec, build-free (2026-12-12, branch `pace-spec`, from `0.2`
c022c3e). Layer 1 builds it; 0c and 0d have requests in §8. The data
draft is `app/assets/pace.toml`, marked DRAFT and read by no code.*

The owner notices pulses and judder in the viewer and prefers lag over
beats ([DESIGN 25](DESIGN.md), the viewer-motion notes). The replan's goal
across all steps is smooth, regular pacing in time
([replan, "Goal across all steps"](replan-human-scale.md#goal-across-all-steps-smooth-regular-pacing-in-time)):
tendencies and staggered solves at the source (0b, 0c), a pulse test
(0d), and in layer 1 interpolation one tick behind, eased discrete
changes and a pace controller. Layer 1 also pulls in T6 and T8 (mode
ease, display delay) from the [timescales plan](deprecated/timescales.md)
and cuts `smooth.rs` down to a fallback. This page specifies that layer 1
work, and what it needs from 0c and 0d.

**In short.**
- Four clocks: **wall** (real seconds), **sim** (discrete base ticks),
  **presentation** (a continuous sim time the picture shows) and the
  **view clock** (wall-driven day, season and fast motion). Only the
  presentation clock drives drawn sim state; only the controller turns
  wall time into ticks; the sim never reads wall time.
- The picture **interpolates one keyframe behind** the newest tick. A
  keyframe is one tick, or a few ticks when more than 20 ticks run per
  second. The lag is a keyframe plus a margin measured from arrival
  jitter. Past 3 s of lag (very slow paces) the clock runs at the newest
  tick and **extrapolates** from the last two keyframes, blending out the
  error when the next one comes.
- A late tick is absorbed in this order: the margin, then a servo that
  slows the shown speed by at most 25 %, then half a keyframe of
  extrapolation, then a hold. Never a burst to catch up.
- **Every discrete change eases** over a duration in wall seconds, at
  least some ticks of presentation time and at most a cap, on a curve
  named in data. Classes: refinement, crust insertion and removal, plate
  relabels, coast flips, channel switches, climate classes, mosaic
  epochs, marks, life orders and roles, tiles, layers, player edits.
- The **pace controller** sets Myr per wall second from the era (decision
  density in gameplay, a cap in snowglobe), the player's bias and the
  zoom, then lowers it to what the CPU can hold evenly. It eases every
  change in log space, and when the CPU falls short it lags; it never
  coarsens physics and never bursts.
- The **pulse test** measures beats as spectral peaks: sim side, the
  per-tick change of drawn fields and the step cost (0d); presentation
  side, the per-frame change of probe leaves, the picture's luminance
  change, the shown speed and frame times (0d records, layer 1 enforces).
- `smooth.rs` keeps its minimum-jerk path as a fallback for fields that
  still move in jumps (Luau writes); the main path is a new
  `present.rs`.

## 0. Today

| Part | Where | What it does |
|---|---|---|
| Ticks | `sim_bridge/simthread/runner.rs`, `dt = 1e5` | a `due` counter adds target × elapsed and steps when it passes 1; it banks up to 4 ticks |
| Pace | `rules/pace.luau` via `economy::life_pace` | 4 Myr/s lifeless, 2 with life, slowed by five stage factors as life's shares grow |
| Ease of the pace | `PACE_EASE_S` 3 s (log space) | toward the rule's target; the bias (`[`, `]`, 1/64 to 64) multiplies after the ease, so a press applies at once |
| Zoom | `protocol::view_time` | (altitude / home)^0.6, floor 0.03, eased 1 s |
| Display | `sim_bridge/smooth.rs` | keyframes one burst period (1 Myr) apart, a minimum-jerk path through four of them, a playback clock at the pace measured from arrivals; restarts on a layer switch, a new mesh or a pause |
| Frame timer | `smooth.rs` `TICK` | blend weights posted at a fixed 60 Hz |
| Measured | 0a ([worklog](../worklogs/2026-12-11-baseline.md)) | every drawn field peaks at the plate period, 10³–10⁵ × background; step cost p99/median 1.7–1.8 with beats at 3, 5 and 10 steps |

What layer 1 removes: the burst period, the 4-tick bank, the instant
bias, the fixed 60 Hz timer (the owner's screens are detected, never
assumed), the restart on a layer switch, and pace inferred from arrivals.

## 1. The clocks

| Clock | What it is | Advanced by | Drives | Never drives |
|---|---|---|---|---|
| **Wall** `w` | real seconds (`Instant`) | the OS | the controller's metronome; every ease's progress; the presentation clock's speed; the view clock; UI and camera eases | sim state |
| **Sim** `t_n = n · dt` | the world's time, in base ticks of `numerics.step_yr` (0.1 Myr) | the sim thread, one tick at a time | physics; cadences (counted in ticks, `schedule.toml`); event and mark timestamps (inside a tick); saves and hashes | anything drawn directly |
| **Presentation** `P` | a continuous sim time, `t_(newest) − lag` | wall time × the shown pace, with a servo on the lag | every drawn sim quantity: interpolation between keyframes, mark ages, when events play, panels and readouts, the clock the player reads | the sim |
| **View clock** `V` | wall-driven hour, day and season (`DayNight`, [microclimate §4](microclimate-spec.md#4-time-sim-time-and-the-view-clock)) | wall time, at `day_seconds`, independent of pace | sun position, fast motion (waves, sway, gaits), µ's "now" layer, the weather's daily draw | sim state; presentation time |

Rules:
- **The sim never reads wall time.** The controller decides *when* a tick
  runs, never *what* it computes. Modes, bias and zoom change only the
  wall time between ticks, so a replay, a forecast branch and the
  cross-platform hash see the same world.
- **Everything drawn from the sim reads `P`,** including the UI panels,
  flow tracers, the camera's ground height and the inspector, so the
  picture and the numbers agree (today's smoother forwards frames as
  playback reaches them; that stays).
- **The clock the player reads is `P`** as planet age (`planet.age_start
  + P`, T12), not the newest tick.
- **Fast motion reads the view clock for its phase and `P` for its
  state** ([band 1 §5.4](band1-spec.md#54-time)): surf moves at wall speed
  whatever the pace; its energy comes from presentation time.
- **Ease progress is wall time,** gated by the pause (§3.2), so an ease
  looks the same at every pace.

## 2. How the sim feeds the view

### 2.1 Keyframes

The sim publishes a **keyframe** every `stride` ticks:

```text
stride = max(1, ceil(planned ticks per wall second / max_keys_per_s))
```

At gameplay paces (0.1–0.6 Myr/s, 1–6 ticks a second) every tick is a
keyframe. In snowglobe at 4 Myr/s (40 ticks a second) every second tick
is. The stride changes only at a keyframe and only when the planned rate
has crossed a threshold for `jitter_window_s`, so it doesn't flicker
between two values. A keyframe carries:

- its tick index and sim time, and the tree version (with the changed
  keys when the tree changed, 0d);
- the drawn fields per leaf (the packers of
  [port plan §3.14](port-plan-0c.md#314-render-fields-sim-side), from
  `FieldSet::decls()`);
- each plate's rotation at that tick (a quaternion), for fields that ride
  the crust (§2.3);
- the **change list** since the last keyframe: every discrete change with
  its class (§3) and sim timestamp, and events with theirs (§3.6).

Packing stays on the prep thread, which today packs 14 words per cell
per frame; `max_keys_per_s` bounds its work.

### 2.2 The presentation clock

`P` runs at the **planned pace** the controller announces (feed-forward:
the presenter is told the rate, not left to infer it from arrivals, as
`smooth.rs` does today over `PACE_WINDOW_S`), with a servo that holds it
`lag` behind the newest keyframe:

```text
lag        = lag_keys × key_span + margin           (sim time)
key_span   = stride × dt
margin     = max(margin_min_s, margin_jitter_k × p99 arrival jitter) × pace
P'         = pace × (1 + clamp(g × (target − P) / (pace × catch_up_s), ±max_speed_dev))
target     = t_newest + pace × (wall since newest arrived) − lag
```

The servo's correction is capped (`max_speed_dev`), so the shown speed
never changes by more than ±25 % to catch up, and it acts over
`catch_up_s` (today's 1.5 s). The margin adapts: arrival jitter is
measured over `jitter_window_s`, so a machine that stutters gets more lag,
not more beats. At gameplay pace with a tick per keyframe, the lag is one
tick of wall time plus the margin: 0.2–1 s.

`P` is computed on the render thread for the frame being drawn, from
that frame's wall time; the weights go into the globe uniform as today.
No fixed-rate timer: the presenter runs at the display's real refresh.

```toml
{{#include ../app/assets/pace.toml:presentation}}
```

### 2.3 Interpolation by field kind

Between keyframes `k_a` and `k_b` (`s` the fraction of the way from
`t_a` to `t_b`), each drawn field is shown by its **presentation kind**,
which comes from its declaration ([sim-space §4](sim-space.md#4-fields-one-declaration-each)),
never from a hand list:

| Kind | Default for | Shown as |
|---|---|---|
| `linear` | stocks and intensive fields on planet-frame leaves (temperature, ice, water, cover, biomass) | `(1 − s) k_a + s k_b`; the GPU's four weights become `[0, 0, 1 − s, s]` |
| `plate` | fields that ride the crust (relief, crust thickness, rock, marks on land) | values lerped in the plate frame, at positions turned by the plate's rotation slerped between `k_a` and `k_b`; a feature moves instead of cross-fading |
| `discrete` | ids and classes (coast class, material, biome, plate id) | the old value until the change's ease (§3) blends it to the new one |
| `smooth` | fields written in jumps (Luau writes outside tendencies, §6) | the minimum-jerk path over four keyframes, one keyframe more lag |
| `vector` | three-component vectors (wind, currents) | lerped per component, renormalised where the field is a direction |

Why `plate` matters: once 0d refines leaves to ~1 km, a fast plate
(10 cm/yr) moves ~10 km a tick, eight leaves. A lerp on fixed leaves
would cross-fade a mountain out of one place and into the next. Band 0
already anchors land detail to the plate's rest frame
([band 0 §4.2](band0-spec.md#42-what-is-a-pure-function-of-what)); this is
the same rule for the leaf fields under it.

### 2.4 A late tick

The metronome (§4.3) plans ticks evenly, but a tick can arrive late (a
dear refinement, a save, the OS). In order:

1. **The margin** absorbs it: `P` is still behind the newest keyframe.
2. **The servo slows** the shown speed, by at most `max_speed_dev`, as
   the buffer shrinks. This is the lag the owner prefers.
3. **Extrapolation:** if `P` reaches the newest keyframe, it runs on for
   up to `extrapolate_max` keyframes along the last segment's slope. The
   same weights do it: `s > 1` in `[0, 0, 1 − s, s]`.
4. **Hold:** past that, `P` stops. This is a beat, so the pulse test
   counts holds and allows none on the baseline worlds (§5).

When the late keyframe arrives during 3, the shown value is blended from
the extrapolated line to the true segment over `correction_s`: both are
sums of the same keyframe slots, so the blend is of weights, not data.

### 2.5 Very slow paces: run at the newest tick

At 0.01 Myr/s (gameplay tool users zoomed to the ground), one tick is
10 s of wall time, and one tick of lag would show a world 10 s old. When
`key_span / pace > max_delay_s` (T8, 3 s), the presenter switches to
**extrapolate mode**: the target lag is the margin alone, and `P` runs
along the slope of the last two keyframes, correcting as in §2.4 when
each tick lands. The switch blends the target lag over `catch_up_s`, so
it is a speed change of at most `max_speed_dev`, not a jump.

Extrapolating from keyframe differences rather than shipped tendencies
covers every process, including the every-tick ones (erosion, isostasy)
that write state directly; at these paces a tick's change is small, so
the error blended out is small too.

### 2.6 Staggered solves, as the viewer sees them

A staggered solve ([sim-space §7](sim-space.md#7-tendencies-and-the-staggered-scheduler))
changes the tendency of 1/N of the leaves on each tick, in Morton
chunks. For the viewer this means:

- **No global beat.** Keyframes need no phase: the old smoother had to
  keyframe at the same point of the plate cycle; the new one keyframes
  every `stride` ticks from wherever it starts.
- **State is continuous, rates are not.** Each leaf's rate of change can
  step at its chunk's tick. Linear interpolation shows that as a change
  of speed at a keyframe, not a jump in value. At cadences of 2–8 ticks
  it is invisible; the pulse test's sim-side spectrum checks it.
- **A rate sweep.** After a big change (a CO₂ jump), the new rates reach
  the chunks one tick apart, a wave crossing the planet in Morton order
  over N ticks. Z-order chunks are blocky, so the test also checks for a
  **seam**: change across chunk edges against change within chunks
  (§5).
- **Even cost, even arrivals.** Staggering is what makes the margin
  small: with no cheap-and-dear alternation, arrival jitter falls toward
  the OS's.
- **Global solves** (`stagger = false`: gyres, plate dynamics) publish
  through tendencies and spread their iterations
  ([port plan decision 6](port-plan-0c.md#93-decisions-for-review)), so
  neither their values nor their cost beat.

### 2.7 Player edits, past the lag

An edit (a brush, a placed impact, a knob) changes the newest state.
Shown one keyframe late it would feel unresponsive, so edits skip the
lag: the sim publishes an **edit keyframe** at the newest tick, and the
presenter adds the edit's difference (edit keyframe minus the keyframe it
replaced) to what it shows *now*, eased over `player_edit` (0.2 s), and
keeps it as the presentation clock moves on. While paused, `P` equals the
newest tick (§4.4), so edits show at once as they do today. Events a
player causes (an aimed impact) play at the presentation time of the
click, not when the sim reaches them.

## 3. Easing every discrete change

### 3.1 Curves

The shapes are Rust (`Ease` enum, one function each, used on the CPU and
generated into WGSL from the same source, the `shader_defs.rs` pattern);
rows name them.

| Name | `e(s)`, `s` in 0–1 | Continuity | Used for |
|---|---|---|---|
| `linear` | `s` | C0 | nothing by default; tests |
| `smoothstep` | `3s² − 2s³` | C1 | colour, material and cover cross-fades; weights |
| `smootherstep` | `6s⁵ − 15s⁴ + 10s³` | C2 | geometry (relief, refinement, marks); the minimum-jerk position term `h5` in `smooth.rs` |
| `cut` | 1 for `s > 0` | none | a scene change (load, new world) |

The controller's own eases (pace, mode, bias, zoom, CPU) are exponential
approaches in log space (`1 − e^(−Δw/τ)`), as today: they have no end,
so a new target mid-ease just moves the goal.

### 3.2 Duration and progress

For a change at sim time `t_c`, the ease starts when `P` passes `t_c`
(for `paused = "run"` classes, when the change arrives) and lasts

```text
D = clamp(max(wall_s, min_ticks × dt / pace), 0, max_wall_s)     (wall seconds)
```

- `wall_s` makes the ease look the same at every fast pace.
- `min_ticks` keeps it from running ahead of the fields around it at a
  slow pace: a coast should not flip in 1 s while the sea level that
  flips it takes 10 s per tick to move. A row whose floor is a process's
  cadence names the process instead (`min_ticks_from = "core:life"`), so
  `pace.toml` never repeats a cadence from `schedule.toml`.
- `max_wall_s` keeps a slow pace from smearing a change over minutes.

Progress advances with wall time while the presentation clock runs, and
freezes while paused (`paused = "freeze"`, the default), so a paused
picture is still. Player edits, tiles, layers and scene cuts run while
paused.

### 3.3 Retargeting

A change can arrive while the same thing is still easing (a coast that
flips back at snowglobe pace). The new ease starts from the **value now
shown**, not from the old start, with a fresh duration. Nothing restarts
from a stale value, so nothing jumps backwards.

### 3.4 Where eases are evaluated

- **Per leaf on the GPU:** a sparse **ease table** (leaf, class, start
  wall time, duration, from-value) in one storage buffer, with an index
  word per leaf in the keyframe record (0 = none). The vertex and
  fragment stages read the class's curve, blend from-value to the
  keyframe value, and drop entries past their end. The uniform carries
  the frame's wall time. Entries are bounded by the change budget (0d's
  refinement limit per tick, marks' budgets).
- **Per tile on the CPU:** mosaic epochs, µ rebakes, tile arrival: the
  cross-fades bands 0 and 1 already specify, with their durations taken
  from the class rows here.
- **Per instance:** life orders grow in and shrink away by rank (band 1
  §4.4); the ease scales the threshold, not the instance.

### 3.5 The classes

Each change's timestamp is the sim time it happened (inside the tick
where the sim knows it, as marks do); the viewer starts the ease when
`P` passes it.

| Class | Made by | What eases | Notes |
|---|---|---|---|
| `refine`, `coarsen` | stored refinement (0d) | new leaves start at the old tree's `Space::sample` at their sample positions (smooth, not the parent's copy) and ease to their own values | the CDLOD morph, for stored leaves; viewed refinement (LoD tiles) morphs by distance and is not a time ease |
| `crust_insert`, `crust_remove` | tectonics' boundary solve ([port plan §4.6](port-plan-0c.md#46-insertion-at-ridges-removal-at-trenches)) | the particle's weight in its leaf's bins | with continuous rotation these are the only "plate jumps" left; plate motion itself is the `plate` kind (§2.3) |
| `plate_relabel` | rifts, merges, boundary moves | plate colours and boundary lines (map modes, overlays) | relief doesn't change with a label |
| `coast_flip` | the coast process | coast class, land/sea flag, beach and cliff looks | [microclimate §3.10](microclimate-spec.md#310-coastal-spray) asks for this |
| `channel_switch` | routing (an avulsion) | the bed's look to an abandoned channel | [band 1 §5.4](band1-spec.md#54-time) |
| `climate_class` | climate | categorical outputs (biome, sea-ice class, permafrost) | continuous climate fields need no ease: tendencies (§3.7) |
| `mosaic_epoch`, `microclimate_rebake` | bands 0 and 1, µ | per-tile cross-fades | duration from `bands.toml [mosaic] blend_s`, one source |
| `mark_birth`, `mark_end` | marks ([marks §2.3](marks-spec.md#23-in-time-birth-ageing-and-death-without-a-pop)) | relief and fresh look in; out with the fold channel rising in step | "the viewer's blend time" there is these rows |
| `order_appear`, `order_vanish`, `role_switch` | life regions | instance thresholds by rank; cover colour and placeholder sets | `min_ticks_from = "core:life"`: life's cadence, read from `schedule.toml` |
| `tile_arrive`, `layer_switch` | the app | a late tile; a layer or map-mode switch (today a restart, a pop) | run while paused |
| `player_edit` | commands | §2.7 | run while paused |
| `scene_cut` | load, new world, time backwards | nothing: a cut | a change the player asked for; the pulse test skips 1 s after one |

```toml
{{#include ../app/assets/pace.toml:eases}}
```

### 3.6 Events

Events (growth §3; impacts plan steps 1–4) carry a sim timestamp and
**play when `P` passes it**, in wall time, with durations from their own
table (`events.toml`, later). Their lasting results (a mark, a field
change) ease by their classes. Two limits:

- **Rate:** at most `max_per_s` start a wall second; the rest show only
  their eases, and the companion window lists them.
- **Pace:** above the hold pace (the band 0 mosaic's rule,
  `bands.toml [mosaic] hold_factor`), events too short to see play only
  their ease, as marks §2.3 says.

```toml
{{#include ../app/assets/pace.toml:events}}
```

### 3.7 Climate cadence

With climate and gyres published as tendencies
([port plan §2.4](port-plan-0c.md#24-solve--tendency-per-process-kind)),
the climate's cadence no longer shows as a step in any field: a solve
changes rates, which §2.3 shows as speed changes at keyframes. The only
climate eases left are its categorical outputs (`climate_class`) and µ's
rebake. The cadence itself (T2: every 2 ticks; T4: forecasts every 5)
is a sim choice, tuned once in 0d with the pulse test, and doesn't enter
this file.

## 4. The pace controller

The controller runs on the sim thread and owns one number: the
**planned pace** in Myr per wall second. From it come the metronome's
tick period and the presenter's speed.

```text
target   = era_pace(world, mode) × bias × view_factor            (each eased, log space)
capacity = cpu_share × 1 / cost_q95(cost_window_s) × dt           (Myr per wall second)
planned  = min(target, capacity_eased)
```

### 4.1 Era pace from decisions

The pace of an era comes from the decisions the player makes in it
(owner, via timescales: about 2.5 minutes for the Hadean was too fast to
decide, plan and act):

```text
gameplay Myr/s  = 100 / (decisions_per_100myr × seconds_per_decision)
snowglobe Myr/s = snowglobe_myr_s
```

A density per 100 Myr rather than a count per era, because the sim's
eras vary by seed from tens of Myr to Gyr (timescales §3): a longer era
offers more to decide, not the same amount spread thinner. Eras are
found from world state (milestones and life's shares), never from the
wall clock or Earth's dates, and blend in log space by their share as
`rules/pace.luau` does today, so the target never steps. At 60 s per
decision the Hadean takes ~16 min and a run from the Hadean to tool
users ~1.5–2 h (the roguelike's run length, growth §9); snowglobe
takes ~20 min.

```toml
{{#include ../app/assets/pace.toml:eras}}
```

The era rule stays in Luau (it decides; §7): `rules.pace(w, mode)`
reads the `[[era]]` rows and returns the target, so a mod's era or a
scenario's own pacing needs no Rust. Decision points (the roguelike's
drafts at era boundaries, growth §9) are a Luau hook that can ease the
pace down or pause; layer 3 decides which.

### 4.2 Mode, bias and zoom

```toml
{{#include ../app/assets/pace.toml:controller}}
```

- **Mode** (gameplay or snowglobe): switches ease over `mode_ease_s`
  (T6, 5 s). The key and menu entry (T6 suggests `Backslash` and a Time
  menu toggle) go in `controls.toml` and `menus.toml` when layer 1
  builds it. The mode never changes physics.
- **Bias** (`[`, `]`): multiplies by `bias_step` within
  `bias_min`–`bias_max`, eased over `bias_ease_s` (today it applies at
  once). One press past `bias_max` runs **unthrottled**: the metronome
  steps as fast as the CPU allows, and the presenter plays at the
  measured rate, smoothed, so the picture still lags rather than beats.
- **Zoom** slows time near the ground, so the ground doesn't heave under
  the camera:

```toml
{{#include ../app/assets/pace.toml:view_factor}}
```

### 4.3 The metronome and the step cost

Ticks run on a **metronome** at the planned rate: tick `n + 1` is due one
period after tick `n` was due, not after it finished. A late tick moves
the next due time by at most `max_bank_ticks` periods; beyond that the
metronome **slips** (drops the debt) rather than bursting. Today's
`due` counter banks 4.

Step cost is measured per tick (the `Timings` by process id of
[port plan §3.17](port-plan-0c.md#317-world-step)). The capacity is
planned on the `cost_quantile` (95th percentile) cost, not the mean, so
the planned rate is one the sim can hold *evenly*: a rate at the mean
would leave dear ticks late and make arrivals jitter. When the CPU can't
reach the target:

- the planned pace **eases down** to the capacity over
  `cpu_down_ease_s`, and back up over `cpu_up_ease_s` when the cost
  falls (slower up than down, so it doesn't hunt);
- **physics is never coarsened.** The game runs slower than its target,
  never less accurately (owner, timescales). No cadence, level or
  iteration count depends on the pace;
- the UI shows the achieved pace first, the target beside it, and a
  "CPU-limited" mark below `cpu_mark_ratio` of the target for longer
  than `cpu_mark_after_s` (timescales §7.2).

Forecast ensembles compete for the CPU; the fan rule decides when they
run:

```toml
{{#include ../app/assets/pace.toml:forecast}}
```

### 4.4 Speed changes, pause and resume

Every speed change is an ease in log space, so halving and doubling take
equally long, and the presenter follows the planned pace as it eases:

| Change | Ease | Note |
|---|---|---|
| era blend | `pace_ease_s` | the target moves with life's shares |
| mode switch | `mode_ease_s` | T6 |
| bias step | `bias_ease_s` | new: today instant |
| zoom | `view_factor.ease_s` | today's 1 s |
| CPU limit | `cpu_down_ease_s` / `cpu_up_ease_s` | new |
| pause | `pause_ease_s` | a brake to zero; `P` drains the buffer to the newest tick, so a paused picture is the newest state and edits apply to what is seen |
| resume | `resume_ease_s` | from zero, the lag refills by the servo |

The presenter limits the shown speed's rate of change to the fastest of
these eases, so a burst of commands (several `]` presses) still reads as
one smooth acceleration.

### 4.5 What the player reads

- The clock shows `P` as planet age.
- The pace readout shows the achieved pace (the presenter's speed,
  smoothed over a second), the target beside it, and the CPU mark.
- The dev panel and `out/viewer.jsonl` add the lag (wall seconds), the
  presenter's mode (interpolate or extrapolate), holds, extrapolations,
  the stride and the metronome's slips.

## 5. The pulse test

Beats are periodic, so the test looks for **spectral peaks**: power at a
frequency far above the spectrum's median. Variance alone misses a
regular beat that is small, and flags noise that isn't periodic; the
owner notices rhythm. Spectra are Welch-averaged (segments with 50 %
overlap), which makes the median bin a stable floor: with 10 or more
segments, noise exceeds 6 × the median in well under one bin in a
thousand.

```toml
{{#include ../crates/sim/data/pulse.toml:pulse}}
```

### 5.1 Sim side (0d runs and enforces)

On top of `sim::baseline::pulse` (0a), on the sim-space world:

| Series | Per | Fails when |
|---|---|---|
| change of each drawn field (temperature, ice, vegetation, coasts, relief, biomass; and µ's snow and frost days on one context tile, as [microclimate §10](microclimate-spec.md#10-what-µ-forces-on-0c-0d-0e-and-on-life-placement) asks): area-weighted mean of \|Δ\| per tick | tick | Welch power at any loop period or harmonic over the median bin > `field_peak_ratio_max` |
| step cost | tick | the same on cost > `cost_peak_ratio_max`; p99 / median > `cost_spread_max` |
| seam: mean \|Δ\| on faces between leaves of different stagger chunks over faces inside a chunk, per process | tick, averaged | > `seam_ratio_max` |

The loop periods are **derived from `schedule.toml`** (each cadence and
the least common multiples of pairs), replacing the hand list in
`baseline-defs.toml [pulse] loop_periods`, a copy that would drift. 0.1
fails this test by three to five orders of magnitude; the point of 0c's
tendencies is to pass it.

### 5.2 Presentation side (0d records, layer 1 enforces)

In the app, as a frame bench mode (`PLANETSIM_BENCH` with a pulse view
set; output `out/pulse.jsonl`), the sim running at a fixed pace, the
camera still:

| Series | Per | Fails when |
|---|---|---|
| probe change: mean \|Δ\| over `probe_leaves` leaves (Morton-spread) of each drawn field, evaluated with the frame's weights and eases (what the GPU draws) | display frame | Welch power in `band_hz` over the median bin > `frame_peak_ratio_max` |
| picture change: `frame_diff`'s mean and block luminance change (the bench's zoom sweep, reused with a still camera) | display frame | the same; and any frame over `pop_ratio` × its running median and over `pop_floor` (a pop: a change that wasn't eased) |
| shown speed: `ΔP / Δw` | display frame | coefficient of variation > `clock_cv_max` at a steady target |
| frame time | display frame | p99 / median > `frame_spread_max`; a hitch (over `hitch_ratio` × the running median and over one refresh interval, detected) |
| holds | run | more than `holds_max` |

The band runs from 0.1 Hz (10 s breathing, the beat the owner saw at
plate-step paces) to 15 Hz; slower beats are the sim side's to catch in
ticks. A run lasts `run_s` (12 periods of the lowest frequency).

### 5.3 Worlds, views and scripts

- **Worlds:** the 0a fixture's three seeds, regenerated on sim-space in
  0c (the frame bench world `world-L6-S1-400` becomes its level 7
  successor), plus a young lifeless world (fast pace, CPU-limited at
  level 7 in snowglobe: the degrade path) and a modern-life world (slow
  pace: extrapolate mode when zoomed in).
- **Views:** the globe at home; orbit at 150 km; land at 38 km; the
  lowest camera (band 0 once layer 1 has it); the map; and the zoom
  sweep (the view factor eases while the camera moves).
- **Paces:** gameplay and snowglobe, each steady, plus a **script**: two
  `]` at 30 s, one `[` at 60 s, a mode switch at 75 s, pause at 95 s,
  resume at 100 s. The script checks that every speed change is an ease
  (no shown-speed step above the eases' slope) and the pause brakes.
- **Stall injector:** a dev switch that sleeps the sim thread for a set
  time every N ticks (e.g. 80 ms every 37 ticks), to check that the
  margin and servo absorb it with no hold.
- **Determinism:** one run with the presenter on and one headless give
  the same `world_hash`: presentation never feeds back.

## 6. What happens to `smooth.rs`

| Part | Fate |
|---|---|
| `min_jerk_weights` and its use of four slots | **stays**, as the `smooth` kind's path (§2.3): fields written in jumps, such as Luau writes outside tendencies or a mod's process during the port |
| burst period keyframes (`burst_myr`, period-boundary alignment) | deleted: no burst period exists once plates and slow solves go through tendencies |
| pace measured from arrivals (`PACE_WINDOW_S`, `arrivals`) | deleted: the controller announces the planned pace |
| `MARGIN_FRAMES`, `CATCH_UP_S`, `TICK` | replaced by `[presentation]` keys; the fixed 60 Hz timer goes (weights per rendered frame) |
| restart on layer switch, new mesh, pause | layer switch eases (`layer_switch`); a tree change eases (`refine`, `coarsen`); pause brakes; only a scene cut restarts |
| the thread, the `waiting` queue that forwards UI data as playback reaches it, `carry` | move to the new `sim_bridge/present.rs`, which holds the presentation clock, the servo, interpolation and extrapolation weights, the ease table, and the telemetry |
| the slot buffer and the GPU blend of four weighted slots | stay: linear interpolation and extrapolation are weights on the same slots, so the main path needs no shader change; the ease table is the shader addition |

`smooth.rs` ends as one small module: the minimum-jerk weights and their
tests, called by `present.rs` for `smooth` fields. If no field uses it
after layer 1, it is deleted (the replan: deleting is part of the step).

## 7. Rust, TOML and Luau

| Goes in | What |
|---|---|
| **Rust** | the four clocks; the presenter (`present.rs`): servo, interpolation, extrapolation, correction blends, the ease table and its GPU twin; the `Ease` curves (CPU and generated WGSL); the metronome, cost measurement, capacity and CPU limit; presentation kinds from field declarations; the pulse metrics (reusing `baseline::pulse`'s DFT and Welch); telemetry |
| **TOML** (`app/assets/pace.toml`) | every constant above: presentation, controller, view factor, forecast, eras and their densities and caps, ease classes with curves and durations, event limits, pulse thresholds |
| **Luau** (`rules/pace.luau`) | the era rule: which era the world is in, the blend, mode differences; decision-point slowdowns (layer 3); a scenario's own pacing |

A mod adds `[[era]]` rows (a new milestone era) and `[[ease]]` rows for
its own change classes, and retunes core rows with patches. A new curve
or a new presentation kind needs Rust. The checker validates
`pace.toml`: known curve names, `wall_s` or `wall_s_from` but not both,
`min_ticks` or `min_ticks_from` (a registered process) but not both,
eras whose `enter` names a milestone key or `start`, and `blend_by`
naming a share the world exposes to Luau.

## 8. Requests

**On 0c:**
1. Make the base tick a knob, `numerics.step_yr` (timescales §7.1; today
   `dt = 1e5` is a literal in `runner.rs` and the examples); the
   controller and presenter read it.
2. Give each field declaration a **presentation kind** (§2.3), derived
   by default (stock or intensive: `linear`; crust-carried: `plate`;
   ids: `discrete`) and overridable in the declaration or `fields.toml`.
3. Publish each tick's **change list**: discrete changes with class and
   sim timestamp (crust insert and remove per leaf, plate relabels, coast
   flips, avulsions, climate classes, marks, life order changes) and
   events. Classes are ids from `pace.toml [[ease]]`, so the list and the
   table are checked against each other.
4. Ship each plate's rotation per tick with the frame.
5. **Luau periodic writes as tendencies:** a periodic hook's writes to a
   data field are applied in equal parts over the hook's cadence by
   default (data-schemas §4.1), so `rules_era` (cadence 50) doesn't step
   the fields it writes. A write marked immediate is allowed and its
   field presents as `smooth`.
6. Keep the old smoother working through the port (port plan §3.18 says
   so); keep `burst_myr` in the frame until layer 1 removes it.

**On 0d:**
1. Run the sim-side pulse test (§5.1) and enforce it on the baseline
   worlds; derive loop periods from `schedule.toml`; tune the cadences
   (T2, T4) with it.
2. Record the presentation-side series (§5.2) on the old smoother as the
   reference layer 1 must beat (no failure yet).
3. Timestamp stored refinement and coarsening, list them in the change
   list, and cap them per tick (a refinement budget), so eases don't
   pile up.
4. Add the stall injector and the determinism check (§5.3).

**On layer 1:**
1. Build `present.rs` and the ease table; cut `smooth.rs` (§6).
2. Replace the `due` counter with the controller and metronome (§4);
   read `pace.toml` through the runtime loader; move `view_time`,
   `PACE_EASE_S`, `VIEW_EASE_S`, the bias limits and `FORECAST_EVERY`
   into it and delete the constants.
3. Rewrite `rules/pace.luau` to read the `[[era]]` rows (its stage
   table goes).
4. Add the mode key and menu toggle (T6) to `controls.toml` and
   `menus.toml`.
5. Make the presentation thresholds failing checks; the bench's
   `POP_RATIO`, `POP_FLOOR` and `HITCH_RATIO` read `[pulse]`.
6. Show `P` as the clock, and the pace readout and telemetry of §4.5.
7. Band 0's hold rule reads the presenter's shown pace.

## 9. Decisions and open questions

### 9.1 Decisions for review

Taken unattended from the replan, the timescales plan, the owner's
viewer-motion notes and DESIGN.md. *Reverse* says how to undo each.

1. **Four clocks; drawn sim state reads only presentation time** and the
   clock the player reads is `P`. *Reverse:* show the newest tick's time
   on the clock (it then runs ahead of the picture by the lag).
2. **One keyframe behind, with a stride** that caps keyframes at 20 a
   second. *Reverse:* `max_keys_per_s` high (a keyframe every tick; more
   packing).
3. **Extrapolate mode past 3 s of lag** (T8), by dead reckoning from the
   last two keyframes. *Reverse:* `max_delay_s` very large (always
   interpolate; up to tens of seconds of lag near the ground).
4. **A late tick: margin, slow, extrapolate, hold; never burst.**
   *Reverse:* `max_speed_dev` 0 and `extrapolate_max` 0 (hold at once).
5. **Pace is fed forward** from the controller to the presenter, not
   measured from arrivals. *Reverse:* measure arrivals as `smooth.rs`
   does.
6. **Eases in wall seconds, with a floor in ticks and a cap,** frozen
   while paused except edits, tiles, layers and cuts. *Reverse:* eases in
   presentation time only (`wall_s` 0, `min_ticks` set).
7. **Retarget from the shown value.** *Reverse:* none sensible.
8. **Smootherstep for geometry, smoothstep for cross-fades.** *Reverse:*
   per row.
9. **Crust-carried fields present in the plate frame** with slerped
   rotations. *Reverse:* `linear` on fixed leaves (ghosting once leaves
   refine).
10. **New leaves start at the old tree's smooth sample,** not the
    parent's value. *Reverse:* start at the conserving remap's copy.
11. **Era pace from decision density, 60 s per decision** (T1, T7
    values). *Reverse:* edit the rows; or go back to the stage factors.
12. **Gameplay is the default mode,** revising T5, because tools and
    credits exist. *Reverse:* `default_mode = "snowglobe"`.
13. **The bias eases over 1 s.** *Reverse:* `bias_ease_s` 0.
14. **Capacity from the 95th percentile cost, ease down 2 s, up 5 s.**
    *Reverse:* `cost_quantile` 0.5, equal eases.
15. **A metronome with a bank of 2 that slips,** replacing the bank of 4.
    *Reverse:* `max_bank_ticks` 4.
16. **Pause brakes over 0.25 s and drains the buffer,** so the paused
    picture is the newest state. *Reverse:* `pause_ease_s` 0 (a stop,
    and the paused picture is up to a keyframe old).
17. **Edits skip the lag** (§2.7). *Reverse:* show edits when `P`
    reaches them (up to a keyframe late).
18. **Weights per rendered frame on the render thread,** no fixed 60 Hz
    timer. *Reverse:* keep a timer at the detected refresh rate.
19. **`pace.toml` lives in `app/assets`.** *Reverse:* move it to
    `crates/sim/data` if a sim crate ever reads it (none should).
20. **The pulse test is spectral (Welch, peak over median bin)** with
    the thresholds in `[pulse]`; sim side enforced in 0d, presentation
    side recorded in 0d and enforced in layer 1. *Reverse:* thresholds
    per series.
21. **A load, a new world and time running backwards are cuts,** not
    eases. *Reverse:* give `scene_cut` a duration (a cross-fade of the
    whole picture).
22. **Luau periodic writes become tendencies** by default. *Reverse:*
    immediate writes, presented as `smooth`.
23. **The forecast cadence and fan rule live in `pace.toml
    [forecast]`** (a home for port plan decision 13). *Reverse:* an app
    setting elsewhere.
24. **The zoom floor stays 0.03** (T9), since extrapolate mode bounds
    the lag near the ground. *Reverse:* `view_factor.floor` 0.1.
25. **`smooth.rs` keeps only the minimum-jerk fallback;** the main path
    is `present.rs`. *Reverse:* grow `smooth.rs` in place.

### 9.2 Open questions

Each has the default above; none blocks layer 1.

1. **Seconds per decision and the era densities** need playtests
   (timescales question 1). Default: 60 s and T1's densities. Tune from
   telemetry: wall time per era, actions, fan views and idle time; lower
   a density where idle time is over ~30 % of the era, raise it where the
   player slows the game.
2. **Pace at band 0** is deferred by the owner (roadmap, 2026-12-12).
   Default: the zoom factor and band 0's hold rule only; no mode change
   on entering band 0.
3. **Decision points:** at a roguelike draft, ease to a pause or slow
   down? Default for now: no hook; layer 3 decides.
4. **Worlds stalled in one era for Gyr** (T10). Default: nothing
   automatic.
5. **Dead reckoning near the ground:** an extrapolated rate that changes
   sign overshoots before the correction. At slow paces the overshoot is
   a fraction of a tick's change, so it should be invisible; the pulse
   test's modern-world zoomed view will tell. Fallback: ship the
   tendencies of drawn fields and extrapolate with them.
6. **Stride and process cadences:** a stride that shares a factor with a
   non-staggered cadence (gyres at 6) could alias a cost beat into
   keyframe spacing. Tendencies should leave nothing to alias; if the
   test shows a peak, prefer strides coprime to the global cadences.

### 9.3 Hand-synced copies found

- `baseline-defs.toml [pulse] loop_periods` repeats `schedule.toml`'s
  cadences by hand; 0d derives them (§5.1).
- `rules/pace.luau`'s stage table holds the shares and factors
  `pace.toml [[era]]` will own; layer 1 makes it read the rows.
- `smooth.rs`'s docs describe the 1 Myr burst cycle that 0c removes;
  they go with §6.
