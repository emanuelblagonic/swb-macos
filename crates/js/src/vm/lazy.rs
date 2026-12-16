//! The first call of a function whose code was not made with its script
//! (ADR 0054 section 3): the compile of its stub, the body in the stub and
//! in the closure.

use std::rc::Rc;

use crate::bytecode::{CodeObject, Constant, FunctionCode};
use crate::compiler::CompileError;
use crate::heap::{Gc, Generic};
use crate::object::ObjectKind;
use crate::runtime::Runtime;
use crate::vm::{VmError, VmResult};

impl Runtime {
    /// The code to run for a closure of `compiled` (whose code object is
    /// `code`): the code itself, or the body of a stub, compiled now if
    /// this is its first call. The closure `function` takes the body, so
    /// that its next call finds it at once.
    #[cold]
    #[inline(never)]
    pub(crate) fn code_to_run(
        &mut self,
        function: Gc<crate::object::Object>,
        code: Gc<Generic>,
        compiled: &Rc<FunctionCode>,
    ) -> VmResult<Rc<FunctionCode>> {
        let lazy = compiled
            .lazy
            .as_ref()
            .ok_or(VmError::invariant("a stub without its part"))?;
        let body = match lazy.body.get() {
            Some(body) => Rc::clone(body),
            None => self.compile_stub_and_store(code, compiled)?,
        };
        if let ObjectKind::Function(closure) = &mut self.heap.object_mut(function)?.kind {
            closure.compiled = Rc::clone(&body);
        }
        Ok(body)
    }

    /// Compiles a stub and stores the body in it. The compile runs no
    /// script code and does not collect (ADR 0054 section 3); the new
    /// code objects of its nested functions are reachable through the
    /// stub's code object before this returns.
    fn compile_stub_and_store(
        &mut self,
        code: Gc<Generic>,
        stub: &Rc<FunctionCode>,
    ) -> VmResult<Rc<FunctionCode>> {
        let imports = self.vm.modules.has_hooks();
        let body =
            crate::compiler::lazy::compile_stub(&mut self.heap, stub, &mut self.budget, imports)
                .map_err(|error| match error {
                    CompileError::Script { kind, message, .. } => VmError::Raise { kind, message },
                    CompileError::Heap(error) => error.into(),
                })?;
        let lazy = stub
            .lazy
            .as_ref()
            .ok_or(VmError::invariant("a stub without its part"))?;
        // Nothing collects between the compile and the store below: the
        // steps in between only set fields and count work. They run first,
        // so that a failure (the time limit) leaves the stub without a
        // body, not with a body whose nested code objects lack their
        // referrer.
        // `[[ScriptOrModule]]` of the nested functions: the stub's.
        let referrer = self.heap.generic::<CodeObject>(code)?.referrer.get();
        for constant in &body.constants {
            if let Constant::Function(child, _) = constant {
                self.set_script_or_module(*child, referrer)?;
            }
        }
        let (start, end) = stub.span;
        self.charge_units(end.saturating_sub(start) as usize)?;
        if lazy.body.set(Rc::clone(&body)).is_err() {
            return Err(VmError::invariant("a stub compiled twice"));
        }
        // The body's bytes count in the stub's code object from now on.
        self.heap
            .charge(size_of::<FunctionCode>() + body.heap_size());
        Ok(body)
    }
}
