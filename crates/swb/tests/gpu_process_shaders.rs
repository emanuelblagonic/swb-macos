//! The driver test of ADR 0061 section 7: every shader and program that
//! the checker (`swb-glsl`) accepts in the recorded Khronos data
//! (`crates/glsl/tests/data/khronos-glsl3.json`) and in the probe data
//! (`chromium-webgl-design.json`) is emitted, then compiled and linked by
//! llvmpipe in the GPU process (`swb --gpu-process`), through the
//! protocol: `CompileShader`, `AttachShader`, `LinkProgram` with the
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
    let source = source.to_owned();
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || compile(stage, &source, &Limits::default()))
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

/// The uniform list of a link (the emitted names, arrays without `[0]`).
fn uniforms(program: &Program) -> Vec<UniformName> {
    program
        .uniforms
        .iter()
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
    let program = link(vertex, fragment, bindings, &Limits::default());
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
    let emitted = emit(shader, &Limits::default())?;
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
