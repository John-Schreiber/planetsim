// One lighting model for the globe (and, later, the focus patch):
// docs/deprecated/globe-surface-texture.md §4. Prepended to globe.wgsl with noise.wgsl
// (effects::register_shaders).
//
// Units: the shaders light a surface as `albedo × (ambient + sun × n·l)`,
// with no 1/π on the diffuse, so the specular terms here carry a π to
// match (a white Lambert surface and a perfect mirror both return 1).

const BRDF_PI: f32 = 3.14159265;

// GGX / Trowbridge–Reitz normal distribution, a = roughness².
fn brdf_d_ggx(ndh: f32, a: f32) -> f32 {
    let a2 = a * a;
    let d = ndh * ndh * (a2 - 1.0) + 1.0;
    return a2 / (BRDF_PI * d * d);
}

// Smith height-correlated visibility, V = G / (4 n·l n·v).
fn brdf_v_smith(ndl: f32, ndv: f32, a: f32) -> f32 {
    let a2 = a * a;
    let gv = ndl * sqrt(ndv * ndv * (1.0 - a2) + a2);
    let gl = ndv * sqrt(ndl * ndl * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-5);
}

fn brdf_f_schlick(f0: f32, vdh: f32) -> f32 {
    let x = 1.0 - vdh;
    let x2 = x * x;
    return f0 + (1.0 - f0) * x2 * x2 * x;
}

// Specular reflectance toward the viewer for a dielectric (metallic is
// always 0 here), in the shaders' units, times n·l. `rough` is perceptual
// roughness; `extra_a2` adds the variance of bumps the pixel can't show
// (Toksvig / LEAN), so zoomed-out relief turns into a broader, dimmer lobe
// instead of sparkle.
fn brdf_specular(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32, f0: f32, extra_a2: f32) -> f32 {
    let ndl = dot(n, l);
    if (ndl <= 0.0) {
        return 0.0;
    }
    let ndv = max(dot(n, v), 0.05);
    let lv = l + v;
    let lv2 = dot(lv, lv);
    if (lv2 <= 1e-8) {
        return 0.0;
    }
    let h = lv * inverseSqrt(lv2);
    let ndh = max(dot(n, h), 0.0);
    let vdh = max(dot(v, h), 0.0);
    let a = sqrt(rough * rough * rough * rough + extra_a2);
    return BRDF_PI * brdf_d_ggx(ndh, a) * brdf_v_smith(ndl, ndv, a) * brdf_f_schlick(f0, vdh) * ndl;
}

// Burley (Disney) diffuse retro-reflection factor, about 1 on average:
// rough ground brightens toward grazing light and view instead of looking
// like plastic; smooth ground darkens there slightly.
fn brdf_burley(ndl: f32, ndv: f32, ldh: f32, rough: f32) -> f32 {
    let fd90 = 0.5 + 2.0 * rough * ldh * ldh;
    let a = 1.0 - ndl;
    let b = 1.0 - ndv;
    let fl = 1.0 + (fd90 - 1.0) * a * a * a * a * a;
    let fv = 1.0 + (fd90 - 1.0) * b * b * b * b * b;
    return fl * fv;
}

// Opposition surge: dry, rough regolith brightens when the sun is right
// behind the viewer (shadow hiding), as on the Moon and Mars. `strength`
// 0–1; the peak is a few degrees wide.
fn brdf_opposition(v: vec3<f32>, l: vec3<f32>, strength: f32) -> f32 {
    let one_minus_cos = 1.0 - dot(v, l);
    return 1.0 + strength * 0.35 * exp(-one_minus_cos / 0.004);
}

// Hemisphere ambient: blue-white sky from above, a bounce tinted by the
// ground's own colour from below. `amb` is the flat ambient it replaces;
// facing up it equals `amb`, so the night side never gets darker than it
// was.
fn brdf_hemisphere(n: vec3<f32>, up: vec3<f32>, albedo: vec3<f32>, amb: f32) -> vec3<f32> {
    let t = 0.5 + 0.5 * dot(n, up);
    let lum = dot(albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
    let bounce = vec3<f32>(1.0) + 0.35 * (albedo - vec3<f32>(lum));
    let sky = vec3<f32>(0.97, 1.0, 1.06);
    return amb * mix(bounce, sky, t);
}

// Fraction of surrounding level-ground radiance reaching a tilted or recessed
// face via terrain bounce. Real: 1.0 for an infinite sunlit plain, lower in
// rough relief where opposite walls are partly shadowed; shown: 0.75.
const GROUND_BOUNCE: f32 = 0.75;

// Sunlight and skylight bounced off surrounding terrain onto tilted slopes
// and valley walls (DESIGN 35). A surface with sky view factor `facing` sees
// `1 - facing` of surrounding ground (exact analytical view factor
// `(1 - n·up) / 2` for a tilted plane, plus valley walls through `cavity`).
// Bright surfaces (snow, desert sand) fill shadowed slopes strongly; dark
// surfaces (forest, deep ocean) weakly.
fn brdf_ground_bounce(facing: f32, regional_albedo: vec3<f32>, ground_light: vec3<f32>) -> vec3<f32> {
    return ground_light * regional_albedo * (1.0 - clamp(facing, 0.0, 1.0)) * GROUND_BOUNCE;
}
