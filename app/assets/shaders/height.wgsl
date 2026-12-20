// Band 3 -> Band 0 limit surface (WGSL twin of `crates/sim-detail/src/height.rs`).
//
// Constants (`OCTAVE_FADE_LO` .. `HEIGHT_OCTAVE_MIN_EXP`) are injected from
// `sim_detail::height::wgsl_consts()`, and `pcg3` comes from `noise.wgsl`.

fn h_grad3(c: vec3<i32>, salt: u32) -> vec3<f32> {
    let h = pcg3(vec3<u32>(
        bitcast<u32>(c.x) + salt * 0x9e3779b9u,
        bitcast<u32>(c.y) + salt * 0x85ebca6bu,
        bitcast<u32>(c.z) + salt * 0xc2b2ae35u,
    ));
    return vec3<f32>(h) * (2.0 / 4294967295.0) - vec3<f32>(1.0);
}

fn gnoise_cell(cell: vec3<i32>, f: vec3<f32>, salt: u32) -> vec4<f32> {
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);

    let g000 = h_grad3(cell + vec3<i32>(0, 0, 0), salt);
    let g100 = h_grad3(cell + vec3<i32>(1, 0, 0), salt);
    let g010 = h_grad3(cell + vec3<i32>(0, 1, 0), salt);
    let g110 = h_grad3(cell + vec3<i32>(1, 1, 0), salt);
    let g001 = h_grad3(cell + vec3<i32>(0, 0, 1), salt);
    let g101 = h_grad3(cell + vec3<i32>(1, 0, 1), salt);
    let g011 = h_grad3(cell + vec3<i32>(0, 1, 1), salt);
    let g111 = h_grad3(cell + vec3<i32>(1, 1, 1), salt);

    let v000 = dot(g000, f - vec3<f32>(0.0, 0.0, 0.0));
    let v100 = dot(g100, f - vec3<f32>(1.0, 0.0, 0.0));
    let v010 = dot(g010, f - vec3<f32>(0.0, 1.0, 0.0));
    let v110 = dot(g110, f - vec3<f32>(1.0, 1.0, 0.0));
    let v001 = dot(g001, f - vec3<f32>(0.0, 0.0, 1.0));
    let v101 = dot(g101, f - vec3<f32>(1.0, 0.0, 1.0));
    let v011 = dot(g011, f - vec3<f32>(0.0, 1.0, 1.0));
    let v111 = dot(g111, f - vec3<f32>(1.0, 1.0, 1.0));

    let k0 = v000;
    let k1 = v100 - v000;
    let k2 = v010 - v000;
    let k3 = v001 - v000;
    let k4 = v000 - v100 - v010 + v110;
    let k5 = v000 - v010 - v001 + v011;
    let k6 = v000 - v100 - v001 + v101;
    let k7 = -v000 + v100 + v010 - v110 + v001 - v101 - v011 + v111;

    let val = k0 + k1 * u.x + k2 * u.y + k3 * u.z
        + k4 * u.x * u.y
        + k5 * u.y * u.z
        + k6 * u.z * u.x
        + k7 * u.x * u.y * u.z;

    let dg0 = g000;
    let dg1 = g100 - g000;
    let dg2 = g010 - g000;
    let dg3 = g001 - g000;
    let dg4 = g000 - g100 - g010 + g110;
    let dg5 = g000 - g010 - g001 + g011;
    let dg6 = g000 - g100 - g001 + g101;
    let dg7 = -g000 + g100 + g010 - g110 + g001 - g101 - g011 + g111;

    var d = dg0 + dg1 * u.x + dg2 * u.y + dg3 * u.z
        + dg4 * u.x * u.y
        + dg5 * u.y * u.z
        + dg6 * u.z * u.x
        + dg7 * u.x * u.y * u.z;
    d.x += du.x * (k1 + k4 * u.y + k6 * u.z + k7 * u.y * u.z);
    d.y += du.y * (k2 + k5 * u.z + k4 * u.x + k7 * u.z * u.x);
    d.z += du.z * (k3 + k6 * u.x + k5 * u.y + k7 * u.x * u.y);
    return vec4<f32>(val, d);
}

fn eval_height_split(
    int_m: vec3<i32>,
    frac_m: vec3<f32>,
    leaf_spacing_m: f32,
    roughness_m: f32,
    ridge: f32,
    rock: f32,
    age: f32,
    erode: f32,
    seed: u32,
    v_spacing_m: f32,
) -> vec4<f32> {
    if (roughness_m <= 0.0) {
        return vec4<f32>(0.0);
    }
    let leaf_m = max(leaf_spacing_m, 100.0);
    let soft = HEIGHT_RIDGE_SOFT + HEIGHT_RIDGE_SOFT_AGE * sqrt(max(age, 0.0));
    let hurst = mix(HEIGHT_HURST + 0.06, HEIGHT_HURST - 0.06, clamp(rock, 0.0, 1.0));
    let rough_ref_m = clamp(
        roughness_m * pow(HEIGHT_REF_WAVELENGTH_M / leaf_m, hurst),
        0.0,
        HEIGHT_ROUGH_RATIO_MAX * HEIGHT_REF_WAVELENGTH_M,
    );
    var sum_m = 0.0;
    var grad_m = vec3<f32>(0.0);
    var acc_slope2 = 0.0;

    var oct_idx = 0u;
    var oct_exp = HEIGHT_OCTAVE_MAX_EXP;
    loop {
        if (oct_exp < HEIGHT_OCTAVE_MIN_EXP) {
            break;
        }
        var lambda = 1.0;
        if (oct_exp >= 0) {
            lambda = f32(1u << u32(oct_exp));
        } else {
            lambda = 1.0 / f32(1u << u32(-oct_exp));
        }
        var w_fine = 1.0;
        if (v_spacing_m > 0.0) {
            w_fine = smoothstep(OCTAVE_FADE_LO * v_spacing_m, OCTAVE_FADE_HI * v_spacing_m, lambda);
        }
        if (w_fine <= 0.0) {
            break;
        }
        let w_coarse = 1.0 - smoothstep(LEAF_FADE_LO * leaf_m, LEAF_FADE_HI * leaf_m, lambda);
        if (w_coarse > 0.0) {
            let shift = fract(vec3<f32>(f32(oct_idx) * 0.3173, f32(oct_idx) * 0.7131, f32(oct_idx) * 0.5297));
            var cell = vec3<i32>(0);
            var frac = vec3<f32>(0.0);
            if (oct_exp >= 0) {
                let k = u32(oct_exp);
                let mask = i32((1u << k) - 1u);
                let inv = 1.0 / f32(1u << k);
                let base = int_m >> vec3<u32>(k);
                let rem = vec3<f32>(int_m & vec3<i32>(mask));
                let q = (rem + frac_m) * inv + shift;
                let fl = floor(q);
                cell = base + vec3<i32>(fl);
                frac = q - fl;
            } else {
                let m = u32(-oct_exp);
                let scale = f32(1u << m);
                let base = int_m << vec3<u32>(m);
                let q = frac_m * scale + shift;
                let fl = floor(q);
                cell = base + vec3<i32>(fl);
                frac = q - fl;
            }
            let salt = seed + oct_idx * 131u;
            let nd = gnoise_cell(cell, frac, salt);
            let inv_lambda = 1.0 / lambda;
            let dn = nd.yzw * inv_lambda;
            // At least `HEIGHT_CREST_SPACINGS` vertices wide, so the mesh can carry the crest.
            let crest = HEIGHT_CREST_SPACINGS * v_spacing_m * inv_lambda;
            let an = sqrt(nd.x * nd.x + soft * soft + crest * crest);
            let v = mix(nd.x, HEIGHT_RIDGE_MEAN - 2.0 * an, ridge);
            let dv_scale = mix(1.0, -2.0 * (nd.x / an), ridge);
            let dv = dn * dv_scale;

            let diff_x = HEIGHT_REF_WAVELENGTH_M / max(lambda, 0.5);
            let diffuse = max(exp(-age * 0.015 * sqrt(diff_x)), 0.35);
            let damp = 1.0 / (1.0 + erode * HEIGHT_ERODE_WEIGHT * acc_slope2);
            let spec = pow(lambda / HEIGHT_REF_WAVELENGTH_M, hurst);
            let amp_m = HEIGHT_AMP_GAIN * rough_ref_m * spec;
            let w = amp_m * w_fine * w_coarse * diffuse * damp;

            sum_m += w * v;
            let g_step = w * dv;
            grad_m += g_step;
            acc_slope2 += dot(g_step, g_step);
        }
        oct_idx += 1u;
        oct_exp -= 1;
    }

    return vec4<f32>(sum_m, grad_m);
}
