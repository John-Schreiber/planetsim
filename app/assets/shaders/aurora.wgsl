// The aurora: curtains of light round the magnetic poles, summed along the
// line of sight through their layer (85 to 340 km over the ground, in km
// scaled to the planet's radius) and added to the sky by atmosphere.wgsl
// after the shell's edge fade. Appended to atmosphere.wgsl, after the
// constants and the wave functions of `aurora::wgsl_consts()` (aurora.rs),
// which hold every number named AURORA_* and the fold and glow waves.
//
// The oval lies at about 67° magnetic latitude at midnight and 77° at
// noon, pushed toward the equator in storms. A sample's position in it:
// its angle from the nearest magnetic pole and its local-time angle `psi`
// round the axis (0 at midnight, from the sun's direction). The curtains are
// thin sheets, a few km thick and the layer's height tall, standing on lines
// folded by slow travelling waves (two sheets side by side), inside a faint
// broad glow. Samples along the ray find where it crosses a sheet (the
// offset from the sheet changes sign) and add the sheet's light there, its
// thickness integrated exactly (a ray along a sheet sees a long streak, as
// from orbit at the limb); so thin sheets neither alias nor need many
// samples. Along the oval the brightness drifts unevenly, a substorm now
// and then adds a brightening that spreads from near midnight, and fine rays
// run up the field from a small baked texture. Height sets the colour: a
// violet and pink hem at the sharp lower edge, green above it, red high up;
// the mix follows the air (oxygen, nitrogen, other), the whole layer's
// height its pressure.
//
// Cost: rays that never come near an oval, or only see the lit side,
// leave after five probes; others take AURORA_SAMPLES samples spread over
// the two stretches of the ray inside the layer (it passes below the layer's
// bottom twice, in and out), the ends of each included.

@group(3) @binding(13) var aurora_tex: texture_2d<f32>;
@group(3) @binding(14) var aurora_samp: sampler;

const AURORA_GREEN: vec3<f32> = vec3<f32>(0.10, 1.00, 0.22);
const AURORA_RED: vec3<f32> = vec3<f32>(1.00, 0.045, 0.02);
const AURORA_VIOLET: vec3<f32> = vec3<f32>(0.30, 0.12, 1.00);
const AURORA_PINK: vec3<f32> = vec3<f32>(1.00, 0.12, 0.55);
const AURORA_HAZE: vec3<f32> = vec3<f32>(0.30, 0.22, 0.55);

fn sq(x: f32) -> f32 {
    return x * x;
}

// The ray's distance for fraction `x` (0 … 1) of the path inside the layer:
// `la` long from `a0`, then the second stretch from `b0`.
fn aurora_at(x: f32, a0: f32, la: f32, b0: f32, len: f32) -> f32 {
    let d = x * len;
    return select(b0 + (d - la), a0 + d, d < la);
}

struct AuroraGeo {
    // Colatitude from the nearest magnetic pole, rad; local-time angle.
    theta: f32,
    psi: f32,
    // Which pole: +1 north (along the axis), −1 south.
    hs: f32,
    // Height over the ground, km, with the layer's shift for the air.
    h_km: f32,
    night: f32,
};

fn aurora_geo(p: vec3<f32>, axis: vec3<f32>, mid: vec3<f32>, e2: vec3<f32>, sun: vec3<f32>) -> AuroraGeo {
    let r = length(p);
    let ph = p / r;
    let c = dot(ph, axis);
    var g: AuroraGeo;
    g.theta = acos(min(abs(c), 1.0));
    g.hs = select(-1.0, 1.0, c >= 0.0);
    let q = ph - axis * c;
    g.psi = atan2(dot(q, e2) * g.hs, dot(q, mid));
    g.h_km = (r - 1.0) * atmo.aurora_geo.x - atmo.aurora_geo.y;
    // Night at the foot of the field line: the sun below the horizon there.
    g.night = 1.0 - smoothstep(-0.15, 0.02, dot(ph, sun));
    return g;
}

// Offsets (rad of colatitude) from the two sheets and the broad glow's
// centre line: x the main sheet, y the second, poleward of it.
fn aurora_offsets(g: AuroraGeo, t: f32) -> vec2<f32> {
    let storm = atmo.aurora_air.w;
    let centre = AURORA_OVAL_MID + AURORA_OVAL_SWING * cos(g.psi) + AURORA_STORM_SHIFT * storm + atmo.aurora_time.y;
    let line = g.theta - centre;
    return vec2<f32>(line - aurora_fold(g.psi, t), line + AURORA_SHEET_GAP - aurora_fold(g.psi + 1.9, t + 40.0));
}

// The light a point of a sheet gives, per unit of its thickness: colour from
// height and the air, brightness along the oval, substorms, fine rays.
// `foot`: the size of a pixel there, km; `rays` 0 leaves them out.
fn aurora_emit(g: AuroraGeo, foot: f32, rays_on: f32) -> vec3<f32> {
    let storm = atmo.aurora_air.w;
    let t = atmo.aurora_time.x;
    let wo = atmo.aurora_air.x;
    let wn = atmo.aurora_air.y;
    let wx = atmo.aurora_air.z;
    let rkm = atmo.aurora_geo.x;
    // Substorm of this hemisphere: a brightening round its centre.
    let sub = select(atmo.aurora_south, atmo.aurora_north, g.hs > 0.0);
    var dpsi = abs(g.psi - sub.x);
    dpsi = min(dpsi, 6.2831853 - dpsi);
    let sub_gain = 1.0 + sub.z * exp(-(dpsi * dpsi) / (sub.y * sub.y));
    let bright = aurora_glow(g.psi, t) * sub_gain * g.night;
    let hard = clamp(0.7 * storm + 0.3 * (sub_gain - 1.0), 0.0, 1.0);

    // Fine rays up the field, along the curtain.
    var rays = 1.0;
    var coarse = 0.5;
    var top = 0.5;
    if (rays_on > 0.0) {
        let arc_km = g.psi * rkm * sin(g.theta);
        let uv = vec2<f32>(arc_km / AURORA_RAY_TILE_KM + t * 0.0006, g.h_km * 0.004);
        let tex = textureSampleLevel(aurora_tex, aurora_samp, uv, 0.0);
        coarse = tex.r;
        top = tex.g;
        let fine = textureSampleLevel(aurora_tex, aurora_samp, uv * vec2<f32>(5.0, 1.7) + vec2<f32>(0.37, 0.0), 0.0).b;
        let k_coarse = 1.0 - smoothstep(4.0, 24.0, foot);
        let k_fine = 1.0 - smoothstep(1.0, 5.0, foot);
        // Patches along the curtain, tens of km across, brighter and dimmer.
        let blotch = textureSampleLevel(aurora_tex, aurora_samp, vec2<f32>(arc_km / (AURORA_RAY_TILE_KM * 6.0) + 0.31, 0.5 + t * 0.0004), 0.0).r;
        let k_blotch = 1.0 - smoothstep(40.0, 200.0, foot);
        rays = mix(1.0, 0.4 + 1.2 * blotch, k_blotch) * mix(1.0, 0.12 + 1.6 * coarse * coarse, k_coarse) * mix(1.0, 0.55 + 0.9 * fine, k_fine);
        coarse = mix(0.5, coarse, k_coarse);
        top = mix(0.5, top, k_coarse);
    }

    // Height: the lower edge is ragged with the rays.
    let h = g.h_km + (coarse - 0.5) * 12.0;
    let green = smoothstep(94.0, 106.0, h) * exp(-max(h - 112.0, 0.0) / 48.0);
    let red = smoothstep(135.0, 215.0, h) * exp(-max(h - 250.0, 0.0) / 100.0) * (0.10 + 0.45 * storm) * (1.0 - smoothstep(270.0, 340.0, h));
    let hem = exp(-sq((h - 98.0) / 6.0)) * (0.3 + 0.9 * hard);
    let pink = exp(-sq((h - 90.0) / 5.0)) * hard * 0.6;
    let blue = smoothstep(92.0, 110.0, h) * exp(-max(h - 118.0, 0.0) / 65.0) * (1.0 - 0.85 * wo);
    let haze = smoothstep(95.0, 130.0, h) * exp(-max(h - 140.0, 0.0) / 80.0);

    // Each ray reaches its own height.
    let reach = mix(1.0, 1.0 - smoothstep(110.0 + 200.0 * top, 170.0 + 200.0 * top, h), 0.7);
    let colour = reach * (wo * (AURORA_GREEN * green + AURORA_RED * red)
        + wn * (AURORA_VIOLET * (hem + 0.55 * blue) + AURORA_PINK * pink)
        + wx * AURORA_HAZE * haze);
    return colour * (bright * rays);
}

// The aurora's light along `ray` from `cam` (planet centre at the origin,
// radii): `px` the pixel's angle (rad). Zero
// where the ray misses the layer or the oval, or where the ground's own
// shader draws.
fn aurora_light(cam: vec3<f32>, ray: vec3<f32>, px: f32) -> vec3<f32> {
    let strength = atmo.aurora_axis.w;
    if (strength <= 0.0) {
        return vec3<f32>(0.0);
    }
    let rkm = atmo.aurora_geo.x;
    let outer = air_sphere(cam, ray, atmo.aurora_geo.w);
    if (outer.x > outer.y || outer.y <= 0.0) {
        return vec3<f32>(0.0);
    }
    let inner = air_sphere(cam, ray, atmo.aurora_geo.z);
    let a0 = max(outer.x, 0.0);
    let a1 = outer.y;
    var e0 = a1;
    var e1 = a1;
    if (inner.x <= inner.y && inner.y > a0) {
        e0 = clamp(inner.x, a0, a1);
        e1 = clamp(inner.y, a0, a1);
    }
    let la = e0 - a0;
    let len = la + (a1 - e1);
    if (len <= 1e-6) {
        return vec3<f32>(0.0);
    }
    let axis = atmo.aurora_axis.xyz;
    let sun = normalize(atmo.sun.xyz);
    let cos_far = cos(min(AURORA_OVAL_MAX + atmo.aurora_time.y, 1.5));
    // Five probes: far from both poles, or all in daylight, and we are done.
    var near = false;
    var dark = false;
    for (var i = 0; i < 5; i = i + 1) {
        let p = normalize(cam + ray * aurora_at(0.25 * f32(i), a0, la, e1, len));
        near = near || abs(dot(p, axis)) > cos_far;
        dark = dark || dot(p, sun) < 0.3;
    }
    if (!(near && dark)) {
        return vec3<f32>(0.0);
    }

    let storm = atmo.aurora_air.w;
    let t = atmo.aurora_time.x;
    // Local time: midnight is the direction from the sun, round the axis.
    var s_perp = sun - axis * dot(sun, axis);
    if (dot(s_perp, s_perp) < 1e-8) {
        s_perp = cross(axis, vec3<f32>(0.0, 0.0, 1.0));
    }
    let mid = -normalize(s_perp);
    let e2 = cross(axis, mid);
    let sigma = vec2<f32>(AURORA_SHEET_WIDTH + AURORA_SHEET_WIDTH_STORM * storm, 0.8 * AURORA_SHEET_WIDTH);
    let sheet_gain = vec2<f32>(1.0, 0.55) * AURORA_SHEET_GAIN;
    let halo_width = AURORA_HALO_WIDTH + AURORA_HALO_WIDTH_STORM * storm;
    var sheets = vec3<f32>(0.0);
    var halo = vec3<f32>(0.0);
    var prev = vec2<f32>(0.0);
    var prev_d = 0.0;
    var prev_ok = false;
    var prev_seg = true;
    // Samples per stretch, in proportion to its length, ends included (a
    // sheet is found between samples, so none may be missed at the layer's
    // bottom or top).
    let lb = len - la;
    var n1 = i32(round(f32(AURORA_SAMPLES) * la / len));
    if (la > 1e-6 && lb > 1e-6) {
        n1 = clamp(n1, 2, AURORA_SAMPLES - 2);
    } else if (la <= 1e-6) {
        n1 = 0;
    } else {
        n1 = AURORA_SAMPLES;
    }
    let n2 = AURORA_SAMPLES - n1;
    let step = len / f32(AURORA_SAMPLES);
    for (var i = 0; i < AURORA_SAMPLES; i = i + 1) {
        let seg = i < n1;
        let d = select(e1 + lb * f32(i - n1) / f32(max(n2 - 1, 1)), a0 + la * f32(i) / f32(max(n1 - 1, 1)), seg);
        let p = cam + ray * d;
        let g = aurora_geo(p, axis, mid, e2, sun);
        if (g.theta > AURORA_OVAL_MAX + atmo.aurora_time.y || g.night <= 0.0) {
            prev_ok = false;
            continue;
        }
        let off = aurora_offsets(g, t);
        let foot = d * rkm * px;
        // The broad faint glow round the oval.
        let hw = AURORA_HALO_GAIN * exp(-sq(off.x / halo_width));
        if (hw > 0.004) {
            halo += aurora_emit(g, foot, 0.0) * (hw * step);
        }
        // Where the ray crosses a sheet between the last sample and this one.
        if (prev_ok && seg == prev_seg) {
            for (var k = 0; k < 2; k = k + 1) {
                let a = prev[k];
                let b = off[k];
                if (a * b < 0.0) {
                    let f = a / (a - b);
                    let dc = mix(prev_d, d, f);
                    let gc = aurora_geo(cam + ray * dc, axis, mid, e2, sun);
                    // Thickness integrated: sigma·√π over the sheet's slope
                    // along the ray, capped (a ray along a sheet sees a long
                    // streak, not an endless one).
                    let area = sigma[k] * 1.7724539;
                    let slope = abs(b - a) / max(d - prev_d, 1e-6);
                    let w = area / sqrt(slope * slope + sq(area / AURORA_STREAK_MAX));
                    sheets += aurora_emit(gc, dc * rkm * px, 1.0) * (w * sheet_gain[k]);
                }
            }
        }
        prev = off;
        prev_d = d;
        prev_ok = true;
        prev_seg = seg;
    }
    return (sheets + halo) * (rkm / AURORA_ANCHOR_KM) * strength * (0.8 + 0.6 * storm) * AURORA_GAIN;
}
