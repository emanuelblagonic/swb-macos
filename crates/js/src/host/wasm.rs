//! What the host's WebAssembly JavaScript API (ADR 0170) needs from the
//! engine: `ArrayBuffer` objects whose bytes belong to a memory of the host,
//! native functions with values of their own (exported functions), classes of
//! errors (`WebAssembly.CompileError`), and the conversions of 32-bit and
//! 64-bit integers.
//!
//! The bytes of a memory are one Rust vector. It is either in the store of
//! the host, while WebAssembly code runs, or in the `ArrayBuffer`, while
//! scripts run ([`Runtime::take_memory_bytes`],
//! [`Runtime::put_memory_bytes`]). So both sides see each write of the other
//! at once, and nothing is copied. The buffer keeps the object of the memory
//! alive, and the host counts the bytes (the heap does not).

use crate::heap::Gc;
use crate::host::{ClassId, Interface};
use crate::object::{Object, ObjectKind};
use crate::runtime::Runtime;
use crate::string::PropertyKey;
use crate::value::Value;
use crate::vm::{Intrinsic, NativeFn, VmError, VmResult};

impl Runtime {
    // --- Memories ---

    /// A new `ArrayBuffer` in `realm` with bytes that belong to `owner`, an
    /// object of the host, which it keeps alive. A script cannot detach,
    /// transfer or resize it.
    pub fn create_memory_buffer(
        &mut self,
        realm: u32,
        bytes: Vec<u8>,
        owner: Gc<Object>,
    ) -> VmResult<Gc<Object>> {
        let proto = self.intrinsic(realm, Intrinsic::ArrayBufferPrototype)?;
        let buffer = self
            .heap
            .new_owned_array_buffer(Some(proto), bytes, owner)?;
        Ok(self.keep(buffer))
    }

    /// Takes the bytes out of a buffer of [`Runtime::create_memory_buffer`].
    /// Until [`Runtime::put_memory_bytes`] the buffer reads as detached: no
    /// script may run. `None` if they are not in it.
    pub fn take_memory_bytes(&mut self, buffer: Gc<Object>) -> VmResult<Option<Vec<u8>>> {
        let data = self.heap.array_buffer_mut(buffer)?;
        if data.owner().is_none() {
            return Ok(None);
        }
        Ok(data.take_bytes())
    }

    /// Gives a buffer its bytes back.
    pub fn put_memory_bytes(&mut self, buffer: Gc<Object>, bytes: Vec<u8>) -> VmResult<()> {
        let data = self.heap.array_buffer_mut(buffer)?;
        if data.owner().is_some() {
            data.put_bytes(bytes);
        }
        Ok(())
    }

    /// Detaches a buffer of a memory, which grew: it no longer belongs to
    /// the memory.
    pub fn detach_memory_buffer(&mut self, buffer: Gc<Object>) -> VmResult<()> {
        self.heap.array_buffer_mut(buffer)?.forget_owner();
        Ok(())
    }

    // --- Functions ---

    /// A native function of `realm` that is no constructor and carries
    /// `slot`, which [`Runtime::function_slot`] reads (the function finds
    /// itself in [`crate::NativeCall::callee`]). Recorded in the current
    /// handle scope.
    pub fn new_function_with_slot(
        &mut self,
        realm: u32,
        name: &str,
        length: u32,
        func: NativeFn,
        slot: Value,
    ) -> VmResult<Gc<Object>> {
        let function = self.new_builtin(realm, name, length, func, false)?;
        self.set_native_slots(function, Box::new([slot]))?;
        Ok(function)
    }

    /// The first value that a native function carries.
    #[inline]
    pub fn function_slot(&self, function: Gc<Object>) -> Option<Value> {
        match &self.heap.object(function).ok()?.kind {
            ObjectKind::Native(native) => native.slots.first().copied(),
            _ => None,
        }
    }

    // --- Interfaces ---

    /// Replaces the interface object of `class` in `realm` by a function of
    /// the host that checks its call itself.
    pub fn replace_interface_object(
        &mut self,
        realm: u32,
        class: ClassId,
        object: Gc<Object>,
    ) -> VmResult<()> {
        let prototype = self
            .interface(realm, class)
            .ok_or(VmError::invariant("no interface to replace"))?
            .prototype;
        self.set_interface(realm, class, Interface { object, prototype })
    }

    // --- Errors ---

    /// Makes the constructor and the prototype of a class of errors that
    /// inherits from `Error`, as the native errors do (ECMA-262 §20.5.6), and
    /// keeps both as the interface of `class` in the realm. The name is that
    /// of the class; the errors are no host objects.
    pub fn define_error_class(&mut self, realm: u32, class: ClassId) -> VmResult<Interface> {
        let name = self.vm.host.class(class.index())?.name.to_string();
        self.scoped(|rt| {
            let interface = crate::builtins::error_class(rt, realm, &name)?;
            rt.set_interface(realm, class, interface)?;
            Ok(interface)
        })
    }

    /// A new error with `message` and the stack of the running frames whose
    /// prototype is `prototype` ([`Runtime::define_error_class`]).
    pub fn new_error_with_prototype(
        &mut self,
        prototype: Gc<Object>,
        message: &str,
    ) -> VmResult<Gc<Object>> {
        let error = self.scoped(|rt| {
            let error = rt
                .heap
                .new_object_with_kind(Some(prototype), ObjectKind::Error(None))?;
            rt.heap.record(error);
            rt.install_stack(error, None)?;
            let text = rt.string_value(message)?;
            let key = PropertyKey::String(rt.vm.atoms.message);
            rt.define(error, key, text, true, false, true)?;
            Ok(error)
        })?;
        Ok(self.keep(error))
    }

    /// The value that a handler of `error` gets: the thrown value, or the
    /// error object that the engine makes now. An end of the script (a
    /// termination) stays an error. The value is not recorded.
    pub fn value_of_error(&mut self, error: VmError) -> VmResult<Value> {
        self.thrown_value(error)
    }

    /// The `TypeError` for a value that is no iterable.
    pub fn not_iterable_error(&self, value: Value) -> VmError {
        self.not_iterable(value)
    }

    // --- Time ---

    /// Counts work that took as long as `steps` steps of a script, and looks
    /// at the time limit when the countdown is used up (in the work meter of a
    /// virtual clock the steps count as those of a script).
    pub fn charge_steps(&mut self, steps: usize) -> VmResult<()> {
        self.charge(steps)
    }

    // --- Integers ---

    /// `ToInt32(value)` (ECMA-262 §7.1.6). Can run script code.
    #[inline]
    pub fn int32_of(&mut self, value: Value) -> VmResult<i32> {
        match value {
            Value::Int(int) => Ok(int),
            _ => Ok(crate::vm::convert::to_int32(self.to_number(value)?)),
        }
    }

    /// `ToBigInt64(value)` (ECMA-262 §7.1.15). Can run script code.
    pub fn int64_of(&mut self, value: Value) -> VmResult<i64> {
        self.to_big_int64(value)
    }

    /// The `BigInt` of a 64-bit integer.
    pub fn bigint_from_int64(&mut self, int: i64) -> VmResult<Value> {
        let value = self.bigint_from_i64(int)?;
        Ok(self.keep(Value::BigInt(value)))
    }
}

#[cfg(test)]
mod tests {
    use crate::host::{Attributes, ClassSpec};
    use crate::runtime::{Runtime, RuntimeConfig};
    use crate::value::Value;

    fn text(rt: &mut Runtime, source: &str) -> String {
        let value = rt.eval(source).expect("runs");
        rt.display(value)
    }

    #[test]
    fn the_bytes_of_a_memory_move() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("a runtime");
        let global = rt.global(0).expect("a global object");
        rt.scoped(|rt| {
            let owner = rt.new_plain_object(0)?;
            let buffer = rt.create_memory_buffer(0, vec![0; 16], owner)?;
            rt.define_value(global, "b", buffer.into(), Attributes::HIDDEN)
        })
        .expect("a buffer");
        assert_eq!(
            text(&mut rt, "v = new Uint8Array(b); v[3] = 7; v.length"),
            "16"
        );
        let Value::Object(buffer) = rt.eval("b").expect("runs") else {
            panic!("not an object");
        };
        let mut bytes = rt
            .take_memory_bytes(buffer)
            .expect("works")
            .expect("the bytes");
        assert_eq!(bytes[3], 7);
        bytes[4] = 9;
        rt.put_memory_bytes(buffer, bytes).expect("works");
        rt.collect();
        assert_eq!(text(&mut rt, "v[4] + v.length"), "25");
        for script in ["b.transfer()", "b.transferToFixedLength()", "b.resize(1)"] {
            let source = format!("try {{ {script} }} catch (e) {{ e.name }}");
            assert_eq!(text(&mut rt, &source), "TypeError");
        }
        assert!(
            rt.scoped(|rt| rt.detach_array_buffer(buffer.into()))
                .is_err()
        );
        rt.detach_memory_buffer(buffer).expect("works");
        assert_eq!(text(&mut rt, "b.detached + ' ' + v.length"), "true 0");
        assert!(rt.take_memory_bytes(buffer).expect("works").is_none());
    }

    #[test]
    fn error_classes_inherit_from_error() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("a runtime");
        let global = rt.global(0).expect("a global object");
        rt.scoped(|rt| {
            let class = rt.define_class(ClassSpec::new("LinkError"))?;
            let class = rt.define_error_class(0, class)?;
            rt.define_value(global, "LinkError", class.object.into(), Attributes::HIDDEN)?;
            let error = rt.new_error_with_prototype(class.prototype, "no import")?;
            rt.define_value(global, "e", error.into(), Attributes::HIDDEN)
        })
        .expect("an error class");
        for (source, expected) in [
            (
                "String(e) + (e instanceof LinkError)",
                "LinkError: no importtrue",
            ),
            ("String(LinkError('x', { cause: 4 }).cause)", "4"),
            ("Object.getPrototypeOf(LinkError) === Error", "true"),
            (
                "class A extends LinkError {}; new A('y') instanceof A",
                "true",
            ),
            ("typeof new LinkError().stack", "string"),
            ("LinkError.prototype.name + LinkError.length", "LinkError1"),
        ] {
            assert_eq!(
                text(&mut rt, source).trim_matches('"'),
                expected,
                "{source}"
            );
        }
    }
}
