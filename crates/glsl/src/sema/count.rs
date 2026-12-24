//! The checks that need the whole shader (ADR 0061 section 2): a missing
//! `main`, called functions without a definition, recursion through any
//! chain of calls (GLSL ES 3.00 §6.1.1, §10 S0053) and static use (ADR
//! 0061 section 4). The counting of GLSL ES 3.00 chapter 11 is part of the
//! link (`crate::link`): Chromium counts at link (measured).
//!
//! The call graph is walked with explicit stacks, never by recursion.
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>

use super::{Sema, error};
use crate::Stage;
use crate::diag::{Diagnostic, Location};
use crate::types::Storage;

/// An error without a place that comes after everything in the source.
fn unplaced(message: String) -> Diagnostic {
    let mut d = Diagnostic::unplaced(message);
    d.offset = usize::MAX;
    d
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
        self.essl1_finish()?;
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
        Ok(())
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
        for &(v, e) in &self.global_uses {
            if !self.length_objects.contains(&e)
                && let Some(var) = self.vars.get_mut(v as usize)
            {
                var.public.used = true;
            }
        }
        for (f, &r) in reached.iter().enumerate() {
            if !r {
                continue;
            }
            self.fns[f].public.used = true;
            let uses = std::mem::take(&mut self.fns[f].uses);
            for &(v, e) in &uses {
                if self.length_objects.contains(&e) {
                    continue;
                }
                if let Some(var) = self.vars.get_mut(v as usize) {
                    var.public.used = true;
                }
            }
            self.fns[f].uses = uses;
        }
    }
}
