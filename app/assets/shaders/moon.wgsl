// Lunar surface shader (DESIGN 23): reads CPU-baked albedo and object-space
// normal cubemaps (zero per-pixel procedural noise) and lights them with:
// - Hapke / Lommel-Seeliger + Burley diffuse and the shared shadow-hiding
//   opposition surge (`brdf_opposition` from `brdf.wgsl`, prepended at
//   registration) so the full moon looks flat-bright while craters pop near
//   the terminator;
// - Earthshine on the dark side driven by sun-planet-moon phase geometry and
//   the planet's day-side albedo/atmosphere tint;
// - Smooth umbral/penumbral planet shadow when the moon passes behind the
//   planet (reddened when the planet has air).
//
// `brdf.wgsl` and `struct Moon` (`shader_defs::moon_struct_wgsl`) are
// prepended when the app starts (`effects::register_shaders`).

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
};

@group(3) @binding(0) var<uniform> m: Moon;
@group(3) @binding(1) var albedo_tex: texture_cube<f32>;
@group(3) @binding(2) var albedo_samp: sampler;
@group(3) @binding(3) var normal_tex: texture_cube<f32>;
@group(3) @binding(4) var normal_samp: sampler;

// Lunar regolith is porous, backscattering dust: blending Lommel-Seeliger
// (`2 n·l / (n·l + n·v)`) with Burley diffuse keeps the full moon flat-bright
// out to the limb while preserving crisp slope contrast near the terminator.
const LOMMEL_SEELIGER_MIX: f32 = 0.72;
// Regolith perceptual roughness for Burley diffuse and faint dielectric sheen.
const REGOLITH_ROUGH: f32 = 0.94;
const REGOLITH_F0: f32 = 0.025;
// Extra opposition-surge scaling on top of `brdf_opposition` (which gives up
// to +35% at strength 1.0): lunar regolith's real opposition spike is strong
// within a few degrees of zero phase.
const LUNAR_SURGE_GAIN: f32 = 1.65;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let bx = m.basis_x.xyz;
    let by = m.basis_y.xyz;
    let bz = m.basis_z.xyz;

    // World vector from moon centre to surface point, projected into moon
    // local space for seamless cubemap lookups (zero UV seam or pole pinch).
    let rel = in.world_position.xyz - m.center.xyz;
    let up = normalize(rel);
    let local_dir = normalize(vec3<f32>(dot(rel, bx), dot(rel, by), dot(rel, bz)));

    let alb_sample = textureSample(albedo_tex, albedo_samp, local_dir);
    let nrm_sample = textureSample(normal_tex, normal_samp, local_dir);
    let albedo = alb_sample.rgb;
    let surge_weight = alb_sample.a;
    let cavity = nrm_sample.a;

    // Decode object-space unit normal and rotate into world space.
    var n_local = nrm_sample.rgb * 2.0 - vec3<f32>(1.0);
    let n2 = dot(n_local, n_local);
    if (!(n2 > 0.25 && n2 < 4.0)) {
        n_local = local_dir;
    } else {
        n_local = n_local * inverseSqrt(n2);
    }
    let n = normalize(bx * n_local.x + by * n_local.y + bz * n_local.z);

    let s = normalize(m.sun.xyz);
    let v = normalize(m.camera.xyz - in.world_position.xyz);

    // Direct sunlight: macro-horizon mask prevents craters past the geometric
    // terminator from lighting up, while high rims right at the line catch
    // grazing sun.
    let su = dot(up, s);
    let horizon = smoothstep(-0.04, 0.025, su);
    let ndl = max(dot(n, s), 0.0);
    let ndv = max(dot(n, v), 0.08);

    // Shared Burley diffuse + Lommel-Seeliger lunar backscattering + shared
    // shadow-hiding opposition surge (`brdf.wgsl`).
    let hv = s + v;
    let ldh = select(0.0, max(dot(s, normalize(hv)), 0.0), dot(hv, hv) > 1e-8);
    let burley = brdf_burley(ndl, ndv, ldh, REGOLITH_ROUGH);
    let lommel = (2.0 * ndl) / (ndl + ndv + 1e-4);
    let opp = brdf_opposition(v, s, surge_weight * LUNAR_SURGE_GAIN);
    let diffuse = mix(ndl * burley, lommel, LOMMEL_SEELIGER_MIX) * opp * horizon;

    // Very faint dry-dust specular lobe (prevents flat grey look at grazing sun).
    var spec = brdf_specular(n, v, s, REGOLITH_ROUGH, REGOLITH_F0, 0.0) * horizon * 0.25;
    spec = select(clamp(spec, 0.0, 2.0), 0.0, spec != spec);

    // Planet shadow (lunar eclipse): `m.earthshine.w` carries umbral shadow
    // factor (1 = full sun, 0 = deep umbra) and `m.basis_x.w` carries warm
    // atmospheric refraction glow during eclipse (0 on airless planets).
    let sun_vis = m.earthshine.w;
    let eclipse_tint = mix(vec3<f32>(0.22, 0.045, 0.015) * m.basis_x.w, vec3<f32>(1.0), sun_vis);
    let sun_rgb = m.sun.w * eclipse_tint * mix(0.08, 1.0, sun_vis);

    // Earthshine on the moon's planet-facing hemisphere: driven by the
    // planet's sunlit phase and day-side albedo (`m.earthshine.rgb`), coming
    // from `m.planet_dir.xyz` with angular disc softness (`m.planet_dir.w`).
    let p_dir = normalize(m.planet_dir.xyz);
    let p_soft = max(m.planet_dir.w, 0.05);
    let p_horizon = smoothstep(-p_soft, p_soft, dot(up, p_dir));
    let ndp = max(dot(n, p_dir), 0.0);
    // Soften normal shading slightly for the extended angular disc of the planet.
    let earth_diff = mix(max(dot(up, p_dir), 0.0), ndp, 0.65) * p_horizon;
    let earthshine = m.earthshine.rgb * earth_diff * mix(0.65, 1.0, cavity);

    // Ambient starlight / lit-mode floor (cavity-modulated so crater bowls
    // retain subtle depth even in earthshine or unlit mode).
    let ambient = vec3<f32>(m.camera.w) * mix(0.55, 1.0, cavity);

    // Cavity darkens recessed crater bowls mildly under low sun too.
    let direct_cavity = mix(0.75, 1.0, cavity);
    let rgb = albedo * (ambient + earthshine + sun_rgb * diffuse * direct_cavity)
        + vec3<f32>(1.0, 0.97, 0.92) * spec * sun_rgb;

    return vec4<f32>(max(rgb, vec3<f32>(0.0)), 1.0);
}
