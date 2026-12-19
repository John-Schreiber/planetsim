//! Edge smoothing of the main camera: the `antialiasing` setting in
//! `assets/graphics.toml` (`GraphicsConfig`), overridden for one run by
//! `PLANETSIM_AA` (and `PLANETSIM_SMAA_QUALITY`), as the bench does.
//!
//! The choices are defined once, on [`Antialiasing`], so a settings menu can
//! list them ([`Antialiasing::ALL`]). [`apply_antialiasing`] sets the camera
//! from the [`AntialiasingSetting`] resource whenever it changes, so changing
//! the resource at run time is enough (no restart); the first frame applies
//! the configured mode.

use bevy::anti_alias::fxaa::Fxaa;
use bevy::anti_alias::smaa::{Smaa, SmaaPreset};
use bevy::prelude::*;


/// How the camera smooths edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub(crate) enum Antialiasing {
    /// Multisampling, 4 samples (the default; the look the game was made with).
    #[default]
    #[serde(rename = "msaa4")]
    Msaa4,
    /// Multisampling, 2 samples.
    #[serde(rename = "msaa2")]
    Msaa2,
    /// Subpixel morphological AA as a post filter, no multisampling
    /// (quality: `smaa_quality`).
    #[serde(rename = "smaa")]
    Smaa,
    /// Fast approximate AA as a post filter, no multisampling.
    #[serde(rename = "fxaa")]
    Fxaa,
    /// No edge smoothing.
    #[serde(rename = "off")]
    Off,
}

/// SMAA's quality level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub(crate) enum SmaaQuality {
    #[serde(rename = "low")]
    Low,
    #[serde(rename = "medium")]
    Medium,
    #[default]
    #[serde(rename = "high")]
    High,
    #[serde(rename = "ultra")]
    Ultra,
}

impl Antialiasing {
    /// Every choice, in menu order.
    pub(crate) const ALL: [Antialiasing; 5] =
        [Antialiasing::Msaa4, Antialiasing::Msaa2, Antialiasing::Smaa, Antialiasing::Fxaa, Antialiasing::Off];

    /// The name used in the file and the environment.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Antialiasing::Msaa4 => "msaa4",
            Antialiasing::Msaa2 => "msaa2",
            Antialiasing::Smaa => "smaa",
            Antialiasing::Fxaa => "fxaa",
            Antialiasing::Off => "off",
        }
    }

    pub(crate) fn parse(s: &str) -> Result<Antialiasing, String> {
        let s = s.trim().to_ascii_lowercase();
        Antialiasing::ALL.into_iter().find(|a| a.name() == s).ok_or_else(|| {
            let names: Vec<&str> = Antialiasing::ALL.iter().map(|a| a.name()).collect();
            format!("unknown antialiasing `{s}`; choices: {}", names.join(", "))
        })
    }

    /// The camera's `Msaa` for this mode.
    pub(crate) fn msaa(self) -> Msaa {
        match self {
            Antialiasing::Msaa4 => Msaa::Sample4,
            Antialiasing::Msaa2 => Msaa::Sample2,
            _ => Msaa::Off,
        }
    }
}

impl SmaaQuality {
    pub(crate) const ALL: [SmaaQuality; 4] = [SmaaQuality::Low, SmaaQuality::Medium, SmaaQuality::High, SmaaQuality::Ultra];

    pub(crate) fn name(self) -> &'static str {
        match self {
            SmaaQuality::Low => "low",
            SmaaQuality::Medium => "medium",
            SmaaQuality::High => "high",
            SmaaQuality::Ultra => "ultra",
        }
    }

    pub(crate) fn parse(s: &str) -> Result<SmaaQuality, String> {
        let s = s.trim().to_ascii_lowercase();
        SmaaQuality::ALL.into_iter().find(|a| a.name() == s).ok_or_else(|| {
            let names: Vec<&str> = SmaaQuality::ALL.iter().map(|a| a.name()).collect();
            format!("unknown smaa quality `{s}`; choices: {}", names.join(", "))
        })
    }

    fn preset(self) -> SmaaPreset {
        match self {
            SmaaQuality::Low => SmaaPreset::Low,
            SmaaQuality::Medium => SmaaPreset::Medium,
            SmaaQuality::High => SmaaPreset::High,
            SmaaQuality::Ultra => SmaaPreset::Ultra,
        }
    }
}

/// The mode in use: the file's, or the environment's for this run.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AntialiasingSetting {
    pub(crate) mode: Antialiasing,
    pub(crate) smaa_quality: SmaaQuality,
}

impl AntialiasingSetting {
    /// File, then environment (`PLANETSIM_AA`, `PLANETSIM_SMAA_QUALITY`); a bad
    /// environment value stops the app with the list of choices.
    pub(crate) fn from_config() -> AntialiasingSetting {
        let cfg = crate::render::tiles::graphics_config();
        let app = crate::util::config::AppConfig::get();
        let mode = match app.aa.as_deref() {
            Some(s) => Antialiasing::parse(s).unwrap_or_else(|e| panic!("PLANETSIM_AA: {e}")),
            None => cfg.antialiasing,
        };
        let smaa_quality = match app.smaa_quality.as_deref() {
            Some(s) => SmaaQuality::parse(s).unwrap_or_else(|e| panic!("PLANETSIM_SMAA_QUALITY: {e}")),
            None => cfg.smaa_quality,
        };
        AntialiasingSetting { mode, smaa_quality }
    }

    /// `msaa4`, `smaa/high`, … for logs and the bench's JSON.
    pub(crate) fn label(&self) -> String {
        if self.mode == Antialiasing::Smaa {
            format!("smaa/{}", self.smaa_quality.name())
        } else {
            self.mode.name().to_string()
        }
    }
}

/// Put the camera in the mode of the resource (and again whenever it changes).
pub(crate) fn apply_antialiasing(
    mut commands: Commands,
    setting: Res<AntialiasingSetting>,
    camera: Query<Entity, With<Camera3d>>,
) {
    if !setting.is_changed() {
        return;
    }
    for e in &camera {
        let mut c = commands.entity(e);
        c.insert(setting.mode.msaa());
        match setting.mode {
            Antialiasing::Smaa => {
                c.insert(Smaa { preset: setting.smaa_quality.preset() });
            }
            _ => {
                c.remove::<Smaa>();
            }
        }
        match setting.mode {
            Antialiasing::Fxaa => {
                c.insert(Fxaa::default());
            }
            _ => {
                c.remove::<Fxaa>();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_parses_from_its_name() {
        for a in Antialiasing::ALL {
            assert_eq!(Antialiasing::parse(a.name()), Ok(a));
            let t: toml::Value = toml::from_str(&format!("v = \"{}\"", a.name())).unwrap();
            let got: Antialiasing = t["v"].clone().try_into().unwrap();
            assert_eq!(got, a, "the file's name and the environment's must agree");
        }
        for q in SmaaQuality::ALL {
            assert_eq!(SmaaQuality::parse(q.name()), Ok(q));
        }
    }

    #[test]
    fn unknown_values_name_the_choices() {
        let e = Antialiasing::parse("taa").unwrap_err();
        assert!(e.contains("msaa4") && e.contains("smaa") && e.contains("off"), "{e}");
        let t: toml::Value = toml::from_str("v = \"taa\"").unwrap();
        let err = t["v"].clone().try_into::<Antialiasing>().unwrap_err().to_string();
        assert!(err.contains("msaa4"), "{err}");
    }

    #[test]
    fn the_shipped_file_asks_for_the_default() {
        assert_eq!(crate::render::tiles::graphics_config().antialiasing, Antialiasing::Msaa4);
    }
}
