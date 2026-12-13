// Shared noise for the globe shaders: gradient (Perlin) noise with analytic
// derivatives for terrain, and hashed value noise for sparkle and lights.
// docs/deprecated/globe-surface-texture.md. The Rust twin is crates/sim/src/detail.rs
// (same hash, gradients and f32 arithmetic); the app's `detail_parity`
// test compares the two on the GPU. Change both together.

fn pcg3(v_in: vec3<u32>) -> vec3<u32> {
    var v = v_in * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}

fn hash(c: vec3<i32>) -> f32 {
    let h = pcg3(bitcast<vec3<u32>>(c));
    return f32(h.x & 0xffffffu) / 16777215.0;
}

// Value noise in [0, 1] with quintic smoothing.
fn vnoise(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = mix(mix(hash(i), hash(i + vec3<i32>(1, 0, 0)), u.x),
                mix(hash(i + vec3<i32>(0, 1, 0)), hash(i + vec3<i32>(1, 1, 0)), u.x), u.y);
    let b = mix(mix(hash(i + vec3<i32>(0, 0, 1)), hash(i + vec3<i32>(1, 0, 1)), u.x),
                mix(hash(i + vec3<i32>(0, 1, 1)), hash(i + vec3<i32>(1, 1, 1)), u.x), u.y);
    return mix(a, b, u.z);
}


// One of the 12 cube-edge gradients for lattice point `c` (improved Perlin):
// h / 4 picks the zero axis, bit 0 and bit 1 the two signs.
fn grad12(c: vec3<i32>) -> vec3<f32> {
    let h = pcg3(bitcast<vec3<u32>>(c)).x % 12u;
    let s1 = select(1.0, -1.0, (h & 1u) != 0u);
    let s2 = select(1.0, -1.0, (h & 2u) != 0u);
    let group = h >> 2u;
    return select(select(vec3<f32>(0.0, s1, s2), vec3<f32>(s1, 0.0, s2), group == 1u), vec3<f32>(s1, s2, 0.0), group == 0u);
}

// Gradient noise with quintic fade: x = value (about −1 … 1, std ≈ 0.27),
// yzw = its gradient. Analytic, so a bump needs one evaluation, not three.
fn gnoise(p: vec3<f32>) -> vec4<f32> {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let ga = grad12(i);
    let gb = grad12(i + vec3<i32>(1, 0, 0));
    let gc = grad12(i + vec3<i32>(0, 1, 0));
    let gd = grad12(i + vec3<i32>(1, 1, 0));
    let ge = grad12(i + vec3<i32>(0, 0, 1));
    let gf = grad12(i + vec3<i32>(1, 0, 1));
    let gg = grad12(i + vec3<i32>(0, 1, 1));
    let gh = grad12(i + vec3<i32>(1, 1, 1));
    let va = dot(ga, f);
    let vb = dot(gb, f - vec3<f32>(1.0, 0.0, 0.0));
    let vc = dot(gc, f - vec3<f32>(0.0, 1.0, 0.0));
    let vd = dot(gd, f - vec3<f32>(1.0, 1.0, 0.0));
    let ve = dot(ge, f - vec3<f32>(0.0, 0.0, 1.0));
    let vf = dot(gf, f - vec3<f32>(1.0, 0.0, 1.0));
    let vg = dot(gg, f - vec3<f32>(0.0, 1.0, 1.0));
    let vh = dot(gh, f - vec3<f32>(1.0, 1.0, 1.0));
    let k1 = vb - va;
    let k2 = vc - va;
    let k3 = ve - va;
    let k4 = va - vb - vc + vd;
    let k5 = va - vc - ve + vg;
    let k6 = va - vb - ve + vf;
    let k7 = -va + vb + vc - vd + ve - vf - vg + vh;
    let v = va + k1 * u.x + k2 * u.y + k3 * u.z + k4 * u.x * u.y + k5 * u.y * u.z + k6 * u.z * u.x + k7 * u.x * u.y * u.z;
    let g = ga + u.x * (gb - ga) + u.y * (gc - ga) + u.z * (ge - ga)
        + u.x * u.y * (ga - gb - gc + gd)
        + u.y * u.z * (ga - gc - ge + gg)
        + u.z * u.x * (ga - gb - ge + gf)
        + u.x * u.y * u.z * (-ga + gb + gc - gd + ge - gf - gg + gh)
        + du * vec3<f32>(k1 + k4 * u.y + k6 * u.z + k7 * u.y * u.z,
                         k2 + k5 * u.z + k4 * u.x + k7 * u.z * u.x,
                         k3 + k6 * u.x + k5 * u.y + k7 * u.x * u.y);
    return vec4<f32>(v, g);
}

// OCTAVE_ROT (the per-octave rotation), GN_FREQ and GN_GAIN (gradient
// noise matched to the old value noise's feature size and spread) and the
// fractal sums' octave constants are generated from sim::detail and put in
// front of this file (effects.rs `globe_wgsl`).

// Cellular (Worley) noise: distances to the nearest and second-nearest
// jittered feature points, x = F1, y = F2, in lattice units (F2 − F1 is
// near 0 on the borders between cells: cracks, joints, salt polygons).
// 27-cell search, so use it only in the near bands.
fn worley(p: vec3<f32>) -> vec2<f32> {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    var f1 = 8.0;
    var f2 = 8.0;
    for (var z = -1; z <= 1; z = z + 1) {
        for (var y = -1; y <= 1; y = y + 1) {
            for (var x = -1; x <= 1; x = x + 1) {
                let o = vec3<i32>(x, y, z);
                let h = pcg3(bitcast<vec3<u32>>(i + o) ^ vec3<u32>(0x9e3779b9u));
                let j = vec3<f32>(h & vec3<u32>(0xffffu)) / 65535.0;
                let d = vec3<f32>(o) + j - f;
                let dd = dot(d, d);
                if (dd < f1) {
                    f2 = f1;
                    f1 = dd;
                } else if (dd < f2) {
                    f2 = dd;
                }
            }
        }
    }
    return sqrt(vec2<f32>(f1, f2));
}

// Cheaper cellular noise: the 2×2×2 cells nearest the point instead of
// 27, with feature points jittered only within the middle half of their
// cell, so the nearest and second-nearest are almost always among them.
// Same output as `worley`.
fn worley8(p: vec3<f32>) -> vec2<f32> {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let side = vec3<i32>(select(vec3<f32>(0.0), vec3<f32>(-1.0), f < vec3<f32>(0.5)));
    var f1 = 8.0;
    var f2 = 8.0;
    for (var k = 0; k < 8; k = k + 1) {
        let o = side + vec3<i32>(k & 1, (k >> 1u) & 1, (k >> 2u) & 1);
        let h = pcg3(bitcast<vec3<u32>>(i + o) ^ vec3<u32>(0x9e3779b9u));
        let j = 0.25 + 0.5 * vec3<f32>(h & vec3<u32>(0xffffu)) / 65535.0;
        let d = vec3<f32>(o) + j - f;
        let dd = dot(d, d);
        if (dd < f1) {
            f2 = f1;
            f1 = dd;
        } else if (dd < f2) {
            f2 = dd;
        }
    }
    return sqrt(vec2<f32>(f1, f2));
}

// ------------------------------------------------ shared fractal / LoD twins

// Octave weight 0–1 for features at `freq` (cycles per planet radius) at
// spacing/footprint `fp` (radians): 1 down to wavelength 4·fp, fading to 0
// at 2·fp (Nyquist). Shared by vertex displacement and fragment shading.
fn band(freq: f32, fp: f32) -> f32 {
    return clamp(2.0 - freq * fp / FBM_NYQUIST, 0.0, 1.0);
}

// Value-noise fractal sum (smooth only), with explicit noise seed: shared by
// vertex and fragment coastlines (`coast_fbm_s`).
fn fbm_v_s(p: vec3<f32>, base: f32, footprint: f32, seed: f32) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var freq = base;
    let limit = VFBM_NYQUIST / max(footprint, 1e-7);
    for (var i = 0; i < FBM_OCTAVES; i = i + 1) {
        let fade = clamp(2.0 - freq / limit, 0.0, 1.0);
        if (fade <= 0.0) {
            break;
        }
        let n = vnoise(p * freq + vec3<f32>(f32(i) * FBM_SHIFT + seed));
        sum += amp * fade * (n * 2.0 - 1.0);
        amp *= 0.5;
        freq *= FBM_LACUNARITY;
    }
    return sum;
}

// Domain-warped coastline noise (value noise, explicit seed): shared by
// CDLOD tile vertex shaping (`globe_vertex.wesl`) and legacy fragment
// coastlines (`globe.wgsl`). Twin: `sim::detail::coast_fbm`.
fn coast_fbm_s(p: vec3<f32>, footprint: f32, seed: f32) -> f32 {
    let fw = max(footprint, COAST_WARP_FOOTPRINT);
    let q = p + COAST_WARP * vec3<f32>(
        fbm_v_s(p, COAST_WARP_BASE, fw, seed),
        fbm_v_s(p + COAST_WARP_OFFSET1, COAST_WARP_BASE, fw, seed),
        fbm_v_s(p + COAST_WARP_OFFSET2, COAST_WARP_BASE, fw, seed));
    var sum = 0.0;
    var amp = COAST_AMP;
    var freq = COAST_BASE;
    let limit = VFBM_NYQUIST / max(footprint, 1e-7);
    for (var i = 0; i < FBM_OCTAVES; i = i + 1) {
        let fade = clamp(2.0 - freq / limit, 0.0, 1.0);
        if (fade <= 0.0) {
            break;
        }
        let n = vnoise(q * freq + vec3<f32>(f32(i) * COAST_SHIFT + seed + COAST_SALT));
        sum += amp * fade * (n * 2.0 - 1.0);
        amp *= COAST_GAIN;
        freq *= COAST_LACUNARITY;
    }
    return sum;
}

// Output of `disp_recipe`: dimensionless zero-mean height `h`, its analytic
// gradient `grad` (per radian), and `acc2 = dot(acc, acc)` for handing off
// Quilez erosion damping to the fragment shader's `fbm_recipe_split`.
struct DispSample {
    h: f32,
    grad: vec3<f32>,
    acc2: f32,
};

// Displaced coarse relief octaves using ALU `gnoise` (twin-exact to ~1e-6
// with `sim::detail::disp_recipe`). Evaluates octaves coarser than
// `v_spacing` (`band(freq, v_spacing) > 0`), with zero-mean ridged crests.
fn disp_recipe(p: vec3<f32>, base: f32, v_spacing: f32, ridge: f32, rock: f32, age: f32, erode: f32, seed: f32) -> DispSample {
    if (v_spacing <= 0.0) {
        return DispSample(0.0, vec3<f32>(0.0), 0.0);
    }
    var sum = 0.0;
    var grad = vec3<f32>(0.0);
    var acc = vec3<f32>(0.0);
    var amp = 0.5;
    var freq = base;
    var m = mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
    let gain = mix(0.5, RECIPE_ROCK_GAIN, rock);
    let soft = RECIPE_SOFT + RECIPE_SOFT_AGE * sqrt(max(age, 0.0));
    for (var i = 0; i < FBM_OCTAVES; i = i + 1) {
        let fade = band(freq, v_spacing);
        if (fade <= 0.0) {
            break;
        }
        let k = freq * GN_FREQ;
        let nd = gnoise(m * p * k + vec3<f32>(f32(i) * FBM_SHIFT + seed)) * GN_GAIN;
        let dn = transpose(m) * nd.yzw * k;
        let an = sqrt(nd.x * nd.x + soft * soft);
        let v = mix(nd.x, RECIPE_RIDGE_MEAN - 2.0 * an, ridge);
        let dv = mix(dn, -2.0 * (nd.x / an) * dn, ridge);
        let fa = freq / RECIPE_DIFFUSE_FREQ;
        let diffuse = max(exp(-age * fa * fa * RECIPE_DIFFUSE_RATE), RECIPE_DIFFUSE_FLOOR);
        let damp = 1.0 / (1.0 + erode * RECIPE_ERODE * dot(acc, acc));
        let w = amp * fade * diffuse * damp;
        sum += w * v;
        grad += w * dv;
        acc += w * dv / base;
        amp *= gain;
        freq *= FBM_LACUNARITY;
        m = OCTAVE_ROT * m;
    }
    return DispSample(sum, grad, dot(acc, acc));
}
