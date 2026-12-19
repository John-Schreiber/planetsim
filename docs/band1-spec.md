# Band 1 spec: stands, boulders, channels and surf at ~10 m

*Status: spec, build-free (2026-12-12, branch `band1-spec`). This is the
second half of [the replan's](replan-human-scale.md) Layer 1 design, after
the [band 0 spec](band0-spec.md) (accepted by the owner, 2026-12-11).
Nothing here is built. Open choices are in "Decisions for review" at the
end and in the worklog `worklogs/2026-12-12-band1-spec.md`.*

Band 1 is ~10 m detail, seen out to ~1 km
([scale ladder](growth-directions.md#the-scale-ladder-planned-from-human-scale-outward)).
It is where single plants become stands, stones become boulder fields and
rills become streams. A person standing on the ground sees band 1 as the
middle distance, from ~100 m to the horizon of a valley; a camera hovering
20–300 m up sees nothing else.

The method is band 0's: design the scenes first, write down every input
they need from outside, and make that list the spec for the outer bands
and the sim. Band 1 also has a job band 0 did not: it must meet band 0
with no pop and no seam, and hand over to band 2 the same way.

The page has nine parts:
1. six reference scenes, plus band 0's scenes seen from band 1;
2. the merged input list (what is new or changed against band 0's);
3. requirements for the outer bands and the sim, by provider;
4. how bands 0, 1 and 2 blend in space;
5. budgets, the planet-size cap, time and stateless generation;
6. the Rust, data and Luau split;
7. what band 1 changes in band 0 and in the tables;
8. decisions for review;
9. open questions.

## 0. Ground rules for every scene

### The viewer

- **Two views.** The *eye view* is band 0's (1.7 m, walking on W A R S):
  band 1 is everything from ~100 m to ~1 km. The *hover view* is the
  camera 20–300 m above the ground, looking down at 20–60°: band 1 fills
  the screen and nothing hides it, so it is the costly case and the one
  the bench prices (§5.1). Above ~300 m band 2 takes over (decision 2).
- **Pixel size.** With a 60° vertical FOV on a 3840×2160 screen, one pixel
  spans ~0.5 mrad: ~5 cm at 100 m, ~0.5 m at 1 km. The CDLOD target of
  8 px per quad edge (`tile_px` in `app/assets/graphics.toml`) gives a vertex
  spacing of ~0.4 m at 100 m and ~4 m at 1 km.
- **What that means in the tree.** On Earth a face edge is
  π/2 × 6,371 km ≈ 10,000 km, so a tile at level L is 10,000 km / 2^L
  across, with 33×33 vertices:

  | Tile level (Earth) | Tile size | Vertex spacing | Typical distance |
  |---|---|---|---|
  | 16 | ~153 m | ~4.8 m | ~1.2 km |
  | 17 | ~76 m | ~2.4 m | ~600 m |
  | 18 | ~38 m | ~1.2 m | ~300 m |
  | 19 | ~19 m | ~0.6 m | ~150 m |
  | 20 | ~9.5 m | ~0.3 m | band 0 |

  So band 1 is drawn on levels ~16–19, band 0 on ~19 and finer. The level
  numbers are derived from the radius (one more level per doubling), never
  typed in. A band is not a set of levels: it is a set of octaves,
  features and instance classes, each faded in and out by the vertex
  spacing it is drawn at (§4).
- **The view is a frozen moment of a slow world** (band 0 §0). Band 1's
  fast processes (surf, floods moving bars, canopy gaps, avalanches, herds
  grazing) are stationary samples too (§5.4).

### Providers

Band 0's provider codes hold
([band 0 §0](band0-spec.md#words-used-for-providers)), with one change:
**D** here means terrain from bands 2–3 (band 1 adds its own octaves on
top, and band 0 adds its own on top of band 1's). Band 1 reads nothing
from band 0.

A level-13 leaf, the finest stored on Earth (`refinement.toml`'s
`max_level`), is ~1.2 km across: about one band 1 view. A quiet interior
leaf can be ~20 km. **Everything that varies inside a band 1 view comes
from D, µ, marks and the seed**, as for band 0.

## 1. Reference scenes

Each scene lists what you see at the band's detail scale (features
3–30 m, seen from 10–100 m), out to ~1 km, and what the neighbouring
bands show of the same things; then light, motion and sound; a sketch;
the inputs. Albedos and rates are Earth values, as starting points.
Numbers that are knobs live in `detail.toml` (§6), not on this page.

### 1.1 River reach and floodplain

*Where:* a mid-size river leaving the mountains onto a valley floor, in a
temperate, humid climate. Bankfull discharge ~100–300 m³/s, slope
0.002–0.01. In sim terms: a leaf with routed discharge of a few tens of
m³/s, a channel of order 4–5 in the band 2–3 network, gravel regolith
(alluvium, outwash), and a harvester order with a high water need along
the banks.

**At ~10 m.**
- *The channel:* 30–60 m wide at bankfull (width ≈ a·Q^0.5, Leopold &
  Maddock). Where the slope is above the braid threshold
  (S > 0.012·Q^−0.44, Leopold & Wolman), it splits into braids around bare
  bars; below it, one thread meanders with a wavelength of ~11 widths.
- *Bars:* gravel bars 20–100 m long, bare and pale when young, then
  carrying a pioneer cover, then a young stand. Their ages come from the
  bar mosaic (§5.4), so a reach shows every stage at once.
- *Riffles and pools* alternate every ~6 widths: white water over cobbles
  and boulders (0.3–2 m, rocks class) at riffles, dark smooth water in
  pools.
- *Cut banks* 1–3 m high on the outside of bends, showing regolith layers
  and roots; *point bars* on the inside.
- *Drift logs* on bar heads (rocks class, from the riparian order's dead
  bodies).

**Out to ~1 km.**
- The braid plain or meander belt, with abandoned channels and oxbow ponds
  where the ground is less than ~2 bankfull depths above the channel
  (height above nearest drainage, HAND).
- Terraces as steps 2–10 m high at the valley sides (band 2's landform
  record: incision history).
- The riparian stand as a ribbon of the water-loving order; hillslope
  stands of other orders above.

**Neighbours.** Band 0 draws gravel and sand patterns, ripples, the water
surface and its foam. Band 2 draws the river as a ribbon whose width is
the **same** hydraulic-geometry function (one function, decision 11), so
the river doesn't change width at the band edge.

**Light.** Specular water with Beer–Lambert colour from suspended sediment
(turbid in the flood phase of the mosaic). Bars bright (albedo ~0.2–0.3
dry), the riparian stand dark.

**Motion.** Flow speed from Manning's rule on the channel's depth and
slope; foam streaks on riffles; drifting debris; the stand swaying.

**Sound.** Riffles rush; pools are quiet.

**Sketch** (hover view, looking downstream):

```text
   hillslope stand ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   ___ terrace riser (2–10 m) ________________________________________
      floodplain   ,,,,   oxbow (  )   ,,,,,,,,   riparian ^^^^^^^^^
   ^^^^^^^^^^  ,,,    _____________________          ^^^^^^^^^^^^^^^
   ^^^^^^^  ..bar..  /~~~~~ riffle ≈≈≈≈ ~~~~\  ..point bar..  ^^^^^^
   ^^^^^  ...young.. ~~~ braid ~~ pool ~~~~~~~\___cut bank (1–3 m)___
   ^^^^^^^  ..bare..  ~~~~~~ ≈≈≈≈ riffle ~~~~~ logs = =   ^^^^^^^^^^^
   width 30–60 m; riffles every ~6 widths; bars by age: bare/pioneer/young
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| channel network | centrelines, order, upslope area per segment | m, order, m² | D (band 2–3 channel function) | derived |
| discharge | mean routed flow through the leaf | m³/s | F | stored |
| discharge variability | bankfull over mean, flood size | ratio | F | new, derived |
| channel slope | braiding, flow speed | m/m | D | derived |
| bed and bank grain | gravel or sand, bar look, bank height | mix | F (`regolith_mix`), C | stored |
| bank strength | roots binding banks narrow the channel | 0–1 | O (role `binds_sediment`) | derived |
| suspended sediment | water colour | g/m³ | F | derived |
| HAND | floodplain, oxbows | m | D (new) | derived |
| terraces | risers along the valley | m, age | D (band 2 landform record) | derived |
| riparian order | cover, height, pigment, water need | role stats | O | stored stats |
| bar age | the stage each bar shows | phase | S + `bar_migration` mosaic | derived |
| seed | bars, braids, logs | — | S | — |

### 1.2 Surf coast: cliffs, stacks and a pocket beach

*Where:* an exposed mid-latitude coast facing a long ocean fetch,
sandstone or basalt cliffs with a beach in a bay. In sim terms: coast
types `cliff` and `beach` (`coasts.toml`), wave energy flux 20–50 kW/m
(exposed Atlantic Europe is ~40–70), tide range 2–4 m.

**At ~10 m.**
- *Breakers:* significant height 2–3 m and period 10–12 s give
  ~35 kW/m (P ≈ 0.49·H²·T kW/m). They break where the depth is
  H / 0.78 (~3 m), so the surf zone is ~100 m wide on a sand beach of
  slope 0.03 and ~20 m on a steep gravel beach: two or three lines of
  white water at once.
- *Swash and foam:* sheets of foam running up the beach face; foam strand
  lines (`foam` material); wet sand dark below the last swash.
- *Beach cusps* on steep, coarse beaches, spaced by the swash
  (λ = g·T²·tanβ/π ≈ 40 m at T = 11 s, tanβ = 0.1).
- *The cliff:* 20–60 m, faces cut along joint sets (C), a wave-cut notch
  at the high-tide line, a wave-cut platform at low tide, caves where
  joints cross.
- *Stacks and arches* offshore, along the joints.
- *A boulder beach* at the cliff foot: blocks sized by joint spacing,
  rounded by the waves (rocks class).

**Out to ~1 km.**
- Headlands and bays (band 2–3 coastline), the next headland in spray
  haze.
- Rip channels: gaps in the breaker lines every few surf-zone widths.
- The cliff-top stand, low and wind-shaped (wind exposure, salt spray).

**Neighbours.** Band 0 draws swash films, foam bubbles, sand ripples and
the platform's pools. Band 2 draws the surf zone as a white band of the
**same** width (one surf function).

**Light.** Foam bright (~0.5), wet sand dark, spray backlit against a low
sun, turquoise water over sand, dark water over rock.

**Motion.** Wave trains at the wave period on the view clock (§5.4),
swash, spray bursts at the cliff foot, the cliff-top stand leaning
downwind.

**Sound.** The boom of breakers, the hiss of swash, cobbles rattling on a
boulder beach.

**Sketch** (eye view from the cliff top, looking along the coast):

```text
  spray haze ..... next headland /\___
   stack |  |  arch |~|        /      \______  cliff 20–60 m (joint faces)
  ~~~~~~~|__|~~~~~~~|_|~~~~~~/  cave  notch  \___
  ≈≈≈≈≈≈≈≈≈ breaker line ≈≈≈≈≈≈≈   ≈≈≈≈≈≈≈≈≈≈≈≈≈≈  <- rip gap
  ≈≈≈≈≈≈≈≈≈≈≈≈ breaker line ≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈≈
  ~ ~ swash foam ~ ~ cusps ) ) ) ) )  wet / dry sand   oo boulder beach oo
  surf zone ≈ breaking depth / beach slope: ~100 m (sand) to ~20 m (gravel)
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| wave energy | breaker height, surf width | W/m | F | derived |
| wave period | breaker spacing, cusps, motion | s | F | new, derived |
| wave direction | crest angle, refraction into bays, cusps | angle | F | new, derived |
| tide range, tide phase | platform exposure, swash line | m, 0–1 | F, G | derived |
| coast type | cliff, beach, which look | id | F (`coasts.toml`) | derived |
| shoreline, nearshore slope | where the water is, surf width | m, m/m | D (band 2–3) | derived |
| shore grain | sand or gravel, beach slope | grain | F (`regolith_mix`) | stored |
| cliff rock | material, strength, retreat rate | id, — | C → `materials.toml` | stored |
| joints, bedding | faces, caves, stacks, block size | m, angles | C | stored |
| wind, exposure | spray, stand shape | m/s, 0–2 | F, µ | derived |
| cliff-top order | stand height and shape | role stats | O | stored stats |
| seed | stacks, caves, cusps, rips | — | S | — |

### 1.3 Fault scarp across alluvial fans in a dry basin

*Where:* an arid extensional basin (basin and range): a mountain front
with alluvial fans at the canyon mouths, crossed by a fault scarp from an
earthquake ~500 years ago. In sim terms: a leaf in a rift zone (tectonic
landforms B/C), ~0.2 m/yr of rain, a `core:scarp` mark (offset 3 m), a
sparse shrub-like harvester order.

**At ~10 m.**
- *The scarp:* a step 3 m high crossing the fans. Its free face has
  crumbled; a debris slope at ~35° remains, rounding as it ages by
  hillslope diffusion (κ from the material's `d` and the climate,
  `detail.toml` `[scarp]`). Older scarps on the same front are lower and
  rounder.
- *Offset channels:* every wash steps down across the scarp, with a
  knickpoint and a small plunge pool.
- *Fan surface:* desert pavement (packed stones, dark with varnish where
  old; band 0 pattern, read here as a tone) cut by shallow braided washes
  2–10 m wide, pale and dry.
- *Boulders* up to 2–3 m at the fan head, finer downfan (rocks class,
  size by distance from the apex).
- *Shrubs* spaced 3–10 m, evenly (they compete for water), or in bands
  along the contour on the gentle lower fan (`[stand] banded`).

**Out to ~1 km.**
- The range front: a straight scarp line at the mountain foot, fan apexes
  at canyon mouths, older fan surfaces dark and smooth, active washes
  pale.
- A playa beyond: white salt crust (the `core:salt_crust` binding).
- Dust devils.

**Neighbours.** Band 0 draws the pavement stones, varnish, the scarp's
loose debris. Band 2 draws the fans as cones and the range.

**Light.** High sun and hard contrast: varnished pavement ~0.1–0.15
albedo against pale washes ~0.3. Low sun shows the scarp as a shadow
line kilometres long. Heat shimmer.

**Motion.** Dust devils, shimmer, little else.

**Sound.** Wind, gravel underfoot, nothing alive most of the day.

**Sketch** (eye view along the range front):

```text
   /\/\/\/\  range  /\/\/\/\/\/\  canyon mouth \/  /\/\/\
  /        \_______/            \____  apex ___/  \______
   fan (old: dark, smooth)  ::::  fan (young: pale washes) ====
  _________________|‾‾‾‾‾‾‾‾‾‾‾‾‾‾‾|____________________________   <- scarp 3 m (debris slope ~35°)
   ,  ,  ,  ,  ,  ,  shrubs 3–10 m apart  ,  ,  ,  ,  ,  ,
   == wash == knickpoint at scarp      O boulders near apex   ... playa (white) ...
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| scarp mark | line, offset, dip, age | m, rad, yr | M (`core:scarp`) | stored |
| hillslope diffusivity | how fast steps round | m²/yr | C (material `d`) × aridity | derived |
| aridity | diffusivity factor, stand pattern | ratio | F (precipitation over PET) | new, derived |
| fans | apex, radius, age of surfaces | m, yr | D (band 2–3 landform record) | derived |
| washes | ephemeral channels on the fan | — | D (channel network) + F (runoff) | derived |
| grain by distance | boulder size downfan | m | D + F (`regolith_mix`) | derived |
| exposure age | varnish, pavement | yr | C | derived |
| shrub order | spacing, height, cover | role stats | O | stored stats |
| playa | closed basin floor, salinity | g/kg | F (lake level, `salinity`) | stored |
| seed | washes, boulders, shrubs | — | S | — |

### 1.4 Alpine slope: snow, talus and the treeline

*Where:* a pole-facing mountain slope at the upper limit of the tallest
harvester order, in early summer (the season view setting). In sim terms:
a refined leaf with ~1 km of relief, mean temperature ~2 °C at the leaf,
~1.5 m/yr of precipitation, jointed granite.

**At ~10 m.**
- *Cliff bands* with faces along the joints, and chutes (gullies) where
  joints are close.
- *Talus cones* 20–100 m long below each chute, at ~35°, blocks
  0.3–3 m, the largest at the toe (fall sorting). The talus takes the
  cliff's colour (`talus` material, `tint = "source"`).
- *Snow* lingering in pole-facing hollows and as drifts in the lee of
  crests, with a cornice on the lee edge (snow depth with drift and
  scour, §2.6).
- *An avalanche path:* a stripe through the stand where only low,
  flexible bodies grow; its stage comes from the `avalanche` mosaic.
- *The stand's upper edge:* a closed stand below, then groups, then
  stunted, wind-cropped mats. The tallest order thins and shrinks as the
  local temperature nears its thermal limit, over `limit_spreads` of its
  trait spread (§3.5). So the line is a gradient that follows aspect and
  cold hollows, not a contour.

**Out to ~1 km.**
- The treeline as a ragged band, higher on sunny slopes and lower in
  avalanche paths and cold-air hollows.
- Snowfields, a cirque headwall, scree aprons as smooth grey fans,
  meltwater streams below the snow.

**Neighbours.** Band 0 draws single blocks, crusts on old faces, the snow
surface, stunted bodies. Band 2 draws the treeline as the edge of the
canopy texture and the snow cover.

**Light.** Snow 0.6–0.85, rock 0.15–0.3, deep shade in chutes, sharp
aspect contrast.

**Motion.** Spindrift off crests when the wind passes the transport
threshold, meltwater, the stand swaying below the line.

**Sound.** Wind, trickling water, a rock falling now and then (a seeded
occurrence on talus).

**Sketch** (eye view across the slope):

```text
           ___cornice__  /\  crest  /\___
   cirque /  snow drift  \/ cliff bands \  spindrift ~~~
         /  ||chute||  joint faces  ||chute||   \
        / /talus cone\   snow patch   /talus\    \
   ____/ / blocks 0.3–3 m \ (hollow)  / cone  \    \____
   , , krummholz  , , avalanche path , ,  stunted groups , ,
   ^ ^ ^  groups ^ ^ ^ |  low cover  | ^ ^ ^ ^ ^ ^ ^ ^ ^ ^
   ^^^^^^^^ closed stand ^^^^^^^^^^^^|^^^^^^^^^^^^^^^^^^^^^^^  (line higher on sunny side)
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| local temperature | where the stand thins | °C | µ | derived |
| snow depth | patches, drifts, cornices | m | µ (new output) | derived |
| precipitation seasonality | how much falls as snow | 0–1 | F | new, derived |
| wind, exposure | drift and scour, spindrift, cropping | m/s, 0–2 | F, µ | derived |
| slope, aspect, curvature, openness | chutes, hollows, avalanche zones | — | D, band 1 itself | derived |
| cliff rock, joints | faces, chutes, block size | id, m, angles | C | stored |
| ice | a small glacier or none | m | F (`ice`) | stored |
| order thermal limit and spread | the gradient at the line | °C | O | stored stats |
| order height mean and spread | stunting near the limit | m | O | stored stats |
| season | snow shown | 0–1 | G (view setting) | — |
| seed | chutes, blocks, avalanche paths | — | S | — |

### 1.5 A stand mosaic in a humid lowland

*Where:* band 0's [weird forest](band0-spec.md#14-a-weird-forest), seen
from a clearing at its edge and from the hover view. A K-dwarf world, the
column order in rings, a lower "fan" order in gaps and at edges, a bog in
a wet hollow, an old burn patch from the fire mosaic.

**At ~10 m.**
- *Columns* 8–15 m tall in rings 6–12 m across (habitus `spacing`,
  `clumping`), crowns of blade fans touching into a canopy.
- *Gaps* of 1–4 crowns where columns fell (the `canopy_gaps` mosaic),
  with young columns and the fan order in the light.
- *The edge:* a wall of crowns with a skirt of the fan order, which
  grows where side light reaches.
- *Fallen columns* as logs on the floor (rocks class).
- *The bog:* no columns (the ground is wetter than the column order's
  water tolerance), a low cushion cover of a shaper order, pools,
  peat (`core:soil_organic` high).

**Out to ~1 km.**
- The canopy as a surface: single crowns to a few hundred metres, then
  impostors, then the canopy shell (§4.4).
- A mosaic of stages: gaps, an old burn of young columns, the bog as a
  pale opening.
- Morning fog lying in the low ground (µ fog), crowns standing out of it.
- Emergent crowns on the skyline.

**Neighbours.** Band 0 draws the same columns at LOD0, at the same
places (placement cells, §4.4). Band 2 draws the canopy texture with the
same cover and colour (cover conservation, §4.4).

**Light.** A dark canopy (high pigment, albedo ~0.05–0.08), red-rich
light, bright fog, soft shadows.

**Motion.** Gusts as waves running across the canopy (a travelling phase
per instance, from the wind vector), fog drifting.

**Sound.** The canopy's dry clicking rising and falling with each gust.

**Sketch** (hover view, 80 m up):

```text
  ( )( )( )( )( )( )  ( )( )( )( )     ~~~~ fog ~~~~   ( )( )( )
  ( )(  rings  )( )   (  gap  )( )   ~~ bog ~~ (pale)   ( )( )( )
  ( )( )( )( )( )( )  ( )  ,, ( )     o o pools o o    ( )( )
  ( )( )( )( )   edge |,,,| clearing ,,,,,,,,,     young columns (old burn)
  ( )( )( )( )  skirt |,,,| (eye view stands here)  .:.:.:.:.:.:.:.:.:.
  crowns resolved to ~300 m → impostors → canopy shell; cover the same at every distance
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| orders' stats | biomass, size, pigment, thermal and water mean and spread | — | O | stored stats |
| habitus | crown, spacing, clumping, layer | table values | O (`habitus.toml`, `looks.luau`) | derived |
| lifespan | canopy gap period | yr | O (new, per order) | derived once |
| water tolerance | where the stand stops (bog) | 0–1 | O | stored stats |
| local moisture | bog, gap fill | 0–1 | µ | derived |
| fog | ground fog | 0–1 | µ | derived |
| fire regime | burn patches | yr | F | stored |
| soil organic | peat in the bog | kg/m² | F (data field) | stored |
| species | which species dominate each cell | ids | O, drawn per species cell | derived |
| wind, gusts | canopy waves | m/s | F, µ | derived |
| seed | positions, rings, gaps | — | S | — |

### 1.6 A grazed plain with mounds and herds

*Where:* a seasonally dry lowland (~0.6 m/yr, one wet season), a mover
order of large grazers (100–1,000 kg, groups of 50–500), a shaper order
whose colonies build mounds (traits `core:eusociality` and
`core:burrowing`, or `core:burrow_networks`), a low ground-cover order
and a sparse tall one, and a water hole.

**At ~10 m.**
- *Mounds* 1–4 m high, 20–40 m apart and evenly spaced (colonies keep
  their distance), each with a ring of denser, greener cover: mounds are
  nutrient islands.
- *The herd:* bodies about three body lengths apart, mostly facing the
  same way, grazing or walking.
- *Trails* 0.5–1 m wide, worn bare, converging on the water hole.
- *Wallows* near the water.
- *Tall harvesters* standing alone with a circle of shade and bare,
  trampled ground under them.

**Out to ~1 km.**
- The herd as a dark, moving patch with a dust plume behind it.
- A grazing gradient around the water hole: bare ground, then a short
  lawn, then taller cover further out (a piosphere).
- A line of the tall order along a dry channel.
- The mound field as regular dots.

**Neighbours.** Band 0 draws the same individuals at LOD0 (a member's
position is a function of the herd's state and its index), tracks and
dung. Band 2 draws the herd as the stand-in glyph and the piosphere as a
tint.

**Light.** Gold and pale in the dry season, green in the wet (season
setting); dust glowing in low sun.

**Motion.** The herd walks the trails to water at the hours its activity
period gives, then spreads to graze; gaits on the view clock; dust.

**Sound.** The herd's calls and footfalls, wind in the cover.

**Sketch** (hover view, 150 m up):

```text
   ,,,,,,,,,,,,,, tall cover ,,,,,,,,,,,,,,,,,    ^  ^  tall order on dry channel
   ,,,,  (m)  ,,,,,,  (m)  ,,,,,,  (m)  ,,,,,,     ^  ^  ^
   ,,  short lawn  . . . . trails . . . . ,,,,,  (m) mounds 20–40 m apart
   , (m) ..  bare ring  ..\  |  /..  ,,,, (m)        with green rings
   ,,,,,,,  wallows  ~~ water hole ~~  <<<< herd (moving) ~~ dust ~~
   ,,,  (m) ,,,,,,,,,,,,,,,,,,,,,,,,, (m) ,,,,,,  T  lone tall body, shade circle
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| mover order | biomass, size, group size, activity period | — | O | stored stats; derived once |
| water dependence | trails and the piosphere | 0–1 | O (new, per order) | derived once |
| day range | how far a herd ranges in a day | m | O (size) + `[movers]` | derived |
| water points | water hole, channels | — | D (channels), F (lakes) | derived |
| grazing pressure | lawn and bare ground | ratio | O (mover over harvester biomass) | derived |
| mound builders | colony density, body size | — | O (traits) | stored stats |
| cover orders | height, cover, pigment | role stats | O | stored stats |
| precipitation, seasonality, season | green or gold | m/yr, 0–1 | F, G | derived |
| time of day | herd activity | h | G | derived |
| seed | mounds, herd draw per day, trails | — | S + `herds` mosaic | — |

### 1.7 Band 0's scenes, seen from band 1

Band 0's scenes listed what shows at ~10 m and out to ~100 m. That is
band 1's content too; this table says what draws each item at band 1.

| Band 0 scene | Items at ~10–100 m | Drawn at band 1 by |
|---|---|---|
| [Lava field](band0-spec.md#11-fresh-lava-field) | tumuli, pressure ridges, ʻaʻā levees, kīpuka edges, collapse pits | `core:lava` mark's features (`flow_lobes`, `tumuli`, `pressure_ridges`); kīpuka as the mark's holes masking the stand |
| [Mat shore](band0-spec.md#12-pale-microbial-mat-shore) | tidal channels 1–3 m, zone bands, strand lines | a tidal-creek variant of the channel function (dendritic, sized by tide prism); zones from tide range and shore slope |
| [Burned slope](band0-spec.md#13-burned-slope-recovering) | snags, logs, rills to a gully and fan, the burn mosaic | snags as instances of the pre-fire stand (dead), logs as rocks class, the channel function below the channel head, the fire mosaic |
| [Weird forest](band0-spec.md#14-a-weird-forest) | columns, rings, clearings | scene 1.5 |
| [Karst upland](band0-spec.md#15-karst-upland) | bedding steps, dolines 10–50 m, swallets, erratics, scarp and scree | bedding steps from C; a `doline` feature from the karst field; erratics as rocks class inside `core:ice_max`; talus |
| [Glacier front](band0-spec.md#16-glacier-front) | ice cliff, seracs, crevasses, portal, braided outwash, moraine, trimline | `crevasses` feature from ice velocity; the channel function (braided) on outwash; `core:ice_max` mark's `moraine_ridge`, `trimline` |

## 2. The merged input list

Band 1 reads everything in [band 0's list](band0-spec.md#2-the-merged-input-list)
except band 0's per-vertex micro inputs, with the same ids, units and
"declared in" rules (Rust field if Rust must read it, data field if
only Luau and look bindings use it; namespaced ids). The tables below
list only what is **new** or **changed** for band 1. *Status* is as in
band 0 (*today*, *sim-space*, *planned*, *new*), plus *band 0* where band
0's spec already asked for it and band 1 needs it at a finer resolution.

### 2.1 Terrain detail from the outer bands (D)

| Input | Units | Resolution | Status | Scenes | Declared in |
|---|---|---|---|---|---|
| `core:channel_network`: segments with centreline, order, upslope area, head | m, order, m² | band 2 segments, down to first order | new (band 0 had only `channel_distance`) | river, fans, alpine, grazed | Rust (detail function) |
| `core:channel_discharge` (bankfull and mean, per segment) | m³/s | per segment | new: runoff × upslope area, scaled so the trunk matches the leaf's routed `discharge` | river, fans | Rust (derived) |
| `core:hand` (height above nearest drainage) | m | band 1 | new (derived) | river, grazed | Rust (derived) |
| `core:shoreline` (position, normal, nearshore slope) | m, m/m | band 2 | new (band 0 had `water_depth`) | surf | Rust (detail function) |
| `core:landform` (style, age, strike at a point: terrace, fan, cirque, scarp line) | id, yr, angle | band 2 | planned (S6 landform record), sampled here | river, fans, alpine | Rust (record); styles as data rows |
| `core:openness` | 0–1 | band 1 (band 0 had band 2) | band 0, finer | alpine, stand, river | Rust (derived per context tile) |
| `core:upslope_area` | m² | band 1 (band 0 had band 2) | band 0, finer | river, alpine | Rust (derived per context tile, with inflow from band 2 at the edge) |

### 2.2 Sim fields on leaves (F)

| Input | Units | Resolution | Status | Scenes | Declared in |
|---|---|---|---|---|---|
| `core:discharge_variability` (bankfull over mean) | ratio | leaf | new, derived from precipitation seasonality, storminess and snowmelt | river | Rust field (derived) |
| `core:aridity` (precipitation over potential evapotranspiration) | ratio | leaf | new, derived (climate has both terms) | fans, grazed, alpine | Rust field (derived) |
| `core:precipitation_seasonality` | 0–1 | leaf | new, derived (share of the year's precipitation in the wettest quarter) | alpine (snowpack), grazed | Rust field (derived) |
| `core:wave_period` | s | leaf (coast) | new, derived from wind and fetch | surf | Rust field (derived) |
| `core:wave_direction` | angle | leaf (coast) | new, derived from wind and fetch | surf | Rust field (derived) |
| `core:relief` | m | leaf | today as a refinement signal (`refinement.toml`) | alpine, surf | Rust (signal, read as a field) |

### 2.3 Rock column (C)

No new inputs. Band 1 reads `RockLayer` (material, thickness, age),
`bedding`, `joints` and `exposure_age` as band 0 does, with one change:
a cliff band 20–60 m high, or a scarp, exposes more than the top 4
layers band 0 asked for. Band 1 needs **the layers down to the local
relief it draws (~100 m), or 4, whichever is more** (§7).

### 2.4 Marks (M)

Band 1 reads its own kinds (`core:burn`, `core:scarp`, `core:strandline`,
all `band = "band1"` in `marks.toml`) and every coarser kind whose shape
reaches into the view (`core:lava`, `core:landslide`, `core:ice_max`,
`core:earthwork`, `core:crater`), using their features below band 2's
spacing. Two new kinds are proposed, not drafted (§7):

| Kind | Parameters | Why | Made by |
|---|---|---|---|
| `core:blowdown` | polygon, heading, order, stand height | a storm flattens a stand; logs all one way, recovers like a burn | Luau rule from storm events (layer 3) |
| `core:avulsion` | polyline of the abandoned course, age | a river leaves its channel; the old course stays as a dry channel and oxbows | Luau rule from routing changes (§5.4) |

### 2.5 Life order statistics (O)

| Input | Units | Resolution | Status | Scenes | Declared in |
|---|---|---|---|---|---|
| lifespan | yr | per order | new (from size, endothermy and traits; Earth allometry) | stand | Luau, once per order (`looks.luau`) |
| water dependence | 0–1 | per order | new (from water need and traits such as `core:succulence`) | grazed | Luau, once per order |
| mound building | flag, mound size | per order | new (from `core:eusociality`, `core:burrowing`, `core:burrow_networks`) | grazed | Luau, once per order |
| clonal growth (rings) | flag | per order | new (habitus nudge) | stand | Luau over `habitus.toml` |
| thermal and water spread | °C, m/yr | per region | band 0 (spread new) | alpine, stand | Rust (order stats) |
| height spread | m | per region | band 0 | alpine | Rust (order stats) |
| group size, activity period | count, phase | per order | band 0 | grazed | Luau, once per order |

### 2.6 Microclimate (µ)

The full output list and the models are in the
[microclimate spec](microclimate-spec.md#13-outputs); the table below is
what band 1 asked for.

| Output | Units | From | Status | Declared in |
|---|---|---|---|---|
| `core:snow_depth` | m | snow persistence, the season's precipitation (precipitation × seasonality), drift in the lee and scour on crests by wind exposure above `transport_wind` | new | Rust function; `[snow]` knobs |
| `core:local_temperature`, `core:fog`, `core:wind_exposure`, `core:local_moisture` | as band 0 | as band 0, with openness and upslope area at band 1 resolution | band 0 | as band 0 |

### 2.7 Events (E)

| Event | What band 1 shows | Status | Declared in |
|---|---|---|---|
| flood | turbid water, bars reset (the bar mosaic's epoch), a possible avulsion | new (layer 3), stationary until then | detection Rust; marks Luau |
| storm | heavy surf, spray, a possible blowdown | new (layer 3); weather `core:storm` until then | as above |
| avalanche, rockfall | a stationary, seeded occurrence on avalanche paths and talus | new | Rust (stateless occurrence); rates data |

### 2.8 Planet and clock (G)

| Input | Units | Status | Declared in |
|---|---|---|---|
| day length | h | today (planet knobs) | knob; the `herds` mosaic derives its period from it |
| view clock | s | new: wall time for fast motion (§5.4) | Rust (app) |

## 3. Requirements for the outer bands and the sim

Grouped by provider, with who must deliver: **0c**, **0e**, **L1**
(layer 1), **L2–L4**.

### 3.1 Band 2 (slope, ~100 m; L2, with an L1 stand-in)

- **Height** with its octaves faded by the vertex spacing it is drawn at,
  by the same rule as bands 0 and 1 (§4.2), so that a band 1 vertex
  reads band 2's height already filtered.
- **The channel network as segments down to first order.** A channel
  starts where the catchment passes `head_area_m2` at a slope of 0.1,
  with A·S² held constant (`[channel]`). Each segment carries its order
  and upslope area. Channel spacing (drainage density) is band 2's
  choice from climate and rock (open question 1).
- **The shoreline at ~100 m** with its normal and nearshore slope.
- **The landform record at a point**: terraces (riser heights and ages),
  fans (apex, radius, surface ages), cirques, scarp lines. Band 1 draws
  their edges and surfaces.
- **One width function for rivers** (hydraulic geometry from
  `[channel]`), shared with band 2's river ribbon (light phase 3), and
  **one surf width function**, shared with band 2's surf band.
- **L1 stand-in:** until band 2 exists, band 1's adapter takes channels
  and shorelines from the scene presets (band 0 §5's placeholder
  adapter).

### 3.2 Band 3 (valley, ~1 km; L2)

- Trunk channels where the sim's routing puts them, with the leaf's
  discharge, so `channel_discharge` sums back to the routed flow.
- Valleys, terraces and fans from the incision and deposition history
  (the landform record, S6).
- Glaciers and lakes routed into band 2–3 valleys (band 0 §3.7).

### 3.3 Sim fields (0c)

Beyond band 0's list ([band 0 §3.1](band0-spec.md#31-sim-space-fields-0c-0e)):

| Field | Kind | Unit | Owner module | When | Note |
|---|---|---|---|---|---|
| `core:discharge_variability` | derived | ratio | routing | 0c | Bankfull over mean flow, from precipitation seasonality, storminess and snowmelt share. |
| `core:aridity` | derived | ratio | climate | 0c | Precipitation over PET; both exist in climate today. |
| `core:precipitation_seasonality` | derived | 0–1 | climate | 0c | Wettest-quarter share; also feeds the snowpack and the green/gold season look. |
| `core:wave_period`, `core:wave_direction` | derived | s, angle | coast | 0c | With `wave_energy`, from wind and fetch (a fetch-limited wave rule). |
| `core:relief` | signal read as a field | m | routing | 0c | Already registered for refinement; band 1 reads it for talus supply. |

All are derived from fields 0c already ports, so they cost no stored
state.

### 3.4 Rock column (0e)

- **Compaction keeps the layers down to ~100 m below the surface**, or
  the top 4, whichever is more (band 0 asked for the top 4 only).
  Proposed as a depth knob beside `keep_top` in `shells.toml` (§7).

### 3.5 Life (L1 placeholders, L4)

- **Per order, once (Luau):** lifespan, water dependence, mound building,
  clonal growth (§2.5). L1 placeholders take them from traits and size
  with Earth allometry.
- **Limits are gradients, from the spread.** A stand thins and shrinks
  where a local condition (temperature, water, exposure) lies within
  `limit_spreads` of the order's limit, in units of its trait spread.
  This is why order statistics carry a spread: it makes treelines,
  forest–grass edges and bog edges look right without per-species
  simulation.
- **Downscaling to placement cells:** band 0's rule (region biomass
  spread by suitability and normalised back to the region's total) is
  applied once per placement cell (§4.4), not per band 0 tile.
- **Representative species per species cell** (`detail.toml` `[stand] species_cell_m`),
  not per view (§7).

### 3.6 Marks (L1 step 5, L3)

- Band 1 kinds as drafted in `marks.toml`; `core:blowdown` and
  `core:avulsion` proposed for when the events layer makes them.
- A routing change that moves a trunk channel is a **timestamped discrete
  change** (the replan's pacing rule 4). The Luau rule
  `core:marks.from_event` decides whether it becomes an avulsion mark.

### 3.7 Microclimate (L1 step 3)

- Add `snow_depth` (drift and scour) to the function's outputs.
- Openness and upslope area at band 1 resolution, computed per context
  tile (§4.5) from the band 1–3 height of the tile and a ~1 km apron, not
  from band 2 alone.

## 4. Blending bands 0, 1 and 2 in space

The goal: walking from band 0 into band 1, flying up from band 1 to band
2, or turning the camera never shows a pop (something appearing or
changing at once), a seam (a line where two bands disagree), or a change
in average colour.

### 4.1 One tree, not two meshes

Bands are not separate meshes. Every band draws on the same CDLOD tiles,
which already morph odd vertices onto the parent grid over the outer 30 %
of each level's range (`tiles.rs`), so geometry has no seam between
levels or faces. What a band adds (octaves, feature functions, instance
classes, bake channels) is faded in by **the morphed vertex spacing**
(the spacing a vertex has after morphing, continuous in distance), never
switched by level.

### 4.2 Geometry: octave fade

The ground height is one function: a sum of octaves from band 3 down to
band 0. Each octave of wavelength λ is weighted by a smoothstep of
λ / spacing between the two numbers of `octave_fade` in `bands.toml`:
full above 8 spacings, none below 4. So:

- an octave fades out of the mesh as the camera recedes, and the same
  octave goes on into the baked normal (§4.3), so lighting keeps it;
- bands' wavelength ranges overlap (band 0's 0.6–10 m, band 1's
  6–100 m): the overlap is the fade window, not two copies of an octave;
- **the limit surface** (every octave at full weight) is camera
  independent. The Rust twin evaluates it for walking, clearance and
  picking. A coarser LOD is its low-pass.
- **Instances stand on the drawn surface.** A tree at 800 m sits on a
  mesh whose band 0 octaves are faded, so its base height is evaluated in
  the vertex shader with the tile's morphed spacing, not taken from the
  limit surface. Otherwise distant bodies float or sink by band 0's
  amplitude.

```toml
{{#include ../crates/sim/data/bands.toml:blend}}
```

### 4.3 The bake: prefiltered, so it doesn't alias

Band 0 bakes each tile into a 65×65 texture (materials, wetness, snow,
char, cover, microclimate). A band 1 tile is 76–153 m, so its texel is
1.2–2.4 m, and point-sampling band 0's features (a 0.3 m grike, a 1 m
trail) would alias: the trail would come and go as tiles change.

So **every feature function and every pattern provides a filtered
evaluation**: given a filter width, it returns the area mean of what it
would draw (the cover fraction of grikes, the mean darkening of a trail
network, the mean albedo of a pattern) instead of a point value. The
bake calls it with its texel size. Band 0 calls the same function with
its own texel size, so both bands agree on the mean, and band 0's
patterns, mipmapped, take over as the camera nears. This is a contract
on band 0's Rust vocabulary too (§7).

### 4.4 Instances: placement cells, thinning and cover

**Placement cells.** An organism's position must not depend on which
tile it is drawn from, or a tree seen from band 1 would move when band
0's tiles appear. So instances are placed on a grid keyed to the
instance class's spacing, not to render tiles:
- Each order's mean spacing *s* (habitus `spacing` × crown width) picks
  a placement level: the tile level whose size is at least 4 *s*. Its
  cells (same Morton keys as tiles, so no new addressing) hold one
  stratified candidate per sub-cell of size ≈ *s*, jittered by the
  seed, with a hash rank *r* in [0, 1).
- A candidate exists where *r* < expected count per sub-cell (the
  downscaled density of §3.5, × the clumping field). Rings and banded
  stands shape that density, not the candidates.
- Both bands read the same candidate list for an order. Only the LOD
  changes: LOD0 and LOD1 in band 0, LOD2 and octahedral impostors in band
  1.

**Rocks class** (new): boulders, blocks and logs from ~0.5 m up. They are
placed by the same rule from a *block supply* that feature functions
return (talus, fan heads, riffles, boulder beaches, till, outcrops,
fallen bodies). Unlike band 0's clutter, which is GPU-only, rocks need
the Rust twin: a walker climbs over a 2 m boulder, and picking names it.
Placement is a pure hash, so the GPU places them for drawing and the
Rust twin places the few within reach of the walker, with no readback.
Shapes come from a small library of rock meshes generated at load in
Rust (jittered hulls, rounded by transport and exposure age), tinted by
the material, like the pattern bake. Budgets are the `rocks` column:

```toml
{{#include ../crates/sim/data/bands.toml:band1}}
```

**Thinning by rank, with cover conserved.** Past a band's view, its
instances must go without popping. Each instance has its rank *r*; over
the last `instance_fade` of the band's `view_m`, the instances with the
highest ranks fade first (a dithered fade against a baked blue-noise
texture, one texture read). The **cover they drop is taken up** by the
next representation:
- each stand texel knows its cover *c* (the share of ground under
  crowns), from the same density as the instances;
- instances still drawn cover *c*·keep(*d*); the canopy shell (below) or
  band 2's canopy texture draws the remaining *c*·(1 − keep(*d*)) with the
  order's crown colour;
- so the mean colour and brightness of a forest stay the same at every
  distance, and band 2's canopy texture, which uses the same *c*, meets
  band 1 with no step.

**The canopy shell.** Stands whose spacing is below `shell_spacing_m`
(4 m) or whose height is below `shell_height_m` (2 m) are not drawn as
band 1 instances at all: a grass sward at 0.2 m spacing would be millions
of instances. They are a shell: a second height on the tile's vertices
(the ground plus stand height × cover) with a baked crown texture from
habitus (crown shape, openness, pigment). Band 0 draws the same stands as
clutter and instances near the eye; the shell fades in where they thin.
Tall, sparse stands use the shell only beyond their impostor range.

**Grow-in, not pop-in, as the sim changes.** Between ticks a stand's
density changes (by tendencies, so smoothly). An instance appears when
the density passes its rank, so it would pop. Instead its scale is a
smoothstep over `grow_margin` above its rank: it grows in, as a real
plant would, and shrinks away as the stand thins.

### 4.5 Inputs: one tile context for both bands

Band 0 gathered sim inputs once per tile (decision 15 there), with a
tile of ~10 m. With band 1 drawn on 76–153 m tiles, the two bands would
sample the leaves at different centres and get slightly different
constants and gradients, which shows as a seam in colour or cover where
a band 0 tile meets a band 1 tile.

So the tile context (`TileCtx`: sampled fields and gradients, the top
rock layers, marks, order statistics) is built **once per context tile**,
at the coarsest tile level no larger than `context_tile_m` (150 m, a
level-16 tile on Earth), and every finer tile, band 0 or band 1,
evaluates the same linear model. Inputs are then identical across the
band edge by construction, and band 0 samples ~200× less often. The
context tile must stay below about 1/8 of the finest leaf so a linear
model is enough: Rust derives the level as the smaller of
`context_tile_m` and finest leaf / 8, which matters on small worlds (a
Mars-sized world's level-13 leaf is ~0.65 km).

### 4.6 Band 1 to band 2

The same rules, one step out: band 1's octaves fade into the normal;
impostors thin into band 2's canopy texture with cover conserved; rocks
fade into the bake's tone (the block supply's mean darkening); channels
and surf keep their widths because band 2 uses the same width functions
(§3.1).

## 5. Budgets, the planet-size cap, time and stateless generation

### 5.1 Frame budget

Target as band 0: 16.7 ms at the 99th percentile, 4K, on the owner's
RTX 3070. Band 0's split ([band 0 §4.1](band0-spec.md#41-frame-budget))
already priced the terrain and the organisms "out to 1 km" as background.
Band 1 adds its own octaves, features, rocks, water and the impostor and
shell layers. The busiest band 1 views are the hover view over the stand
mosaic and the surf coast. Starting split for bands 0 and 1 together,
to be priced by the bench with band 1 poses:

| Part | Band 0 split | Band 1 adds | Together | Note |
|---|---|---|---|---|
| Terrain geometry | 1.5 | 0.3 | 1.8 | band 1 octaves and features on levels 16–19 |
| Ground material shading | 2.5 | 0.3 | 2.8 | band 1 bake reads; shell texture |
| Life: organisms (LOD0–2, impostors, shell) and movers (herds as impostors) | `roles.toml` band 0 `[[budget]]` `gpu_ms` | `roles.toml` band 1 `[[budget]]` `gpu_ms` | the sum of the two | life's one source ([life roles spec §6](life-roles-spec.md#6-budgets-per-band)); shell as one extra surface |
| Rocks (boulders, blocks, logs) | — | 0.4 | 0.4 | both bands |
| Clutter | 1.0 | 0 | 1.0 | band 0 only |
| Water | 1.0 | 0.4 | 1.4 | rivers with riffles, surf zone, swash |
| Shadows | 2.0 | 0.3 | 2.3 | the outer cascade to 1 km for impostors and the shell |
| Sky, haze, fog | 1.0 | 0 | 1.0 | |
| Post | 0.7 | 0 | 0.7 | |
| **Total without life** | **9.7** | **1.7** | **11.4** | life's two rows and the headroom share the rest of the 16.7 ms |

Life's rows (instances, impostors, shell, movers; GPU and CPU time,
memory and triangles) are `roles.toml`'s, included in
[band 0 §4.1](band0-spec.md#41-frame-budget) and the life roles spec. If
the bench says over, the levers in order: a larger `shell_spacing_m`
(more shell, fewer impostors); a shorter `instance_fade`; impostor
shadows baked into the shell instead of cast; a smaller `rocks` budget.
*(Life's rows moved to `roles.toml` 2026-12-12, layer 1 plan.)*

CPU: unchanged rule (main thread under 4 ms; tiles and placement on
workers, at most 2 ms of new work a frame, eased in). Band 1 adds the
context tiles (~200 in a 2 km wide view, each a handful of
`Space::sample` calls) and placement cells for its orders.

### 5.2 Memory

Per view, not per planet (CDLOD keeps the tile count per level about
constant):

| Item | Size | Note |
|---|---|---|
| Tile bakes, bands 0–1 | ~30 MB | ~400 tiles × 65×65 texels × ~18 B (material handles as u16, weights, wetness, snow, char, cover, shell height, microclimate) |
| Pattern texture array | ~25 MB | ~35 patterns × 512² × 2 BC layers, with mips |
| Impostor atlases | ~45 MB | octahedral, 8×8 views of 64², two BC7 layers (~0.7 MB a species); the species cap is `roles.toml` `[draw] species_in_view` |
| Organism and rock meshes | ~20 MB | LOD0–2 per representative species; the rock mesh library |
| Instance buffers | ~2 MB | ~25k organisms × 48 B, ~22k rocks × 32 B |
| **GPU total** | **~120 MB** | of the 3070's 8 GB |
| Context tiles, placement caches (CPU) | ~20 MB | cached by key; evicted by distance |

### 5.3 The planet-size cap

Band 1 adds no new limit on `planet.radius`'s `max`, but it joins the
test:
- **Per-view costs don't grow with the radius:** tiles per level,
  instances, bakes and context tiles are set by the view, not by the
  planet. A bigger radius adds one CDLOD level per doubling above band 1.
- **Precision:** tile-relative f32 over a 153 m tile is ~20 µm; keys go
  to level 28, past band 0 on worlds to ~16× Earth (sim-space §1).
- **Inputs:** a bigger world with the same leaf budget has coarser
  leaves, so more of band 1 is synthesized, at the same cost.
- **The cap test** runs the band 0 bench and the band 1 hover poses at
  the cap; both must pass (decision 2).

### 5.4 Time

**Stationary mosaics,** as band 0 (§4.4 there, and `bands.toml`'s
`[mosaic]` with its hold rule). Band 1's processes:

```toml
{{#include ../crates/sim/data/bands.toml:band1_mosaic}}
```

**Two clocks.** Fast motion (waves, sway, gaits, flowing water, spindrift)
runs on a **view clock**: wall time, independent of the sim's pace. The
sim state that motion reads (wave energy, wind, the herd's daily draw)
comes from presentation time. Without this split, surf at a pace of
Myr per second would be a blur. Band 0 §4.2's "motion: presentation
time" is read the same way (§7).

**Sim-driven change is visible at band 1.** Stands thicken and thin,
treelines and snowlines move, rivers and coasts shift. The replan's
pacing rules carry it:
- fields change by tendencies and presentation interpolates one tick
  behind, so densities, limits and widths move smoothly;
- instances grow in and shrink away around their rank (§4.4), so a stand
  changing at play speed looks like growth, not flicker;
- discrete changes (a channel switch, a coast flip, a mark's birth) carry
  a timestamp and ease over the blend time. A switched channel eases into
  an abandoned channel (dry bed, ponds), which is also what it physically
  becomes; if the rules make an avulsion mark, the mark keeps it.

### 5.5 What is a pure function of what

Band 0's table holds ([band 0 §4.2](band0-spec.md#42-what-is-a-pure-function-of-what)),
with these changes and additions:

| Output | Pure function of | Computed |
|---|---|---|
| tile context | context tile key; leaf fields sampled at its centre with gradients; top layers to ~100 m; marks; order statistics; G | once per context tile, CPU, cached |
| channels, surf, scarps, talus, mounds | position, tile context, D, marks, `detail.toml`, seed | per vertex (height) and per bake texel (filtered), GPU, Rust twin |
| openness, upslope area at band 1 | the context tile's height with a ~1 km apron | once per context tile, GPU compute, Rust twin |
| organism candidates | placement cell key, order spacing, seed | once per cell, CPU, cached |
| organism existence and scale | candidate rank, downscaled density, clumping, `grow_margin` | per cell, CPU; re-evaluated when inputs change |
| rock instances | placement cell key, block supply, seed | GPU for drawing; Rust twin near the walker |
| canopy shell | stand height and cover, crown look | per tile (vertex stream and bake) |
| herd positions | order, region, day counter (`herds` mosaic), seed; walking on the view clock | per frame, CPU for the group, GPU for members |
| representative species | order, species cell, rank, seed | once per cell |

Rules kept: no camera input except which tiles and LODs exist; hashes on
integer keys; detail rides on the plate's rest frame (band 0 decision 4).

## 6. Rust, data and Luau

The owner's rules as in [band 0 §5](band0-spec.md#5-rust-data-and-luau):
Rust for what runs per sample, vertex or pixel; TOML for tables and
coefficients; Luau for once-per-order, per-event and per-era decisions;
everything a mod might change works in a release build. Ids are
namespaced.

| Part | Rust (fixed vocabulary, hot loops) | Data (TOML, mod-extendable) | Luau | A mod can add without Rust |
|---|---|---|---|---|
| Band handover | octave fade, filtered evaluation, thinning, cover conservation | `bands.toml` `[blend]`, `rocks` column | — | retuned fade, margins, budgets |
| Channels | channel function: cross-section, bars, braid and meander patterns, riffles, HAND, tidal creeks | `detail.toml` `[channel]` | — | retuned hydraulic geometry |
| Surf | surf function, swash, cusps, foam | `[surf]`; `foam` material | — | retuned constants; a foam colour |
| Scarps and steps | diffusion profile with free face | `[scarp]`; `core:scarp` in `marks.toml` | which events make scarps (`marks.luau`) | a new step-like mark kind from the `fault_scarp` feature |
| Cliffs and talus | cliff mask, talus cones, block supply | `[talus]`; `talus` material (`tint = "source"`) and pattern | — | a talus look per rock (a pattern row) |
| Snow | µ: drift and scour | `[snow]` in `microclimate.toml` (moved 2026-12-12) | — | retuned thresholds |
| Stands | placement cells, ranks, shell, impostor selection, limit gradients | `[stand]`, `habitus.toml`, `roles.toml` | lifespan, clonal growth, habitus nudges (`looks.luau`) | new stand looks from existing placement rules |
| Movers at band 1 | herd function, trails network, piosphere | `[movers]`, `roles.toml` | water dependence, group size, activity (`looks.luau`) | retuned ranges; a mover look |
| Mounds | `mounds` height feature | `[mounds]` | which orders build mounds (`looks.luau`, from traits) | a mod's order that builds mounds |
| Rocks class | placement, twin, rock mesh generator | budgets (`bands.toml`), materials | — | — |
| Mosaic | phases | `bands.toml` `[[mosaic.process]]` | — | retuned periods (a new process needs a feature that reads it: "needs Rust") |
| Marks | as band 0 | `marks.toml` (band 1 kinds) | `core:marks.from_event` for scarps, blowdowns, avulsions | a new band 1 mark kind from existing features |
| Scene presets | bench, adapter | `scenes.toml`: band 1 presets and hover poses | — | a new reference scene |

**New Rust vocabulary for band 1** (listed by the checker, so a mod
author sees what exists): feature functions `channel`, `bars`,
`tidal_creeks`, `surf_zone`, `beach_cusps`, `sea_stack`,
`wave_cut_platform`, `talus_cone`, `cliff_band`, `avalanche_path`,
`snow_drift`, `doline`, `crevasses`, `fan`, `terrace_riser`, `mounds`,
`trails`, `wallow`; the drawing layer for the canopy shell; the far
representations (impostor, shell, group).

**`detail.toml`** (new, drafted) holds every constant of these functions,
with its Earth source:

```toml
{{#include ../crates/sim/data/detail.toml:values}}
```

Its schema is in the file's header. A mod retunes a section with a
`[[patch]]` whose target is the section (`core:detail/channel`); a new
section is a new detail function, so "needs Rust".

**Ids.** Scene presets `core:river_reach`, `core:surf_coast`,
`core:fault_fans`, `core:alpine_slope`, `core:stand_mosaic`,
`core:grazed_plain`; mosaic processes `core:canopy_gaps`,
`core:bar_migration`, `core:avalanche`, `core:beach_cusps`,
`core:herds`; materials `core:talus`, `core:foam`; pattern
`core:talus`. Hot paths use interned handles, as in band 0.

**Placement.** All of it goes in `sim-detail` with band 0's functions
(band 0 decision 6): one crate for the stateless stack, so band 0 and
band 1 share the filtered evaluation, the placement cells and the tile
context.

**Checker additions.** Every `[stand]`, `[channel]` … section has all its
keys; every material with `tint = "source"` has no `comp`; every
`rocks` budget is set; every band 1 scene preset fills §2's band 1
inputs; per-band feature caps hold for each preset.

## 7. What band 1 changes in band 0 and in the tables

**In the band 0 spec** (proposed here; the owner accepted all twelve on
2026-12-12, and they are **applied** in [band 0](band0-spec.md), each
marked "accepted 2026-12-12 from band 1 §7"):

1. **Organism placement** (band 0 §4.2: "organism instances: tile key")
   becomes placement cells keyed to the order's spacing (§4.4). Otherwise
   the same tree has different positions in band 0 and band 1 tiles.
2. **Tile context** (band 0 §4.2: "once per tile") becomes once per
   context tile, shared (§4.5). Decision 15 there (per tile, not per
   vertex) still holds.
3. **Clutter has no twin** (band 0 decision 5) still holds for pebbles
   and blades; a new **rocks class** from ~0.5 m up has a twin (§4.4).
4. **Representative species: at most 3 per order in view** (band 0
   decision 16) becomes at most `species_per_cell` per order per species
   cell. "In view" depends on the camera; a cell doesn't.
5. **Feature functions and patterns provide a filtered (area-mean)
   evaluation** at a given width (§4.3). Band 0's bake uses it at its own
   texel size.
6. **Motion uses a view clock**; presentation time drives sim inputs only
   (§5.4). Band 0 §4.2's "motion: presentation time" is read that way.
7. **Openness and upslope area** at band 1 resolution, per context tile
   (band 0 §2.1 listed band 2).
8. **Rock column depth read:** to ~100 m or the top 4 layers, whichever is
   more (band 0 §3.2: top 4).
9. **µ gains `snow_depth`** (band 0 §2.6 had `snow_persistence` only).
10. **Frame budget:** band 1 takes 2.3 ms of band 0's 3.5 ms headroom
    (§5.1). Band 0 §4.1's split should then point at the bench's priced
    split.
11. **The twin test** (band 0 §4.6) adds band 1 presets and hover poses,
    and rock placement compared exactly.
12. **Band 0 §4.3's per-band table** is a copy of `bands.toml`;
    it should include the file instead (as `bands.toml`'s header says).

**In the tables** (drafted on this branch unless marked):

| Table | Change | State |
|---|---|---|
| `bands.toml` | `rocks` column; band 1 `features = 3` (channel, bars and one landform or mark at a point); `[blend]`; band 1 mosaic processes; `period_from = "day"` | drafted |
| `materials.toml` | `tint = "source"`; `core:talus`, `core:foam` | drafted |
| `patterns.toml` | `core:talus` (existing `boulders` generator) | drafted |
| `detail.toml` | new: band 1 detail constants | drafted |
| `data-schemas.md` | a row for `detail.toml` in the table of new files | done |
| `marks.toml` | `core:blowdown` (band 1, polygon, cover fade ~30 yr), `core:avulsion` (band 2, polyline, erosion fade) | proposed: made by layer 3's events |
| `roles.toml` | per role a far representation: `far = "impostor"`, `"shell"`, `"group"` or `"texture"` (harvester: impostor or shell by spacing; mover: group; shaper: texture or mounds) | proposed |
| `shells.toml` | a depth (`keep_top_m`, ~100 m) beside `keep_top` | proposed (the file isn't in this tree) |
| `scenes.toml` | six band 1 presets with hover poses | proposed, with band 0's presets |
| `microclimate.toml` | takes `[snow]` from `detail.toml` | drafted ([microclimate spec](microclimate-spec.md), 2026-12-12) |

The drafted rows:

```toml
{{#include ../crates/sim/data/materials.toml:band1_materials}}
```

```toml
{{#include ../crates/sim/data/patterns.toml:band1_patterns}}
```

## 8. Decisions for review

Each was made unattended from Earth and the design notes. *Reverse*
says how to undo it.

1. **The six scenes:** river reach, surf coast, fault scarp and fans,
   alpine slope, stand mosaic, grazed plain. They cover the stands,
   boulders, channels, scarps, snow and surf of band 1, and band 0's
   scenes are mapped in §1.7. *Reverse:* add or swap a scene; §2 grows.
2. **Two views; the hover view stops at ~300 m** and is the bench's
   busiest case, with the cap test running it too. *Reverse:* bench the
   eye view only (cheaper, misses the costly case).
3. **Bands are level ranges of one CDLOD tree; octaves fade by morphed
   vertex spacing between 4 and 8 spacings.** *Reverse:* separate band
   meshes (seams to stitch, no gain).
4. **Placement cells keyed to spacing,** not render tiles (band 0 change
   1). *Reverse:* none safe: tile-keyed placement moves instances when
   tiles change.
5. **Instances thin by rank and their cover passes to the shell or the
   canopy texture; instances grow in around their rank as stands
   change.** *Reverse:* hard LOD cut-offs (pops).
6. **A canopy shell** for stands with spacing under 4 m or height under
   2 m, and for every stand beyond its impostor range. Knobs.
   *Reverse:* instances everywhere (over budget for swards).
7. **A rocks class with a Rust twin** for boulders, blocks and logs from
   ~0.5 m (band 0 change 3). *Reverse:* rocks as clutter (walk through
   boulders).
8. **One tile context per ~150 m context tile, shared by bands 0 and 1**
   (band 0 change 2). *Reverse:* per-tile contexts with a blend at the
   band edge.
9. **Representative species per 1 km cell,** at most 3 per order (band 0
   change 4). *Reverse:* per region (fewer species, coarser variety).
10. **Prefiltered feature functions and patterns** (band 0 change 5).
    *Reverse:* supersample the bake (4–16× the cost).
11. **Rivers from hydraulic geometry and the Leopold–Wolman braid
    threshold,** with one width function shared with band 2.
    *Reverse:* widths as a per-order table.
12. **Surf from wave energy plus new derived wave period and direction**
    (0c fields), breaker index 0.78. *Reverse:* a fixed period per coast
    type.
13. **Scarps decay by hillslope diffusion** with the material's `d`
    (m²/yr) and an aridity factor; the free face lasts ~2,000 years.
    *Reverse:* fade by the mark's `fade` only, with a fixed profile.
14. **Snow depth in µ, with drift and scour; season stays a view
    setting** (band 0 decision 3). *Reverse:* a stored snowpack field.
15. **Herds: one draw per day, walking on the view clock; trails as a
    stateless network from water points,** density from mover biomass and
    water dependence. *Reverse:* simulated herd paths (state, not
    revisitable).
16. **Mounds are a height feature,** not instances. *Reverse:* mound
    instances (more cost, pickable).
17. **Talus takes its colour from the source rock** (`tint = "source"`).
    *Reverse:* a fixed grey talus row.
18. **Fast motion on a view clock** (band 0 change 6).
19. **One `detail.toml`** for band 1's constants, sections per function.
    *Reverse:* one file per function.
20. **Underwater at band 1:** the bottom is drawn through water where
    Beer–Lambert transmittance to it is above a threshold (materials and
    features only, no instances); reef heads and kelp at band 1 wait for
    the underwater pass (band 0 decision 17). *Reverse:* skip the bottom
    beyond band 0's 2 m.
21. **Band 1 takes 2.3 ms of band 0's headroom,** with the levers in
    §5.1. *Reverse:* lower band 1's view to ~600 m and let band 2 start
    sooner.
22. **New mark kinds `core:blowdown` and `core:avulsion` are proposed,
    not drafted,** because layer 3's events make them.

## 9. Open questions

1. **Drainage density.** Who sets the spacing of first-order channels:
   band 2's channel function, from climate (semi-arid lands have the
   densest networks), rock erodibility and relief? Band 2's spec should
   decide; band 1 only reads segments.
2. **Impostors for weird, moving bodies.** Octahedral impostors don't
   sway or flutter. A per-card vertex sway may be enough at 300 m–1 km;
   the owner's eye decides.
3. **Flying movers.** Flocks and swarms in the air at band 1 (and their
   shadows) are not costed. A budget line when an order with
   `core:flight` is common.
4. **Night.** Living light across a stand at 1 km, lava glow on a cone,
   a herd's eyes: band 0's night pass should include band 1 poses.
5. **Weirdness at stand scale.** Do stand patterns (rings, bands, gaps)
   drift toward Earth's forests? Band 0's open question 4 extends to
   stands.
6. **A smaller default world.** The context tile rule (§4.5) and the cap
   test work on any radius; whether to default to a Mars-sized world
   (one fewer level, finer leaves) is still the owner's call (growth §8).
