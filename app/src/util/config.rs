//! Runtime configuration parsed once from `PLANETSIM_*` environment variables.
//!
//! Systems read `AppConfig::get()` (or the `AppConfig` Bevy resource) instead
//! of calling `std::env::var` per frame.

use std::sync::OnceLock;

use bevy::prelude::Resource;

/// Environment-driven viewer configuration, parsed once at startup.
#[derive(Clone, Debug, Default, Resource)]
pub(crate) struct AppConfig {
    /// `PLANETSIM_RUN`: window title run label (trimmed, non-empty).
    pub(crate) run_label: Option<String>,
    /// `PLANETSIM_WINDOW`: explicit `WxH` window size.
    pub(crate) window: Option<(u32, u32)>,
    /// `PLANETSIM_NOVSYNC`: render without vsync.
    pub(crate) no_vsync: bool,
    /// `PLANETSIM_FULLSCREEN`: start borderless fullscreen on the primary monitor.
    pub(crate) fullscreen: bool,
    /// `PLANETSIM_UNFOCUSED_FPS`: raw value (`full`, `0`, or fps number).
    pub(crate) unfocused_fps: Option<String>,
    /// `PLANETSIM_FPS`: optional frame-rate cap (> 0 enables).
    pub(crate) fps_cap: f64,
    /// `PLANETSIM_MAP`: start on the flat map view.
    pub(crate) start_map: bool,
    /// `PLANETSIM_MENU`: window/menu to open at startup.
    pub(crate) menu: Option<String>,
    /// `PLANETSIM_DEMO`: demo script selector (`1`, `focus`, `fire`, `descend`, `coast`, `holes`, `relief`, `overhead`, `coastab`, `ui`, `spaceview`).
    pub(crate) demo: Option<String>,
    /// `PLANETSIM_DEMO_ROWS`: show rows instead of clades in the tree demo.
    pub(crate) demo_rows: bool,
    /// `PLANETSIM_DEMO_SITE`: optional demo target site (`tropics`, `coast`, or both: `tropics-coast`).
    pub(crate) demo_site: Option<String>,
    /// `PLANETSIM_BENCH`: benchmark run label (presence enables bench mode).
    pub(crate) bench: Option<String>,
    /// `PLANETSIM_BENCH_VIEWS`: optional comma-separated view filter.
    pub(crate) bench_views: Option<Vec<String>>,
    /// `PLANETSIM_BENCH_LIVE`: the bench leaves the simulation running, to
    /// price what it adds to a frame (default: paused).
    pub(crate) bench_live: bool,
    /// `PLANETSIM_BENCH_VISIBLE`: after each still view, count which of the
    /// drawn tiles can be seen (`bench/visible.rs`; slow, off by default).
    pub(crate) bench_visible: bool,
    /// `PLANETSIM_LEGACY_GLOBE`: use the static refined globe mesh instead of
    /// CDLOD globe tiles (A/B comparison escape hatch).
    pub(crate) legacy_globe: bool,
    /// `PLANETSIM_PATCH`: enable the legacy focus patch (off by default since
    /// L1-2f; kept for A/B comparison until Layer 1 Step 9).
    pub(crate) patch_enabled: bool,
    /// `PLANETSIM_PATCH_KM`: optional focus-patch width override in km (default
    /// 102.4 km = 512² × 200 m; smaller values like 51 keep 256²).
    pub(crate) patch_km: Option<f64>,
    /// `PLANETSIM_CREDITS`: optional starting credits override.
    pub(crate) credits: Option<f64>,
    /// `PLANETSIM_COMPANION`: optional HTTP companion server port (`"1"` → 7373).
    pub(crate) companion_port: Option<u16>,
    /// `PLANETSIM_NO_AUDIO`: disable hardware audio output (silent headless mode).
    pub(crate) no_audio: bool,
    /// `PLANETSIM_MUTE`: start with procedural audio muted.
    pub(crate) mute: bool,
    /// `PLANETSIM_NO_FORECAST`: never run the forecast ensemble (frame-rate
    /// and step-cost measurements, slow machines).
    pub(crate) no_forecast: bool,
    /// `PLANETSIM_TILE_PX`: ground tile edge target in pixels at 4K (default
    /// `assets/graphics.toml`); for pricing larger tiles.
    pub(crate) tile_px: Option<f32>,
    /// `PLANETSIM_GROUND_CACHE` (`1`/`0`): the ground cache on or off for this
    /// run (default `assets/graphics.toml`, `ground_cache`).
    /// `PLANETSIM_GROUND_TEX` (`1`/`0`): the baked ground textures on or off for this run (default
    /// `assets/graphics.toml`, `ground_textures`).
    pub(crate) ground_tex: Option<bool>,
    #[allow(dead_code)]
    pub(crate) ground_cache: Option<bool>,
    /// `PLANETSIM_AA`: edge smoothing for this run (msaa4, msaa2, smaa, fxaa, off); wins over `graphics.toml`.
    pub(crate) aa: Option<String>,
    /// `PLANETSIM_SMAA_QUALITY`: SMAA's quality (low, medium, high, ultra).
    pub(crate) smaa_quality: Option<String>,
    /// `PLANETSIM_GROUND_PAGE`: the ground cache's page size in texels.
    #[allow(dead_code)]
    pub(crate) ground_page: Option<u32>,
    /// `PLANETSIM_SCREEN`: which screen the window opens on (`primary`, `other`,
    /// or a number); default `other` for demos, benches and named runs, else
    /// `primary`; see `util::placement`.
    pub(crate) screen: crate::util::placement::Screen,
}

static CONFIG: OnceLock<AppConfig> = OnceLock::new();

impl AppConfig {
    /// Process-wide configuration, parsed once on first access.
    pub(crate) fn get() -> &'static AppConfig {
        CONFIG.get_or_init(Self::from_env)
    }

    /// Parse configuration from the current process environment.
    pub(crate) fn from_env() -> Self {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Parse configuration using an arbitrary key lookup (testable without
    /// mutating process environment variables).
    pub(crate) fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let run_label = get("PLANETSIM_RUN").filter(|s| !s.trim().is_empty());
        let window = get("PLANETSIM_WINDOW").and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
        });
        let fps_cap = get("PLANETSIM_FPS")
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|f| *f > 0.0)
            .unwrap_or(0.0);
        let bench_views = get("PLANETSIM_BENCH_VIEWS").map(|v| {
            v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        });
        let demo_or_run = get("PLANETSIM_DEMO").is_some() || get("PLANETSIM_BENCH").is_some() || run_label.is_some();
        let credits = get("PLANETSIM_CREDITS").and_then(|v| v.parse::<f64>().ok());
        let patch_km = get("PLANETSIM_PATCH_KM").and_then(|v| v.trim().parse::<f64>().ok()).filter(|&v| v > 0.0);
        let companion_port = get("PLANETSIM_COMPANION").and_then(|v| parse_companion_port(&v));
        AppConfig {
            run_label,
            window,
            no_vsync: get("PLANETSIM_NOVSYNC").is_some(),
            fullscreen: get("PLANETSIM_FULLSCREEN").is_some(),
            unfocused_fps: get("PLANETSIM_UNFOCUSED_FPS"),
            fps_cap,
            start_map: get("PLANETSIM_MAP").is_some(),
            menu: get("PLANETSIM_MENU"),
            demo: get("PLANETSIM_DEMO"),
            demo_rows: get("PLANETSIM_DEMO_ROWS").is_some(),
            demo_site: get("PLANETSIM_DEMO_SITE"),
            bench: get("PLANETSIM_BENCH"),
            bench_views,
            bench_live: is_truthy(get("PLANETSIM_BENCH_LIVE").as_deref()),
            bench_visible: is_truthy(get("PLANETSIM_BENCH_VISIBLE").as_deref()),
            legacy_globe: get("PLANETSIM_LEGACY_GLOBE").is_some(),
            patch_enabled: is_truthy(get("PLANETSIM_PATCH").as_deref()),
            patch_km,
            credits,
            companion_port,
            no_audio: is_truthy(get("PLANETSIM_NO_AUDIO").as_deref()),
            mute: is_truthy(get("PLANETSIM_MUTE").as_deref()),
            no_forecast: is_truthy(get("PLANETSIM_NO_FORECAST").as_deref()),
            screen: get("PLANETSIM_SCREEN").and_then(|v| crate::util::placement::Screen::parse(&v)).unwrap_or(
                // Automated runs open away from the owner's screen.
                if demo_or_run { crate::util::placement::Screen::Other } else { crate::util::placement::Screen::Primary },
            ),
            ground_tex: get("PLANETSIM_GROUND_TEX").map(|v| is_truthy(Some(v.as_str()))),
            ground_cache: get("PLANETSIM_GROUND_CACHE").map(|v| is_truthy(Some(v.as_str()))),
            ground_page: get("PLANETSIM_GROUND_PAGE").and_then(|v| v.trim().parse::<u32>().ok()),
            aa: get("PLANETSIM_AA").filter(|v| !v.trim().is_empty()),
            smaa_quality: get("PLANETSIM_SMAA_QUALITY").filter(|v| !v.trim().is_empty()),
            tile_px: get("PLANETSIM_TILE_PX").and_then(|v| v.trim().parse::<f32>().ok()).filter(|&v| v >= 1.0),
        }
    }

    /// A demo, a bench or a run with a name (a session's test window), as
    /// against the owner's own start.
    pub(crate) fn automated(&self) -> bool {
        self.demo.is_some() || self.bench.is_some() || self.run_label.is_some()
    }

    pub(crate) fn is_demo(&self) -> bool {
        self.demo.is_some()
    }

    pub(crate) fn demo_name(&self) -> Option<&str> {
        self.demo.as_deref()
    }

    pub(crate) fn is_bench(&self) -> bool {
        self.bench.is_some()
    }

    pub(crate) fn bench_label(&self) -> &str {
        self.bench.as_deref().unwrap_or("")
    }

    pub(crate) fn menu_name(&self) -> Option<&str> {
        self.menu.as_deref()
    }
}

fn is_truthy(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| {
        let s = v.trim();
        !s.is_empty() && s != "0" && !s.eq_ignore_ascii_case("false") && !s.eq_ignore_ascii_case("off")
    })
}

fn parse_companion_port(raw: &str) -> Option<u16> {
    let s = raw.trim();
    if s.is_empty() || s == "0" || s.eq_ignore_ascii_case("false") || s.eq_ignore_ascii_case("off") {
        None
    } else if s == "1" || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("on") {
        Some(companion::DEFAULT_PORT)
    } else {
        s.parse::<u16>().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::AppConfig;

    #[test]
    fn parses_all_fields_from_lookup() {
        let cfg = AppConfig::from_lookup(|k| match k {
            "PLANETSIM_RUN" => Some("smoke".into()),
            "PLANETSIM_WINDOW" => Some("2560x1440".into()),
            "PLANETSIM_NOVSYNC" => Some("1".into()),
            "PLANETSIM_FULLSCREEN" => Some("1".into()),
            "PLANETSIM_UNFOCUSED_FPS" => Some("full".into()),
            "PLANETSIM_FPS" => Some("60".into()),
            "PLANETSIM_MAP" => Some("1".into()),
            "PLANETSIM_MENU" => Some("knobs".into()),
            "PLANETSIM_DEMO" => Some("focus".into()),
            "PLANETSIM_DEMO_ROWS" => Some("1".into()),
            "PLANETSIM_DEMO_SITE" => Some("tropics".into()),
            "PLANETSIM_BENCH" => Some("baseline".into()),
            "PLANETSIM_BENCH_VIEWS" => Some("globe, land-38km ".into()),
            "PLANETSIM_NO_NEAR" => Some("1".into()),
            "PLANETSIM_LEGACY_GLOBE" => Some("1".into()),
            "PLANETSIM_CREDITS" => Some("250.5".into()),
            "PLANETSIM_COMPANION" => Some("8080".into()),
            "PLANETSIM_NO_AUDIO" => Some("1".into()),
            "PLANETSIM_MUTE" => Some("1".into()),
            "PLANETSIM_SCREEN" => Some("other".into()),
            _ => None,
        });
        assert_eq!(cfg.run_label.as_deref(), Some("smoke"));
        assert_eq!(cfg.window, Some((2560, 1440)));
        assert!(cfg.no_vsync);
        assert!(cfg.fullscreen);
        assert_eq!(cfg.unfocused_fps.as_deref(), Some("full"));
        assert_eq!(cfg.fps_cap, 60.0);
        assert!(cfg.start_map);
        assert_eq!(cfg.menu_name(), Some("knobs"));
        assert!(cfg.is_demo());
        assert_eq!(cfg.demo_name(), Some("focus"));
        assert!(cfg.demo_rows);
        assert_eq!(cfg.demo_site.as_deref(), Some("tropics"));
        assert!(cfg.is_bench());
        assert_eq!(cfg.bench_label(), "baseline");
        assert_eq!(cfg.bench_views.as_deref(), Some(&["globe".to_string(), "land-38km".to_string()][..]));
        assert!(cfg.legacy_globe);
        assert_eq!(cfg.credits, Some(250.5));
        assert_eq!(cfg.companion_port, Some(8080));
        assert!(cfg.no_audio);
        assert!(cfg.mute);
        assert_eq!(cfg.screen, crate::util::placement::Screen::Other);
        let owner = AppConfig::from_lookup(|_| None);
        assert_eq!(owner.screen, crate::util::placement::Screen::Primary);
        assert!(!owner.automated());
        let named = AppConfig::from_lookup(|k| (k == "PLANETSIM_RUN").then(|| "x".to_string()));
        assert_eq!(named.screen, crate::util::placement::Screen::Other);
    }

    #[test]
    fn companion_port_parsing_variants() {
        assert_eq!(AppConfig::from_lookup(|k| (k == "PLANETSIM_COMPANION").then(|| "1".into())).companion_port, Some(7373));
        assert_eq!(AppConfig::from_lookup(|k| (k == "PLANETSIM_COMPANION").then(|| "0".into())).companion_port, None);
        assert_eq!(AppConfig::from_lookup(|k| (k == "PLANETSIM_COMPANION").then(|| "9123".into())).companion_port, Some(9123));
    }

    #[test]
    fn empty_lookup_produces_defaults() {
        let cfg = AppConfig::from_lookup(|_| None);
        assert_eq!(cfg.run_label, None);
        assert_eq!(cfg.window, None);
        assert!(!cfg.no_vsync);
        assert!(!cfg.fullscreen);
        assert_eq!(cfg.fps_cap, 0.0);
        assert!(!cfg.is_demo());
        assert!(!cfg.is_bench());
        assert!(!cfg.legacy_globe);
        assert!(!cfg.patch_enabled);
        assert_eq!(cfg.credits, None);
        assert_eq!(cfg.companion_port, None);
    }
}
