//! The declaration test (ADR 0060 section 8): each declared function's
//! Rust signature against the Khronos API registry.
//!
//! `tests/data/khronos-commands.txt` is an extract of `egl.xml` and
//! `gl.xml` (written by `swbtools khronos-registry`). The test maps each C
//! type of the extract to a Rust type and compares its name
//! ([`std::any::type_name`], which resolves the crate's type aliases) with
//! the declaration's. A wrong declaration is undefined behaviour that no
//! other test would catch, so the test fails on any difference, on a
//! declared function that the extract lacks, and on a function of the
//! extract that is no longer declared (the extract is stale).

use std::any::type_name;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void};

use crate::loader::all_signatures;

/// The Rust type name of a C base type of the registry. Pointers are built
/// on top (`rust_type`).
fn base_type(name: &str) -> Option<&'static str> {
    Some(match name {
        // The types of egl.xml (EGL 1.5 §2.1.1, eglplatform.h) and gl.xml
        // (OpenGL ES 3.0.6 Table 2.2, khrplatform.h), by Rust type. Then
        // the types of CGL (`OpenGL/CGLTypes.h`), for the macOS extract:
        // three C enums and two pointers to opaque structs; and `int` and
        // `rusage_info_t` (`void *`) of `libproc.h`.
        "EGLint" | "GLint" | "GLsizei" | "CGLError" | "int" => type_name::<i32>(),
        "EGLBoolean"
        | "EGLenum"
        | "GLenum"
        | "GLuint"
        | "GLbitfield"
        | "CGLPixelFormatAttribute"
        | "CGLContextParameter" => type_name::<u32>(),
        "EGLAttrib" | "GLsizeiptr" | "GLintptr" => type_name::<isize>(),
        "EGLDisplay" | "EGLConfig" | "EGLContext" | "EGLSurface" | "EGLDeviceEXT" | "GLsync"
        | "CGLPixelFormatObj" | "CGLContextObj" | "rusage_info_t" => type_name::<*mut c_void>(),
        "__eglMustCastToProperFunctionPointerType" => type_name::<Option<unsafe extern "C" fn()>>(),
        "GLboolean" | "GLubyte" => type_name::<u8>(),
        "GLfloat" => type_name::<f32>(),
        "GLint64" => type_name::<i64>(),
        "GLuint64" => type_name::<u64>(),
        "GLchar" | "char" => type_name::<c_char>(),
        "void" => type_name::<c_void>(),
        _ => return None,
    })
}

/// The Rust type name of a C type given as tokens (`const GLchar * const
/// *`): the base type with its `const`, then each `*` with the `const`
/// after it. A pointer to a `const` target is `*const`, else `*mut`; the
/// `const` of the outermost pointer itself does not matter for the ABI.
/// `void` alone is `()`.
fn rust_type(c_type: &str) -> Result<String, String> {
    let tokens: Vec<&str> = c_type.split(' ').collect();
    let (target_const, rest) = match tokens.split_first() {
        Some((&"const", rest)) => (true, rest),
        _ => (false, &tokens[..]),
    };
    let Some((base, stars)) = rest.split_first() else {
        return Err(format!("no type in {c_type:?}"));
    };
    if *base == "void" && stars.is_empty() {
        return Ok(type_name::<()>().to_owned());
    }
    let mut name = base_type(base)
        .ok_or_else(|| format!("unknown C type {base:?} in {c_type:?}"))?
        .to_owned();
    let mut pointee_const = target_const;
    let mut index = 0;
    while index < stars.len() {
        if stars[index] != "*" {
            return Err(format!("unexpected token in {c_type:?}"));
        }
        let qualifier = if pointee_const { "const" } else { "mut" };
        name = format!("*{qualifier} {name}");
        pointee_const = stars.get(index + 1) == Some(&"const");
        index += if pointee_const { 2 } else { 1 };
    }
    Ok(name)
}

/// The extract: name to (return type, parameter types).
fn read_extract(text: &str) -> BTreeMap<&str, (&str, Vec<&str>)> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let name = fields.next()?;
            let result = fields.next()?;
            Some((name, (result, fields.collect())))
        })
        .collect()
}

#[test]
fn declarations_match_the_khronos_registry() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/khronos-commands.txt"
    );
    let text = std::fs::read_to_string(path).expect("the registry extract is readable in tests");
    assert!(
        text.contains("SPDX-License-Identifier: Apache-2.0"),
        "the extract keeps the registry's license notice"
    );
    #[allow(unused_mut, reason = "changed on macOS only")]
    let mut extract = read_extract(&text);
    // macOS declares neither EGL nor the reset status (ADR 0179).
    #[cfg(target_os = "macos")]
    extract.retain(|name, _| !name.starts_with("egl") && !name.contains("ResetStatus"));
    let problems = compare(all_signatures(), extract);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The macOS tables (CGL and the functions of OpenGL 4.1 that only macOS
/// uses) against their own extract (ADR 0179).
#[cfg(target_os = "macos")]
#[test]
fn macos_declarations_match_their_extract() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/macos-commands.txt");
    let text = std::fs::read_to_string(path).expect("the macOS extract is readable in tests");
    let problems = compare(crate::loader::mac_signatures(), read_extract(&text));
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The differences between `signatures` and `extract`, in both directions.
fn compare(
    signatures: Vec<crate::loader::Signature>,
    mut extract: BTreeMap<&str, (&str, Vec<&str>)>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for signature in signatures {
        let Some((result, parameters)) = extract.remove(signature.name) else {
            problems.push(format!("{}: not in the extract", signature.name));
            continue;
        };
        let expected: Result<Vec<String>, String> =
            parameters.iter().map(|p| rust_type(p)).collect();
        let (expected_result, expected) = match (rust_type(result), expected) {
            (Ok(r), Ok(p)) => (r, p),
            (Err(e), _) | (_, Err(e)) => {
                problems.push(format!("{}: {e}", signature.name));
                continue;
            }
        };
        if expected_result != signature.result {
            problems.push(format!(
                "{}: returns {} in the declaration, {expected_result} ({result}) in the registry",
                signature.name, signature.result
            ));
        }
        if expected != signature.parameters {
            problems.push(format!(
                "{}: parameters {:?} in the declaration, {expected:?} ({parameters:?}) in the registry",
                signature.name, signature.parameters
            ));
        }
    }
    for name in extract.keys() {
        problems.push(format!(
            "{name}: in the extract but not declared (run swbtools khronos-registry)"
        ));
    }
    problems
}

#[test]
fn c_types_map_to_rust_types() {
    let c_char = type_name::<c_char>();
    let cases = [
        ("void", "()".to_owned()),
        ("GLenum", "u32".to_owned()),
        ("const void *", format!("*const {}", type_name::<c_void>())),
        ("void *", format!("*mut {}", type_name::<c_void>())),
        ("GLint *", "*mut i32".to_owned()),
        ("const GLchar * const *", format!("*const *const {c_char}")),
        ("GLchar * *", format!("*mut *mut {c_char}")),
        ("const GLubyte *", "*const u8".to_owned()),
        (
            "EGLConfig *",
            format!("*mut *mut {}", type_name::<c_void>()),
        ),
    ];
    for (c_type, rust) in cases {
        assert_eq!(rust_type(c_type).ok(), Some(rust), "{c_type}");
    }
    assert!(rust_type("GLhalf").is_err());
    assert!(rust_type("const").is_err());
    assert!(rust_type("GLint & x").is_err());
    let extract = read_extract("# x\nglA\tvoid\tGLint\nglB\tGLenum\n");
    assert_eq!(extract.get("glA"), Some(&("void", vec!["GLint"])));
    assert_eq!(extract.get("glB"), Some(&("GLenum", vec![])));
}
