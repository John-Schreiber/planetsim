//! Procedural faceted rock, boulder, and glacial erratic meshes (10a.2 + step 8).
//!
//! Plain Rust, no Bevy, deterministic [`DetMath`] only. Built in a rock's own
//! frame (metres, y up, resting near the origin) with flat per-face normals so
//! boulders and rock slabs read crisply as fractured stone distinct from smooth
//! organic plants.

use sim_core::dmath::DetMath;

/// Parameters controlling a procedural rock / boulder / erratic mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RockParams {
    /// Characteristic radius, m (clamped to > 0.01).
    pub radius_m: f64,
    /// Angularity in `[0, 1]` derived from rock hardness (hard = 1 angular, soft = 0 rounded).
    pub angularity: f64,
    /// Slabness in `[0, 1]` derived from joint spacing / bedding (tight = 1 slabby, massive = 0 equant).
    pub slabness: f64,
    /// Deterministic shape seed.
    pub seed: u32,
    /// Level of detail: `0` (80 tris, ≤ 128 cap) or `1` (20 tris, ≤ 48 cap).
    pub lod: u8,
}

/// Closed, flat-faceted triangle mesh of a rock boulder or erratic.
#[derive(Clone, Debug, Default)]
pub struct RockMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// Per-vertex ambient occlusion in `[0, 1]` (darker near the base and overhangs).
    pub ao: Vec<f32>,
}

impl RockMesh {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Maps material erodibility `k` and joint spacing `joint_m` (from `materials.toml`)
/// into [`RockParams`]. Low-`k` hard rock produces angular cleavage facets;
/// tightly jointed rock produces flatter slabs.
pub fn rock_params_from_material(erodibility_k: f64, joint_m: f64, radius_m: f64, seed: u32, lod: u8) -> RockParams {
    let k = erodibility_k.max(0.0);
    let j = joint_m.max(0.0);
    let angularity = (1.0 / (1.0 + k * 1.2)).clamp(0.05, 0.98);
    let slabness = (1.0 / (1.0 + j / 0.5)).clamp(0.05, 0.95);
    RockParams {
        radius_m: radius_m.max(0.01),
        angularity,
        slabness,
        seed,
        lod,
    }
}

/// Hard-vs-soft bed differential relief factor for close-up rock faces (L1-4 hook).
///
/// - `hardness_k`: material erodibility `k` (lower = harder rock, protrudes further).
/// - `tilt_sin`: `sin(bedding_dip)` in `[-1, 1]` (`0` = flat mesa/bench, nonzero = tilted cuesta/hogback).
/// - `bedding_phase`: cyclic position across bedding layers (1.0 = one bed period).
///
/// Returns a positive dimensionless relief factor in `(0, 1]`.
pub fn bench_relief_factor(hardness_k: f64, tilt_sin: f64, bedding_phase: f64) -> f64 {
    let resistance = 1.0 / (1.0 + hardness_k.max(0.0));
    let tilt = tilt_sin.clamp(-1.0, 1.0);
    let theta = bedding_phase * std::f64::consts::TAU;
    // Flat beds stay symmetric (mesas/benches); tilted beds skew into cuestas/hogbacks.
    let flat_profile = 0.5 + 0.5 * theta.sin_d();
    let skew_profile = 0.5 + 0.5 * (theta + 0.45 * tilt * theta.cos_d()).sin_d();
    let bed = flat_profile + (skew_profile - flat_profile) * tilt.abs();
    let ledge = bed.powf_d(1.6 - 0.9 * resistance);
    resistance * (0.35 + 0.65 * ledge)
}

/// Deterministic pseudo-random draw in `[0, 1)` from `(seed, index, salt)`.
fn draw(seed: u32, index: u32, salt: u32) -> f64 {
    let mut h = seed.wrapping_mul(0x9E37_79B9) ^ index.wrapping_mul(0x85EB_CA6B) ^ salt.wrapping_mul(0xC2B2_AE35);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f64 / 4_294_967_296.0
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let len = dot(v, v).sqrt().max(1e-12);
    [v[0] / len, v[1] / len, v[2] / len]
}

/// Unit icosahedron (12 vertices, 20 triangles).
fn icosahedron() -> (Vec<[f64; 3]>, Vec<[usize; 3]>) {
    let phi = 0.5 * (1.0 + 5.0_f64.sqrt());
    let raw: [[f64; 3]; 12] = [
        [-1.0, phi, 0.0],
        [1.0, phi, 0.0],
        [-1.0, -phi, 0.0],
        [1.0, -phi, 0.0],
        [0.0, -1.0, phi],
        [0.0, 1.0, phi],
        [0.0, -1.0, -phi],
        [0.0, 1.0, -phi],
        [phi, 0.0, -1.0],
        [phi, 0.0, 1.0],
        [-phi, 0.0, -1.0],
        [-phi, 0.0, 1.0],
    ];
    let verts = raw.into_iter().map(normalize).collect();
    let faces = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
        [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
        [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    (verts, faces)
}

/// One midpoint subdivision step (turns 20 icosahedron faces into 80).
fn subdivide(verts: &mut Vec<[f64; 3]>, faces: &[[usize; 3]]) -> Vec<[usize; 3]> {
    let mut cache: std::collections::BTreeMap<(usize, usize), usize> = std::collections::BTreeMap::new();
    let mut mid = |a: usize, b: usize| {
        let key = if a < b { (a, b) } else { (b, a) };
        if let Some(&idx) = cache.get(&key) {
            return idx;
        }
        let m = normalize([
            verts[a][0] + verts[b][0],
            verts[a][1] + verts[b][1],
            verts[a][2] + verts[b][2],
        ]);
        let idx = verts.len();
        verts.push(m);
        cache.insert(key, idx);
        idx
    };
    let mut out = Vec::with_capacity(faces.len() * 4);
    for &[a, b, c] in faces {
        let ab = mid(a, b);
        let bc = mid(b, c);
        let ca = mid(c, a);
        out.push([a, ab, ca]);
        out.push([b, bc, ab]);
        out.push([c, ca, bc]);
        out.push([ab, bc, ca]);
    }
    out
}

/// Generates a closed, flat-faceted rock/boulder/erratic mesh from `params`.
///
/// LOD0 uses a 1× subdivided icosahedron (80 triangles ≤ 128 cap).
/// LOD1 uses a base icosahedron (20 triangles ≤ 48 cap).
pub fn build(params: RockParams) -> RockMesh {
    let radius = params.radius_m.max(0.01);
    let ang = params.angularity.clamp(0.0, 1.0);
    let slab = params.slabness.clamp(0.0, 1.0);
    let seed = params.seed;

    let (mut verts, mut faces) = icosahedron();
    if params.lod == 0 {
        faces = subdivide(&mut verts, &faces);
    }

    // Deterministic cleavage / fracture planes for angular rock silhouettes.
    const PLANES: usize = 6;
    let mut planes = Vec::with_capacity(PLANES);
    for p in 0..PLANES {
        let z = 2.0 * draw(seed, p as u32, 1) - 1.0;
        let phi = std::f64::consts::TAU * draw(seed, p as u32, 2);
        let r_xy = (1.0 - z * z).max(0.0).sqrt();
        let (sp, cp) = phi.sin_cos_d();
        let n = normalize([r_xy * cp, z, r_xy * sp]);
        let dist = 0.62 + 0.34 * draw(seed, p as u32, 3);
        planes.push((n, dist));
    }

    // Slight deterministic elongation so boulders aren't isotropic spheres.
    let sx = 0.85 + 0.35 * draw(seed, 0, 10);
    let sz = 0.85 + 0.35 * draw(seed, 0, 11);
    let sy = (1.0 - 0.56 * slab).max(0.32);
    let horiz_boost = 1.0 + 0.22 * slab;

    // Harmonic phase offsets for gentle rounded irregularity.
    let ph1 = std::f64::consts::TAU * draw(seed, 0, 20);
    let ph2 = std::f64::consts::TAU * draw(seed, 0, 21);
    let ph3 = std::f64::consts::TAU * draw(seed, 0, 22);

    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for v in &mut verts {
        let d = *v;
        // Soft harmonic wobble (dominates when angularity is low).
        let bump = 0.88
            + 0.08 * (2.3 * d[0] + 1.7 * d[2] + ph1).sin_d()
            + 0.06 * (2.9 * d[1] - 2.1 * d[0] + ph2).cos_d()
            + 0.05 * (3.7 * d[2] + 1.9 * d[1] + ph3).sin_d();

        // Fracture-plane clipping (dominates when angularity is high).
        let mut r_clip = 1.15f64;
        for &(n, dist) in &planes {
            let proj = dot(d, n);
            if proj > 0.20 {
                r_clip = r_clip.min(dist / proj);
            }
        }
        let r = radius * (bump + (r_clip.min(1.12) - bump) * ang);

        let x = d[0] * r * sx * horiz_boost;
        let z = d[2] * r * sz * horiz_boost;
        let y = d[1] * r * sy;
        // Flatten underside gently so rocks appear seated on the ground.
        let y = if y < 0.0 { y * (0.72 + 0.15 * (1.0 - ang)) } else { y };
        *v = [x, y, z];
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }

    // Seat boulder so its bottom rests slightly below y = 0 (firm ground contact).
    let span_y = (max_y - min_y).max(1e-6);
    let shift_y = -min_y - 0.12 * span_y;
    for v in &mut verts {
        v[1] += shift_y;
    }
    let y0 = min_y + shift_y;

    // Emit unshared vertices per triangle for crisp flat-faceted normals.
    let mut mesh = RockMesh {
        positions: Vec::with_capacity(faces.len() * 3),
        normals: Vec::with_capacity(faces.len() * 3),
        indices: Vec::with_capacity(faces.len() * 3),
        ao: Vec::with_capacity(faces.len() * 3),
    };

    for &[ia, ib, ic] in &faces {
        let (a, mut b, mut c) = (verts[ia], verts[ib], verts[ic]);
        let mut n = normalize(cross(sub(b, a), sub(c, a)));
        let centroid = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0 - 0.35 * span_y,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        if dot(n, centroid) < 0.0 {
            std::mem::swap(&mut b, &mut c);
            n = [-n[0], -n[1], -n[2]];
        }
        let n_f32 = [n[0] as f32, n[1] as f32, n[2] as f32];
        let base_idx = mesh.positions.len() as u32;
        for q in [a, b, c] {
            let h_frac = ((q[1] - y0) / span_y).clamp(0.0, 1.0);
            let up_ao = (0.55 + 0.45 * n[1]).clamp(0.25, 1.0);
            let height_ao = 0.45 + 0.55 * h_frac;
            let ao = (height_ao * up_ao).clamp(0.30, 1.0) as f32;
            mesh.positions.push([q[0] as f32, q[1] as f32, q[2] as f32]);
            mesh.normals.push(n_f32);
            mesh.ao.push(ao);
        }
        mesh.indices.extend_from_slice(&[base_idx, base_idx + 1, base_idx + 2]);
    }

    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mean_vertex_radius_spread(mesh: &RockMesh) -> f64 {
        let n = mesh.positions.len().max(1) as f64;
        let rs: Vec<f64> = mesh
            .positions
            .iter()
            .map(|p| ((p[0] as f64).powi(2) + (p[1] as f64).powi(2) + (p[2] as f64).powi(2)).sqrt())
            .collect();
        let mean = rs.iter().sum::<f64>() / n;
        let var = rs.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / n;
        var.sqrt() / mean.max(1e-9)
    }

    #[test]
    fn rock_mesh_is_deterministic_finite_and_under_tri_caps() {
        for lod in [0u8, 1u8] {
            let p = RockParams {
                radius_m: 1.5,
                angularity: 0.7,
                slabness: 0.3,
                seed: 42,
                lod,
            };
            let a = build(p);
            let b = build(p);
            let c = build(RockParams { seed: 43, ..p });
            assert!(a.triangles() > 0);
            let cap = if lod == 0 { 128 } else { 48 };
            assert!(a.triangles() <= cap, "lod {lod}: {} tris > {cap}", a.triangles());
            assert_eq!(a.positions, b.positions, "deterministic");
            assert_eq!(a.normals, b.normals, "deterministic normals");
            assert_ne!(a.positions, c.positions, "seeds differ");
            assert_eq!(a.positions.len(), a.normals.len());
            assert_eq!(a.positions.len(), a.ao.len());
            assert!(a.positions.iter().chain(&a.normals).flatten().all(|v| v.is_finite()));
            assert!(a.ao.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
            assert!(a.indices.iter().all(|&i| (i as usize) < a.positions.len()));
            for n in &a.normals {
                let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                assert!((l - 1.0).abs() < 1e-4, "unit normal, got {l}");
            }
        }
    }

    #[test]
    fn hard_rock_is_more_angular_than_soft_rock() {
        let hard = rock_params_from_material(0.1, 1.0, 1.0, 7, 0);
        let soft = rock_params_from_material(2.5, 1.0, 1.0, 7, 0);
        assert!(hard.angularity > soft.angularity, "{} vs {}", hard.angularity, soft.angularity);
        let m_hard = build(hard);
        let m_soft = build(soft);
        assert!(
            mean_vertex_radius_spread(&m_hard) > mean_vertex_radius_spread(&m_soft),
            "hard rock should have sharper radius variation than soft rock"
        );
    }

    #[test]
    fn tightly_jointed_rock_is_slabbier() {
        let tight = rock_params_from_material(0.5, 0.15, 1.0, 3, 0);
        let massive = rock_params_from_material(0.5, 3.0, 1.0, 3, 0);
        assert!(tight.slabness > massive.slabness);
    }

    #[test]
    fn bench_relief_protrudes_hard_beds_and_shifts_with_tilt() {
        for phase in [0.0, 0.15, 0.25, 0.5, 0.75] {
            let hard = bench_relief_factor(0.1, 0.0, phase);
            let soft = bench_relief_factor(2.5, 0.0, phase);
            assert!(hard > soft, "phase {phase}: hard {hard} <= soft {soft}");
            assert!(hard.is_finite() && soft.is_finite() && soft > 0.0);
        }
        // Tilted cuesta/hogback differs from flat mesa/bench at intermediate phases.
        let flat = bench_relief_factor(0.5, 0.0, 0.1);
        let tilted_pos = bench_relief_factor(0.5, 0.7, 0.1);
        let tilted_neg = bench_relief_factor(0.5, -0.7, 0.1);
        assert!((flat - tilted_pos).abs() > 1e-3, "tilt should shift relief profile");
        assert!((tilted_pos - tilted_neg).abs() > 1e-3, "opposite tilt should shift oppositely");
    }
}
