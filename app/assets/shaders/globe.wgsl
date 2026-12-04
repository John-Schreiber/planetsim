// Globe surface. The simulation's colours arrive per vertex (linear RGB);
// alpha carries a height code: 0.5 at the coast, rising to 1 at 6 km above
// sea level and falling to 0 at 6 km below. On top of that, fractal detail
// is generated per pixel: the number of octaves follows the pixel's
// footprint, so the closer you zoom, the finer the detail.
//
// - Coastlines are fractal: noise perturbs the height code before the
//   land/sea test.
// - Land is bump-mapped by fractal noise shaped by the cell's terrain
//   recipe (ridge, rockiness, age, erosion); bare ground shows what it is
//   made of (sand ripples, basalt lobes, salt polygons, karst pits; see
//   ground_detail); steep slopes show the cell's rock, high ground takes
//   patchy snow, vegetation is mottled.
// - Water carries waves driven by the simulation's wind: they move with
//   it, grow with its speed and break into whitecaps in gales. Where the
//   pixel can't show them they roughen the sun glint into a broad patch, as
//   seen from orbit; calm seas keep a tight glint.
// - Weather: clouds where the simulation's air is wet and rainy, drifting
//   with its winds and shading the ground below. The shapes are decorative;
//   where they gather is the climate's.

// Bevy's per-frame globals (bevy_render::globals, view binding 11), for
// animation.
struct BevyGlobals {
    time: f32,
    delta_time: f32,
    frame_count: u32,
};
@group(0) @binding(11) var<uniform> globals: BevyGlobals;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    // Coast weights from the simulation: (sand, rock) and (mud, ice − glow):
    // the last is the ice-coast weight when positive, volcanic glow when
    // negative.
    @location(2) coast_a: vec2<f32>,
    @location(3) coast_b: vec2<f32>,
    @location(5) color: vec4<f32>,
    // Life's marks: plant cover, canopy (woody share), sea bloom, lights.
    @location(6) life: vec4<f32>,
    // Direction on the sphere: lighting and detail use it, so the flat map
    // looks like the globe.
    @location(7) sphere_up: vec3<f32>,
    // Climate: wind east and north (0.5 = calm, ±25 m/s), rain (log), and
    // temperature (−40…40 °C) (globe_vertex.wesl).
    @location(8) climate: vec4<f32>,
    // What the ground is made of (globe_vertex.wesl; read from phase 3 of
    // docs/globe-surface-texture.md).
    @location(9) ground_a: vec4<f32>,
    @location(10) ground_b: vec4<f32>,
    @location(11) ground_c: vec4<f32>,
    @location(12) ground_d: vec4<f32>,
    // Wildfire activity, 0–1 (sim::render::wildfire).
    @location(13) fire: f32,
};

struct Globe {
    // Toward the sun; w = sun intensity.
    sun: vec4<f32>,
    // Camera position; w = ambient light.
    camera: vec4<f32>,
    // x: 1 = terrain colours (fractal coast and surface colouring),
    // y: bump strength, z: colour-detail strength, w: noise seed.
    params: vec4<f32>,
    // x: simulation cell spacing (planet radii), y: glow brightness,
    // z: 1 with a real sun (glow shows on the night side).
    detail: vec4<f32>,
    // Keyframe blending and relief, used by the vertex shader
    // (globe_vertex.wesl).
    slots: vec4<u32>,
    weights: vec4<f32>,
    relief: vec4<f32>,
    cells: vec4<u32>,
    // Player effects and brush ring (interact.rs); impacts: xyz direction,
    // w seconds since landing; impact_info: x size (radii), y comet,
    // z plume; cursor: xyz direction, w radius; cursor_params: x ring
    // opacity, y +1 raise / −1 lower, z time (s), w ring colour (0 plain,
    // 1 cull, 2 carry, 3 fire).
    impacts: array<vec4<f32>, 8>,
    impact_info: array<vec4<f32>, 8>,
    cursor: vec4<f32>,
    cursor_params: vec4<f32>,
    // The focus patch's square (patchview.rs): xyz centre direction, w half
    // its width in radians on the tangent plane (0 = no patch). The globe
    // leaves that square to the patch's own mesh.
    focus: vec4<f32>,
    // The near-field terrain's square (nearfield.rs): xyz the direction its
    // frame is anchored at, w > 0 when there is one (the near field's own
    // copy: w < 0). The globe leaves it to the near-field mesh.
    near: vec4<f32>,
    // The square on the anchor's tangent plane: xy its centre, z half its
    // width (gnomonic units).
    near_box: vec4<f32>,
};

@group(3) @binding(0) var<uniform> g: Globe;

// noise.wgsl is prepended when the app starts (effects::register_shaders).

// Fractal sum from `base` frequency up to what the pixel can show. `ridged`
// turns valleys into sharp crests (mountains). x: value, roughly −1 … 1;
// yzw: its gradient with respect to p (analytic, for bump normals).
// Gradient noise with each octave rotated, so nothing lines up on the
// lattice axes (docs/globe-surface-texture.md, phase 1).
fn fbm_d(p: vec3<f32>, base: f32, footprint: f32, ridged: f32) -> vec4<f32> {
    var sum = 0.0;
    var grad = vec3<f32>(0.0);
    var amp = 0.5;
    var freq = base;
    var m = mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
    let limit = 0.25 / max(footprint, 1e-7);
    for (var i = 0; i < 16; i = i + 1) {
        // Fade octaves out as they approach the pixel size.
        let fade = clamp(2.0 - freq / limit, 0.0, 1.0);
        if (fade <= 0.0) {
            break;
        }
        let k = freq * GN_FREQ;
        let nd = gnoise(m * p * k + vec3<f32>(f32(i) * 17.31 + g.params.w)) * GN_GAIN;
        // Back to p's frame: the chain rule through the rotation and scale.
        let dn = transpose(m) * nd.yzw * k;
        let s = select(1.0, -1.0, nd.x < 0.0);
        let v = mix(nd.x, 1.0 - abs(nd.x) * 2.0, ridged);
        let dv = mix(dn, -2.0 * s * dn, ridged);
        sum += amp * fade * v;
        grad += amp * fade * dv;
        amp *= 0.5;
        freq *= 2.03;
        m = OCTAVE_ROT * m;
    }
    return vec4<f32>(sum, grad);
}

fn fbm(p: vec3<f32>, base: f32, footprint: f32, ridged: f32) -> f32 {
    return fbm_d(p, base, footprint, ridged).x;
}

// The old value-noise fractal sum (smooth only), kept for the coastline:
// patchview.rs has a Rust copy of it and coast_fbm, so the focus patch's
// coast lands where the globe draws it. Move both together or neither.
fn fbm_v(p: vec3<f32>, base: f32, footprint: f32) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var freq = base;
    let limit = 0.35 / max(footprint, 1e-7);
    for (var i = 0; i < 16; i = i + 1) {
        let fade = clamp(2.0 - freq / limit, 0.0, 1.0);
        if (fade <= 0.0) {
            break;
        }
        let n = vnoise(p * freq + vec3<f32>(f32(i) * 17.31 + g.params.w));
        sum += amp * fade * (n * 2.0 - 1.0);
        amp *= 0.5;
        freq *= 2.03;
    }
    return sum;
}

// ------------------------------------------------------- ground (phase 3)
//
// docs/globe-surface-texture.md §3 and "Terrain recipes". The cell record's
// ground words (globe_vertex.wesl, sim::ground) say what the surface is
// made of; here each mineral brings its own pattern, height-blended, and
// word D shapes the relief.

// Octave weight 0–1 for features at `freq` (cycles per planet radius): 1
// down to a wavelength of about 5 pixels, fading to 0 at about 2.7 (just
// above the Nyquist limit of 2: anything finer aliases and shimmers as the
// view moves).
// How far below the close-up hold the view is, by pixel footprint (planet
// radii per pixel): 0 at ~90 m a pixel (about 64 km up, where relief
// holds; camera.rs) and above, 1 at ~30 m (the lowest camera height). Below
// one cell the colour per pixel loses its cell-to-cell variation, so the
// sub-cell pattern takes over the contrast (docs/close-up-look.md, step 3).
fn close_up(footprint: f32) -> f32 {
    return smoothstep(1.4e-5, 5e-6, footprint);
}

fn band(freq: f32, footprint: f32) -> f32 {
    return clamp(2.0 - freq * footprint / 0.25, 0.0, 1.0);
}

// Relief bump shaped by the cell's terrain recipe (word D): x value, yzw
// gradient, like fbm_d.
// - ridge 0–1: rounded valleys → sharp crests (mountain belts);
// - rock 0–1: rockiness, a flatter spectrum (more fine relief);
// - age 0–1: hillslope diffusion, exp(−a·f²) in absolute frequency, so it
//   rounds crests and strips relief below ~1 km on long-quiet ground but
//   leaves the km-scale ridges (never below a floor, so zooming in still
//   finds texture);
// - erode 0–1: Quilez gradient damping: later octaves die where earlier
//   ones are steep, giving gullied slopes and smooth floors.
fn fbm_recipe(p: vec3<f32>, base: f32, footprint: f32, ridge: f32, rock: f32, age: f32, erode: f32) -> vec4<f32> {
    var sum = 0.0;
    var grad = vec3<f32>(0.0);
    var acc = vec3<f32>(0.0);
    var amp = 0.5;
    var freq = base;
    var m = mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
    let gain = mix(0.5, 0.56, rock);
    // Crest softness grows with age: an old range's crests are rounded.
    let soft = 0.02 + 0.06 * sqrt(age);
    for (var i = 0; i < 16; i = i + 1) {
        let fade = band(freq, footprint);
        if (fade <= 0.0) {
            break;
        }
        let k = freq * GN_FREQ;
        let nd = gnoise(m * p * k + vec3<f32>(f32(i) * 17.31 + g.params.w)) * GN_GAIN;
        let dn = transpose(m) * nd.yzw * k;
        // Soft |n| for the ridge, so crests can be sharp or rounded.
        let an = sqrt(nd.x * nd.x + soft * soft);
        let v = mix(nd.x, 1.0 - 2.0 * an, ridge);
        let dv = mix(dn, -2.0 * (nd.x / an) * dn, ridge);
        let fa = freq / 8000.0;
        let diffuse = max(exp(-age * fa * fa * 3.0), 0.25);
        // The damping reads the octaves below at full weight, not as the
        // footprint fades them, so ridges keep their shape as the camera
        // moves and zooms.
        let damp = 1.0 / (1.0 + erode * 0.5 * dot(acc, acc));
        let w = amp * fade * diffuse * damp;
        sum += w * v;
        grad += w * dv;
        acc += amp * diffuse * damp * dv / base;
        amp *= gain;
        freq *= 2.03;
        m = OCTAVE_ROT * m;
    }
    return vec4<f32>(sum, grad);
}

// Mineral colours, linear (Composition::colour's, sim/src/patch/geology.rs).
const COL_QUARTZ: vec3<f32> = vec3<f32>(0.859, 0.813, 0.680);
const COL_FELDSPAR: vec3<f32> = vec3<f32>(0.766, 0.524, 0.421);
const COL_CLAY: vec3<f32> = vec3<f32>(0.311, 0.276, 0.219);
const COL_CARBONATE: vec3<f32> = vec3<f32>(0.766, 0.723, 0.612);
const COL_MAFIC: vec3<f32> = vec3<f32>(0.021, 0.021, 0.023);
const COL_EVAPORITE: vec3<f32> = vec3<f32>(0.924, 0.924, 0.891);

// The ground's colour detail: a factor on the vertex colour, about 1 on
// average, so the far view keeps the sim's colour (the albedo the climate
// uses) and zooming in reveals what it is made of.
// a: quartz, feldspar, clay, carbonate; b: mafic, evaporite, fe, ox;
// c: corg, cover, wetness, grain. `wind` is along the surface (m/s).
fn ground_detail(up: vec3<f32>, footprint: f32, a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, d: vec4<f32>, wind: vec3<f32>) -> vec3<f32> {
    // Written with scalars, not arrays: a dynamically indexed array lands in
    // slow scratch memory on most GPUs, and per-layer branches then skip
    // whatever the pixel doesn't need (most cells have two or three
    // minerals worth drawing).
    // Bands (cycles per radius; 6371 km / f): regional 60 (~100 km),
    // local 600 (~10 km), near 6000 (~1 km), close 30000 (~200 m).
    let b_reg = band(60.0, footprint);
    if (b_reg <= 0.0) {
        return vec3<f32>(1.0);
    }
    let seed = vec3<f32>(g.params.w + 5.3);
    let b_loc = band(600.0, footprint);
    let b_near = band(6000.0, footprint);
    let b_close = band(30000.0, footprint);
    let b_poly = band(60000.0, footprint);
    let dry = 1.0 - c.z;
    // Cracks and salt polygons form on flat, dry, fine ground: not on
    // mountain belts (ridge) or rubble (grain).
    let flat = (1.0 - d.x) * (1.0 - smoothstep(0.4, 0.8, c.w));
    let fq = a.x;
    let ff = a.y;
    let fc = a.z;
    let fk = a.w;
    let fm = b.x;
    let fe = b.y;

    // Each layer's pattern height, roughly −1 … 1, zero-mean.
    var hq = 0.0;
    var hf = 0.0;
    var hc = 0.0;
    var hk = 0.0;
    var hm = 0.0;
    var he = 0.0;
    // Quartz: dune grain and ripples across the wind (squashed along it).
    if (fq > 0.05 && b_loc > 0.0) {
        // Where it is windy and dry the crests line up across the wind
        // (wave trains, `crests`); the grain noise bends them. Calm or
        // damp sand keeps the plain grain.
        let wl = length(wind);
        let wd = select(vec3<f32>(1.0, 0.0, 0.0), wind / max(wl, 1e-4), wl > 0.5);
        let aligned = smoothstep(0.5, 6.0, wl) * dry;
        let n_loc = gnoise(up * 600.0 * GN_FREQ + seed).x * GN_GAIN;
        var r_loc = 0.0;
        if (aligned > 0.01) {
            r_loc = crests(up, wd, 1.0 / 400.0, 4.0 * n_loc, 0);
        }
        hq = b_loc * mix(n_loc, 0.8 * r_loc + 0.3 * n_loc, aligned) * 1.6;
        if (b_near > 0.0) {
            let n_near = gnoise(up * 6000.0 * GN_FREQ + seed).x * GN_GAIN;
            var r_near = 0.0;
            if (aligned > 0.01) {
                r_near = crests(up, wd, 1.0 / 4000.0, 4.0 * n_near, 1);
            }
            hq += b_near * mix(n_near, 0.8 * r_near + 0.3 * n_near, aligned);
        }
    }
    // Feldspar: a fine speckle (joints are too fine to draw).
    if (ff > 0.05 && b_near > 0.0) {
        hf = b_near * gnoise(up * 7000.0 * GN_FREQ + seed).x * GN_GAIN * 0.6;
    }
    // Clay: soft swells; giant polygonal cracks up close where it is dry
    // and flat (cellular noise, ~100 m cells).
    if (fc > 0.05) {
        hc = gnoise(up * 200.0 * GN_FREQ + seed).x * GN_GAIN * 1.5;
        if (b_poly > 0.0 && flat * dry > 0.2) {
            let w = worley8(up * 60000.0 + seed);
            let cracks = 1.0 - smoothstep(0.0, 0.06, w.y - w.x);
            hc -= b_poly * dry * flat * (cracks - 0.08) * 1.2;
        }
    }
    // Carbonate: ridged pale pavement; karst dolines up close (~1 km cells).
    if (fk > 0.05 && b_loc > 0.0) {
        let n = gnoise(up * 400.0 * GN_FREQ + seed).x * GN_GAIN;
        hk = b_loc * (0.6 - 2.0 * abs(n)) * 0.8;
        if (b_near > 0.0) {
            let pits = 1.0 - smoothstep(0.0, 0.35, worley8(up * 6000.0 + seed).x);
            hk -= b_near * (pits - 0.1) * 1.2;
        }
    }
    // Mafic: flow lobes, a domain-warped ridged field.
    if (fm > 0.05) {
        let warp = gnoise(up * 90.0 * GN_FREQ + seed).yzw * 0.004;
        let n1 = gnoise((up + warp) * 150.0 * GN_FREQ + seed).x * GN_GAIN;
        hm = 0.55 - 2.0 * abs(n1);
        if (b_loc > 0.0) {
            let n2 = gnoise((up + warp) * 1200.0 * GN_FREQ + seed).x * GN_GAIN;
            hm += b_loc * 0.5 * (0.55 - 2.0 * abs(n2));
        }
    }
    // Evaporite: a bright crust with polygon rims up close.
    if (fe > 0.05 && b_loc > 0.0) {
        he = b_loc * gnoise(up * 700.0 * GN_FREQ + seed).x * GN_GAIN;
        if (b_poly > 0.0 && flat > 0.2) {
            let w = worley8(up * 60000.0 + seed + vec3<f32>(3.7));
            let rims = 1.0 - smoothstep(0.0, 0.07, w.y - w.x);
            he += b_poly * flat * (rims - 0.1) * 1.5;
        }
    }

    // Height blend: where a layer's pattern stands high it wins, so sand
    // fills the hollows between basalt lobes and salt crusts the low
    // ground, with crisp edges instead of a muddy cross-fade.
    let sq = select(-10.0, fq + 0.25 * hq, fq > 0.05);
    let sf = select(-10.0, ff + 0.25 * hf, ff > 0.05);
    let sc = select(-10.0, fc + 0.25 * hc, fc > 0.05);
    let sk = select(-10.0, fk + 0.25 * hk, fk > 0.05);
    let sm = select(-10.0, fm + 0.25 * hm, fm > 0.05);
    let se = select(-10.0, fe + 0.25 * he, fe > 0.05);
    let top = max(max(max(sq, sf), max(sc, sk)), max(sm, se));
    if (top < -5.0) {
        return vec3<f32>(1.0);
    }
    let wq = max(sq - top + 0.3, 0.0);
    let wf = max(sf - top + 0.3, 0.0);
    let wc = max(sc - top + 0.3, 0.0);
    let wk = max(sk - top + 0.3, 0.0);
    let wm = max(sm - top + 0.3, 0.0);
    let we = max(se - top + 0.3, 0.0);
    let wsum = wq + wf + wc + wk + wm + we;
    let blended = (wq * COL_QUARTZ * (1.0 + 0.12 * hq) + wf * COL_FELDSPAR * (1.0 + 0.15 * hf)
        + wc * COL_CLAY * (1.0 + 0.12 * hc) + wk * COL_CARBONATE * (1.0 + 0.15 * hk)
        + wm * COL_MAFIC * (1.0 + 0.35 * hm) + we * COL_EVAPORITE * (1.0 + 0.15 * he)) / max(wsum, 1e-4);
    let fsum = fq + ff + fc + fk + fm + fe;
    let mean = max((fq * COL_QUARTZ + ff * COL_FELDSPAR + fc * COL_CLAY + fk * COL_CARBONATE
        + fm * COL_MAFIC + fe * COL_EVAPORITE) / max(fsum, 1e-4), vec3<f32>(0.01));
    // Relative to the cell's mean mineral colour, which the vertex colour
    // already carries (with its iron, carbon and soil): only the detail.
    // Clamp extremes (a black lobe in a pale cell) to a plausible range.
    var detail = clamp(blended / mean, vec3<f32>(0.35), vec3<f32>(1.7));

    // Iron tint in broad bands and patches: ochre to rust, zero-mean.
    let fe_ox = b.z * b.w;
    if (fe_ox > 0.02) {
        let n = gnoise(up * 12.0 * GN_FREQ + seed).x * GN_GAIN * 1.3;
        detail *= mix(vec3<f32>(1.0), vec3<f32>(1.25, 0.88, 0.72), clamp(fe_ox * 0.8 * n, -0.6, 0.6));
    }
    // Organic carbon darkens along the clay's swells.
    detail *= 1.0 - 0.3 * c.x * hc;
    // Coarse grain: scree clasts and a gravel lag, up close.
    if (b_close > 0.0 && c.w > 0.3) {
        let clasts = gnoise(up * 30000.0 * GN_FREQ + seed).x * GN_GAIN;
        detail *= 1.0 + b_close * 0.25 * (c.w - 0.3) * clasts;
    }
    // Stronger close up, where it carries the view (close_up).
    detail = clamp(vec3<f32>(1.0) + (detail - vec3<f32>(1.0)) * (1.0 + 0.8 * close_up(footprint)), vec3<f32>(0.3), vec3<f32>(1.8));
    return mix(vec3<f32>(1.0), detail, b_reg);
}

// Coastline noise (value noise; see fbm_v): domain-warped (so it curls into bays and headlands
// rather than wobbling) with a slow amplitude falloff (rough at every
// scale). Roughly −1 … 1.
fn coast_fbm(p: vec3<f32>, footprint: f32) -> f32 {
    let fw = max(footprint, 0.004);
    let q = p + 0.016 * vec3<f32>(
        fbm_v(p, 14.0, fw),
        fbm_v(p + vec3<f32>(5.2, 1.3, 2.8), 14.0, fw),
        fbm_v(p + vec3<f32>(1.7, 9.2, 3.1), 14.0, fw));
    var sum = 0.0;
    var amp = 0.45;
    var freq = 22.0;
    let limit = 0.35 / max(footprint, 1e-7);
    for (var i = 0; i < 16; i = i + 1) {
        let fade = clamp(2.0 - freq / limit, 0.0, 1.0);
        if (fade <= 0.0) {
            break;
        }
        let n = vnoise(q * freq + vec3<f32>(f32(i) * 23.17 + g.params.w + 3.0));
        sum += amp * fade * (n * 2.0 - 1.0);
        amp *= 0.6;
        freq *= 2.07;
    }
    return sum;
}

// ------------------------------------------------------- player effects

// Strikes, plumes and the brush ring (app/src/interact.rs), drawn as light
// on top of the shaded surface, day or night; the brightest parts exceed 1
// and bloom. Distances are chords on the unit sphere (≈ angles here).
//
// A strike: a glow under the falling bolide, then a flash, a shockwave
// ring racing out over the ejecta blanket, a dust pall that fades, and melt
// cooling in the crater, cracked by noise into crust and lava.
// A plume: rings of heat welling outward from the spot, fading over ~14 s.
fn player_effects(rgb_in: vec3<f32>, up: vec3<f32>, footprint: f32) -> vec3<f32> {
    var rgb = rgb_in;
    for (var i = 0; i < 8; i = i + 1) {
        let e = g.impacts[i];
        let age = e.w;
        if (age < -1.0 || age > 14.0) {
            continue;
        }
        let info = g.impact_info[i];
        let r = max(info.x, 1e-4);
        let dist = length(up - normalize(e.xyz));
        let x = dist / r;
        if (x > 12.0) {
            continue;
        }
        if (info.z > 0.5) {
            // Plume: heat welling up in outward-moving rings.
            let on = smoothstep(0.0, 1.5, age) * (1.0 - smoothstep(6.0, 14.0, age));
            let reach = 0.4 + 0.6 * smoothstep(0.0, 4.0, age);
            let body = exp(-x * x / (reach * reach) * 2.0);
            let rings = 0.55 + 0.45 * sin(age * 3.0 - x * 9.0);
            let heat = body * rings * on;
            rgb += (vec3<f32>(1.0, 0.25, 0.04) * heat + vec3<f32>(1.0, 0.7, 0.3) * heat * heat * heat) * 2.2;
            continue;
        }
        let hot = select(vec3<f32>(1.0, 0.85, 0.6), vec3<f32>(0.7, 0.85, 1.0), info.y > 0.5);
        if (age < 0.0) {
            // The bolide's light on the ground as it comes in.
            let near = 1.0 + age; // 0 → 1 over the fall
            rgb += hot * near * near * 0.8 * exp(-x * x * 0.3);
            continue;
        }
        // Flash: blinding, then gone in about a second.
        let flash = exp(-age * 3.0) * exp(-x * x * 0.4);
        rgb += hot * flash * 8.0;
        // Shockwave: a bright front racing out, widening and fading.
        let front = 1.0 + 5.0 * sqrt(age);
        let width = 0.25 + 0.35 * age;
        let ring = exp(-pow((x - front) / width, 2.0)) * exp(-age * 0.9);
        rgb += vec3<f32>(1.0, 0.9, 0.75) * ring * 1.6;
        // Dust pall behind the front, settling over ~10 s; the ejecta
        // blanket (out to three radii) darkest.
        let pall = (1.0 - smoothstep(front - width, front, x)) * exp(-age / 6.0);
        let blanket = (1.0 - smoothstep(1.0, 3.0, x)) * exp(-age / 9.0);
        rgb *= 1.0 - 0.45 * max(pall * 0.6, blanket);
        // Melt sheet in the crater: crusting over as it cools.
        if (x < 1.1) {
            let q = up * 900.0;
            let cracks = 0.6 * vnoise(q) + 0.4 * vnoise(q * 2.3 + vec3<f32>(3.1));
            let cool = exp(-age / 4.0);
            let fill = 1.0 - smoothstep(0.85, 1.1, x);
            let melt = fill * smoothstep(0.85 - 0.6 * cool, 1.0 - 0.3 * cool, cracks + 0.25 * cool);
            rgb += (vec3<f32>(1.0, 0.28, 0.04) * melt + vec3<f32>(1.0, 0.75, 0.4) * melt * cool) * 3.0 * (0.3 + 0.7 * cool);
        }
    }
    // Brush ring: white idle, warm when raising, blue when lowering.
    let c = g.cursor;
    if (c.w > 0.0 && g.cursor_params.x > 0.0) {
        let dist = length(up - c.xyz);
        let w = max(footprint * 1.5, c.w * 0.015);
        let ring = exp(-pow((dist - c.w) / w, 2.0));
        let mode = g.cursor_params.y;
        var tint = select(select(vec3<f32>(0.9, 0.95, 1.0), vec3<f32>(1.0, 0.75, 0.3), mode > 0.5), vec3<f32>(0.3, 0.6, 1.0), mode < -0.5);
        // Life tools: red to cull, green to carry, orange to set alight
        // (cursor_params.w).
        let kind = g.cursor_params.w;
        if (kind > 0.5 && kind < 1.5) {
            tint = vec3<f32>(1.0, 0.25, 0.2);
        } else if (kind > 1.5 && kind < 2.5) {
            tint = vec3<f32>(0.4, 1.0, 0.45);
        } else if (kind > 2.5) {
            tint = vec3<f32>(1.0, 0.55, 0.1);
        }
        // A soft pulse fills the brush while it works.
        let inside = (1.0 - smoothstep(0.0, c.w, dist)) * abs(mode) * (0.08 + 0.05 * sin(g.cursor_params.z * 8.0));
        rgb = mix(rgb, tint, clamp((ring * 0.7 + inside) * g.cursor_params.x, 0.0, 1.0));
    }
    return rgb;
}

// ------------------------------------------------------------ shading

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.world_position.xyz;
    let up = normalize(in.sphere_up);
    // The focus patch draws its own ground here (patchview.rs). Its frame
    // matches sim::mesh::tangent_frame: east = z × centre in simulation
    // axes, which is Y × centre in Bevy's.
    if (g.focus.w > 0.0) {
        let c = normalize(g.focus.xyz);
        let pe = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), c));
        let pn = cross(c, pe);
        let along = dot(up, c);
        if (along > 0.0 && abs(dot(up, pe)) / along < g.focus.w && abs(dot(up, pn)) / along < g.focus.w) {
            discard;
        }
    }
    // The near-field terrain draws its own ground here (nearfield.rs), in
    // a square on its anchor's frame.
    if (g.near.w > 0.0) {
        let c = normalize(g.near.xyz);
        let pe = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), c));
        let pn = cross(c, pe);
        let along = dot(up, c);
        let q = vec2<f32>(dot(up, pe), dot(up, pn)) / max(along, 1e-6) - g.near_box.xy;
        if (along > 0.0 && abs(q.x) < g.near_box.z && abs(q.y) < g.near_box.z) {
            discard;
        }
    }
    let n0 = normalize(in.world_normal);
    let v = normalize(g.camera.xyz - p);
    let footprint = length(fwidth(p));
    let map = g.relief.y;
    // The sun, except on the flat map without day and night: there, light
    // from the north-west at every point, like a shaded relief map.
    let east = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), up) + vec3<f32>(1e-5, 0.0, 0.0));
    let north = cross(up, east);
    let map_sun = normalize(up * 1.2 - east * 0.6 + north * 0.6);
    let s = normalize(mix(normalize(g.sun.xyz), map_sun, map * (1.0 - g.detail.z)));
    let terrain = g.params.x > 0.5;

    // Height code with fractal coastlines. The noise is scaled by the local
    // slope of the height code (per cell), so the shore moves about the same
    // distance whether it is a cliff or a flat delta: steep coasts no longer
    // trace the cells, and flat shelves don't break into specks.
    let hc0 = in.color.a;
    let coast_noise = coast_fbm(up, footprint);
    let slope = length(fwidth(hc0)) / max(length(fwidth(up)), 1e-7) * g.detail.x;
    let coast_amp = clamp(slope * 2.4, 0.003, 0.6);
    let hc = hc0 + select(0.0, coast_amp * coast_noise, terrain);
    let land = hc > 0.5;
    let height = clamp((hc - 0.5) * 2.0, 0.0, 1.0); // 0 coast … 1 at 6 km

    var base = in.color.rgb;
    var n = n0;
    var spec = 0.0;
    // Lighting inputs set below (brdf.wgsl): land roughness (perceptual,
    // ≥ 0.5: the owner's low sheen), unresolved bump variance, cavity
    // (darkens the sky light in hollows), opposition surge strength, and
    // where faint glints may show (snow, mica in schist).
    var rough_l = 0.85;
    var extra_a2 = 0.0;
    var cavity = 1.0;
    var surge = 0.0;
    var glint = 0.0;
    // Coast type near the shore (simulation): sand, rock, mud and silt, ice.
    let sand = in.coast_a.x;
    let rock = in.coast_a.y;
    let mud = in.coast_b.x;
    let shore_ice = max(in.coast_b.y, 0.0);
    let glow_raw = clamp(-in.coast_b.y, 0.0, 1.0);

    if (land) {
        // Ridged relief, rougher with height; bump the normal by its
        // gradient along two tangents (analytic, from the same fbm call).
        // Flat on the map with its relief off (relief.z, Shift+M).
        // On the near field (near.w < 0) real geometry carries the relief,
        // so the pixel bump keeps only a share of its strength there (more
        // than before, now that close-up relief stays exaggerated and the
        // low sun wants the fine shading).
        let rough = (0.25 + 1.75 * height + 1.5 * rock + 0.6 * in.ground_d.y) * g.params.y * mix(1.0, g.relief.z, g.relief.y) * select(1.0, 0.7, g.near.w < 0.0);
        let t1 = normalize(cross(up, vec3<f32>(0.0, 1.0, 0.0) + up * 0.001));
        let t2 = cross(up, t1);
        // The terrain recipe (word D): ridge, rockiness, age, erosion.
        // Mountains stay ridged by height too, where the sim says so.
        let rec = in.ground_d;
        let r = clamp(max(rec.x, mix(0.35, 0.85, height)), 0.0, 1.0);
        let hd = fbm_recipe(up, 60.0, footprint, r, rec.y, rec.z, rec.w);
        let h0 = hd.x;
        let grad = vec2<f32>(dot(hd.yzw, t1), dot(hd.yzw, t2));
        // Gradient in units of the planet radius; scale to a visible bump.
        let slope_vec = (t1 * grad.x + t2 * grad.y) * rough * 0.004;
        n = normalize(n0 - slope_vec);
        // Steep by the bump, and close up also by the ground's own slope
        // (near-field and patch relief carry it there): rock shows on the
        // faces the low sun picks out. Sine of the slope; ~30° is bare.
        let geo = length(n0 - up * dot(n0, up));
        let steep = clamp(max(length(slope_vec) * 2.5, geo * 1.5 * close_up(footprint)), 0.0, 1.0);
        // Hollows of the relief catch less sky.
        cavity = clamp(0.85 + 0.35 * h0, 0.6, 1.0);
        // Relief finer than the pixel widens the highlight (Toksvig).
        extra_a2 = 0.15 * clamp(rough, 0.0, 2.0) * (1.0 - band(6000.0, footprint));

        if (terrain) {
            // The shore fringe (within ~70 m of sea level) takes the coast
            // type: sand on beaches and dunes, dark rock on cliffs, silt on
            // deltas and tidal flats, white on ice coasts. Elsewhere, and on
            // shores the sim calls none of these, plain lowland.
            let near = 1.0 - smoothstep(0.5, 0.506, hc);
            let total = sand + rock + mud + shore_ice;
            if (total > 0.05) {
                let c = (sand * vec3<f32>(0.52, 0.44, 0.27) + rock * vec3<f32>(0.10, 0.09, 0.085)
                    + mud * vec3<f32>(0.17, 0.14, 0.08) + shore_ice * vec3<f32>(0.80, 0.84, 0.90)) / total;
                base = mix(base, c, near * min(total, 1.0));
            } else if (hc0 <= 0.5) {
                base = vec3<f32>(0.24, 0.22, 0.14);
            }
            // What the ground is made of, where it is bare (plants own
            // the colour where they cover it).
            let wind_s = east * (in.climate.x - 0.5) * 50.0 + north * (in.climate.y - 0.5) * 50.0;
            let bare = 1.0 - 0.8 * clamp(in.life.x, 0.0, 1.0);
            let ground = ground_detail(up, footprint, in.ground_a, in.ground_b, in.ground_c, in.ground_d, wind_s);
            base *= mix(vec3<f32>(1.0), ground, bare * g.params.z);
            // Mottled vegetation and soil. Forest canopy is a finer, deeper
            // texture: crowns and the shade between them.
            let mottle = fbm(up, 180.0, footprint, 0.0);
            base *= 1.0 + g.params.z * (0.35 - 0.2 * bare) * (1.0 + 0.5 * close_up(footprint)) * mottle;
            let canopy = in.life.y * in.life.x;
            let crowns = fbm(up, 1400.0, footprint, 0.6);
            base *= 1.0 + g.params.z * canopy * (0.45 * crowns - 0.12);
            // Rock on steep ground: the cell's own rock, darker and less
            // weathered than its soil (dark basalt, pale limestone), not a
            // fixed grey.
            let mafic = in.ground_b.x;
            let crag = mix(in.color.rgb * 0.55, vec3<f32>(0.04, 0.04, 0.045), mafic * 0.7) + vec3<f32>(0.03);
            base = mix(base, crag, smoothstep(0.25, 0.75, steep) * 0.8);
            // Patchy snow on high ground, more on gentle slopes.
            let snow_line = 0.62 + 0.08 * fbm(up, 90.0, footprint, 0.0);
            let snow = smoothstep(snow_line, snow_line + 0.05, height + 0.04 * h0) * (1.0 - 0.6 * steep);
            base = mix(base, vec3<f32>(0.85, 0.87, 0.9), snow);

            // Roughness by what the ground is made of (§3 table): sand
            // 0.9, feldspar 0.75, clay 0.85, limestone 0.65, basalt 0.7,
            // salt 0.7; wet ground smoother, coarse ground rougher, plants
            // matte. Never below 0.5 (low sheen).
            let ga = in.ground_a;
            let gb = in.ground_b;
            let gc = in.ground_c;
            let fs = ga.x + ga.y + ga.z + ga.w + gb.x + gb.y;
            let mr = select(0.85, (0.9 * ga.x + 0.75 * ga.y + 0.85 * ga.z + 0.65 * ga.w + 0.7 * gb.x + 0.7 * gb.y) / max(fs, 1e-3), fs > 0.1);
            rough_l = mix(mr - 0.15 * gc.z + 0.1 * gc.w, 0.9, clamp(in.life.x, 0.0, 1.0));
            rough_l = max(mix(rough_l, 0.55, snow), 0.5);
            // Dry, loose regolith shows the opposition surge.
            surge = gc.y * (1.0 - gc.z) * (1.0 - snow) * bare;
            // Glints: snow crystals, and mica in schist (mountain belts on
            // bare rock).
            glint = max(snow, in.ground_d.x * in.ground_d.y * (1.0 - gc.y));
        }
    } else {
        if (terrain) {
            // The ocean is painted here from depth, so coastal cells (which
            // carry their land neighbours' colour) don't smear. Sea ice
            // keeps the simulation's colour.
            // Warp depth with noise too, so shelf edges don't trace the
            // simulation's cell outlines.
            let warp = fbm(up, 9.0, footprint, 0.0) * 0.06 + coast_noise * 0.02;
            let depth_m = clamp((0.5 - hc - warp) * 12000.0, 0.0, 6000.0);
            let shallow = vec3<f32>(0.035, 0.15, 0.32);
            let mid = vec3<f32>(0.017, 0.080, 0.262);
            let deep = vec3<f32>(0.004, 0.011, 0.061);
            var sea = mix(shallow, mid, smoothstep(0.0, 1000.0, depth_m));
            sea = mix(sea, deep, smoothstep(1000.0, 6000.0, depth_m));
            // Shallows hugging the coast: turquoise over sand, brown silt
            // plumes off deltas and tidal flats, pale under ice coasts.
            let hug = 1.0 - smoothstep(0.0, 80.0, depth_m);
            sea = mix(sea, vec3<f32>(0.04, 0.20, 0.26), hug * 0.6 * (0.3 + 0.7 * sand));
            let plume = (1.0 - smoothstep(0.0, 300.0, depth_m)) * mud;
            sea = mix(sea, vec3<f32>(0.10, 0.08, 0.04), plume * 0.6);
            sea = mix(sea, vec3<f32>(0.55, 0.62, 0.70), hug * shore_ice * 0.7);
            // Plankton blooms turn productive water green-teal, in swirls
            // that follow the currents' eddies rather than cell outlines.
            let swirl = 0.6 + 0.4 * fbm(up + 0.02 * vec3<f32>(fbm(up, 40.0, footprint, 0.0)), 70.0, footprint, 0.0);
            let bloom = in.life.z * swirl * (1.0 - 0.5 * smoothstep(1000.0, 5000.0, depth_m));
            sea = mix(sea, vec3<f32>(0.05, 0.22, 0.20), clamp(bloom, 0.0, 1.0) * 0.55);
            // Ice is bright *and* white; desert sand dilated from the coast
            // is bright but warm, so test both.
            let c = in.color.rgb;
            let white = min(c.r, min(c.g, c.b)) / max(max(c.r, max(c.g, c.b)), 1e-4);
            let ice = smoothstep(0.35, 0.6, dot(c, vec3<f32>(0.2126, 0.7152, 0.0722))) * smoothstep(0.7, 0.85, white);
            base = mix(sea, in.color.rgb, ice);
        }
        // Waves: trains of crests lying across the simulation's wind,
        // each octave shown only where its wavelength spans several
        // pixels. What the pixel can't resolve becomes roughness that
        // widens the glint.
        let wind = east * (in.climate.x - 0.5) * 50.0 + north * (in.climate.y - 0.5) * 50.0;
        let speed = length(wind);
        let dir = select(east, wind / max(speed, 1e-3), speed > 0.3);
        let waves = wind_waves(up, dir, speed, footprint, globals.time);
        let rough = 1.0 - waves.resolved;
        n = normalize(n0 - waves.slope);
        let fres = 0.02 + 0.98 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
        // Calm water: a tight bright glint; from afar: a broad, dimmer
        // patch, like sunglint in photos from orbit. GGX (brdf.wgsl) with
        // F0 0.02; waves too small for the pixel widen the lobe.
        let choppy = rough * clamp(speed / 10.0, 0.15, 1.0);
        let rough_w = mix(0.18, 0.5, choppy);
        let sea_state = clamp(0.25 + speed / 12.0, 0.25, 2.0);
        spec = 0.25 * brdf_specular(n, v, s, rough_w, 0.02, 0.02 * rough * sea_state) + fres * 0.12 * max(dot(up, s), 0.0);
        // Whitecaps in strong wind: up close, foam breaking on the crests
        // and trailing downwind in streaks (static noise smeared along
        // the wind, three taps; the crests carry the motion); from afar,
        // a paler sea.
        let gale = smoothstep(9.0, 18.0, speed);
        if (gale > 0.0) {
            let fq = up * 2600.0;
            let streak = (vnoise(fq - dir * 1.6) + vnoise(fq) + vnoise(fq + dir * 1.6)) / 3.0;
            let on_crest = smoothstep(0.15, 0.8, waves.crest);
            let foam = smoothstep(0.5, 0.68, streak) * on_crest;
            let near = smoothstep(2.0, 6.0, 1.0 / max(2600.0 * footprint, 1e-6));
            base = mix(base, vec3<f32>(0.75, 0.78, 0.8), gale * mix(0.06, 0.6 * foam, near));
        }
        // The sky reflected at grazing angles, by day.
        base += fres * vec3<f32>(0.06, 0.12, 0.22) * smoothstep(-0.05, 0.3, dot(up, s));
    }

    // A degenerate normal (NaN or zero, e.g. at the near field's edge) used
    // to vanish in max(n·l, 0); the BRDF would carry it into a black pixel.
    let nn = dot(n, n);
    if (!(nn > 0.25 && nn < 4.0)) {
        n = up;
    }
    let ndl = max(dot(n, s), 0.0);
    // Soften the terminator a little: light wraps where the air scatters.
    // It applies to diffuse and specular alike.
    let wrap = clamp((dot(up, s) + 0.08) / 1.08, 0.0, 1.0);
    let day = smoothstep(0.0, 0.15, wrap);
    var diffuse = ndl;
    if (land && terrain) {
        // Rough ground: Burley diffuse (flatter under a high sun, no
        // plastic look) and the opposition surge. Not on the flat map,
        // where the view angle means nothing.
        // Bump normals can face away from a grazing view at the horizon;
        // keep n·v off zero there so the retro-reflection can't blow up.
        let ndv = max(dot(n, v), 0.2);
        let ldh = max(dot(s, normalize(s + v)), 0.0);
        let burley = mix(1.0, brdf_burley(ndl, ndv, ldh, rough_l), 0.6);
        let rough_diffuse = burley * brdf_opposition(v, s, surge);
        diffuse = ndl * mix(rough_diffuse, 1.0, map);
        // A faint dielectric sheen (F0 0.04).
        spec = brdf_specular(n, v, s, rough_l, 0.04, extra_a2);
        // Glints: rare, faint, fixed per ~100 m cell (never per frame, so
        // they can't flicker), and only where that cell is near the pixel.
        if (glint > 0.0) {
            let cell = vec3<i32>(floor(up * 63710.0));
            let hsh = hash(cell);
            let near = band(63710.0, footprint);
            if (hsh > 0.996 && near > 0.0) {
                let jitter = normalize(n + 0.25 * (vec3<f32>(hash(cell + vec3<i32>(1, 0, 0)), hash(cell + vec3<i32>(0, 1, 0)), hash(cell + vec3<i32>(0, 0, 1))) - 0.5));
                spec += glint * near * 0.4 * pow(max(dot(jitter, normalize(s + v)), 0.0), 400.0);
            }
        }
    }
    // Ambient: hemisphere sky and ground bounce (at least the old flat
    // ambient where facing up), plus a little daytime skylight that the
    // relief's hollows shade.
    let sky_fill = g.sun.w * 0.03 * smoothstep(-0.1, 0.3, dot(up, s)) * cavity * (0.5 + 0.5 * dot(n, up));
    let ambient = brdf_hemisphere(n, up, base, g.camera.w) + sky_fill * vec3<f32>(0.85, 0.92, 1.05) * select(0.0, 1.0, land);
    let light = ambient + vec3<f32>(g.sun.w * diffuse * day);
    // Never NaN or runaway at grazing angles (a black or white speck).
    spec = select(clamp(spec, 0.0, 8.0), 0.0, spec != spec);
    // No sun glint on the flat map: the view angle means nothing there.
    var rgb = base * light + vec3<f32>(1.0, 0.95, 0.85) * spec * (1.0 - map) * g.sun.w * day;

    // Volcanic glow on the night side: arc volcanoes, hotspots, flood
    // basalts and fresh impact melt. Noise breaks cell-shaped patches into
    // lava fields and vents, thresholded harder where the glow is weak;
    // values above 1 feed bloom. Lit mode has no night side: skip it.
    if (glow_raw > 0.0 && g.detail.z > 0.5) {
        let night = (1.0 - smoothstep(-0.12, 0.04, dot(up, s))) * g.detail.z;
        let q = up * 180.0;
        let field = 0.65 * vnoise(q) + 0.35 * vnoise(q * 2.7 + vec3<f32>(5.2));
        let gl = glow_raw * smoothstep(0.75 - 0.4 * glow_raw, 0.95 - 0.3 * glow_raw, field);
        let lava = vec3<f32>(1.0, 0.30, 0.05) * gl + vec3<f32>(1.0, 0.75, 0.4) * gl * gl * gl;
        rgb += lava * g.detail.y * night;
    }

    // Lights of tool users on the night side: warm points clustered into
    // settlements, densest where they are most numerous.
    let lights = in.life.w;
    if (land && lights > 0.01 && g.detail.z > 0.5) {
        let night = (1.0 - smoothstep(-0.15, 0.02, dot(up, s))) * g.detail.z;
        let q = up * 900.0;
        let towns = 0.6 * vnoise(q) + 0.4 * vnoise(q * 3.1 + vec3<f32>(9.7));
        let lit = lights * smoothstep(0.85 - 0.35 * lights, 1.0 - 0.3 * lights, towns);
        rgb += vec3<f32>(1.0, 0.72, 0.38) * lit * 1.6 * night;
    }
    // Wildfires on the night side: thin fire fronts drifting downwind.
    if (land && in.fire > 0.01 && g.detail.z > 0.5) {
        let night = (1.0 - smoothstep(-0.15, 0.02, dot(up, s))) * g.detail.z;
        rgb += wildfire(in.fire, in.climate, up, east, north, footprint) * g.detail.y * night;
    }
    rgb = weather(rgb, in.climate, up, east, north, s, footprint);
    rgb = player_effects(rgb, up, footprint);
    // The focus patch's own copy (focus.w < 0: minus its half width): its
    // rim fades out over the near field drawn under it outside 0.86 of the
    // half width (patchview.rs HOLE), so the two cross-fade.
    var alpha = 1.0;
    if (g.focus.w < 0.0) {
        let c = normalize(g.focus.xyz);
        let pe = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), c));
        let pn = cross(c, pe);
        let along = max(dot(up, c), 1e-6);
        let e = max(abs(dot(up, pe)), abs(dot(up, pn))) / along / -g.focus.w;
        alpha = 1.0 - smoothstep(0.87, 0.99, e);
    }
    return vec4<f32>(rgb, alpha);
}

// Wildfire glow: curved lines of flame, the edges of burning patches, as
// seen from orbit at night. A slow mask picks which country is burning (more
// of it where `activity` is high); inside it, the fronts are a level line of
// a finer field that drifts downwind with the simulation's wind, so they
// advance steadily and never pulse or restart. Where a front is thinner
// than a pixel it widens and dims by the same factor, so from afar the
// burning country reads as a faint ember haze with the same total light.
fn wildfire(activity: f32, climate: vec4<f32>, up: vec3<f32>, east: vec3<f32>, north: vec3<f32>, footprint: f32) -> vec3<f32> {
    let wind = east * (climate.x - 0.5) + north * (climate.y - 0.5);
    // Downwind, about 0.02 field units (~0.5 km) a second: a front takes
    // about a minute to cross the gap to the next one.
    let drift = wind / max(length(wind), 0.02) * 0.02 * globals.time;
    // Burning country: patches a few hundred kilometres across, a small
    // share of the land even where fire is most at home.
    let mq = up * 22.0 + vec3<f32>(3.1, 7.4, 1.9);
    let mask_field = 0.7 * vnoise(mq) + 0.3 * vnoise(mq * 2.3 + vec3<f32>(4.4));
    let a = clamp(activity, 0.0, 1.0);
    let burning = smoothstep(0.9 - 0.25 * a, 0.97 - 0.2 * a, mask_field);
    if (burning <= 0.0) {
        return vec3<f32>(0.0);
    }
    // Fronts: where a ~25 km field crosses its middle, broken into arcs by
    // a second field (a fire line burns out in places).
    let freq = 250.0;
    let q = up * freq - drift;
    let f = 0.65 * vnoise(q) + 0.35 * vnoise(q * 2.1 + vec3<f32>(8.3));
    let arcs = smoothstep(0.45, 0.6, vnoise(up * 90.0 + vec3<f32>(2.7, 0.0, 5.1)));
    let thin = 0.012;
    let w = max(thin, footprint * freq * 0.6);
    let d = f - 0.5;
    let front = (1.0 - smoothstep(0.0, w, abs(d))) * (thin / w) * arcs;
    // A narrow band of embers just behind the line (the burnt side, d > 0).
    let embers = 0.18 * smoothstep(0.0, w, d) * (1.0 - smoothstep(w, w + 0.04, d)) * (thin / w) * arcs;
    // A gentle shimmer along the line, slow enough not to read as a beat.
    let shimmer = 0.75 + 0.25 * vnoise(up * 900.0 + vec3<f32>(0.0, 0.0, globals.time * 0.35));
    let heat = (front * shimmer + embers) * burning * (0.5 + 0.5 * a);
    return vec3<f32>(1.0, 0.32, 0.06) * heat * 1.2 + vec3<f32>(1.0, 0.8, 0.45) * heat * heat * heat * 0.8;
}

// Wind waves on open water: five octaves, each a bank of plane-wave trains
// along fixed world directions. Two simpler schemes fail on a sphere. A
// phase built from the local wind direction is flat, because that
// direction lies in the surface (dot(up, dir) = 0). Noise slid along the
// wind shears without bound wherever the wind turns, since the slide grows
// with time. So each train keeps a fixed direction and frequency, and the
// wind only sets how much of each shows: trains whose direction across the
// surface here is near the wind's get the weight (cos^2s spreading,
// about ±25° to half weight in light air, ±15° in strong wind,
// so crests run several wavelengths). The crests then lie across
// the wind and turn with it. Longer waves run faster (deep water, ω = √(gk);
// time is sped up like everything else on the globe).
// slope: the gradient of the sea surface (normal = up − slope);
// resolved: share of the slope the pixel can show (the rest is glint
// roughness); crest: height of the resolved waves, about −1 … 1.
// Option 3 (swell from distant storms) is in docs/sea-and-sky.md.
struct Waves {
    slope: vec3<f32>,
    resolved: f32,
    crest: f32,
}

// Enough trains that a narrow spread always finds some near the wind.
const WAVE_TRAINS: i32 = 48;
const DUNE_TRAINS: i32 = 16;

fn wind_waves(up: vec3<f32>, dir: vec3<f32>, speed: f32, footprint: f32, time: f32) -> Waves {
    var out: Waves;
    out.slope = vec3<f32>(0.0);
    out.resolved = 0.0;
    out.crest = 0.0;
    // Calm air, gentle seas; gales, steep ones.
    let sea_state = clamp(0.25 + speed / 12.0, 0.25, 2.0);
    let spread = mix(8.0, 20.0, smoothstep(2.0, 12.0, speed));
    let grow = smoothstep(3.0, 15.0, speed);
    var m = mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
    // Wavelength in planet radii; ω in rad/s for the longest octave.
    var wavelength = 1.0 / 500.0;
    var omega = 6.2832 * 0.35;
    var steep = 0.05 * sea_state;
    var total = 0.0;
    var crest_w = 0.0;
    for (var k = 0; k < 5; k = k + 1) {
        // Strong wind builds the long waves; light air leaves ripples.
        let build = mix(0.35 + 0.65 * grow, 1.0, f32(k) / 4.0);
        let amp = steep * build;
        total += amp;
        let fade = smoothstep(2.5, 6.0, wavelength / max(footprint, 1e-7));
        if (fade > 0.0) {
            let kw = 6.2832 / wavelength;
            // Crests bend gently: a slow phase warp shared by the
            // octave's trains (its gradient goes into the slope too).
            let wf = 0.08 / wavelength;
            let wn = gnoise(up * wf + vec3<f32>(f32(k) * 3.7, 1.3, 0.0));
            let warp = 2.0 * wn.x;
            let warp_g = 2.0 * wf * (wn.yzw - up * dot(wn.yzw, up));
            var acc = vec3<f32>(0.0);
            var h = 0.0;
            var wsq = 0.0;
            for (var j = 0; j < WAVE_TRAINS; j = j + 1) {
                // Directions on a golden spiral, rotated per octave.
                let z = 1.0 - (2.0 * f32(j) + 1.0) / f32(WAVE_TRAINS);
                let r = sqrt(1.0 - z * z);
                let a = 2.39996 * f32(j);
                let d = m * vec3<f32>(r * cos(a), z, r * sin(a));
                let t = d - up * dot(d, up);
                let len = length(t);
                // Trains nearly normal to the surface here would stretch
                // their crests: leave them out.
                let c = dot(t, dir) / max(len, 1e-4);
                let w = pow(0.5 + 0.5 * c, 2.0 * spread) * smoothstep(0.55, 0.85, len);
                if (w > 0.02) {
                    let ph = kw * dot(up, d) - omega * time + 6.2832 * hash(vec3<i32>(j, k, 77)) + warp;
                    acc += w * cos(ph) * (t + warp_g / kw);
                    h += w * sin(ph);
                    wsq += w * w;
                }
            }
            // Keep the sea's energy the same however many trains count.
            let norm = inverseSqrt(max(wsq, 1e-6));
            out.slope += acc * norm * amp * fade;
            out.crest += h * norm * build * fade;
            crest_w += build * fade;
            out.resolved += amp * fade;
        }
        wavelength /= 2.4;
        omega *= 1.549;
        steep *= 0.75;
        m = OCTAVE_ROT * m;
    }
    out.resolved = clamp(out.resolved / max(total, 1e-6), 0.0, 1.0);
    out.crest = out.crest / max(crest_w, 1e-6);
    return out;
}

// Still crests across `dir` (dune ripples): the same fixed-direction train
// bank as `wind_waves`, with no time term. A train counts whichever way it
// points along the wind (|cos θ|). `warp` (radians) bends the crests;
// `bank` picks a different rotation of the bank. About −1 … 1.
fn crests(up: vec3<f32>, dir: vec3<f32>, wavelength: f32, warp: f32, bank: i32) -> f32 {
    let kw = 6.2832 / wavelength;
    var m = OCTAVE_ROT;
    if (bank == 1) {
        m = transpose(OCTAVE_ROT);
    }
    var h = 0.0;
    var wsq = 0.0;
    for (var j = 0; j < DUNE_TRAINS; j = j + 1) {
        let z = 1.0 - (2.0 * f32(j) + 1.0) / f32(DUNE_TRAINS);
        let r = sqrt(1.0 - z * z);
        let a = 2.39996 * f32(j);
        let d = m * vec3<f32>(r * cos(a), z, r * sin(a));
        let t = d - up * dot(d, up);
        let len = length(t);
        let c = dot(t, dir) / max(len, 1e-4);
        let w = pow(abs(c), 8.0) * smoothstep(0.55, 0.85, len);
        if (w > 0.02) {
            h += w * sin(kw * dot(up, d) + 6.2832 * hash(vec3<i32>(j, bank, 91)) + warp);
            wsq += w * w;
        }
    }
    return h * inverseSqrt(max(wsq, 1e-6));
}

// Cloud field 0–1 at `q` on the sphere, for one generation of cloud
// (`seed` picks its pattern). The finer layers are smeared along the wind
// (`along`: the tap offset, radians, zero in calm air) into cloud streets
// and cirrus streaks. `detail` off drops the wisps (for the shadow).
fn cloud_field(q: vec3<f32>, seed: vec3<f32>, along: vec3<f32>, footprint: f32, detail: bool) -> f32 {
    // Domain warp curls the field into swirls and fronts.
    let warp = vec3<f32>(fbm(q + seed, 3.0, footprint, 0.0), fbm(q + seed + vec3<f32>(5.1), 3.0, footprint, 0.0), 0.0) * 0.08;
    let big = fbm(normalize(q + warp) + seed, 5.0, footprint, 0.0);
    let qf = normalize(q + warp * 1.7) + seed;
    // Two taps lose some contrast; 1.2 gives it back.
    let fine = 0.6 * (fbm(qf - along, 40.0, footprint, 0.0) + fbm(qf + along, 40.0, footprint, 0.0));
    var wisp = 0.0;
    if (detail) {
        let qw = normalize(q - warp * 2.3) + seed;
        wisp = 0.45 * (fbm(qw - along * 0.5, 160.0, footprint, 0.0) + fbm(qw, 160.0, footprint, 0.0) + fbm(qw + along * 0.5, 160.0, footprint, 0.0));
    }
    return clamp(0.5 + 0.5 * big + 0.3 * fine + 0.12 * wisp, 0.0, 1.0);
}

// Cumulus where the air is warm and wet: puffs on a jittered lattice, each
// with its own birth and lifetime, so they bubble up fast, melt away more
// slowly, and never in step. Like the cloud generations, two lattices half
// a cycle apart hand over, each carried by the wind only through its own
// cycle (so the drift stays bounded). Puffs gather in fields, not an
// even scatter. Only drawn where a lattice cell spans 10+ pixels, so a puff
// is never a speck, and edges stay at least a pixel soft.
fn cumulus(up: vec3<f32>, wind: vec3<f32>, climate: vec4<f32>, footprint: f32) -> f32 {
    let lattice = 260.0;
    let px = max(lattice * footprint, 1e-7);
    let near = smoothstep(10.0, 30.0, 1.0 / px);
    // Rain code 0.4 is about 0.1 m/yr, 0.7 about 0.8 m/yr; temperature
    // code 0.55 is about 4 °C, 0.8 about 24 °C.
    let convect = smoothstep(0.4, 0.7, climate.z) * smoothstep(0.55, 0.8, climate.w);
    if (near * convect <= 0.01) {
        return 0.0;
    }
    let period = 40.0;
    let tau = globals.time / period + vnoise(up * 1.5 + vec3<f32>(3.1));
    var best = 0.0;
    for (var i = 0; i < 2; i = i + 1) {
        let x = tau + 0.5 * f32(i);
        let ph = fract(x);
        let gen = i32(floor(x)) * 2 + i;
        let q = normalize(up - wind * CLOUD_DRIFT * period * (ph - 0.5)) * lattice;
        let cell = vec3<i32>(floor(q));
        let f = fract(q);
        // Cauliflower edges.
        let lumpy = 0.18 * (vnoise(q * 2.7 + vec3<f32>(f32(gen))) - 0.5);
        // Cumulus fields: patches of puffs with clear air between.
        let field = smoothstep(0.4, 0.7, vnoise(q * (30.0 / lattice) + vec3<f32>(f32(gen) * 1.7)));
        let side = vec3<i32>(select(vec3<f32>(0.0), vec3<f32>(-1.0), f < vec3<f32>(0.5)));
        for (var k = 0; k < 8; k = k + 1) {
            let o = side + vec3<i32>(k & 1, (k >> 1u) & 1, (k >> 2u) & 1);
            let hv = pcg3(bitcast<vec3<u32>>(cell + o + vec3<i32>(gen * 7919, gen * 31, 17)));
            let jitter = 0.25 + 0.5 * vec3<f32>(hv & vec3<u32>(0xffffu)) / 65535.0;
            let hb = vec3<f32>(hv >> vec3<u32>(16u)) / 65535.0;
            // Fewer puffs in marginal air; each lives within its cycle,
            // so none is cut off at a handover.
            let exists = fract(hb.x * 97.0) < (0.25 + 0.55 * convect) * field;
            let birth = 0.05 + 0.45 * hb.x;
            let life = 0.25 + 0.2 * hb.y;
            let age = (ph - birth) / life;
            if (exists && age > 0.0 && age < 1.0) {
                let size = 0.45 * sin(3.14159 * sqrt(age)) * (0.6 + 0.4 * hb.z);
                if (size > 0.03) {
                    let d = length(vec3<f32>(o) + jitter - f) + lumpy;
                    let soft = max(size * 0.65, px);
                    best = max(best, 1.0 - smoothstep(size - soft, size, d));
                }
            }
        }
    }
    return best * near * convect;
}

// How fast clouds drift: radians per second per m/s of wind. Sped up
// like the rest of the globe's motion (about 40× real).
const CLOUD_DRIFT: f32 = 6e-5;

// Clouds over the finished surface colour: cover from the climate's rain
// (wet belts and storm tracks cloudy, deserts clear), sunlit by day and
// dark by night, with a soft shadow on the ground. They thin out as the
// camera nears the ground.
//
// Clouds live in generations: each has its own pattern, drifts with the
// wind through its life (so wind shear stretches it) and fades as the
// next one forms, half a life later, so clouds keep forming and
// dissipating. The blend keeps the contrast steady (the sum of the two is
// renormalised), and each place runs its own clock, offset by a slow
// noise, so the globe never changes all at once: no beat.
fn weather(rgb_in: vec3<f32>, climate: vec4<f32>, up: vec3<f32>, east: vec3<f32>, north: vec3<f32>, s: vec3<f32>, footprint: f32) -> vec3<f32> {
    let altitude = length(g.camera.xyz) - 1.0;
    // CLOUDS_GONE, CLOUDS_FULL in camera.rs (the altimeter's cloud band).
    let fade = smoothstep(0.01, 0.12, altitude);
    let cover = clamp(1.05 * climate.z - 0.32, 0.0, 0.85) * fade;
    if (cover <= 0.01) {
        return rgb_in;
    }
    let wind = east * (climate.x - 0.5) * 50.0 + north * (climate.y - 0.5) * 50.0;
    let speed = length(wind);
    let wd = select(vec3<f32>(0.0), wind / max(speed, 1e-3), speed > 0.3);
    let along = wd * 0.012 * smoothstep(2.0, 15.0, speed);
    let day = smoothstep(-0.12, 0.2, dot(up, s));
    let toward = s - up * dot(s, up);
    let life = 90.0;
    let tau = globals.time / life + vnoise(up * 1.5);
    var acc = 0.0;
    var acc_s = 0.0;
    var wsq = 0.0;
    for (var i = 0; i < 2; i = i + 1) {
        let x = tau + 0.5 * f32(i);
        let ph = fract(x);
        let gen = i32(floor(x)) * 2 + i;
        // sin² and cos²: the two weights always sum to one.
        let sp = sin(3.14159 * ph);
        let w = sp * sp;
        let seed = 4.0 * vec3<f32>(hash(vec3<i32>(gen, 1, 9)), hash(vec3<i32>(gen, 2, 9)), hash(vec3<i32>(gen, 3, 9)));
        // Centred on mid-life, where it shows most.
        let q = normalize(up - wind * CLOUD_DRIFT * life * (ph - 0.5));
        acc += w * (cloud_field(q, seed, along, footprint, true) - 0.5);
        // Shadow: the field a little toward the sun, by day.
        if (day > 0.0) {
            acc_s += w * (cloud_field(normalize(q + toward * 0.006), seed, along, footprint, false) - 0.5);
        }
        wsq += w * w;
    }
    let norm = inverseSqrt(max(wsq, 1e-6));
    let field = 0.5 + acc * norm;
    let edge = 1.0 - cover;
    let cu = cumulus(up, wind, climate, footprint) * fade;
    let dens = max(smoothstep(edge - 0.18, edge + 0.32, field) * 0.82, cu * 0.85);

    let fs = 0.5 + acc_s * norm;
    let shade = max(smoothstep(edge - 0.18, edge + 0.32, fs), cu * 0.6) * 0.35 * day;
    var rgb = rgb_in * (1.0 - shade);

    // Sunlit tops, warm near the terminator; faint by night.
    let warm = smoothstep(0.0, 0.25, dot(up, s));
    // Cold clouds (ice crystals) a touch bluer and brighter.
    let cold = 1.0 - smoothstep(0.35, 0.55, climate.w);
    let tint = mix(vec3<f32>(1.0, 0.72, 0.5), mix(vec3<f32>(0.95, 0.95, 0.96), vec3<f32>(0.97, 0.99, 1.04), cold), warm);
    let lit = g.camera.w * 0.5 + g.sun.w * day;
    var cloud = tint * lit * mix(0.85, 1.0, dens);
    cloud += lightning(climate, up, s) * smoothstep(0.25, 0.7, dens);
    return mix(rgb, cloud, dens);
}

// Lightning in warm, very wet storm belts, seen at night: each storm cell
// flashes at random moments (never on a beat), a quick double strike that
// lights the cloud from inside.
fn lightning(climate: vec4<f32>, up: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    let night = 1.0 - smoothstep(-0.15, 0.05, dot(up, s));
    // Rain code 0.6 is about 0.4 m/yr, 0.85 about 2 m/yr; temperature code
    // 0.72 is about 18 °C, 0.82 about 26 °C.
    let storm = smoothstep(0.6, 0.85, climate.z) * smoothstep(0.72, 0.82, climate.w) * night;
    if (storm <= 0.0) {
        return vec3<f32>(0.0);
    }
    // Storm cells about 1/80 of a radian across; each has its own clock.
    let q = up * 80.0;
    let id = vec3<i32>(floor(q));
    let offset = hash(id + vec3<i32>(11, 3, 7));
    let rate = 0.35 + 0.5 * hash(id + vec3<i32>(2, 19, 5));
    let clock = globals.time * rate + offset * 50.0;
    let slot = i32(floor(clock));
    // Only some slots strike, more often in the stormiest air.
    let strikes = hash(id + vec3<i32>(slot, slot * 7, 1)) < 0.05 * storm;
    if (!strikes) {
        return vec3<f32>(0.0);
    }
    let f = fract(clock);
    let flash = exp(-f * 14.0) + 0.6 * exp(-max(f - 0.09, 0.0) * 30.0) * step(0.09, f);
    // Brightest at the cell's heart, where the strike sits.
    // Kept well inside the cell, so its glow fades out before the edge.
    let centre = vec3<f32>(id) + 0.3 + 0.4 * vec3<f32>(hash(id), hash(id + vec3<i32>(5, 0, 0)), hash(id + vec3<i32>(0, 5, 0)));
    let near = exp(-dot(q - centre, q - centre) * 30.0);
    return vec3<f32>(0.75, 0.8, 1.0) * flash * near * 3.0 * storm;
}
