//! The voxel page's shaders (target 16, `fixtures/js/sunvale`) compile
//! without a diagnostic and its two programs link with the reflection that
//! the page needs (ADR 0061 section 8).
//!
//! The sources are read from the committed fixture, as the page builds
//! them: `'#version 300 es\nprecision highp float;\n'` + the template
//! literal of each stage, with `lightCode` and the tile index `crystal`
//! (12, the 13th tile the page makes) put in.

use swb_glsl::tree::External;
use swb_glsl::{Bindings, Limits, Stage, compile, link};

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

/// The two programs link, with the reflection that the page needs: the
/// attribute locations of its `layout(location)`, a location for each
/// uniform that it asks for, and the emitted text compiles again.
#[test]
fn the_voxel_page_programs_link() {
    let limits = Limits::default();
    let sources = sources();
    let mut programs = Vec::new();
    for pair in sources.chunks(2) {
        let v = compile(pair[0].1, &pair[0].2, &limits);
        let f = compile(pair[1].1, &pair[1].2, &limits);
        let p = link(&v, &f, &Bindings::new(), &limits);
        assert!(p.linked, "{}: {}", pair[0].0, p.log);
        assert_eq!(p.log, "");
        for (stage, e) in [(Stage::Vertex, &p.vertex), (Stage::Fragment, &p.fragment)] {
            let text = &e.as_ref().expect("emitted text").text;
            let again = compile(stage, text, &limits);
            assert!(again.compiled, "{}\n{text}", again.log);
        }
        programs.push((pair[0].0.clone(), p));
    }
    let (_, depth) = &programs[0];
    let attributes: Vec<(&str, u32, i32)> = depth
        .attributes
        .iter()
        .map(|a| (a.name.as_str(), a.ty, depth.attrib_location(&a.name)))
        .collect();
    assert_eq!(attributes, [("position", VEC3, 0), ("tile", VEC3, 1)]);
    let names: Vec<&str> = depth.uniforms.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(names, ["atlas"]);
    let (_, main) = &programs[1];
    let attributes: Vec<(&str, u32, i32)> = main
        .attributes
        .iter()
        .map(|a| (a.name.as_str(), a.ty, main.attrib_location(&a.name)))
        .collect();
    assert_eq!(
        attributes,
        [("position", VEC3, 0), ("tile", VEC3, 1), ("tint", VEC3, 2)]
    );
    // The page's `getUniformLocation` calls, with the types of its
    // `uniform*` calls.
    for (name, ty) in [
        ("eye", VEC3),
        ("forward", VEC3),
        ("up", VEC3),
        ("right", VEC3),
        ("projection", 0x8B50),
        ("mode", 0x1404),
        ("sunDir", VEC3),
        ("time", 0x1406),
        ("daylight", 0x1406),
        ("submerged", 0x8B56),
        ("shade", 0x8B62),
    ] {
        let (i, element) = main.uniform_location(name).expect(name);
        assert_eq!((main.uniforms[i].ty, element), (ty, 0), "{name}");
        assert_eq!(main.uniforms[i].emitted_element(0), format!("_u{name}"));
    }
    assert!(main.uniform_location("atlas").is_some());
    assert_eq!(main.frag_data_location("pixel"), 0);
}

/// `FLOAT_VEC3`.
const VEC3: u32 = 0x8B51;
