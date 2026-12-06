//! The zoom sweep's image change (docs/bench-frame.md): each frame the
//! tonemapped picture is boxed down `SCALE` times into luminance by one
//! small render pass (`bench_diff`, before upscaling), read back without
//! stalling (Bevy's `Readback`), and compared with the frame before. A pop
//! or a morph jump shows as a spike in the change, mostly in one block.
//!
//! Only while the bench asks for it (`set_capture`): no pass, texture or
//! readback otherwise. Readbacks arrive in order a few frames late; the
//! k-th result belongs to the k-th frame drawn after capture started.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::asset::RenderAssetUsages;
use bevy::core_pipeline::FullscreenShader;
use bevy::prelude::*;
use bevy::render::gpu_readback::{Readback, ReadbackComplete};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::texture_2d;
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    Extent3d, FragmentState, Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor,
    ShaderStages, TextureDimension, TextureFormat, TextureSampleType, TextureUsages,
};
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::ViewTarget;

/// Screen pixels per side of one luminance sample (an 8×8 box).
pub(crate) const SCALE: u32 = 8;
/// Side of the blocks, in samples, whose largest change marks a local pop
/// (32 samples = 256 screen pixels).
pub(crate) const BLOCK: usize = 32;

const SHADER: Handle<Shader> = bevy::asset::uuid_handle!("0b6f3d8e-2a71-4c9e-b5d4-7e1a9c3f6b20");

/// Box-filter the picture into luminance (Rec. 709 weights, tonemapped).
const SHADER_SRC: &str = "
@group(0) @binding(0) var src: texture_2d<f32>;
const SCALE: u32 = SCALE_VALUEu;
@fragment
fn fragment(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dims = textureDimensions(src);
    let base = vec2<u32>(pos.xy) * SCALE;
    var sum = 0.0;
    for (var j = 0u; j < SCALE; j++) {
        for (var i = 0u; i < SCALE; i++) {
            let p = min(base + vec2<u32>(i, j), dims - vec2<u32>(1u));
            sum += dot(textureLoad(src, p, 0).rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        }
    }
    return vec4<f32>(sum / f32(SCALE * SCALE), 0.0, 0.0, 1.0);
}
";

/// Whether the bench wants the image change.
static CAPTURE: AtomicBool = AtomicBool::new(false);
/// The luminance target (asset id, width, height), for the render world.
static TARGET: Mutex<Option<(AssetId<Image>, u32, u32)>> = Mutex::new(None);
/// The results so far, in frame order since capture started.
static RESULTS: Mutex<Vec<Change>> = Mutex::new(Vec::new());
/// The previous frame's luminance.
static PREV: Mutex<Option<Vec<f32>>> = Mutex::new(None);

/// How much one frame differs from the one before.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Change {
    /// Mean absolute luminance difference over the whole picture.
    pub(crate) mean: f32,
    /// The largest mean absolute difference over one `BLOCK`² block.
    pub(crate) block_max: f32,
}

/// Start (true) or stop capturing. Starting clears the results.
pub(crate) fn set_capture(on: bool) {
    CAPTURE.store(on, Ordering::Relaxed);
}

/// The changes measured since capture started, in frame order.
pub(crate) fn results() -> Vec<Change> {
    RESULTS.lock().map(|r| r.clone()).unwrap_or_default()
}

pub(crate) fn register_shader(mut shaders: ResMut<Assets<Shader>>) {
    let src = SHADER_SRC.replace("SCALE_VALUE", &SCALE.to_string());
    let _ = shaders.insert(&SHADER, Shader::from_wgsl(src, "bench_diff.wgsl"));
}

/// Main world: make or drop the target and its readback as asked.
pub(crate) fn capture(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut live: Local<Option<(Entity, Handle<Image>)>>,
) {
    let want = CAPTURE.load(Ordering::Relaxed);
    if want && live.is_none() {
        let Ok(w) = window.single() else { return };
        let (cw, ch) = ((w.physical_width() / SCALE).max(1), (w.physical_height() / SCALE).max(1));
        let mut image = Image::new_fill(
            Extent3d { width: cw, height: ch, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[0u8; 4],
            TextureFormat::R32Float,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC | TextureUsages::TEXTURE_BINDING;
        let handle = images.add(image);
        if let Ok(mut r) = RESULTS.lock() {
            r.clear();
        }
        if let Ok(mut p) = PREV.lock() {
            *p = None;
        }
        if let Ok(mut t) = TARGET.lock() {
            *t = Some((handle.id(), cw, ch));
        }
        let entity = commands
            .spawn(Readback::texture(handle.clone()))
            .observe(move |ev: On<ReadbackComplete>| compare(&ev.data, cw as usize, ch as usize))
            .id();
        *live = Some((entity, handle));
    } else if !want && let Some((entity, handle)) = live.take() {
        if let Ok(mut t) = TARGET.lock() {
            *t = None;
        }
        commands.entity(entity).despawn();
        images.remove(&handle);
    }
}

/// One readback: luminance rows (padded to 256 bytes), compared with the
/// frame before.
fn compare(data: &[u8], w: usize, h: usize) {
    let stride = (w * 4).div_ceil(256) * 256;
    if data.len() < stride * (h - 1) + w * 4 {
        return;
    }
    let mut lum = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = &data[y * stride..y * stride + w * 4];
        lum.extend(row.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
    }
    let Ok(mut prev) = PREV.lock() else { return };
    let change = match prev.as_ref() {
        Some(p) if p.len() == lum.len() => {
            let (bx, by) = (w.div_ceil(BLOCK), h.div_ceil(BLOCK));
            let mut blocks = vec![(0.0f32, 0u32); bx * by];
            let mut total = 0.0f32;
            for y in 0..h {
                for x in 0..w {
                    let d = (lum[y * w + x] - p[y * w + x]).abs();
                    total += d;
                    let b = &mut blocks[(y / BLOCK) * bx + x / BLOCK];
                    b.0 += d;
                    b.1 += 1;
                }
            }
            let block_max = blocks.iter().map(|&(s, n)| s / n.max(1) as f32).fold(0.0, f32::max);
            Change { mean: total / lum.len() as f32, block_max }
        }
        _ => Change::default(),
    };
    *prev = Some(lum);
    if let Ok(mut r) = RESULTS.lock() {
        r.push(change);
    }
}

/// Render world, in `Core3d` after post-processing: box the view's
/// tonemapped picture into the luminance target.
pub(crate) fn downsample(
    view: ViewQuery<&ViewTarget>,
    pipeline_cache: Res<PipelineCache>,
    fullscreen: Res<FullscreenShader>,
    images: Res<RenderAssets<GpuImage>>,
    mut pipeline: Local<Option<(BindGroupLayoutDescriptor, CachedRenderPipelineId)>>,
    mut ctx: RenderContext,
) {
    let Some((id, _, _)) = TARGET.lock().ok().and_then(|t| *t) else { return };
    let Some(target) = images.get(id) else { return };
    let (layout, pipeline_id) = pipeline.get_or_insert_with(|| {
        let layout = BindGroupLayoutDescriptor::new(
            "bench_diff_layout",
            &BindGroupLayoutEntries::single(ShaderStages::FRAGMENT, texture_2d(TextureSampleType::Float { filterable: false })),
        );
        let id = pipeline_cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some("bench_diff".into()),
            layout: vec![layout.clone()],
            vertex: fullscreen.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: SHADER,
                targets: vec![Some(ColorTargetState { format: TextureFormat::R32Float, blend: None, write_mask: ColorWrites::ALL })],
                ..default()
            }),
            ..default()
        });
        (layout, id)
    });
    let Some(render_pipeline) = pipeline_cache.get_render_pipeline(*pipeline_id) else { return };
    let source = view.into_inner().main_texture_view();
    let bind_group = ctx.render_device().create_bind_group("bench_diff", &pipeline_cache.get_bind_group_layout(layout), &BindGroupEntries::single(source));
    let pass = RenderPassDescriptor {
        label: Some("bench_diff"),
        color_attachments: &[Some(RenderPassColorAttachment { view: &target.texture_view, depth_slice: None, resolve_target: None, ops: Operations::default() })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    };
    let mut render_pass = ctx.command_encoder().begin_render_pass(&pass);
    render_pass.set_pipeline(render_pipeline);
    render_pass.set_bind_group(0, &bind_group, &[]);
    render_pass.draw(0..3, 0..1);
}
