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
};

@group(3) @binding(0) var<uniform> g: Globe;

// noise.wgsl is prepended when the app starts (effects::register_shaders).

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

// Coastline noise: domain-warped (so it curls into bays and headlands
// rather than wobbling) with a slow amplitude falloff (rough at every
// scale). Roughly −1 … 1.
fn coast_fbm(p: vec3<f32>, footprint: f32) -> f32 {
    let fw = max(footprint, 0.004);
    let q = p + 0.016 * vec3<f32>(
        fbm(p, 14.0, fw, 0.0),
        fbm(p + vec3<f32>(5.2, 1.3, 2.8), 14.0, fw, 0.0),
        fbm(p + vec3<f32>(1.7, 9.2, 3.1), 14.0, fw, 0.0));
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

// ------------------------------------------------------------ shading

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.world_position.xyz;
    let up = normalize(in.sphere_up);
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
    // Coast type near the shore (simulation): sand, rock, mud and silt, ice.
    let sand = in.coast_a.x;
    let rock = in.coast_a.y;
    let mud = in.coast_b.x;
    let shore_ice = max(in.coast_b.y, 0.0);
    let glow_raw = clamp(-in.coast_b.y, 0.0, 1.0);

    if (land) {
        // Ridged relief, rougher with height; bump the normal by its
        // gradient along two tangents (finite differences at pixel scale
        // plus a floor so the large octaves still register).
        let rough = (0.25 + 1.75 * height + 1.5 * rock) * g.params.y;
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
            // Mottled vegetation and soil. Forest canopy is a finer, deeper
            // texture: crowns and the shade between them.
            let mottle = fbm(up, 180.0, footprint, 0.0);
            base *= 1.0 + g.params.z * 0.35 * mottle;
            let canopy = in.life.y * in.life.x;
            let crowns = fbm(up, 1400.0, footprint, 0.6);
            base *= 1.0 + g.params.z * canopy * (0.45 * crowns - 0.12);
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
        // Gentle swell, and a sun glint.
        let w = fbm(up, 400.0, footprint, 0.0);
        n = normalize(n0 + (normalize(cross(up, vec3<f32>(0.0, 1.0, 0.0) + up * 0.001)) * w) * 0.02);
        let hv = normalize(s + v);
        let fres = 0.02 + 0.98 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
        spec = pow(max(dot(n, hv), 0.0), 900.0) * 0.5 + pow(max(dot(n, hv), 0.0), 60.0) * 0.06 + fres * 0.12 * max(dot(up, s), 0.0);
    }

    let lambert = max(dot(n, s), 0.0);
    // Soften the terminator a little: light wraps where the air scatters.
    let wrap = clamp((dot(up, s) + 0.08) / 1.08, 0.0, 1.0);
    let light = g.camera.w + g.sun.w * lambert * smoothstep(0.0, 0.15, wrap);
    // No sun glint on the flat map: the view angle means nothing there.
    var rgb = base * light + vec3<f32>(1.0, 0.95, 0.85) * spec * (1.0 - map) * g.sun.w * step(0.0, dot(up, s));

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
    return vec4<f32>(rgb, 1.0);
}
