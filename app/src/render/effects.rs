//! Visual effects: the atmosphere shell and the globe material (wind and
//! current streaks are in `flow.rs`).

use crate::render::shader_defs::FRAMES_WGSL;
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::Sun;
use crate::render::globe::Globe;

// ---------------------------------------------------------------- shaders

/// Shaders that share `noise.wgsl`. Plain WGSL assets get no `#import`
/// processing in Bevy 0.20, so the noise source is prepended here and the
/// result registered under a fixed handle. (Built in: edit, then rebuild.)
pub const GLOBE_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("5b0c4f4e-6c3e-4a8e-9a57-2f1e0d6c9b11");
/// The same fragment shader for CDLOD tiles, which also decide the coast
/// per pixel from the cell lookup (`globe.wgsl`).
pub const GLOBE_TILE_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("8a1f3c52-7d4e-4b19-a6c0-3e5f2d9b8c71");
/// The globe's vertex shader (WESL, so it can import Bevy's mesh and view
/// functions).
pub const GLOBE_VERTEX_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("2e7d4b61-93a0-4c55-8f1d-6b0a9e3c7f42");
/// The atmosphere shader needs no noise; it is built in the same way so the
/// binary has no files to find at run time.
pub const ATMOSPHERE_SHADER: Handle<bevy::shader::Shader> = bevy::asset::uuid_handle!("c3e91f27-4b5d-4a08-8f6e-1d2b7a9c5e33");
const NOISE_WGSL: &str = include_str!("../../assets/shaders/noise.wgsl");
/// The air's scattering, shared by the sky and the ground's haze.
const AIR_WGSL: &str = include_str!("../../assets/shaders/air.wgsl");
/// The shared lighting model (docs/deprecated/globe-surface-texture.md §4).
pub(crate) const BRDF_WGSL: &str = include_str!("../../assets/shaders/brdf.wgsl");
/// The coast surface, shared by the vertex and fragment shaders.
const COAST_WGSL: &str = include_str!("../../assets/shaders/coast.wgsl");
/// The band 3->0 limit surface, shared by the vertex shader and parity tests.
pub(crate) const HEIGHT_WGSL: &str = include_str!("../../assets/shaders/height.wgsl");
/// The tiles' per-pixel coast switch.
const COAST_TILES_WGSL: &str = "const PIXEL_COAST: bool = true;\n";
/// What the legacy globe's fragment shader has instead (no cell lookup).
const COAST_LEGACY_WGSL: &str = "const PIXEL_COAST: bool = false;\n";

/// globe.wgsl with the shared sources it uses prepended, as registered.
/// `ablate` sets the bench's shader switches (`bench::Ablate`; all off
/// outside the bench, where the branches they guard fold away).
/// `tiles`: the CDLOD tiles' variant, with the per-pixel coast.
fn globe_wgsl(ablate: crate::dev::bench::Ablate, tiles: bool) -> String {
    // Sky table layout and air constants (`skylut.rs`) must precede `air.wgsl`;
    // shared structs/bindings/mineral/wave/rim constants come from `shader_defs.rs`
    // and noise tables from `sim::detail`.
    format!(
        "{FRAMES_WGSL}\n{}\n{NOISE_WGSL}\n{BRDF_WGSL}\n{}\n{AIR_WGSL}\n{}\n{}\n{}\n{}\n{}\n{}\n{COAST_WGSL}\n{}\n{}\n{}\n{}\n{}",
        sim_detail::wgsl_consts(),
        crate::render::skylut::wgsl_consts(),
        crate::render::noisetex::life_wgsl_consts(),
        crate::render::shore::wgsl_consts(),
        crate::render::tiles::wgsl_consts(),
        crate::sim_bridge::cell_record::consts_wgsl(),
        crate::render::shader_defs::globe_fragment_header(),
        ablate.wgsl_consts(),
        if tiles { COAST_TILES_WGSL } else { COAST_LEGACY_WGSL },
        crate::render::groundtex::wgsl_consts(tiles),
        crate::render::groundtex::fragment_wgsl(tiles),
        crate::render::topo::wgsl(),
        include_str!("../../assets/shaders/globe.wgsl"),
    )
}

/// globe_vertex.wesl with the shared detail noise (`sim::detail` + `noise.wgsl`)
/// and vertex header (`shader_defs` + `shore` + `tiles`) put in.
fn globe_vertex_wesl() -> String {
    let src = include_str!("../../assets/shaders/globe_vertex.wesl");
    assert!(src.contains("// @globe-vertex-header"), "globe_vertex.wesl lost its header marker");
    let header = format!(
        "{FRAMES_WGSL}\n{}\n{NOISE_WGSL}\n{HEIGHT_WGSL}\n{}\n{COAST_WGSL}",
        sim_detail::wgsl_consts(),
        crate::render::shader_defs::globe_vertex_header(),
    );
    src.replace("// @globe-vertex-header", &header)
}

/// The globe's fragment shader (globe and its tiles), with
/// the bench's switches as given; `bench.rs` re-registers it per view.
pub(crate) fn globe_shader(ablate: crate::dev::bench::Ablate, tiles: bool) -> bevy::shader::Shader {
    bevy::shader::Shader::from_wgsl(globe_wgsl(ablate, tiles), if tiles { "shaders/globe_tiles.wgsl" } else { "shaders/globe.wgsl" })
}

/// Register both fragment shader variants with the bench's switches.
pub(crate) fn register_globe_shaders(shaders: &mut Assets<bevy::shader::Shader>, ablate: crate::dev::bench::Ablate) {
    let _ = shaders.insert(&GLOBE_SHADER, globe_shader(ablate, false));
    let _ = shaders.insert(&GLOBE_TILE_SHADER, globe_shader(ablate, true));
}

/// atmosphere.wgsl with sky/air constants (`skylut.rs`) and `air.wgsl` prepended, as registered.
fn atmosphere_wgsl() -> String {
    format!(
        "{FRAMES_WGSL}\n{}\n{AIR_WGSL}\n{}",
        crate::render::skylut::wgsl_consts(),
        include_str!("../../assets/shaders/atmosphere.wgsl"),
    )
}

pub fn register_shaders(mut shaders: ResMut<Assets<bevy::shader::Shader>>) {
    register_globe_shaders(&mut shaders, crate::dev::bench::Ablate::Nothing);
    let _ = shaders.insert(
        &GLOBE_VERTEX_SHADER,
        bevy::shader::Shader::from_wesl(globe_vertex_wesl(), "shaders/globe_vertex.wesl"),
    );
    let _ = shaders.insert(&ATMOSPHERE_SHADER, bevy::shader::Shader::from_wgsl(atmosphere_wgsl(), "shaders/atmosphere.wgsl"));
    let _ = shaders.insert(
        &crate::render::moon::MOON_SHADER,
        bevy::shader::Shader::from_wgsl(crate::render::moon::moon_wgsl(), "shaders/moon.wgsl"),
    );
}

#[cfg(test)]
mod shader_tests {
    use bevy::prelude::{UVec4, Vec4};
    use bevy::render::render_resource::ShaderSize;

    /// Parses and validates a WGSL shader as Bevy would, so a mistake fails
    /// here instead of as a pink globe or a panic at run time.
    fn validate(name: &str, src: &str) -> naga::Module {
        let module = naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name}: parse error\n{}", e.emit_to_string(src)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}: validation error\n{}", e.emit_to_string(src)));
        module
    }

    /// Preprocess WESL `@if(FLAG)` directives and stub `bevy_pbr::*` imports
    /// so `globe_vertex.wesl` can be validated by `naga` across shader variants.
    fn preprocess_wesl(src: &str, defs: &[&str]) -> String {
        let stubs = "\
fn mesh_functions_get_world_from_local(instance_index: u32) -> mat4x4<f32> {
    let s = f32(instance_index) * 0.0;
    return mat4x4<f32>(
        vec4<f32>(1.0 + s, 0.0, 0.0, 0.0),
        vec4<f32>(0.0, 1.0, 0.0, 0.0),
        vec4<f32>(0.0, 0.0, 1.0, 0.0),
        vec4<f32>(0.0, 0.0, 0.0, 1.0),
    );
}
fn mesh_functions_mesh_position_local_to_world(world_from_local: mat4x4<f32>, pos: vec4<f32>) -> vec4<f32> {
    return world_from_local * pos;
}
fn mesh_functions_mesh_normal_local_to_world(normal: vec3<f32>, instance_index: u32) -> vec3<f32> {
    return normal + vec3<f32>(f32(instance_index) * 0.0);
}
fn mesh_functions_get_tag(instance_index: u32) -> u32 {
    return instance_index;
}
fn position_world_to_clip(pos: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(pos, 1.0);
}
";
        let mut cleaned = String::from(stubs);
        for line in src.lines() {
            if line.trim_start().starts_with("import bevy_pbr::") {
                continue;
            }
            cleaned.push_str(&line.replace("mesh_functions::", "mesh_functions_"));
            cleaned.push('\n');
        }
        let bytes = cleaned.as_bytes();
        let mut out = String::with_capacity(cleaned.len());
        let mut i = 0;
        while i < bytes.len() {
            if cleaned[i..].starts_with("@if(") {
                let start = i + 4;
                let end = cleaned[start..].find(')').expect("unclosed @if(") + start;
                let flag = cleaned[start..end].trim();
                i = end + 1;
                let (neg, name) = flag.strip_prefix('!').map_or((false, flag), |f| (true, f.trim()));
                if defs.contains(&name) != neg {
                    continue;
                }
                // Skip whitespace and line comments before the guarded item.
                while i < bytes.len() {
                    if bytes[i].is_ascii_whitespace() {
                        i += 1;
                    } else if cleaned[i..].starts_with("//") {
                        i += cleaned[i..].find('\n').map_or(bytes.len() - i, |n| n + 1);
                    } else {
                        break;
                    }
                }
                // Skip any attributes attached to the guarded item (@group, @binding, @location, ...).
                while i < bytes.len() && bytes[i] == b'@' {
                    i += 1;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                        i += 1;
                    }
                    if i < bytes.len() && bytes[i] == b'(' {
                        let mut p = 0usize;
                        while i < bytes.len() {
                            match bytes[i] {
                                b'(' => p += 1,
                                b')' => {
                                    p -= 1;
                                    if p == 0 {
                                        i += 1;
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            i += 1;
                        }
                    }
                    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                }
                // Skip the guarded block, top-level declaration, or struct field.
                let rest = &cleaned[i..];
                if rest.starts_with('{') || rest.starts_with("fn ") || rest.starts_with("struct ") {
                    let mut depth = 0usize;
                    let mut entered = false;
                    while i < bytes.len() {
                        match bytes[i] {
                            b'{' => {
                                depth += 1;
                                entered = true;
                            }
                            b'}' => {
                                depth -= 1;
                                if entered && depth == 0 {
                                    i += 1;
                                    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                                        i += 1;
                                    }
                                    if i < bytes.len() && bytes[i] == b';' {
                                        i += 1;
                                    }
                                    break;
                                }
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                } else if rest.starts_with("var") {
                    while i < bytes.len() && bytes[i] != b';' {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                } else {
                    // Struct field ending with ','.
                    let mut angle = 0usize;
                    let mut paren = 0usize;
                    while i < bytes.len() {
                        match bytes[i] {
                            b'<' => angle += 1,
                            b'>' => angle = angle.saturating_sub(1),
                            b'(' => paren += 1,
                            b')' => paren = paren.saturating_sub(1),
                            b',' if angle == 0 && paren == 0 => {
                                i += 1;
                                break;
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                }
            } else {
                let ch = cleaned[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out
    }

    #[test]
    fn globe_shader_validates() {
        // Every bench ablation too (bench.rs), so a bench run can't meet a
        // shader that fails to build.
        for a in crate::dev::bench::Ablate::ALL {
            validate(&format!("globe.wgsl ({a:?})"), &super::globe_wgsl(a, false));
            validate(&format!("globe.wgsl tiles ({a:?})"), &super::globe_wgsl(a, true));
        }
    }

    /// Positions in the shaders are named by frame (`shader_defs::FRAMES_WGSL`). The floating origin
    /// enters only as the second argument of `world_from_pc`/`pc_from_world`, and nothing takes the
    /// length of a world-frame position (`_w`, `in.world_position`): that length is the distance to
    /// the camera, and read as a height it drew a blue circle around the camera.
    #[test]
    fn shaders_change_frames_only_through_the_frame_functions() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/shaders");
        let mut files = 0;
        for file in std::fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            let src = std::fs::read_to_string(&path).unwrap();
            files += 1;
            for (i, line) in src.lines().enumerate() {
                let code = line.split("//").next().unwrap();
                let at = format!("{}:{}: {line}", path.display(), i + 1);
                for (k, _) in code.match_indices("origin.xyz") {
                    let receiver = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
                    let call = code[..k].trim_end_matches(receiver).trim_end().ends_with(',') && (code.contains("world_from_pc(") || code.contains("pc_from_world("));
                    assert!(call, "{at}\nadd or take away the floating origin only with world_from_pc / pc_from_world");
                }
                for (k, _) in code.match_indices("length(") {
                    let arg: String = code[k + 7..].chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').collect();
                    let world = arg.ends_with("_w") || arg.starts_with("in.world_position");
                    assert!(!world, "{at}\nthe length of a world-frame position is the distance to the camera; convert with pc_from_world first");
                }
            }
        }
        assert!(files > 3);
        let src = include_str!("../../assets/shaders/globe.wgsl");
        assert!(!src.contains("length(p)"), "length(p) in globe.wgsl: name the frame (p_w or p_pc)");
        assert!(super::FRAMES_WGSL.contains("{ return p_pc - origin_pc; }") && super::FRAMES_WGSL.contains("{ return p_w + origin_pc; }"));
    }

    /// No world-frame position (`_w`, `in.world_position`) is passed where a function takes a
    /// planet-centred one (a parameter named `_pc`): the blue circle was `sun_light(p, s)` with `p`
    /// counted from the camera.
    #[test]
    fn no_world_position_for_a_planet_centred_parameter() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/shaders");
        let mut srcs = vec![super::FRAMES_WGSL.to_string()];
        for file in std::fs::read_dir(dir).unwrap() {
            srcs.push(std::fs::read_to_string(file.unwrap().path()).unwrap());
        }
        let code = srcs.join("\n").lines().map(|l| l.split("//").next().unwrap()).collect::<Vec<_>>().join("\n");
        let ident = |c: char| c.is_alphanumeric() || c == '_';
        let mut takes_pc = Vec::new();
        for (k, _) in code.match_indices("fn ") {
            let rest = &code[k + 3..];
            let Some(open) = rest.find('(') else { continue };
            let name = rest[..open].trim();
            if name.is_empty() || !name.chars().all(ident) {
                continue;
            }
            let close = rest[open..].find(')').map_or(open, |c| open + c);
            for (i, param) in rest[open + 1..close].split(',').enumerate() {
                if param.split(':').next().unwrap().trim().ends_with("_pc") {
                    takes_pc.push((name.to_string(), i));
                }
            }
        }
        assert!(takes_pc.iter().any(|(n, i)| n == "sun_light" && *i == 0), "{takes_pc:?}");
        for (name, i) in &takes_pc {
            let call = format!("{name}(");
            for (k, _) in code.match_indices(&call) {
                if code[..k].ends_with("fn ") || code[..k].chars().last().is_some_and(ident) {
                    continue;
                }
                let mut depth = 0;
                let mut args = vec![String::new()];
                for c in code[k + call.len()..].chars() {
                    match c {
                        '(' => depth += 1,
                        ')' if depth == 0 => break,
                        ')' => depth -= 1,
                        ',' if depth == 0 => {
                            args.push(String::new());
                            continue;
                        }
                        _ => {}
                    }
                    args.last_mut().unwrap().push(c);
                }
                let arg = args.get(*i).map_or("", |a| a.trim());
                let world = arg.ends_with("_w") || arg.starts_with("in.world_position");
                assert!(!world, "{name}(.. {arg} ..): a world-frame position for a planet-centred parameter; use pc_from_world");
            }
        }
    }

    #[test]
    fn globe_vertex_wesl_validates_all_variants() {
        let src = super::globe_vertex_wesl();
        for (label, defs) in [
            ("globe_vertex.wesl (default)", &[][..]),
            ("globe_vertex.wesl (GLOBE_TILES)", &["GLOBE_TILES"][..]),
        ] {
            let wgsl = preprocess_wesl(&src, defs);
            validate(label, &wgsl);
        }
    }

    /// Only the functions generated by `cell_record.rs` read the cells' records, so no shader counts words.
    #[test]
    fn only_generated_functions_read_the_cell_records() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/shaders");
        let mut n = 0;
        for file in std::fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            assert!(!std::fs::read_to_string(&path).unwrap().contains("cell_data["), "{path:?}: use cell_<field>(base)");
            n += 1;
        }
        assert!(n > 3);
        let reads = |s: &str| s.matches("cell_data[").count();
        assert_eq!(reads(&super::globe_vertex_wesl()), reads(&crate::sim_bridge::cell_record::read_wgsl()));
        assert_eq!(reads(&super::globe_wgsl(crate::dev::bench::Ablate::Nothing, true)), 0);
    }

    /// Every member gathered over the cells is divided by their weights.
    #[test]
    fn cell_sample_is_normalised_whole() {
        let src = include_str!("../../assets/shaders/globe_vertex.wesl");
        let members = src.split("struct CellSample {").nth(1).unwrap().split('}').next().unwrap();
        let names: Vec<&str> = members.lines().filter_map(|l| Some(l.split_once(':')?.0.trim())).collect();
        assert!(names.len() > 10, "{names:?}");
        for name in names {
            assert!(src.contains(&format!("(*acc).{name} *= inv;")), "accum_space does not divide {name}");
        }
    }

    #[test]
    fn tile_gpu_matches_wgsl_layout() {
        use bevy::render::render_resource::encase::StorageBuffer;

        let wgsl = preprocess_wesl(&super::globe_vertex_wesl(), &["GLOBE_TILES"]);
        let module = validate("globe_vertex.wesl (GLOBE_TILES)", &wgsl);
        let (members, span) = module
            .types
            .iter()
            .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
                (Some(name), naga::TypeInner::Struct { members, span }) if name == "TileGpu" => Some((members, *span)),
                _ => None,
            })
            .expect("struct TileGpu in globe_vertex.wesl");

        assert_eq!(span as usize, std::mem::size_of::<crate::render::tiles::TileGpu>());
        assert_eq!(span as u64, crate::render::tiles::TileGpu::SHADER_SIZE.get());
        let sentinel = crate::render::tiles::TileGpu {
            origin_rel: Vec4::splat(1.25),
            p0_span: Vec4::splat(2.5),
            uv_st: Vec4::splat(3.5),
            morph: Vec4::splat(4.5),
            grid_info: Vec4::splat(5.5),
            tile_m_int: bevy::math::IVec4::splat(7),
            tile_m_frac: Vec4::splat(6.5),
            anchor_p0: Vec4::splat(8.5),
            anchor_st: Vec4::splat(9.5),
            tex_origin: Vec4::splat(10.5),
        };
        let mut buf = StorageBuffer::new(Vec::<u8>::new());
        buf.write(&sentinel).expect("encode TileGpu");
        let bytes = buf.into_inner();
        assert_eq!(bytes.len(), span as usize);
        let expected: &[(&str, [u8; 4])] = &[
            ("origin_rel", 1.25f32.to_le_bytes()),
            ("p0_span", 2.5f32.to_le_bytes()),
            ("uv_st", 3.5f32.to_le_bytes()),
            ("morph", 4.5f32.to_le_bytes()),
            ("grid_info", 5.5f32.to_le_bytes()),
            ("tile_m_int", 7i32.to_le_bytes()),
            ("tile_m_frac", 6.5f32.to_le_bytes()),
            ("anchor_p0", 8.5f32.to_le_bytes()),
            ("anchor_st", 9.5f32.to_le_bytes()),
            ("tex_origin", 10.5f32.to_le_bytes()),
        ];
        assert_eq!(members.len(), expected.len());
        for (m, &(name, tag)) in members.iter().zip(expected) {
            assert_eq!(m.name.as_deref(), Some(name));
            let off = m.offset as usize;
            assert_eq!(&bytes[off..off + 4], &tag);
        }
    }

    #[test]
    fn globe_uniform_matches_wgsl_layout() {
        use bevy::render::render_resource::encase::UniformBuffer;

        let module = validate("globe.wgsl", &super::globe_wgsl(crate::dev::bench::Ablate::Nothing, true));
        let (members, span) = module
            .types
            .iter()
            .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
                (Some(name), naga::TypeInner::Struct { members, span }) if name == "Globe" => Some((members, *span)),
                _ => None,
            })
            .expect("struct Globe in globe.wgsl");

        assert_eq!(
            span as usize,
            std::mem::size_of::<super::GlobeUniform>(),
            "WGSL struct Globe span differs from Rust GlobeUniform size",
        );
        assert_eq!(
            span as u64,
            super::GlobeUniform::SHADER_SIZE.get(),
            "WGSL struct Globe span differs from ShaderSize",
        );

        // Write a sentinel GlobeUniform through Bevy's encase UniformBuffer
        // and verify every WGSL member name and byte offset matches what the
        // GPU actually receives.
        let sentinel = super::GlobeUniform {
            sun: Vec4::splat(1.0),
            camera: Vec4::splat(2.0),
            params: Vec4::splat(3.0),
            detail: Vec4::splat(4.0),
            slots: UVec4::splat(5),
            weights: Vec4::splat(6.0),
            relief: Vec4::splat(7.0),
            cells: UVec4::splat(8),
            impacts: [Vec4::splat(9.0); super::IMPACT_SLOTS],
            impact_info: [Vec4::splat(10.0); super::IMPACT_SLOTS],
            cursor: Vec4::splat(11.0),
            cursor_params: Vec4::splat(12.0),
            air: Vec4::splat(16.0),
            air_color: Vec4::splat(17.0),
            origin: Vec4::splat(18.0),
            topo: Vec4::splat(19.0),
            rungs: [Vec4::splat(20.0); crate::render::topo::RUNG_SLOTS],
        };
        let mut buf = UniformBuffer::new(Vec::<u8>::new());
        buf.write(&sentinel).expect("encode GlobeUniform");
        let bytes = buf.into_inner();
        assert_eq!(bytes.len(), span as usize, "encoded UniformBuffer size differs from WGSL struct Globe");

        let expected: &[(&str, [u8; 4])] = &[
            ("sun", 1.0f32.to_le_bytes()),
            ("camera", 2.0f32.to_le_bytes()),
            ("params", 3.0f32.to_le_bytes()),
            ("detail", 4.0f32.to_le_bytes()),
            ("slots", 5u32.to_le_bytes()),
            ("weights", 6.0f32.to_le_bytes()),
            ("relief", 7.0f32.to_le_bytes()),
            ("cells", 8u32.to_le_bytes()),
            ("impacts", 9.0f32.to_le_bytes()),
            ("impact_info", 10.0f32.to_le_bytes()),
            ("cursor", 11.0f32.to_le_bytes()),
            ("cursor_params", 12.0f32.to_le_bytes()),
            ("air", 16.0f32.to_le_bytes()),
            ("air_color", 17.0f32.to_le_bytes()),
            ("origin", 18.0f32.to_le_bytes()),
            ("topo", 19.0f32.to_le_bytes()),
            ("rungs", 20.0f32.to_le_bytes()),
        ];
        assert_eq!(members.len(), expected.len(), "field count mismatch");
        for (m, &(name, tag)) in members.iter().zip(expected) {
            assert_eq!(m.name.as_deref(), Some(name), "field name mismatch");
            let off = m.offset as usize;
            assert_eq!(&bytes[off..off + 4], &tag, "field {name} at offset {off} mismatch");
        }
    }

    #[test]
    fn globe_vertex_has_the_coast_constants() {
        let src = super::globe_vertex_wesl();
        for name in ["COAST_EASE_M", "COAST_GATE_M", "COAST_PLAIN_RISE", "COAST_NOISE_PER_SLOPE", "CELL_WORDS", "TILE_QUADS", "TILE_FRAC_PI_4", "TILE_FRAC_PI_2", "DISP_BASE", "DISP_SCALE", "ROUGH_MAX_M"] {
            assert_eq!(src.matches(&format!("const {name}:")).count(), 1, "{name}");
        }
    }

    /// Single-source constants from `sim::detail` and `shader_defs` appear once
    /// in the assembled shaders, with no hand-synced copies left in `.wgsl`.
    #[test]
    fn globe_has_the_detail_constants_once() {
        let src = super::globe_wgsl(crate::dev::bench::Ablate::Nothing, true);
        let generated = sim_detail::wgsl_consts();
        let names: Vec<&str> = generated
            .lines()
            .filter_map(|l| l.strip_prefix("const "))
            .map(|l| l.split(':').next().unwrap())
            .collect();
        assert!(names.len() > 20, "{names:?}");
        for name in names {
            assert_eq!(src.matches(&format!("const {name}:")).count(), 1, "{name}");
        }
        for name in [
            "AIR_SUN",
            "WAVE_TILE_WAVES",
            "WAVE_LOOP_CYCLES",
            "IMPACT_SLOTS",
        ] {
            assert_eq!(src.matches(&format!("const {name}:")).count(), 1, "{name}");
        }
    }

    #[test]
    fn atmosphere_shader_validates() {
        let src = super::atmosphere_wgsl();
        assert_eq!(src.matches("const AIR_SUN:").count(), 1);
        validate("atmosphere.wgsl", &src);
    }

    #[test]
    fn moon_shader_validates() {
        let src = crate::render::moon::moon_wgsl();
        assert_eq!(src.matches("fn brdf_opposition(").count(), 1, "moon.wgsl must use brdf.wgsl's single brdf_opposition");
        validate("moon.wgsl", &src);
    }

    #[test]
    fn moon_uniform_matches_wgsl_layout() {
        use bevy::render::render_resource::encase::UniformBuffer;

        let module = validate("moon.wgsl", &crate::render::moon::moon_wgsl());
        let (members, span) = module
            .types
            .iter()
            .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
                (Some(name), naga::TypeInner::Struct { members, span }) if name == "Moon" => Some((members, *span)),
                _ => None,
            })
            .expect("struct Moon in moon.wgsl");

        assert_eq!(
            span as usize,
            std::mem::size_of::<crate::render::moon::MoonUniform>(),
            "WGSL struct Moon span differs from Rust MoonUniform size",
        );
        assert_eq!(
            span as u64,
            crate::render::moon::MoonUniform::SHADER_SIZE.get(),
            "WGSL struct Moon span differs from ShaderSize",
        );

        let sentinel = crate::render::moon::MoonUniform {
            sun: Vec4::splat(1.0),
            camera: Vec4::splat(2.0),
            center: Vec4::splat(3.0),
            basis_x: Vec4::splat(4.0),
            basis_y: Vec4::splat(5.0),
            basis_z: Vec4::splat(6.0),
            earthshine: Vec4::splat(7.0),
            planet_dir: Vec4::splat(8.0),
        };
        let mut buf = UniformBuffer::new(Vec::<u8>::new());
        buf.write(&sentinel).expect("encode MoonUniform");
        let bytes = buf.into_inner();
        assert_eq!(bytes.len(), span as usize, "encoded UniformBuffer size differs from WGSL struct Moon");

        let expected: &[(&str, [u8; 4])] = &[
            ("sun", 1.0f32.to_le_bytes()),
            ("camera", 2.0f32.to_le_bytes()),
            ("center", 3.0f32.to_le_bytes()),
            ("basis_x", 4.0f32.to_le_bytes()),
            ("basis_y", 5.0f32.to_le_bytes()),
            ("basis_z", 6.0f32.to_le_bytes()),
            ("earthshine", 7.0f32.to_le_bytes()),
            ("planet_dir", 8.0f32.to_le_bytes()),
        ];
        assert_eq!(members.len(), expected.len(), "MoonUniform field count mismatch");
        for (m, &(name, tag)) in members.iter().zip(expected) {
            assert_eq!(m.name.as_deref(), Some(name), "field name mismatch");
            let off = m.offset as usize;
            assert_eq!(&bytes[off..off + 4], &tag, "field {name} at offset {off} mismatch");
        }
    }

    /// The sky table's layout and Mie constants come from `skylut` only:
    /// each appears once in both the globe and atmosphere shaders.
    #[test]
    fn shaders_have_the_sky_constants_once() {
        let generated = crate::render::skylut::wgsl_consts();
        let names: Vec<&str> = generated
            .lines()
            .filter_map(|l| l.strip_prefix("const "))
            .map(|l| l.split(':').next().unwrap())
            .collect();
        assert!(names.len() >= 10, "{names:?}");
        for (label, src) in [("globe.wgsl", super::globe_wgsl(crate::dev::bench::Ablate::Nothing, true)), ("atmosphere.wgsl", super::atmosphere_wgsl())] {
            for name in &names {
                assert_eq!(src.matches(&format!("const {name}:")).count(), 1, "{label}: {name}");
            }
        }
    }
}

// ------------------------------------------------------------- atmosphere

#[derive(Clone, Debug, ShaderType)]
pub struct AtmosphereUniform {
    pub color: Vec4,
    /// Camera position (planet-centred); w = shell radius.
    pub camera: Vec4,
    /// x strength, y limb sharpness, z sun-side bias, w twilight strength.
    pub params: Vec4,
    /// Toward the sun; w = haze scale height (planet radii).
    pub sun: Vec4,
    /// Floating origin offset (planet radii, Bevy axes); w unused.
    pub origin: Vec4,
}

/// Marker on the sky atmosphere shell entity so its transform follows the floating origin.
#[derive(Component)]
pub struct AtmosphereMesh;

/// Radius of the atmosphere shell, planet radii. The haze fades out well
/// inside it.
const SHELL_RADIUS: f32 = 1.06;
/// The sphere the sky is drawn on, radii: only its far side is kept, so it
/// lies behind all terrain however tall the relief. The air itself is
/// worked out to `SHELL_RADIUS`.
const SKY_MESH_RADIUS: f32 = 1.5;

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct AtmosphereMaterial {
    #[uniform(0)]
    pub data: AtmosphereUniform,
    /// The sky and multiple-scattering table (`skylut.rs`), bound at the
    /// same slots as `GlobeMaterial` so `air.wgsl` shares one lookup.
    #[texture(11, dimension = "3d")]
    #[sampler(12)]
    pub sky: Handle<Image>,
}

impl Material for AtmosphereMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(ATMOSPHERE_SHADER)
    }
    // Scattered light adds; alpha is the air's dimming of what lies behind.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }
    // Both faces reach the shader, which keeps the far side only.
    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

#[derive(Resource)]
pub struct AtmosphereShell {
    pub material: Handle<AtmosphereMaterial>,
    /// Surface pressure, bar (set from each sim frame).
    pub pressure_bar: f32,
    /// A real sun: dark night side and a twilight band at the terminator.
    pub day_night: bool,
    /// Dust in the air column, g/m² (set from each sim frame).
    pub dust_g_m2: f32,
    /// Oxygen's and nitrogen's partial pressures, bar (set from each sim
    /// frame): the aurora's colour (`aurora.rs`).
    pub o2_bar: f32,
    pub n2_bar: f32,
}

pub fn spawn_atmosphere(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<AtmosphereMaterial>>,
) {
    let material = materials.add(AtmosphereMaterial {
        data: AtmosphereUniform {
            color: Vec4::new(0.35, 0.6, 1.0, 1.0),
            camera: Vec4::ZERO,
            params: Vec4::new(1.0, 5.0, 0.7, 0.0),
            sun: Vec4::new(1.0, 1.0, 1.0, 0.0),
            origin: Vec4::ZERO,
        },
        sky: crate::render::skylut::SKY_TABLE,
    });
    commands.spawn((
        AtmosphereMesh,
        Mesh3d(meshes.add(Sphere::new(1.0).mesh().ico(5).expect("icosphere"))),
        MeshMaterial3d(material.clone()),
        Transform::from_scale(Vec3::splat(SKY_MESH_RADIUS)),
        crate::input::mapview::HideOnMap,
    ));
    commands.insert_resource(AtmosphereShell { material, pressure_bar: 1.0, day_night: true, dust_g_m2: 0.0, o2_bar: 0.21, n2_bar: 0.78 });
}

/// Optical depth per g/m² of dust in the column (mass extinction of mineral
/// dust, ~0.6 m²/g).
const DUST_DEPTH_PER_G_M2: f32 = 0.6;

pub fn update_atmosphere(
    shell: Res<AtmosphereShell>,
    origin: Res<crate::input::camera::FloatingOrigin>,
    mut materials: ResMut<Assets<AtmosphereMaterial>>,
    mut globes: ResMut<Assets<GlobeMaterial>>,
    mut atmo_mesh: Query<&mut Transform, (With<AtmosphereMesh>, Without<Sun>)>,
    sun: Query<&Transform, (With<Sun>, Without<AtmosphereMesh>)>,
) {
    let Ok(sun) = sun.single() else { return };
    let origin_f32 = origin.origin.as_vec3();
    for mut tf in &mut atmo_mesh {
        tf.translation = -origin_f32;
    }
    if let Some(mut m) = materials.get_mut(&shell.material) {
        m.data.camera = origin.cam_pos.as_vec3().extend(SHELL_RADIUS);
        m.data.origin = origin_f32.extend(0.0);
        // Glow scales with the column of air: thin air barely shows, thick
        // air shows a taller haze (exaggerated so it reads at globe scale).
        let thickness = shell.pressure_bar.max(0.0).sqrt().min(4.0);
        let height = (0.009 * (1.0 + 0.35 * shell.pressure_bar.max(1e-3).ln())).clamp(0.003, 0.018);
        m.data.sun = sun.translation.normalize_or_zero().extend(height);
        m.data.params.x = 0.9 * thickness;
        // With a real sun the night limb goes dark and twilight glows along
        // the terminator; thicker air scatters a broader, brighter band.
        m.data.params.z = if shell.day_night { 1.0 } else { 0.7 };
        m.data.params.w = if shell.day_night { 0.3 * thickness } else { 0.0 };
        // Dust thickens the haze and tints it ochre (air.wgsl).
        m.data.params.y = (DUST_DEPTH_PER_G_M2 * shell.dust_g_m2.max(0.0)).min(4.0);
        // The ground's haze uses the same air.
        let air = Vec4::new(m.data.params.x, m.data.params.y, height, SHELL_RADIUS);
        let color = m.data.color.truncate().extend(m.data.params.w);
        for (_, g) in globes.iter_mut() {
            if g.data.air != air || g.data.air_color != color {
                g.data.air = air;
                g.data.air_color = color;
            }
        }
    }
}

// ----------------------------------------------------------------- globe

#[derive(Clone, Debug, ShaderType)]
pub struct GlobeUniform {
    /// Toward the sun; w = sun intensity.
    pub sun: Vec4,
    /// Camera position; w = ambient light.
    pub camera: Vec4,
    /// x terrain layer, y bump strength, z colour detail, w noise seed.
    pub params: Vec4,
    /// x simulation cell spacing (planet radii), y glow brightness, z 1 with
    /// a real sun (glow shows on the night side), w sub-cell detail's share
    pub detail: Vec4,
    /// Keyframe slots j − 2 … j + 1 in the cell buffer, and their weights
    /// (see `smooth.rs`).
    pub slots: UVec4,
    pub weights: Vec4,
    /// x relief scale, radii per metre; y 0 globe … 1 flat map; z map relief
    /// (1 raised … 0 flat, Shift+M); w this
    /// copy's offset on the map, radians (0, or ±2π for the copies that let
    /// the map scroll endlessly; see `mapview.rs`).
    pub relief: Vec4,
    /// x cells per keyframe slot; y the overhead slope contrast
    /// (`relief.toml`), as f32 bits; z 1 when CDLOD tiles decide the coast
    /// per pixel ([`PixelCoast`]); w the planet's radius, m, as f32 bits.
    pub cells: UVec4,
    /// Player effects (see `interact.rs`): xyz direction (Bevy), w seconds
    /// since it landed (negative while the bolide falls; far negative =
    /// unused slot).
    pub impacts: [Vec4; IMPACT_SLOTS],
    /// Per effect: x size (planet radii), y 1 for a comet, z 1 for a plume.
    pub impact_info: [Vec4; IMPACT_SLOTS],
    /// Brush ring: xyz direction, w radius (planet radii; 0 hidden).
    pub cursor: Vec4,
    /// x ring opacity, y +1 raising / −1 lowering / 0 idle, z app time (s),
    /// w ring colour (0 plain, 1 cull, 2 carry, 3 fire).
    pub cursor_params: Vec4,
    /// The air, for haze over the ground (air.wgsl): x column strength, y
    /// dust optical depth, z scale height (radii), w shell radius (0 = no
    /// haze). Set with the sky's (`update_atmosphere`).
    pub air: Vec4,
    /// Rayleigh colour (rgb), w twilight strength.
    pub air_color: Vec4,
    /// Floating origin offset (planet radii, Bevy axes); w = reference surface height `(surface_r - 1.0)`.
    pub origin: Vec4,
    /// The contour overlay (`topo.rs`): x ink strength (0 = off), y relief
    /// scale (drawn metres per real metre), z line width scale.
    pub topo: Vec4,
    /// The overlay's line sets: x spacing (m), y opacity, z heaviness.
    pub rungs: [Vec4; crate::render::topo::RUNG_SLOTS],
}

pub use crate::render::shader_defs::IMPACT_SLOTS;

/// Whether CDLOD tiles decide land and sea per pixel (`globe.wgsl`);
/// off draws the vertex coast, for comparison (`PLANETSIM_DEMO=coastab`).
#[derive(Resource, Clone, Copy, Debug)]
pub(crate) struct PixelCoast(pub(crate) bool);

impl Default for PixelCoast {
    fn default() -> Self {
        PixelCoast(true)
    }
}

/// The planet surface: simulation colours plus per-pixel fractal detail.
/// Vertices come from per-cell keyframe data in `cells` (see
/// `globe_vertex.wesl`).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct GlobeMaterial {
    #[uniform(0)]
    pub data: GlobeUniform,
    #[storage(1, read_only)]
    pub cells: Handle<bevy::render::storage::ShaderBuffer>,
    /// The baked noise (`noisetex.rs`), read by globe.wgsl's `tnoise`.
    #[texture(3, dimension = "3d")]
    #[sampler(4)]
    pub noise: Handle<Image>,
    /// Four independent noises (`noisetex.rs`), read by globe.wgsl's
    /// `fbm3` (the sea's depth warp and bloom swirls).
    #[texture(10, dimension = "3d")]
    pub noise4: Handle<Image>,
    /// The baked wind waves (`noisetex.rs`), read by globe.wgsl's `wind_waves`.
    #[texture(5, dimension = "3d")]
    #[sampler(6)]
    pub waves: Handle<Image>,
    /// The sky seen from the ground (`skylut.rs`): ambient light and the
    /// sea's reflection.
    #[texture(11, dimension = "3d")]
    #[sampler(12)]
    pub sky: Handle<Image>,
    /// The baked life tiles (`noisetex.rs`): bloom swirls and tree crowns.
    #[texture(13)]
    #[sampler(14)]
    pub life: Handle<Image>,
}

impl GlobeMaterial {
    /// `map_offset`: where this copy sits on the flat map, radians.
    pub fn new(cells: Handle<bevy::render::storage::ShaderBuffer>, map_offset: f32) -> Self {
        GlobeMaterial {
            data: GlobeUniform {
                sun: Vec4::new(1.0, 0.0, 0.0, 3.0),
                camera: Vec4::ZERO,
                params: Vec4::new(1.0, 1.0, 1.0, 0.0),
                detail: Vec4::new(0.0175, 0.0, 0.0, 0.0),
                slots: UVec4::ZERO,
                weights: Vec4::ZERO,
                relief: Vec4::new(0.0, 0.0, 0.0, map_offset),
                cells: UVec4::ZERO,
                impacts: [Vec4::new(0.0, 1.0, 0.0, -1.0e4); IMPACT_SLOTS],
                impact_info: [Vec4::ZERO; IMPACT_SLOTS],
                cursor: Vec4::ZERO,
                cursor_params: Vec4::ZERO,
                air: Vec4::ZERO,
                air_color: Vec4::ZERO,
                origin: Vec4::ZERO,
                topo: Vec4::ZERO,
                rungs: [Vec4::ZERO; crate::render::topo::RUNG_SLOTS],
            },
            noise: crate::render::noisetex::NOISE_TEXTURE,
            noise4: crate::render::noisetex::NOISE4_TEXTURE,
            waves: crate::render::noisetex::WAVE_TEXTURE,
            sky: crate::render::skylut::SKY_TABLE,
            life: crate::render::noisetex::LIFE_TEXTURE,
            cells,
        }
    }
}

impl Material for GlobeMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(GLOBE_VERTEX_SHADER)
    }
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(GLOBE_SHADER)
    }
    // The depth prepass and shadow pass would draw the static mesh with
    // Bevy's own vertex shader (a bare sphere); the globe needs neither.
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        let vertex = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            crate::render::globe::ATTRIBUTE_CELLS.at_shader_location(1),
            crate::render::globe::ATTRIBUTE_CELL_WEIGHTS.at_shader_location(2),
            crate::render::globe::ATTRIBUTE_LON_SHIFT.at_shader_location(3),
        ])?;
        descriptor.vertex.buffers = vec![vertex];
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_globe_material(
    mut materials: ResMut<Assets<GlobeMaterial>>,
    origin: Res<crate::input::camera::FloatingOrigin>,
    camera: Query<&Transform, (With<Camera3d>, Without<Sun>)>,
    sun: Query<&Transform, (With<Sun>, Without<Camera3d>)>,
    day: Res<crate::input::camera::DayNight>,
    latest: Res<crate::ui::Latest>,
    globe: Option<Res<Globe>>,
    map: Res<crate::input::mapview::MapView>,
    orbit: Res<crate::input::camera::Orbit>,
    relief: Res<crate::Exaggeration>,
    pixel_coast: Res<PixelCoast>,
    topo: Res<crate::render::topo::Topo>,
) {
    let (Ok(cam), Ok(sun)) = (camera.single(), sun.single()) else { return };
    let ambient = if day.on { 0.025 } else { crate::input::camera::lit_ambient(&orbit) };
    let spacing = globe.as_ref().map(|g| g.topology.mean_spacing() as f32);
    let terrain = latest.0.as_ref().is_none_or(|f| f.layer.is_terrain_like());
    let cam_planet = if map.t > 0.0 { cam.translation } else { origin.cam_pos.as_vec3() };
    let origin_vec = origin.origin.as_vec3().extend((origin.surface_r - 1.0) as f32);
    for (_, m) in materials.iter_mut() {
        m.data.sun = sun.translation.normalize_or_zero().extend(3.2);
        m.data.camera = cam_planet.extend(ambient);
        m.data.origin = origin_vec;
        m.data.params.x = if terrain { 1.0 } else { 0.0 };
        // Volcanic glow: brightness (above 1 so the hottest spots bloom),
        // and whether there is a real night side to show it on.
        m.data.detail.y = 3.0;
        m.data.detail.z = if day.on { 1.0 } else { 0.0 };
        if let Some(s) = spacing {
            m.data.detail.x = s;
        }
        if let Some(g) = &globe {
            (m.data.topo, m.data.rungs) = topo.uniform(g.shown_exaggeration);
            let b = &g.blend;
            m.data.slots = UVec4::from_array(b.slots);
            m.data.weights = Vec4::from_array(b.weights);
            m.data.cells = UVec4::new(b.n_cells, relief.overhead_contrast.to_bits(), pixel_coast.0 as u32, g.radius_m.to_bits());
            // w is the map copy's offset, fixed per material (see main.rs).
            m.data.relief = Vec4::new(g.shown_exaggeration / g.radius_m, map.t, map.relief_t, m.data.relief.w);
        }
    }
}
