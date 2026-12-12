# Band 0 spec: what a person standing on the ground sees, and what it needs

*Status: spec, build-free (2026-12-11, branch `band0-spec`). This is the
first item of [the replan's](replan-human-scale.md) Layer 1. Nothing here is
built. The scenes' input lists are the requirements for steps 0c and 0e, and
for layers 2–4. Open choices are in "Decisions for review" at the end and in
the worklog `worklogs/2026-12-11-band0-spec.md`.*

*Updated 2026-12-12: the twelve changes [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables)
proposed are applied, each marked "accepted 2026-12-12 from band 1 §7";
the marks, microclimate and per-band tables now point at their one
source ([marks spec](marks-spec.md), [microclimate spec](microclimate-spec.md),
`bands.toml`).*

Band 0 is ~1 m detail, seen out to ~100 m. Band 1 is ~10 m detail, seen
out to ~1 km ([scale ladder](growth-directions.md#the-scale-ladder-planned-from-human-scale-outward)).
The method: design the closest layer first, write down every input it needs
from outside, and make that list the spec for the outer bands and the sim.

The page has six parts:
1. six reference scenes, each with what you see, a sketch and its inputs;
2. the merged input list;
3. requirements for the outer bands and the sim, by provider;
4. the frame budget and the rules for stateless generation;
5. the Rust, data and Luau split;
6. decisions for review and open questions.

## 0. Ground rules for every scene

### The viewer

- **Eye height** 1.7 m, walking on W A R S (`controls.toml`), with the
  camera's existing keys for looking around. A "crouch" view at 0.4 m is
  the close inspection view (field guide, picking).
- **Field of view** as today's close-up camera. Shots below assume a
  60° vertical FOV on a 3840×2160 screen. At 1 m, one pixel is ~0.5 mm. At
  100 m, it is ~5 cm.
- **The view is a frozen moment of a slow world.** The sim's base tick is
  thousands to hundreds of thousands of years (today's steps are
  ~10⁴–10⁵ yr). Band 0 shows processes that run in seconds to decades:
  ripples, a burn recovering, a lava crust cooling. So band 0 draws a
  *stationary sample* of those fast processes, seeded and stateless,
  unless a mark or event pins one down (§4, "Time").

### Words used for providers

| Code | Provider | Stored or derived | Where defined |
|---|---|---|---|
| **F** | a field on a `sim-space` leaf, read with `Space::sample` | per field declaration | [sim-space §4](sim-space.md) |
| **C** | the rock column on the crust particles under a point (top layers) | stored | [sim-space §5–6](sim-space.md) |
| **M** | a mark near the point | stored (sim state) | [growth §8, marks](growth-directions.md#marks-a-little-state-so-changes-stick) |
| **O** | a life order's statistics in the region, plus the role table | stored stats, derived looks | [growth §1f, §1h](growth-directions.md) |
| **µ** | the microclimate function | derived, stateless | [growth §3](growth-directions.md#3-amplified-consequences-and-local-weather), §3.5 here |
| **D** | terrain from the bands outside band 0 (bands 1–3) | derived, stateless | LoD landforms, sub-cell channels |
| **E** | an event in progress (a fire front, an eruption) | stored while it lasts | growth §3, events layer |
| **G** | planet constants, the clock, the sky | knobs and sim state | `knobs/*.toml`, `sky.rs` |
| **S** | the world seed, hashed with keys | — | `sim-core::rng` |

A **leaf** is the deepest stored `sim-space` node. On Earth a face edge is
π/2 × 6,371 km ≈ 10,000 km, so a level-10 leaf is ~9.8 km across and a
level-13 leaf ~1.2 km. Band 0 must look right when the nearest stored leaf
is as coarse as ~20 km (level 9, a quiet interior) and when it is ~1 km (a
refined coast or range). **Everything that varies inside a leaf comes from
D, µ, marks and the seed.**

## 1. Reference scenes

Each scene lists what a person sees at 1 m, at ~10 m and out to ~100 m,
with the physical cause of each look; then light, motion and sound; then a
sketch; then the inputs. Albedos are Earth values, as starting points for
the material table.

### 1.1 Fresh lava field

*Where:* the flank of a shield or fissure volcano over a plume or rift, a
basaltic flow 5–50 years old lying over older, vegetated ground. In sim
terms: a lava mark, young, on a leaf with a warm, wet or dry climate.

**At 1 m.**
- *Pāhoehoe* near the vent and on gentle slopes: a smooth skin folded into
  ropes 3–10 cm across, curved downflow. Toes and lobes 0.3–1 m wide, each
  with a glassy rind. Cooling cracks 1–3 cm wide in a polygon net of
  0.2–0.5 m.
- *Fresh rind* (under ~10 yr): black glass with a faint blue-gold sheen
  (thin-film interference). It dulls to matte charcoal as the glass
  weathers. This is the one place the material table allows roughness
  below 0.5 on rock (decision 10).
- *ʻAʻā* on steeper ground and further from the vent (higher viscosity,
  faster cooling): loose clinker, 5–50 cm, spiny and dark, with
  rust-red oxidised spatter on some faces.
- *In cracks:* wind-blown ash and dust, and the first life: crusts and
  films of whatever order is a pioneer on bare rock (desiccation
  tolerance, rock-dissolving chemistry). On this world they may be pale
  grey, orange or violet: the colour comes from the order's pigment, not
  from Earth's lichens.
- *Near vents:* yellow-white sulfur and gypsum staining, fading with age.

**At ~10 m.**
- Tumuli (domed blisters 2–5 m across, 1–2 m high, cracked open along
  their crest), pressure ridges, collapse pits and tube skylights.
- ʻAʻā flow fronts as rubble levees 1–3 m high.
- Kīpuka edges: the flow front lies against the older ground as a steep
  lobed wall, and the plants of the older ground stop at it.

**Out to ~100 m.**
- The flow's lobed outline against older, softer ground. Islands of old
  ground (kīpuka) carry the older stand.
- Wisps of steam where rain falls on the warm interior (under ~2 yr), or
  where a lava tube breathes.
- A cone or fissure on the skyline, if the mark's vent is within view.

**Light.** Very dark ground (albedo 0.05–0.08) against a bright sky: high
contrast, hard shadows. Shimmer above warm ground under a year old.

**Motion.** Steam wisps, heat shimmer, the older stand moving in the wind
at the flow edge. Nothing on the flow moves.

**Sound.** Glass crunching underfoot on pāhoehoe, clinker sliding on ʻaʻā,
wind, a hiss at warm cracks.

**Sketch** (eye level, looking downflow):

```text
  sky ............................................................ bright
                                         /\  cone (vent, mark param)
 old stand   ~~~~~~~~  kipuka  ~~~~~~   /  \___
 ~~~~~~~~~~ ,,,,,,,,,, ~~~~~~~~ ,,,,,,_/      \______ steam wisp  ~
 ____________________ /`````\_________________________________
 aa front (levee)    / tumulus\    pahoehoe lobes  ()  ()  ()
 #####::#####::###  /  crack   \  ~~ropes~~ ~~ropes~~  toe  toe
 ################# /____________\ ________ ___________ ____ ___
 clinker  ##  ##     cracks ++++  glass rind (sheen if < 10 yr)
 near: ropes 3–10 cm, polygon cracks 0.2–0.5 m, crust films in cracks
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| lava mark: outline, vent | where the flow is, where it came from | rest-frame polygon or lobes, m | M (lava) | stored |
| lava mark: age | time since emplacement | yr | M (birth time) vs presentation time | derived |
| lava mark: composition | silica share, so viscosity, so pāhoehoe/ʻaʻā share | material id + 0–1 | M, from the eruption's source | stored |
| lava mark: thickness | flow thickness, so front height and tumuli size | m | M | stored |
| tephra blanket | ash depth by distance from vent | m | M (lava) param + distance | derived |
| slope | steeper ground turns pāhoehoe to ʻaʻā | m/m | D | derived |
| older ground | what the flow covers and the kīpuka show | material, regolith | C top layer, F regolith | stored |
| precipitation | weathering speed, steam on warm ground | m/yr | F | stored |
| temperature | weathering speed | °C | F, µ | stored / derived |
| pioneer order | crust cover on bare rock, its pigment | 0–1, pigment | O (harvester or shaper with desiccation tolerance) | stored stats |
| older stand | plants on kīpuka and at the edge | role stats | O | stored stats |
| sun, sky | direction, colour | — | G | derived |
| seed | ropes, cracks, tumuli placement | — | S | — |

### 1.2 Pale microbial-mat shore

*Where:* a low, arid, sheltered coast with a broad tidal flat and a
hypersaline lagoon (Earth analogues: Shark Bay, the Abu Dhabi sabkha), on
a world whose land producers are still mats, or on any world where mats
win in brine. In sim terms: coast type `TidalFlat`, high evaporation,
salinity high, a shaper order binding sediment.

**At 1 m.**
- *Mat surface:* leathery, pustular, with gas blisters 1–3 cm. The top
  1 mm is pale (pink, cream or tan from the order's protective pigment);
  torn edges show a green, purple or black layer beneath (the deeper,
  light-harvesting layer). Colours come from the order's pigment mean and
  spread, not from a palette.
- *Desiccation polygons* 10–50 cm across in the upper flat, their edges
  curled up and pale.
- *Between mats:* carbonate sand (ooids, shell grit) with ripple marks
  5–10 cm in wavelength, crests across the last flow.
- *High flat:* a white crust of gypsum and halite, cracked into plates,
  some upturned.

**At ~10 m.**
- Stromatolite domes 0.3–1 m across in the low intertidal, in clusters,
  stretched along the wave direction.
- Meandering tidal channels 1–3 m wide with mat-lined banks and
  slumped edges.
- Strand lines of mat fragments and foam at the last high water.

**Out to ~100 m.**
- Bands parallel to the shore, in order: subtidal domes (dark under clear,
  shallow water), intertidal mats (pink and green), supratidal crust
  (white), then the sabkha's buff sand.
- Flat to the horizon; mirage on hot days.

**Light.** High ground albedo (0.3–0.6 on crust, 0.1–0.25 on wet mat).
Glare. Shallow water clear and blue-green over pale carbonate (Beer–Lambert,
little silt). Mats are matte; only the water is specular.

**Motion.** A thin sheet of water creeping over the flat on the rising
tide (tide phase from the clock), cat's-paws on the lagoon, foam lines.

**Sound.** Wind, faint lapping, crust crackling underfoot. No calls unless
a mover order lives here.

**Sketch** (plan view, shore to land, and a cut):

```text
 SEA ~~~~~~~~~~~~~ | low intertidal  | high intertidal | supratidal | sabkha
 deep blue-green   | o O o  domes    | mats, polygons  | white crust| buff sand
                   | o o O  (waves → | channels ~~~    | plates     | dunes far
                   |  stretched)     | strand line ... |            |
 cut:  ~~~~~~~~~~~~~~~~\___O_o_O_____/~~~~\_____________________________
       water (tide phase)   domes   channel  mats       crust   (≈ 0.5 m total relief over 100 m)
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| coast type | tidal flat, beach, reef… | enum | F (`coast`, today derived) | derived |
| tide range | vertical span of the flat | m | F (today `Coast::tide_m`) | derived |
| tide phase | where the water is now | 0–1 of the cycle | G (clock, moon period) | derived |
| wave energy | dome stretch, ripple size, channel form | W/m of shore | F (wind, fetch, exposure) | derived |
| salinity | brine: mats win, crusts form | g/kg | F | stored |
| evaporation, aridity | crust width, polygon cracks | m/yr | F (precip, temperature, PET) | derived |
| water temperature | mat growth, look of water | °C | F (`sst`) | stored |
| shore slope | width of each zone | m/m | D, F | derived |
| sediment grain and source | carbonate sand vs silt; colour | material, grain | F regolith mix, C source rock | stored |
| suspended sediment | water clarity | g/m³ | F | derived |
| mat order | cover, pigment mean and spread, richness | 0–1, pigment | O (shaper, binds sediment) | stored stats |
| UV at the ground | pigment strength (thicker pale cap under strong UV) | index | G (O2, so ozone) | derived |
| sea level | where the zones sit | m | G / F | stored |
| seed | domes, polygons, channels | — | S | — |

### 1.3 Burned slope, recovering

*Where:* a temperate or seasonally dry hillslope, ~25–35°, three years after
a stand-replacing fire. In sim terms: a leaf with fire activity, a
harvester stand, a slope from D. The burn is either a mark (a player or a
large event) or a patch of the stationary fire mosaic (§4, "Time").

**At 1 m.**
- *Char* on standing stems and on the bases of the stand's former bodies,
  black and cracked into small blocks (alligator char). If the stand's
  order isn't woody, the remains differ: shrivelled mats, collapsed
  cushions, glassy fused stalks (from the order's body plan).
- *Ash* grey-white in sheltered pockets; most of it washed away.
- *Bare mineral soil* with a gravel lag (rain took the fines), rills
  5–20 cm deep down the fall line. Water beads on the surface
  (fire-made water repellency).
- *First recovery:* resprouts from surviving bases if the order resprouts
  (thick bark, fire-opened seeds and similar traits), and a carpet of a
  fast pioneer order, bright against the black.

**At ~10 m.**
- Snags (standing dead bodies), fallen bodies lying across the slope, with
  small sediment wedges dammed behind them.
- Rills joining into a gully; a fresh fan of grit at the foot.

**Out to ~100 m.**
- A burn mosaic: severity follows slope, aspect and the wind during the
  fire. Unburned islands in moist hollows and on shaded slopes. A sharp
  edge to the unburned stand.
- Snags along the ridge against the sky.

**Light.** Dark ground (char 0.03–0.05, ash 0.2–0.35 where it lies), bright
pioneer green or whatever the pioneer's pigment gives. The contrast of
black and new colour is the scene.

**Motion.** Dust and ash lifted by gusts; dust devils on dry days; the
unburned stand moving at the edge while snags stay still.

**Sound.** Wind whistling through bare stems, a snag creaking, ash
puffing at each step, movers returning.

**Sketch** (eye level, looking upslope):

```text
                                     | | |  snags on ridge (skyline)
         unburned stand  ^^^^^^^^^^  |/| |
        ^^^^^^^^^^^^^^^^^  edge ->  :| |:|   . . . (ash pockets)
      ^^^^^ moist hollow ^^^      .:.|.:|.:.   rill   rill
     ^^^^^^ (unburned) ^^^^   ,,.:.:.|.:.:,,   |      |
   ========================= log (fallen, across slope) ======
   ,,,  resprouts ,,,   ...wedge of grit....   |      |
   ,,,,  pioneer carpet  ,,,,,,     gravel lag  \____/ gully -> fan
 near: char blocks on stems, beaded water, rills 5–20 cm
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| burn: perimeter, age | where and when | rest-frame shape, yr | M (burn) or the fire mosaic | stored / derived |
| burn: severity | how much burned, as a field inside the perimeter | 0–1 | M param + µ + seed | derived |
| burn: spread direction | wind during the fire | angle | M param (from F wind at the time) | stored |
| fire regime | how often fire returns here (for the mosaic) | yr | F (per leaf; today per region) | stored |
| pre-fire stand | what burned: order, height, density | order id, m, 0–1 | M (order ref at birth) + O | stored |
| recovery traits | resprouting, fire seeds, thick bark | flags | O (traits) | stored |
| pioneer order | what comes first | role stats | O | stored stats |
| rain erosivity | how fast rills cut | MJ·mm/(ha·h·yr) | F (from precip, storminess) | derived |
| regolith | thickness and grain: what washes | m, mix | F | stored |
| slope, aspect | severity, erosion, recovery speed | m/m, angle | D, µ | derived |
| local moisture | unburned hollows | 0–1 | µ | derived |
| decomposer stats | how fast snags and char go | 1/yr | O (shaper, decomposes) | stored stats |
| seed | snags, logs, rills | — | S | — |

### 1.4 A weird forest

*Where:* a humid lowland on a world around an orange K-dwarf star, with high
CO₂ and an established land realm. Nothing in it is an Earth tree. In sim
terms: three or four orders with real statistics, a dim, red-shifted sun,
high humidity, little wind.

The look below is one *instance* of the rules, to test them. Another world
gives another forest from the same inputs.

**At 1 m.**
- *Column bases:* the canopy order is a "column" body plan: ribbed, hollow
  stems 0.4–0.8 m thick, with beads of resin in the grooves and growth
  rings showing as bands up the stem.
- *The floor* has no leaf litter. It is a carpet of a decomposer order's
  cushions (a "cushion" frame), cream to sulfur-yellow, with tight
  hexagonal papillae; it digests what falls.
- *Fallen blades:* the canopy sheds stiff, vane-like blades 20–40 cm long,
  nearly black above and dull red beneath. They lie on the cushions,
  half dissolved at their edges.
- *Glass spore towers* of the decomposer, 5–15 cm, rising from the
  cushions in clusters.
- *Movers:* a swarm order ("arthropod" frame, 2–4 cm) grazing the column
  bark in lines; their trails show as paler tracks in the resin.

**At ~10 m.**
- Columns 8–15 m tall, crowned with fans of blades, spaced in rings 6–12 m
  across around the rotted centre of an older clone (the order's
  `clumping` and `spacing`).
- A slow, long-bodied mover ("serpent" frame) on the floor, if present.
- Shafts of light through a ground fog in the morning.

**Out to ~100 m.**
- Rows of columns fading into fog (aerial perspective in fog, not haze).
- A clearing where a ring has collapsed, bright, with young columns.

**Light.** The star is orange (~4,500 K). The canopy absorbs most of it:
dark pigment is the physical answer to a dim, red-rich light (high pigment
in the order). Under the canopy the light is dim and deep red. Shadows are
soft. At night the decomposer glows faint green-blue along the ring edges
if it carries living light.

**Motion.** Stiff blades flutter fast with small amplitude; swarms stream
up and down the columns; fog drifts; drips.

**Sound.** Dry clicking of blades, the swarm's hum, drips on cushions.

**Sketch** (eye level):

```text
   ___/\/\/\___      ___/\/\/\___          ___/\/\/\___   blade fans (black, red under)
     \  ||  /          \  ||  /     ~ fog ~  \  ||  /
       ||||   light      ||||      ~~~~~~~~    ||||
       ||||    shaft     |||| :  : swarm       ||||        columns in rings
       ||||     \\\      |||| :  :  lines      ||||        6–12 m across
   ....||||......\\\.....||||..................||||.....
   ooooo oooo ooo  ooo ooo  oooo cushions oooo ooo  ooo   floor: cream/sulfur
     ^ ^  spore towers ^     -- fallen blades --
 near: ribbed stems, resin beads, hex papillae, half-dissolved blades
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| canopy order: body plan | frame and parameters, marks | blueprint | O (bodies, per order) | stored + derived |
| canopy order: size | height mean and spread | m | O | stored stats |
| canopy order: habitus | crown, openness, spacing, clumping, layer | table values | O (look → `habitus.toml`) | derived |
| canopy order: pigment | mean and spread | 0–1 | O | stored stats |
| canopy order: density | biomass, so stems per area | kg/m², 1/m² | O | stored stats |
| richness | how many representative species to draw | count | O | stored stats |
| floor order(s) | cover, frame, pigment, light-making | role stats | O (shaper, decomposes) | stored stats |
| mover orders | frame, size, group size, density, activity period | role stats | O (mover) | stored stats |
| star spectrum | colour of sunlight | K | G (new knob) | stored |
| humidity, temperature | fog, drips, growth form | %, °C | F, µ | derived |
| fog | morning ground fog | 0–1 density | µ | derived |
| wind exposure | blade flutter amplitude | m/s | F wind × µ exposure | derived |
| time of day | light, glow at night | h | G | derived |
| seed | stem positions, rings, species draws | — | S | — |

### 1.5 Karst upland

*Where:* a limestone plateau, humid and temperate (~1.5 m/yr of rain), thin
soils, a few hundred metres above local base level. In sim terms: a rock
column with a thick soluble top layer, the karst cell (`landforms.rs`,
`KarstCell`) with style `Doline`.

**At 1 m.**
- *Pavement:* clints (flat blocks 1–3 m) cut by grikes (fissures 0.2–0.5 m
  wide, 0.5–2 m deep) along two joint sets at a steady angle to each
  other.
- *Small solution forms:* flutes (rillenkarren, 1–3 cm wide) on sloping
  faces, running down; shallow pans with rainwater and a fringe of
  sediment.
- *Colour:* pale grey limestone (albedo ~0.3–0.4), with dark crusts of a
  pioneer order on old faces and fresh, paler rock on broken ones. Some
  beds show fossils of the order that made them (layer 4; decision 12).
- *In grikes:* red-brown clay (terra rossa, the rock's insoluble residue)
  and shade-loving plants of a harvester order, rooted where water and
  shelter are.

**At ~10 m.**
- Bedding steps 0.5–2 m high where the beds dip a few degrees.
- A doline: a funnel 10–50 m across with a soil floor and denser growth.
- A swallet where a stream sinks, or a cave mouth in a step.
- Scattered boulders of foreign rock, if ice once crossed the plateau
  (glacial mark).

**Out to ~100 m.**
- A plateau with no surface streams: dry valleys, a field of dolines.
- A scarp edge with scree below.

**Light.** Pale ground; low sun throws hard shadow lines in every grike,
so the joint pattern reads from afar. Pans catch the sky.

**Motion.** Ripples in the pans, plants nodding in grike mouths.

**Sound.** Wind; footsteps that ring hollow on thin beds; water heard
running below ground near a swallet.

**Sketch** (plan, then eye level):

```text
 plan (10 m):   joint set A ////  joint set B \\\\
   ___________________________
  |  clint  /|  clint  /|clint|     | = grike (0.2–0.5 m), red clay + plants
  |________/_|________/_|_____|     o = solution pan
  |  o   /|   clint  /|   o   |
  |_____/_|_________/_|_______|

 eye level:
   ______________          ____________                      scarp ->  ::scree::
  |__clint__|_|__clint_|__|_|__clint___|_   step 0.5–2 m      \__ doline (10–50 m) __/
  |___bed______________________________|______                    soil floor, denser growth
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| top layers | material, thickness, age: bed thickness, soluble share | id, m, Myr | C | stored |
| solubility | how readily it dissolves | 0–1 | C → `rocks.toml` | stored (table) |
| bedding dip and strike | step direction and height | angle | C (per particle) | new, stored |
| joint sets | spacing and orientation of grikes | m, angle | C (material default × particle stress history) | new, stored |
| karst cell | style, fraction, underground share, denudation | — | F (today `KarstCell`, derived) | derived |
| exposure age | how long the surface has been bare | yr | C + F erosion rate | derived |
| precipitation, temperature | solution speed, frozen ground | m/yr, °C | F | stored |
| soil CO₂ | solution from plants' respiration | — | O (biomass) + G (CO₂) | derived |
| regolith | terra rossa in grikes, soil in dolines | m, mix | F | stored |
| harvester orders | grike plants, crusts | role stats | O | stored stats |
| glacial history | erratics, scoured pavement | — | M (ice maximum) | new, stored |
| seed | joints' jitter, pans, dolines | — | S | — |

### 1.6 Glacier front

*Where:* a valley glacier ending on land in a cold-temperate climate, with
a proglacial lake. In sim terms: a leaf where ice is thick and flows, a
mass balance negative at the snout, a lake in the routing.

**At 1 m.**
- *Ice surface:* a white, bubbly weathering crust (albedo 0.4–0.6) over
  dense blue ice, which shows in crevasse walls and calving faces.
- *On the ice:* dirt cones, cryoconite holes (dark sediment at the bottom
  of small water-filled pits; possibly with a cold-tolerant shaper film
  living in them), meltwater rills, bands of basal debris in stripes.
- *At the foot:* till: boulders in a grey matrix of rock flour, unsorted.
  Polished, striated bedrock, the striae along the ice flow. The polish
  is a smooth exception (roughness 0.5) on otherwise rough rock.

**At ~10 m.**
- An ice cliff 10–30 m high with seracs; transverse crevasses near the
  snout.
- A meltwater portal; braided channels across a gravel outwash plain.
- A fresh terminal moraine: a sharp-crested ridge 5–30 m high of
  unsorted debris, steep, bare.

**Out to ~100 m.**
- The tongue up the valley; a trimline on the valley walls (the height
  of the ice at its last maximum, a mark), with weathered, crusted rock
  above it and fresh rock below.
- The proglacial lake, milky turquoise (rock flour scatters blue-green),
  with small bergs.

**Light.** Blue in the ice from absorption of red light over metres of
path; milky turquoise water; snow and crust glare; deep shade in
crevasses.

**Motion.** Meltwater streams, bergs drifting, calving now and then (an
event, seeded and stateless at band 0).

**Sound.** Creaks and cracks, rushing meltwater, the boom of calving.

**Sketch** (eye level, from the outwash plain):

```text
                ________________________________   tongue up valley
   trimline -> /.:.:.:.:.:.:.:.:.:.:.:.:.:.:.:.:\  (crusted above, fresh below)
      ________/   ice  ////crevasses////        \_________
     |seracs|\  blue faces          dirt cones    |  moraine (sharp crest) /\/\/\
     | ICE  | \_______portal________              | ______/
     |cliff |~~~~~~ lake (milky turquoise)  ~ berg ~~~~~~~~~
   ===braided outwash ===  ~~  ==  ~~ ===  boulders in rock flour  (till)
 near: bubbly crust, cryoconite holes, debris bands, striated polish
```

**Inputs.**

| Input | Meaning | Units | Provider | Stored / derived |
|---|---|---|---|---|
| ice thickness | is there a glacier, how high the cliff | m | F (`ice`) | new, stored |
| ice velocity | crevasse pattern, striae direction | m/yr, vector | F | new, derived (from thickness and slope) |
| mass balance | snout retreating or advancing; dirty or clean | m/yr | F (temperature, precip, lapse rate) | new, derived |
| debris load | dirty ice, moraine size | 0–1 | F (erosion under ice) + C | new, derived |
| meltwater | stream size, portal | m³/s | F (ablation) | new, derived |
| lake | level, extent | m | F (routing, `filled`) | stored |
| suspended flour | lake colour | g/m³ | F | new, derived |
| ice maximum | moraine and trimline position, age | rest-frame line, m, yr | M (ice maximum) | new, stored |
| bedrock | clast colours in till, polished faces | material | C | stored |
| temperature, precip, season | melt intensity, snow cover | °C, m/yr | F, G | stored |
| cold-life order | films in cryoconite, plants on moraine | role stats | O | stored stats |
| seed | crevasses, seracs, boulders, calving times | — | S | — |

## 2. The merged input list

The union of the scene tables, de-duplicated. **Resolution** is the coarsest
spacing of real samples that still works; finer variation comes from D, µ
and the seed. **Status:** *today* (in today's sim, to be ported in 0c),
*sim-space* (in the 0b design), *planned* (named in the replan's layers),
*new* (asked for by this spec).

**Declared in** follows the owner's moddability rule (2026-12-11,
[sim-space §4](sim-space.md#4-fields-one-declaration-each)): a field or
table that Rust must read to mean anything is declared in Rust; anything
that can be defined and used from Luau and data alone is declared in TOML
(`fields.toml`, or a mod's `mods/<name>/data` and `rules`), loaded in
release builds too, so the game is moddable without recompiling. Band 0's
per-vertex and per-pixel work is a Rust (and WGSL) hot loop, so the inputs
it reads directly are Rust fields. Its *tables* (materials, patterns,
roles, looks, marks, scenes) are data, and a mod's own data fields can
reach band 0 through look bindings (§5) without new Rust.

**Ids are namespaced** (owner, 2026-12-11,
[sim-space §4, "Namespaced ids"](sim-space.md#namespaced-ids-for-everything-data-and-luau-touch)):
every id that data or Luau can name is `core:name` for built-in content
and `<mod>:name` for a mod. That covers fields, knobs, table rows
(rocks, surfaces, patterns, roles, mark kinds, scene presets, bands),
events and Luau hooks. Inside a TOML or Luau file, a bare name resolves
to that file's namespace, so core files keep writing `lava`; this page
writes the full id in the tables. Hot paths use interned numeric handles;
saves, replays and Luau use the names.

### 2.1 Terrain detail from the outer bands (D)

| Input | Units | Resolution | Status | Scenes | Declared in |
|---|---|---|---|---|---|
| `core:height` (ground surface) | m | evaluated per band 0 vertex | today in part (CDLOD, landform detail); planned (viewed refinement) | all | Rust (detail function + twin) |
| `core:slope`, `core:aspect` | m/m, angle | band 1 (~10 m) | derived from `height` | lava, burn, karst, glacier | Rust (derived) |
| `core:curvature` (plan, profile) | 1/m | band 1 | new (derived) | burn, karst | Rust (derived) |
| `core:openness` (sky view, enclosure) | sr or 0–1 | band 1, per context tile *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 7)* | new (derived) | burn, forest (fog), glacier | Rust (derived) |
| `core:channel_distance`, `core:channel_order` | m, Strahler order | band 1–3 | planned (sub-cell channels, growth §8) | burn, glacier, mat shore | Rust (detail function) |
| `core:water_depth` (sea or lake over ground) | m | band 1 | derived from `height`, sea and lake level | mat shore, glacier | Rust (derived) |
| `core:upslope_area` (topographic wetness) | m² | band 1, per context tile *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 7)* | new (derived from the channel function) | burn, karst | Rust (derived) |

### 2.2 Sim fields on leaves (F)

| Input | Units | Resolution | Status | Scenes | Declared in |
|---|---|---|---|---|---|
| `core:elevation` | m | leaf | today | all | Rust field |
| `core:temperature` (annual mean) | °C | leaf | today (`Climate::temperature_c`) | all | Rust field |
| `core:temperature_amplitude` (seasonal) | K | leaf | new (derived from latitude, obliquity, continentality) | burn, glacier, karst | Rust field (derived) |
| `core:precipitation` | m/yr | leaf | today | all | Rust field |
| `core:runoff` | m/yr | leaf | today | burn, karst, glacier | Rust field |
| `core:soil_moisture` | 0–1 | leaf | today as derived `CellGround::wetness`; stored with hydrology later | burn, forest, karst | Rust field |
| `core:humidity` (relative, near surface) | % | leaf | derived from today's `moisture` and temperature | forest | Rust field (derived) |
| `core:rain_erosivity` (storminess) | MJ·mm/(ha·h·yr) | leaf | new (derived) | burn | Rust field (derived) |
| `core:wind` (mean vector) | m/s | leaf | today | all | Rust field |
| `core:wind_gust` (spread) | m/s | leaf | new (derived from wind, relief, convection) | burn, forest, mat shore | Rust field (derived) |
| `core:cloud_fraction` | 0–1 | leaf | new (air shells, 0e; derived until then) | all (light) | Rust field (derived) |
| `core:ice` (thickness) | m | leaf (~1 km where glaciers are) | new, stored stock | glacier, karst (history) | Rust field |
| `core:ice_velocity` | m/yr | leaf | new, derived | glacier | Rust field (derived) |
| `core:mass_balance` | m/yr water equivalent | leaf | new, derived | glacier | Rust field (derived) |
| `core:ice_debris` | 0–1 | leaf | new, derived | glacier | Rust field (derived) |
| `core:meltwater` | m³/s | leaf | new, derived | glacier | Rust field (derived) |
| `core:lake_level` | m | leaf | today (`Flow::filled`) | glacier | Rust field |
| `core:sea_level` | m | global | today | mat shore | Rust (global state) |
| `core:tide_range` | m | leaf (coast) | today (`Coast::tide_m`, derived) | mat shore | Rust field (derived); tide knobs TOML |
| `core:wave_energy` | W/m | leaf (coast) | new, derived (wind, fetch, exposure) | mat shore | Rust field (derived) |
| `core:salinity` | g/kg | leaf (and ocean layers) | planned (M1, layer 4) | mat shore | data field (`fields.toml`) as a placeholder written by Luau; Rust field from M1, same name |
| `core:water_temperature` | °C | leaf | today (`sst`) | mat shore | Rust field |
| `core:suspended_sediment` | g/m³ | leaf | new (from river load and glacial erosion) | mat shore, glacier | Rust field (derived) |
| `core:regolith` (thickness) | m | leaf | today as derived `CellGround::cover`; new as stored stock | all land | Rust field |
| `core:regolith_mix` (grain, composition) | `Composition` | leaf | today (derived, `ground.rs`) | all land | Rust field |
| `core:soil_fertility` | 0–1 | leaf | today | burn, forest | Rust field |
| `core:soil_organic` (char, peat) | kg/m² | leaf | new | burn, forest | data field (`fields.toml`): Luau adds char on fire events, built-in decay; band 0 reads it by look binding. Rust field when the carbon cycle needs it |
| `core:dust_deposition` | m/yr | leaf | today | lava | Rust field |
| `core:erosion_rate` | m/yr | leaf | today (internal `surface_change`) | karst, burn | Rust field (derived) |
| `core:fire_regime` (return interval) | yr | leaf | today per life region (`ecology` fire activity); new per leaf | burn | Rust field |
| `core:karst` (style, fraction, underground share) | — | leaf | today (`KarstCell`, derived) | karst | Rust field (derived); style table TOML |
| `core:coast_type` | enum | leaf | today (`Coast`, derived) | mat shore | Rust field (derived); type list TOML (decision 19) |
| `core:discharge` | m³/s | leaf | today (`Flow`) | glacier, burn | Rust field |

### 2.3 Rock column (C)

| Input | Units | Resolution | Status | Scenes | Declared in |
|---|---|---|---|---|---|
| top layers: material, thickness, age | id, m, Myr | per particle (≤ leaf) | sim-space (`RockLayer`), filled in 0e | all land | Rust (`RockLayer`) |
| material properties (composition, solubility, grain, roughness) | — | per material | today (`rocks.toml`) | all land | data (`rocks.toml`, mods add rows) |
| new materials: fresh basalt (pāhoehoe, ʻaʻā), tephra, till, outwash gravel, carbonate sand, sinter/travertine, peat | — | per material | new rows | lava, glacier, mat shore, karst | data rows only (needs material ids from data, §3.2) |
| `bedding` (dip, strike) | angles | per particle | new | karst | Rust (per particle) |
| `joints` (spacing, two set orientations) | m, angles | per particle × material | new | karst, lava (cooling joints) | Rust (orientation per particle); spacing data (`joint_m`) |
| `exposure_age` of the top surface | yr | per particle | new, derived (erosion rate, last deposition) | karst, glacier | Rust (derived) |
| fossil source (which order made a layer) | order id | per layer | new, layer 4 (life → geology) | karst | Rust (layer 4) |

### 2.4 Marks (M)

The mark kinds, their parameters, bands, budgets and looks are rows of
`marks.toml`, specified in the [marks spec](marks-spec.md) (§4.1; craters
in §3). Band 0's scenes read `core:lava` (§1.1), `core:burn` (§1.3),
`core:ice_max` (§1.5, §1.6), `core:strandline` (§1.2), and craters and
slides as background. The kinds as drafted:

```toml
{{#include ../crates/sim/data/marks.toml:kinds}}
```

### 2.5 Life order statistics and roles (O)

Per region, per order. Life regions are a coarse level of the same
tree: the cube level set by the knob `life.regions_level`
(`crates/sim/data/knobs/life.toml`, whose doc string gives the region
count and size; its default is [port plan decision 2](port-plan-0c.md#93-decisions-for-review)).

| Input | Units | Resolution | Status | Scenes | Declared in |
|---|---|---|---|---|---|
| role weights (harvester, mover, shaper) | 0–1 each | per order | planned (growth §1f, `roles.toml`) | all with life | data (`roles.toml`); matched once per order |
| biomass | kg/m² | per region | today per lineage (population) | all | Rust (order stats) |
| size: mean and spread | log10 kg or m | per region | today per lineage (mean only); spread new | forest, burn | Rust (order stats) |
| pigment: mean and spread | 0–1 | per region | today (mean); spread new | all | Rust (order stats) |
| thermal and water traits: mean and spread | °C, m/yr | per region | today (mean); spread new | downscaling to points | Rust (order stats) |
| body blueprint | frame, parameters, marks | per order | today per genus (`bodies::choose`) | forest, mat shore | data + Luau (`bodies.toml`, `bodies.luau`) |
| habitus | height, crown, openness, spacing, clumping, blade, gloss, layer | per order | today (`sim-lore` look, `habitus.toml`) | forest, burn | data + Luau (`habitus.toml`; per-order looks in `looks.luau`) |
| richness | species count | per region | new (layer 4) | forest | Rust (order stats) |
| look traits | living light, flight, fire seeds, thick bark, shedding, water-storing… | flags | today (`traits.toml`) | forest, burn | data (`traits.toml`) |
| group size, activity period | count, day/night/twilight | per order | new | forest | Luau, once per order (`looks.luau`), over traits |
| trophic tier, realm | — | per order | planned (layer 4) | (choice of what to draw) | data (realms table) + Rust stats |

### 2.6 Microclimate (µ), derived

The outputs, their units and which are climatological (placing life) or
shown (season and hour) are in the [microclimate spec §1.3](microclimate-spec.md#13-outputs),
their one description until Rust declares them. Band 0's scenes read
`core:local_temperature`, `core:frost_frequency`, `core:fog`,
`core:wind_exposure`, `core:local_moisture`, `core:snow_persistence` and
`core:insolation`, and **`core:snow_depth`** (drifts and scour, for the
season shown) *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 9)*.

### 2.7 Events (E)

| Event | What band 0 shows | Status | Declared in |
|---|---|---|---|
| eruption in progress | glowing front, steam, fresh crust, ash fall | new (growth §3 events) | detection Rust; look data; logging Luau |
| fire front | flames, smoke, the burn mark growing | new | detection Rust; look data; logging Luau |
| calving, rockfall, flood pulse | a stateless, seeded occurrence while the cause holds | new | Rust (stateless occurrence); rates data |
| weather now | rain, snow, fog, clear, wind gusts | new: a stateless weather function (decision 2) | Rust function; weather types and thresholds data |

### 2.8 Planet and clock (G), seed (S)

| Input | Units | Status | Declared in |
|---|---|---|---|
| sun direction, time of day | — | today (app day/night) | Rust (app) |
| season | 0–1 of the year | new: a view setting (decision 3) | data (view setting) |
| star spectrum | K | new knob, default the Sun's 5,772 K | data (knob) |
| sky: pressure, composition, haze | — | today (`sky.rs`, atmosphere) | Rust (sim state) |
| tide phase | 0–1 | new, from the clock and a moon period | Rust (derived); moon period knob |
| UV at the ground | index | derived from O₂ (ozone) | Rust (derived) |
| surface gravity | m/s² | derived from radius and density (limits body height) | Rust (derived) |
| seed | — | today | Rust |

## 3. Requirements for the outer bands and the sim

Grouped by provider. Each line names who must deliver it: **0c** (the port
to `sim-space`), **0e** (shells), **L1** (layer 1, the rest of human
scale), **L2–L4** (later layers).

### 3.1 `sim-space` fields (0c, 0e)

Declared with `FieldDecl` beside the owning module.

| Field | Kind | Unit | Owner module | When | Note |
|---|---|---|---|---|---|
| `core:regolith_m` | intensive (m per area) | m | erosion | 0c | Today derived (`CellGround::cover`). Make it a stock that moves with erosion and deposition, so the rock-to-ground chain runs on leaves. |
| `core:regolith_mix` | intensive, 3–6 numbers | — | erosion | 0c | Grain fractions and the composition handle, mass-weighted on merge. |
| `core:soil_moisture` | intensive | 0–1 | climate | 0c (derived), later stored | Derived first from runoff, precipitation and PET. |
| `core:ice_m` | intensive (m per area) | m | new `cryosphere` | 0c | Replaces today's temperature threshold. Mass balance from temperature, precipitation and lapse rate; flow by shallow-ice diffusion on the tree (a diffusion, so cheap and conservative). Decision 7. |
| `core:ice_velocity` | derived | m/yr | cryosphere | 0c | From thickness and slope. |
| `core:mass_balance` | derived | m/yr | cryosphere | 0c | |
| `core:fire_regime_yr` | intensive | yr | life | 0c | Today per region. Per leaf, from fuel (harvester biomass), dryness and lightning (convective rain). |
| `core:wave_energy` | derived | W/m | coast | 0c | From wind, fetch and shelf exposure. |
| `core:suspended_sediment` | derived | g/m³ | erosion | 0c | From river load per discharge, and glacial erosion. |
| `core:soil_organic` | data field (`fields.toml`), intensive | kg/m² | Luau (`fire.luau` or `marks.luau`) | L1 | Char after fires, peat in wet ground. Declared in TOML with a built-in decay; Luau adds to it on fire events; band 0 reads it through a look binding. Becomes a Rust field of the same name if the carbon cycle needs it (saves key fields by name). |
| `core:salinity` | data field first, Rust field in L4 (M1) | g/kg | Luau placeholder, then ocean | L1 / L4 | Placeholder written per era by Luau from evaporation and closed basins; M1 makes it a Rust field with the same name. |
| `core:cloud_fraction` | derived | 0–1 | climate | 0e (air shells) | Derived from humidity and upslope wind until then. |
| `core:temperature_amplitude` | derived | K | climate | 0c | From latitude, obliquity and distance from the sea. |

Sampling requirements:
- Every field above is read through `Space::sample` at a band 0 tile's
  centre, with its gradient (`sim-space` §14's `gradient`). One read per
  tile, not per vertex (§4.2).
- Fields that band 0 reads must not jump between ticks: they change by
  tendencies (the replan's pacing goal), so band 0 interpolates one tick
  behind like everything else.

### 3.2 Rock column contents (0e)

- **Top layers matter most.** Bands 0 and 1 read the layers of the
  column under a point down to ~100 m below the surface, or the top 4,
  whichever is more (the surface layer and what a cliff, grike, scarp or
  ice-scoured face exposes) *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 8)*. The column store's `RockLayer` (material,
  thickness, age) is enough per layer.
- **Per particle, not per layer** (new, a few bytes per particle):
  `bedding` (dip and strike, 2 × u8 or f16) and a stress-history
  orientation for `joints` (one angle). Joint *spacing* is a material
  property (`rocks.toml`, new `joint_m`) scaled by bed thickness.
- **Material ids come from data, not a Rust enum.** Today `Rock` is a
  Rust enum whose discriminant is the id. For mods to add a rock without
  recompiling, a rock is named by its namespaced id (`core:Basalt`,
  `<mod>:Name`), and the numeric id is the interned handle the loader
  gives (sorted by `ns:name`). Rust code that needs a particular rock
  looks it up by name once at load. `RockLayer::material` (u16) holds the
  handle; snapshots store the names, so a save survives a changed mod
  set.
- **New materials** in `rocks.toml`, as data rows only: `core:FreshBasalt`
  (with `glass` and `vesicles`), `core:Tephra`, `core:Till`,
  `core:Outwash`, `core:CarbonateSand`, `core:Sinter`, `core:Peat`. Lava flow type is not a material: the share of pāhoehoe comes
  from composition and slope at view time.
- **Exposure age** is derived (time since the surface layer was last
  covered or cut), from erosion rate and the top layer's age. It drives
  weathering colour (varnish, rind, crusts).
- **Plates rule kept:** none of this is read by plate decisions
  (`tests/predictable_plates.rs`).

### 3.3 Life order statistics and roles (L1 placeholders, L4 for real)

- **`roles.toml`** (growth §1f) with matching rules from capabilities and
  energy source to harvester, mover and shaper, and per role the band 0
  drawing defaults (layer, placement rule, motion style). Layer 1 needs
  it for placeholders; layer 4 keeps it.
- **Per order, per region, stored:** biomass; mean and spread of size,
  pigment, thermal optimum and water need; richness. Layer 1's
  placeholders take spread = a default knob and richness = 1–3 until
  layer 4.
- **Per order, derived once:** body blueprint (frame, parameters, marks)
  and habitus. Today these are per genus; they move to the order.
- **Per order, new:** group size and activity period for movers (from
  traits: sociality, eyes, endothermy). Phenology (shedding leaves,
  dormancy) from traits and the seasonal amplitude.
- **Representative species** are drawn per (order, region, rank, seed)
  statelessly (growth §1h), per species cell: at most
  `species_per_cell` per order per `species_cell_m` cell (`detail.toml`
  `[stand]`), weighted by rank, never per view *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 4)*.
- **Downscaling to a point:** the region's biomass is spread over the
  ground by suitability (local moisture, local temperature against the
  order's thermal optimum and spread, regolith, slope), normalised so it
  sums back to the region's biomass. This is the patch's plant rule
  (rock to ground phase 4) moved to sample points.

### 3.4 Marks (L1 step 5)

- **Kinds in `marks.toml`** (§2.4; the [marks spec](marks-spec.md)
  supersedes the details below). Each has its band, budget, fade model
  and parameters. A mod adds
  `<mod>:kind` rows; it changes a core kind only through an explicit
  `[[patch]] target = "core:marks/lava"`. Budgets are per kind, so a mod's
  kinds can't starve the core's.
- **Stored shape at ~100 m resolution**, as a centre, a few lobes or a
  polyline in the plate's rest frame. Edges finer than that are a
  stateless function of the shape, the material and the seed. A mark
  costs tens of bytes, not a raster.
- **Pre-fire stand reference:** a burn stores the order id and the stand
  height and density at its birth, so the snags and char match what
  burned even after the region's statistics change.
- **Age is presentation time minus birth time**, continuous, so a young
  mark's look (glass sheen, steam, ash) eases out as time moves.
- **Fast-process marks are rare.** A burn's look lasts decades and a base
  tick lasts millennia, so natural burns are drawn as the stationary
  mosaic (§4.4), and burn marks are only made by the player and by events
  large enough to change a leaf's numbers.

### 3.5 Microclimate (L1 step 3)

Specified in the [microclimate spec](microclimate-spec.md): a pure
function of the sampled leaf climate, the terrain at fixed physical
scales and the view clock, with its constants in `microclimate.toml`.
Its climatology is computed once per context tile in Rust and uploaded
(the twin is the only copy for placement); the GPU computes only the
season and hour dependent "now" layer. It never feeds back into the sim
in layer 1. Growth §8c's denser samples on relief are the sim's way to
see the contrast.

### 3.6 Events (L3, with layer 1 stand-ins)

- The events layer (growth §3) detects eruptions, fires, floods and
  calving between ticks and gives each a place, size, start and duration.
- Band 0 needs from each event: kind, position, start time, intensity and
  heading. Until layer 3, band 0 runs the same looks from a scene preset
  or a debug command.
- **Which events become marks** is a Luau rule over event data (§5).

### 3.7 Outer bands (L1 steps 2, L2)

- **Bands 1–3 deliver `height`, `slope`, `aspect`, `curvature`, `openness`,
  `channel_distance` and `upslope_area`** as stateless functions with a
  Rust twin. Band 0 adds its own octaves on top.
- **Tile depth from the radius:** the tile `MAX_LEVEL` (12 in `tiles.rs`
  today) becomes derived, about ⌈log2(π/2 × R / (32 × 0.3 m))⌉, ~20 on Earth
  (a level-20 tile is ~9.5 m with 33×33 vertices, ~0.3 m apart).
- **Glaciers below the leaf:** a 1 km wide valley glacier sits on a leaf of
  1–10 km. The glacier's band 1–3 shape is the leaf's `ice_m` routed into
  the valleys of the band 2–3 terrain (ice fills the lowest ground first,
  to the leaf's ice volume). Same rule for lakes and sea ice.

## 4. Frame budget and stateless generation

### 4.1 Frame budget

Target: LD6's 16.7 ms at the 99th percentile, 4K, on the owner's machine
(RTX 3070, `docs/frame-4k.md`), on the busiest scene (the weird forest, or
the glacier front if water costs more). Starting split, to be priced by the
band 0 bench (`scripts/bench-frame.ps1` with band 0 views):

| Part | GPU ms | Note |
|---|---|---|
| Terrain geometry to band 0 (CDLOD tiles) | 1.5 | ~1.5–3 M triangles in view |
| Ground material shading | 2.5 | baked texture reads only (below) |
| Life: organism instances (harvesters, shapers) and movers | `gpu_ms` of `roles.toml`'s band 0 `[[budget]]` row (below) | LOD0 near, LOD1/impostors out to 1 km |
| Clutter (pebbles, tufts, blades, char) | 1.0 | GPU-placed, no twin |
| Water (sea, lake, streams, pans) | 1.0 | Beer–Lambert with silt and flour |
| Shadows (sun, cascades over 100 m) | 2.0 | |
| Sky, haze, fog | 1.0 | fog density from µ |
| Post | 0.7 | |
| **Total without life** | **9.7** | life's row and band 1's additions come out of the rest of the 16.7 ms |

Life's share (GPU and CPU time, memory, triangles per LOD) has one
source, `roles.toml`'s `[[budget]]` rows, specified in the
[life roles spec §6](life-roles-spec.md#6-budgets-per-band):

```toml
{{#include ../crates/sim/data/roles.toml:budget}}
```

Band 1's additions are in [band 1 §5.1](band1-spec.md#51-frame-budget).
This split is a starting point, and the band 0 bench's priced split
replaces it once measured *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 10;
life's rows moved to `roles.toml` 2026-12-12, layer 1 plan)*.

CPU: the main thread stays under 4 ms. Tile input gathering and instance
placement run on worker threads, cached by tile key, and are spread over
frames (at most 2 ms of new tiles per frame, the rest queued, eased in).

### 4.2 What is a pure function of what

| Output | Pure function of | Computed |
|---|---|---|
| tile context (`TileCtx`) | context tile key (the coarsest tile no larger than `context_tile_m`, shared by bands 0 and 1); leaf fields sampled at its centre with gradients; the layers of the nearest particles to ~100 m or the top 4; marks overlapping it; order statistics of the region; G | once per context tile, CPU, cached *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 2 and 8)* |
| ground height | rest-frame position, `TileCtx`, outer band heights, seed | per vertex, GPU, with a Rust twin |
| surface materials (top 2–4 ids and weights), wetness, snow, char, cover by layer | position, `TileCtx`, D, µ, seed | baked per tile into a 65×65 texture (GPU compute, Rust twin for picking) |
| microclimate | context tile key, `TileCtx`, D at fixed scales, G; the view clock for the shown outputs | climatology once per context tile, CPU (Rust), uploaded; "now" layer on the GPU ([microclimate spec §7](microclimate-spec.md#7-cost)) |
| organism instances | placement cell key (keyed to the order's spacing, not to render tiles), downscaled density, rank, seed | per placement cell, CPU (Rust), cached *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 1)* |
| clutter instances | tile key, surface bake, seed | per frame, GPU (vertex shader from hash) |
| motion (sway, water, steam, flutter) | instance, wind (from presentation time), the view clock (wall time) | per frame, GPU *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 6)* |

Rules:
- **No camera input** except to choose which tiles exist and which LOD an
  instance uses. An instance's position, shape and colour never depend on
  the LOD or on where the camera was before. Coming back gives the same
  scene, changed only by the sim.
- **Sim inputs are per context tile, not per vertex.** Every sim input
  varies on the leaf scale (≥ ~1 km), so a ~150 m context tile takes them
  as constants plus a linear gradient, and every band 0 and band 1 tile
  inside it evaluates the same linear model. That keeps sampling cost off
  the GPU and makes the inputs identical across the band edge.
- **Hashes key on integers.** Noise lattices and instance seeds come from
  the tile key's integer coordinates plus a local index, hashed with the
  seed (`sim-core::rng` SplitMix64), so precision doesn't fall off far
  from the origin.
- **Rest frame.** Land detail is anchored to the plate's rest frame of the
  crust under it (the particle's plate), so detail rides with the crust
  and doesn't slide. At a plate boundary inside the view, the two sides
  meet along the boundary.
- **Time.** See §4.4.

### 4.3 Octave and instance limits per band

The band table is `bands.toml`, the one source *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 12)*:

```toml
{{#include ../crates/sim/data/bands.toml:bands}}
```

Below band 0's shortest wavelength (0.6 m), detail is in the baked
material textures (normal, height, albedo, roughness). A band never
covers two orders of size. Detail finer than a band's vertex spacing goes
into the baked material textures, never into per-pixel noise.

### 4.4 Time: stationary samples of fast processes

Band 0 processes run far faster than a tick. Rules:
- **Stationary mosaic.** Where a process has a regime (fire return
  interval, ripple migration, tide, calving, mat regrowth), band 0 draws a
  sample of its stationary state: each patch of ground gets a phase from
  the seed, the tile key and an epoch counter (sim time divided by the
  process's period), and shows the look of that phase. A slope under a
  50-year fire regime is a mosaic of recovery stages, all at once.
- **Marks and events pin it.** Inside a mark or an event, its own age
  overrides the mosaic.
- **Presentation time** (one tick behind, interpolated) drives ages, so a
  young mark eases out as time runs, never jumps.
- **At play speed,** an epoch can pass in under a frame. The mosaic's
  phases then change every frame, which would flicker. So band 0 cross-
  fades epochs over a fixed blend time (knob, default 2 s) and holds the
  mosaic still above a pace limit (knob `core:band0.hold_above_pace`). Decision
  14.

### 4.5 Baked versus per pixel

Following "bake, don't compute per pixel":
- **Baked once per material** (at startup or data load, CPU in Rust):
  tiling textures per material pattern (albedo variation, height, normal,
  roughness, cavity) in a texture array. Colour is a tint from the
  material's composition (`Composition::colour`), so one pattern serves
  every rock of its kind. Patterns are recipes in TOML (§5).
- **Baked per tile** (on tile creation): materials and weights, wetness,
  snow, char, cover by layer, microclimate, mark influence, at 65×65.
- **Per vertex:** height and normal, wind sway, swim and gait.
- **Per pixel:** at most 8 texture reads for the ground (2–4 materials ×
  packed pattern texels, plus the tile bake), the BRDF and fog. No noise.
- **Filtered evaluation.** Every feature function and pattern provides an
  area-mean evaluation at a given filter width as well as a point value.
  The bake calls it with its own texel size, so band 0 and band 1 agree
  on the mean and nothing aliases ([band 1 §4.3](band1-spec.md#43-the-bake-prefiltered-so-it-doesnt-alias))
  *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 5)*.

### 4.6 Rust twin and GPU

- The height function, the surface bake and the microclimate are written
  once in Rust, with WGSL ports. Two kinds of constants reach the shader:
  - *Code constants* (the set of pattern generators and feature
    functions, the bake layout) are generated from Rust into WGSL (the
    `shader_defs.rs` pattern, G0), so the two can't drift.
  - *Data constants* (material, pattern, role and mark tables, octave
    counts and scales) come from TOML and mods, so they can't be
    compiled in. They are uploaded at load time as storage buffers and
    texture-array layers indexed by id, and any count the shader needs
    is a shader def set when the pipeline is built from the loaded
    tables. A mod that adds a material or a mark kind then works without
    recompiling, as long as it uses existing generators.
- **The twin is used for:** walking and camera clearance, picking (which
  material, which organism), instance placement on the ground, and the
  checker.
- **A test compares them:** for each reference scene preset, band 0 and
  band 1, and band 1's hover poses, a grid of points evaluated on the GPU
  (read back) and in Rust agree within 1 mm in height and exactly in
  material ids, and rock placement agrees exactly *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 11)*.
- Positions are f64 camera-relative on the CPU and tile-relative f32 in
  shaders.

## 5. Rust, data and Luau

The owner's rules, applied to band 0:
- Luau and TOML for anything that doesn't need Rust's speed or is data;
  Rust for what runs per sample, per vertex or per pixel.
- **Moddable without recompiling** (2026-12-11): fields that only Luau
  uses are declared in `fields.toml`. Every table below loads through the
  one loader, from the embedded copy, `PLANETSIM_DATA` in dev builds, and
  `mods/<name>/data` and `rules` in every build
  ([sim-space §8](sim-space.md#8-data-one-runtime-loader-planetsim_data)).

The test for each piece: **what a mod can add with no Rust** (new rows,
new combinations of existing generators, new rules), and **what needs
Rust** (a new generator, a new per-sample input, a new hot loop). The
checker reports the second kind as "needs Rust".

| Part | Rust (fixed vocabulary, hot loops) | Data (TOML, mod-extendable) | Luau (once per order, event or era) | A mod can add without Rust |
|---|---|---|---|---|
| Surface materials | blend, colour from composition, the bake | `rocks.toml` (namespaced ids, interned handles; new rows, `joint_m`, `glass`); new `surface.toml` for non-rock surfaces (snow, firn, ice, ash, char, salt crust, mat, cushion floor, water films) with optics | — | a new rock or surface, using existing patterns |
| Material patterns | the pattern generators (ropes, polygons, clints, ripples, clinker, bubbly crust, flutes) | `patterns.toml`: generator, scales, contrast per material | — | a new pattern from an existing generator with new parameters |
| Height detail | detail functions per band, feature functions, twins | `bands.toml`: band list, wavelengths, octaves, instance and time budgets | — | retuned octaves and budgets |
| Microclimate | the function ([microclimate spec §9](microclimate-spec.md#9-rust-toml-and-luau)) | `microclimate.toml` (drafted): every term's constants, modifiers, life responses | per-order tolerances | retuned constants, modifiers from their fields, life responses |
| Roles | — | `roles.toml`: capability and energy rules to roles; per role the drawing defaults (layer, placement rule, motion style) | matching edge cases a table can't say (`looks.luau`) | a new role mapped to existing placement and motion styles |
| Per-order looks | placement, LOD, drawing | `habitus.toml` (exists), `bodies.toml` (exists) | per-order look parameters at order birth: habitus nudges, group size, activity period, phenology (`looks.luau`); a world's own body plans and marks (`bodies.luau`, exists) | new looks, body plans and marks from existing frames |
| Look bindings | the bake reads any field by handle | `looks.toml`: binds a field (Rust or data) to a bake channel (tint, darkening, wetness, cover overlay, glow) with a ramp | — | a mod's own data field shown on the ground (a "soil spirit" glow, a pollution stain) |
| Marks | storage, rest-frame anchoring, fading at built-in rates, reading in the bake | `marks.toml`: kinds, band, budget, fade rate, parameter schema, and the look as a list of existing feature functions and materials | which events become marks and their parameters (`marks.luau`); folding on overflow | a new mark kind built from existing feature functions |
| Events | detection in the sim | thresholds and looks per kind (`events.toml`) | which events are shown, logged and scored | a new look or log line for an existing event kind |
| Stationary mosaic | phase per patch | periods per process in `bands.toml` | — | retuned periods |
| Weather now | the weather function | weather types, thresholds and looks (`weather.toml`) | — | a new weather look from existing channels |
| Reference scenes | the bench and placeholder adapter | `scenes.toml`: per scene a full set of inputs, camera poses, the sun | — | a new reference scene |
| Sound cues | — (audio crate later) | `surface.toml`: footstep and ambient set per material and role | — | new cue sets |
| Representative species and names | drawing and naming (`sim-lore`) | rank weights, the per-view species cap, name tables (exist) | — | new name roots |
| Fields band 0 reads | Rust fields (§2, "Declared in") | `fields.toml` for data fields (`soil_organic` first, `salinity` as a placeholder) | writes data fields per event or era | new data fields, shown through look bindings |

**Ids in these tables.** Rows are keyed by namespaced id: roles
`core:harvester`, `core:mover`, `core:shaper`; scene presets
`core:lava_field`, `core:mat_shore`, `core:burned_slope`,
`core:weird_forest`, `core:karst_upland`, `core:glacier_front`; bands
`core:band0` to `core:band6`; patterns by generator and material
(`core:ropes`, `core:clints`, …); Luau files register hooks under their
mod (`core:looks.order_born`, `core:marks.from_event`). Material ids in
the shader are the interned handles of these names, in the deterministic
order the loader gives (sorted by `ns:name`), so the same mod set gives
the same texture-array layers. Luau isolation applies: a mod's
`marks.luau` can make its own mark kinds and read any field, but writes
only its own data fields and the `core` fields declared
`mod_writable = true`.

**Look bindings are the moddability hinge.** Band 0's bake is Rust, but it
needn't know a field's meaning: `looks.toml` names a field and a bake
channel, and the bake reads the field by handle through `Space::sample`
per tile, like any other input. So a data field declared in a mod's
`fields.toml` and written by its Luau rules shows on the ground with no
recompile. A binding is a ramp (field value → channel strength) with an
optional material mask. The number of bindings per tile is capped (knob,
default 4) to keep the bake within budget.

**Placement.** The stateless detail functions (height, surface,
microclimate, instance placement) and their tables go in one crate below
the app, with no Bevy: `sim-detail`, depending on `sim-core` and
`sim-space`. The app holds only the WGSL and the GPU plumbing; the checker
can run the functions headless. Decision 6.

**Placeholder adapter.** Until the outer layers exist, a band 0 adapter
fills each input from the real source where it exists and from the
nearest scene preset where it doesn't, and the debug overlay says which.
So band 0 is built to a finished look before layers 2–4, and each later
layer replaces presets with real inputs, one row of §2 at a time.

**Checker.** The headless checker validates every table above, checks
that every material in `rocks.toml` and `surface.toml` has a pattern, that
every role has drawing defaults, that every mark kind has a schema, and
that every scene preset fills every input in §2. A missing Rust signal
reports "needs Rust".

## 6. Decisions for review

*Accepted by the owner, 2026-12-11 ("those all sound good"), as
summarized to them: ice as a stored field with flow, natural burns as a
mosaic with marks only for player and big events, per-tile sampling, a
`sim-detail` crate, stateless weather and season, the lava-glass sheen
exception, the star-temperature knob, the moddability decisions 18–21,
and underwater band 0 left for later.*

Each was made unattended from Earth and the design notes. *Reverse* says how
to undo it.

1. **The six scenes:** lava field, microbial-mat shore, burned slope, weird
   forest, karst upland, glacier front. Dune desert and reef were left out:
   their inputs (wind, sand supply, a reef shaper) are a subset of these.
   *Reverse:* add a scene and its table; the merged list grows.
2. **Weather now is stateless:** rain, fog, snow and gusts come from a
   weather function of the leaf's climate, the seed and a day counter, not
   from sim state. *Reverse:* add short-term weather to the air shells
   (0e) and read it instead.
3. **Season is a view setting** (default: the local mean, with a
   "summer/winter" toggle in the view menu), because at play pace a year
   passes in a fraction of a frame. *Reverse:* derive it from the clock
   when paused.
4. **All land detail rides on the plate's rest frame.** *Reverse:* use the
   planet frame for water, ice and life, plate frame for rock only.
5. **Organisms are placed on the CPU (Rust), clutter on the GPU.**
   Organisms must be pickable and named in the field guide; pebbles don't.
   Clutter still has no twin; a **rocks class** (boulders, blocks and logs
   from ~0.5 m) is placed by a pure hash on the GPU for drawing and by the
   Rust twin near the walker ([band 1 §4.4](band1-spec.md#44-instances-placement-cells-thinning-and-cover))
   *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 3)*.
   *Reverse:* place all on the GPU with a readback for picking.
6. **A new crate `sim-detail`** for the stateless functions and their
   tables. *Reverse:* keep them as a module in `sim` or `sim-space`.
7. **Ice is a stored leaf field with shallow-ice flow in 0c,** replacing
   the temperature threshold. The glacier front needs thickness and flow.
   *Reverse:* derive thickness from temperature and precipitation history
   (no flow); the glacier scene then shows ice caps but no tongues.
8. **No stored seasonal snow.** Perennial snow is `ice_m`; seasonal snow
   is µ's `snow_persistence`, and its depth with drifts and scour is µ's
   `snow_depth` for the season setting *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 9)*.
9. **Soil moisture derived first,** stored only when hydrology moves to
   the tree.
10. **Fresh lava glass may go to roughness 0.35** with faint sheen for its
    first ~10 years, the one exception to the low-sheen rule (owner,
    2026-12-02). Glacial polish goes to 0.5. *Reverse:* clamp both at 0.5.
11. **Star spectrum becomes a knob** (`core:planet.star_temperature`,
    default 5,772 K), feeding sun colour and the weird-forest pigment logic.
12. **Fossils in rock layers wait for layer 4** (life → geology).
13. **Burns: stationary mosaic from the fire regime, plus marks only for
    the player and big events.** A burn's look lasts decades; a tick lasts
    millennia. *Reverse:* make every detected fire a mark (budget grows).
14. **Band 0 holds its mosaic still above a pace limit** and cross-fades
    epochs over 2 s, so play speed doesn't flicker. *Reverse:* set the
    limit to infinity.
15. **Inputs are gathered per tile, not per vertex**, since every sim input
    varies on the leaf scale; the tile is the shared context tile
    *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 2)*. *Reverse:* per-vertex sampling (more GPU
    cost, no visible gain at leaf ≥ 1 km).
16. **Representative species: at most 3 per order per species cell**
    (`species_per_cell`, `species_cell_m` in `detail.toml`), not per view,
    since a view depends on the camera *(accepted 2026-12-12 from [band 1 §7](band1-spec.md#7-what-band-1-changes-in-band-0-and-in-the-tables), change 4)*. Knob.
17. **Underwater band 0 is out of scope** for the first pass. Water
    surface and the bottom through shallow water (under ~2 m) are in.
18. **Look bindings** (`looks.toml`) let any field, a mod's data fields
    included, show in the band 0 bake through a fixed set of channels,
    capped at 4 per tile. This is how band 0 stays moddable without new
    Rust. *Reverse:* only Rust fields reach band 0; mods need a build.
19. **Enumerations band 0 draws from become namespaced data rows**:
    materials (`rocks.toml`, new `surface.toml`), coast types, karst
    styles, roles, mark kinds, weather types. Their numeric ids are
    interned handles, not Rust enum discriminants. Rust keeps only the
    vocabularies that need code (pattern generators, feature functions,
    bake channels). *Reverse:* keep the enums and accept that mods can't
    add rows to them.
20. **`core:soil_organic` starts as a data field** (TOML, Luau writes it
    on fires, built-in decay), and `core:salinity` as a Luau placeholder,
    each turning into a Rust field of the same name when a Rust module
    needs it. *Reverse:* declare both in Rust now.
21. **Per-order looks are Luau** (`looks.luau`, run once at order birth),
    over `habitus.toml`, `bodies.toml` and `traits.toml`, replacing the
    Rust look derivation in `sim-lore` where it isn't on a hot path.
    *Reverse:* keep them in Rust and expose only the tables.

## 7. Open questions

1. **Stored depth in the replan.** The replan says "10–14 stored levels
   (~10–20 km finest)". On Earth level 10 is ~9.8 km and level 14 ~0.6 km,
   so the two numbers don't match. This spec assumes the finest stored
   leaf ranges ~1–20 km and works either way; 0d should settle the number.
   *Owner (2026-12-12):* the replan's wording is corrected (level 10
   ≈ 9.8 km, level 14 ≈ 0.6 km). Open whether stored cells should be
   equal (uniform depth) or equally interesting (adaptive); adaptive
   until 0d compares the two.
2. **Pace at band 0.** Should entering band 0 suggest a slower pace mode
   (the timescales plan's observe pace)? Default here: no change, the
   mosaic holds still above a limit (decision 14).
3. **Sound.** Cues are listed per scene, and the table goes in
   `surface.toml`. Wiring them to the audio crate is not scheduled.
4. **Weirdness check.** The weird forest is one instance. A test world
   per scene preset with different star, pigment and body plans should
   show that the rules don't converge on Earth's look. How to judge that
   (owner's eye, or a measure of colour and shape distance from Earth
   presets) is open.
5. **Night.** Bioluminescence, lava glow, aurora and starlight make night
   scenes; the budget above is for day. A night pass of the bench is
   needed.
