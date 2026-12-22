//! Meshes from `roles.toml` `[[figure]]` rows (`docs/plants-3d-plan.md` §3).
//!
//! Plain Rust, no Bevy: a figure's parts, with their values read from a set
//! of inputs, become one triangle list in the figure's own frame (metres,
//! x east, y up, z north, the ground point at the origin). Builds `blade`
//! Builds `blade` (tufts), `stalk` (trunks and radial stems), `crown` (tree crowns) and
//! `blob` (shrub foliage and cushion carpets), with lightweight LOD0 `when.traits_any`
//! marks (flowers/fruit/spores, thorns/spines, needles/cones) and baked vertex AO.

use std::collections::BTreeMap;

use sim_core::dmath::DetMath;

use crate::tables::FigureRow;
use crate::tables::roles::MatchWhen;

/// Segments along one blade (two triangles each, one at the tip).
const BLADE_SEGMENTS: usize = 4;

/// `FigureMesh::role` values matching `roles.toml` `colour`.
pub const COLOUR_PRIMARY: u8 = 0;
pub const COLOUR_SECONDARY: u8 = 1;
pub const COLOUR_ACCENT: u8 = 2;
pub const COLOUR_DARK: u8 = 3;

/// A figure mesh: positions and normals per vertex, three indices per triangle.
#[derive(Clone, Debug, Default)]
pub struct FigureMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// Per vertex: how far along its blade or stalk, 0 at the base to 1 at the tip.
    pub along: Vec<f32>,
    /// Per vertex: how far a full bend moves it (m): its part's height at the tip, 0 at the base, by the square of `along`.
    pub flex: Vec<f32>,
    /// Per vertex: its part/blade's number in the figure (0, 1, ...).
    pub blade: Vec<u32>,
    /// Per vertex: colour slot (`COLOUR_PRIMARY` .. `COLOUR_DARK`).
    pub role: Vec<u8>,
    /// Per vertex: baked ambient occlusion in `0.45..=1.0`.
    pub ao: Vec<f32>,
}

impl FigureMesh {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Where a child part attaches to a parent part.
#[derive(Clone, Copy, Debug)]
struct Anchor {
    pos: [f64; 3],
    dir: [f64; 3],
    height_m: f64,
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

/// The figure's LOD0 mesh at real size from `inputs`; `seed` picks each part's own
/// variation so figures of the same inputs differ.
pub fn build(figure: &FigureRow, inputs: &BTreeMap<String, f64>, seed: u32) -> FigureMesh {
    build_lod(figure, inputs, seed, 0)
}

/// True when `when` permits building this part at `lod`.
/// Only lightweight `traits_any` gates are evaluated (and only at LOD0).
fn when_passes(when: Option<&MatchWhen>, inputs: &BTreeMap<String, f64>, lod: u8) -> bool {
    let Some(w) = when else {
        return true;
    };
    if lod > 0 {
        return false;
    }
    if w.traits_any.is_empty()
        || !w.traits_all.is_empty()
        || !w.traits_none.is_empty()
        || !w.energy_any.is_empty()
        || !w.realm_any.is_empty()
        || !w.habit_layer_any.is_empty()
        || w.size_above_log10_kg.is_some()
        || w.size_below_log10_kg.is_some()
        || !w.inputs_above.is_empty()
        || !w.inputs_below.is_empty()
    {
        return false;
    }
    w.traits_any.iter().any(|t| inputs.get(&format!("trait:{t}")).copied().unwrap_or(0.0) > 0.5)
}

fn has_any_trait(inputs: &BTreeMap<String, f64>, ids: &[&str]) -> bool {
    ids.iter().any(|t| inputs.get(&format!("trait:{t}")).copied().unwrap_or(0.0) > 0.5)
}

/// The figure's mesh at `lod` (0: full close-up, 1: simplified distant silhouette).
/// Builds `blade`, `stalk`, `crown` and `blob` parts, plus lightweight LOD0-only
/// `when.traits_any` marks for flowers/fruit/spores, thorns/spines and needles/cones.
pub fn build_lod(figure: &FigureRow, inputs: &BTreeMap<String, f64>, seed: u32, lod: u8) -> FigureMesh {
    let mut mesh = FigureMesh::default();
    let mut anchors: BTreeMap<String, Vec<Anchor>> = BTreeMap::new();
    let root = [Anchor { pos: [0.0, 0.0, 0.0], dir: [0.0, 1.0, 0.0], height_m: 0.0 }];
    let has_flowers = has_any_trait(inputs, &["flowers", "fruit", "spores"]);
    let has_thorns = has_any_trait(inputs, &["thorns", "spines"]);
    let has_needles = has_any_trait(inputs, &["needles", "cones"]);
    let is_herb = figure.id == "herb" || figure.id.rsplit(':').next() == Some("herb");
    for (part_idx, part) in figure.part.iter().enumerate() {
        if !when_passes(part.when.as_ref(), inputs, lod) {
            continue;
        }
        let parents: &[Anchor] = match part.on.as_deref() {
            Some(parent_name) => match anchors.get(parent_name) {
                Some(list) if !list.is_empty() => list.as_slice(),
                _ => continue,
            },
            None => &root,
        };
        let role = colour_code(part.colour.as_deref());
        let val = |k: &str, d: f64| part.params.get(k).and_then(|v| part_value(v, inputs)).unwrap_or(d);
        let part_flex = part.flex.unwrap_or(0.3) as f32;
        let part_seed = seed.wrapping_mul(0x9E37_79B9) ^ (part_idx as u32).wrapping_mul(0x85EB_CA6B);
        let mut emitted: Vec<Anchor> = Vec::new();
        match part.block.as_str() {
            "blade" => {
                let mut count = val("count", 1.0).round().max(1.0) as usize;
                // Reserve headroom inside herb's 120-tri LOD0 cap for the flower scape + bud.
                if is_herb && lod == 0 && has_flowers {
                    count = count.min(15);
                }
                let tilt = val("tilt_deg", 0.0).to_radians();
                let length = val("length_m", 0.1).max(0.0);
                let width = val("width_m", 0.01).max(0.0);
                let (curl, twist) = (val("curl", 0.0), val("twist", 0.0));
                let radial = part.arrange.as_deref() == Some("radial");
                let segs = if lod == 0 { BLADE_SEGMENTS } else { 2 };
                // At LOD1 draw every other blade (wider) so silhouette holds under 30 tris.
                let step = if lod == 0 || count <= 4 { 1 } else { 2 };
                let width_scale = if step > 1 { 1.4 } else { 1.0 };
                for (p_i, &anchor) in parents.iter().enumerate() {
                    let mut k = 0;
                    while k < count {
                        let r = |salt: u32| draw(part_seed ^ p_i as u32, k as u32, salt);
                        let either = |salt: u32| 2.0 * r(salt) - 1.0;
                        let b = if radial {
                            Blade {
                                yaw: k as f64 * 2.399_963 + 0.5 * either(1),
                                lean: tilt * (0.5 + 0.75 * r(2)),
                                length: length * (0.65 + 0.35 * r(3)),
                                width: width * width_scale,
                                curl: curl * (0.4 + 1.2 * r(4)),
                                turn: 0.6 * curl * either(5),
                                twist: twist * either(6),
                            }
                        } else {
                            Blade { yaw: 0.0, lean: tilt, length, width: width * width_scale, curl, turn: 0.0, twist }
                        };
                        blade(&mut mesh, &b, anchor.pos, segs, role);
                        k += step;
                    }
                }
            }
            "stalk" => {
                let count = val("count", 1.0).round().max(1.0) as usize;
                let tilt = val("tilt_deg", 0.0).to_radians();
                let length = val("length_m", 1.0).max(0.05);
                let radius = val("radius_m", 0.05).max(0.005);
                let taper = val("taper", 0.5).clamp(0.0, 1.0);
                let bend = val("bend", 0.0).clamp(0.0, 1.5);
                let ribs = val("ribs", 0.0).clamp(0.0, 1.0);
                let radial = part.arrange.as_deref() == Some("radial");
                let is_scape = is_herb && part.when.is_some();
                let (segs, sides) = if is_scape {
                    (1, 3)
                } else if lod == 0 {
                    (4, 6)
                } else {
                    (2, 4)
                };
                for (p_i, &anchor) in parents.iter().enumerate() {
                    for k in 0..count {
                        if is_scape && mesh.triangles() + segs * sides * 2 > 120 {
                            continue;
                        }
                        let r = |salt: u32| draw(part_seed ^ p_i as u32, k as u32, salt);
                        let either = |salt: u32| 2.0 * r(salt) - 1.0;
                        let (yaw, lean, len) = if radial && count > 1 {
                            (
                                k as f64 * 2.399_963 + 0.35 * either(1),
                                tilt * (0.7 + 0.5 * r(2)),
                                length * (0.8 + 0.35 * r(3)),
                            )
                        } else {
                            (r(1) * std::f64::consts::TAU, tilt * (0.5 + 0.5 * r(2)), length)
                        };
                        let s = Stalk {
                            origin: anchor.pos,
                            yaw,
                            lean,
                            length: len,
                            radius,
                            taper,
                            bend: bend * (0.6 + 0.8 * r(4)),
                            bend_yaw: r(5) * std::f64::consts::TAU,
                            ribs,
                            segs,
                            sides,
                            flex: part_flex,
                            role,
                        };
                        let tip = stalk(&mut mesh, &s);
                        if has_thorns && lod == 0 && !is_scape {
                            let spike_count = if count == 1 { 4 } else { 2 };
                            thorn_spikes(&mut mesh, &s, spike_count, part_seed ^ k as u32);
                        }
                        emitted.push(tip);
                    }
                }
            }
            "crown" => {
                let mut radius = val("radius_m", 1.0).max(0.05);
                let height = val("height_m", radius * 1.4).max(0.05);
                let mut shape = val("shape", 0.5).clamp(0.0, 1.0);
                if has_needles {
                    shape = (shape * 0.35).min(0.25);
                    radius *= 0.82;
                }
                let openness = val("openness", 0.3).clamp(0.0, 1.0);
                let lumps = val("lumps", 0.3).clamp(0.0, 1.0);
                for (p_i, &anchor) in parents.iter().enumerate() {
                    let c = Crown {
                        base: anchor.pos,
                        radius,
                        height,
                        shape,
                        openness,
                        lumps,
                        seed: part_seed ^ (p_i as u32).wrapping_mul(0xC2B2_AE35),
                        lod,
                        flex: part_flex,
                        role,
                    };
                    crown(&mut mesh, &c);
                    emitted.push(Anchor {
                        pos: [anchor.pos[0], anchor.pos[1] + height * 0.5, anchor.pos[2]],
                        dir: [radius, height, shape],
                        height_m: anchor.height_m + height,
                    });
                }
            }
            "blob" => {
                let count = val("count", 1.0).round().max(1.0) as usize;
                let radius = val("radius_m", 0.2).max(0.02);
                let squash = val("squash", 1.0).clamp(0.15, 3.0);
                let lumps = val("lumps", 0.2).clamp(0.0, 1.0);
                let cluster = part.arrange.as_deref() == Some("cluster");
                let on_crown_surface = part.on.as_deref() == Some("crown") && part.at.as_deref() == Some("surface");
                let on_scape_tip = is_herb && part.on.as_deref() == Some("scape");
                if on_crown_surface {
                    let dots = count.min(6);
                    for (p_i, &anchor) in parents.iter().enumerate() {
                        let (cr, ch) = (anchor.dir[0].max(0.1), anchor.dir[1].max(0.1));
                        for k in 0..dots {
                            let r = |salt: u32| draw(part_seed ^ p_i as u32, k as u32, salt);
                            let a = k as f64 * 2.399_963 + 0.5 * (r(1) - 0.5);
                            let (sa, ca) = a.sin_cos_d();
                            let ring = 0.55 + 0.35 * r(2);
                            let y_off = (0.1 + 0.35 * r(3) - 0.2) * ch;
                            let pos = [anchor.pos[0] + ca * cr * ring, (anchor.pos[1] + y_off).max(0.05), anchor.pos[2] + sa * cr * ring];
                            accent_bud(&mut mesh, pos, (radius * 1.4).max(0.06), part_flex, role);
                        }
                    }
                } else if on_scape_tip {
                    for &anchor in parents {
                        if mesh.triangles() + 4 <= 120 {
                            accent_bud(&mut mesh, anchor.pos, radius.max(0.02), part_flex, role);
                        }
                    }
                } else {
                    let (sides, rings) = if lod == 0 {
                        if cluster && count > 5 { (5, 2) } else { (6, 2) }
                    } else {
                        (4, 1)
                    };
                    for (p_i, &anchor) in parents.iter().enumerate() {
                        for k in 0..count {
                            let r = |salt: u32| draw(part_seed ^ p_i as u32, k as u32, salt);
                            let (offset, sc) = if cluster && count > 1 {
                                let a = k as f64 * 2.399_963 + 0.4 * (r(1) - 0.5);
                                let (sa, ca) = a.sin_cos_d();
                                let dist = if k == 0 { 0.0 } else { radius * (0.6 + 0.55 * (k as f64).sqrt()) };
                                ([ca * dist, 0.0, sa * dist], 0.65 + 0.5 * r(2))
                            } else {
                                ([0.0, 0.0, 0.0], 1.0)
                            };
                            let rr = radius * sc;
                            let h = rr * squash;
                            let center = if cluster || part.on.is_none() {
                                [anchor.pos[0] + offset[0], anchor.pos[1] + offset[1], anchor.pos[2] + offset[2]]
                            } else {
                                [anchor.pos[0] + offset[0], anchor.pos[1] + offset[1] - h * 0.25, anchor.pos[2] + offset[2]]
                            };
                            let b = Blob {
                                center,
                                radius: rr,
                                height: h,
                                shape: 0.5,
                                lumps,
                                seed: part_seed ^ (k as u32).wrapping_mul(0x2545_F491),
                                sides,
                                rings,
                                closed_bottom: part.on.is_some(),
                                base_h: anchor.height_m,
                                flex: part_flex,
                                role,
                            };
                            blob(&mut mesh, &b);
                        }
                    }
                }
            }
            _ => {}
        }
        if let Some(name) = &part.name {
            anchors.insert(name.clone(), emitted);
        }
    }
    mesh
}

fn colour_code(colour: Option<&str>) -> u8 {
    match colour {
        Some("secondary") => COLOUR_SECONDARY,
        Some("accent") => COLOUR_ACCENT,
        Some("dark") => COLOUR_DARK,
        _ => COLOUR_PRIMARY,
    }
}

/// Blade `k`'s draw `salt` in the figure `seed`, uniform in [0, 1).
fn draw(seed: u32, k: u32, salt: u32) -> f64 {
    let mut h = seed.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B) ^ salt.wrapping_mul(0xC2B2_AE35);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f64 / 4_294_967_296.0
}

/// One blade's shape: metres and radians.
struct Blade {
    /// The way it leans, and how far from upright at the base.
    yaw: f64,
    lean: f64,
    length: f64,
    width: f64,
    /// Bent over this much more by the tip, turned sideways by `turn`, the strip rolled about itself by `twist`.
    curl: f64,
    turn: f64,
    twist: f64,
}

/// One blade: a strip nearly straight at the base, arching over toward the tip (the bend grows as the
/// square of the way along), widest low down and narrowing to a point.
fn blade(mesh: &mut FigureMesh, b: &Blade, origin: [f64; 3], segs: usize, role: u8) {
    let seg = b.length / segs as f64;
    let mut p = origin;
    let base = mesh.positions.len() as u32;
    let id = mesh.blade.last().map_or(0, |x| x + 1);
    // Bent past level it hangs, but never folds back under itself.
    let angle = |t: f64| (b.lean + b.curl * t * t).min(2.4);
    for i in 0..=segs {
        let t = i as f64 / segs as f64;
        let half = 0.5 * b.width * (1.0 - t * t);
        let (sy, cy) = (b.yaw + b.turn * t * t).sin_cos_d();
        let (sa, ca) = angle(t).sin_cos_d();
        let (sr, cr) = (b.twist * t).sin_cos_d();
        // The strip's upper face, and its width direction rolled toward it.
        let face = [-ca * sy, sa, -ca * cy];
        let side = [cr * cy + sr * face[0], sr * face[1], -cr * sy + sr * face[2]];
        // Lit mostly as if facing up and out: soft, matte grass shading, no dark backs on the
        // double-sided strip; a little of the face's own, so the arch shows.
        let n = norm([sy * 0.35 + 0.3 * face[0], 1.0 + 0.3 * face[1], cy * 0.35 + 0.3 * face[2]]);
        for s in [-1.0, 1.0] {
            // A blade that droops to the ground lies on it.
            let q = [p[0] + s * half * side[0], (p[1] + s * half * side[1]).max(0.0), p[2] + s * half * side[2]];
            mesh.positions.push(q.map(|v| v as f32));
            mesh.normals.push(n.map(|v| v as f32));
            mesh.along.push(t as f32);
            mesh.blade.push(id);
            mesh.role.push(role);
            mesh.ao.push((0.50 + 0.50 * t).clamp(0.45, 1.0) as f32);
        }
        let mid = t + 0.5 / segs as f64;
        let (sa, ca) = angle(mid).sin_cos_d();
        let (sy, cy) = (b.yaw + b.turn * mid * mid).sin_cos_d();
        p = [p[0] + seg * sa * sy, (p[1] + seg * ca).max(0.0), p[2] + seg * sa * cy];
    }
    let top = mesh.positions[base as usize..].iter().fold(0.0f32, |h, q| h.max(q[1]));
    for n in base as usize..mesh.positions.len() {
        mesh.flex.push(mesh.along[n] * mesh.along[n] * top);
    }
    for i in 0..segs as u32 {
        let v = base + 2 * i;
        if i + 1 < segs as u32 {
            mesh.indices.extend_from_slice(&[v, v + 1, v + 2, v + 1, v + 3, v + 2]);
        } else {
            mesh.indices.extend_from_slice(&[v, v + 1, v + 2]);
        }
    }
}

/// One tapered, gently curving stalk (trunk or shrub stem).
struct Stalk {
    origin: [f64; 3],
    yaw: f64,
    lean: f64,
    length: f64,
    radius: f64,
    taper: f64,
    bend: f64,
    bend_yaw: f64,
    ribs: f64,
    segs: usize,
    sides: usize,
    flex: f32,
    role: u8,
}

fn stalk(mesh: &mut FigureMesh, s: &Stalk) -> Anchor {
    let base = mesh.positions.len() as u32;
    let id = mesh.blade.last().map_or(0, |x| x + 1);
    let (sl, cl) = s.yaw.sin_cos_d();
    let (sb, cb) = s.bend_yaw.sin_cos_d();
    let (sa, ca) = s.lean.sin_cos_d();
    let dir0 = [sa * sl, ca, sa * cl];
    let bend_dir = [sb, 0.0, cb];
    let mut prev_pos = s.origin;
    let mut last_dir = dir0;

    for i in 0..=s.segs {
        let t = i as f64 / s.segs as f64;
        // Centreline curves smoothly along `bend_dir` as t^2.
        let sway = s.bend * 0.25 * s.length * t * t;
        let center = [
            s.origin[0] + dir0[0] * s.length * t + bend_dir[0] * sway,
            s.origin[1] + dir0[1] * s.length * t,
            s.origin[2] + dir0[2] * s.length * t + bend_dir[2] * sway,
        ];
        if i > 0 {
            last_dir = norm([center[0] - prev_pos[0], center[1] - prev_pos[1], center[2] - prev_pos[2]]);
        }
        prev_pos = center;

        let r = s.radius * (1.0 - 0.85 * s.taper * t);
        let (u, w) = ortho_basis(last_dir);
        let height_f = (center[1] - s.origin[1]).max(0.0) as f32;
        for j in 0..s.sides {
            let ang = j as f64 * std::f64::consts::TAU / s.sides as f64;
            let (s_a, c_a) = ang.sin_cos_d();
            let rib = 1.0 + s.ribs * 0.14 * (ang * s.sides as f64 * 0.5).cos_d();
            let n = norm([
                u[0] * c_a + w[0] * s_a,
                u[1] * c_a + w[1] * s_a,
                u[2] * c_a + w[2] * s_a,
            ]);
            let p = [center[0] + n[0] * r * rib, center[1] + n[1] * r * rib, center[2] + n[2] * r * rib];
            mesh.positions.push(p.map(|v| v as f32));
            mesh.normals.push(n.map(|v| v as f32));
            mesh.along.push(t as f32);
            mesh.flex.push((t as f32) * (t as f32) * height_f * s.flex);
            mesh.blade.push(id);
            mesh.role.push(s.role);
            mesh.ao.push((0.52 + 0.48 * t).clamp(0.45, 1.0) as f32);
        }
    }

    let stride = s.sides as u32;
    for i in 0..s.segs as u32 {
        let r0 = base + i * stride;
        let r1 = r0 + stride;
        for j in 0..stride {
            let jn = (j + 1) % stride;
            mesh.indices.extend_from_slice(&[r0 + j, r0 + jn, r1 + j, r0 + jn, r1 + jn, r1 + j]);
        }
    }

    Anchor { pos: prev_pos, dir: last_dir, height_m: (prev_pos[1] - s.origin[1]).max(0.0) }
}

/// Tree crown: either one shaped volume (closed) or a cluster of overlapping lobes (open).
struct Crown {
    base: [f64; 3],
    radius: f64,
    height: f64,
    /// 0.0 = spire/conifer, 0.5 = rounded dome, 1.0 = flat umbrella.
    shape: f64,
    /// 0.0 = dense single mass, 1.0 = airy cluster of sub-lobes.
    openness: f64,
    lumps: f64,
    seed: u32,
    lod: u8,
    flex: f32,
    role: u8,
}

fn crown(mesh: &mut FigureMesh, c: &Crown) {
    let lobes: usize = if c.openness > 0.35 {
        let n = 2 + (c.openness * 3.0).round() as usize;
        if c.lod == 0 { n.min(5) } else { n.min(3) }
    } else {
        1
    };
    let (sides, rings) = if c.lod == 0 {
        if lobes == 1 { (10, 4) } else { (7, 2) }
    } else if lobes == 1 {
        (6, 2)
    } else {
        (5, 1)
    };
    // Umbrella crowns sit higher and flatter; spires taper tall.
    let shape_squash = 1.0 - 0.55 * c.shape;
    let lobe_h = c.height * (0.65 + 0.35 * (1.0 - c.openness * 0.4)) * shape_squash.max(0.45);
    for l in 0..lobes {
        let r = |salt: u32| draw(c.seed, l as u32, salt);
        let (dx, dy, dz, sc) = if l == 0 {
            (0.0, 0.0, 0.0, if lobes == 1 { 1.0 } else { 0.85 })
        } else {
            let a = (l as f64 - 1.0) * 2.399_963 + 0.6 * (r(1) - 0.5);
            let (sa, ca) = a.sin_cos_d();
            let dist = c.radius * (0.35 + 0.4 * c.openness) * (0.7 + 0.5 * r(2));
            let y_off = c.height * (0.1 + 0.35 * r(3));
            (ca * dist, y_off, sa * dist, 0.5 + 0.3 * r(4))
        };
        let b = Blob {
            center: [c.base[0] + dx, c.base[1] + dy - lobe_h * 0.12, c.base[2] + dz],
            radius: c.radius * sc,
            height: lobe_h * sc,
            shape: c.shape,
            lumps: c.lumps,
            seed: c.seed ^ (l as u32).wrapping_mul(0x85EB_CA6B),
            sides,
            rings,
            closed_bottom: true,
            base_h: c.base[1],
            flex: c.flex,
            role: c.role,
        };
        blob(mesh, &b);
    }
}

/// Low-poly organic dome/ellipsoid used for crowns, shrub foliage and cushion carpets.
struct Blob {
    center: [f64; 3],
    radius: f64,
    height: f64,
    /// 0.0 = spire/cone profile, 0.5 = ellipsoid, 1.0 = flattened umbrella cap.
    shape: f64,
    lumps: f64,
    seed: u32,
    sides: usize,
    rings: usize,
    closed_bottom: bool,
    base_h: f64,
    flex: f32,
    role: u8,
}

fn blob(mesh: &mut FigureMesh, b: &Blob) {
    let base_idx = mesh.positions.len() as u32;
    let id = mesh.blade.last().map_or(0, |x| x + 1);
    let phase = draw(b.seed, 0, 1) * std::f64::consts::TAU;
    let lump_scale = |ang: f64, t: f64| -> f64 {
        if b.lumps <= 0.0 {
            return 1.0;
        }
        let wave = (ang * 3.0 + phase).sin_d() * 0.5 + (ang * 2.0 - phase * 0.7 + t * 2.4).cos_d() * 0.5;
        1.0 + b.lumps * 0.18 * wave
    };

    let ring_count = b.rings;
    for i in 0..ring_count {
        let t = i as f64 / ring_count as f64;
        // Height profile: 0 at rim, rising smoothly to apex.
        let y_frac = if b.shape < 0.35 {
            // Spire: linear rise.
            t
        } else {
            // Dome/umbrella: steeper near the rim.
            (t * std::f64::consts::FRAC_PI_2).sin_d()
        };
        let r_frac = if b.shape < 0.35 {
            // Spire: tapers linearly to apex.
            1.0 - t * 0.92
        } else if b.shape > 0.65 {
            // Umbrella: stays wide, then closes cleanly at the top.
            (1.0 - t * t * t).max(0.0).sqrt()
        } else {
            // Ellipsoid: circular arc.
            (t * std::f64::consts::FRAC_PI_2).cos_d()
        };
        for j in 0..b.sides {
            let ang = j as f64 * std::f64::consts::TAU / b.sides as f64;
            let (sa, ca) = ang.sin_cos_d();
            let ls = lump_scale(ang, t);
            let rr = b.radius * r_frac * ls;
            let p = [b.center[0] + ca * rr, b.center[1] + b.height * y_frac, b.center[2] + sa * rr];
            let n = norm([ca * (1.0 - 0.5 * y_frac), 0.35 + 0.9 * y_frac, sa * (1.0 - 0.5 * y_frac)]);
            let h_rel = (p[1] - b.base_h).max(0.0) as f32;
            mesh.positions.push(p.map(|v| v as f32));
            mesh.normals.push(n.map(|v| v as f32));
            mesh.along.push(y_frac as f32);
            mesh.flex.push(h_rel * b.flex * 0.5);
            mesh.blade.push(id);
            mesh.role.push(b.role);
            let occ = (0.48 + 0.52 * y_frac).clamp(0.45, 1.0) as f32;
            mesh.ao.push(occ);
        }
    }

    // Apex vertex.
    let apex_idx = mesh.positions.len() as u32;
    let apex = [b.center[0], b.center[1] + b.height, b.center[2]];
    let apex_h = (apex[1] - b.base_h).max(0.0) as f32;
    mesh.positions.push(apex.map(|v| v as f32));
    mesh.normals.push([0.0, 1.0, 0.0]);
    mesh.along.push(1.0);
    mesh.flex.push(apex_h * b.flex * 0.5);
    mesh.blade.push(id);
    mesh.role.push(b.role);
    mesh.ao.push(1.0);

    let stride = b.sides as u32;
    for i in 0..(ring_count - 1) as u32 {
        let r0 = base_idx + i * stride;
        let r1 = r0 + stride;
        for j in 0..stride {
            let jn = (j + 1) % stride;
            mesh.indices.extend_from_slice(&[r0 + j, r0 + jn, r1 + j, r0 + jn, r1 + jn, r1 + j]);
        }
    }
    let last_ring = base_idx + (ring_count - 1) as u32 * stride;
    for j in 0..stride {
        let jn = (j + 1) % stride;
        mesh.indices.extend_from_slice(&[last_ring + j, last_ring + jn, apex_idx]);
    }

    if b.closed_bottom {
        let bot_idx = mesh.positions.len() as u32;
        mesh.positions.push(b.center.map(|v| v as f32));
        mesh.normals.push([0.0, -1.0, 0.0]);
        mesh.along.push(0.0);
        mesh.flex.push((b.center[1] - b.base_h).max(0.0) as f32 * b.flex * 0.35);
        mesh.blade.push(id);
        mesh.role.push(b.role);
        mesh.ao.push(0.45);
        for j in 0..stride {
            let jn = (j + 1) % stride;
            mesh.indices.extend_from_slice(&[bot_idx, base_idx + jn, base_idx + j]);
        }
    }
}

/// Tiny 4-triangle pyramid bud used for LOD0-only flower/fruit/spore marks.
fn accent_bud(mesh: &mut FigureMesh, center: [f64; 3], radius: f64, flex: f32, role: u8) {
    let base = mesh.positions.len() as u32;
    let id = mesh.blade.last().map_or(0, |x| x + 1);
    let h = radius * 1.15;
    let verts = [
        ([center[0] + radius, center[1], center[2]], [0.8, 0.4, 0.0], 0.85f32),
        ([center[0] - radius * 0.5, center[1], center[2] + radius * 0.866], [-0.4, 0.4, 0.7], 0.85),
        ([center[0] - radius * 0.5, center[1], center[2] - radius * 0.866], [-0.4, 0.4, -0.7], 0.85),
        ([center[0], center[1] + h, center[2]], [0.0, 1.0, 0.0], 1.0),
    ];
    for (p, n, ao) in verts {
        mesh.positions.push(p.map(|v| v as f32));
        mesh.normals.push(norm(n).map(|v| v as f32));
        mesh.along.push(1.0);
        mesh.flex.push((p[1].max(0.0) as f32) * flex * 0.5);
        mesh.blade.push(id);
        mesh.role.push(role);
        mesh.ao.push(ao);
    }
    mesh.indices.extend_from_slice(&[
        base, base + 1, base + 3,
        base + 1, base + 2, base + 3,
        base + 2, base, base + 3,
        base, base + 2, base + 1,
    ]);
}

/// Tiny 2-triangle bark spikes arranged spirally along a stalk for LOD0 `thorns`/`spines`.
fn thorn_spikes(mesh: &mut FigureMesh, s: &Stalk, count: usize, seed: u32) {
    let (sl, cl) = s.yaw.sin_cos_d();
    let (sb, cb) = s.bend_yaw.sin_cos_d();
    let (sa, ca) = s.lean.sin_cos_d();
    let dir0 = [sa * sl, ca, sa * cl];
    let bend_dir = [sb, 0.0, cb];
    let (u, w) = ortho_basis(dir0);
    let id = mesh.blade.last().map_or(0, |x| x + 1);
    for k in 0..count {
        let t = 0.22 + 0.58 * (k as f64 + 0.5) / count as f64;
        let sway = s.bend * 0.25 * s.length * t * t;
        let center = [
            s.origin[0] + dir0[0] * s.length * t + bend_dir[0] * sway,
            s.origin[1] + dir0[1] * s.length * t,
            s.origin[2] + dir0[2] * s.length * t + bend_dir[2] * sway,
        ];
        let ang = k as f64 * 2.399_963 + draw(seed, k as u32, 7) * 0.5;
        let (sa_a, ca_a) = ang.sin_cos_d();
        let out = norm([u[0] * ca_a + w[0] * sa_a, u[1] * ca_a + w[1] * sa_a, u[2] * ca_a + w[2] * sa_a]);
        let r = s.radius * (1.0 - 0.85 * s.taper * t);
        let spike_len = (s.length * 0.045).max(r * 1.4).min(0.35);
        let spike_w = (r * 0.38).max(0.012);
        let side = norm([
            dir0[1] * out[2] - dir0[2] * out[1],
            dir0[2] * out[0] - dir0[0] * out[2],
            dir0[0] * out[1] - dir0[1] * out[0],
        ]);
        let p0 = [center[0] + out[0] * r * 0.9 + side[0] * spike_w, center[1] + out[1] * r * 0.9 + side[1] * spike_w, center[2] + out[2] * r * 0.9 + side[2] * spike_w];
        let p1 = [center[0] + out[0] * r * 0.9 - side[0] * spike_w, center[1] + out[1] * r * 0.9 - side[1] * spike_w, center[2] + out[2] * r * 0.9 - side[2] * spike_w];
        let p2 = [center[0] + out[0] * (r + spike_len), center[1] + out[1] * (r + spike_len) + spike_w * 0.35, center[2] + out[2] * (r + spike_len)];
        let base = mesh.positions.len() as u32;
        let h_rel = (center[1] - s.origin[1]).max(0.0) as f32;
        for (p, ao) in [(p0, 0.72f32), (p1, 0.72), (p2, 0.95)] {
            mesh.positions.push(p.map(|v| v as f32));
            mesh.normals.push(out.map(|v| v as f32));
            mesh.along.push(t as f32);
            mesh.flex.push((t as f32) * (t as f32) * h_rel * s.flex);
            mesh.blade.push(id);
            mesh.role.push(COLOUR_ACCENT);
            mesh.ao.push(ao);
        }
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 1]);
    }
}

fn ortho_basis(dir: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let helper = if dir[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let u = norm([
        helper[1] * dir[2] - helper[2] * dir[1],
        helper[2] * dir[0] - helper[0] * dir[2],
        helper[0] * dir[1] - helper[1] * dir[0],
    ]);
    let w = [
        dir[1] * u[2] - dir[2] * u[1],
        dir[2] * u[0] - dir[0] * u[2],
        dir[0] * u[1] - dir[1] * u[0],
    ];
    (u, w)
}

fn norm(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
    [v[0] / l, v[1] / l, v[2] / l]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::RolesTable;

    fn sample_inputs(height_m: f64, openness: f64, crown: f64, clumping: f64) -> BTreeMap<String, f64> {
        [
            ("height_m".to_string(), height_m),
            ("crown".to_string(), crown),
            ("crown_size".to_string(), 0.35),
            ("openness".to_string(), openness),
            ("clumping".to_string(), clumping),
            ("blade".to_string(), 0.5),
            ("twist".to_string(), 0.3),
            ("rough".to_string(), 0.4),
            ("u".to_string(), 0.5),
        ]
        .into()
    }

    #[test]
    fn tuft_is_real_size_finite_and_under_its_cap() {
        let roles = RolesTable::load().unwrap();
        let fig = roles.figures.iter().find(|f| f.id == roles.plants.tuft_figure).unwrap();
        for (v, seed) in roles.plants.variants.iter().flat_map(|v| (0..4).map(move |s| (v, s))) {
            let inputs = &v.inputs;
            let a = build(fig, inputs, seed);
            let b = build(fig, inputs, seed);
            assert!(a.triangles() > 0);
            assert_eq!(a.positions, b.positions, "deterministic");
            assert_ne!(a.positions, build(fig, inputs, seed + 1).positions, "seeds differ");
            // The plan's tuft cap (lod_tris LOD0 for a tuft, docs/plants-3d-plan.md §3).
            assert!(a.triangles() <= 120, "{} triangles", a.triangles());
            assert!(a.positions.iter().chain(&a.normals).flatten().all(|v| v.is_finite()));
            let top = a.positions.iter().map(|p| p[1]).fold(0.0f32, f32::max) as f64;
            let h = inputs["height_m"];
            assert!(top > 0.2 * h && top <= h, "tuft {top} m against height {h} m");
        }
    }

    #[test]
    fn canopy_shrub_and_carpet_build_deterministically_under_caps() {
        let roles = RolesTable::load().unwrap();
        let fig = |id: &str| roles.figures.iter().find(|f| f.id == id || f.id.rsplit(':').next() == Some(id)).unwrap_or_else(|| panic!("missing figure {id}"));

        let canopy_in = sample_inputs(12.0, 0.7, 0.4, 0.5);
        let c0 = build_lod(fig("canopy"), &canopy_in, 7, 0);
        let c1 = build_lod(fig("canopy"), &canopy_in, 7, 1);
        assert_eq!(c0.positions, build_lod(fig("canopy"), &canopy_in, 7, 0).positions);
        assert!(c0.triangles() > 0 && c0.triangles() <= 1500, "canopy LOD0 {} tris", c0.triangles());
        assert!(c1.triangles() > 0 && c1.triangles() <= 300, "canopy LOD1 {} tris", c1.triangles());
        assert!(c0.positions.iter().chain(&c0.normals).flatten().all(|v| v.is_finite()));
        assert_eq!(c0.positions.len(), c0.role.len());
        let top = c0.positions.iter().map(|p| p[1]).fold(0.0f32, f32::max);
        assert!(top > 6.0 && top < 20.0, "canopy top {top} m");

        let shrub_in = sample_inputs(2.2, 0.8, 0.6, 0.4);
        let s0 = build_lod(fig("shrub"), &shrub_in, 3, 0);
        let s1 = build_lod(fig("shrub"), &shrub_in, 3, 1);
        assert!(s0.triangles() > 0 && s0.triangles() <= 1500, "shrub LOD0 {} tris", s0.triangles());
        assert!(s1.triangles() > 0 && s1.triangles() <= 300, "shrub LOD1 {} tris", s1.triangles());
        assert!(s0.role.contains(&COLOUR_SECONDARY) && s0.role.contains(&COLOUR_PRIMARY), "stems and foliage roles");

        let carpet_in = sample_inputs(0.25, 0.5, 0.5, 1.0);
        let k0 = build_lod(fig("carpet"), &carpet_in, 5, 0);
        let k1 = build_lod(fig("carpet"), &carpet_in, 5, 1);
        assert!(k0.triangles() > 0 && k0.triangles() <= 200, "carpet LOD0 {} tris", k0.triangles());
        assert!(k1.triangles() > 0 && k1.triangles() <= 50, "carpet LOD1 {} tris", k1.triangles());
        assert!(k0.positions.iter().chain(&k0.normals).flatten().all(|v| v.is_finite()));
    }

    #[test]
    fn blades_arch_toward_the_tip() {
        let mut m = FigureMesh::default();
        blade(&mut m, &Blade { yaw: 0.0, lean: 0.2, length: 1.0, width: 0.0, curl: 1.2, turn: 0.0, twist: 0.0 }, [0.0; 3], BLADE_SEGMENTS, COLOUR_PRIMARY);
        let steps: Vec<f64> = (0..BLADE_SEGMENTS)
            .map(|i| {
                let (a, b) = (m.positions[2 * i], m.positions[2 * i + 2]);
                ((b[2] - a[2]) as f64).atan2_d((b[1] - a[1]) as f64)
            })
            .collect();
        let bends: Vec<f64> = steps.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(bends[0] > 0.0 && bends.windows(2).all(|w| w[1] > w[0]), "{steps:?}");
    }

    #[test]
    fn values_read_ramps_and_scales() {
        let i: BTreeMap<String, f64> = [("x".to_string(), 0.5)].into();
        let ramp: toml::Value = toml::from_str::<toml::Table>("v = { from = \"x\", ramp = [[0.0, 2.0], [1.0, 4.0]] }").unwrap()["v"].clone();
        assert_eq!(part_value(&ramp, &i), Some(3.0));
        let lin: toml::Value = toml::from_str::<toml::Table>("v = { from = \"x\", scale = 2.0, add = 1 }").unwrap()["v"].clone();
        assert_eq!(part_value(&lin, &i), Some(2.0));
    }

    #[test]
    fn ao_is_bounded_and_matches_position_count() {
        let roles = RolesTable::load().unwrap();
        let fig = |id: &str| roles.figures.iter().find(|f| f.id == id || f.id.rsplit(':').next() == Some(id)).unwrap();
        let cases = [
            ("herb", sample_inputs(0.35, 0.8, 0.5, 0.5)),
            ("carpet", sample_inputs(0.20, 0.5, 0.5, 1.0)),
            ("shrub", sample_inputs(2.0, 0.8, 0.5, 0.4)),
            ("canopy", sample_inputs(12.0, 0.7, 0.5, 0.5)),
        ];
        for (id, inputs) in cases {
            for lod in [0u8, 1] {
                let m = build_lod(fig(id), &inputs, 11, lod);
                assert_eq!(m.ao.len(), m.positions.len(), "{id} LOD{lod} ao len");
                assert!(m.ao.iter().all(|&v| v.is_finite() && (0.45..=1.0).contains(&v)), "{id} LOD{lod} ao out of range");
                let min_ao = m.ao.iter().copied().fold(1.0f32, f32::min);
                let max_ao = m.ao.iter().copied().fold(0.0f32, f32::max);
                assert!(min_ao < max_ao, "{id} LOD{lod} should shade occlusion");
            }
        }
    }

    #[test]
    fn trait_gated_marks_emit_accent_at_lod0_within_caps() {
        let roles = RolesTable::load().unwrap();
        let fig = |id: &str| roles.figures.iter().find(|f| f.id == id || f.id.rsplit(':').next() == Some(id)).unwrap();

        // Plain forms emit no accent vertices.
        let plain_canopy = build_lod(fig("canopy"), &sample_inputs(12.0, 0.7, 0.5, 0.5), 7, 0);
        assert!(!plain_canopy.role.contains(&COLOUR_ACCENT));
        let plain_herb = build_lod(fig("herb"), &sample_inputs(0.4, 1.0, 0.5, 0.5), 7, 0);
        assert!(!plain_herb.role.contains(&COLOUR_ACCENT));

        // Flowers on canopy and herb (worst-case openness = 1.0).
        let mut flow_canopy = sample_inputs(12.0, 0.7, 0.5, 0.5);
        flow_canopy.insert("trait:flowers".into(), 1.0);
        let fc0 = build_lod(fig("canopy"), &flow_canopy, 7, 0);
        let fc1 = build_lod(fig("canopy"), &flow_canopy, 7, 1);
        assert!(fc0.role.contains(&COLOUR_ACCENT), "canopy flowers accent at LOD0");
        assert!(!fc1.role.contains(&COLOUR_ACCENT), "no accent marks at LOD1");
        assert!(fc0.triangles() <= 1500, "canopy flowers {} tris", fc0.triangles());

        let mut flow_herb = sample_inputs(0.4, 1.0, 0.5, 0.5);
        flow_herb.insert("trait:flowers".into(), 1.0);
        let fh0 = build_lod(fig("herb"), &flow_herb, 7, 0);
        assert!(fh0.role.contains(&COLOUR_ACCENT), "herb flowers accent at LOD0");
        assert!(fh0.triangles() <= 120, "herb flowers {} tris", fh0.triangles());

        // Thorns on canopy and shrub.
        let mut thorn_in = sample_inputs(12.0, 0.7, 0.5, 0.5);
        thorn_in.insert("trait:thorns".into(), 1.0);
        let tc0 = build_lod(fig("canopy"), &thorn_in, 7, 0);
        assert!(tc0.role.contains(&COLOUR_ACCENT), "canopy thorns accent at LOD0");
        assert!(tc0.triangles() <= 1500, "canopy thorns {} tris", tc0.triangles());

        let mut thorn_shrub = sample_inputs(2.2, 0.8, 0.5, 0.4);
        thorn_shrub.insert("trait:thorns".into(), 1.0);
        let ts0 = build_lod(fig("shrub"), &thorn_shrub, 7, 0);
        assert!(ts0.role.contains(&COLOUR_ACCENT), "shrub thorns accent at LOD0");
        assert!(ts0.triangles() <= 1500, "shrub thorns {} tris", ts0.triangles());

        // Needles narrow the canopy crown into a sharper spire.
        let mut needle_in = sample_inputs(12.0, 0.2, 0.8, 0.5);
        let wide = build_lod(fig("canopy"), &needle_in, 7, 0);
        needle_in.insert("trait:needles".into(), 1.0);
        let spire = build_lod(fig("canopy"), &needle_in, 7, 0);
        let max_r = |m: &FigureMesh| m.positions.iter().map(|p| (p[0] * p[0] + p[2] * p[2]).sqrt()).fold(0.0f32, f32::max);
        assert!(max_r(&spire) < max_r(&wide), "needles crown should be narrower: {} vs {}", max_r(&spire), max_r(&wide));
        assert!(spire.triangles() <= 1500);
    }
}
