//! Shared UI builders and image helpers: font sizing, standard panel chrome,
//! and RGBA8 texture construction.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};

impl crate::ui::UiFonts {
    /// Regular UI font at `px` logical pixels.
    pub(crate) fn regular(&self, px: f32) -> TextFont {
        TextFont { font: self.regular.clone().into(), font_size: FontSize::Px(px), ..default() }
    }

    /// Bold UI font at `px` logical pixels.
    pub(crate) fn bold(&self, px: f32) -> TextFont {
        TextFont { font: self.bold.clone().into(), font_size: FontSize::Px(px), ..default() }
    }
}

/// Standard panel background and border colours from the active theme.
pub(crate) fn panel_colors() -> (BackgroundColor, BorderColor) {
    (BackgroundColor(crate::ui::panel_bg()), BorderColor::all(crate::ui::line()))
}

/// Standard column panel `Node` (1 px border, 4 px radius, 10×7 px padding,
/// 4 px row gap). Uses `Val::Auto` when `width` is `None`.
pub(crate) fn panel_node(width: Option<Val>) -> Node {
    Node {
        width: width.unwrap_or(Val::Auto),
        flex_direction: FlexDirection::Column,
        padding: UiRect::axes(Val::Px(10.0), Val::Px(7.0)),
        row_gap: Val::Px(4.0),
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::px(4.0, 4.0, 4.0, 4.0),
        ..default()
    }
}

/// Standard column panel bundle: `Node` + theme background and border.
pub(crate) fn panel_bundle(width: Option<Val>) -> (Node, BackgroundColor, BorderColor) {
    let (bg, border) = panel_colors();
    (panel_node(width), bg, border)
}

/// A 2D RGBA8 [`Image`] kept in both main and render worlds (suitable for
/// CPU-updated UI canvases).
pub(crate) fn rgba8_image(width: u32, height: u32, data: Vec<u8>, srgb: bool) -> Image {
    Image::new(
        Extent3d { width, height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        if srgb { TextureFormat::Rgba8UnormSrgb } else { TextureFormat::Rgba8Unorm },
        RenderAssetUsages::default(),
    )
}

/// A blank (zero-filled) 2D RGBA8 [`Image`] ready to be updated from CPU rasters.
pub(crate) fn rgba8_blank(width: u32, height: u32, srgb: bool) -> Image {
    rgba8_image(width, height, vec![0; (width * height * 4) as usize], srgb)
}

/// A 2D RGBA8 [`Image`] uploaded to the GPU once and dropped from CPU RAM.
pub(crate) fn rgba8_static(width: u32, height: u32, data: Vec<u8>, srgb: bool) -> Image {
    let mut img = rgba8_image(width, height, data, srgb);
    img.asset_usage = RenderAssetUsages::RENDER_WORLD;
    img
}

/// A render-world-only RGBA8 cubemap (6 `face × face` layers).
pub(crate) fn rgba8_cubemap(face: u32, data: Vec<u8>, srgb: bool) -> Image {
    let mut img = Image::new(
        Extent3d { width: face, height: face, depth_or_array_layers: 6 },
        TextureDimension::D2,
        data,
        if srgb { TextureFormat::Rgba8UnormSrgb } else { TextureFormat::Rgba8Unorm },
        RenderAssetUsages::RENDER_WORLD,
    );
    img.texture_view_descriptor =
        Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..default() });
    img
}
