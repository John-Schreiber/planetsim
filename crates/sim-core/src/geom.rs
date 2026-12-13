//! Vector and rotation helpers on the unit sphere: `V3` directions, `Mat3`
//! rotations, longitude and latitude, and tangent frames.
//!
//! The world's grid itself lives in the `sim-space` crate (an adaptive
//! cube-sphere quadtree); this module holds only the small, stateless math
//! every crate shares.

use crate::dmath::DetMath;

pub type V3 = [f64; 3];
pub type Mat3 = [[f64; 3]; 3];

pub const MAT3_IDENTITY: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

#[inline]
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
#[inline]
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
#[inline]
pub fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}
#[inline]
pub fn normalize(a: V3) -> V3 {
    scale(a, 1.0 / length(a))
}
#[inline]
pub fn triple(a: V3, b: V3, c: V3) -> f64 {
    dot(a, cross(b, c))
}
/// `v`'s part tangent to the sphere at `p`, normalised (`None` if ~zero).
#[inline]
pub fn tangent(p: V3, v: V3) -> Option<V3> {
    let t = sub(v, scale(p, dot(v, p)));
    let l = length(t);
    (l > 1e-12).then(|| scale(t, 1.0 / l))
}
#[inline]
pub fn mat3_apply(m: &Mat3, v: V3) -> V3 {
    [0, 1, 2].map(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}
#[inline]
pub fn mat3_apply_t(m: &Mat3, v: V3) -> V3 {
    [0, 1, 2].map(|c| m[0][c] * v[0] + m[1][c] * v[1] + m[2][c] * v[2])
}
pub fn mat3_mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut m = [[0.0; 3]; 3];
    for (r, row) in m.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    m
}
#[inline]
pub fn mat3_transpose(a: &Mat3) -> Mat3 {
    [0, 1, 2].map(|r| [0, 1, 2].map(|c| a[c][r]))
}

/// Unit vector for longitude/latitude in radians (z is the polar axis).
pub fn from_lon_lat(lon: f64, lat: f64) -> V3 {
    let c = lat.cos_d();
    [c * lon.cos_d(), c * lon.sin_d(), lat.sin_d()]
}

/// Local east and north unit vectors at a point on the unit sphere. At the
/// poles, where east is undefined, east is taken along +x.
pub fn tangent_frame(p: V3) -> (V3, V3) {
    let e = cross([0.0, 0.0, 1.0], p);
    let e = if dot(e, e) < 1e-18 { [1.0, 0.0, 0.0] } else { normalize(e) };
    (e, cross(p, e))
}

pub fn to_lon_lat(p: V3) -> (f64, f64) {
    (p[1].atan2_d(p[0]), p[2].clamp(-1.0, 1.0).asin_d())
}

