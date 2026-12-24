//! The driver test of ADR 0061 section 7: every shader and program that
//! the checker (`swb-glsl`) accepts in the recorded Khronos data
//! (`crates/glsl/tests/data/khronos-glsl3.json`) and in the probe data
//! (`chromium-webgl-design.json`, the uniform block cases of
//! `chrome159-uniform-blocks.json` and the GLSL ES 1.00 cases of
//! `chrome159-essl1.json`, ADR 0180) is emitted, then compiled and linked by
//! llvmpipe (on macOS: Apple's software renderer, with the cases of
//! `constant_cases` added) in the GPU process (`swb --gpu-process`),
//! through the protocol: `CompileShader`, `AttachShader`, `LinkProgram` with the
//! checker's uniform list. The GPU process reports a program that the
//! driver rejects with `ProgramFailed`; there must be none.
//!
//! A shader that the checker accepts but that no recorded link uses is
//! linked alone (one shader in a program): the driver's link then fails
//! for the missing stage (OpenGL ES 3.0.6 §2.12.3), and `ProgramFailed`
//! names a shader that did not compile, if one did not ("" otherwise).
//!
//! Run with `just check-webgl` (it needs EGL and Mesa's llvmpipe).

use std::path::Path;

use serde_json::Value;
use swb_glsl::{Bindings, Limits, Program, Shader, Stage, compile, emit, link};
use swb_gpu_ipc::{
    Channel, Command, ContextAttributes, Data, Event, GpuHost, HostConfig, INLINE_DATA_MAX,
    ShaderKind, UniformName, encode_uniform_names,
};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../glsl/tests/data/");

/// One program of the test: one or two emitted shaders and the uniform
/// list of the link.
struct Case {
    name: String,
    shaders: Vec<(ShaderKind, String)>,
    uniforms: Vec<UniformName>,
}

/// The checker's limits of the test: the defaults. On macOS also what the
/// browser sets there: the dialect of the emitted text that the driver
/// takes (ADR 0179 section 6), the driver's 16 texture units of each
/// stage (the default is Mesa's 32), and the uniform blocks that
/// a page gets there (ADR 0180: 14 for a stage, a block of 64 KiB). With
/// 16 units the checker refuses the probe cases `samplers-fs-32`,
/// `samplers-fs-33-one-unused` and `samplers-vs-17`, so the driver does
/// not get them.
fn limits() -> Limits {
    if cfg!(target_os = "macos") {
        Limits {
            dialect: swb_glsl::Dialect::native(),
            max_texture_image_units: 16,
            max_vertex_texture_image_units: 16,
            max_vertex_uniform_blocks: 14,
            max_fragment_uniform_blocks: 14,
            max_combined_uniform_blocks: 28,
            max_uniform_block_size: 65_536,
            ..Limits::default()
        }
    } else {
        Limits::default()
    }
}

fn data(file: &str) -> Value {
    let text = std::fs::read_to_string(format!("{DATA}{file}")).expect("the data file exists");
    serde_json::from_str(&text).expect("the data file is JSON")
}

fn stage(value: &Value) -> Stage {
    if value["stage"] == "vertex" {
        Stage::Vertex
    } else {
        Stage::Fragment
    }
}

/// Compiles on a thread with a 2 MiB stack (as the checker's tests do).
fn checked(stage: Stage, source: &str) -> Shader {
    checked_with(stage, source, limits())
}

fn checked_with(stage: Stage, source: &str, limits: Limits) -> Shader {
    let source = source.to_owned();
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || compile(stage, &source, &limits))
        .expect("the thread starts")
        .join()
        .expect("the compile does not panic")
}

fn kind(stage: Stage) -> ShaderKind {
    match stage {
        Stage::Vertex => ShaderKind::Vertex,
        Stage::Fragment => ShaderKind::Fragment,
    }
}

/// The uniform list of a link (the emitted names, arrays without `[0]`):
/// the uniforms with locations, so not those of uniform blocks.
fn uniforms(program: &Program) -> Vec<UniformName> {
    program
        .uniforms
        .iter()
        .filter(|u| u.block.is_none())
        .map(|u| UniformName {
            name: u.emitted.clone(),
            size: if u.array { u.size } else { 1 },
        })
        .collect()
}

/// A program case of a link that the checker accepts.
fn program_case(
    name: String,
    vertex: &Shader,
    fragment: &Shader,
    bindings: &Bindings,
) -> Option<Case> {
    program_case_with(name, vertex, fragment, bindings, &limits())
}

fn program_case_with(
    name: String,
    vertex: &Shader,
    fragment: &Shader,
    bindings: &Bindings,
    limits: &Limits,
) -> Option<Case> {
    let program = link(vertex, fragment, bindings, limits);
    let (Some(v), Some(f)) = (&program.vertex, &program.fragment) else {
        return None;
    };
    Some(Case {
        name,
        shaders: vec![
            (ShaderKind::Vertex, v.text.clone()),
            (ShaderKind::Fragment, f.text.clone()),
        ],
        uniforms: uniforms(&program),
    })
}

/// A case of one shader that the checker accepts.
fn single_case(name: String, shader: &Shader) -> Option<Case> {
    single_case_with(name, shader, &limits())
}

fn single_case_with(name: String, shader: &Shader, limits: &Limits) -> Option<Case> {
    let emitted = emit(shader, limits)?;
    Some(Case {
        name,
        shaders: vec![(kind(shader.stage), emitted.text)],
        uniforms: Vec::new(),
    })
}

/// The Khronos cases: each recorded link that the checker links, and each
/// recorded compile that it accepts.
fn khronos_cases(cases: &mut Vec<Case>) {
    let data = data("khronos-glsl3.json");
    let mut compiles = std::collections::HashMap::new();
    for c in data["compiles"].as_array().expect("compiles") {
        let id = c["id"].as_u64().expect("id");
        let shader = checked(stage(c), c["source"].as_str().unwrap_or(""));
        compiles.insert(id, shader);
    }
    for l in data["links"].as_array().expect("links") {
        let ids: Vec<u64> = l["shaders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .collect();
        let [v, f] = ids.as_slice() else { continue };
        let (Some(vertex), Some(fragment)) = (compiles.get(v), compiles.get(f)) else {
            continue;
        };
        let mut bindings = Bindings::new();
        if let Some(map) = l["bindings"].as_object() {
            for (name, location) in map {
                let location = u32::try_from(location.as_u64().unwrap_or(0)).unwrap_or(0);
                bindings.bind(location, name);
            }
        }
        cases.extend(program_case(
            format!("khronos link {}", l["id"]),
            vertex,
            fragment,
            &bindings,
        ));
    }
    let mut ids: Vec<&u64> = compiles.keys().collect();
    ids.sort();
    for id in ids {
        cases.extend(single_case(format!("khronos compile {id}"), &compiles[id]));
    }
}

/// The probe's cases (`chromium-webgl-design.json`): its links and its
/// compiles.
fn probe_cases(cases: &mut Vec<Case>) {
    let design = data("chromium-webgl-design.json");
    for c in design["link"]
        .as_array()
        .into_iter()
        .chain(design["link_rules"].as_array())
        .flatten()
    {
        let vertex = checked(Stage::Vertex, c["vertex"].as_str().unwrap_or(""));
        let fragment = checked(Stage::Fragment, c["fragment"].as_str().unwrap_or(""));
        let mut bindings = Bindings::new();
        for pair in c["bind"].as_array().into_iter().flatten() {
            let location = u32::try_from(pair[0].as_u64().unwrap_or(0)).unwrap_or(0);
            bindings.bind(location, pair[1].as_str().unwrap_or(""));
        }
        cases.extend(program_case(
            format!("probe link {}", c["name"]),
            &vertex,
            &fragment,
            &bindings,
        ));
    }
    for c in design["compile"].as_array().into_iter().flatten() {
        let shader = checked(stage(c), c["source"].as_str().unwrap_or(""));
        cases.extend(single_case(
            format!("probe compile {}/{}", c["case"], c["name"]),
            &shader,
        ));
    }
}

/// The uniform block cases (`chrome159-uniform-blocks.json`): the links
/// and the compiles that the checker accepts.
fn block_cases(cases: &mut Vec<Case>) {
    let blocks = data("chrome159-uniform-blocks.json");
    for c in blocks["link"].as_array().into_iter().flatten() {
        let vertex = checked(Stage::Vertex, c["vertex"].as_str().unwrap_or(""));
        let fragment = checked(Stage::Fragment, c["fragment"].as_str().unwrap_or(""));
        cases.extend(program_case(
            format!("block link {}/{}", c["case"], c["name"]),
            &vertex,
            &fragment,
            &Bindings::new(),
        ));
    }
    for c in blocks["compile"].as_array().into_iter().flatten() {
        let shader = checked(stage(c), c["source"].as_str().unwrap_or(""));
        cases.extend(single_case(
            format!("block compile {}/{}", c["case"], c["name"]),
            &shader,
        ));
    }
}

/// The GLSL ES 1.00 cases (`chrome159-essl1.json`, ADR 0180 section 5):
/// the links and the compiles that the checker accepts, in a WebGL 1
/// context with the four shader extensions and in a WebGL 2 context.
fn essl1_cases(cases: &mut Vec<Case>) {
    let essl1 = data("chrome159-essl1.json");
    let extensions = swb_glsl::Extensions {
        standard_derivatives: true,
        shader_texture_lod: true,
        frag_depth: true,
        draw_buffers: true,
    };
    let webgl1 = Limits {
        webgl1: true,
        token_length: 256,
        extensions,
        ..limits()
    };
    for (context, limits) in [("webgl1", webgl1), ("webgl2", limits())] {
        for c in essl1["link"].as_array().into_iter().flatten() {
            let source = |key: &str| c[key].as_str().unwrap_or("");
            let vertex = checked_with(Stage::Vertex, source("vertex"), limits.clone());
            let fragment = checked_with(Stage::Fragment, source("fragment"), limits.clone());
            let name = format!("essl1 {context} link {}", c["name"]);
            let bindings = Bindings::new();
            cases.extend(program_case_with(
                name, &vertex, &fragment, &bindings, &limits,
            ));
        }
        for c in essl1["compile"].as_array().into_iter().flatten() {
            let shader = checked_with(stage(c), c["source"].as_str().unwrap_or(""), limits.clone());
            let name = format!("essl1 {context} compile {}", c["name"]);
            cases.extend(single_case_with(name, &shader, &limits));
        }
    }
}

/// A call of each built-in function that the checker folds (GLSL ES 3.00
/// §4.3.3), with constant arguments: the type and the call.
#[cfg(target_os = "macos")]
const CONSTANT_CALLS: &[(&str, &str)] = &[
    ("float", "radians(90.0)"),
    ("float", "degrees(1.0)"),
    ("float", "sin(1.0)"),
    ("float", "cos(1.0)"),
    ("float", "tan(1.0)"),
    ("float", "asin(0.5)"),
    ("float", "acos(0.5)"),
    ("float", "atan(0.5)"),
    ("float", "atan(0.5, 2.0)"),
    ("float", "sinh(1.0)"),
    ("float", "cosh(1.0)"),
    ("float", "tanh(1.0)"),
    ("float", "asinh(1.0)"),
    ("float", "acosh(2.0)"),
    ("float", "atanh(0.5)"),
    ("float", "pow(2.0, 3.0)"),
    ("float", "exp(1.0)"),
    ("float", "log(2.0)"),
    ("float", "exp2(3.0)"),
    ("float", "log2(8.0)"),
    ("float", "sqrt(4.0)"),
    ("float", "inversesqrt(4.0)"),
    ("float", "abs(-1.0)"),
    ("int", "abs(-1)"),
    ("float", "sign(-2.0)"),
    ("int", "min(-2, 1)"),
    ("float", "max(1.0, 2.0)"),
    ("uint", "max(1u, 2u)"),
    ("float", "clamp(3.0, 0.0, 1.0)"),
    ("float", "floor(-1.5)"),
    ("float", "trunc(1.5)"),
    ("float", "round(1.5)"),
    ("float", "roundEven(2.5)"),
    ("float", "ceil(1.5)"),
    ("float", "fract(1.5)"),
    ("float", "mod(5.0, 3.0)"),
    ("float", "mix(0.0, 2.0, 0.5)"),
    ("vec2", "mix(vec2(0.0), vec2(2.0), bvec2(true, false))"),
    ("float", "step(0.5, 1.0)"),
    ("float", "smoothstep(0.0, 1.0, 0.5)"),
    ("bool", "isnan(1.0)"),
    ("bool", "isinf(1.0)"),
    ("int", "floatBitsToInt(-1.0)"),
    ("uint", "floatBitsToUint(1.0)"),
    ("float", "intBitsToFloat(0x3f800000)"),
    ("float", "uintBitsToFloat(0x3f800000u)"),
    ("float", "log(0.0)"),
    ("float", "sqrt(-1.0)"),
    ("uint", "packSnorm2x16(vec2(1.0, -1.0))"),
    ("uint", "packUnorm2x16(vec2(1.0))"),
    ("uint", "packHalf2x16(vec2(1.0, -2.0))"),
    ("vec2", "unpackSnorm2x16(0x7fff8001u)"),
    ("vec2", "unpackUnorm2x16(0xffffu)"),
    ("vec2", "unpackHalf2x16(0x3c003c00u)"),
    ("float", "length(vec2(3.0, 4.0))"),
    ("float", "distance(vec2(0.0), vec2(3.0, 4.0))"),
    ("float", "dot(vec2(1.0), vec2(2.0))"),
    ("vec3", "cross(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0))"),
    ("vec2", "normalize(vec2(3.0, 4.0))"),
    ("vec2", "faceforward(vec2(1.0), vec2(1.0), vec2(1.0))"),
    ("vec2", "reflect(vec2(1.0), vec2(0.0, 1.0))"),
    ("vec2", "refract(vec2(1.0), vec2(0.0, 1.0), 0.5)"),
    ("mat2", "matrixCompMult(mat2(1.0), mat2(2.0))"),
    ("mat2x3", "outerProduct(vec3(1.0), vec2(2.0))"),
    ("mat3x2", "transpose(mat2x3(1.0))"),
    ("float", "determinant(mat2(1.0, 2.0, 3.0, 4.0))"),
    ("float", "determinant(mat3(2.0))"),
    ("float", "determinant(mat4(2.0))"),
    ("mat2", "inverse(mat2(2.0))"),
    ("mat3", "inverse(mat3(2.0))"),
    ("mat4", "inverse(mat4(2.0))"),
    ("bvec2", "lessThan(vec2(1.0), vec2(2.0))"),
    ("bvec2", "lessThanEqual(ivec2(1), ivec2(2))"),
    ("bvec2", "greaterThan(uvec2(1u), uvec2(2u))"),
    ("bvec2", "greaterThanEqual(vec2(1.0), vec2(2.0))"),
    ("bvec2", "equal(vec2(1.0), vec2(2.0))"),
    ("bvec2", "notEqual(bvec2(true), bvec2(false))"),
    ("bool", "any(bvec2(true, false))"),
    ("bool", "all(bvec2(true, false))"),
    ("bvec2", "not(bvec2(true, false))"),
];

/// Shaders with constant expressions from built-in functions, in the
/// places that need a constant expression (ADR 0179 section 6: Apple's
/// compiler takes fewer calls as constant expressions than GLSL ES 3.00
/// has, and the emitter writes their values). The checker must accept
/// each. Not on Linux: the cases were written on macOS, where llvmpipe
/// cannot run them.
#[cfg(target_os = "macos")]
fn constant_cases(cases: &mut Vec<Case>) {
    const HEAD: &str = "#version 300 es\nprecision highp float;\nout vec4 o;\nuniform int u;\n";
    let mut sources: Vec<(String, String)> = CONSTANT_CALLS
        .iter()
        .map(|(ty, call)| {
            let source = format!(
                "{HEAD}const {ty} k = {call};\nfloat a[(k == k) ? 2 : 3];\nvoid main() {{ const {ty} l = {call}; o = vec4(float(a.length()), float(l == k), 0.0, 1.0); }}\n"
            );
            ((*call).to_owned(), source)
        })
        .collect();
    let others = [
        "const vec2 h = unpackHalf2x16(0x3c003c00u);\nvoid main() { o = vec4(h, 0, 1); }",
        "const uint g = packSnorm2x16(vec2(1.));\nvoid main() { o = vec4(float(g)); }",
        "void main() { o = vec4(0); switch (u) { case int(packHalf2x16(vec2(0))): o = vec4(1); break; default: break; } }",
        "const float k = inverse(mat2(1.))[0][0];\nvoid main() { o = vec4(k); }",
        "const mat4 m = inverse(mat4(2.0));\nconst mat3 n = inverse(mat3(m));\nfloat a[int(determinant(n))];\nvoid main() { o = vec4(float(a.length())) * m; }",
        "void main() { o = vec4(2.0 - sin(-0.5), 7 - min(-2, 1), float(u) - floor(-0.5), 1); }",
    ];
    for (index, body) in others.iter().enumerate() {
        sources.push((format!("example {index}"), format!("{HEAD}{body}\n")));
    }
    for (name, source) in sources {
        let shader = checked(Stage::Fragment, &source);
        assert!(shader.compiled, "{name}: {}", shader.log);
        let case = single_case(format!("constant call {name}"), &shader);
        cases.push(case.expect("the shader has an emitted text"));
    }
}

/// Data for a record: inline up to 64 KiB, else in the transfer area.
fn data_of<'a>(channel: &mut Channel, bytes: &'a [u8]) -> Data<'a> {
    if bytes.len() <= INLINE_DATA_MAX {
        Data::Inline(bytes)
    } else {
        channel.transfer(bytes).expect("transfer data")
    }
}

/// Records the shaders and the link of `case` as program `program` (its
/// shaders get the ids `2 * program` and `2 * program + 1`), then deletes
/// them (the driver keeps what it needs for the link that ran first).
fn record_case(channel: &mut Channel, context: u32, program: u32, case: &Case) {
    let mut records = vec![Command::CreateProgram { program }];
    let mut shader_ids = Vec::new();
    for (index, (kind, _)) in case.shaders.iter().enumerate() {
        let shader = 2 * program + index as u32;
        shader_ids.push(shader);
        records.push(Command::CreateShader {
            shader,
            kind: *kind,
        });
    }
    for record in &records {
        channel.record(context, record).expect("a record");
    }
    for ((_, text), &shader) in case.shaders.iter().zip(&shader_ids) {
        let source = data_of(channel, text.as_bytes());
        channel
            .record(context, &Command::CompileShader { shader, source })
            .expect("a record");
        channel
            .record(context, &Command::AttachShader { program, shader })
            .expect("a record");
    }
    let list = encode_uniform_names(&case.uniforms);
    let list = data_of(channel, &list);
    channel
        .record(
            context,
            &Command::LinkProgram {
                program,
                uniforms: list,
            },
        )
        .expect("a record");
    for &shader in &shader_ids {
        channel
            .record(context, &Command::DeleteShader { shader })
            .expect("a record");
    }
    channel
        .record(context, &Command::DeleteProgram { program })
        .expect("a record");
}

#[test]
fn the_driver_compiles_and_links_every_shader_that_the_checker_accepts() {
    let mut cases = Vec::new();
    khronos_cases(&mut cases);
    probe_cases(&mut cases);
    block_cases(&mut cases);
    essl1_cases(&mut cases);
    #[cfg(target_os = "macos")]
    constant_cases(&mut cases);
    let mut config = HostConfig::for_tests(Some(Path::new(env!("CARGO_BIN_EXE_swb"))));
    // Each single shader's link fails for its missing stage, which the
    // GPU process logs as a warning: errors only.
    config.env.push(("RUST_LOG".into(), "error".into()));
    let host = GpuHost::start_for_tests(config);
    let mut channel = Channel::new(&host);
    let context = channel
        .create_context(ContextAttributes::default(), 1, 1)
        .expect("a context");
    let mut failures = Vec::new();
    let check = |channel: &mut Channel, failures: &mut Vec<String>| {
        let sequence = channel.flush().expect("a flush");
        if let Some(sequence) = sequence {
            channel.wait_completed(sequence).expect("completed");
        }
        for event in channel.take_events() {
            match event {
                Event::Completed { .. } => {}
                Event::ProgramFailed {
                    program,
                    shader_log,
                    link_log,
                    ..
                } => {
                    let case = &cases[program as usize - 1];
                    // A single shader's link fails for the missing stage;
                    // only a failed compile counts.
                    if case.shaders.len() == 2 || !shader_log.is_empty() {
                        failures.push(format!(
                            "{}: {shader_log} {link_log}\n{}",
                            case.name,
                            case.shaders
                                .iter()
                                .map(|(_, t)| t.as_str())
                                .collect::<Vec<_>>()
                                .join("\n----\n")
                        ));
                    }
                }
                other => failures.push(format!("{other:?}")),
            }
        }
    };
    for (index, case) in cases.iter().enumerate() {
        record_case(&mut channel, context, index as u32 + 1, case);
        if index % 64 == 63 {
            check(&mut channel, &mut failures);
        }
    }
    check(&mut channel, &mut failures);
    let programs = cases.iter().filter(|c| c.shaders.len() == 2).count();
    let shaders: usize = cases.iter().map(|c| c.shaders.len()).sum();
    println!(
        "the driver test: {} cases ({programs} programs, {} single shaders, {shaders} shaders), {} failures",
        cases.len(),
        cases.len() - programs,
        failures.len()
    );
    assert!(!channel.is_lost(context));
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
