//! The rain–snow partition: one function for the sim and the microclimate.
//!
//! The share of precipitation that falls as snow is a logistic in air
//! temperature around `rain_snow_c`, whose 10–90 % transition is
//! `rain_snow_width_k` wide. Both constants live in one place,
//! `crates/sim/data/microclimate.toml` `[snow]` (microclimate spec
//! decision 9): the sim's cryosphere reads them for accumulation and µ
//! for its snow fraction, so a leaf's ice and the snow drawn on it agree
//! on what falls as snow.

use crate::dmath::DetMath;

/// `ln 9`: a logistic reaches 10 % and 90 % at ± `ln 9` scale lengths
/// from its midpoint.
const LN_9: f64 = 2.197_224_577_336_219_6;

/// The partition's constants (`microclimate.toml` `[snow]`).
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
pub struct RainSnow {
    /// Temperature at which half of the precipitation falls as snow, °C.
    pub rain_snow_c: f64,
    /// 10–90 % width of the transition, K.
    pub rain_snow_width_k: f64,
}

impl RainSnow {
    /// Share of precipitation falling as snow at air temperature `t_c`, 0–1.
    pub fn snow_fraction(&self, t_c: f64) -> f64 {
        snow_fraction(t_c, self.rain_snow_c, self.rain_snow_width_k)
    }
}

/// Share of precipitation falling as snow at air temperature `t_c` (°C),
/// 0–1: a logistic around `rain_snow_c` with 10–90 % width `width_k`. A
/// width of zero is a step at `rain_snow_c` (snow at or below it).
pub fn snow_fraction(t_c: f64, rain_snow_c: f64, width_k: f64) -> f64 {
    if width_k <= 0.0 {
        return if t_c <= rain_snow_c { 1.0 } else { 0.0 };
    }
    let scale = width_k / (2.0 * LN_9);
    let x = ((t_c - rain_snow_c) / scale).clamp(-700.0, 700.0);
    1.0 / (1.0 + x.exp_d())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_at_the_threshold_and_ten_ninety_across_the_width() {
        let p = RainSnow { rain_snow_c: 1.0, rain_snow_width_k: 3.0 };
        assert!((p.snow_fraction(1.0) - 0.5).abs() < 1e-12);
        assert!((p.snow_fraction(-0.5) - 0.9).abs() < 1e-9);
        assert!((p.snow_fraction(2.5) - 0.1).abs() < 1e-9);
        assert_eq!(p.snow_fraction(-1e6), 1.0);
        assert!(p.snow_fraction(1e6) < 1e-300);
        assert_eq!(snow_fraction(1.0, 1.0, 0.0), 1.0);
        assert_eq!(snow_fraction(1.1, 1.0, 0.0), 0.0);
    }
}
