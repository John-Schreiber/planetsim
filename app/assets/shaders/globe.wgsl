// Globe surface. The simulation's colours arrive per vertex (linear RGB);
// alpha carries a height code: 0.5 at the coast, rising to 1 at 6 km above
// sea level and falling to 0 at 6 km below. On top of that, fractal detail
// is generated per pixel: the number of octaves follows the pixel's
// footprint, so the closer you zoom, the finer the detail.
//
// - Coastlines are fractal: noise perturbs the height code before the
//   land/sea test.
// - Land is bump-mapped by ridged fractal noise, rougher in mountains;
//   steep slopes show rock, high ground takes patchy snow, vegetation is
//   mottled.
// - Water is smooth with a sun glint.

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(5) color: vec4<f32>,
};

struct Globe {
    // Toward the sun; w = sun intensity.
    sun: vec4<f32>,
    // Camera position; w = ambient light.
    camera: vec4<f32>,
    // x: 1 = terrain colours (fractal coast and surface colouring),
    // y: bump strength, z: colour-detail strength, w: noise seed.
    params: vec4<f32>,
};

@group(3) @binding(0) var<uniform> g: Globe;

// ---------------------------------------------------------------- noise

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

// Fractal sum from `base` frequency up to what the pixel can show. `ridged`
// turns valleys into sharp crests (mountains). Returns roughly −1 … 1.
fn fbm(p: vec3<f32>, base: f32, footprint: f32, ridged: f32) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var freq = base;
    let limit = 0.35 / max(footprint, 1e-7);
    for (var i = 0; i < 16; i = i + 1) {
        // Fade octaves out as they approach the pixel size.
        let fade = clamp(2.0 - freq / limit, 0.0, 1.0);
        if (fade <= 0.0) {
            break;
        }
        let n = vnoise(p * freq + vec3<f32>(f32(i) * 17.31 + g.params.w));
        let smooth_n = n * 2.0 - 1.0;
        let ridge_n = 1.0 - abs(smooth_n) * 2.0;
        sum += amp * fade * mix(smooth_n, ridge_n, ridged);
        amp *= 0.5;
        freq *= 2.03;
    }
    return sum;
}

// ------------------------------------------------------------ shading

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.world_position.xyz;
    let up = normalize(p);
    let n0 = normalize(in.world_normal);
    let v = normalize(g.camera.xyz - p);
    let s = normalize(g.sun.xyz);
    let footprint = length(fwidth(p));
    let terrain = g.params.x > 0.5;

    // Height code with fractal coastlines: big-scale wobble plus fine
    // detail, both shrinking away from the coast so inland stays put.
    let hc0 = in.color.a;
    let coast_noise = fbm(up, 24.0, footprint, 0.0);
    let hc = hc0 + select(0.0, 0.035 * coast_noise, terrain);
    let land = hc > 0.5;
    let height = clamp((hc - 0.5) * 2.0, 0.0, 1.0); // 0 coast … 1 at 6 km

    var base = in.color.rgb;
    var n = n0;
    var spec = 0.0;

    if (land) {
        // Ridged relief, rougher with height; bump the normal by its
        // gradient along two tangents (finite differences at pixel scale
        // plus a floor so the large octaves still register).
        let rough = (0.25 + 1.75 * height) * g.params.y;
        let t1 = normalize(cross(up, vec3<f32>(0.0, 1.0, 0.0) + up * 0.001));
        let t2 = cross(up, t1);
        let e = max(footprint * 1.5, 1e-5);
        let r = mix(0.35, 0.85, height);
        let h0 = fbm(up, 60.0, footprint, r);
        let hx = fbm(normalize(up + t1 * e), 60.0, footprint, r);
        let hy = fbm(normalize(up + t2 * e), 60.0, footprint, r);
        let grad = vec2<f32>(hx - h0, hy - h0) / e;
        // Gradient in units of the planet radius; scale to a visible bump.
        let slope_vec = (t1 * grad.x + t2 * grad.y) * rough * 0.004;
        n = normalize(n0 - slope_vec);
        let steep = clamp(length(slope_vec) * 2.5, 0.0, 1.0);

        if (terrain) {
            if (hc0 <= 0.5) {
                // Land the noise pulled up from the sea: beach and lowland.
                base = vec3<f32>(0.30, 0.27, 0.16);
            }
            // Mottled vegetation and soil.
            let mottle = fbm(up, 180.0, footprint, 0.0);
            base *= 1.0 + g.params.z * 0.35 * mottle;
            // Rock on steep ground.
            base = mix(base, vec3<f32>(0.22, 0.20, 0.18), smoothstep(0.25, 0.75, steep) * 0.8);
            // Patchy snow on high ground, more on gentle slopes.
            let snow_line = 0.62 + 0.08 * fbm(up, 90.0, footprint, 0.0);
            let snow = smoothstep(snow_line, snow_line + 0.05, height + 0.04 * h0) * (1.0 - 0.6 * steep);
            base = mix(base, vec3<f32>(0.85, 0.87, 0.9), snow);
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
            // Turquoise shallows hugging the coast.
            sea = mix(sea, vec3<f32>(0.04, 0.20, 0.26), (1.0 - smoothstep(0.0, 80.0, depth_m)) * 0.6);
            // Ice is bright *and* white; desert sand dilated from the coast
            // is bright but warm, so test both.
            let c = in.color.rgb;
            let white = min(c.r, min(c.g, c.b)) / max(max(c.r, max(c.g, c.b)), 1e-4);
            let ice = smoothstep(0.35, 0.6, dot(c, vec3<f32>(0.2126, 0.7152, 0.0722))) * smoothstep(0.7, 0.85, white);
            base = mix(sea, in.color.rgb, ice);
        }
        // Gentle swell, and a sun glint.
        let w = fbm(up, 400.0, footprint, 0.0);
        n = normalize(n0 + (normalize(cross(up, vec3<f32>(0.0, 1.0, 0.0) + up * 0.001)) * w) * 0.02);
        let hv = normalize(s + v);
        let fres = 0.02 + 0.98 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
        spec = pow(max(dot(n, hv), 0.0), 900.0) * 1.5 + pow(max(dot(n, hv), 0.0), 60.0) * 0.06 + fres * 0.12 * max(dot(up, s), 0.0);
    }

    let lambert = max(dot(n, s), 0.0);
    // Soften the terminator a little: light wraps where the air scatters.
    let wrap = clamp((dot(up, s) + 0.08) / 1.08, 0.0, 1.0);
    let light = g.camera.w + g.sun.w * lambert * smoothstep(0.0, 0.15, wrap);
    let rgb = base * light + vec3<f32>(1.0, 0.95, 0.85) * spec * g.sun.w * step(0.0, dot(up, s));
    return vec4<f32>(rgb, 1.0);
}
