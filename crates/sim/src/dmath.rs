//! Deterministic transcendental math.
//!
//! `f64::exp`, `ln`, `powf`, the trig functions and friends call the
//! platform's C math library, which differs in the last bit between
//! Windows (MSVC CRT) and Linux (glibc). The simulation is chaotic, so a
//! last-bit difference grows into a different planet within a few million
//! years. These versions use the pure-Rust `libm` crate instead, so the same
//! seed gives the same planet on every platform (and saves load and continue
//! identically anywhere). Arithmetic and `sqrt` are IEEE-exact everywhere and
//! need no wrapper.
//!
//! Use the `_d` methods throughout the simulation; `clippy.toml` disallows
//! the platform versions in this crate.

pub trait DetMath: Copy {
    fn exp_d(self) -> Self;
    fn exp2_d(self) -> Self;
    fn exp_m1_d(self) -> Self;
    fn ln_d(self) -> Self;
    fn ln_1p_d(self) -> Self;
    fn log10_d(self) -> Self;
    fn log2_d(self) -> Self;
    fn powf_d(self, y: Self) -> Self;
    fn cbrt_d(self) -> Self;
    fn sin_d(self) -> Self;
    fn cos_d(self) -> Self;
    fn tan_d(self) -> Self;
    fn sin_cos_d(self) -> (Self, Self);
    fn asin_d(self) -> Self;
    fn acos_d(self) -> Self;
    fn atan_d(self) -> Self;
    fn atan2_d(self, x: Self) -> Self;
    fn sinh_d(self) -> Self;
    fn cosh_d(self) -> Self;
    fn tanh_d(self) -> Self;
    fn hypot_d(self, y: Self) -> Self;
}

macro_rules! det_math {
    ($t:ty, $exp:ident, $exp2:ident, $expm1:ident, $log:ident, $log1p:ident, $log10:ident, $log2:ident, $pow:ident,
     $cbrt:ident, $sin:ident, $cos:ident, $tan:ident, $sincos:ident, $asin:ident, $acos:ident, $atan:ident,
     $atan2:ident, $sinh:ident, $cosh:ident, $tanh:ident, $hypot:ident) => {
        impl DetMath for $t {
            #[inline]
            fn exp_d(self) -> Self {
                libm::$exp(self)
            }
            #[inline]
            fn exp2_d(self) -> Self {
                libm::$exp2(self)
            }
            #[inline]
            fn exp_m1_d(self) -> Self {
                libm::$expm1(self)
            }
            #[inline]
            fn ln_d(self) -> Self {
                libm::$log(self)
            }
            #[inline]
            fn ln_1p_d(self) -> Self {
                libm::$log1p(self)
            }
            #[inline]
            fn log10_d(self) -> Self {
                libm::$log10(self)
            }
            #[inline]
            fn log2_d(self) -> Self {
                libm::$log2(self)
            }
            #[inline]
            fn powf_d(self, y: Self) -> Self {
                libm::$pow(self, y)
            }
            #[inline]
            fn cbrt_d(self) -> Self {
                libm::$cbrt(self)
            }
            #[inline]
            fn sin_d(self) -> Self {
                libm::$sin(self)
            }
            #[inline]
            fn cos_d(self) -> Self {
                libm::$cos(self)
            }
            #[inline]
            fn tan_d(self) -> Self {
                libm::$tan(self)
            }
            #[inline]
            fn sin_cos_d(self) -> (Self, Self) {
                libm::$sincos(self)
            }
            #[inline]
            fn asin_d(self) -> Self {
                libm::$asin(self)
            }
            #[inline]
            fn acos_d(self) -> Self {
                libm::$acos(self)
            }
            #[inline]
            fn atan_d(self) -> Self {
                libm::$atan(self)
            }
            #[inline]
            fn atan2_d(self, x: Self) -> Self {
                libm::$atan2(self, x)
            }
            #[inline]
            fn sinh_d(self) -> Self {
                libm::$sinh(self)
            }
            #[inline]
            fn cosh_d(self) -> Self {
                libm::$cosh(self)
            }
            #[inline]
            fn tanh_d(self) -> Self {
                libm::$tanh(self)
            }
            #[inline]
            fn hypot_d(self, y: Self) -> Self {
                libm::$hypot(self, y)
            }
        }
    };
}

det_math!(f64, exp, exp2, expm1, log, log1p, log10, log2, pow, cbrt, sin, cos, tan, sincos, asin, acos, atan, atan2, sinh, cosh, tanh, hypot);
det_math!(
    f32, expf, exp2f, expm1f, logf, log1pf, log10f, log2f, powf, cbrtf, sinf, cosf, tanf, sincosf, asinf, acosf, atanf, atan2f,
    sinhf, coshf, tanhf, hypotf
);

#[cfg(test)]
mod tests {
    use super::*;

    /// Close to the platform functions (they differ only in the last bits).
    #[test]
    #[allow(clippy::disallowed_methods)]
    fn matches_platform_closely() {
        for &x in &[0.1f64, 0.5, 1.0, 2.5, 10.0, 123.456] {
            assert!((x.exp_d() / f64::exp(x) - 1.0).abs() < 1e-14);
            assert!((x.ln_d() - f64::ln(x)).abs() < 1e-14);
            assert!((x.powf_d(1.7) / f64::powf(x, 1.7) - 1.0).abs() < 1e-14);
            assert!((x.sin_d() - f64::sin(x)).abs() < 1e-14);
            assert!((x.atan2_d(0.3) - f64::atan2(x, 0.3)).abs() < 1e-14);
        }
    }
}
