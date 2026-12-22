// Globe surface. The simulation's colours arrive per vertex (linear RGB);
// alpha carries a height code: 0.5 at the coast, rising to 1 at 6 km above
// sea level and falling to 0 at 6 km below. On top of that, fractal detail
// is generated per pixel: the number of octaves follows the pixel's
// footprint, so the closer you zoom, the finer the detail.
//
// - Coastlines are fractal: noise perturbs the height code before the
//   land/sea test.
// - Land is bump-mapped by fractal noise shaped by the cell's terrain
//   recipe (ridge, rockiness, age, erosion); the ground's colour is the
//   cell's (iron, soil, rock, carbon are in it already); steep slopes show
//   the cell's rock, high ground takes patchy snow, vegetation is mottled.
//   (The mineral patterns, dunes and cracks went 2026-12-19: they return as
//   features with real sizes, docs/ground-textures-plan.md.)
// - Water carries waves driven by the simulation's wind: they move with
//   it, grow with its speed and break into whitecaps in gales. Where the
//   pixel can't show them they roughen the sun glint into a broad patch, as
//   seen from orbit; calm seas keep a tight glint.
// - No clouds: the owner had them removed (2026-12-04).

// Bevy's per-frame globals (bevy_render::globals, view binding 11), for
// animation.
struct BevyGlobals {
    time: f32,
    delta_time: f32,
    frame_count: u32,
};
@group(0) @binding(11) var<uniform> globals: BevyGlobals;

// Shared structs (`VertexOutput`, `Globe`), `@group(3)` bindings, `AIR_SUN`,
// mineral colours, wave/rim constants, and `noise.wgsl` are prepended when
// the app starts (`effects::register_shaders` / `shader_defs.rs`).

// Haze samples along the line of sight (the sky takes 16; the ground's
// shorter paths need fewer). The air toward the sun is analytic (air.wgsl).
const AIR_STEPS: i32 = 6;

// The sky seen from sea level (skylut.rs, rebuilt when the air changes):
// `sky_tex` and `sky_samp` (bindings 11/12) and `sky_row` come from
// `air.wgsl` (prepended after `skylut::wgsl_consts()`). Slot 0 holds
// directional sky irradiance (x = 0 level ground, x = 1 sun-facing vertical
// wall, x = 2 anti-sun vertical wall); slots 1..4 hold sky radiance; slots
// 5..10 hold Ψ_ms for `air.wgsl`.

// Geometric sunset softness (radians either side): real solar disc radius is
// 0.0047 rad; air and dust widen the direct-sun cutoff via forward-scattered
// light (shown: base + air + dust, capped at SUN_SOFT_MAX).
const SUN_SOFT_BASE: f32 = 0.005;
const SUN_SOFT_AIR: f32 = 0.010;
const SUN_SOFT_DUST: f32 = 0.025;
const SUN_SOFT_MAX: f32 = 0.08;
// Horizon refraction lift (real Earth: 0.57° ≈ 0.01 rad at 1 bar; scales
// with air column).
const SUN_REFRACT: f32 = 0.01;
// Trim on the sky's light on the ground (1 = as the table has it).
const SKY_FILL: f32 = 1.0;
// Perceptual roughness of snow and sea ice.
const ROUGH_SNOW: f32 = 0.55;

// A linear colour moved toward `to` (a colour of luminance 1) at its own luminance.
fn muted(c: vec3<f32>, to: vec3<f32>, amount: f32) -> vec3<f32> {
    return mix(c, to * dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)), amount);
}

// Steep faces read the colour patterns a second time (triplanar-like) between
// these sines of the ground's slope (about 38° … 46°); a narrow blend keeps
// the second read to a thin band of pixels.
const WALL_LO: f32 = 0.62;
const WALL_HI: f32 = 0.72;

// Directional sky irradiance on a surface with normal `n` and sky openness
// `cavity`, reusing `nu = dot(n, up)`, `su = dot(up, s)`, `nds = dot(n, s)`,
// the pre-fetched level-ground irradiance `e_up` (`x = 0`), and sun `row`:
// blends `e_up` with the sun-ward / anti-sun vertical-wall irradiance
// (`x = 1..2`), so slopes facing the low sun or dusty aureole catch its
// warmer, brighter dome while away-facing slopes catch the cooler opposite
// sky. Uses scalar dot identities (zero vec3 temporaries) to keep register
// pressure low; reduces to `cavity * (0.5 + 0.5 n·up) * e_up` for an
// isotropic sky.
fn sky_directional(nu: f32, su: f32, nds: f32, cavity: f32, e_up: vec3<f32>, row: f32) -> vec3<f32> {
    let horiz_dot = nds - nu * su;
    let denom = max((1.0 - nu * nu) * (1.0 - su * su), 0.0);
    let c = select(0.0, clamp(horiz_dot * inverseSqrt(max(denom, 1e-10)), -1.0, 1.0), denom > 1e-10);
    // Texel 1 = sun-facing wall (c = +1), texel 2 = anti-sun wall (c = -1).
    let u = (2.0 - 0.5 * c) / SKY_AZ;
    let e_h = textureSampleLevel(sky_tex, sky_samp, vec3<f32>(u, 0.5 / SKY_SLOTS, row), 0.0).rgb;
    let irr = select(e_h * max(1.0 + nu, 0.0), mix(e_h, e_up, nu), nu >= 0.0);
    return irr * cavity;
}

// The sky's radiance in a direction `view_sin_el` above the horizon and
// `cos_az` around from the sun, for a sun at `sun_sin_el`: one filtered
// fetch.
fn sky_radiance(sun_sin_el: f32, view_sin_el: f32, cos_az: f32) -> vec3<f32> {
    let ve = degrees(asin(clamp(view_sin_el, 0.0, 1.0)));
    let slot = 1.0 + sky_view_coord(ve);
    // Azimuth columns 0°, 90°, 180° from the sun (skylut AZ_DEG).
    let az = acos(clamp(cos_az, -1.0, 1.0)) / 1.5707963;
    let uvw = vec3<f32>((az + 0.5) / SKY_AZ, (slot + 0.5) / SKY_SLOTS, sky_row(sun_sin_el));
    return textureSampleLevel(sky_tex, sky_samp, uvw, 0.0).rgb;
}

// Sunlight reaching a point at `pos` (planet radii, shown height): cut by
// the planet (the horizon dips by acos(1/r) for a raised point, so peaks
// keep the sun after the valleys lose it) and dimmed and reddened by the
// air it crosses (air_sun_column, analytic). White-balanced against clear
// overhead air at sea level (`ext_clear * zenith`), so clear noon colours
// are unchanged while low suns turn gold/red and dust dims the direct beam
// at every elevation (shifting energy into diffuse skylight).
fn sun_light(pos_pc: vec3<f32>, sun: vec3<f32>) -> vec3<f32> {
    let r = max(length(pos_pc), 1.0);
    let up = pos_pc / max(length(pos_pc), 1e-6);
    let dip = acos(clamp(1.0 / r, 0.0, 1.0));
    let el = asin(clamp(dot(up, sun), -1.0, 1.0));
    let col_air = max(g.air.x, 0.0);
    let dust_air = max(g.air.y, 0.0);
    let soft = min(SUN_SOFT_BASE + SUN_SOFT_AIR * col_air + SUN_SOFT_DUST * dust_air, SUN_SOFT_MAX);
    let refract = SUN_REFRACT * min(col_air, 3.0);
    let lit = smoothstep(-soft, soft, el + dip + refract);
    if (lit <= 0.0) {
        return vec3<f32>(0.0);
    }
    let air = air_make(sun, g.air.z, g.air.w, g.air_color.rgb, g.air.x, g.air.y);
    let ext = air.beta_r + air.ext_m;
    let column = air_sun_column(up * r, sun, air.h);
    let zenith = air_sun_column(up, up, air.h);
    return lit * min(exp(-ext * column + air.ext_clear * zenith), vec3<f32>(1.0));
}

// The gradient noise baked into a tileable texture (noisetex.rs): value and
// gradient of `gnoise`, periodic over TN_PERIOD lattice cells at TN_TEXELS
// texels a cell. One filtered read instead of eight hashes per octave.
// (`noise_tex` / `noise_samp` come from `shader_defs.rs`; TN_PERIOD and
// TN_TEXELS come from `sim::detail`.)

// `gnoise` from the texture: x value, yzw gradient (lattice units).
fn tnoise(p: vec3<f32>) -> vec4<f32> {
    let size = TN_PERIOD * TN_TEXELS;
    return textureSampleLevel(noise_tex, noise_samp, (p * TN_TEXELS + vec3<f32>(0.5)) / size, 0.0);
}

// Fractal sum from `base` frequency up to what the pixel can show. `ridged`
// turns valleys into sharp crests (mountains). x: value, roughly −1 … 1;
// yzw: its gradient with respect to p (analytic, for bump normals).
// Gradient noise with each octave rotated, so nothing lines up on the
// lattice axes (docs/deprecated/globe-surface-texture.md, phase 1).
fn fbm_d(p: vec3<f32>, base: f32, footprint: f32, ridged: f32) -> vec4<f32> {
    var sum = 0.0;
    var grad = vec3<f32>(0.0);
    var amp = 0.5;
    var freq = base;
    var m = mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
    let limit = FBM_NYQUIST / max(footprint, 1e-7);
    for (var i = 0; i < FBM_OCTAVES; i = i + 1) {
        // Fade octaves out as they approach the pixel size.
        let fade = clamp(2.0 - freq / limit, 0.0, 1.0);
        if (fade <= 0.0) {
            break;
        }
        let k = freq * GN_FREQ;
        let nd = tnoise(m * p * k + vec3<f32>(f32(i) * FBM_SHIFT + g.params.w)) * GN_GAIN;
        // Back to p's frame: the chain rule through the rotation and scale.
        let dn = transpose(m) * nd.yzw * k;
        let s = select(1.0, -1.0, nd.x < 0.0);
        let v = mix(nd.x, 1.0 - abs(nd.x) * 2.0, ridged);
        let dv = mix(dn, -2.0 * s * dn, ridged);
        sum += amp * fade * v;
        grad += amp * fade * dv;
        amp *= 0.5;
        freq *= FBM_LACUNARITY;
        m = OCTAVE_ROT * m;
    }
    return vec4<f32>(sum, grad);
}

fn fbm(p: vec3<f32>, base: f32, footprint: f32, ridged: f32) -> f32 {
    return fbm_d(p, base, footprint, ridged).x;
}

// Four independent noises per texel (noisetex.rs `noise4_image`), on the
// same lattice as `noise_tex` and read with its sampler (`noise4_tex`
// binding comes from `shader_defs.rs`).

// Up to three `fbm`s in one octave loop, one channel each of `noise4_tex`:
// x from `base`, y joining at octave `y_from`, z at `z_from` (ridged by
// `z_ridged`), each at amplitude 0.5 where it joins, as a loop of its own
// starting there would be. The octaves step by 2.03, so a sum from base b
// joining at octave k is an `fbm` from b * 2.03^k. One read per octave
// serves all three; separate loops each read every octave up to the pixel.
fn fbm3(p: vec3<f32>, base: f32, footprint: f32, y_from: i32, z_from: i32, z_ridged: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    var amp = vec3<f32>(0.5);
    var freq = base;
    var m = mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
    let limit = FBM_NYQUIST / max(footprint, 1e-7);
    let size = TN_PERIOD * TN_TEXELS;
    for (var i = 0; i < FBM_OCTAVES; i = i + 1) {
        let fade = clamp(2.0 - freq / limit, 0.0, 1.0);
        if (fade <= 0.0) {
            break;
        }
        let q = m * p * (freq * GN_FREQ) + vec3<f32>(f32(i) * FBM_SHIFT + g.params.w);
        let n = textureSampleLevel(noise4_tex, noise_samp, (q * TN_TEXELS + vec3<f32>(0.5)) / size, 0.0).xyz * GN_GAIN;
        let v = vec3<f32>(n.x, n.y, mix(n.z, 1.0 - abs(n.z) * 2.0, z_ridged));
        let on = vec3<f32>(1.0, select(0.0, 1.0, i >= y_from), select(0.0, 1.0, i >= z_from));
        sum += on * amp * fade * v;
        // Each channel's amplitude halves from where it joined.
        amp = mix(vec3<f32>(0.5), amp * 0.5, vec3<f32>(1.0, select(0.0, 1.0, i >= y_from), select(0.0, 1.0, i >= z_from)));
        freq *= FBM_LACUNARITY;
        m = OCTAVE_ROT * m;
    }
    return sum;
}

// The baked life tiles (noisetex.rs `life_image`): r plankton bloom swirls,
// g tree crowns, b ice plates, a rock patches, each about 0.5 on average, with a full mip chain. Their
// bindings come from `shader_defs.rs` and layout constants from `noisetex.rs`.

// One size of patches on the ground: whether `p` belongs to the part of an area
// that a smooth `share` (0-1) gives it. `channel` of the life tile holds the
// share at which each spot joins, every value equally common, so the patches
// cover the share of the area. `width_m`: a patch, `per_tile` of them across
// the tile. `soft`: the width of a patch's edge, in share. Patches smaller than
// a pixel fade to the plain share. `exact`: soft edges count too, so the mean is
// the share; without it few patches turn fewer and many more (the sea ice).
fn patches(p: vec3<f32>, share: f32, channel: u32, per_tile: f32, width_m: f32, soft: f32, exact: bool, footprint: f32) -> f32 {
    let period = width_m * per_tile / bitcast<f32>(g.cells.w);
    let lod = max(log2(max(footprint * LIFE_TEXELS / period, 1e-6)), 0.0);
    let fade = smoothstep(2.0, 4.5, lod);
    if (fade >= 1.0) {
        return share;
    }
    let s = min(soft * exp2(lod), 1.0);
    let t = life_tile(p, period, footprint)[channel];
    var top = share * (1.0 + s);
    if (exact) {
        // The level whose ramp, `s` wide, averages to `share` over values 0-1.
        let tail = min(share, 1.0 - share);
        let reach = select(tail + 0.5 * s, sqrt(2.0 * s * tail), tail < 0.5 * s);
        top = select(reach, 1.0 + s - reach, share > 0.5);
    }
    return mix(clamp((top - t) / s, 0.0, 1.0), share, fade);
}

// One size of ice plates: the part of a sea with this much ice `cover` that is frozen at `p`.
fn ice_plates(p: vec3<f32>, cover: f32, plate_m: f32, soft: f32, footprint: f32) -> f32 {
    return patches(p, cover, 2u, ICE_PLATES, plate_m, soft, false, footprint);
}

// Where two rocks meet, what the cells' blended colour is multiplied by to show
// one rock or the other: large patches, their edges broken into small ones,
// fixed to the ground in real kilometres (relief.toml). 1 on average.
fn rock_patch(up: vec3<f32>, rocks: vec4<f32>, footprint: f32) -> vec3<f32> {
    let share = rocks.x;
    if (share <= 0.002 || share >= 0.998 || ROCK_PATCH_CONTRAST <= 0.0) {
        return vec3<f32>(1.0);
    }
    var light = patches(up, share, 3u, ROCK_PATCHES, ROCK_PATCH_M, 0.2, true, footprint);
    if (light > 0.0 && light < 1.0) {
        light = patches(OCTAVE_ROT * up, light, 3u, ROCK_PATCHES, ROCK_PATCH_FINE_M, 0.1, true, footprint);
    }
    let step = (rocks.yzw - 0.5) * (2.0 * CELL_ROCK_SPAN * ROCK_PATCH_CONTRAST);
    return max(1.0 + (light - share) * step, vec3<f32>(0.0));
}

// The sea ice's shape: large plates of pack, broken into floes with narrow
// leads between them. Fixed to the ground, in real kilometres (relief.toml).
fn ice_floes(up: vec3<f32>, cover: f32, footprint: f32) -> f32 {
    if (cover <= 0.0 || cover >= 1.0) {
        return clamp(cover, 0.0, 1.0);
    }
    let pack = ice_plates(up, cover, SEA_ICE_PACK_M, 0.35, footprint);
    if (pack <= 0.0 || pack >= 1.0) {
        return pack;
    }
    return ice_plates(OCTAVE_ROT * up, pack, SEA_ICE_FLOE_M, 0.06, footprint);
}

// A life tile laid on the sphere, `period` radii a tile: projected along the
// axis `p` points most nearly along (one read; two or three blended near the
// cube's edges and corners), at the mip the pixel's footprint asks for, so
// a pattern finer than the pixel averages out instead of shimmering.
fn life_tile(p: vec3<f32>, period: f32, footprint: f32) -> vec4<f32> {
    var w = max(abs(p) - vec3<f32>(0.55), vec3<f32>(0.0));
    w = w * w;
    w = w / max(w.x + w.y + w.z, 1e-6);
    let lod = log2(max(footprint * LIFE_TEXELS / period, 1e-6));
    var s = vec4<f32>(0.0);
    if (w.x > 0.0) {
        s += w.x * textureSampleLevel(life_tex, life_samp, p.yz / period, lod);
    }
    if (w.y > 0.0) {
        s += w.y * textureSampleLevel(life_tex, life_samp, p.zx / period, lod);
    }
    if (w.z > 0.0) {
        s += w.z * textureSampleLevel(life_tex, life_samp, p.xy / period, lod);
    }
    return s;
}

// The old value-noise fractal sum (smooth only), kept for the coastline:
// delegates to `noise.wgsl`'s `fbm_v_s`.
fn fbm_v(p: vec3<f32>, base: f32, footprint: f32) -> f32 {
    return fbm_v_s(p, base, footprint, g.params.w);
}

// ------------------------------------------------------- ground (phase 3)
//
// docs/deprecated/globe-surface-texture.md §3 and "Terrain recipes". The cell record's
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
// sub-cell pattern takes over the contrast (docs/deprecated/close-up-look.md, step 3).
fn close_up(footprint: f32) -> f32 {
    return smoothstep(1.4e-5, 5e-6, footprint);
}

// (`band` lives in `noise.wgsl` so vertex displacement and fragment bump share it.)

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
    let gain = mix(0.5, RECIPE_ROCK_GAIN, rock);
    // Crest softness grows with age: an old range's crests are rounded.
    let soft = RECIPE_SOFT + RECIPE_SOFT_AGE * sqrt(max(age, 0.0));
    for (var i = 0; i < FBM_OCTAVES; i = i + 1) {
        let fade = band(freq, footprint);
        if (fade <= 0.0) {
            break;
        }
        let k = freq * GN_FREQ;
        let nd = tnoise(m * p * k + vec3<f32>(f32(i) * FBM_SHIFT + g.params.w)) * GN_GAIN;
        let dn = transpose(m) * nd.yzw * k;
        // Soft |n| for the ridge, so crests can be sharp or rounded.
        let an = sqrt(nd.x * nd.x + soft * soft);
        let v = mix(nd.x, 1.0 - 2.0 * an, ridge);
        let dv = mix(dn, -2.0 * (nd.x / an) * dn, ridge);
        let fa = freq / RECIPE_DIFFUSE_FREQ;
        let diffuse = max(exp(-age * fa * fa * RECIPE_DIFFUSE_RATE), RECIPE_DIFFUSE_FLOOR);
        // The damping reads the octaves below at full weight, not as the
        // footprint fades them, so ridges keep their shape as the camera
        // moves and zooms.
        let damp = 1.0 / (1.0 + erode * RECIPE_ERODE * dot(acc, acc));
        let w = amp * fade * diffuse * damp;
        sum += w * v;
        grad += w * dv;
        acc += amp * diffuse * damp * dv / base;
        amp *= gain;
        freq *= FBM_LACUNARITY;
        m = OCTAVE_ROT * m;
    }
    return vec4<f32>(sum, grad);
}

// Frequency-split `fbm_recipe` (LoD Phase 2): skips coarse octaves already
// displaced by tile vertices (`band(freq, v_spacing) >= 1.0`), blends the
// transition octave continuously (`max(w_total - w_vert, 0.0)`), and carries
// over the vertex erosion damping (`disp_acc2`). Reduces to `fbm_recipe`
// when `v_spacing <= 0.0`.
fn fbm_recipe_split(
    p: vec3<f32>,
    base: f32,
    footprint: f32,
    v_spacing: f32,
    ridge: f32,
    rock: f32,
    age: f32,
    erode: f32,
    disp_acc2: f32,
) -> vec4<f32> {
    var sum = 0.0;
    var grad = vec3<f32>(0.0);
    var acc = vec3<f32>(0.0);
    var amp = 0.5;
    var freq = base;
    var m = mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
    let gain = mix(0.5, RECIPE_ROCK_GAIN, rock);
    let soft = RECIPE_SOFT + RECIPE_SOFT_AGE * sqrt(max(age, 0.0));
    for (var i = 0; i < FBM_OCTAVES; i = i + 1) {
        let w_total = band(freq, footprint);
        if (w_total <= 0.0) {
            break;
        }
        let w_vert = select(0.0, band(freq, v_spacing), v_spacing > 0.0);
        let w_frag = max(w_total - w_vert, 0.0);
        if (w_frag > 0.0) {
            let k = freq * GN_FREQ;
            let nd = tnoise(m * p * k + vec3<f32>(f32(i) * FBM_SHIFT + g.params.w)) * GN_GAIN;
            let dn = transpose(m) * nd.yzw * k;
            let an = sqrt(nd.x * nd.x + soft * soft);
            let v = mix(nd.x, 1.0 - 2.0 * an, ridge);
            let dv = mix(dn, -2.0 * (nd.x / an) * dn, ridge);
            let fa = freq / RECIPE_DIFFUSE_FREQ;
            let diffuse = max(exp(-age * fa * fa * RECIPE_DIFFUSE_RATE), RECIPE_DIFFUSE_FLOOR);
            let damp = 1.0 / (1.0 + erode * RECIPE_ERODE * (disp_acc2 + dot(acc, acc)));
            let w = amp * w_frag * diffuse * damp;
            sum += w * v;
            grad += w * dv;
            acc += amp * diffuse * damp * dv / base;
        }
        amp *= gain;
        freq *= FBM_LACUNARITY;
        m = OCTAVE_ROT * m;
    }
    return vec4<f32>(sum, grad);
}

// Coastline noise (value noise; see fbm_v): domain-warped (so it curls into bays and headlands
// rather than wobbling) with a slow amplitude falloff (rough at every
// scale). Roughly −1 … 1.
// The most coast_fbm can reach either way (COAST_MAX, from sim::detail):
// its octaves' amplitudes, COAST_AMP falling by COAST_GAIN each, sum to
// below COAST_AMP / (1 - COAST_GAIN).

fn coast_fbm(p: vec3<f32>, footprint: f32) -> f32 {
    return coast_fbm_s(p, footprint, g.params.w);
}

// `coast_fbm` that stops adding octaves once the rest
// (at most `amp` times their amplitudes' sum) can't bring the coast height
// into the window where it changes what is drawn: 600 m above sea (the
// coast's easing), 300 m below (the shallows' colours); and skips the
// whole noise where even all of it can't.
fn coast_fbm_early(p: vec3<f32>, footprint: f32, code: f32, amp: f32) -> f32 {
    let lo = -300.0 / 12000.0;
    let hi = 600.0 / 12000.0;
    var rest = amp * COAST_MAX;
    if (code - rest > hi || code + rest < lo) {
        return 0.0;
    }
    let seed = g.params.w;
    let fw = max(footprint, COAST_WARP_FOOTPRINT);
    let q = p + COAST_WARP * vec3<f32>(
        fbm_v_s(p, COAST_WARP_BASE, fw, seed),
        fbm_v_s(p + COAST_WARP_OFFSET1, COAST_WARP_BASE, fw, seed),
        fbm_v_s(p + COAST_WARP_OFFSET2, COAST_WARP_BASE, fw, seed));
    var sum = 0.0;
    var a = COAST_AMP;
    var freq = COAST_BASE;
    let limit = VFBM_NYQUIST / max(footprint, 1e-7);
    for (var i = 0; i < FBM_OCTAVES; i = i + 1) {
        let fade = clamp(2.0 - freq / limit, 0.0, 1.0);
        if (fade <= 0.0) {
            break;
        }
        let n = vnoise(q * freq + vec3<f32>(f32(i) * COAST_SHIFT + seed + COAST_SALT));
        sum += a * fade * (n * 2.0 - 1.0);
        rest -= amp * a;
        a *= COAST_GAIN;
        freq *= COAST_LACUNARITY;
        let c = code + amp * sum;
        if (c - rest > hi || c + rest < lo) {
            break;
        }
    }
    return sum;
}

// The coast noise's octaves finer than `spacing` (radians; a vertex
// spacing), for the near field and the patch, whose vertices carry the
// coarser ones. Roughly −1 … 1, like `coast_fbm`.
fn coast_fine(p: vec3<f32>, footprint: f32, spacing: f32) -> f32 {
    var sum = 0.0;
    var amp = COAST_AMP;
    var freq = VFBM_NYQUIST / max(spacing, 1e-7);
    let limit = VFBM_NYQUIST / max(footprint, 1e-7);
    for (var i = 0; i < COAST_FINE_OCTAVES; i = i + 1) {
        let fade = clamp(2.0 - freq / limit, 0.0, 1.0);
        if (fade <= 0.0) {
            break;
        }
        let n = vnoise(p * freq + vec3<f32>(f32(i) * COAST_SHIFT + g.params.w + COAST_FINE_SALT));
        sum += amp * fade * (n * 2.0 - 1.0);
        amp *= COAST_GAIN;
        freq *= COAST_LACUNARITY;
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
    for (var i = 0; i < IMPACT_SLOTS; i = i + 1) {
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
        let front = 1.0 + 5.0 * sqrt(max(age, 0.0));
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

// ---------------------------------------------------------------- ground textures
// The baked ground textures (`groundtex.rs`, docs/ground-textures-plan.md step 1):
// four surfaces (rock, loose, snow, plant litter) in three bands (hand, room, field), each one
// layer of `gt_tex`: r, g the true slope along the layer's two axes, b the height,
// a the brightness factor (mean 1). The bands fade only through their mips.
fn gt_band(layer: i32, size: f32, uv: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>) -> vec4<f32> {
    let t = gt_sample(layer, uv / size, gx / size, gy / size);
    return vec4<f32>((t.rg * 255.0 - vec2<f32>(128.0)) / 64.0, (t.b * 255.0 - 128.0) / 127.0, t.a * 255.0 / 128.0);
}
// One surface, all three bands: x, y slope (sum), z height (sum, hand and room), w brightness (product).
fn gt_surface(surface: i32, uv: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>) -> vec4<f32> {
    let a = gt_band(surface * 3, GT_HAND_M, uv, gx, gy);
    let b = gt_band(surface * 3 + 1, GT_ROOM_M, uv, gx, gy);
    let c = gt_band(surface * 3 + 2, GT_FIELD_M, uv, gx, gy);
    return vec4<f32>(a.xy + b.xy + c.xy, 0.5 * (a.z + b.z), a.w * b.w * c.w);
}
// The mix of the four surfaces `w` (rock, loose, snow, litter; sums to 1) on one plane.
fn gt_plane(w: vec4<f32>, uv: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>) -> vec4<f32> {
    var acc = vec4<f32>(0.0);
    if (w.x > 0.02) { acc += w.x * gt_surface(0, uv, gx, gy); }
    if (w.y > 0.02) { acc += w.y * gt_surface(1, uv, gx, gy); }
    if (w.z > 0.02) { acc += w.z * gt_surface(2, uv, gx, gy); }
    if (w.w > 0.02) { acc += w.w * gt_surface(3, uv, gx, gy); }
    return acc / max(w.x + w.y + w.z + w.w, 1e-3);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p_w = in.world_position.xyz;
    let up = normalize(in.sphere_up.xyz);
    // Bench ablation (bench.rs `Ablate`; the constant is prepended by
    // effects.rs and false outside the bench, so this folds away): the
    // ground at its vertex colour, unlit, so vertex and raster cost can be
    // told from shading.
    if (BENCH_FLAT || DEBUG_ID != 0u) {
        return vec4<f32>(in.color.rgb, 1.0);
    }
    let n0 = normalize(in.world_normal.xyz);
    let cam_w = world_from_pc(g.camera.xyz, g.origin.xyz);
    let v = normalize(cam_w - p_w);
    let footprint = length(fwidth(p_w));
    let map = g.relief.y;
    // Ground textures: metres per pixel on the ground, and the texture coordinates' derivatives, taken in
    // uniform flow. `tw`: how much of the textured path this pixel gets (1 below `GT_USE_BELOW_M`, 0 above
    // `GT_BLEND_TO_M`; the old path covers the rest).
    let gt_dx = dpdx(in.tex_m);
    let gt_dy = dpdy(in.tex_m);
    var tw = 0.0;
    if (GROUND_TEX && in.lod_info.w > 0.5 && map < 0.5) {
        let px_m = max(length(gt_dx), length(gt_dy));
        tw = 1.0 - smoothstep(GT_USE_BELOW_M, GT_BLEND_TO_M, px_m);
        tw = select(tw, 1.0, tw > 0.999);
    }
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
    let slope = length(fwidth(hc0)) / max(length(fwidth(up)), 1e-7) * g.detail.x;
    let coast_amp = clamp(slope * COAST_NOISE_PER_SLOPE, COAST_NOISE_AMP_MIN, COAST_NOISE_AMP_MAX);
    // The coast noise is at most COAST_MAX either way, so a pixel further
    // than that (times its amplitude) from the coast can't cross it: skip
    // the noise there. It cost ~5 ms a 4K frame everywhere; now only near
    // shores. (The sea's depth warp loses its coast share away from them.)
    var coast_noise = 0.0;
    var coast_shift = coast_amp;
    let has_vert_lod = in.lod_info.w > 0.5;
    if (has_vert_lod) {
        // CDLOD tiles and the focus patch (`lod_info.w > 0.5`): vertices carry
        // the coast already (`globe_vertex.wesl`, `coast_code`), with noise
        // down to their spacing `lod_info.x`. Only sub-vertex octaves wiggle
        // the shore here so the paint stays locked to the displaced geometry.
        let spacing = max(in.lod_info.x, footprint * 2.0);
        coast_shift = min(coast_amp, slope / max(g.detail.x, 1e-7) * spacing * COAST_FINE_SPACINGS);
        if (abs(hc0 - 0.5) < coast_shift * COAST_MAX + 0.002) {
            coast_noise = coast_fine(up, footprint, spacing);
        }
    } else if (abs(hc0 - 0.5) < coast_amp * COAST_MAX + 0.002) {
        coast_noise = coast_fbm(up, footprint);
    }
    var hc = hc0 + select(0.0, coast_shift * coast_noise, terrain);
    // CDLOD tiles near the shore: land or sea per pixel (`globe.wgsl`, from the vertices' cell code and amplitude).
    // The vertex coast is the cells' code plus noise down to the vertex
    // spacing, interpolated linearly across triangles, so the shore followed
    // triangle edges and moved as the tiles' sizes changed with the camera
    // (owner, 2026-12-13). Here the code comes from the cell lookup at this
    // pixel, the coast noise runs down to the pixel, and the vertex's coast
    // surface is rebuilt around them (its floor height and detail,
    // `coast_fd`, interpolated): the line is a smooth curve that stays put
    // at every level of detail. Blended into the vertex code across the
    // band's outer half, so colours by height have no seam.
    if (PIXEL_COAST && g.cells.z == 1u && has_vert_lod && terrain) {
        // The band is local: the cells' own noise amplitude (interpolated from
        // the vertices), not its maximum, so only pixels the noise can bring
        // across the coast pay for it.
        let band = in.coast_fd.w * COAST_MAX + 0.06;
        let dist = abs(in.coast_fd.z - 0.5);
        if (dist < band) {
            // The cells' code and amplitude, interpolated from the vertices
            // (smooth over leaves; the noise below carries the detail).
            let ca = in.coast_fd.zw;
            var cn = 0.0;
            if (!BENCH_NO_COAST_NOISE) {
                cn = coast_fbm_early(up, footprint, ca.x - 0.5, ca.y);
            }
            let s_px = coast_height(ca.x, ca.y, cn);
            let f_px = coast_base(in.coast_fd.x, s_px) + in.coast_fd.y;
            hc = mix(coast_code(f_px, s_px), hc, smoothstep(0.5 * band, band, dist));
        }
    }
    let land = hc > 0.5;
    let height = clamp((hc - 0.5) * 2.0, 0.0, 1.0); // 0 coast … 1 at 6 km

    // The cells' colour, with two rocks that meet drawn apart.
    var cell_rgb = in.color.rgb;
    if (terrain && land) {
        cell_rgb *= rock_patch(up, in.rocks, footprint);
    }
    var base = cell_rgb;
    var n = n0;
    var spec = 0.0;
    // A real sun in real air: light through the air and the sky table
    // (docs/deprecated/light-weather-water.md, phase 0). Lit mode and the flat map
    // keep the plain light.
    let real_sky = g.detail.z > 0.5 && g.air.w > 0.0 && map < 0.5;
    var sky_refl = vec3<f32>(0.0);
    // Lighting inputs set below (brdf.wgsl): land roughness (perceptual,
    // ≥ 0.5: the owner's low sheen), unresolved bump variance, cavity
    // (darkens the sky light in hollows), opposition surge strength, and
    // where faint glints may show (snow, mica in schist).
    var rough_l = 0.85;
    // Share of the sun's specular the land shows (`sheen_*`, relief.toml).
    var sheen = 0.0;
    // Share of the sea that is frozen.
    var sea_ice = 0.0;
    var extra_a2 = 0.0;
    var cavity = 1.0;
    var surge = 0.0;
    var glint = 0.0;
    // Coast type near the shore (simulation): sand, rock, mud and silt, ice.
    let sand = in.coast.x;
    let rock = in.coast.y;
    let mud = in.coast.z;
    let shore_ice = max(in.coast.w, 0.0);
    let glow_raw = clamp(-in.coast.w, 0.0, 1.0);

    if (land) {
        // Ridged relief, rougher with height; bump the normal by its
        // gradient along two tangents (analytic, from the same fbm call).
        // Flat on the map with its relief off (relief.z, Shift+M).
        let rough = (0.25 + 1.75 * height + 1.5 * rock + 0.6 * in.ground_d.y) * g.params.y * mix(1.0, g.relief.z, g.relief.y);
        let t1 = normalize(cross(up, vec3<f32>(0.0, 1.0, 0.0) + up * 0.001));
        let t2 = cross(up, t1);
        // The terrain recipe (word D): ridge, rockiness, age, erosion.
        // Mountains stay ridged by height too, where the sim says so.
        let rec = in.ground_d;
        let r = clamp(max(rec.x, mix(0.35, 0.85, height)), 0.0, 1.0);
        // Bench ablation (`BENCH_NO_BUMP`, as above): the bump noise off,
        // to price what phase 2 of docs/deprecated/lod-optimization.md moves to vertices.
        var hd = vec4<f32>(0.0);
        if (!BENCH_NO_BUMP && tw < 1.0) {
            hd = fbm_recipe_split(up, DISP_BASE, footprint, in.lod_info.x, r, rec.y, rec.z, rec.w, in.lod_info.z);
        }
        let h0 = in.lod_info.y + hd.x;
        let grad = vec2<f32>(dot(hd.yzw, t1), dot(hd.yzw, t2));
        // Gradient in units of the planet radius; scale to a visible bump.
        var slope_vec = (t1 * grad.x + t2 * grad.y) * rough * 0.004;
        // Sine of the ground's own slope (near-field and patch relief carry
        // it close up).
        let geo = length(n0 - up * dot(n0, up));
        // Steep faces (from ~30°, all of it by ~58°) also read the patterns
        // at a point lifted by the cells' height there, blended by slope like
        // a triplanar projection, with the bump's gradient in the face's own
        // plane:
        // read at the sphere direction alone, every pixel down a cliff saw
        // the same point and the face smeared into vertical streaks (owner,
        // 2026-12-13). Gentle ground keeps the sphere direction, so its
        // texture doesn't drift when heights or the relief scale change.
        // Globe only.
        let wall = select(smoothstep(WALL_LO, WALL_HI, geo) * (1.0 - map), 0.0, BENCH_NO_WALL);
        // The lift comes from the cell lookup, a function of `up` alone, not
        // from the drawn position: that moves with the relief scale and the
        // mesh's morph, and the patterns swam on cliffs (owner, 2026-12-13).
        var q = up;
        if (wall > 0.01 && tw < 1.0 && PIXEL_COAST && g.cells.z == 1u) {
            // The cells' code, interpolated from the vertices (smooth over
            // leaves, so it does not move with the mesh or the morph).
            let code_m = max(in.coast_fd.z - 0.5, 0.0) * 2.0 * 6000.0;
            q = up * (1.0 + code_m * g.relief.x);
        }
        if (wall > 0.01 && tw < 1.0 && !BENCH_NO_BUMP) {
            let hw = fbm_recipe_split(q, DISP_BASE, footprint, in.lod_info.x, r, rec.y, rec.z, rec.w, in.lod_info.z);
            let gw = hw.yzw - n0 * dot(hw.yzw, n0);
            slope_vec = mix(slope_vec, gw * rough * 0.004, wall);
        }
        // The fine bump may roughen the ground but not turn it from the sun: its slope is capped smoothly
        // (`bump_slope_cap`, relief.toml), so a low sun no longer flips whole stripes between lit and shaded.
        let bump_len2 = dot(slope_vec, slope_vec);
        slope_vec *= BUMP_SLOPE_CAP * inverseSqrt(BUMP_SLOPE_CAP * BUMP_SLOPE_CAP + bump_len2);
        // The baked ground textures (`groundtex.rs`): the surface by loose cover, slope and height, on at
        // most two planes (gravity, and the wall's own for steep ground, so nothing streaks down a face),
        // their slope tilting the normal in place of the bump above.
        var tex_b = 1.0;
        var tex_h = 0.0;
        var litter_w = 0.0;
        if (tw > 0.0) {
            let geo_t = clamp(geo, 0.0, 1.0);
            let snow_t = smoothstep(0.62, 0.67, height) * (1.0 - 0.6 * clamp(geo_t * 1.5, 0.0, 1.0));
            let loose_t = clamp(in.ground_c.y, 0.0, 1.0) * (1.0 - smoothstep(0.25, 0.6, geo_t)) * (1.0 - snow_t);
            // Under plant cover the ground is litter and mat (dead blades, humus, moss), in its share of
            // the cover, except where steep ground or snow takes over. Its brightness averages 1, so the
            // cover colour is the same at every distance.
            let litter_t = clamp(in.life.x, 0.0, 1.0) * (1.0 - smoothstep(0.25, 0.6, geo_t)) * (1.0 - snow_t);
            litter_w = litter_t * tw;
            let w4 = vec4<f32>(max(1.0 - snow_t - loose_t, 0.0) * (1.0 - litter_t), loose_t * (1.0 - litter_t), snow_t, litter_t);
            // Tangents along the cube face's own axes: the textures' (u, v).
            let fuv = sphere_to_cube_uv(up);
            let ff = cube_face_frame(u32(fuv.x + 0.5));
            let tu = normalize(ff[1] - up * dot(ff[1], up));
            let tv = normalize(ff[2] - up * dot(ff[2], up));
            let nu = dot(n0, tu);
            let nv = dot(n0, tv);
            let wall_t = smoothstep(0.35, 0.75, sqrt(nu * nu + nv * nv));
            var pa = vec4<f32>(0.0, 0.0, 0.0, 1.0);
            if (wall_t < 0.98) {
                pa = gt_plane(w4, in.tex_m.xy, gt_dx.xy, gt_dy.xy);
            }
            var grad_t = tu * pa.x + tv * pa.y;
            var bright_t = pa.w;
            var height_t = pa.z;
            if (wall_t > 0.02) {
                // The axis the face looks along decides which way the wall plane runs.
                let along_u = abs(nu) < abs(nv);
                let wc = select(in.tex_m.y, in.tex_m.x, along_u);
                let wdx = select(vec2<f32>(gt_dx.y, gt_dx.z), vec2<f32>(gt_dx.x, gt_dx.z), along_u);
                let wdy = select(vec2<f32>(gt_dy.y, gt_dy.z), vec2<f32>(gt_dy.x, gt_dy.z), along_u);
                let pb = gt_plane(w4, vec2<f32>(wc, in.tex_m.z), wdx, wdy);
                let tw_axis = select(tv, tu, along_u);
                let grad_b = tw_axis * pb.x + up * pb.y;
                let gb = grad_b - n0 * dot(grad_b, n0);
                grad_t = mix(grad_t, gb, wall_t);
                bright_t = mix(bright_t, pb.w, wall_t);
                height_t = mix(height_t, pb.z, wall_t);
            }
            slope_vec = mix(slope_vec, grad_t, tw);
            tex_b = mix(1.0, bright_t, tw);
            tex_h = height_t * tw;
        }
        n = normalize(n0 - slope_vec);
        // Steep by the bump, and close up also by the ground's own slope:
        // rock shows on the faces the low sun picks out. ~30° is bare.
        let steep = clamp(geo * 1.5, 0.0, 1.0);
        // Hollows of the relief catch less sky.
        cavity = clamp(0.85 + 0.35 * (h0 + tex_h), 0.6, 1.0);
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
            // The cell's own plant cover and wood, as the simulation gives them: no noise lifts or thins them,
            // so the colour is the same at every distance and whether or not the ground textures are in use
            // (owner, 2026-12-19: the mottled look from high up was an artefact).
            let cover = clamp(in.life.x, 0.0, 1.0);
            let forest = clamp(in.life.y, 0.0, 1.0);
            let thick = cover;
            let bare = 1.0 - 0.85 * thick;
            // What grows there, by wetness and wood: straw on dry ground,
            // fresh green on wet, deep blue-green forest. Thin places turn
            // toward soil.
            let wet = smoothstep(0.15, 0.65, in.ground_c.z);
            let herbs = mix(vec3<f32>(1.30, 1.08, 0.62), vec3<f32>(0.80, 1.18, 0.62), wet);
            let plant = mix(herbs, vec3<f32>(0.52, 0.74, 0.55), forest);
            let plant_rgb_raw = vec3<f32>(in.fire_ice.z, in.fire_ice.w, in.sphere_up.w);
            let has_plant_rgb = clamp(in.world_normal.w, 0.0, 1.0);
            let fixed_cover = base * plant;
            let plant_rgb = select(fixed_cover, plant_rgb_raw / max(has_plant_rgb, 1e-4), has_plant_rgb > 0.01);
            let cover_col = mix(fixed_cover, plant_rgb, PLANT_LINEAGE_TINT * has_plant_rgb);
            base = mix(base, cover_col, thick * g.params.z);
            base *= mix(vec3<f32>(1.0), vec3<f32>(1.35, 1.0, 0.75), max(cover - thick, 0.0) * g.params.z);
            // Muted at the same lightness, whatever the pigment (`plant_mute`, relief.toml): toward the dead
            // leaves and litter that show among the live ones, less on wet or wooded ground.
            base = muted(base, PLANT_LITTER, PLANT_MUTE * mix(1.0, PLANT_MUTE_WET, max(wet, forest)) * thick);
            // Subtle humus-and-moss tint in plant litter (instead of brightness-only tex_b):
            // warmer dark brown-olive humus on drier/wooded ground, cooler muted green-olive
            // moss on wet/low-cover ground.
            let moss_t = wet * (1.0 - forest);
            let humus_col = vec3<f32>(1.06, 0.95, 0.80);
            let moss_col = vec3<f32>(0.88, 1.05, 0.86);
            let litter_tint = mix(humus_col, moss_col, moss_t);
            let litter_depth = clamp(1.0 - tex_b, 0.0, 0.5);
            base *= mix(vec3<f32>(1.0), litter_tint, litter_w * (0.35 + 0.8 * litter_depth));
            let canopy = in.life.y * in.life.x;
            // Groves and the gaps between them, and finer, single crowns
            // (two scales of the baked crown tile, the fine one turned so
            // the two never line up); zero on average.
            var crowns = 0.0;
            if (canopy > 0.005) {
                crowns = 2.0 * (0.6 * life_tile(up, CANOPY_PERIOD, footprint).g + 0.4 * life_tile(OCTAVE_ROT * up, CANOPY_FINE, footprint).g) - 1.0;
            }
            base *= 1.0 + g.params.z * canopy * (0.45 * crowns - 0.12);
            // Rock on steep ground: the cell's own rock, darker and less
            // weathered than its soil (dark basalt, pale limestone), not a
            // fixed grey.
            let mafic = in.ground_b.x;
            let crag = mix(cell_rgb * 0.55, vec3<f32>(0.04, 0.04, 0.045), mafic * 0.7) + vec3<f32>(0.03);
            base = mix(base, crag, smoothstep(0.25, 0.75, steep) * 0.8);
            // Snow by climate, height and the drawn relief's own slope (not the bump noise, which striped
            // every mountainside with snow and rock): it lies where the cell is cold (below about -2 C
            // fully from -8 C) or high (the old line), and slides off faces steeper than ~25 degrees (all
            // gone by ~42). The noise only roughens the edge slightly.
            let edge = SNOW_EDGE * h0;
            let cold = 1.0 - smoothstep(SNOW_COLD_FULL_C, SNOW_COLD_NONE_C, in.climate.w * CELL_TEMP_SPAN_C + CELL_TEMP_MIN_C + edge * 40.0);
            let high = smoothstep(SNOW_LINE_LO, SNOW_LINE_HI, height + edge);
            let snow = max(cold, high) * (1.0 - smoothstep(SNOW_SLOPE_LO, SNOW_SLOPE_HI, geo + edge));
            base = mix(base, vec3<f32>(0.85, 0.87, 0.9), snow);
            base *= tex_b;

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
            rough_l = max(mix(rough_l, ROUGH_SNOW, snow), 0.5);
            // Plants and dry soil are matte; wet ground, tidal silt, shore ice and snow keep a gloss.
            // Both ground paths (baked textures or not) get their sheen here. Hollows show less.
            sheen = mix(SHEEN_DRY, SHEEN_WET, max(smoothstep(SHEEN_WET_FROM, 1.0, gc.z), near * min(mud, 1.0)));
            sheen = mix(sheen, SHEEN_PLANT, cover);
            sheen = cavity * mix(sheen, SHEEN_SNOW, max(snow, near * min(shore_ice, 1.0)));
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
            // x the depth warp (~9), y the bloom swirls' own warp (~37).
            let sea_n = fbm3(up, 9.0, footprint, 2, 99, 0.0);
            let warp = sea_n.x * 0.06 + coast_noise * 0.02;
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
            // that follow the currents' eddies rather than cell outlines:
            // the baked marbled tile at two scales, gently warped. Only
            // where there is a bloom to swirl.
            var swirl = 0.0;
            if (in.life.z > 0.001) {
                let q = up + 0.02 * vec3<f32>(sea_n.y);
                let t = 0.6 * life_tile(q, BLOOM_PERIOD, footprint).r + 0.4 * life_tile(OCTAVE_ROT * q, BLOOM_FINE, footprint).r;
                swirl = 0.6 + 0.8 * (t - 0.5);
            }
            let bloom = in.life.z * swirl * (1.0 - 0.5 * smoothstep(1000.0, 5000.0, depth_m));
            sea = mix(sea, vec3<f32>(0.05, 0.22, 0.20), clamp(bloom, 0.0, 1.0) * 0.55);
            // How much of the sea is frozen here comes from the simulation's
            // sea temperatures (prep.rs `sea_ice_cover`); floes and leads
            // give that share its shape.
            sea_ice = ice_floes(up, in.fire_ice.y, footprint);
            base = mix(sea, SEA_ICE_RGB, sea_ice);
        }
        // Waves: trains of crests lying across the simulation's wind,
        // each octave shown only where its wavelength spans several
        // pixels. What the pixel can't resolve becomes roughness that
        // widens the glint.
        let wind = east * (in.climate.x - 0.5) * CELL_WIND_SPAN_MS + north * (in.climate.y - 0.5) * CELL_WIND_SPAN_MS;
        let speed = length(wind);
        let dir = select(east, wind / max(speed, 1e-3), speed > 0.3);
        let waves = wind_waves(up, dir, speed, footprint, globals.time);
        let rough = 1.0 - waves.resolved;
        // Frozen sea lies still: no waves here, and no whitecaps below.
        n = normalize(n0 - waves.slope * (1.0 - sea_ice));
        // Ice has no mirror: its sky reflection goes with the water.
        let fres = (1.0 - sea_ice) * (0.02 + 0.98 * pow(1.0 - max(dot(n, v), 0.0), 5.0));
        // Calm water: a tight bright glint; from afar: a broad, dimmer
        // patch, like sunglint in photos from orbit. GGX (brdf.wgsl) with
        // F0 0.02; waves too small for the pixel widen the lobe.
        let choppy = rough * clamp(speed / 10.0, 0.15, 1.0);
        let rough_w = mix(0.18, 0.5, choppy);
        let sea_state = clamp(0.25 + speed / 12.0, 0.25, 2.0);
        spec = (1.0 - sea_ice) * 0.25 * brdf_specular(n, v, s, rough_w, 0.02, 0.02 * rough * sea_state) + fres * 0.12 * max(dot(up, s), 0.0);
        // Sea ice: its own low sheen, on the level surface, not the waves.
        if (sea_ice > 0.0) {
            spec += sea_ice * SHEEN_SEA_ICE * brdf_specular(n0, v, s, ROUGH_SNOW, 0.04, 0.0);
        }
        // Whitecaps in strong wind: up close, foam breaking on the crests
        // and trailing downwind in streaks (static noise smeared along
        // the wind, three taps; the crests carry the motion); from afar,
        // a paler sea.
        let gale = smoothstep(9.0, 18.0, speed) * (1.0 - sea_ice);
        if (gale > 0.0) {
            let fq = up * 2600.0;
            let streak = (vnoise(fq - dir * 1.6) + vnoise(fq) + vnoise(fq + dir * 1.6)) / 3.0;
            let on_crest = smoothstep(0.15, 0.8, waves.crest);
            let foam = smoothstep(0.5, 0.68, streak) * on_crest;
            let near = smoothstep(2.0, 6.0, 1.0 / max(2600.0 * footprint, 1e-6));
            base = mix(base, vec3<f32>(0.75, 0.78, 0.8), gale * mix(0.06, 0.6 * foam, near));
        }
        // The sky reflected at grazing angles: with a real sun and air, the
        // sky's own radiance in the mirrored direction (skylut.rs), so a
        // sunset colours the sea; otherwise a fixed blue by day.
        if (real_sky) {
            let rd = reflect(-v, n);
            let horiz = rd - up * dot(rd, up);
            let sh = s - up * dot(s, up);
            let cos_az = dot(horiz, sh) * inverseSqrt(max(dot(horiz, horiz) * dot(sh, sh), 1e-12));
            sky_refl = fres * AIR_SUN * sky_radiance(dot(up, s), dot(rd, up), cos_az);
        } else {
            base += fres * vec3<f32>(0.06, 0.12, 0.22) * smoothstep(-0.05, 0.3, dot(up, s));
        }
    }

    // A degenerate normal (NaN or zero, e.g. at the near field's edge) used
    // to vanish in max(n·l, 0); the BRDF would carry it into a black pixel.
    let nn = dot(n, n);
    if (!(nn > 0.25 && nn < 4.0)) {
        n = up;
    }
    let nds = clamp(dot(n, s), -1.0, 1.0);
    let ndl = max(nds, 0.0);
    let su = clamp(dot(up, s), -1.0, 1.0);
    // Soften the terminator a little: light wraps where the air scatters.
    // It applies to diffuse and specular alike.
    let wrap = clamp((su + 0.08) / 1.08, 0.0, 1.0);
    var sun_rgb = vec3<f32>(smoothstep(0.0, 0.15, wrap));
    if (real_sky) {
        // At the shown height, so peaks keep the sun after the valleys. `p_w`
        // alone counts from the floating origin (the camera): its length
        // read ground more than a radius away as high above the air, and
        // white unreddened sunlight began there in a circle.
        sun_rgb = sun_light(pc_from_world(p_w, g.origin.xyz), s);
    }
    var diffuse = ndl;
    if (land && terrain) {
        // Rough ground: Burley diffuse (flatter under a high sun, no
        // plastic look) and the opposition surge. Not on the flat map,
        // where the view angle means nothing.
        // Bump normals can face away from a grazing view at the horizon;
        // keep n·v off zero there so the retro-reflection can't blow up.
        let ndv = max(dot(n, v), 0.2);
        let hv = s + v;
        let ldh = select(0.0, max(dot(s, normalize(hv)), 0.0), dot(hv, hv) > 1e-8);
        let burley = mix(1.0, brdf_burley(ndl, ndv, ldh, rough_l), 0.6);
        let rough_diffuse = burley * brdf_opposition(v, s, surge);
        diffuse = ndl * mix(rough_diffuse, 1.0, map);
        // Under a high sun slopes barely shade: the light on a slope falls
        // as 1 − cos(slope), second order, so noon seen from above reads
        // flat (owner, 2026-12-13). Overhead, darken by the slope's sine
        // (first order) and by the relief's hollows (`cavity`, the sky's
        // occlusion, here also on the sun), by the overhead slope contrast
        // (relief.toml, `g.cells.y` as f32 bits) times sin² of the sun's
        // height: none at a low sun, where shadows carry the relief.
        let level = max(su, 0.0);
        let o = bitcast<f32>(g.cells.y) * level * level * (1.0 - map);
        let nup = clamp(dot(n, up), 0.0, 1.0);
        let slope_sin = sqrt(max(1.0 - nup * nup, 0.0));
        diffuse *= max(1.0 - o * 0.5 * slope_sin, 0.2) * mix(1.0, cavity * cavity, min(o, 1.0));
        // A faint dielectric sheen (F0 0.04), only where the ground has one.
        if (sheen > 0.0) {
            spec = sheen * brdf_specular(n, v, s, rough_l, 0.04, extra_a2);
        }
        // Glints: rare, faint, fixed per ~100 m cell (never per frame, so
        // they can't flicker), and only where that cell is near the pixel.
        if (glint > 0.0) {
            let cells_per_r = bitcast<f32>(g.cells.w) / 100.0;
            let cell = vec3<i32>(floor(up * cells_per_r));
            let hsh = hash(cell);
            let near = band(cells_per_r, footprint);
            if (hsh > 0.996 && near > 0.0) {
                let jitter = normalize(n + 0.25 * (vec3<f32>(hash(cell + vec3<i32>(1, 0, 0)), hash(cell + vec3<i32>(0, 1, 0)), hash(cell + vec3<i32>(0, 0, 1))) - 0.5));
                spec += glint * near * 0.4 * pow(max(dot(jitter, normalize(s + v)), 0.0), 400.0);
            }
        }
    }
    // Ambient: base hemisphere floor (`g.camera.w`), physical directional
    // skylight from `skylut.rs` (single + multiple scattering), and
    // sun/sky-driven ground bounce off the surrounding terrain (DESIGN 35).
    let nu = clamp(dot(n, up), -1.0, 1.0);
    let facing = cavity * (0.5 + 0.5 * nu);
    let has_air = g.air.w > 0.0 && map < 0.5;
    let fallback_on = select(0.0, 1.0, g.detail.z < 0.5 || map >= 0.5);
    var sky_level = g.sun.w * 0.03 * smoothstep(-0.1, 0.3, su) * vec3<f32>(0.85, 0.92, 1.05) * select(0.0, 1.0, land) * fallback_on;
    var sky_fill = sky_level * facing;
    if (real_sky || (has_air && land)) {
        // The sky's own light (skylut.rs, single + multiple scattering):
        // blue by day, pink and violet in twilight, zero at night; directional
        // across land slopes. One row lookup and one `e_up` fetch shared by
        // both level-ground bounce and slope fill.
        let row = sky_row(su);
        let e_up = textureSampleLevel(sky_tex, sky_samp, vec3<f32>(0.5 / SKY_AZ, 0.5 / SKY_SLOTS, row), 0.0).rgb;
        let table_level = g.sun.w * SKY_FILL * e_up;
        let table_fill = g.sun.w * SKY_FILL * select(e_up * facing, sky_directional(nu, su, nds, cavity, e_up, row), land);
        if (real_sky) {
            sky_level = table_level;
            sky_fill = table_fill;
        } else {
            // Lit mode with an atmosphere: draw skylight from the sky table
            // on the lit hemisphere so close-up shadows respond to air and dust.
            sky_level = max(sky_level, table_level);
            sky_fill = max(sky_fill, table_fill);
        }
    }
    // Sun- and sky-driven ground bounce: bright snow/sand fills shadowed
    // slopes strongly; dark forest and deep ocean weakly. Flat map with
    // relief off stays untouched.
    let ground_light = g.sun.w * sun_rgb * max(su, 0.0) + sky_level;
    let regional_albedo = select(base, mix(in.color.rgb, base, 0.5), land && terrain);
    let bounce = brdf_ground_bounce(facing, regional_albedo, ground_light) * (1.0 - map * (1.0 - g.relief.z));
    let ambient = brdf_hemisphere(n, up, base, g.camera.w) + sky_fill + bounce;
    let light = ambient + g.sun.w * diffuse * sun_rgb;
    // Never NaN or runaway at grazing angles (a black or white speck).
    spec = select(clamp(spec, 0.0, 8.0), 0.0, spec != spec);
    // No sun glint on the flat map: the view angle means nothing there.
    var rgb = base * light + vec3<f32>(1.0, 0.95, 0.85) * spec * (1.0 - map) * g.sun.w * sun_rgb + sky_refl;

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
    if (land && in.fire_ice.x > 0.01 && g.detail.z > 0.5) {
        let night = (1.0 - smoothstep(-0.15, 0.02, dot(up, s))) * g.detail.z;
        rgb += wildfire(in.fire_ice.x, in.climate, up, east, north, footprint) * g.detail.y * night;
    }
    rgb = player_effects(rgb, up, footprint);
    if (g.topo.x > 0.0) {
        rgb = topo_overlay(rgb, in.tex_m.z, land, in.color.rgb);
    }
    // Aerial perspective: the air between the camera and this point dims it
    // and adds the light it scatters (air.wgsl), so distant ground fades
    // into the sky's colour, bluer by day, warmer toward the sun, ochre
    // with dust, and thick air hides the far hills. The sky (atmosphere
    // shell) leaves the ground to this, so haze isn't counted twice.
    if (g.air.w > 0.0 && map < 0.5 && !BENCH_NO_HAZE) {
        let cam = g.camera.xyz;
        let to = p_w - cam_w;
        let dist = length(to);
        let ray = to / max(dist, 1e-9);
        let span = air_sphere(cam, ray, g.air.w);
        let t0 = max(span.x, 0.0);
        let t1 = min(dist, span.y);
        if (span.x <= span.y && t1 > t0) {
            let air = air_make(normalize(g.sun.xyz), g.air.z, g.air.w, g.air_color.rgb, g.air.x, g.air.y);
            let sc = air_scatter(air, cam, ray, t0, t1, AIR_STEPS);
            let haze = air_tint(sc, g.air_color.rgb, mix(0.7, 1.0, g.detail.z), g.air_color.w, g.detail.z);
            rgb = rgb * sc.transmit + haze * (1.0 - map);
        }
    }
    return vec4<f32>(rgb, 1.0);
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

// The baked wave tile (noisetex.rs `wave_image`): one octave of trains
// along +u, repeating in u and v, looping in w. x crest height, yz slope.
// (`wave_tex`, `wave_samp`, `WAVE_TILE_WAVES`, and `WAVE_LOOP_CYCLES` are
// prepended by `shader_defs.rs`.)
// Wind directions the tile is laid along; a pixel blends the two nearest,
// so its coordinates never shear where the wind turns.
const WAVE_BINS: f32 = 16.0;

// One octave on one projection plane: `q` the position in the plane's axes
// (planet radii), `wd` the wind in them, `tile` the tile's size, `tt` the
// loop time. x crest, yz slope in the plane's axes.
fn wave_plane(q: vec2<f32>, wd: vec2<f32>, tile: f32, tt: f32, octave: i32) -> vec3<f32> {
    let ang = atan2(wd.y, wd.x) / 6.2832 * WAVE_BINS;
    let b0 = floor(ang);
    let f = ang - b0;
    var acc = vec3<f32>(0.0);
    for (var i = 0; i < 2; i = i + 1) {
        let bin = b0 + f32(i);
        let w = select(1.0 - f, f, i == 1);
        if (w < 0.01) {
            continue;
        }
        let a = bin / WAVE_BINS * 6.2832;
        let c = cos(a);
        let s = sin(a);
        // Each bin and octave its own part of the tile.
        let off = vec2<f32>(fract(0.618034 * bin + 0.31 * f32(octave)), fract(0.414214 * bin + 0.77 * f32(octave)));
        let uv = vec2<f32>(c * q.x + s * q.y, -s * q.x + c * q.y) / tile + off;
        let t = textureSampleLevel(wave_tex, wave_samp, vec3<f32>(uv, tt), 0.0);
        acc += w * vec3<f32>(t.x, c * t.y - s * t.z, s * t.y + c * t.z);
    }
    // Two independent fields blended keep the sea's energy.
    return acc * inverseSqrt(max((1.0 - f) * (1.0 - f) + f * f, 1e-4));
}

fn wind_waves(up: vec3<f32>, dir: vec3<f32>, speed: f32, footprint: f32, time: f32) -> Waves {
    var out: Waves;
    out.slope = vec3<f32>(0.0);
    out.resolved = 0.0;
    out.crest = 0.0;
    // Calm air, gentle seas; gales, steep ones.
    let sea_state = clamp(0.25 + speed / 12.0, 0.25, 2.0);
    let grow = smoothstep(3.0, 15.0, speed);
    // Projection planes (cube faces, blended where two meet): the plane
    // across the axis the point lies most along.
    let a = abs(up);
    var wf = a * a * a * a;
    wf = wf * wf;
    wf = wf / (wf.x + wf.y + wf.z);
    let wnorm = inverseSqrt(dot(wf, wf));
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
            let tile = wavelength * WAVE_TILE_WAVES;
            let tt = time * omega / (6.2832 * WAVE_LOOP_CYCLES);
            var h = 0.0;
            var g = vec3<f32>(0.0);
            for (var p = 0; p < 3; p = p + 1) {
                let w = wf[p];
                if (w < 0.02) {
                    continue;
                }
                // The plane's axes: the other two.
                let e1 = vec3<f32>(f32(p == 2), f32(p == 0), f32(p == 1));
                let e2 = vec3<f32>(f32(p == 1), f32(p == 2), f32(p == 0));
                let r = wave_plane(vec2<f32>(dot(up, e1), dot(up, e2)), vec2<f32>(dot(dir, e1), dot(dir, e2)), tile, tt, k);
                h += w * r.x;
                g += w * (e1 * r.y + e2 * r.z);
            }
            g = (g - up * dot(g, up)) * wnorm;
            out.slope += g * amp * fade;
            out.crest += h * wnorm * build * fade;
            crest_w += build * fade;
            out.resolved += amp * fade;
        }
        wavelength /= 2.4;
        omega *= 1.549;
        steep *= 0.75;
    }
    out.resolved = clamp(out.resolved / max(total, 1e-6), 0.0, 1.0);
    out.crest = out.crest / max(crest_w, 1e-6);
    return out;
}
