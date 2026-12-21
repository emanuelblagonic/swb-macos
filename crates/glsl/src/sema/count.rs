//! The checks that need the whole shader (ADR 0061 section 2): a missing
//! `main`, called functions without a definition, recursion through any
//! chain of calls (GLSL ES 3.00 §6.1.1, §10 S0053), static use (ADR 0061
//! section 4) and the counting of GLSL ES 3.00 chapter 11 and WebGL 1
//! §6.26 against swb's limits (ADR 0060 section 6).
//!
//! The call graph is walked with explicit stacks, never by recursion.
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>

use super::{Sema, error};
use crate::Stage;
use crate::diag::{Diagnostic, Location};
use crate::types::{Base, Storage, Type};

/// An error without a place that comes after everything in the source.
fn unplaced(message: String) -> Diagnostic {
    let mut d = Diagnostic::unplaced(message);
    d.offset = usize::MAX;
    d
}

/// One variable (or struct member) to pack into the grid of GLSL §11.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Item {
    /// The packing order of §11: 0 mat4, 1 mat2, 2 vec4, 3 mat3, 4 vec3,
    /// 5 vec2, 6 float.
    pub(crate) class: u8,
    /// The columns of one element.
    pub(crate) width: usize,
    /// The rows of one element.
    pub(crate) height: usize,
    /// Array elements (1 for a variable that is not an array).
    pub(crate) size: usize,
    pub(crate) flat: bool,
    /// The variable that the item belongs to, for the error.
    pub(crate) var: u32,
}

impl Sema<'_> {
    /// The whole shader is parsed: the checks that need all of it come last
    /// (ADR 0061 section 2).
    pub(crate) fn finish(&mut self, invariant_all: bool) -> Result<(), Diagnostic> {
        let main = self
            .fns
            .iter()
            .position(|f| f.public.name == "main" && f.public.defined);
        let Some(main) = main else {
            // Chromium's message and place (measured).
            return Err(error(Location::NOWHERE, usize::MAX, "", "Missing main()"));
        };
        self.check_outputs()?;
        self.check_undefined_calls(main)?;
        self.check_recursion()?;
        self.mark_static_use(main);
        if invariant_all && self.stage == Stage::Vertex {
            for v in &mut self.vars {
                if v.public.storage == Storage::Out {
                    v.public.invariant = true;
                }
            }
        }
        self.count_vertex_inputs()?;
        self.count_varyings()?;
        self.count_uniforms()?;
        self.count_samplers()
    }

    /// The fragment outputs (GLSL §4.3.8.2): with more than one output each
    /// has a location, and no two share one; a single output starts at 0.
    /// Chromium checks them after the parse (the first output without a
    /// location gets the error, probe `semantics`).
    fn check_outputs(&self) -> Result<(), Diagnostic> {
        let outputs: Vec<&super::Var> = self
            .outputs
            .iter()
            .map(|&o| &self.vars[o as usize])
            .collect();
        let fail = |v: &super::Var, m: String| {
            Err(error(v.public.loc, v.offset, v.public.name.clone(), m))
        };
        if outputs.len() > 1
            && let Some(v) = outputs.iter().find(|v| v.public.location.is_none())
        {
            return fail(
                    v,
                    "when EXT_blend_func_extended extension is not enabled, must explicitly specify all locations when using multiple fragment outputs".into(),
                );
        }
        for (i, v) in outputs.iter().enumerate() {
            let size = v.public.ty.array.unwrap_or(1);
            let start = v.public.location.unwrap_or(0);
            if u64::from(start) + u64::from(size) > u64::from(self.limits.max_draw_buffers) {
                return fail(
                    v,
                    format!(
                        "output location out of range: the outputs must be below MAX_DRAW_BUFFERS ({})",
                        self.limits.max_draw_buffers
                    ),
                );
            }
            for other in &outputs[..i] {
                let b = other.public.location.unwrap_or(0);
                let b_end = b + other.public.ty.array.unwrap_or(1);
                if start < b_end && b < start + size {
                    // Chromium's message (probe `link`, measured).
                    return fail(
                        v,
                        format!(
                            "conflicting output locations with previously defined output '{}'",
                            other.public.name
                        ),
                    );
                }
            }
        }
        Ok(())
    }

    /// A function that `main` reaches through calls and that has no
    /// definition (Chromium's message, without a place; probe `semantics`).
    fn check_undefined_calls(&self, main: usize) -> Result<(), Diagnostic> {
        let mut reached = vec![false; self.fns.len()];
        let mut queue = std::collections::VecDeque::from([main]);
        reached[main] = true;
        while let Some(f) = queue.pop_front() {
            for c in &self.fns[f].calls {
                let g = c.callee as usize;
                if !self.fns[g].public.defined {
                    return Err(unplaced(format!(
                        "Function {}() called by {}() is undefined",
                        self.fns[g].public.name, self.fns[f].public.name
                    )));
                }
                if !reached[g] {
                    reached[g] = true;
                    queue.push_back(g);
                }
            }
        }
        Ok(())
    }

    /// Recursion through any chain of calls (GLSL §6.1.1), in all functions,
    /// called or not: a depth-first walk with an explicit stack, from each
    /// function in the order of the definitions. Chromium's message without
    /// a place, with the chain from the function that closes the cycle back
    /// to it (probe `semantics`: `g <- f <- g`; a function that calls
    /// itself: `f`).
    fn check_recursion(&self) -> Result<(), Diagnostic> {
        const NEW: u8 = 0;
        const OPEN: u8 = 1;
        const DONE: u8 = 2;
        let n = self.fns.len();
        let mut state = vec![NEW; n];
        let mut roots: Vec<usize> = (0..n)
            .filter(|&f| self.fns[f].definition.is_some())
            .collect();
        roots.sort_by_key(|&f| self.fns[f].definition);
        for root in roots {
            if state[root] != NEW {
                continue;
            }
            let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
            state[root] = OPEN;
            while let Some(&mut (f, ref mut next)) = stack.last_mut() {
                let Some(c) = self.fns[f].calls.get(*next) else {
                    state[f] = DONE;
                    stack.pop();
                    continue;
                };
                *next += 1;
                let g = c.callee as usize;
                match state[g] {
                    OPEN => return Err(self.recursion_error(&stack, g)),
                    NEW => {
                        state[g] = OPEN;
                        stack.push((g, 0));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// The recursion error for a call of the open function `g` from the top
    /// of `stack`.
    fn recursion_error(&self, stack: &[(usize, usize)], g: usize) -> Diagnostic {
        let name = |f: usize| self.fns[f].public.name.as_str();
        let top = stack.last().map_or(g, |s| s.0);
        let chain = if top == g {
            name(g).to_owned()
        } else {
            let from = stack.iter().position(|s| s.0 == g).unwrap_or(0);
            let mut parts = vec![name(g)];
            parts.extend(stack[from..].iter().rev().map(|s| name(s.0)));
            parts.join(" <- ")
        };
        unplaced(format!(
            "Recursive function call in the following call chain: {chain}"
        ))
    }

    /// Marks the functions that `main` reaches and the globals that they
    /// use (ADR 0061 section 4).
    fn mark_static_use(&mut self, main: usize) {
        let mut reached = vec![false; self.fns.len()];
        let mut stack = vec![main];
        reached[main] = true;
        while let Some(f) = stack.pop() {
            for c in &self.fns[f].calls {
                let g = c.callee as usize;
                if c.live && !reached[g] {
                    reached[g] = true;
                    stack.push(g);
                }
            }
        }
        for (f, &r) in reached.iter().enumerate() {
            if !r {
                continue;
            }
            self.fns[f].public.used = true;
            let uses = std::mem::take(&mut self.fns[f].uses);
            for &v in &uses {
                if let Some(var) = self.vars.get_mut(v as usize) {
                    var.public.used = true;
                }
            }
            self.fns[f].uses = uses;
        }
    }

    // ----- Counting -----

    /// The statically used vertex inputs need at most `MAX_VERTEX_ATTRIBS`
    /// locations; a matrix takes one per column (GLSL §4.3.4).
    fn count_vertex_inputs(&self) -> Result<(), Diagnostic> {
        if self.stage != Stage::Vertex {
            return Ok(());
        }
        let mut total = 0u64;
        for v in &self.vars {
            let p = &v.public;
            if p.storage != Storage::In || p.builtin || !p.used {
                continue;
            }
            total += p.ty.as_num().map_or(1, |(_, cols, _)| u64::from(cols));
            if total > u64::from(self.limits.max_vertex_attribs) {
                let message = format!(
                    "the statically used vertex shader inputs need more than MAX_VERTEX_ATTRIBS ({}) locations",
                    self.limits.max_vertex_attribs
                );
                return Err(error(p.loc, v.offset, p.name.clone(), message));
            }
        }
        Ok(())
    }

    /// The statically used vertex outputs or fragment inputs fit the grid of
    /// GLSL §11, with the built-in fragment inputs that §11 counts.
    fn count_varyings(&self) -> Result<(), Diagnostic> {
        let vertex = self.stage == Stage::Vertex;
        let (storage, components, what) = if vertex {
            (
                Storage::Out,
                self.limits.max_vertex_output_components,
                "vertex shader outputs",
            )
        } else {
            (
                Storage::In,
                self.limits.max_fragment_input_components,
                "fragment shader inputs",
            )
        };
        let mut items = Vec::new();
        for (i, v) in self.vars.iter().enumerate() {
            let p = &v.public;
            if p.storage != storage || !p.used {
                continue;
            }
            let counted_builtin = !vertex
                && matches!(
                    p.name.as_str(),
                    "gl_FragCoord" | "gl_FrontFacing" | "gl_PointCoord"
                );
            if p.builtin && !counted_builtin {
                continue;
            }
            let flat = p.interpolation == Some(crate::tree::Interpolation::Flat);
            self.flatten(p.ty, flat, u32::try_from(i).unwrap_or(u32::MAX), &mut items);
        }
        // `MAX_VARYING_VECTORS` is the lower of the two renderers (ADR 0060
        // section 6): SwiftShader fails the 32nd row that llvmpipe accepts.
        let rows = ((components / 4).min(self.limits.max_varying_vectors)) as usize;
        self.pack_or_fail(&mut items, rows, what)
    }

    /// The statically used uniforms of the stage fit the same grid with
    /// `MAX_*_UNIFORM_VECTORS` rows (WebGL 1 §6.26); samplers are counted
    /// apart.
    fn count_uniforms(&self) -> Result<(), Diagnostic> {
        let rows = if self.stage == Stage::Vertex {
            self.limits.max_vertex_uniform_vectors
        } else {
            self.limits.max_fragment_uniform_vectors
        } as usize;
        let mut items = Vec::new();
        for (i, v) in self.vars.iter().enumerate() {
            let p = &v.public;
            if p.storage == Storage::Uniform && p.used {
                self.flatten(
                    p.ty,
                    false,
                    u32::try_from(i).unwrap_or(u32::MAX),
                    &mut items,
                );
            }
        }
        self.pack_or_fail(&mut items, rows, "uniforms")
    }

    /// The statically used samplers need at most the stage's texture image
    /// units.
    fn count_samplers(&self) -> Result<(), Diagnostic> {
        let limit = if self.stage == Stage::Vertex {
            self.limits.max_vertex_texture_image_units
        } else {
            self.limits.max_texture_image_units
        };
        let mut total = 0u64;
        for v in &self.vars {
            let p = &v.public;
            if p.storage != Storage::Uniform || !p.used || !self.has_sampler(p.ty) {
                continue;
            }
            total = total.saturating_add(self.samplers_in(p.ty));
            if total > u64::from(limit) {
                let message = format!(
                    "the statically used samplers need more than the {limit} texture image units of the stage"
                );
                return Err(error(p.loc, v.offset, p.name.clone(), message));
            }
        }
        Ok(())
    }

    /// The samplers in a value of a type.
    fn samplers_in(&self, t: Type) -> u64 {
        let mut total = 0u64;
        let mut stack = vec![(t, 1u64)];
        while let Some((t, times)) = stack.pop() {
            let times = times.saturating_mul(u64::from(t.array.unwrap_or(1)));
            match t.base {
                Base::Sampler(_) => total = total.saturating_add(times),
                Base::Struct(id) => {
                    if let Some(s) = self.struct_info(id) {
                        stack.extend(s.members.iter().map(|m| (m.1, times)));
                    }
                }
                _ => {}
            }
        }
        total
    }

    /// The items of a variable: structs are flattened (GLSL §11), the
    /// elements of an array of structs multiply the members' sizes.
    fn flatten(&self, t: Type, flat: bool, var: u32, out: &mut Vec<Item>) {
        let mut stack = vec![(t, 1u64)];
        while let Some((t, times)) = stack.pop() {
            let size = times.saturating_mul(u64::from(t.array.unwrap_or(1)));
            match t.base {
                Base::Struct(id) if id == crate::types::BUILTIN_DEPTH_RANGE => {
                    for _ in 0..3 {
                        out.push(item(1, 1, size, flat, var));
                    }
                }
                Base::Struct(id) => {
                    if let Some(s) = self.struct_info(id) {
                        stack.extend(s.members.iter().map(|m| (m.1, size)));
                    }
                }
                Base::Num { cols, rows, .. } => out.push(item(cols, rows, size, flat, var)),
                Base::Sampler(_) | Base::Void => {}
            }
        }
    }

    /// Packs the items; an error at the variable of the first item that
    /// does not fit.
    fn pack_or_fail(&self, items: &mut [Item], rows: usize, what: &str) -> Result<(), Diagnostic> {
        if let Err(var) = pack(items, rows) {
            let v = &self.vars[var as usize];
            let message = format!(
                "the statically used {what} do not fit in {rows} vectors (GLSL ES 3.00 §11)"
            );
            return Err(error(
                v.public.loc,
                v.offset,
                v.public.name.clone(),
                message,
            ));
        }
        Ok(())
    }
}

/// The item of a numeric type of `cols` columns and `rows` rows (§11: a
/// non-square matrix takes the space of the square one of its larger
/// side; a mat2 takes two whole rows).
fn item(cols: u8, rows: u8, size: u64, flat: bool, var: u32) -> Item {
    let (class, width, height) = if cols > 1 {
        match cols.max(rows) {
            2 => (1, 4, 2),
            3 => (3, 3, 3),
            _ => (0, 4, 4),
        }
    } else {
        match rows {
            4 => (2, 4, 1),
            3 => (4, 3, 1),
            2 => (5, 2, 1),
            _ => (6, 1, 1),
        }
    };
    Item {
        class,
        width,
        height,
        size: usize::try_from(size).unwrap_or(usize::MAX),
        flat,
        var,
    }
}

/// The packing algorithm of GLSL ES 3.00 chapter 11 on a grid of `rows`
/// rows of 4 columns. `Err` holds the variable of the first item that does
/// not fit.
pub(crate) fn pack(items: &mut [Item], rows: usize) -> Result<(), u32> {
    // Order: by class, flat before smooth, larger arrays first, then in
    // declaration order (the sort is stable).
    items.sort_by_key(|i| (i.class, !i.flat, std::cmp::Reverse(i.size)));
    let mut grid = Grid {
        used: vec![[false; 4]; rows],
        flat: vec![None; rows],
    };
    let mut next_row = 0usize;
    let mut switched = false;
    for it in items.iter() {
        let h = it.height.saturating_mul(it.size);
        if h > rows {
            return Err(it.var);
        }
        if it.class < 6 {
            if !switched && next_row + h <= rows && grid.fits(next_row, h, 0, it.width, it.flat) {
                grid.put(next_row, h, 0, it.width, it.flat);
                next_row += h;
                continue;
            }
            if it.class != 5 {
                return Err(it.var);
            }
            // vec2 without spare rows: the highest rows and the lowest
            // column where it fits (§11).
            switched = true;
            if next_row + h <= rows && grid.fits(next_row, h, 0, 2, it.flat) {
                grid.put(next_row, h, 0, 2, it.flat);
                next_row += h;
                continue;
            }
            let spot = (0..=rows - h).rev().find_map(|r| {
                [0, 2]
                    .into_iter()
                    .find(|&c| grid.fits(r, h, c, 2, it.flat))
                    .map(|c| (r, c))
            });
            match spot {
                Some((r, c)) => grid.put(r, h, c, 2, it.flat),
                None => return Err(it.var),
            }
            continue;
        }
        // Floats: the column that leaves the least space, at its lowest
        // free rows.
        let mut best: Option<(usize, usize, usize)> = None; // (leftover, column, row)
        for c in 0..4 {
            let free = grid.used.iter().filter(|r| !r[c]).count();
            if free < h {
                continue;
            }
            let Some(r) = (0..=rows - h).find(|&r| grid.fits(r, h, c, 1, it.flat)) else {
                continue;
            };
            let leftover = free - h;
            if best.is_none_or(|b| leftover < b.0) {
                best = Some((leftover, c, r));
            }
        }
        match best {
            Some((_, c, r)) => grid.put(r, h, c, 1, it.flat),
            None => return Err(it.var),
        }
    }
    Ok(())
}

/// The registers of §11.
struct Grid {
    used: Vec<[bool; 4]>,
    /// Whether a row holds flat values (`Some(true)`), smooth ones, or none.
    flat: Vec<Option<bool>>,
}

impl Grid {
    fn fits(&self, row: usize, h: usize, col: usize, w: usize, flat: bool) -> bool {
        (row..row + h).all(|r| {
            self.flat
                .get(r)
                .is_some_and(|f| f.is_none_or(|f| f == flat))
                && (col..col + w).all(|c| self.used.get(r).is_some_and(|x| !x[c]))
        })
    }

    fn put(&mut self, row: usize, h: usize, col: usize, w: usize, flat: bool) {
        for r in row..row + h {
            if let Some(x) = self.used.get_mut(r) {
                for cell in x.iter_mut().skip(col).take(w) {
                    *cell = true;
                }
            }
            if let Some(f) = self.flat.get_mut(r) {
                *f = Some(flat);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(cols: u8, rows: u8, size: u64, var: u32) -> Item {
        item(cols, rows, size, false, var)
    }

    /// The example of GLSL ES 3.00 chapter 11 fits a 16-row grid.
    #[test]
    fn the_example_of_chapter_11() {
        let mut items = vec![
            it(1, 4, 1, 0), // vec4 a
            it(3, 3, 1, 1), // mat3 b
            it(2, 3, 1, 2), // mat2x3 c
            it(1, 2, 6, 3), // vec2 d[6]
            it(1, 2, 4, 4), // vec2 e[4]
            it(1, 2, 1, 5), // vec2 f
            it(1, 1, 3, 6), // float g[3]
            it(1, 1, 2, 7), // float h[2]
            it(1, 1, 1, 8), // float i
        ];
        assert_eq!(pack(&mut items, 16), Ok(()));
        // With a mat4 more, the vec2 array d no longer fits.
        let mut more = items.clone();
        more.push(it(4, 4, 1, 9));
        assert_eq!(pack(&mut more, 16), Err(3));
    }

    #[test]
    fn limits_of_the_grid() {
        // float[16] takes one column; float[17] never fits.
        assert_eq!(pack(&mut [it(1, 1, 16, 0)], 16), Ok(()));
        assert_eq!(pack(&mut [it(1, 1, 17, 0)], 16), Err(0));
        // 16 vec4 fit, a 17th does not.
        let mut v: Vec<Item> = (0..17).map(|i| it(1, 4, 1, i)).collect();
        assert_eq!(pack(&mut v, 16), Err(16));
        // 64 floats fit in 16 rows of 4 columns.
        let mut f: Vec<Item> = (0..64).map(|i| it(1, 1, 1, i)).collect();
        assert_eq!(pack(&mut f, 16), Ok(()));
        f.push(it(1, 1, 1, 64));
        assert!(pack(&mut f, 16).is_err());
        // mat4[4] fills the grid.
        assert_eq!(pack(&mut [it(4, 4, 4, 0)], 16), Ok(()));
        assert!(pack(&mut [it(4, 4, 4, 0), it(1, 1, 1, 1)], 16).is_err());
    }

    #[test]
    fn flat_and_smooth_rows_do_not_mix() {
        // A flat vec3 and a smooth float: the float cannot use the row of
        // the vec3, so 2 rows are needed.
        let flat = Item {
            flat: true,
            ..it(1, 3, 1, 0)
        };
        assert_eq!(pack(&mut [flat, it(1, 1, 1, 1)], 2), Ok(()));
        assert!(pack(&mut [flat, it(1, 1, 1, 1)], 1).is_err());
    }
}
