//! The contour overlay (key T): lines of equal height over any layer, like a
//! printed topographic map. The lines are drawn by `topo.wgsl`, inside the
//! globe's fragment shader after the lighting and before the haze.
//!
//! The spacing is worked out here, once per frame, and handed to the shader
//! as a uniform (`GlobeUniform::topo`, `rungs`); the altimeter's readout
//! reads the same [`Spacing`], so shader and legend can't disagree.
//!
//! Lines sit at multiples of a *rung* spacing, `base_m * 5^k` metres above
//! sea level (`topo.toml`). Zooming in fades the next finer rung in between
//! the old lines; none move, since every rung's lines are at fixed heights,
//! and every fifth line of a rung is a line of the next coarser one, which
//! is drawn heavy while the finer one shows.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::util::math::smoothstep01;

/// `app/assets/topo.toml`.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TopoConfig {
    format: u32,
    pub(crate) base_m: f64,
    pub(crate) rung_min: i32,
    pub(crate) rung_max: i32,
    pub(crate) px_per_line: f64,
    pub(crate) ref_slope: f64,
    pub(crate) fade: f64,
    pub(crate) thin_px: f32,
    pub(crate) heavy_px: f32,
    pub(crate) width_scale_min: f32,
    pub(crate) width_scale_max: f32,
    pub(crate) thin_alpha: f32,
    pub(crate) heavy_alpha: f32,
    pub(crate) coast_px: f32,
    pub(crate) coast_alpha: f32,
    pub(crate) strength: f32,
    pub(crate) crowd_lo_px: f32,
    pub(crate) crowd_hi_px: f32,
    pub(crate) crowd_mean_cap: f32,
    pub(crate) ink_dark_lum: f32,
    pub(crate) ink_light_lum: f32,
}

/// Each rung is this many times the next finer one: every fifth line is heavy.
pub(crate) const RUNG_RATIO: f64 = 5.0;
/// The rungs the shader draws at once: the finest showing, and the two
/// coarser ones (everything coarser still is a subset of the last).
pub(crate) const RUNG_SLOTS: usize = 3;

/// The overlay's settings, read once.
pub(crate) fn config() -> &'static TopoConfig {
    static CONFIG: std::sync::OnceLock<TopoConfig> = std::sync::OnceLock::new();
    CONFIG.get_or_init(|| {
        let file = sim_core::data_file!("assets", "topo.toml");
        let cfg: TopoConfig = sim_core::data::load_core_table(&file).unwrap_or_else(|e| panic!("topo.toml: {e}"));
        assert!(
            cfg.format == 1
                && cfg.base_m > 0.0
                && cfg.rung_min <= cfg.rung_max
                && cfg.px_per_line > 0.0
                && cfg.ref_slope > 0.0
                && cfg.fade > 0.0
                && cfg.fade < 1.0
                && cfg.thin_px > 0.0
                && cfg.heavy_px >= cfg.thin_px
                && cfg.width_scale_min > 0.0
                && cfg.width_scale_min <= cfg.width_scale_max
                && (0.0..=1.0).contains(&cfg.strength)
                && cfg.crowd_lo_px > 0.0
                && cfg.crowd_lo_px < cfg.crowd_hi_px
                && cfg.ink_dark_lum > 0.0
                && cfg.ink_dark_lum < cfg.ink_light_lum,
            "topo.toml: format 1, positive spacings and widths, 0 < fade < 1, crowd_lo < crowd_hi, ink_dark_lum < ink_light_lum"
        );
        cfg
    })
}

/// One rung of lines for the shader.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rung {
    /// Spacing, metres.
    pub(crate) interval_m: f64,
    /// 0 … 1, how far the set has faded in.
    pub(crate) alpha: f32,
    /// 0 thin … 1 heavy.
    pub(crate) heavy: f32,
}

/// What the zoom asks of the lines, worked out once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spacing {
    /// The zoom, as a position on the rung ladder (rung k is `base * 5^k`).
    pub(crate) pos: f64,
    /// The finest rung showing.
    pub(crate) rungs: [Rung; RUNG_SLOTS],
    /// Spacing of the thin lines now (the finest rung more than half faded
    /// in), and of the heavy ones (`None` at the coarsest rung), metres.
    pub(crate) thin_m: f64,
    pub(crate) heavy_m: Option<f64>,
}

/// The spacing of rung `k`, metres.
pub(crate) fn rung_interval(cfg: &TopoConfig, k: i32) -> f64 {
    cfg.base_m * RUNG_RATIO.powi(k)
}

/// How far rung `k`'s lines have faded in at ladder position `pos`: 1 while
/// the zoom wants lines at least this close, falling to 0 over `fade` rungs
/// of zoom as the view pulls out.
pub(crate) fn rung_alpha(cfg: &TopoConfig, pos: f64, k: i32) -> f32 {
    if k < cfg.rung_min || k > cfg.rung_max {
        return 0.0;
    }
    1.0 - smoothstep01(((pos - f64::from(k)) / cfg.fade) as f32)
}

/// The ladder position for a ground scale: the spacing that puts the finest
/// lines `px_per_line` apart on ground of slope `ref_slope`. Clamped to the
/// ladder.
pub(crate) fn ladder_pos(cfg: &TopoConfig, metres_per_pixel: f64) -> f64 {
    let ideal = metres_per_pixel.max(1e-9) * cfg.px_per_line * cfg.ref_slope;
    (ideal / cfg.base_m).log(RUNG_RATIO).clamp(f64::from(cfg.rung_min), f64::from(cfg.rung_max))
}

/// The lines for a ground scale (metres of ground per screen pixel under the
/// camera).
pub(crate) fn spacing(cfg: &TopoConfig, metres_per_pixel: f64) -> Spacing {
    let pos = ladder_pos(cfg, metres_per_pixel);
    let first = ((pos - cfg.fade).floor() as i32 + 1).max(cfg.rung_min);
    let rung = |k: i32| Rung {
        interval_m: rung_interval(cfg, k),
        alpha: rung_alpha(cfg, pos, k),
        // A rung is heavy as the next finer one fades in.
        heavy: rung_alpha(cfg, pos, k - 1),
    };
    let rungs = [rung(first), rung(first + 1), rung(first + 2)];
    let thin = ((pos - cfg.fade * 0.5).ceil() as i32).clamp(cfg.rung_min, cfg.rung_max);
    Spacing {
        pos,
        rungs,
        thin_m: rung_interval(cfg, thin),
        heavy_m: (thin < cfg.rung_max).then(|| rung_interval(cfg, thin + 1)),
    }
}

/// A length for the readout: "0.8 m", "100 m", "2.5 km".
pub(crate) fn length_text(m: f64) -> String {
    if m >= 1000.0 {
        format!("{} km", trim(m / 1000.0))
    } else {
        format!("{} m", trim(m))
    }
}

fn trim(x: f64) -> String {
    let s = format!("{x:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Spacing {
    /// The readout: "100 m, heavy 500 m".
    pub(crate) fn text(&self) -> String {
        match self.heavy_m {
            Some(h) => format!("{}, heavy {}", length_text(self.thin_m), length_text(h)),
            None => length_text(self.thin_m),
        }
    }
}

/// The overlay's state: on or off, its strength, and the spacing for this
/// frame.
#[derive(Resource, Clone, Debug)]
pub(crate) struct Topo {
    pub(crate) on: bool,
    /// Ink opacity, 0 … 1 (`topo.toml`).
    pub(crate) strength: f32,
    /// Window height scale for the line widths.
    pub(crate) width_scale: f32,
    pub(crate) spacing: Spacing,
}

impl Default for Topo {
    fn default() -> Self {
        let cfg = config();
        Topo { on: false, strength: cfg.strength, width_scale: 1.0, spacing: spacing(cfg, 1000.0) }
    }
}

impl Topo {
    /// The uniform: x ink strength (0 = off), y metres drawn per real metre,
    /// z line width scale, w unused.
    pub(crate) fn uniform(&self, exaggeration: f32) -> (Vec4, [Vec4; RUNG_SLOTS]) {
        let on = if self.on { self.strength.max(1e-4) } else { 0.0 };
        let top = Vec4::new(on, exaggeration, self.width_scale, 0.0);
        let rungs = self.spacing.rungs.map(|r| Vec4::new(r.interval_m as f32, r.alpha, r.heavy, 0.0));
        (top, rungs)
    }
}

/// T: switch the overlay.
pub(crate) fn toggle(keys: Res<ButtonInput<KeyCode>>, mut topo: ResMut<Topo>) {
    if crate::input::keys::just(crate::input::keys::Action::Topo, &keys) {
        topo.on = !topo.on;
    }
}

/// Work out the spacing for the camera's height, once per frame. The ground
/// scale is metres per pixel straight below the camera (above the ground, so
/// it doesn't change as the view tilts; steep ground and the horizon are
/// left to the shader's crowding fade).
pub(crate) fn update(
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Transform, &Projection), With<Camera3d>>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    globe: Option<Res<crate::render::globe::Globe>>,
    map: Res<crate::input::mapview::MapView>,
    mut topo: ResMut<Topo>,
) {
    let (Ok(window), Ok((tf, projection)), Some(globe)) = (window.single(), camera.single(), globe) else { return };
    let cfg = config();
    let fov = match projection {
        Projection::Perspective(p) => p.fov,
        _ => std::f32::consts::FRAC_PI_4,
    };
    let height_px = f64::from(window.physical_height().max(1));
    let dist_radii = if map.t > 0.5 { f64::from(tf.translation.z) } else { floating_origin.cam_pos.length() - floating_origin.surface_r };
    // 0.1 m: the lowest the camera goes is crouching.
    let dist_m = (dist_radii * f64::from(globe.radius_m)).max(0.1);
    let m_per_px = 2.0 * dist_m * f64::from((fov * 0.5).tan()) / height_px;
    let s = spacing(cfg, m_per_px);
    if topo.spacing != s {
        topo.spacing = s;
    }
    let scale = (height_px as f32 / 2160.0).clamp(cfg.width_scale_min, cfg.width_scale_max);
    if topo.width_scale != scale {
        topo.width_scale = scale;
    }
}

/// `topo.wgsl` with the settings and inks put in. The constants are the
/// config's and the palette's `[contour]`; nothing here is typed twice.
pub(crate) fn wgsl() -> String {
    let c = config();
    let f = |v: f32| format!("{v:?}");
    let ink = |rgb: [f64; 3]| {
        let l = crate::util::math::srgb8_to_linear_rgb(rgb);
        format!("vec3<f32>({}, {}, {})", f(l[0]), f(l[1]), f(l[2]))
    };
    let p = &sim::palette::get().contour;
    format!(
        "const TOPO_THIN_PX: f32 = {};\nconst TOPO_HEAVY_PX: f32 = {};\n\
         const TOPO_THIN_ALPHA: f32 = {};\nconst TOPO_HEAVY_ALPHA: f32 = {};\n\
         const TOPO_COAST_PX: f32 = {};\nconst TOPO_COAST_ALPHA: f32 = {};\n\
         const TOPO_CROWD_LO: f32 = {};\nconst TOPO_CROWD_HI: f32 = {};\nconst TOPO_CROWD_MEAN: f32 = {};\n\
         const TOPO_INK_DARK_LUM: f32 = {};\nconst TOPO_INK_LIGHT_LUM: f32 = {};\n\
         const TOPO_LAND_DARK: vec3<f32> = {};\nconst TOPO_LAND_LIGHT: vec3<f32> = {};\n\
         const TOPO_SEA_DARK: vec3<f32> = {};\nconst TOPO_SEA_LIGHT: vec3<f32> = {};\n\
         {}",
        f(c.thin_px),
        f(c.heavy_px),
        f(c.thin_alpha),
        f(c.heavy_alpha),
        f(c.coast_px),
        f(c.coast_alpha),
        f(c.crowd_lo_px),
        f(c.crowd_hi_px),
        f(c.crowd_mean_cap),
        f(c.ink_dark_lum),
        f(c.ink_light_lum),
        ink(p.land_dark),
        ink(p.land_light),
        ink(p.sea_dark),
        ink(p.sea_light),
        include_str!("../../assets/shaders/topo.wgsl"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zoom ladder from far out to eye level, metres per pixel.
    fn zooms() -> impl Iterator<Item = f64> {
        (0..4000).map(|i| 10f64.powf(4.5 - f64::from(i) * 0.0016)) // 30 km … 0.0006 m per pixel
    }

    #[test]
    fn rungs_are_five_times_apart_and_start_at_the_base() {
        let c = config();
        assert_eq!(rung_interval(c, 0), c.base_m);
        for k in c.rung_min..c.rung_max {
            assert!((rung_interval(c, k + 1) / rung_interval(c, k) - 5.0).abs() < 1e-9);
        }
    }

    /// Every fifth line of a rung is a line of the next coarser one, so
    /// zooming in adds lines between the old ones and moves none.
    #[test]
    fn lines_nest() {
        let c = config();
        for k in c.rung_min..c.rung_max {
            let (fine, coarse) = (rung_interval(c, k), rung_interval(c, k + 1));
            for n in -50i32..50 {
                let h = f64::from(n) * coarse;
                let m = h / fine;
                assert!((m - m.round()).abs() < 1e-9, "{coarse} is not a multiple of {fine}");
            }
        }
    }

    /// The uniform's three rungs are every rung that shows, and what is left
    /// out is already covered by the last one.
    #[test]
    fn the_shader_gets_every_visible_rung() {
        let c = config();
        for m in zooms() {
            let s = spacing(c, m);
            let sent: Vec<i32> = s.rungs.iter().map(|r| (r.interval_m / c.base_m).log(5.0).round() as i32).collect();
            for k in c.rung_min..=c.rung_max {
                let a = rung_alpha(c, s.pos, k);
                if !sent.contains(&k) {
                    if k < sent[0] {
                        assert_eq!(a, 0.0, "rung {k} shows ({a}) at {m} m/px but is not sent");
                    } else {
                        // Coarser than the last sent rung: its lines are
                        // the last rung's, drawn heavy, nothing new.
                        assert_eq!(a, 1.0);
                        assert_eq!(rung_alpha(c, s.pos, k - 1), 1.0);
                    }
                }
            }
        }
    }

    /// No jumps: the opacity and heaviness of every rung change smoothly with
    /// the zoom, and the finest line never pops in.
    #[test]
    fn nothing_jumps_while_zooming() {
        let c = config();
        let step = 0.001;
        let mut pos = f64::from(c.rung_min) - 0.5;
        let mut prev: Vec<(f32, f32)> = Vec::new();
        while pos < f64::from(c.rung_max) + 0.5 {
            let p = pos.clamp(f64::from(c.rung_min), f64::from(c.rung_max));
            let now: Vec<(f32, f32)> = (c.rung_min..=c.rung_max).map(|k| (rung_alpha(c, p, k), rung_alpha(c, p, k - 1))).collect();
            if !prev.is_empty() {
                for (a, b) in prev.iter().zip(&now) {
                    assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01, "a jump at {pos}");
                }
            }
            prev = now;
            pos += step;
        }
        // And through `spacing`, a small zoom step changes nothing visibly.
        let mut last: Option<Spacing> = None;
        for m in zooms() {
            let s = spacing(c, m);
            if let Some(l) = last {
                for (a, b) in l.rungs.iter().zip(&s.rungs) {
                    if a.interval_m == b.interval_m {
                        assert!((a.alpha - b.alpha).abs() < 0.02 && (a.heavy - b.heavy).abs() < 0.02, "a jump at {m} m/px");
                    }
                }
            }
            last = Some(s);
        }
    }

    /// The readout names a spacing whose heavy line is the next rung, and it
    /// only steps from one rung to the next as the zoom changes.
    #[test]
    fn the_readout_steps_through_the_rungs() {
        let c = config();
        let mut last = f64::MAX;
        for m in zooms() {
            let s = spacing(c, m);
            assert!(s.thin_m <= last + 1e-9, "the spacing grew while zooming in");
            if last != f64::MAX && (s.thin_m - last).abs() > 1e-9 {
                assert!((last / s.thin_m - 5.0).abs() < 1e-6, "skipped a rung: {last} to {}", s.thin_m);
            }
            if let Some(h) = s.heavy_m {
                assert!((h / s.thin_m - 5.0).abs() < 1e-9);
            }
            last = s.thin_m;
        }
        assert_eq!(spacing(c, 1e-4).thin_m, rung_interval(c, c.rung_min));
        assert_eq!(spacing(c, 1e5).thin_m, rung_interval(c, c.rung_max));
        assert_eq!(spacing(c, 1e5).heavy_m, None);
        assert_eq!(spacing(c, 15.0).text(), "100 m, heavy 500 m");
    }

    /// The readout is never longer than the altimeter's fixed slot for it.
    #[test]
    fn the_readout_is_short() {
        let c = config();
        let longest = zooms().map(|m| spacing(c, m).text().len()).max().unwrap();
        assert!(longest <= 20, "{longest} characters");
    }

    /// The topo shader source builds from the config and palette.
    #[test]
    fn the_shader_text_builds() {
        let s = wgsl();
        assert!(s.contains("const TOPO_THIN_PX: f32 = 1.0;"));
        assert!(s.contains("fn topo_overlay("));
    }
}
