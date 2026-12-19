//! Shared viewer math: sRGB conversions, Hermite smoothstep, simulation/Bevy
//! coordinate conversions, and geographic coordinate formatting.

use bevy::prelude::Vec3;
use sim::geom::V3;

/// sRGB component (0..1) to linear light (0..1).
pub(crate) fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// sRGB 0..255 channel to linear light (0..1).
pub(crate) fn srgb8_to_linear(v: f64) -> f32 {
    srgb_to_linear((v / 255.0).clamp(0.0, 1.0) as f32)
}

/// sRGB RGB (0..1) to linear RGB (0..1).
#[allow(dead_code)]
pub(crate) fn srgb_to_linear_rgb(c: [f32; 3]) -> [f32; 3] {
    c.map(srgb_to_linear)
}

/// sRGB RGB (0..255) to linear RGB (0..1).
pub(crate) fn srgb8_to_linear_rgb(c: [f64; 3]) -> [f32; 3] {
    c.map(srgb8_to_linear)
}

/// Linear light (0..1) to sRGB component (0..1).
pub(crate) fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// Linear RGB (0..1) to sRGB RGB (0..1).
#[allow(dead_code)]
pub(crate) fn linear_to_srgb_rgb(c: [f32; 3]) -> [f32; 3] {
    c.map(linear_to_srgb)
}

/// Cubic Hermite ease on `[0, 1]`: `t² (3 - 2t)` after clamping.
pub(crate) fn smoothstep01(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Cubic Hermite smoothstep from `edge0` to `edge1`.
pub(crate) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    smoothstep01((x - edge0) / (edge1 - edge0))
}

/// Simulation coordinates (z polar axis) to Bevy coordinates (y up).
pub(crate) const fn to_bevy(p: V3) -> Vec3 {
    Vec3::new(p[0] as f32, p[2] as f32, -p[1] as f32)
}

/// [`to_bevy`] in double precision.
pub(crate) const fn to_bevy_f64(p: V3) -> V3 {
    [p[0], p[2], -p[1]]
}

/// Bevy coordinates (y up) to simulation coordinates (z polar axis).
pub(crate) fn to_sim(v: Vec3) -> V3 {
    [v.x as f64, -v.z as f64, v.y as f64]
}

/// Unit simulation direction to `(lat_deg, lon_deg)`.
pub(crate) fn dir_to_lat_lon_deg(dir: V3) -> (f64, f64) {
    let lat = dir[2].clamp(-1.0, 1.0).asin().to_degrees();
    let lon = dir[1].atan2(dir[0]).to_degrees();
    (lat, lon)
}

fn hemispheres(lat_deg: f64, lon_deg: f64) -> (&'static str, &'static str) {
    (if lat_deg >= 0.0 { "N" } else { "S" }, if lon_deg >= 0.0 { "E" } else { "W" })
}

/// Compact geographic coordinates: `"30.0°N 90.0°W"`.
pub(crate) fn lat_lon_string(lat_deg: f64, lon_deg: f64) -> String {
    let (ns, ew) = hemispheres(lat_deg, lon_deg);
    format!("{:.1}°{ns} {:.1}°{ew}", lat_deg.abs(), lon_deg.abs())
}

/// Fixed-width geographic coordinates for the status bar: `"30.0°N  90.0°W"`.
pub(crate) fn lat_lon_aligned(lat_deg: f64, lon_deg: f64) -> String {
    let (ns, ew) = hemispheres(lat_deg, lon_deg);
    format!("{:>4.1}°{ns} {:>5.1}°{ew}", lat_deg.abs(), lon_deg.abs())
}

/// Symbols drawn on the planet (rivers, animals) fade out towards the
/// horizon: no haze tints them, and one drawn `lift` above the ground stands
/// against the sky from where the line of sight that touches the ground
/// passes under it. 0 from there on, and from 85 % of the way to the horizon
/// at most. `altitude` is the eye's, `distance` from the eye to the symbol;
/// all in planet radii.
pub(crate) fn horizon_fade(altitude: f32, lift: f32, distance: f32) -> f32 {
    let tangent = |height: f32| (height * (height + 2.0)).max(0.0).sqrt();
    let horizon = tangent(altitude);
    let end = (horizon - tangent(lift)).min(0.85 * horizon);
    if end <= 0.0 || distance >= end { 0.0 } else { 1.0 - smoothstep(0.6, 1.0, distance / end) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_roundtrip() {
        for i in 0..=20 {
            let s = i as f32 / 20.0;
            let lin = srgb_to_linear(s);
            let back = linear_to_srgb(lin);
            assert!((back - s).abs() < 1e-5, "{s} -> {lin} -> {back}");
        }
    }

    #[test]
    fn smoothstep_bounds_and_midpoint() {
        assert_eq!(smoothstep01(-1.0), 0.0);
        assert_eq!(smoothstep01(0.5), 0.5);
        assert_eq!(smoothstep01(2.0), 1.0);
        assert_eq!(smoothstep(10.0, 20.0, 15.0), 0.5);
    }

    #[test]
    fn coord_roundtrip() {
        let p = [0.3, -0.5, 0.8];
        let back = to_sim(to_bevy(p));
        for k in 0..3 {
            assert!((back[k] - p[k]).abs() < 1e-6);
        }
    }

    #[test]
    fn lat_lon_formats() {
        assert_eq!(lat_lon_string(30.0, -90.0), "30.0°N 90.0°W");
        assert_eq!(lat_lon_aligned(0.0, 0.0), " 0.0°N   0.0°E");
    }
}
