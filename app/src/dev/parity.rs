//! GPU parity for the detail noise's Rust twin (`sim::detail`): the globe
//! shader's own noise and fractal-sum functions run in a wgpu compute pass
//! over sample points, and their results are compared with the twin's
//! (docs/deprecated/fractal-lod-and-landforms.md, "The Rust twin"; LoD phase 0).
//!
//! The shader side is not a copy: the functions are cut by name out of
//! `globe.wgsl` and `noise.wgsl` as the app registers them, with the
//! constants from `sim::detail::wgsl_consts`, the noise texture as
//! `noisetex` bakes it and its sampler as the app sets it. Only the globe
//! uniform is replaced, by a stand-in holding the noise seed.
//!
//! Run it with the app's tests (it needs a GPU; without an adapter it
//! prints "skipped" and passes):
//!
//!     cargo test --profile fast -p app --features dev -- detail_parity --nocapture
//!
//! It prints a table of the largest and 99th-percentile differences per
//! function and footprint.

#![cfg(test)]

use bevy::image::ImageSampler;
use wgpu::util::DeviceExt;

/// Points per function and footprint.
const POINTS: usize = 2048;

/// Footprints (planet radii per pixel) from the globe view down past the
/// lowest camera at 4K: ~32 km, 6.4 km, 640 m, 64 m, 13 m and 3 m a pixel.
const FOOTPRINTS: [f32; 6] = [5e-3, 1e-3, 1e-4, 1e-5, 2e-6, 5e-7];

/// The functions under test: the shader's call, and how many of the four
/// result words are meaningful.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Func {
    Vnoise,
    Gnoise,
    Tnoise,
    Fbm,
    FbmD,
    FbmRecipe,
    FbmV,
    CoastFbm,
    DispRecipe,
    FbmRecipeSplit,
}

impl Func {
    const ALL: [Func; 10] = [
        Func::Vnoise,
        Func::Gnoise,
        Func::Tnoise,
        Func::Fbm,
        Func::FbmD,
        Func::FbmRecipe,
        Func::FbmV,
        Func::CoastFbm,
        Func::DispRecipe,
        Func::FbmRecipeSplit,
    ];

    fn words(self) -> usize {
        match self {
            Func::Gnoise | Func::Tnoise | Func::FbmD | Func::FbmRecipe | Func::DispRecipe | Func::FbmRecipeSplit => 4,
            _ => 1,
        }
    }

    /// The plain noises don't use the footprint: test them once, on a
    /// lattice scale where they vary.
    fn footprints(self) -> &'static [f32] {
        match self {
            Func::Vnoise | Func::Gnoise | Func::Tnoise => &FOOTPRINTS[..1],
            _ => &FOOTPRINTS,
        }
    }

    /// Largest difference allowed, value word and gradient words (value
    /// units: the sums span about −1 … 1). The noises without a texture
    /// read differ only by the GPU's rounding; the texture's by its
    /// sub-texel filter precision (8 bits on most desktop GPUs), which the
    /// fractal sums inherit.
    fn tolerance(self) -> (f32, f32) {
        match self {
            Func::Vnoise => (1e-5, 0.0),
            Func::FbmV => (2e-5, 0.0),
            // Its finest octaves reach lattice coordinates near 10^6, where
            // an f32 step is 0.06 of a cell and the GPU's fused
            // multiply-adds round differently.
            Func::CoastFbm => (5e-4, 0.0),
            Func::Gnoise => (1e-5, 1e-4),
            Func::Tnoise => (4e-3, 2e-2),
            // Gradients of the sums aren't held to a bound: they are for
            // normals only, flip sign across a ridge crest when the two
            // sides disagree on the noise's sign, and their finest octaves
            // read the texture at coordinates where f32 has little left.
            Func::Fbm | Func::FbmD | Func::FbmRecipe | Func::FbmRecipeSplit => (6e-3, 0.0),
            // ALU gnoise displacement: value is twin-exact to ~4e-5 even at
            // 5e-7 (sub-decimetre on 2 km mountains, ~70× tighter than tnoise);
            // finest-octave gradients share the same f32 lattice-coord rounding
            // as FbmD/FbmRecipe.
            Func::DispRecipe => (1e-4, 0.0),
        }
    }
}

/// One sample: point, footprint, and the function's parameters.
#[derive(Clone, Copy)]
struct Sample {
    func: Func,
    p: [f32; 3],
    footprint: f32,
    /// base, ridged / ridge, rock, age; erode.
    a: [f32; 4],
    erode: f32,
}

impl Sample {
    fn bytes(&self) -> [u8; 48] {
        let words = [
            self.p[0], self.p[1], self.p[2], self.footprint,
            self.a[0], self.a[1], self.a[2], self.a[3],
            self.erode, 0.0, 0.0, Func::ALL.iter().position(|&f| f == self.func).unwrap() as f32,
        ];
        let mut out = [0u8; 48];
        for (i, w) in words.iter().enumerate() {
            out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        out
    }

    /// The twin's answer.
    fn twin(&self, seed: f32) -> [f32; 4] {
        use sim::detail as d;
        let one = |x: f32| [x, 0.0, 0.0, 0.0];
        let [base, r, rock, age] = self.a;
        match self.func {
            Func::Vnoise => one(d::vnoise(self.p)),
            Func::Gnoise => d::gnoise(self.p),
            Func::Tnoise => d::tnoise(self.p),
            Func::Fbm => one(d::fbm(self.p, base, self.footprint, r, seed)),
            Func::FbmD => d::fbm_d(self.p, base, self.footprint, r, seed),
            Func::FbmRecipe => d::fbm_recipe(self.p, base, self.footprint, r, rock, age, self.erode, seed),
            Func::FbmV => one(d::fbm_v(self.p, base, self.footprint, seed)),
            Func::CoastFbm => one(d::coast_fbm(self.p, self.footprint, seed)),
            Func::DispRecipe => {
                let ds = d::disp_recipe(self.p, base, self.footprint, r, rock, age, self.erode, seed);
                [ds.h, ds.grad[0], ds.grad[1], ds.grad[2]]
            }
            Func::FbmRecipeSplit => d::fbm_recipe_split(self.p, base, self.footprint, self.footprint * 8.0, r, rock, age, self.erode, 0.25, seed),
        }
    }
}

/// Points over the unit sphere (a golden-angle spiral), and a hash for the
/// parameters, so the set is fixed.
fn samples() -> Vec<Sample> {
    let unit = |i: usize, n: usize| -> f32 {
        let h = sim_detail::detail::pcg3([i as u32, n as u32, 0x5eed])[0];
        (h & 0xffff) as f32 / 65535.0
    };
    let mut out = Vec::new();
    for func in Func::ALL {
        for &footprint in func.footprints() {
            for i in 0..POINTS {
                let z = 1.0 - (2.0 * i as f64 + 1.0) / POINTS as f64;
                let rr = (1.0 - z * z).sqrt();
                let a = i as f64 * 2.399_963_229_728_653 + footprint as f64;
                let mut p = [(rr * a.cos()) as f32, z as f32, (rr * a.sin()) as f32];
                if func.footprints().len() == 1 {
                    // The plain noises over many lattice cells.
                    p = p.map(|c| c * 23.7);
                }
                let base = match func {
                    Func::FbmV => 14.0,
                    _ => 60.0,
                };
                out.push(Sample {
                    func,
                    p,
                    footprint,
                    a: [base, unit(i, 1), unit(i, 2), unit(i, 3)],
                    erode: unit(i, 4),
                });
            }
        }
    }
    out
}

/// The text of `fn name(` up to its closing brace at the start of a line.
fn function<'a>(src: &'a str, name: &str) -> &'a str {
    let start = src.find(&format!("\nfn {name}(")).unwrap_or_else(|| panic!("no fn {name} in the shader")) + 1;
    let end = src[start..].find("\n}\n").expect("function end") + start + 2;
    &src[start..end]
}

/// The compute shader: the shared constants and noise, the globe shader's
/// functions under test, and a kernel that calls one per sample.
fn shader() -> String {
    // Line ends as checked out (CRLF on Windows) don't matter to WGSL.
    let globe = include_str!("../../assets/shaders/globe.wgsl").replace("\r\n", "\n");
    let fns: String = ["tnoise", "fbm_d", "fbm", "fbm_recipe", "fbm_recipe_split", "fbm_v", "coast_fbm"]
        .iter()
        .map(|n| format!("{}\n", function(&globe, n)))
        .collect();
    format!(
        "{}
{}
struct HarnessGlobe {{ params: vec4<f32> }};
@group(0) @binding(0) var<uniform> g: HarnessGlobe;
@group(0) @binding(1) var noise_tex: texture_3d<f32>;
@group(0) @binding(2) var noise_samp: sampler;
struct Sample {{ p: vec4<f32>, a: vec4<f32>, b: vec4<f32> }};
@group(0) @binding(3) var<storage, read> samples: array<Sample>;
@group(0) @binding(4) var<storage, read_write> results: array<vec4<f32>>;

{fns}
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    let i = id.x;
    if (i >= arrayLength(&samples)) {{
        return;
    }}
    let s = samples[i];
    let p = s.p.xyz;
    let fp = s.p.w;
    var r = vec4<f32>(0.0);
    switch (u32(s.b.w)) {{
        case 0u: {{ r = vec4<f32>(vnoise(p), 0.0, 0.0, 0.0); }}
        case 1u: {{ r = gnoise(p); }}
        case 2u: {{ r = tnoise(p); }}
        case 3u: {{ r = vec4<f32>(fbm(p, s.a.x, fp, s.a.y), 0.0, 0.0, 0.0); }}
        case 4u: {{ r = fbm_d(p, s.a.x, fp, s.a.y); }}
        case 5u: {{ r = fbm_recipe(p, s.a.x, fp, s.a.y, s.a.z, s.a.w, s.b.x); }}
        case 6u: {{ r = vec4<f32>(fbm_v(p, s.a.x, fp), 0.0, 0.0, 0.0); }}
        case 7u: {{ r = vec4<f32>(coast_fbm(p, fp), 0.0, 0.0, 0.0); }}
        case 8u: {{
            let ds = disp_recipe(p, s.a.x, fp, s.a.y, s.a.z, s.a.w, s.b.x, g.params.w);
            r = vec4<f32>(ds.h, ds.grad);
        }}
        case 9u: {{ r = fbm_recipe_split(p, s.a.x, fp, fp * 8.0, s.a.y, s.a.z, s.a.w, s.b.x, 0.25); }}
        default: {{}}
    }}
    results[i] = r;
}}
",
        sim_detail::wgsl_consts(),
        include_str!("../../assets/shaders/noise.wgsl"),
    )
}

/// Runs the samples on the GPU at noise seed `seed`; `None` without an
/// adapter.
fn run_gpu(samples: &[Sample], seed: f32) -> Option<(String, Vec<[f32; 4]>)> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::PRIMARY;
    let instance = wgpu::Instance::new(desc);
    let adapter = bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .ok()?;
    let info = adapter.get_info();
    let name = format!("{} ({:?})", info.name, info.backend);
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");

    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("detail_parity"),
        source: wgpu::ShaderSource::Wgsl(shader().into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("detail_parity"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });

    // The noise texture and sampler exactly as the app makes them.
    let image = crate::render::noisetex::noise_image();
    let texture = device.create_texture_with_data(
        &queue,
        &image.texture_descriptor,
        wgpu::util::TextureDataOrder::LayerMajor,
        image.data.as_ref().expect("baked"),
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let ImageSampler::Descriptor(sd) = &image.sampler else { panic!("noise image has its own sampler") };
    let sampler = device.create_sampler(&sd.as_wgpu());

    let mut seed_bytes = [0u8; 16];
    seed_bytes[12..].copy_from_slice(&seed.to_le_bytes());
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &seed_bytes,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let input: Vec<u8> = samples.iter().flat_map(|s| s.bytes()).collect();
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &input,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let size = (samples.len() * 16) as u64;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            wgpu::BindGroupEntry { binding: 3, resource: input.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: output.as_entire_binding() },
        ],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(samples.len().div_ceil(64) as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
    queue.submit([encoder.finish()]);
    readback.map_async(wgpu::MapMode::Read, .., |r| r.expect("map"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = readback.get_mapped_range(..).expect("mapped");
    let out = data
        .chunks_exact(16)
        .map(|c| std::array::from_fn(|k| f32::from_le_bytes(c[4 * k..4 * k + 4].try_into().unwrap())))
        .collect();
    Some((name, out))
}

/// Largest and 99th-percentile absolute differences.
fn spread(mut d: Vec<f32>) -> (f32, f32) {
    if d.is_empty() {
        return (0.0, 0.0);
    }
    d.sort_by(f32::total_cmp);
    (d[d.len() - 1], d[(d.len() * 99 / 100).min(d.len() - 1)])
}

#[test]
fn detail_parity() {
    // The globe's seed today is 0; a non-zero one checks the seed's path.
    for seed in [0.0f32, 3.7] {
        let samples = samples();
        let Some((adapter, gpu)) = run_gpu(&samples, seed) else {
            eprintln!("detail_parity: skipped (no GPU adapter)");
            return;
        };
        println!("detail_parity on {adapter}, seed {seed}");
        println!("{:<11} {:>9} {:>11} {:>11} {:>11} {:>11}", "function", "footprint", "value max", "value p99", "grad/rms max", "grad/rms p99");
        let mut failures = Vec::new();
        for func in Func::ALL {
            for &fp in func.footprints() {
                let (mut dv, mut dg, mut g2) = (Vec::new(), Vec::new(), 0.0f64);
                for (s, g) in samples.iter().zip(&gpu).filter(|(s, _)| s.func == func && s.footprint == fp) {
                    let t = s.twin(seed);
                    dv.push((t[0] - g[0]).abs());
                    for k in 1..func.words() {
                        dg.push((t[k] - g[k]).abs());
                        g2 += (t[k] as f64).powi(2);
                    }
                }
                // Gradients scale with the finest octave's frequency:
                // compare them relative to their RMS over the set.
                let rms = ((g2 / dg.len().max(1) as f64).sqrt() as f32).max(1e-6);
                let dg = dg.into_iter().map(|x| x / rms).collect();
                let (vmax, vp99) = spread(dv);
                let (gmax, gp99) = spread(dg);
                println!("{:<11} {:>9.0e} {:>11.2e} {:>11.2e} {:>11.2e} {:>11.2e}", format!("{func:?}"), fp, vmax, vp99, gmax, gp99);
                let (tv, tg) = func.tolerance();
                if vmax > tv || (func.words() > 1 && tg > 0.0 && gmax > tg) {
                    failures.push(format!("{func:?} at footprint {fp:e}: value {vmax:e} (tolerance {tv:e}), gradient {gmax:e} (tolerance {tg:e})"));
                }
            }
        }
        assert!(failures.is_empty(), "GPU and twin differ:\n{}", failures.join("\n"));
    }
}

#[test]
fn harness_shader_validates() {
    let src = shader();
    let module = naga::front::wgsl::parse_str(&src).unwrap_or_else(|e| panic!("parse error\n{}", e.emit_to_string(&src)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("validation error\n{}", e.emit_to_string(&src)));
}

/// K2 twin parity test on heights (`docs/layer1-plan.md` §2 Checkpoint K2):
/// Runs the exact `height.wgsl` `eval_height_split` on the GPU in a wgpu
/// compute pass across all 12 `scenes.toml` presets (at band 0 limit, band 1,
/// and band 2 vertex spacings on a max-radius planet) and verifies GPU vs Rust
/// `sim_detail::height::eval_height` agrees within 1 mm on every preset.
#[test]
fn height_twin_parity_across_presets() {
    let table = sim_detail::scene::ScenesTable::load().expect("scenes.toml");
    assert_eq!(table.scenes.len(), 12);

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct HeightCase {
        int_m: [i32; 3],
        seed: u32,
        frac_m: [f32; 3],
        leaf_spacing_m: f32,
        roughness_m: f32,
        ridge: f32,
        rock: f32,
        age: f32,
        erode: f32,
        v_spacing_m: f32,
        _pad: [f32; 2],
    }

    let mut cases = Vec::new();
    let mut labels = Vec::new();
    let radius_m = 12_742_000.0_f64; // 2× Earth radius
    let spacings = [0.0_f32, 0.3, 4.8, 75.0];
    let points_per_preset = 64usize;

    for (pi, scene) in table.scenes.iter().enumerate() {
        let hp = sim_detail::height::HeightParams::from_scene(&scene.inputs, 1200.0, scene.seed as u32);
        for &vs in &spacings {
            for k in 0..points_per_preset {
                let idx = pi * 1000 + k;
                let z = 1.0 - (2.0 * idx as f64 + 1.0) / 16000.0;
                let rr = (1.0 - z * z).max(0.0).sqrt();
                let a = idx as f64 * 2.399_963_229_728_653;
                let dir = [rr * a.cos(), z, rr * a.sin()];
                let sp = sim_detail::height::SplitPos::from_dir_radius(dir, radius_m);
                cases.push(HeightCase {
                    int_m: sp.int_m,
                    seed: hp.seed,
                    frac_m: sp.frac_m,
                    leaf_spacing_m: hp.leaf_spacing_m,
                    roughness_m: hp.roughness_m,
                    ridge: hp.ridge,
                    rock: hp.rock,
                    age: hp.age,
                    erode: hp.erode,
                    v_spacing_m: vs,
                    _pad: [0.0; 2],
                });
                labels.push((scene.id.clone(), vs, sp, hp));
            }
        }
    }

    let noise_src = include_str!("../../assets/shaders/noise.wgsl").replace("\r\n", "\n");
    let pcg3_src = function(&noise_src, "pcg3");
    let height_src = crate::render::effects::HEIGHT_WGSL;
    let wgsl = format!(
        "{}\n{pcg3_src}\n{height_src}\n\
struct HeightCase {{
    int_m: vec3<i32>,
    seed: u32,
    frac_m: vec3<f32>,
    leaf_spacing_m: f32,
    roughness_m: f32,
    ridge: f32,
    rock: f32,
    age: f32,
    erode: f32,
    v_spacing_m: f32,
    _pad0: f32,
    _pad1: f32,
}};
@group(0) @binding(0) var<storage, read> cases: array<HeightCase>;
@group(0) @binding(1) var<storage, read_write> results: array<vec4<f32>>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    let i = id.x;
    if (i >= arrayLength(&cases)) {{ return; }}
    let c = cases[i];
    results[i] = eval_height_split(
        c.int_m,
        c.frac_m,
        c.leaf_spacing_m,
        c.roughness_m,
        c.ridge,
        c.rock,
        c.age,
        c.erode,
        c.seed,
        c.v_spacing_m,
    );
}}
",
        sim_detail::wgsl_consts()
    );

    // Validate the parity compute shader with naga even if no GPU adapter is present.
    let module = naga::front::wgsl::parse_str(&wgsl).unwrap_or_else(|e| panic!("height parity parse error\n{}", e.emit_to_string(&wgsl)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("height parity validation error\n{}", e.emit_to_string(&wgsl)));

    let instance = wgpu::Instance::default();
    let Some(adapter) = bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok() else {
        eprintln!("height_twin_parity_across_presets: skipped GPU run (no adapter; naga validated)");
        return;
    };
    let adapter_name = adapter.get_info().name;
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");
    let shader_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("height_parity"),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader_mod,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });

    let mut in_bytes = Vec::with_capacity(cases.len() * 64);
    for c in &cases {
        for v in c.int_m {
            in_bytes.extend_from_slice(&v.to_le_bytes());
        }
        in_bytes.extend_from_slice(&c.seed.to_le_bytes());
        for v in c.frac_m {
            in_bytes.extend_from_slice(&v.to_le_bytes());
        }
        for v in [c.leaf_spacing_m, c.roughness_m, c.ridge, c.rock, c.age, c.erode, c.v_spacing_m, c._pad[0], c._pad[1]] {
            in_bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &in_bytes,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let out_size = (cases.len() * 16) as u64;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: out_size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: out_size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: input.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: output.as_entire_binding() },
        ],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(cases.len().div_ceil(64) as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, out_size);
    queue.submit([encoder.finish()]);
    readback.map_async(wgpu::MapMode::Read, .., |r| r.expect("map"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = readback.get_mapped_range(..).expect("mapped");
    let gpu: Vec<[f32; 4]> = data
        .chunks_exact(16)
        .map(|c| std::array::from_fn(|k| f32::from_le_bytes(c[4 * k..4 * k + 4].try_into().unwrap())))
        .collect();

    let mut worst_mm = 0.0f32;
    let mut worst_preset = String::new();
    for ((id, vs, sp, hp), g) in labels.iter().zip(&gpu) {
        let rust = sim_detail::height::eval_height(*sp, *hp, *vs);
        let diff_mm = (rust.h_m - g[0]).abs() * 1000.0;
        if diff_mm > worst_mm {
            worst_mm = diff_mm;
            worst_preset = format!("{id} (vs={vs} m)");
        }
        assert!(
            diff_mm < 1.0,
            "K2 height twin mismatch on {id} (vs={vs} m): rust={} m, gpu={} m, diff={diff_mm:.4} mm >= 1 mm",
            rust.h_m,
            g[0]
        );
    }
    eprintln!(
        "K2 height_twin_parity on {adapter_name}: {} samples across 12 presets, worst diff = {worst_mm:.4} mm ({worst_preset}) < 1.0 mm",
        cases.len()
    );
}

#[test]
fn gpu_tile_seam_parity() {
    let instance = wgpu::Instance::default();
    let Some(adapter) = bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok() else {
        eprintln!("gpu_tile_seam_parity: skipped (no GPU adapter)");
        return;
    };
    let adapter_name = adapter.get_info().name;
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");
    let wgsl = format!(
        "{}\n\
struct InTile {{
    origin_rel: vec4<f32>,
    p0_span: vec4<f32>,
    uv_st: vec4<f32>,
    grid_info: vec4<f32>,
}};
@group(0) @binding(0) var<storage, read> tiles: array<InTile>;
@group(0) @binding(1) var<storage, read_write> out: array<vec4<f32>>;
@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    let i = id.x;
    let t = tiles[i];
    let step = t.p0_span.w / f32(TILE_QUADS);
    let gx = select(0.0, f32(TILE_QUADS), i == 0u);
    let gy = 16.0;
    let duv = (vec2<f32>(gx, gy) - vec2<f32>(f32(TILE_QUADS) * 0.5)) * step;
    let face = u32(t.origin_rel.w + 0.5);
    let delta = cube_to_sphere_delta(face, t.p0_span.xyz, t.uv_st.zw, t.grid_info.x, duv);
    let h_r = 0.00401289;
    let local = t.origin_rel.xyz + delta * (1.0 + h_r);
    out[i] = vec4<f32>(local, length(delta));
}}",
        crate::render::tiles::wgsl_consts()
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("tile_seam"),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("tile_seam"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let face = 2usize;
    let lvl = 17u32;
    let sz = 1.0 / (1u64 << lvl) as f64;
    let r_ref = 1.00401289_f64;
    let mk = |ix: u32, iy: u32, cam: bevy::math::DVec3| -> [f32; 16] {
        let uc = (ix as f64 + 0.5) * sz;
        let vc = (iy as f64 + 0.5) * sz;
        let (n, r, u) = sim_space::cube::FACES[face];
        let (n, r, u) = (
            bevy::math::DVec3::from_array(crate::util::math::to_bevy_f64(n)),
            bevy::math::DVec3::from_array(crate::util::math::to_bevy_f64(r)),
            bevy::math::DVec3::from_array(crate::util::math::to_bevy_f64(u)),
        );
        let s0 = ((uc * 2.0 - 1.0) * std::f64::consts::FRAC_PI_4).tan();
        let t0 = ((vc * 2.0 - 1.0) * std::f64::consts::FRAC_PI_4).tan();
        let q = n + r * s0 + u * t0;
        let inv_l0 = 1.0 / q.length();
        let pc = q * inv_l0;
        let orel = (pc * r_ref - cam).as_vec3();
        [
            orel.x, orel.y, orel.z, face as f32,
            pc.x as f32, pc.y as f32, pc.z as f32, sz as f32,
            uc as f32, vc as f32, s0 as f32, t0 as f32,
            inv_l0 as f32, ix as f32, iy as f32, lvl as f32,
        ]
    };
    let cam = bevy::math::DVec3::from_array(crate::render::tiles::cube_to_sphere_f64(face, 89598.5 * sz, 33680.5 * sz)) * (r_ref + 100.0 / 6.371e6);
    let data = [mk(89598, 33680, cam), mk(89599, 33680, cam)];
    let bytes: Vec<u8> = data.iter().flat_map(|a| a.iter().flat_map(|f| f.to_le_bytes())).collect();
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &bytes,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 32,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 32,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: input.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: output.as_entire_binding() },
        ],
    });
    let mut enc = device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(2, 1, 1);
    }
    enc.copy_buffer_to_buffer(&output, 0, &readback, 0, 32);
    queue.submit([enc.finish()]);
    readback.map_async(wgpu::MapMode::Read, .., |r| r.expect("map"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let mapped = readback.get_mapped_range(..).expect("mapped");
    let out: Vec<[f32; 4]> = mapped.chunks_exact(16).map(|c| std::array::from_fn(|k| f32::from_le_bytes(c[4 * k..4 * k + 4].try_into().unwrap()))).collect();
    let p0 = bevy::math::Vec3::new(out[0][0], out[0][1], out[0][2]);
    let p1 = bevy::math::Vec3::new(out[1][0], out[1][1], out[1][2]);
    let gap_m = (p0 - p1).length() as f64 * 6.371e6;
    eprintln!("GPU tile seam on {adapter_name}: p0={p0:?} (|d|={:.3e}), p1={p1:?} (|d|={:.3e}), gap={:.4} mm", out[0][3], out[1][3], gap_m * 1000.0);
    assert!(gap_m < 1e-3, "GPU tile seam gap {:.4} mm >= 1 mm", gap_m * 1000.0);
}



/// Hairline cracks along tile edges (`docs/frame-time-plan.md`, worklog
/// 2026-12-18): two tiles sharing an edge must sample the height inputs at the
/// same direction there. Runs the vertex shader's `tile_sample_up` and the
/// coarse relief `disp_recipe` on the GPU for shared-edge vertices of
/// neighbouring tiles: the same level, 2:1 across levels (the finer side
/// fully morphed), and mid-morph on both sides, at levels 17 and 20. The
/// direction must be bit-identical and so must the height. The old
/// tile-centre formula (`normalize(p0 + delta)`) is printed for comparison.
#[test]
fn tile_edge_heights_agree() {
    use bevy::math::DVec3;
    let instance = wgpu::Instance::default();
    let Some(adapter) = bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok() else {
        eprintln!("tile_edge_heights_agree: skipped (no GPU adapter)");
        return;
    };
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");
    let noise_src = include_str!("../../assets/shaders/noise.wgsl").replace("\r\n", "\n");
    let wgsl = format!(
        "{}\n{}\n{}\n\
struct Case {{ anchor_p0: vec4<f32>, anchor_st: vec4<f32>, duv: vec4<f32>, old_p0: vec4<f32>, old_st: vec4<f32> }};
@group(0) @binding(0) var<storage, read> cases: array<Case>;
@group(0) @binding(1) var<storage, read_write> out: array<vec4<f32>>;
@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    let c = cases[id.x];
    let face = u32(c.old_st.z + 0.5);
    let up_new = tile_sample_up(face, c.anchor_p0, c.anchor_st, c.duv.xy, c.duv.zw);
    let old_d = cube_to_sphere_delta(face, c.old_p0.xyz, c.old_st.xy, c.old_p0.w, c.duv.xy + c.duv.zw);
    let up_old = normalize(c.old_p0.xyz + old_d);
    let ds = disp_recipe(up_new, DISP_BASE, 5e-8, 0.3, 0.4, 0.2, 0.5, 0.0);
    let dold = disp_recipe(up_old, DISP_BASE, 5e-8, 0.3, 0.4, 0.2, 0.5, 0.0);
    out[id.x * 2u] = vec4<f32>(up_new, ds.h);
    out[id.x * 2u + 1u] = vec4<f32>(up_old, dold.h);
}}",
        sim_detail::wgsl_consts(),
        noise_src,
        crate::render::tiles::wgsl_consts(),
    );
    let module = naga::front::wgsl::parse_str(&wgsl).unwrap_or_else(|e| panic!("parse error\n{}", e.emit_to_string(&wgsl)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("validation error\n{}", e.emit_to_string(&wgsl)));
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("tile_edge"), source: wgpu::ShaderSource::Wgsl(wgsl.into()) });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });

    // One vertex of tile (face, level, ix, iy) at grid (gx, gy) and morph.
    let face = 2usize;
    let center = |lvl: u32, ix: u32, iy: u32| {
        let sz = 1.0 / (1u64 << lvl) as f64;
        let (uc, vc) = ((ix as f64 + 0.5) * sz, (iy as f64 + 0.5) * sz);
        let (pc, s0, t0, inv) = crate::render::tiles::cube_tile_center_f64_pub(face, uc, vc);
        (sz, uc, vc, pc, s0, t0, inv)
    };
    let vertex = |lvl: u32, ix: u32, iy: u32, gx: u32, gy: u32, morph: f32| -> [f32; 20] {
        let (sz, uc, vc, pc, s0, t0, inv) = center(lvl, ix, iy);
        let a_lvl = lvl.min(crate::render::tiles::ANCHOR_LEVEL);
        let (a_ix, a_iy) = (ix >> (lvl - a_lvl), iy >> (lvl - a_lvl));
        let (_, a_uc, a_vc, a_pc, a_s0, a_t0, a_inv) = center(a_lvl, a_ix, a_iy);
        let step = (sz / crate::render::tiles::TILE_QUADS as f64) as f32;
        let q = crate::render::tiles::TILE_QUADS as f32;
        let duv0 = [(gx as f32 - q * 0.5) * step, (gy as f32 - q * 0.5) * step];
        let dx = -((gx & 1) as f32);
        let dy = -((gy & 1) as f32);
        let ms = [dx * (morph * step), dy * (morph * step)];
        let p = |v: DVec3| v.as_vec3();
        [
            p(a_pc).x, p(a_pc).y, p(a_pc).z, a_inv as f32,
            a_s0 as f32, a_t0 as f32, (uc - a_uc) as f32, (vc - a_vc) as f32,
            duv0[0], duv0[1], ms[0], ms[1],
            p(pc).x, p(pc).y, p(pc).z, inv as f32,
            s0 as f32, t0 as f32, face as f32, 0.0,
        ]
    };

    // (label, vertex of one tile, the same vertex from its neighbour)
    let mut pairs: Vec<(String, [f32; 20], [f32; 20])> = Vec::new();
    for lvl in [17u32, 20] {
        // Level 17 x 22000 and level 20 x 89598 stay inside one anchor (level 6).
        let (ix, iy) = if lvl == 17 { (11199, 4210) } else { (89598, 33680) };
        for gy in [0u32, 1, 7, 16, 21, 32] {
            for morph in [0.0f32, 0.37] {
                pairs.push((format!("L{lvl} same level, gy {gy}, morph {morph}"), vertex(lvl, ix, iy, 32, gy, morph), vertex(lvl, ix + 1, iy, 0, gy, morph)));
            }
        }
        // 2:1: a fine tile's left edge against the coarse tile to its left.
        // The fine side is fully morphed there (odd vertices sit on the
        // coarse tile's vertices); the coarse side does not move.
        let (cix, ciy) = (ix >> 1, iy >> 1);
        for gy in 0..=32u32 {
            let fine = vertex(lvl, 2 * (cix + 1), 2 * ciy, 0, gy, 1.0);
            let coarse = vertex(lvl - 1, cix, ciy, 32, gy / 2, 0.0);
            pairs.push((format!("L{lvl} 2:1 gy {gy}"), fine, coarse));
        }
    }
    let n = pairs.len() * 2;
    let bytes: Vec<u8> = pairs.iter().flat_map(|(_, a, b)| a.iter().chain(b.iter()).flat_map(|f| f.to_le_bytes())).collect();
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: &bytes, usage: wgpu::BufferUsages::STORAGE });
    let out_size = (n * 2 * 16) as u64;
    let output = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: out_size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let readback = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: out_size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: input.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: output.as_entire_binding() },
        ],
    });
    let mut enc = device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(n as u32, 1, 1);
    }
    enc.copy_buffer_to_buffer(&output, 0, &readback, 0, out_size);
    queue.submit([enc.finish()]);
    readback.map_async(wgpu::MapMode::Read, .., |r| r.expect("map"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let mapped = readback.get_mapped_range(..).expect("mapped");
    let r: Vec<[f32; 4]> = mapped.chunks_exact(16).map(|c| std::array::from_fn(|k| f32::from_le_bytes(c[4 * k..4 * k + 4].try_into().unwrap()))).collect();
    let (mut worst_old_up_m, mut worst_old_h_m, mut bad) = (0.0f64, 0.0f64, Vec::new());
    for (i, (label, _, _)) in pairs.iter().enumerate() {
        let (a, b) = (&r[(2 * i) * 2..(2 * i) * 2 + 2], &r[(2 * i + 1) * 2..(2 * i + 1) * 2 + 2]);
        let (new_a, new_b, old_a, old_b) = (a[0], b[0], a[1], b[1]);
        if new_a.map(f32::to_bits) != new_b.map(f32::to_bits) {
            bad.push(format!("{label}: new sample directions differ: {new_a:?} vs {new_b:?}"));
        }
        let d_up = bevy::math::Vec3::new(old_a[0] - old_b[0], old_a[1] - old_b[1], old_a[2] - old_b[2]).length() as f64 * 6.371e6;
        worst_old_up_m = worst_old_up_m.max(d_up);
        worst_old_h_m = worst_old_h_m.max(((old_a[3] - old_b[3]) as f64).abs());
    }
    eprintln!(
        "tile edge: old formula worst direction gap {worst_old_up_m:.3} m, worst coarse-relief `disp_recipe` gap {worst_old_h_m:.2e} (dimensionless, times the cell roughness x DISP_SCALE x relief for metres) over {} vertex pairs",
        pairs.len()
    );
    assert!(bad.is_empty(), "{} shared-edge vertices differ:\n{}", bad.len(), bad.iter().take(10).cloned().collect::<Vec<_>>().join("\n"));
}
