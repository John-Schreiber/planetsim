// The aurora: curtains of light round the magnetic poles, drawn as geometry.
//
// Four strips stand on the oval, two thin sheets in each hemisphere, from
// 70 km to 340 km over the ground (km scaled to the planet's radius). The
// mesh (aurora.rs `strip_mesh`) is static: each vertex only says how far
// along the oval it is (local-time angle psi), how high, and which strip. This
// vertex shader puts it where the oval is now: the table of `aurora::line_table`
// gives each sheet's colatitude and slope by psi (the main line of the oval
// plus the slow travelling folds), a cubic between its bins. The sheet's
// normal comes from the analytic tangent, so it has no facets.
//
// The fragment shader gives a point of a sheet its light: colour by height
// and the air (a violet hem at the lower edge, green, red tops), brightness
// along the oval (slow waves, substorms), and fine rays from a baked texture.
// A thin sheet seen along its plane is brighter by 1/|cos| of the angle
// between the line of sight and its normal (a long path through it), softly
// capped. The light is dimmed and reddened by the air between the sheet and
// the eye (a few samples of the exponential air: the horizon is dim and red).
// The material adds the result (depth tested, never written): terrain and
// the planet hide it, and over the planet's dark side it shows.
//
// Local time: midnight is the direction from the sun, round the magnetic axis.
// Every number named AURORA_* comes from aurora.rs, prepended.

import bevy_pbr::render::view_transformations::position_world_to_clip;

// @aurora-consts

struct Aurora {
    // Camera position (planet-centred, radii).
    camera: vec4<f32>,
    // Floating origin offset (radii, Bevy axes).
    origin: vec4<f32>,
    // Toward the sun.
    sun: vec4<f32>,
    // Magnetic axis; w overall brightness (0: nothing is drawn).
    axis: vec4<f32>,
    // Colour mix of the air: oxygen, nitrogen, other; w storm level.
    air: vec4<f32>,
    // Planet radius km, layer height shift km, tiles of the ray texture round the oval.
    geo: vec4<f32>,
    // App time s.
    time: vec4<f32>,
    // Air's optical depth straight up (rgb) and its scale height (radii).
    tau: vec4<f32>,
    // The oval by local time: per bin, (colatitudes of the two sheets and
    // their slopes), then (brightness factor north and south, and each
    // one's substorm extra).
    tab: array<vec4<f32>, AURORA_TABLE_N * 2u>,
    // Colour by height (aurora.rs `colour_lut`): at hardness 0, then at 1.
    lut: array<vec4<f32>, AURORA_LUT_N * 2u>,
};

@group(3) @binding(0) var<uniform> aur: Aurora;
@group(3) @binding(1) var aurora_tex: texture_2d<f32>;
@group(3) @binding(2) var aurora_samp: sampler;

const PI: f32 = 3.14159265;
const TAU: f32 = 6.28318531;

fn sq(x: f32) -> f32 {
    return x * x;
}

struct Vertex {
    // x along the oval (0 … 1), y up the strip (0 … 1), z which strip.
    @location(0) pos: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    // Planet-centred position, radii.
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // The point's direction from the planet's centre, with its foot on the ground.
    @location(2) foot: vec3<f32>,
    // Local-time angle, height km (the layer's shift taken out), 0.
    @location(3) coord: vec3<f32>,
    // Hemisphere sign (+1 north) and sheet (0 main, 1 second).
    @location(4) @interpolate(flat) kind: vec2<f32>,
    // The light that survives the air between the eye and this point.
    @location(5) transmit: vec3<f32>,
};

// The two sheets' colatitudes (xy) and slopes (zw) at local-time angle psi:
// a cubic Hermite between the table's bins.
fn aurora_sheets(psi: f32) -> vec4<f32> {
    let f = (psi + PI) / TAU * AURORA_TABLE_BINS;
    let i0 = u32(floor(f)) % AURORA_TABLE_N;
    let i1 = (i0 + 1u) % AURORA_TABLE_N;
    let w = f - floor(f);
    let h = TAU / AURORA_TABLE_BINS;
    let a = aur.tab[2u * i0];
    let b = aur.tab[2u * i1];
    let w2 = w * w;
    let w3 = w2 * w;
    let value = (2.0 * w3 - 3.0 * w2 + 1.0) * a.xy + (w3 - 2.0 * w2 + w) * h * a.zw
        + (-2.0 * w3 + 3.0 * w2) * b.xy + (w3 - w2) * h * b.zw;
    let slope = ((6.0 * w2 - 6.0 * w) * a.xy + (3.0 * w2 - 4.0 * w + 1.0) * h * a.zw
        + (-6.0 * w2 + 6.0 * w) * b.xy + (3.0 * w2 - 2.0 * w) * h * b.zw) / h;
    return vec4<f32>(value, slope);
}

// The brightness along the oval, with the substorm in it (x for the north,
// y the south), and the substorm's extra (z, w): linear between bins.
fn aurora_bright(psi: f32) -> vec4<f32> {
    let f = (psi + PI) / TAU * AURORA_TABLE_BINS;
    let i0 = u32(floor(f)) % AURORA_TABLE_N;
    let i1 = (i0 + 1u) % AURORA_TABLE_N;
    return mix(aur.tab[2u * i0 + 1u], aur.tab[2u * i1 + 1u], f - floor(f));
}

// How much of the light survives the air between the eye and a point
// `dist` away (radii) along `ray`: the air's few scale heights near the
// ground, a few samples of its exponential density.
fn aurora_transmit(cam: vec3<f32>, ray: vec3<f32>, dist: f32) -> vec3<f32> {
    let hh = aur.tau.w;
    let top = 1.0 + 9.0 * hh;
    let b = dot(cam, ray);
    let disc = b * b - (dot(cam, cam) - top * top);
    if (disc <= 0.0) {
        return vec3<f32>(1.0);
    }
    let root = sqrt(disc);
    let s0 = max(-b - root, 0.0);
    let s1 = min(-b + root, dist);
    if (s1 <= s0) {
        return vec3<f32>(1.0);
    }
    let ds = (s1 - s0) / 8.0;
    var column = 0.0;
    for (var i = 0; i < 8; i = i + 1) {
        let p = cam + ray * (s0 + (f32(i) + 0.5) * ds);
        column += exp(-(length(p) - 1.0) / hh);
    }
    return exp(-aur.tau.rgb * (column * ds / hh));
}

@vertex
fn vertex(v: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let strip_id = u32(round(v.pos.z));
    // The ribbon is for seeing the oval from above: from under it (the
    // ground, an aircraft's height) it would only wash the whole sky.
    let seen_from = smoothstep(AURORA_RIBBON_KM, AURORA_RIBBON_KM + 100.0, (length(aur.camera.xyz) - 1.0) * aur.geo.x);
    if (aur.axis.w <= 0.0 || (strip_id >= 4u && seen_from <= 0.0)) {
        // Off (or a ribbon seen from under it): every vertex at one point, so
        // no triangle is drawn.
        out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.world = vec3<f32>(0.0);
        out.normal = vec3<f32>(0.0);
        out.foot = vec3<f32>(0.0);
        out.coord = vec3<f32>(0.0);
        out.kind = vec2<f32>(0.0);
        out.transmit = vec3<f32>(0.0);
        return out;
    }
    let strip = u32(round(v.pos.z));
    let ribbon = strip >= 4u;
    let south = select(strip >= 2u, strip == 5u, ribbon);
    let sheet = select(strip % 2u, 0u, ribbon);
    let hs = select(1.0, -1.0, south);
    let axis = aur.axis.xyz;
    let sun = normalize(aur.sun.xyz);
    var s_perp = sun - axis * dot(sun, axis);
    if (dot(s_perp, s_perp) < 1e-8) {
        s_perp = cross(axis, vec3<f32>(0.0, 0.0, 1.0));
    }
    let mid = -normalize(s_perp);
    let e2 = cross(axis, mid);

    let psi = (v.pos.x * 2.0 - 1.0) * PI;
    let sh = aurora_sheets(psi);
    // The ribbon lies flat, offset in colatitude across the main sheet.
    let across = (v.pos.y * 2.0 - 1.0) * AURORA_RIBBON_HALF;
    let theta = select(sh.x, sh.y, sheet == 1u) + select(0.0, across, ribbon);
    let slope = select(sh.z, sh.w, sheet == 1u);
    let h_km = select(mix(AURORA_STRIP_LO_KM, AURORA_HI_KM, v.pos.y), AURORA_RIBBON_KM, ribbon);
    let r = 1.0 + (h_km + aur.geo.y) / aur.geo.x;
    let q = mid * cos(psi) + e2 * (hs * sin(psi));
    let dq = -mid * sin(psi) + e2 * (hs * cos(psi));
    let st = sin(theta);
    let ct = cos(theta);
    let dir = hs * axis * ct + q * st;
    let tangent = (-hs * axis * st + q * ct) * slope + dq * st;
    let p_pc = dir * r;
    out.position = position_world_to_clip(world_from_pc(p_pc, aur.origin.xyz));
    out.world = p_pc;
    out.normal = select(normalize(cross(tangent, dir)), dir, ribbon);
    out.foot = dir;
    out.coord = vec3<f32>(psi, h_km, select(0.0, v.pos.y * 2.0 - 1.0, ribbon));
    out.kind = vec2<f32>(hs, select(f32(sheet), 2.0, ribbon));
    let to = p_pc - aur.camera.xyz;
    let dist = length(to);
    out.transmit = aurora_transmit(aur.camera.xyz, to / max(dist, 1e-6), dist);
    return out;
}

// Colour by height (km over the ground, the layer's shift taken out): the
// table of aurora.rs `colour_lut`, between its two hardnesses (`hard`: storm
// and substorm); `top` how high this spot reaches (0 … 1).
fn aurora_colour(h: f32, hard: f32, top: f32) -> vec3<f32> {
    let f = clamp((h - AURORA_LUT_LO_KM) / AURORA_LUT_STEP_KM, 0.0, f32(AURORA_LUT_N) - 1.001);
    let i = u32(floor(f));
    let w = f - floor(f);
    let soft = mix(aur.lut[i].rgb, aur.lut[i + 1u].rgb, w);
    let hard_c = mix(aur.lut[AURORA_LUT_N + i].rgb, aur.lut[AURORA_LUT_N + i + 1u].rgb, w);
    // Each ray reaches its own height.
    let reach = mix(1.0, 1.0 - smoothstep(110.0 + 200.0 * top, 170.0 + 200.0 * top, h), 0.7);
    return reach * mix(soft, hard_c, hard);
}

// The light a point of a sheet gives, per unit of its thickness: colour from
// height and the air, brightness along the oval, substorms, fine rays.
// `foot`: the size of a pixel there, km.
fn aurora_emit(psi: f32, hs: f32, h_km: f32, foot: f32, plain: f32) -> vec3<f32> {
    let storm = aur.air.w;
    let t = aur.time.x;
    // Brightness along the oval, with this hemisphere's substorm in it.
    let br = aurora_bright(psi);
    let north = hs > 0.0;
    let bright = select(br.y, br.x, north);
    let hard = clamp(0.7 * storm + 0.3 * select(br.w, br.z, north), 0.0, 1.0);

    // Fine rays up the field, along the curtain: the texture's tiles run
    // a whole number of times round the oval.
    let along = psi / TAU * aur.geo.z;
    if (plain > 0.5) {
        // The ribbon is a diffuse glow: one read, for slow patches along it.
        let lumps = textureSampleLevel(aurora_tex, aurora_samp, vec2<f32>(along / 6.0 + 0.31, 0.5 + t * 0.0004), 0.0).r;
        return aurora_colour(h_km, hard, 0.5) * (bright * (0.6 + 0.8 * lumps));
    }
    let uv = vec2<f32>(along + t * 0.0006, h_km * 0.004);
    let tex = textureSampleLevel(aurora_tex, aurora_samp, uv, 0.0);
    let fine = textureSampleLevel(aurora_tex, aurora_samp, uv * vec2<f32>(5.0, 1.7) + vec2<f32>(0.37, 0.0), 0.0).b;
    let k_coarse = 1.0 - smoothstep(4.0, 24.0, foot);
    let k_fine = 1.0 - smoothstep(1.0, 5.0, foot);
    // Patches along the curtain, a thousand km across, brighter and dimmer;
    // they also lift and lower the lower edge by tens of km.
    let blotch = textureSampleLevel(aurora_tex, aurora_samp, vec2<f32>(along / 6.0 + 0.31, 0.5 + t * 0.0004), 0.0).r;
    let k_blotch = 1.0 - smoothstep(40.0, 200.0, foot);
    let rays = mix(1.0, 0.4 + 1.2 * blotch, k_blotch) * mix(1.0, 0.12 + 1.6 * tex.r * tex.r, k_coarse) * mix(1.0, 0.55 + 0.9 * fine, k_fine);
    // The lower edge wanders with the patches and is ragged with the rays.
    let h = h_km + (mix(0.5, tex.r, k_coarse) - 0.5) * 14.0 + (blotch - 0.5) * 34.0;
    let low = smoothstep(AURORA_STRIP_LO_KM, AURORA_STRIP_LO_KM + 16.0, h_km) * (1.0 - smoothstep(300.0, AURORA_HI_KM, h_km));
    return aurora_colour(h, hard, mix(0.5, tex.g, k_coarse)) * (bright * rays * low);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let cam = aur.camera.xyz;
    let to = in.world - cam;
    let dist = length(to);
    let ray = to / dist;
    // A pixel's angle, for the rays (derivatives need uniform flow).
    let pixel_angle = length(dpdx(ray)) + length(dpdy(ray));
    // Night at the foot of the field line: the sun below the horizon there.
    let night = 1.0 - smoothstep(-0.30, 0.10, dot(in.foot, normalize(aur.sun.xyz)));
    if (night <= 0.0) {
        discard;
    }
    let storm = aur.air.w;
    let rkm = aur.geo.x;
    let sheet = in.kind.y;
    let ribbon = sheet > 1.5;
    // The ribbon fades in with the camera's height over it (the vertex shader
    // draws none from under it).
    let seen_from = smoothstep(AURORA_RIBBON_KM, AURORA_RIBBON_KM + 100.0, (length(cam) - 1.0) * rkm);
    let sigma = select(AURORA_SHEET_WIDTH + AURORA_SHEET_WIDTH_STORM * storm, 0.8 * AURORA_SHEET_WIDTH, sheet > 0.5);
    let sheet_gain = select(select(1.0, 0.55, sheet > 0.5) * AURORA_SHEET_GAIN, AURORA_RIBBON_GAIN * AURORA_SHEET_GAIN, ribbon);
    // The sheet's thickness along the line of sight, from the angle to its
    // normal, softly capped at grazing angles.
    let c = abs(dot(normalize(in.normal), ray));
    // The ribbon is a layer of its own thickness, brighter toward the horizon,
    // fading to nothing at its edges.
    let edge = 1.0 - sq(in.coord.z);
    let thick_ribbon = AURORA_RIBBON_THICK_KM / rkm * edge * edge * seen_from / sqrt(c * c + 0.12);
    let thick = select(sigma * 1.7724539 / sqrt(c * c + AURORA_GRAZE_SOFT * AURORA_GRAZE_SOFT), thick_ribbon, ribbon);
    let emit = aurora_emit(in.coord.x, in.kind.x, in.coord.y, dist * rkm * pixel_angle, select(0.0, 1.0, ribbon));
    let light = emit * (thick * sheet_gain * night * (rkm / AURORA_ANCHOR_KM) * aur.axis.w * (0.8 + 0.6 * storm) * AURORA_GAIN);
    // Premultiplied blend with alpha 0: the light adds, and dims nothing behind it.
    return vec4<f32>(light * in.transmit, 0.0);
}
