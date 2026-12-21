//! The voxel page's shaders (target 16, `fixtures/js/sunvale`) compile
//! without a diagnostic (ADR 0061 section 8).
//!
//! The sources are read from the committed fixture, as the page builds
//! them: `'#version 300 es\nprecision highp float;\n'` + the template
//! literal of each stage, with `lightCode` and the tile index `crystal`
//! (12, the 13th tile the page makes) put in.

use swb_glsl::tree::External;
use swb_glsl::{Limits, Stage, compile};

const PAGE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/js/sunvale/files/907eec3b62daf9b0.html"
);

/// The text between `start` and the next `end` after it, and the rest.
fn between<'a>(text: &'a str, start: &str, end: &str) -> (&'a str, &'a str) {
    let from = text.find(start).expect("start marker") + start.len();
    let len = text[from..].find(end).expect("end marker");
    (&text[from..from + len], &text[from + len + end.len()..])
}

/// The four sources: (program, stage, source).
fn sources() -> Vec<(String, Stage, String)> {
    let page = std::fs::read_to_string(PAGE).expect("the fixture exists");
    let (light, _) = between(&page, "const lightCode=`", "`;");
    let mut out = Vec::new();
    for program in ["depthPass", "mainPass"] {
        let (vertex, rest) = between(&page, &format!("const {program}=program(`"), "`,");
        let (fragment, _) = between(rest, "`", "`);");
        for (stage, body) in [(Stage::Vertex, vertex), (Stage::Fragment, fragment)] {
            let body = body
                .replace("`+lightCode+`", light)
                .replace("`+crystal+`", "12");
            assert!(!body.contains('`'), "a template part was not replaced");
            let source = format!("#version 300 es\nprecision highp float;\n{body}");
            out.push((program.to_owned(), stage, source));
        }
    }
    out
}

#[test]
fn the_voxel_page_shaders_compile() {
    let limits = Limits::default();
    let sources = sources();
    assert_eq!(sources.len(), 4);
    for (program, stage, source) in sources {
        let shader = compile(stage, &source, &limits);
        assert!(shader.compiled, "{program} {stage:?}: {}", shader.log);
        assert_eq!(shader.log, "");
        let tree = shader.tree.expect("a tree");
        let functions: Vec<&str> = tree
            .external
            .iter()
            .filter_map(|e| match e {
                External::Function(f) => Some(tree.name(tree.function(*f).name)),
                External::Decl(_) => None,
            })
            .collect();
        assert!(
            functions.contains(&"main"),
            "{program} {stage:?}: {functions:?}"
        );
        if program == "mainPass" && stage == Stage::Fragment {
            assert_eq!(functions, ["lightPoint", "shadow", "rand2", "main"]);
        }
    }
}
