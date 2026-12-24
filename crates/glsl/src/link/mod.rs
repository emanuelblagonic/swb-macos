//! The link of a vertex and a fragment shader (ADR 0061 section 4; GLSL ES
//! 3.00 §4.3.4 to §4.3.10 and §10.4; OpenGL ES 3.0.6 §2.12.3 to §2.12.6).
//!
//! In this order, each step stopping the link with its log lines: both
//! shaders compiled; the interface between the stages (vertex outputs and
//! fragment inputs of one name: type, array size, struct, interpolation);
//! the uniforms that both stages declare (type, array size, struct,
//! precision); the vertex input locations (`layout`, then
//! `bindAttribLocation`, then the lowest free locations in declaration
//! order; aliasing and inputs that do not fit fail); the counting that
//! Chromium does at link (samplers, uniform vectors and varyings, by the
//! packing of GLSL §11); the uniform blocks (`blocks.rs`: matching between
//! the stages after the uniforms, the limits after the counting); the
//! emitted names. Then the emitter writes both
//! shaders (`crate::emit`) and the reflection is built (`reflect.rs`).
//!
//! The log sentences are Chromium's (probe `link` and `link-rules` of
//! `tools/probes/webgl-design.json`); each line ends with `\n` and the log
//! with a NUL (ADR 0061 section 6).
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>,
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>

mod blocks;
mod facts;
mod pack;
mod reflect;
mod std140;

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::emit::{self, Dialect, Emitted};
use crate::limits::Limits;
use crate::tree::{BasicType, Interpolation, Precision, StructId};
use crate::types::{BUILTIN_DEPTH_RANGE, Base, Info, Storage, Type, Variable};
use crate::{Shader, Stage};
pub use blocks::ActiveBlock;
pub(crate) use facts::FactsCache;
pub use reflect::{ActiveAttribute, ActiveOutput, ActiveUniform, BlockUniform};

/// The names that `bindAttribLocation` bound before the link.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bindings {
    names: BTreeMap<String, u32>,
}

impl Bindings {
    /// No bindings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Binds `name` to `location`; a later binding of the name replaces it
    /// (OpenGL ES 3.0.6 §2.12.5).
    pub fn bind(&mut self, location: u32, name: &str) {
        self.names.insert(name.to_owned(), location);
    }

    /// The location bound to `name`.
    pub fn get(&self, name: &str) -> Option<u32> {
        self.names.get(name).copied()
    }
}

/// The result of a link.
#[derive(Clone, Debug, Default)]
pub struct Program {
    /// `LINK_STATUS`.
    pub linked: bool,
    /// The info log: "" after a link without messages, else lines ended by
    /// `\n` and a NUL at the end.
    pub log: String,
    /// The active attributes, in the order of `getActiveAttrib`.
    pub attributes: Vec<ActiveAttribute>,
    /// The active uniforms, in the order of `getActiveUniform` (ADR 0061
    /// section 4): the vertex shader's in declaration order, then the
    /// fragment shader's that the vertex shader does not declare.
    pub uniforms: Vec<ActiveUniform>,
    /// The active fragment outputs, in declaration order.
    pub outputs: Vec<ActiveOutput>,
    /// The emitted vertex shader and its interface map.
    pub vertex: Option<Emitted>,
    /// The emitted fragment shader and its interface map.
    pub fragment: Option<Emitted>,
    /// The active uniform blocks, in the order of
    /// `getActiveUniformBlockName`: one entry for each element of an array
    /// of blocks. Their uniforms are in `uniforms`, after those of the
    /// default block.
    pub blocks: Vec<ActiveBlock>,
    /// The names of `uniforms` to their index.
    uniform_names: HashMap<String, usize>,
    /// The names of `blocks` to their index.
    block_names: HashMap<String, usize>,
}

impl Program {
    fn failed(lines: &[String]) -> Self {
        Self {
            log: log(lines),
            ..Self::default()
        }
    }

    /// The index of the active uniform `name` (`getUniformIndices`,
    /// OpenGL ES 3.0.6 §2.12.6): its entry's name, or for an array the name
    /// without `[0]` (Chromium, measured: probe case `uniform-indices`).
    pub fn uniform_index(&self, name: &str) -> Option<usize> {
        if let Some(&i) = self.uniform_names.get(name) {
            return Some(i);
        }
        let &i = self.uniform_names.get(&format!("{name}[0]"))?;
        self.uniforms[i].array.then_some(i)
    }

    /// The index of the active uniform block `name`
    /// (`getUniformBlockIndex`, OpenGL ES 3.0.6 §2.12.6): the whole name of
    /// an entry (`Block`, or `Block[1]` for an element of an array;
    /// Chromium, measured: probe case `uniform-block-program-calls`).
    pub fn block_index(&self, name: &str) -> Option<usize> {
        self.block_names.get(name).copied()
    }

    /// `getUniformLocation`: the active uniform and the array element that
    /// `name` names (OpenGL ES 3.0.6 §2.12.3): the name of an entry, the
    /// name of an array entry without `[0]`, or with `[i]` below its size
    /// (decimal digits; Chromium accepts leading zeros, measured). A
    /// uniform of a block has no location.
    pub fn uniform_location(&self, name: &str) -> Option<(usize, u32)> {
        let (i, element) = self.uniform_element(name)?;
        self.uniforms[i].block.is_none().then_some((i, element))
    }

    fn uniform_element(&self, name: &str) -> Option<(usize, u32)> {
        if let Some(&i) = self.uniform_names.get(name) {
            return Some((i, 0));
        }
        if let Some(&i) = self.uniform_names.get(&format!("{name}[0]")) {
            return Some((i, 0));
        }
        let (base, element) = split_element(name)?;
        let &i = self.uniform_names.get(&format!("{base}[0]"))?;
        let u = &self.uniforms[i];
        (u.array && element < u64::from(u.size)).then_some((i, element as u32))
    }

    /// `getAttribLocation`: the location of an active attribute, else -1.
    pub fn attrib_location(&self, name: &str) -> i32 {
        self.attributes
            .iter()
            .find(|a| a.name == name)
            .and_then(|a| a.location)
            .map_or(-1, |l| l as i32)
    }

    /// `getFragDataLocation`: the location of an active fragment output or
    /// of an element of one, else -1 (measured: `o[1]` of an array at 1 is
    /// 2).
    pub fn frag_data_location(&self, name: &str) -> i32 {
        // The built-in outputs of GLSL ES 1.00 have no location for the
        // page (Chromium, measured).
        if name.starts_with("gl_") {
            return -1;
        }
        if let Some(o) = self.outputs.iter().find(|o| o.name == name) {
            return o.location as i32;
        }
        let Some((base, element)) = split_element(name) else {
            return -1;
        };
        self.outputs
            .iter()
            .find(|o| o.name == base && o.size.is_some_and(|n| element < u64::from(n)))
            .map_or(-1, |o| (u64::from(o.location) + element) as i32)
    }
}

/// `name[digits]`: the base and the element.
fn split_element(name: &str) -> Option<(&str, u64)> {
    let inner = name.strip_suffix(']')?;
    let open = inner.rfind('[')?;
    let digits = &inner[open + 1..];
    if digits.is_empty() || digits.len() > 10 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((&inner[..open], digits.parse().ok()?))
}

/// The log of a failed link: each line ended by `\n`, a NUL at the end.
fn log(lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for l in lines {
        out.push_str(l);
        out.push('\n');
    }
    out.push('\0');
    out
}

/// One compiled shader of the program.
#[derive(Clone, Copy)]
pub(crate) struct Side<'a> {
    pub(crate) tree: &'a crate::tree::Tree,
    pub(crate) info: &'a Info,
}

impl<'a> Side<'a> {
    fn of(shader: &'a Shader, stage: Stage) -> Option<Self> {
        match (&shader.tree, &shader.info) {
            (Some(tree), Some(info)) if shader.compiled && shader.stage == stage => {
                Some(Self { tree, info })
            }
            _ => None,
        }
    }

    /// The user variables at global scope with this storage.
    fn globals(self, storage: Storage) -> impl Iterator<Item = (u32, &'a Variable)> {
        self.info
            .variables
            .iter()
            .enumerate()
            .filter(move |(_, v)| v.global && !v.builtin && v.storage == storage)
            .map(|(i, v)| (i as u32, v))
    }

    /// The user variables at global scope with this storage, by name: the
    /// link looks for the declaration of the other stage once for each
    /// declaration, and a search through the list each time takes seconds
    /// for the declarations that a source of 1 MiB holds.
    fn named(self, storage: Storage) -> HashMap<&'a str, &'a Variable> {
        let mut names = HashMap::new();
        for (_, v) in self.globals(storage) {
            // The first of a name (a shader that compiled has one).
            names.entry(v.name.as_str()).or_insert(v);
        }
        names
    }
}

/// Links two shaders (ADR 0061 section 4). `vertex` must be a compiled
/// vertex shader and `fragment` a compiled fragment shader, else the link
/// fails with Chromium's sentence.
pub fn link(vertex: &Shader, fragment: &Shader, bindings: &Bindings, limits: &Limits) -> Program {
    match link_sides(vertex, fragment, bindings, limits) {
        Ok(p) => p,
        Err(lines) => Program::failed(&lines),
    }
}

/// The page names of the vertex outputs of the shader that are
/// `invariant`.
fn invariant_outputs(info: &Info) -> Vec<&str> {
    info.variables
        .iter()
        .filter(|v| v.global && !v.builtin && v.invariant && v.storage == Storage::Out)
        .map(|v| v.name.as_str())
        .collect()
}

fn link_sides(
    vertex: &Shader,
    fragment: &Shader,
    bindings: &Bindings,
    limits: &Limits,
) -> Result<Program, Vec<String>> {
    let Some(v) = Side::of(vertex, Stage::Vertex) else {
        return Err(vec!["Vertex shader is not compiled.".into()]);
    };
    let Some(f) = Side::of(fragment, Stage::Fragment) else {
        return Err(vec!["Fragment shader is not compiled.".into()]);
    };
    check_versions(v, f)?;
    // The lines of the log of a link that succeeds.
    let mut notes = Vec::new();
    check_varyings(v, f, &mut notes)?;
    check_builtin_invariance(v, f)?;
    check_uniforms(v, f, limits.dialect)?;
    blocks::check_blocks(v, f)?;
    let locations = assign_attributes(v, bindings, limits)?;
    count_uniforms(v, f, limits)?;
    count_samplers(v, f, limits)?;
    count_varyings(f, limits)?;
    blocks::count_blocks(v, f, limits)?;
    let failed = |e: emit::EmitError| vec![e.log_line().to_owned()];
    let target = emit::Target::new(limits);
    let vertex_text =
        emit::emit(v.tree, v.info, Stage::Vertex, &locations, target).map_err(failed)?;
    // The dialect of macOS wants the invariance of a vertex output on the
    // fragment input too (`emit/apple.rs`).
    let invariant: Vec<&str> = match limits.dialect {
        Dialect::Es300 => Vec::new(),
        Dialect::AppleGl410 => invariant_outputs(v.info),
    };
    let target = emit::Target {
        invariant_inputs: &invariant,
        ..target
    };
    let fragment_text = emit::emit(f.tree, f.info, Stage::Fragment, &[], target).map_err(failed)?;
    check_collisions(&vertex_text, &fragment_text)?;
    let mut program = reflect::reflect(v, f, &locations);
    program.linked = true;
    if !notes.is_empty() {
        program.log = log(&notes);
    }
    program.vertex = Some(vertex_text);
    program.fragment = Some(fragment_text);
    Ok(program)
}

// ----- Interface matching -----

/// How two declarations of one name differ (Chromium's words, probe
/// `link-rules`).
#[derive(Clone, Debug, PartialEq)]
enum Mismatch {
    Type,
    ArraySize,
    StructName,
    FieldNames,
    /// The precision of the variable (`None`) or of a struct member (its
    /// path).
    Precision(Option<String>),
}

impl Mismatch {
    fn sentence(&self, what: &str, name: &str) -> String {
        let kind = match self {
            Self::Type => "Types",
            Self::ArraySize => "Array sizes",
            Self::StructName => "Structure names",
            Self::FieldNames => "Field names",
            Self::Precision(Some(member)) => {
                return format!(
                    "Precisions of {what} '{name}' member '{member}' differ between VERTEX and FRAGMENT shaders."
                );
            }
            Self::Precision(None) => "Precisions",
        };
        format!("{kind} of {what} '{name}' differ between VERTEX and FRAGMENT shaders.")
    }
}

/// A type of one shader, with its precision.
#[derive(Clone, Copy)]
struct Typed<'a> {
    info: &'a Info,
    ty: Type,
    precision: Option<Precision>,
}

/// The pairs of struct types, of the vertex and of the fragment shader,
/// that a comparison found equal. A value of a struct of structs has more
/// members than the source has bytes (`facts.rs`), so a comparison looks
/// at each pair of types once.
type Same = HashSet<(StructId, StructId)>;

/// The first difference of two types other than precision (GLSL §10.4
/// L0001: struct names and fields too). Struct nesting is at most 4 levels,
/// so the recursion is bounded.
fn type_mismatch(a: Typed<'_>, b: Typed<'_>, same: &mut Same) -> Option<Mismatch> {
    match (a.ty.base, b.ty.base) {
        (Base::Struct(x), Base::Struct(y)) if same.contains(&(x, y)) => {}
        (Base::Struct(x), Base::Struct(y)) => {
            let (sa, sb) = (a.info.struct_type(x), b.info.struct_type(y));
            match (sa, sb) {
                (Some(sa), Some(sb)) => {
                    if sa.name != sb.name {
                        return Some(Mismatch::StructName);
                    }
                    if sa.members.len() != sb.members.len()
                        || sa
                            .members
                            .iter()
                            .zip(&sb.members)
                            .any(|(m, n)| m.name != n.name)
                    {
                        return Some(Mismatch::FieldNames);
                    }
                    for (m, n) in sa.members.iter().zip(&sb.members) {
                        let found = type_mismatch(
                            Typed {
                                info: a.info,
                                ty: m.ty,
                                precision: m.precision,
                            },
                            Typed {
                                info: b.info,
                                ty: n.ty,
                                precision: n.precision,
                            },
                            same,
                        );
                        if found.is_some() {
                            return Some(Mismatch::Type);
                        }
                    }
                    same.insert((x, y));
                }
                (None, None) if x == BUILTIN_DEPTH_RANGE && y == BUILTIN_DEPTH_RANGE => {}
                _ => return Some(Mismatch::Type),
            }
        }
        (x, y) if x != y => return Some(Mismatch::Type),
        _ => {}
    }
    (a.ty.array != b.ty.array).then_some(Mismatch::ArraySize)
}

/// The first precision that differs: of the variable or of a struct member
/// (`path` is the name of the variable, then the member names). `same` has
/// the pairs of struct types without a difference.
fn precision_mismatch(
    a: Typed<'_>,
    b: Typed<'_>,
    path: &str,
    top: bool,
    same: &mut Same,
) -> Option<Mismatch> {
    if let (Base::Struct(x), Base::Struct(y)) = (a.ty.base, b.ty.base) {
        if same.contains(&(x, y)) {
            return None;
        }
        let (sa, sb) = (a.info.struct_type(x)?, b.info.struct_type(y)?);
        for (m, n) in sa.members.iter().zip(&sb.members) {
            let found = precision_mismatch(
                Typed {
                    info: a.info,
                    ty: m.ty,
                    precision: m.precision,
                },
                Typed {
                    info: b.info,
                    ty: n.ty,
                    precision: n.precision,
                },
                &format!("{path}.{}", m.name),
                false,
                same,
            );
            if found.is_some() {
                return found;
            }
        }
        same.insert((x, y));
        return None;
    }
    (a.precision != b.precision).then(|| Mismatch::Precision((!top).then(|| path.to_owned())))
}

fn typed<'a>(side: Side<'a>, v: &Variable) -> Typed<'a> {
    Typed {
        info: side.info,
        ty: v.ty,
        precision: v.precision,
    }
}

/// Both shaders have one version of the language (OpenGL ES 3.0.6 §2.12.3;
/// Chromium's sentence, measured). A WebGL 1 context has no shader of GLSL
/// ES 3.00.
fn check_versions(v: Side<'_>, f: Side<'_>) -> Result<(), Vec<String>> {
    if v.info.version == f.info.version {
        return Ok(());
    }
    Err(vec![
        "Fragment shader version does not match other shader versions.".into(),
    ])
}

/// GLSL ES 1.00 §4.6.4 (Chromium's sentences, measured): `gl_FragCoord`
/// may be invariant only when `gl_Position` is, and `gl_PointCoord` only
/// when `gl_PointSize` is.
fn check_builtin_invariance(v: Side<'_>, f: Side<'_>) -> Result<(), Vec<String>> {
    let invariant = |side: Side<'_>, name: &str| {
        let mut all = side.info.variables.iter();
        all.any(|x| x.builtin && x.invariant && x.name == name)
    };
    for (input, output) in [
        ("gl_FragCoord", "gl_Position"),
        ("gl_PointCoord", "gl_PointSize"),
    ] {
        if invariant(f, input) && !invariant(v, output) {
            return Err(vec![format!(
                "{input} can only be declared invariant if and only if {output} is declared invariant."
            )]);
        }
    }
    Ok(())
}

/// Vertex outputs and fragment inputs of one name (GLSL §4.3.4, §4.3.9,
/// §4.3.10): the same type, array size and struct, and flat on both or on
/// neither; precision, `invariant` and `centroid` may differ (measured).
/// A statically used fragment input needs a vertex output. Chromium links
/// a pair that differs when the fragment shader does not use it
/// (`SwiftShader`, with the sentence in the log); llvmpipe fails it in the
/// driver, so swb fails it.
///
/// A varying that the fragment shader names in a function that `main`
/// does not reach needs its vertex varying too (Chrome 159, measured in
/// both versions of the language).
///
/// GLSL ES 1.00 (§4.6.4; Chromium, measured): the invariance is the same
/// too. A pair that differs in it links when the fragment shader does not
/// name the varying, and the sentence goes to `notes`, the log of the
/// link.
fn check_varyings(v: Side<'_>, f: Side<'_>, notes: &mut Vec<String>) -> Result<(), Vec<String>> {
    let essl1 = f.info.version == crate::Version::Es100;
    let mut lines = Vec::new();
    let mut fatal = false;
    let mut same = Same::new();
    let outputs = v.named(Storage::Out);
    for (_, input) in f.globals(Storage::In) {
        let name = &input.name;
        let used = input.referenced;
        let mut matched = false;
        match outputs.get(name.as_str()).copied() {
            Some(output) => {
                let flat = |x: &Variable| x.interpolation == Some(Interpolation::Flat);
                if let Some(m) = type_mismatch(typed(v, output), typed(f, input), &mut same) {
                    lines.push(m.sentence("varying", name));
                    fatal = true;
                } else if flat(output) != flat(input) {
                    lines.push(format!(
                        "Interpolation types of varying '{name}' differ between VERTEX and FRAGMENT shaders."
                    ));
                    fatal = true;
                } else if essl1 && output.invariant != input.invariant {
                    lines.push(format!(
                        "Invariances of varying '{name}' differ between VERTEX and FRAGMENT shaders."
                    ));
                } else {
                    matched = true;
                }
            }
            None => matched = !used,
        }
        if !matched && used {
            lines.push(format!(
                "FRAGMENT varying {name} does not match any VERTEX varying"
            ));
            fatal = true;
        }
    }
    if fatal {
        return Err(lines);
    }
    notes.extend(lines);
    Ok(())
}

/// Uniforms that both stages declare (GLSL §4.3.5, §10.4 L0001): the same
/// type, array size and struct (names and fields), also when a stage does
/// not use them (Chromium checks the types of unused uniforms), and the
/// same precision.
///
/// The precisions of a uniform that not both stages use: Chrome links the
/// program (Chrome 159 on macOS, measured in both versions of the
/// language), and where the emitted text has no precisions
/// ([`Dialect::AppleGl410`]) swb does. Mesa fails such a program in the
/// driver (Chromium 148 on llvmpipe, measured), so for [`Dialect::Es300`]
/// the link fails here, with Chromium's sentence.
fn check_uniforms(v: Side<'_>, f: Side<'_>, dialect: Dialect) -> Result<(), Vec<String>> {
    let mut lines = Vec::new();
    let (mut same_types, mut same_precisions) = (Same::new(), Same::new());
    let theirs = f.named(Storage::Uniform);
    for (_, a) in v.globals(Storage::Uniform) {
        let Some(&b) = theirs.get(a.name.as_str()) else {
            continue;
        };
        let (ta, tb) = (typed(v, a), typed(f, b));
        let precisions = dialect == Dialect::Es300 || (a.used && b.used);
        let found = type_mismatch(ta, tb, &mut same_types).or_else(|| {
            precisions
                .then(|| precision_mismatch(ta, tb, &a.name, true, &mut same_precisions))
                .flatten()
        });
        if let Some(m) = found {
            lines.push(m.sentence("uniform", &a.name));
        }
    }
    if lines.is_empty() { Ok(()) } else { Err(lines) }
}

// ----- Attribute locations -----

/// The location of each declared vertex input, in declaration order
/// (OpenGL ES 3.0.6 §2.12.5; measured in Chromium): `layout(location)`
/// first (it wins over a binding of the same name), then
/// `bindAttribLocation`, then the lowest free locations for the others, in
/// declaration order, active or not. A matrix takes one location per
/// column. Two inputs at one location fail, also when one is not used.
pub(crate) fn assign_attributes(
    v: Side<'_>,
    bindings: &Bindings,
    limits: &Limits,
) -> Result<Vec<u32>, Vec<String>> {
    let max = limits.max_vertex_attribs as usize;
    let inputs: Vec<&Variable> = v.globals(Storage::In).map(|(_, x)| x).collect();
    let mut owner: Vec<Option<usize>> = vec![None; max];
    let mut locations: Vec<Option<u32>> = vec![None; inputs.len()];
    let fail = |m: String| Err(vec![m]);
    // GLSL ES 1.00 (OpenGL ES 2.0.25 §2.10.4; Chromium, measured): an
    // attribute that is not active has no location.
    let essl1 = v.info.version == crate::Version::Es100;
    let located = |x: &Variable| !essl1 || x.used;
    for (k, input) in inputs.iter().enumerate() {
        if !located(input) {
            continue;
        }
        let Some(start) = input.location.or_else(|| bindings.get(&input.name)) else {
            continue;
        };
        let cols = columns(input.ty);
        let start_index = start as usize;
        if start_index.saturating_add(cols) > max {
            return fail(format!(
                "Attribute ({}) at location {start} is too big to fit",
                input.name
            ));
        }
        for (slot, o) in owner.iter_mut().enumerate().skip(start_index).take(cols) {
            if let Some(other) = *o {
                return fail(format!(
                    "Attribute '{}' aliases attribute '{}' at location {slot}",
                    input.name, inputs[other].name
                ));
            }
            *o = Some(k);
        }
        locations[k] = Some(start);
    }
    for (k, input) in inputs.iter().enumerate() {
        if locations[k].is_some() || !located(input) {
            continue;
        }
        let cols = columns(input.ty);
        let start = (0..max.saturating_sub(cols - 1))
            .find(|&s| owner[s..s + cols].iter().all(Option::is_none));
        let Some(start) = start else {
            return fail(format!("Too many attributes ({})", input.name));
        };
        for slot in owner.iter_mut().skip(start).take(cols) {
            *slot = Some(k);
        }
        locations[k] = Some(start as u32);
    }
    Ok(locations
        .into_iter()
        .map(|l| l.unwrap_or(emit::NO_LOCATION))
        .collect())
}

/// The locations that a vertex input takes: one per matrix column.
fn columns(ty: Type) -> usize {
    match ty.base {
        Base::Num { cols, .. } => usize::from(cols.max(1)),
        _ => 1,
    }
}

// ----- Counting (Chromium counts at link, measured) -----

/// The statically used uniforms of each stage fit `MAX_*_UNIFORM_VECTORS`
/// rows of the grid of GLSL §11 (WebGL 1 §6.26); samplers are counted
/// apart.
fn count_uniforms(v: Side<'_>, f: Side<'_>, limits: &Limits) -> Result<(), Vec<String>> {
    for (side, stage, rows, limit) in [
        (
            v,
            "VERTEX",
            limits.max_vertex_uniform_vectors,
            "MAX_VERTEX_UNIFORM_VECTORS",
        ),
        (
            f,
            "FRAGMENT",
            limits.max_fragment_uniform_vectors,
            "MAX_FRAGMENT_UNIFORM_VECTORS",
        ),
    ] {
        let facts = side.info.facts();
        let all = side.info.variables.iter().enumerate();
        let used: Vec<(usize, &Variable)> = all
            .filter(|(_, x)| x.storage == Storage::Uniform && x.used)
            .collect();
        // Uniforms with more cells than the grid do not fit it. The test
        // comes before the list of their items, which is then at most as
        // long as the grid has cells (`facts.rs`).
        let cells = used
            .iter()
            .fold(0u64, |n, (_, x)| n.saturating_add(facts.cells(x.ty)));
        let mut fits = cells <= u64::from(rows).saturating_mul(4);
        if fits {
            let mut items = Vec::new();
            for &(i, x) in &used {
                flatten(side.info, x.ty, false, i as u32, &mut items);
            }
            fits = pack::pack(&mut items, rows as usize).is_ok();
        }
        if !fits {
            return Err(vec![format!(
                "{stage} shader uniforms count exceeds {limit}({rows})"
            )]);
        }
    }
    Ok(())
}

/// The statically used samplers of each stage, and of both, fit the
/// texture image units.
fn count_samplers(v: Side<'_>, f: Side<'_>, limits: &Limits) -> Result<(), Vec<String>> {
    let mut total = 0u64;
    for (side, stage, limit, what) in [
        (
            v,
            "VERTEX",
            limits.max_vertex_texture_image_units,
            "MAX_VERTEX_TEXTURE_IMAGE_UNITS",
        ),
        (
            f,
            "FRAGMENT",
            limits.max_texture_image_units,
            "MAX_TEXTURE_IMAGE_UNITS",
        ),
    ] {
        let count = side
            .info
            .variables
            .iter()
            .filter(|x| x.storage == Storage::Uniform && x.used)
            .fold(0u64, |n, x| {
                n.saturating_add(side.info.facts().samplers(x.ty))
            });
        if count > u64::from(limit) {
            return Err(vec![format!(
                "{stage} shader texture image units count exceeds {what}({limit})"
            )]);
        }
        total = total.saturating_add(count);
    }
    let limit = limits.max_combined_texture_image_units;
    if total > u64::from(limit) {
        return Err(vec![format!(
            "texture image units count exceeds MAX_COMBINED_TEXTURE_IMAGE_UNITS({limit})"
        )]);
    }
    Ok(())
}

/// The statically used fragment inputs, with the built-in inputs that GLSL
/// §11 counts, fit the grid of `MAX_VARYING_VECTORS` rows (the lower of
/// the two renderers, ADR 0060 section 6: `SwiftShader` fails the 32nd
/// `vec4` and `gl_FragCoord` after 31, measured). Vertex outputs that the
/// fragment shader does not use do not count (measured).
fn count_varyings(f: Side<'_>, limits: &Limits) -> Result<(), Vec<String>> {
    let mut items = Vec::new();
    let mut names = Vec::new();
    for x in &f.info.variables {
        if x.storage != Storage::In || !x.used || !x.global {
            continue;
        }
        let counted_builtin = matches!(
            x.name.as_str(),
            "gl_FragCoord" | "gl_FrontFacing" | "gl_PointCoord"
        );
        if x.builtin && !counted_builtin {
            continue;
        }
        let flat = x.interpolation == Some(Interpolation::Flat);
        flatten(f.info, x.ty, flat, names.len() as u32, &mut items);
        names.push(x.name.as_str());
    }
    let rows = (limits.max_fragment_input_components / 4).min(limits.max_varying_vectors);
    match pack::pack(&mut items, rows as usize) {
        Ok(()) => Ok(()),
        Err(k) => Err(vec![format!(
            "Could not pack varying {}",
            names.get(k as usize).copied().unwrap_or("")
        )]),
    }
}

/// The items of a variable for the grid: structs are flattened (GLSL §11),
/// the elements of an array of structs multiply the members' sizes.
///
/// The walk visits only members with an item, so its work is that of the
/// items: for a uniform at most the cells of the grid (the caller tests
/// that), for a varying its members (a varying struct holds no struct and
/// no array, GLSL ES 3.00 §4.3.4).
fn flatten(info: &Info, t: Type, flat: bool, var: u32, out: &mut Vec<pack::Item>) {
    let facts = info.facts();
    let mut stack = vec![(t, 1u64)];
    while let Some((t, times)) = stack.pop() {
        let size = times.saturating_mul(u64::from(t.array.unwrap_or(1)));
        match t.base {
            Base::Struct(id) if id == BUILTIN_DEPTH_RANGE => {
                for _ in 0..3 {
                    out.push(pack::item(1, 1, size, flat, var));
                }
            }
            Base::Struct(id) => {
                if let Some(s) = info.struct_type(id) {
                    let members = s.members.iter().rev();
                    let with_items = members.filter(|m| facts.cells(m.ty) > 0);
                    stack.extend(with_items.map(|m| (m.ty, size)));
                }
            }
            Base::Num { cols, rows, .. } => out.push(pack::item(cols, rows, size, flat, var)),
            Base::Sampler(_) | Base::Void | Base::Block(_) => {}
        }
    }
}

// ----- Names -----

/// No two page names of the program become one emitted name (ADR 0061
/// section 5: `_h` names are hashes).
fn check_collisions(vertex: &Emitted, fragment: &Emitted) -> Result<(), Vec<String>> {
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for x in vertex.interface.iter().chain(&fragment.interface) {
        if let Some(page) = seen.insert(x.emitted.as_str(), x.name.as_str())
            && page != x.name
        {
            return Err(vec!["swb: name collision".to_owned()]);
        }
    }
    Ok(())
}

/// The GL type enum of a type without its array size (OpenGL ES 3.0.6
/// tables 2.10 and 2.11).
pub(crate) fn gl_type(ty: Type) -> u32 {
    use crate::types::Scalar::{Bool, Float, Int, Uint};
    match ty.base {
        Base::Num { scalar, cols, rows } => match (scalar, cols, rows) {
            (Float, 1, 1) => 0x1406,
            (Float, 1, 2) => 0x8B50,
            (Float, 1, 3) => 0x8B51,
            (Float, 1, 4) => 0x8B52,
            (Int, 1, 1) => 0x1404,
            (Int, 1, 2) => 0x8B53,
            (Int, 1, 3) => 0x8B54,
            (Int, 1, 4) => 0x8B55,
            (Uint, 1, 1) => 0x1405,
            (Uint, 1, 2) => 0x8DC6,
            (Uint, 1, 3) => 0x8DC7,
            (Uint, 1, 4) => 0x8DC8,
            (Bool, 1, 1) => 0x8B56,
            (Bool, 1, 2) => 0x8B57,
            (Bool, 1, 3) => 0x8B58,
            (Bool, 1, 4) => 0x8B59,
            (Float, 2, 2) => 0x8B5A,
            (Float, 3, 3) => 0x8B5B,
            (Float, 4, 4) => 0x8B5C,
            (Float, 2, 3) => 0x8B65,
            (Float, 2, 4) => 0x8B66,
            (Float, 3, 2) => 0x8B67,
            (Float, 3, 4) => 0x8B68,
            (Float, 4, 2) => 0x8B69,
            (Float, 4, 3) => 0x8B6A,
            _ => 0,
        },
        Base::Sampler(s) => match s {
            BasicType::Sampler2D => 0x8B5E,
            BasicType::Sampler3D => 0x8B5F,
            BasicType::SamplerCube => 0x8B60,
            BasicType::Sampler2DShadow => 0x8B62,
            BasicType::Sampler2DArray => 0x8DC1,
            BasicType::Sampler2DArrayShadow => 0x8DC4,
            BasicType::SamplerCubeShadow => 0x8DC5,
            BasicType::ISampler2D => 0x8DCA,
            BasicType::ISampler3D => 0x8DCB,
            BasicType::ISamplerCube => 0x8DCC,
            BasicType::ISampler2DArray => 0x8DCF,
            BasicType::USampler2D => 0x8DD2,
            BasicType::USampler3D => 0x8DD3,
            BasicType::USamplerCube => 0x8DD4,
            BasicType::USampler2DArray => 0x8DD7,
            _ => 0,
        },
        Base::Void | Base::Struct(_) | Base::Block(_) => 0,
    }
}

#[cfg(test)]
mod tests;
