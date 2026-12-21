//! Meshes from `roles.toml` `[[figure]]` rows (`docs/plants-3d-plan.md` §3).
//!
//! Plain Rust, no Bevy: a figure's parts, with their values read from a set
//! of inputs, become one triangle list in the figure's own frame (metres,
//! x east, y up, z north, the ground point at the origin). Step 1 builds
//! `blade` parts only (the tuft); parts with a `when` (traits) and other
//! blocks wait for step 3, when lineages supply traits and habitus.

use std::collections::BTreeMap;

use sim_core::dmath::DetMath;

use crate::tables::FigureRow;

/// Segments along one blade (two triangles each, one at the tip).
const BLADE_SEGMENTS: usize = 3;

/// A figure mesh: positions and normals per vertex, three indices per triangle.
#[derive(Clone, Debug, Default)]
pub struct FigureMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// Per vertex: how far along its blade, 0 at the base to 1 at the tip.
    pub along: Vec<f32>,
    /// Per vertex: how far a full bend moves it (m): its blade's height at the tip, 0 at the base, by the square of `along`.
    pub flex: Vec<f32>,
    /// Per vertex: its blade's number in the figure (0, 1, ...).
    pub blade: Vec<u32>,
}

impl FigureMesh {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// A part's value: a number, or `{ from, ramp | scale, add, times, jitter }`
/// (`roles.toml`'s figure schema). The per-species uniform `u` is the
/// input `u` (default 0.5: no jitter). `None` when the value is malformed.
pub fn part_value(v: &toml::Value, inputs: &BTreeMap<String, f64>) -> Option<f64> {
    let input = |k: &str| inputs.get(k).copied().unwrap_or(0.0);
    match v {
        toml::Value::Integer(i) => Some(*i as f64),
        toml::Value::Float(f) => Some(*f),
        toml::Value::Table(t) => {
            let x = input(t.get("from")?.as_str()?);
            let mut y = if let Some(ramp) = t.get("ramp").and_then(|r| r.as_array()) {
                let pts: Vec<(f64, f64)> = ramp
                    .iter()
                    .filter_map(|p| {
                        let p = p.as_array()?;
                        let n = |v: &toml::Value| v.as_float().or_else(|| v.as_integer().map(|i| i as f64));
                        Some((n(p.first()?)?, n(p.get(1)?)?))
                    })
                    .collect();
                ramp_at(&pts, x)?
            } else {
                let num = |k: &str, d: f64| t.get(k).and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64))).unwrap_or(d);
                num("scale", 1.0) * x + num("add", 0.0)
            };
            if let Some(times) = t.get("times").and_then(|v| v.as_str()) {
                y *= input(times);
            }
            if let Some(j) = t.get("jitter").and_then(|v| v.as_float()) {
                let u = inputs.get("u").copied().unwrap_or(0.5);
                y *= 1.0 + j * (2.0 * u - 1.0);
            }
            Some(y)
        }
        _ => None,
    }
}

fn ramp_at(pts: &[(f64, f64)], x: f64) -> Option<f64> {
    let (first, last) = (pts.first()?, pts.last()?);
    if x <= first.0 {
        return Some(first.1);
    }
    if x >= last.0 {
        return Some(last.1);
    }
    pts.windows(2).find(|w| x <= w[1].0).map(|w| {
        let t = (x - w[0].0) / (w[1].0 - w[0].0).max(1e-12);
        w[0].1 + t * (w[1].1 - w[0].1)
    })
}

/// The figure's mesh at real size from `inputs`. Builds the `blade` parts
/// without a `when`; skips the rest (see the module doc).
pub fn build(figure: &FigureRow, inputs: &BTreeMap<String, f64>) -> FigureMesh {
    let mut mesh = FigureMesh::default();
    for part in figure.part.iter().filter(|p| p.when.is_none() && p.block == "blade") {
        let val = |k: &str, d: f64| part.params.get(k).and_then(|v| part_value(v, inputs)).unwrap_or(d);
        let count = val("count", 1.0).round().max(1.0) as usize;
        let tilt = val("tilt_deg", 0.0).to_radians();
        let length = val("length_m", 0.1).max(0.0);
        let width = val("width_m", 0.01).max(0.0);
        let curl = val("curl", 0.0);
        let radial = part.arrange.as_deref() == Some("radial");
        for k in 0..count {
            // Radial copies spread round the base, golden-angle steps so no
            // two line up; tilt alternates a little so the tuft is not a cone.
            let yaw = if radial { k as f64 * 2.399_963 } else { 0.0 };
            let lean = tilt * if radial { 0.75 + 0.5 * ((k * 7 % 5) as f64 / 4.0) } else { 1.0 };
            blade(&mut mesh, yaw, lean, length, width, curl);
        }
    }
    mesh
}

/// One blade: a strip that leans `lean` from upright toward `yaw`, bending
/// further over by `curl` (radians at the tip ≈ curl), narrowing to a point.
fn blade(mesh: &mut FigureMesh, yaw: f64, lean: f64, length: f64, width: f64, curl: f64) {
    let (sy, cy) = yaw.sin_cos_d();
    let out = [sy, 0.0, cy];
    let side = [cy, 0.0, -sy];
    let seg = length / BLADE_SEGMENTS as f64;
    let mut p = [0.0f64; 3];
    let base = mesh.positions.len() as u32;
    let id = mesh.blade.last().map_or(0, |b| b + 1);
    for i in 0..=BLADE_SEGMENTS {
        let t = i as f64 / BLADE_SEGMENTS as f64;
        let half = 0.5 * width * (1.0 - t);
        let a = lean + curl * t * t;
        // Lit as if facing up and out: soft, matte grass shading, no
        // dark backs on the double-sided strip.
        let n = norm([out[0] * 0.35, 1.0, out[2] * 0.35]);
        for s in [-1.0, 1.0] {
            mesh.positions.push([(p[0] + s * half * side[0]) as f32, p[1] as f32, (p[2] + s * half * side[2]) as f32]);
            mesh.normals.push([n[0] as f32, n[1] as f32, n[2] as f32]);
            mesh.along.push(t as f32);
            mesh.blade.push(id);
        }
        let (sa, ca) = a.sin_cos_d();
        p = [p[0] + seg * sa * out[0], p[1] + seg * ca, p[2] + seg * sa * out[2]];
    }
    let top = mesh.positions[base as usize..].iter().fold(0.0f32, |h, q| h.max(q[1]));
    for n in base as usize..mesh.positions.len() {
        mesh.flex.push(mesh.along[n] * mesh.along[n] * top);
    }
    for i in 0..BLADE_SEGMENTS as u32 {
        let v = base + 2 * i;
        if i + 1 < BLADE_SEGMENTS as u32 {
            mesh.indices.extend_from_slice(&[v, v + 1, v + 2, v + 1, v + 3, v + 2]);
        } else {
            mesh.indices.extend_from_slice(&[v, v + 1, v + 2]);
        }
    }
}

fn norm(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
    [v[0] / l, v[1] / l, v[2] / l]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::RolesTable;

    #[test]
    fn tuft_is_real_size_finite_and_under_its_cap() {
        let roles = RolesTable::load().unwrap();
        let fig = roles.figures.iter().find(|f| f.id == roles.plants.tuft_figure).unwrap();
        for v in &roles.plants.variants {
            let inputs = &v.inputs;
            let a = build(fig, inputs);
            let b = build(fig, inputs);
            assert!(a.triangles() > 0);
            assert_eq!(a.positions, b.positions, "deterministic");
            // The plan's tuft cap (lod_tris LOD0 for a tuft, docs/plants-3d-plan.md §3).
            assert!(a.triangles() <= 120, "{} triangles", a.triangles());
            assert!(a.positions.iter().chain(&a.normals).flatten().all(|v| v.is_finite()));
            let top = a.positions.iter().map(|p| p[1]).fold(0.0f32, f32::max) as f64;
            let h = inputs["height_m"];
            assert!(top > 0.2 * h && top <= h, "tuft {top} m against height {h} m");
        }
    }

    #[test]
    fn values_read_ramps_and_scales() {
        let i: BTreeMap<String, f64> = [("x".to_string(), 0.5)].into();
        let ramp: toml::Value = toml::from_str::<toml::Table>("v = { from = \"x\", ramp = [[0.0, 2.0], [1.0, 4.0]] }").unwrap()["v"].clone();
        assert_eq!(part_value(&ramp, &i), Some(3.0));
        let lin: toml::Value = toml::from_str::<toml::Table>("v = { from = \"x\", scale = 2.0, add = 1 }").unwrap()["v"].clone();
        assert_eq!(part_value(&lin, &i), Some(2.0));
    }
}
