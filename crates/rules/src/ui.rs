//! Declarative UI primitives returned by `rules.ui.<panel>(ctx)`.

use serde::{Deserialize, Serialize};

/// Semantic colour role resolved by the viewer's active theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiRole {
    #[default]
    Default,
    Dim,
    Accent,
    Warn,
    Good,
}

/// One node in a declarative Luau UI specification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiNode {
    Text {
        text: String,
        #[serde(default)]
        size: Option<f32>,
        #[serde(default)]
        role: Option<UiRole>,
        #[serde(default)]
        bold: Option<bool>,
    },
    KeyValue {
        key: String,
        value: String,
        #[serde(default)]
        role: Option<UiRole>,
    },
    Row {
        #[serde(default)]
        gap: Option<f32>,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Col {
        #[serde(default)]
        gap: Option<f32>,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Divider,
    Button {
        label: String,
        action: String,
    },
}

/// Top-level panel specification returned by `rules.ui.<panel>(ctx)`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiPanelSpec {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub nodes: Vec<UiNode>,
}
