# Variable-density mesh and particle (SPH) tectonics: an assessment

> **Now (2026-12-05):** On hold: analysis only (DESIGN 10). It waits until the game loop exists. See the [roadmap](roadmap.md) for order and open decisions.

Status: analysis only, no code yet (2026-12-01). Tectonics is being changed
in parallel (`tectonics.rs`: separate tectonic thickness, counter-based RNG,
arc emergence), so any of this would be coordinated with that work.

## Where we are

- **One uniform mesh.** An icosphere at level L (level 6: 40,962 cells,
  ~120 km; level 7: ~60 km). Erosion, deposition, isostasy, flexure,
  tectonic sampling and life's ecoregion map all live on it. The climate
  runs on its own coarser icosphere; life runs on a level-4 one.
- **Spacing-dependent knobs** (threshold slope, diffusivity, alluvial slope)
  are rescaled once, globally, from the mean spacing.
- **Tectonics: rigid plates.** Each plate keeps its crust in a rest frame
  and is rotated by an exact cumulative rotation. Every plate step, crust is
  sampled back onto the fixed mesh. Boundaries are classified (spreading,
  subduction, collision, arc) and drive parametric uplift. Inside plates,
  crust thickness evolves by lower-crustal flow, delamination and buoyancy
  isostasy.
- **What limits us today:**
  - Coasts and biomes are as coarse as a cell. The new terrain shader hides
    this visually, but the simulation still sees 120 km cells.
  - Ocean basins (~70% of the area) get the same resolution as mountains,
    where it matters most.
  - Rigid plates can't make wide deforming zones (a Tibet) or microplates.
    Resampling to the mesh needed several fixes for streaks and ghost
    crust.

## Option 1: a variable-density Voronoi mesh

A spherical centroidal Voronoi tessellation (SCVT). Generators are spread
by a density function, e.g. finer on continental crust, steep relief and
coasts, coarser over abyssal plains. Built with Lloyd iterations; the dual
is a spherical Delaunay triangulation.

- **Gain:** land is ~29% of the surface. Putting 3–4× more cells per area
  on land at the same total count gives roughly 2× finer land spacing (60
  km at level-6 cost), or keeps today's land resolution at about half the
  cost.
- **The catch: continents move.** At 5 cm/yr a continent crosses a 60 km
  cell in about 1.2 Myr. A static variable mesh would soon have its fine
  cells under the ocean. It needs periodic remeshing (every 10–30 Myr of
  simulated time) with conservative remapping of every field: elevation,
  crust thickness, surface load, sediment, the plates' rest frames, the
  climate and life owner maps, and the flow graph.
- **What the code must lose:**
  - The uniform-mesh assumptions: the 0.577 edge-length factor in the gyre
    solver, uniform flexure passes and diffusion weights. Diffusion and
    flexure need per-edge dual lengths (cotangent weights).
  - Global spacing rescaling must become per cell.
  - Implicit stream-power erosion (Braun–Willett) is graph-based and works
    as is.
- **Rendering** works as is: the refined render mesh is built from the
  triangles, and Delaunay supplies them.
- **Alternative: adaptive icosphere refinement** (split icosahedral
  triangles where needed). The hierarchy makes remapping easy, but it
  creates transition triangles and uneven degree, and has the same
  per-cell scaling work.
- **Cost:** most modules are touched, and remapping is where the bugs
  will be.

## Option 2: particle (SPH-style) tectonics

Crust as particles (thickness, age, type, velocity) moving under forces:
- mantle drag and plate-scale driving (slab pull, ridge push);
- pressure and viscosity between neighbours (collision, thickening,
  folding);
- particle insertion at ridges, removal at trenches.

- **Gains:**
  - Deformation emerges: wide orogens, rifts opening where tension
    concentrates, microplates, sutures.
  - Mass bookkeeping is natural, with no resampling streaks and no ghost
    crust.
  - It maps well to the GPU.
- **The catch: rheology.** Plate interiors behave as near-rigid; real
  lithosphere is ~10²³ Pa·s. Explicit SPH with realistic viscosity at our
  100-kyr steps is stiff (tiny substeps or an implicit solve). Pure SPH
  plates also tend to "melt" unless rigidity is imposed.
- **Also needed:**
  - Neighbour search on the sphere (a cell grid; fine).
  - Deterministic reductions: the parallel float-sum pitfall just found in
    `world.rs` applies doubly here.
  - Tuning against today's validated outputs: hypsometry, plate speeds,
    ocean ages (`compare` example).

## The combination worth building: hybrid particles that are the mesh

1. **Kinematics stay rigid-plate.** Euler poles come from today's dynamics
   (slab pull, collision drag), so plate interiors are exactly rigid and
   cheap.
2. **Crust is carried by particles** advected with their plate's rotation.
   This replaces the rest-frame maps and the resample-to-mesh step.
3. **SPH forces only in deforming zones:** near boundaries, where particles
   of different plates overlap or separate. Pressure there thickens crust
   (orogeny) or spreads it; insertion happens at ridges, removal at
   trenches.
4. **The particles are the mesh generators.** The surface mesh is the
   Voronoi diagram of the crust particles, rebuilt every plate step (or
   every few). Density follows the crust automatically: seed denser
   particles in continental crust and coarser ones in new ocean floor. This
   is a moving-mesh approach (as in AREPO-style hydrodynamics). Variable
   density comes for free and moves with the continents, so there is no
   separate remeshing pass.
5. **Surface processes** (erosion, deposition, isostasy) run on that mesh
   between rebuilds. Fields live on the particles, so remapping
   disappears.

**Risks:**
- Spherical Delaunay every plate step: with ~50k points this is a few ms
  in incremental form, but a correct robust implementation is real work;
  candidates are an existing crate or stripack-style code.
- Every module that caches per-cell structures (climate owners, life
  owners, the render mesh) has to handle a mesh that changes. The render
  mesh would be rebuilt with it.
- **Validation:** the current hypsometry and plate statistics are the bar
  to meet.

## Recommendation and phasing

Not before the gameplay loop (rules, credits, actions) exists: the uniform
mesh is not what holds the game back right now. When we do it:

1. **Prototype outside the game.** A `crust_particles` module plus example,
   driven by today's plate kinematics, measured with `compare` (hypsometry,
   speeds, ocean age) and the 1-Gyr two-branch test. No production code
   changes.
2. **Particles replace the rest-frame maps** while the mesh stays the
   icosphere: particles are binned onto cells. This proves the
   bookkeeping.
3. **Moving Voronoi mesh** from the particles, behind a knob; the other
   modules learn to handle a changing mesh.
4. **SPH boundary forces;** retire the parametric boundary uplift where
   the forces reproduce it.

A cheaper way to get detail where the player looks is a **focus patch**
(already in DESIGN.md): a high-resolution regional simulation (5–10 km)
for the region in view, forced by the global state at its edges. It gives
close-ups real rivers and coasts without changing the global mesh, so it
could come before any of the above.
