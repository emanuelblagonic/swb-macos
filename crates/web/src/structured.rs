//! Structured clone (HTML §2.7, "Safe passing of structured data",
//! <https://html.spec.whatwg.org/multipage/structured-data.html>):
//! `structuredClone()`, the state of `history.pushState()` and the data of
//! `popstate` events.
//!
//! [`serialize`] turns a value into a [`Serialized`] record, which owns
//! its data and does not refer to the heap: a table of items (objects,
//! arrays, dates, maps, buffers, errors, ...) that refer to one another by
//! index, which keeps cycles and shared references (the "memory" map of
//! the specification). A history entry keeps the record for as long as
//! the session history lives, also when the entry's document is gone.
//! [`deserialize`] makes new objects in a realm from a record, so one
//! record can be read any number of times.
//!
//! Both walks are iterative: an explicit stack replaces the recursion of
//! `StructuredSerializeInternal`, so a graph that is 100,000 levels deep
//! costs heap, not native stack. The order of the visits is that of the
//! recursive algorithm (a property's value is serialized before the next
//! property is read), so getters run in the order that Chromium's do.
//! Chromium fails a graph deeper than its stack allows (about 4,400 levels,
//! measured); swb fails at [`MAX_DEPTH`] levels with the same
//! `RangeError`.
//!
//! Supported (as Chromium): primitives, the wrapper objects of Boolean,
//! Number, String and `BigInt`, objects (their own enumerable string keys;
//! the prototype becomes `Object.prototype`), arrays (holes and extra
//! properties stay), `Date`, `RegExp` (without `lastIndex`), `Map`, `Set`,
//! `ArrayBuffer` (also resizable), typed arrays and `DataView` (sharing
//! their buffer), errors (name, message, `stack`, `cause`) and
//! `DOMException`, `ImageData`, `Blob` and `File` (their bytes are shared, not
//! copied; measured, case `clone-blob-and-file` of
//! `tools/probes/workers-thread.json`), `WebAssembly.Module` (shared, not
//! copied; not in the state of a history entry) and `ImageBitmap` (its
//! pixels are shared: they never change; one that is not origin-clean does
//! not clone, HTML "`ImageBitmap`", serialization steps). Everything else is a
//! `DataCloneError`. `transfer` moves `ArrayBuffer`s, `MessagePort`s,
//! `ImageBitmap`s and `OffscreenCanvas` objects without a context (ADR 0183
//! section 3).

mod stored;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use swb_js::{
    Gc, GenericData, JsString, Object, Property, PropertyDescriptor, PropertyKey, Runtime, Slots,
    ThrowKind,
};
use swb_js::{Value, VmError};

use crate::bindings::{self as b, Cx, Exception, dom_exception};
use crate::file_api::BlobData;
use crate::generated as g;
use crate::generated::types::StructuredSerializeOptions;
use crate::message_port;

pub(crate) use stored::{KeyAt, MAX_KEY, RecordOps};

/// The deepest nesting of objects that a clone follows.
pub(crate) const MAX_DEPTH: usize = 4096;

/// The most items (objects, strings, ...) that one record holds.
const MAX_ITEMS: usize = 1 << 22;

/// The most bytes of strings and buffers that one record holds.
const MAX_BYTES: usize = 1 << 29;

/// The most bytes that the state of a history entry holds (the history
/// keeps 50 entries).
const MAX_STATE_BYTES: usize = 4 << 20;

/// A value or a reference to an item of the record.
#[derive(Clone, Debug, PartialEq)]
enum Val {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    BigInt { negative: bool, limbs: Vec<u64> },
    String(Vec<u16>),
    Ref(u32),
}

/// A property key.
#[derive(Clone, Debug, PartialEq)]
enum Key {
    Index(u32),
    Name(Vec<u16>),
}

/// An object of the record.
#[derive(Clone, Debug, PartialEq)]
enum Item {
    /// An ordinary object with its own enumerable string keys.
    Object(Vec<(Key, Val)>),
    /// An array: `length` and the own enumerable properties (the
    /// elements that exist, and extra keys).
    Array {
        length: u32,
        props: Vec<(Key, Val)>,
    },
    Date(f64),
    RegExp {
        source: Vec<u16>,
        flags: String,
    },
    Map(Vec<(Val, Val)>),
    Set(Vec<Val>),
    Buffer {
        bytes: Vec<u8>,
        max_byte_length: Option<usize>,
    },
    View {
        element: Option<&'static str>,
        buffer: u32,
        byte_offset: usize,
        byte_length: Option<usize>,
    },
    Error {
        kind: ErrorKind,
        message: Option<Vec<u16>>,
        stack: Option<Vec<u16>>,
        cause: Option<Val>,
    },
    /// A Boolean, Number, String or `BigInt` object: its primitive.
    Wrapper(Val),
    DomException {
        name: String,
        message: String,
    },
    /// A `MessagePort` that the transfer list holds: its index in
    /// [`Serialized::ports`].
    Port(u32),
    /// An `ImageData`: a copy of its pixels (the clone's `data` is a new
    /// array, as in Chromium; measured, probe case `image-data`).
    ImageData {
        width: u32,
        height: u32,
        display_p3: bool,
        bytes: Vec<u8>,
    },
    /// A `Blob` or a `File`.
    Blob(Box<BlobData>),
    /// A `WebAssembly.Module` (WebAssembly Web API, "Serialization").
    Module(SharedModule),
    /// An `ImageBitmap`, cloned or moved.
    Bitmap(SharedBitmap),
    /// An `OffscreenCanvas` of the transfer list.
    Offscreen(MovingCanvas),
}

/// An `OffscreenCanvas` on its way; equal to itself only.
#[derive(Clone, Debug)]
struct MovingCanvas(crate::canvas_offscreen::Moving);

impl PartialEq for MovingCanvas {
    fn eq(&self, other: &MovingCanvas) -> bool {
        self.0.same(&other.0)
    }
}

/// The pixels of an `ImageBitmap`, which never change; equal to itself only.
#[derive(Clone)]
struct SharedBitmap(crate::canvas_bitmap::Shared);

impl PartialEq for SharedBitmap {
    fn eq(&self, other: &SharedBitmap) -> bool {
        Arc::ptr_eq(&self.0.pixels, &other.0.pixels)
    }
}

impl std::fmt::Debug for SharedBitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImageBitmap({} bytes)", self.0.byte_len())
    }
}

/// A module of WebAssembly, which is immutable; equal to itself only.
#[derive(Clone)]
struct SharedModule(Arc<swb_wasm::Module>);

impl PartialEq for SharedModule {
    fn eq(&self, other: &SharedModule) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for SharedModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "module of {} bytes", self.0.bytes().len())
    }
}

/// The error constructors whose prototype a cloned error gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ErrorKind {
    Error,
    Eval,
    Range,
    Reference,
    Syntax,
    Type,
    Uri,
}

impl ErrorKind {
    /// HTML "`StructuredSerializeInternal`", the errors: the name of a
    /// standard error constructor, else `Error`.
    fn of_name(name: &[u16]) -> ErrorKind {
        let text = String::from_utf16_lossy(name);
        match text.as_str() {
            "EvalError" => ErrorKind::Eval,
            "RangeError" => ErrorKind::Range,
            "ReferenceError" => ErrorKind::Reference,
            "SyntaxError" => ErrorKind::Syntax,
            "TypeError" => ErrorKind::Type,
            "URIError" => ErrorKind::Uri,
            _ => ErrorKind::Error,
        }
    }

    fn throw_kind(self) -> ThrowKind {
        match self {
            ErrorKind::Error => ThrowKind::Error,
            ErrorKind::Eval => ThrowKind::EvalError,
            ErrorKind::Range => ThrowKind::RangeError,
            ErrorKind::Reference => ThrowKind::ReferenceError,
            ErrorKind::Syntax => ThrowKind::SyntaxError,
            ErrorKind::Type => ThrowKind::TypeError,
            ErrorKind::Uri => ThrowKind::UriError,
        }
    }
}

/// The serialization of a value (HTML "serialization record" with its
/// memory): independent of any heap.
#[derive(Clone, Debug, PartialEq)]
pub struct Serialized {
    items: Vec<Item>,
    root: Val,
    /// The bytes of strings and buffers that the items hold.
    bytes: usize,
    /// The properties and entries of the items.
    slots: usize,
    /// The ids of the `MessagePort`s of the transfer list, in its order
    /// (HTML "transferred ports"; `message_port.rs`). The record owns them
    /// until a realm adopts them.
    ports: Vec<u64>,
}

impl Serialized {
    /// The record of `null` (the `state` of an entry that has none).
    pub fn null() -> Serialized {
        Serialized {
            items: Vec::new(),
            root: Val::Null,
            bytes: 0,
            slots: 0,
            ports: Vec::new(),
        }
    }

    /// The ids of the ports that the record transfers.
    pub(crate) fn ports(&self) -> &[u64] {
        &self.ports
    }

    /// A realm adopted the ports of the record: it no longer holds them.
    pub(crate) fn forget_ports(&mut self) {
        self.ports.clear();
    }

    /// The record of a number (tests).
    #[cfg(test)]
    pub(crate) fn number(number: u32) -> Serialized {
        Serialized {
            root: Val::Number(f64::from(number)),
            ..Serialized::null()
        }
    }

    /// The number of [`Serialized::number`].
    #[cfg(test)]
    pub(crate) fn as_number(&self) -> Option<u32> {
        match self.root {
            Val::Number(number) => Some(number as u32),
            _ => None,
        }
    }

    /// A record of `null` that carries the ports `ids` (tests).
    #[cfg(test)]
    pub(crate) fn with_ports(mut self, ids: Vec<u64>) -> Serialized {
        self.ports = ids;
        self
    }

    /// An estimate of the bytes that the record holds, without its properties and
    /// entries.
    pub fn byte_size(&self) -> usize {
        self.items.len() * size_of::<Item>() + self.bytes + self.ports.len() * size_of::<u64>()
    }

    /// The bytes that the record holds, as a message that waits counts them.
    pub(crate) fn message_bytes(&self) -> usize {
        self.byte_size()
            .saturating_add(self.slots.saturating_mul(size_of::<(Key, Val)>()))
    }

    /// An estimate of the bytes that the objects of the record take in a heap: its
    /// buffers and strings once, and its structure in the size of objects and properties,
    /// which is about three times the size in the record.
    pub(crate) fn heap_estimate(&self) -> usize {
        let structure = self.message_bytes().saturating_sub(self.bytes);
        self.bytes.saturating_add(structure.saturating_mul(3))
    }
}

// ----- Serialization -----

/// What is left to do for an object that was entered.
enum Frame {
    /// Read the own enumerable properties `keys` of `object` into the
    /// `Object` or `Array` item `item`.
    Props {
        item: u32,
        object: Gc<Object>,
        keys: Vec<PropertyKey>,
        next: usize,
        props: Vec<(Key, Val)>,
    },
    /// Visit the entries of a map (key, value, key, ...).
    Map {
        item: u32,
        entries: Vec<(Value, Value)>,
        next: usize,
        done: Vec<(Val, Val)>,
    },
    /// Visit the values of a set.
    Set {
        item: u32,
        values: Vec<(Value, Value)>,
        next: usize,
        done: Vec<Val>,
    },
}

struct Serializer {
    items: Vec<Item>,
    memory: HashMap<Gc<Object>, u32>,
    stack: Vec<Frame>,
    bytes: usize,
    slots: usize,
    /// The ports of the transfer list: the object and the id.
    ports: Vec<(Gc<Object>, u64)>,
    /// The transfer list.
    transfer: Vec<Gc<Object>>,
}

/// The error of a value that cannot be cloned (HTML step: throw a
/// `DataCloneError`), worded as Chromium words it.
fn not_cloneable(rt: &Runtime, value: Value) -> Exception {
    // A stream is transferable (not in swb, ADR 0058 section 1): Chromium
    // says that it was not transferred (measured, cases `errors` of
    // `tools/probes/streams-readable.json` and `streams-writable.json`).
    for (class, name) in [
        (g::READABLE_STREAM, "ReadableStream"),
        (g::WRITABLE_STREAM, "WritableStream"),
        (g::TRANSFORM_STREAM, "TransformStream"),
    ] {
        if rt.implements(value, class) {
            return Exception::dom(
                "DataCloneError",
                format!("A {name} could not be cloned because it was not transferred."),
            );
        }
    }
    if rt.implements(value, g::OFFSCREEN_CANVAS) {
        return Exception::dom(
            "DataCloneError",
            "An OffscreenCanvas could not be cloned because it was not transferred.",
        );
    }
    let text = match value {
        Value::Object(object) if crate::window_proxy::is_cross_origin_location(rt, object) => {
            "Location object".to_owned()
        }
        Value::Object(object) => match platform_text(rt, object) {
            Some(text) => text,
            None => rt.uncloneable_text(value),
        },
        _ => rt.display(value),
    };
    Exception::dom("DataCloneError", format!("{text} could not be cloned."))
}

/// `HTMLBodyElement object` for a platform object, `#<Window>` or
/// `#<DedicatedWorkerGlobalScope>` for the global object; `None` for other
/// objects.
fn platform_text(rt: &Runtime, object: Gc<Object>) -> Option<String> {
    let (class, _) = rt.host_object(object.into())?;
    let name = rt.class_name(class)?;
    if class == g::WINDOW || class == g::DEDICATED_WORKER_GLOBAL_SCOPE {
        return Some(format!("#<{name}>"));
    }
    if crate::wasm::is_class(rt, class) {
        return Some(format!("#<{name}>"));
    }
    Some(format!("{name} object"))
}

fn range_error() -> Exception {
    Exception::range_error("Maximum call stack size exceeded")
}

fn too_large() -> Exception {
    Exception::range_error("The value is too large to clone.")
}

impl Serializer {
    fn add_bytes(&mut self, n: usize) -> b::Result<()> {
        self.bytes = self.bytes.saturating_add(n);
        if self.bytes > MAX_BYTES {
            return Err(too_large());
        }
        Ok(())
    }

    /// The code units of a string, counted against the byte limit before
    /// they are copied.
    fn units_of(&mut self, rt: &mut Runtime, s: Gc<JsString>) -> b::Result<Vec<u16>> {
        self.add_bytes(rt.string_unit_count(s)?.saturating_mul(2))?;
        Ok(rt.string_units(s)?)
    }

    /// The `Val` of a value: a primitive at once, an object as a
    /// reference to its item, which is made (and its frame pushed) at the
    /// first visit.
    fn visit(&mut self, rt: &mut Runtime, value: Value) -> b::Result<Val> {
        Ok(match value {
            Value::Undefined | Value::Empty => Val::Undefined,
            Value::Null => Val::Null,
            Value::Bool(b) => Val::Bool(b),
            Value::Int(i) => Val::Number(f64::from(i)),
            Value::Double(d) => Val::Number(d),
            Value::String(s) => Val::String(self.units_of(rt, s)?),
            Value::BigInt(n) => {
                let (negative, limbs) = rt.bigint_parts(n)?;
                self.add_bytes(limbs.len() * 8)?;
                Val::BigInt { negative, limbs }
            }
            Value::Symbol(_) | Value::Cell(_) | Value::Lazy(_) => {
                return Err(not_cloneable(rt, value));
            }
            Value::Object(object) => {
                if let Some(&index) = self.memory.get(&object) {
                    return Ok(Val::Ref(index));
                }
                self.enter(rt, object)?
            }
        })
    }

    /// Makes the item of an object that was not seen and pushes the work
    /// for its contents. The object gets its index first, so that a cycle
    /// through its contents finds it.
    fn enter(&mut self, rt: &mut Runtime, object: Gc<Object>) -> b::Result<Val> {
        if self.items.len() >= MAX_ITEMS {
            return Err(too_large());
        }
        if self.stack.len() >= MAX_DEPTH {
            return Err(range_error());
        }
        let value = Value::Object(object);
        let index = self.items.len() as u32;
        self.items.push(Item::Date(0.0));
        self.memory.insert(object, index);
        let item = match rt.host_object(value) {
            Some(_) => self.host_item(rt, object)?,
            None => self.plain_item(rt, object, index)?,
        };
        if let Some(slot) = self.items.get_mut(index as usize) {
            *slot = item;
        }
        Ok(Val::Ref(index))
    }

    /// The item of an object that is not a platform object.
    fn plain_item(&mut self, rt: &mut Runtime, object: Gc<Object>, index: u32) -> b::Result<Item> {
        let value = Value::Object(object);
        Ok(match rt.slots_of(object)? {
            Slots::Ordinary => {
                let keys = rt.own_keys_of(object)?;
                self.push_props(index, object, keys);
                Item::Object(Vec::new())
            }
            Slots::Array { length } => {
                let keys = rt.own_keys_of(object)?;
                self.push_props(index, object, keys);
                Item::Array {
                    length,
                    props: Vec::new(),
                }
            }
            Slots::Date(t) => Item::Date(t),
            Slots::RegExp { source, flags } => {
                self.add_bytes(source.len() * 2)?;
                Item::RegExp { source, flags }
            }
            Slots::Map => {
                let entries = rt.collection_entries(object)?;
                self.stack.push(Frame::Map {
                    item: index,
                    entries,
                    next: 0,
                    done: Vec::new(),
                });
                Item::Map(Vec::new())
            }
            Slots::Set => {
                let values = rt.collection_entries(object)?;
                self.stack.push(Frame::Set {
                    item: index,
                    values,
                    next: 0,
                    done: Vec::new(),
                });
                Item::Set(Vec::new())
            }
            Slots::ArrayBuffer { detached: true, .. } => return Err(detached()),
            Slots::ArrayBuffer {
                max_byte_length,
                byte_length,
                ..
            } => {
                self.add_bytes(byte_length)?;
                Item::Buffer {
                    bytes: rt.buffer_bytes(object)?,
                    max_byte_length,
                }
            }
            Slots::View {
                element,
                buffer,
                byte_offset,
                byte_length,
            } => match self.visit(rt, Value::Object(buffer))? {
                Val::Ref(buffer) => Item::View {
                    element,
                    buffer,
                    byte_offset,
                    byte_length,
                },
                _ => return Err(not_cloneable(rt, value)),
            },
            Slots::Error => self.error_item(rt, object)?,
            Slots::Primitive(Value::Symbol(_)) | Slots::Function | Slots::Other => {
                return Err(not_cloneable(rt, value));
            }
            Slots::Primitive(primitive) => Item::Wrapper(self.visit(rt, primitive)?),
        })
    }

    fn push_props(&mut self, item: u32, object: Gc<Object>, keys: Vec<PropertyKey>) {
        self.stack.push(Frame::Props {
            item,
            object,
            keys,
            next: 0,
            props: Vec::new(),
        });
    }

    /// The item of a platform object: a `DOMException` clones, a
    /// `MessagePort` of the transfer list transfers (HTML
    /// `StructuredSerializeInternal`), the other platform objects do not.
    fn host_item(&mut self, rt: &mut Runtime, object: Gc<Object>) -> b::Result<Item> {
        let value = Value::Object(object);
        if let Some(pixels) = crate::image_data::pixels_of(rt, object)? {
            if pixels.bytes.is_empty() {
                return Err(detached());
            }
            self.add_bytes(pixels.bytes.len())?;
            return Ok(Item::ImageData {
                width: pixels.width,
                height: pixels.height,
                display_p3: pixels.display_p3,
                bytes: pixels.bytes,
            });
        }
        if let Some(blob) = crate::file_api::blob_of(rt, value) {
            let blob = Box::new(blob.clone());
            // What the record keeps alive.
            self.add_bytes(blob.heap_size())?;
            return Ok(Item::Blob(blob));
        }
        if let Some(module) = crate::wasm::module_of(rt, value) {
            // What the record keeps alive.
            self.add_bytes(module.bytes().len())?;
            return Ok(Item::Module(SharedModule(module)));
        }
        if let Some(bitmap) = crate::canvas_bitmap::held_of(rt, value) {
            return self.bitmap_item(bitmap, self.transfer.contains(&object));
        }
        if let Some(canvas) = crate::canvas_offscreen::transfer_state(rt, value) {
            return Self::offscreen_item(canvas, self.transfer.contains(&object));
        }
        if rt.implements(value, g::MESSAGE_PORT) {
            return match self.ports.iter().position(|(port, _)| *port == object) {
                Some(index) => Ok(Item::Port(index as u32)),
                None => Err(Exception::dom(
                    "DataCloneError",
                    "A MessagePort could not be cloned because it was not transferred.",
                )),
            };
        }
        if !rt.implements(value, g::DOM_EXCEPTION) {
            return Err(not_cloneable(rt, value));
        }
        let Some((_, swb_js::HostData::Generic(generic))) = rt.host_object(value) else {
            return Err(not_cloneable(rt, value));
        };
        let data = rt
            .heap()
            .generic::<dom_exception::DomExceptionData>(generic)
            .map_err(|_| not_cloneable(rt, value))?;
        Ok(Item::DomException {
            name: data.name.clone(),
            message: data.message.clone(),
        })
    }

    /// The item of an `ImageBitmap` (HTML "`ImageBitmap`", serialization and
    /// transfer steps). `moved`: the transfer list has it. The messages are those of Chrome 159 (measured, case
    /// `bitmap-messages` of `tools/probes/webgl-complete.json`).
    fn bitmap_item(&mut self, bitmap: crate::canvas_bitmap::Held, moved: bool) -> b::Result<Item> {
        let crate::canvas_bitmap::Held::Pixels(bitmap) = bitmap else {
            return Err(Exception::dom(
                "DataCloneError",
                "An ImageBitmap is detached and could not be cloned.",
            ));
        };
        if !bitmap.origin_clean {
            let how = if moved { "transferred" } else { "cloned" };
            return Err(Exception::dom(
                "DataCloneError",
                format!("Non-origin-clean ImageBitmap cannot be {how}."),
            ));
        }
        // What the record keeps alive.
        self.add_bytes(bitmap.byte_len())?;
        Ok(Item::Bitmap(SharedBitmap(bitmap)))
    }

    /// The item of an `OffscreenCanvas` (HTML "the `OffscreenCanvas`
    /// interface", transfer steps): it moves, it does not clone, and not
    /// with a context. `moved`: the transfer list has it. The messages are
    /// those of Chrome 159 (measured, case `offscreen-transfer`).
    fn offscreen_item(
        canvas: crate::canvas_offscreen::TransferState,
        moved: bool,
    ) -> b::Result<Item> {
        use crate::canvas_offscreen::TransferState;
        let error = |name, why: &str| {
            Err(Exception::dom(
                name,
                format!("An OffscreenCanvas could not be {why}."),
            ))
        };
        if !moved {
            return error("DataCloneError", "cloned because it was not transferred");
        }
        match canvas {
            TransferState::Detached => {
                error("DataCloneError", "transferred because it was detached")
            }
            TransferState::HasContext => error(
                "InvalidStateError",
                "transferred because it had a rendering context",
            ),
            TransferState::Free(moving) => Ok(Item::Offscreen(MovingCanvas(moving))),
        }
    }

    /// The item of an error object: `name` is read with `Get`, `message`
    /// and `cause` from own data properties, `stack` with `Get` (as
    /// Chromium; measured in `tools/probes/web-structured-clone.json`).
    fn error_item(&mut self, rt: &mut Runtime, object: Gc<Object>) -> b::Result<Item> {
        let value = Value::Object(object);
        let name_key = rt.key_from_str("name")?;
        let kind = match rt.get_key(value, name_key)? {
            Value::String(s) => ErrorKind::of_name(&self.units_of(rt, s)?),
            _ => ErrorKind::Error,
        };
        let message_key = rt.key_from_str("message")?;
        let message = match rt.own_property_of(object, message_key)? {
            Some(Property::Data { value, .. }) => Some(self.text_of(rt, value)?),
            _ => None,
        };
        let stack_key = rt.key_from_str("stack")?;
        let stack = match rt.get_key(value, stack_key)? {
            Value::String(s) => Some(self.units_of(rt, s)?),
            _ => None,
        };
        let cause_key = rt.key_from_str("cause")?;
        let cause = match rt.own_property_of(object, cause_key)? {
            Some(Property::Data { value, .. }) => Some(self.visit(rt, value)?),
            _ => None,
        };
        Ok(Item::Error {
            kind,
            message,
            stack,
            cause,
        })
    }

    /// The text of a `message` value.
    fn text_of(&mut self, rt: &mut Runtime, value: Value) -> b::Result<Vec<u16>> {
        match value {
            Value::String(s) => self.units_of(rt, s),
            other => {
                let units: Vec<u16> = rt.to_rust_string(other)?.encode_utf16().collect();
                self.add_bytes(units.len() * 2)?;
                Ok(units)
            }
        }
    }

    /// Runs the stack until it is empty.
    fn run(&mut self, rt: &mut Runtime) -> b::Result<()> {
        let mut steps = 0_u32;
        while !self.stack.is_empty() {
            self.step(rt)?;
            // The time limit of the task also holds in this loop.
            steps = steps.wrapping_add(1);
            if steps.is_multiple_of(256) {
                rt.check_time()?;
            }
        }
        Ok(())
    }

    /// One step of the top frame: the next property, entry or value.
    fn step(&mut self, rt: &mut Runtime) -> b::Result<()> {
        let top = self.stack.len() - 1;
        // Take the work of the frame out, so that `visit` can push.
        match &mut self.stack[top] {
            Frame::Props {
                object, keys, next, ..
            } => {
                let (object, key) = (*object, keys.get(*next).copied());
                *next += 1;
                let Some(key) = key else {
                    {
                        self.finish();
                        return Ok(());
                    }
                };
                if matches!(key, PropertyKey::Symbol(_)) {
                    return Ok(());
                }
                let value = match rt.own_property_of(object, key)? {
                    Some(Property::Data {
                        value,
                        enumerable: true,
                        ..
                    }) => value,
                    Some(Property::Accessor {
                        enumerable: true, ..
                    }) => rt.get_key(Value::Object(object), key)?,
                    _ => return Ok(()),
                };
                let name = self.key_of(rt, key)?;
                let val = self.visit(rt, value)?;
                // The frame is no longer the top if `visit` pushed one: it
                // is at `top`.
                if let Frame::Props { props, .. } = &mut self.stack[top] {
                    props.push((name, val));
                }
            }
            Frame::Map { entries, next, .. } => {
                let entry = entries.get(*next / 2).copied();
                let is_key = *next % 2 == 0;
                *next += 1;
                let Some((key, value)) = entry else {
                    {
                        self.finish();
                        return Ok(());
                    }
                };
                let val = self.visit(rt, if is_key { key } else { value })?;
                if let Frame::Map { done, .. } = &mut self.stack[top] {
                    if is_key {
                        done.push((val, Val::Undefined));
                    } else if let Some(last) = done.last_mut() {
                        last.1 = val;
                    }
                }
            }
            Frame::Set { values, next, .. } => {
                let entry = values.get(*next).copied();
                *next += 1;
                let Some((key, _)) = entry else {
                    {
                        self.finish();
                        return Ok(());
                    }
                };
                let val = self.visit(rt, key)?;
                if let Frame::Set { done, .. } = &mut self.stack[top] {
                    done.push(val);
                }
            }
        }
        Ok(())
    }

    /// The top frame has no more work: stores its result in its item.
    fn finish(&mut self) {
        match self.stack.pop() {
            Some(Frame::Props { item, props, .. }) => {
                self.slots += props.len();
                if let Some(Item::Object(slot) | Item::Array { props: slot, .. }) =
                    self.items.get_mut(item as usize)
                {
                    *slot = props;
                }
            }
            Some(Frame::Map { item, done, .. }) => {
                self.slots += done.len();
                if let Some(slot) = self.items.get_mut(item as usize) {
                    *slot = Item::Map(done);
                }
            }
            Some(Frame::Set { item, done, .. }) => {
                self.slots += done.len();
                if let Some(slot) = self.items.get_mut(item as usize) {
                    *slot = Item::Set(done);
                }
            }
            None => {}
        }
    }

    fn key_of(&mut self, rt: &mut Runtime, key: PropertyKey) -> b::Result<Key> {
        Ok(match key {
            PropertyKey::Index(i) => Key::Index(i),
            PropertyKey::String(s) => Key::Name(self.units_of(rt, s)?),
            PropertyKey::Symbol(_) => Key::Name(Vec::new()),
        })
    }
}

fn detached() -> Exception {
    Exception::dom(
        "DataCloneError",
        "An ArrayBuffer is detached and could not be cloned.",
    )
}

/// `StructuredSerialize` (HTML §2.7.2): the record of `value`. The
/// buffers of `transfer` clone like the other buffers (the caller detaches
/// them afterwards); the `MessagePort`s of `transfer` become items that
/// refer to the record's list of ports.
fn serialize_with(
    rt: &mut Runtime,
    value: Value,
    transfer: &[Gc<Object>],
) -> b::Result<Serialized> {
    let ports: Vec<(Gc<Object>, u64)> = transfer
        .iter()
        .filter_map(|&object| Some((object, message_port::port_info(rt, object)?.id)))
        .collect();
    let mut serializer = Serializer {
        items: Vec::new(),
        memory: HashMap::new(),
        stack: Vec::new(),
        bytes: 0,
        slots: 0,
        ports,
        transfer: transfer.to_vec(),
    };
    let root = serializer.visit(rt, value)?;
    serializer.run(rt)?;
    Ok(Serialized {
        items: serializer.items,
        root,
        bytes: serializer.bytes,
        slots: serializer.slots,
        ports: serializer.ports.iter().map(|&(_, id)| id).collect(),
    })
}

/// `StructuredSerialize` of `value` without transfer.
pub(crate) fn serialize(rt: &mut Runtime, value: Value) -> b::Result<Serialized> {
    serialize_with(rt, value, &[])
}

/// A compiled module is not a part of a record that is kept. The message is
/// that of Chrome 159.
fn refuse_modules(record: &Serialized) -> b::Result<()> {
    let is_module = |item: &Item| matches!(item, Item::Module(_));
    if record.items.iter().any(is_module) {
        return Err(Exception::dom(
            "DataCloneError",
            "A WebAssembly.Module can not be serialized for storage.",
        ));
    }
    Ok(())
}

/// `StructuredSerializeForStorage`: a compiled module cannot be stored, and
/// swb does not write the pixels of an `ImageBitmap` into a database.
pub(crate) fn serialize_for_storage(rt: &mut Runtime, value: Value) -> b::Result<Serialized> {
    let record = serialize(rt, value)?;
    refuse_modules(&record)?;
    let is_bitmap = |item: &Item| matches!(item, Item::Bitmap(_));
    if record.items.iter().any(is_bitmap) {
        return Err(Exception::dom(
            "DataCloneError",
            "An ImageBitmap can not be serialized for storage.",
        ));
    }
    Ok(record)
}

// ----- Deserialization -----

/// `StructuredDeserialize` (HTML §2.7.4): new objects in `realm` for the
/// record's items; the value of the record's root.
pub(crate) fn deserialize(rt: &mut Runtime, realm: u32, record: &Serialized) -> b::Result<Value> {
    Ok(deserialize_with_ports(rt, realm, record)?.0)
}

/// [`deserialize`], and the `MessagePort` objects that the record
/// transfers, in the order of the transfer list (HTML "transferred
/// values": `MessageEvent.ports`). The ports get their objects first.
pub(crate) fn deserialize_with_ports(
    rt: &mut Runtime,
    realm: u32,
    record: &Serialized,
) -> b::Result<(Value, Vec<Gc<Object>>)> {
    let mut ports = Vec::with_capacity(record.ports.len());
    for &id in &record.ports {
        ports.push(message_port::adopt(rt, realm, id)?);
    }
    let mut objects: Vec<Option<Gc<Object>>> = vec![None; record.items.len()];
    // The buffers first: the views refer to them.
    for (index, item) in record.items.iter().enumerate() {
        if let Item::Buffer {
            bytes,
            max_byte_length,
        } = item
        {
            let buffer = rt.create_array_buffer(realm, bytes.clone(), *max_byte_length)?;
            objects[index] = Some(buffer);
        }
    }
    for (index, item) in record.items.iter().enumerate() {
        if objects[index].is_none() {
            objects[index] = Some(shell(rt, realm, item, &objects, &ports)?);
        }
    }
    for (index, item) in record.items.iter().enumerate() {
        if index.is_multiple_of(1024) {
            rt.check_time()?;
        }
        if let Some(object) = objects[index] {
            fill(rt, realm, object, item, &objects)?;
        }
    }
    let value = value_of(rt, &record.root, &objects)?;
    Ok((value, ports))
}

/// The object of an item without its contents (properties, entries, the
/// cause of an error).
fn shell(
    rt: &mut Runtime,
    realm: u32,
    item: &Item,
    objects: &[Option<Gc<Object>>],
    ports: &[Gc<Object>],
) -> b::Result<Gc<Object>> {
    Ok(match item {
        Item::Port(index) => ports
            .get(*index as usize)
            .copied()
            .ok_or(VmError::type_error("a port that is not there"))?,
        Item::Object(_) => rt.new_plain_object(realm)?,
        Item::Array { length, .. } => {
            let array = rt.new_array_of(realm, &[])?;
            let key = rt.key_from_str("length")?;
            rt.set_key(array.into(), key, Value::number(f64::from(*length)), true)?;
            array
        }
        Item::Date(t) => rt.create_date(realm, *t)?,
        Item::RegExp { source, flags } => rt.create_regexp(realm, source, flags)?,
        Item::Map(_) => rt.create_collection(realm, true)?,
        Item::Set(_) => rt.create_collection(realm, false)?,
        Item::Buffer {
            bytes,
            max_byte_length,
        } => rt.create_array_buffer(realm, bytes.clone(), *max_byte_length)?,
        Item::View {
            element,
            buffer,
            byte_offset,
            byte_length,
        } => {
            let buffer = objects
                .get(*buffer as usize)
                .copied()
                .flatten()
                .ok_or(VmError::type_error("a view of a buffer that is not there"))?;
            rt.create_view(realm, *element, buffer, *byte_offset, *byte_length)?
        }
        Item::Error {
            kind,
            message,
            stack,
            ..
        } => rt.create_error(kind.throw_kind(), message.as_deref(), stack.as_deref())?,
        Item::Wrapper(val) => {
            let primitive = value_of(rt, val, objects)?;
            rt.create_wrapper(primitive)?
        }
        Item::DomException { name, message } => {
            dom_exception::create_without_stack(rt, realm, g::DOM_EXCEPTION, name, message)?
        }
        Item::ImageData {
            width,
            height,
            display_p3,
            bytes,
        } => crate::image_data::create(rt, realm, *width, *height, *display_p3, bytes.clone())?,
        Item::Module(module) => crate::wasm::new_module(rt, realm, Arc::clone(&module.0), None)?,
        Item::Bitmap(bitmap) => crate::canvas_bitmap::new_shared(rt, realm, bitmap.0.clone())?
            .ok_or_else(|| {
                Exception::dom(
                    "DataCloneError",
                    "An ImageBitmap could not be made: the canvas memory of the document is full.",
                )
            })?,
        Item::Offscreen(canvas) => crate::canvas_offscreen::new_moved(rt, realm, &canvas.0)?,
        Item::Blob(data) => crate::file_api::new_blob_object(rt, realm, (**data).clone())?,
    })
}

/// The contents of an item: the properties of an object or array, the
/// entries of a map or set, the cause of an error.
fn fill(
    rt: &mut Runtime,
    _realm: u32,
    object: Gc<Object>,
    item: &Item,
    objects: &[Option<Gc<Object>>],
) -> b::Result<()> {
    match item {
        Item::Object(props) | Item::Array { props, .. } => {
            for (key, val) in props {
                let key = match key {
                    Key::Index(i) => PropertyKey::Index(*i),
                    Key::Name(units) => rt.key_from_units(units)?,
                };
                let value = value_of(rt, val, objects)?;
                rt.create_data_property(object, key, value)?;
            }
        }
        Item::Map(entries) => {
            for (key, val) in entries {
                let key = value_of(rt, key, objects)?;
                let val = value_of(rt, val, objects)?;
                rt.collection_add(object, key, val)?;
            }
        }
        Item::Set(values) => {
            for val in values {
                let key = value_of(rt, val, objects)?;
                rt.collection_add(object, key, Value::Undefined)?;
            }
        }
        Item::Error {
            cause: Some(cause), ..
        } => {
            let value = value_of(rt, cause, objects)?;
            let key = rt.key_from_str("cause")?;
            rt.define_property(
                object,
                key,
                PropertyDescriptor::data(value, true, false, true),
            )?;
        }
        _ => {}
    }
    Ok(())
}

/// The value of a `Val`: a primitive is made, a reference gives its object.
fn value_of(rt: &mut Runtime, val: &Val, objects: &[Option<Gc<Object>>]) -> b::Result<Value> {
    Ok(match val {
        Val::Undefined => Value::Undefined,
        Val::Null => Value::Null,
        Val::Bool(b) => Value::Bool(*b),
        Val::Number(n) => Value::number(*n),
        Val::BigInt { negative, limbs } => rt.bigint_from_parts(*negative, limbs.clone())?,
        Val::String(units) => rt.string_from_units(units)?,
        Val::Ref(index) => Value::Object(objects.get(*index as usize).copied().flatten().ok_or(
            VmError::type_error("a reference to an item that is not there"),
        )?),
    })
}

/// The state of `history.pushState()` and `replaceState()` (HTML
/// "shared history push/replace state steps"): a record of `data`, or a
/// `DataCloneError`.
pub(crate) fn serialize_state(rt: &mut Runtime, data: Value) -> b::Result<Rc<Serialized>> {
    // The session history is in memory: it keeps an `ImageBitmap` (Chrome
    // 159, measured: case `bitmap-messages`).
    let record = serialize(rt, data)?;
    refuse_modules(&record)?;
    if record.byte_size() > MAX_STATE_BYTES {
        return Err(Exception::dom(
            "DataCloneError",
            "The state object is too large for the session history.",
        ));
    }
    Ok(Rc::new(record))
}

// ----- structuredClone() -----

/// What a member of a transfer list is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moved {
    Port,
    Buffer,
    Bitmap,
    Offscreen,
}

impl Moved {
    /// The kind of `object`; `None` for a value that is not transferable.
    fn of(rt: &mut Runtime, object: Gc<Object>) -> Option<Moved> {
        if message_port::port_info(rt, object).is_some() {
            return Some(Moved::Port);
        }
        if crate::canvas_bitmap::held_of(rt, object.into()).is_some() {
            return Some(Moved::Bitmap);
        }
        if crate::canvas_offscreen::transfer_state(rt, object.into()).is_some() {
            return Some(Moved::Offscreen);
        }
        matches!(rt.slots_of(object), Ok(Slots::ArrayBuffer { .. })).then_some(Moved::Buffer)
    }
}

/// The check of an `ImageBitmap` or `OffscreenCanvas` (`name`) at `index`
/// of the transfer list in the first pass: a duplicate. What the object
/// holds is checked after the serialization ([`check_images`]): Chrome 159
/// reports an object of the message that cannot move before one of the
/// list (measured, cases `bitmap-messages` and `offscreen-transfer`).
fn check_duplicate(
    transfer: &[Gc<Object>],
    index: usize,
    object: Gc<Object>,
    name: &str,
) -> b::Result<()> {
    if transfer[..index].contains(&object) {
        return Err(Exception::dom(
            "DataCloneError",
            format!("{name} at index {index} is a duplicate of an earlier {name}."),
        ));
    }
    Ok(())
}

/// The second check of the images of `transfer`, after the serialization
/// of the message: a closed `ImageBitmap`, an `OffscreenCanvas` that is
/// detached or has a context.
fn check_images(rt: &Runtime, transfer: &[Gc<Object>]) -> b::Result<()> {
    use crate::canvas_bitmap::Held;
    use crate::canvas_offscreen::TransferState;
    for (index, &object) in transfer.iter().enumerate() {
        let value = Value::Object(object);
        if matches!(crate::canvas_bitmap::held_of(rt, value), Some(Held::Closed)) {
            return Err(Exception::dom(
                "DataCloneError",
                format!("ImageBitmap at index {index} is already detached."),
            ));
        }
        match crate::canvas_offscreen::transfer_state(rt, value) {
            Some(TransferState::Detached) => {
                return Err(Exception::dom(
                    "DataCloneError",
                    format!("OffscreenCanvas at index {index} is already detached."),
                ));
            }
            Some(TransferState::HasContext) => {
                return Err(Exception::dom(
                    "InvalidStateError",
                    format!("OffscreenCanvas at index {index} has an associated context."),
                ));
            }
            Some(TransferState::Free(_)) | None => {}
        }
    }
    Ok(())
}

/// The checks of the `transfer` list (HTML "structured clone", steps of
/// `StructuredSerializeWithTransfer`), worded as Chromium words them: the
/// first pass finds a value that is not transferable and a duplicate, the
/// second a buffer that is detached and a port that is neutered (measured:
/// `[b, b]` with a detached `b` is a duplicate at index 1). `source` is the
/// port that `postMessage()` is called on.
fn check_transfer(
    rt: &mut Runtime,
    transfer: &[Gc<Object>],
    source: Option<Gc<Object>>,
) -> b::Result<()> {
    let error = |message: String| Err(Exception::dom("DataCloneError", message));
    let (mut detached, mut fixed) = (Vec::new(), None);
    for (index, &object) in transfer.iter().enumerate() {
        if let Some(port) = message_port::port_info(rt, object) {
            if source == Some(object) {
                return error(format!("Port at index {index} contains the source port."));
            }
            if transfer[..index].contains(&object) {
                return error(format!(
                    "Message port at index {index} is a duplicate of an earlier port."
                ));
            }
            if port.detached {
                detached.push(format!("Port at index {index} is already neutered."));
            }
            continue;
        }
        match Moved::of(rt, object) {
            Some(Moved::Bitmap) => {
                check_duplicate(transfer, index, object, "ImageBitmap")?;
                continue;
            }
            Some(Moved::Offscreen) => {
                check_duplicate(transfer, index, object, "OffscreenCanvas")?;
                continue;
            }
            Some(Moved::Port | Moved::Buffer) | None => {}
        }
        let Slots::ArrayBuffer {
            detached: gone,
            detachable,
            ..
        } = rt.slots_of(object)?
        else {
            return error(format!(
                "Value at index {index} does not have a transferable type."
            ));
        };
        if transfer[..index].contains(&object) {
            return error(format!(
                "ArrayBuffer at index {index} is a duplicate of an earlier ArrayBuffer."
            ));
        }
        if gone {
            detached.push(format!("ArrayBuffer at index {index} is already detached."));
        }
        if !detachable && fixed.is_none() {
            fixed = Some(index);
        }
    }
    if let Some(message) = detached.into_iter().next() {
        return error(message);
    }
    // The buffer of a memory of WebAssembly.
    match fixed {
        Some(index) => Err(Exception::type_error(format!(
            "ArrayBuffer at index {index} is not detachable and could not be transferred."
        ))),
        None => Ok(()),
    }
}

/// `StructuredSerializeWithTransfer` (HTML §2.7.3) for `postMessage()`, in
/// two steps: this function checks `transfer` and makes the record of
/// `value`; [`detach_transfer`] then detaches the `ArrayBuffer`s and the
/// ports of `transfer` in the sender. The caller detaches only when it
/// keeps the record, so a failure or a dropped message leaves the transfer
/// list as it was. The checks and their messages are those of
/// `structuredClone()`. `source` is the port that `postMessage()` is
/// called on, if any.
pub(crate) fn serialize_for_transfer(
    rt: &mut Runtime,
    value: Value,
    transfer: &[Gc<Object>],
    source: Option<Gc<Object>>,
) -> b::Result<Serialized> {
    check_transfer(rt, transfer, source)?;
    let record = serialize_with(rt, value, transfer)?;
    check_images(rt, transfer)?;
    Ok(record)
}

/// The second step of [`serialize_for_transfer`]: detaches the
/// `ArrayBuffer`s of `transfer`, which that step checked, neuters its
/// ports and closes its `ImageBitmap`s.
pub(crate) fn detach_transfer(rt: &mut Runtime, transfer: &[Gc<Object>]) -> b::Result<()> {
    detach_buffers(rt, transfer)?;
    detach_canvases(rt, transfer);
    detach_port_objects(rt, transfer)
}

/// The `ArrayBuffer`s of `transfer` are detached and its `ImageBitmap`s
/// closed (the record has their pixels).
fn detach_buffers(rt: &mut Runtime, transfer: &[Gc<Object>]) -> b::Result<()> {
    for &object in transfer {
        match Moved::of(rt, object) {
            Some(Moved::Buffer) => rt.detach_array_buffer(object.into())?,
            Some(Moved::Bitmap) => crate::canvas_bitmap::close(rt, object),
            Some(Moved::Offscreen | Moved::Port) | None => {}
        }
    }
    Ok(())
}

/// The `OffscreenCanvas` objects of `transfer` are detached (the record has
/// their sizes and links). Their bitmaps leave the canvas budget.
fn detach_canvases(rt: &mut Runtime, transfer: &[Gc<Object>]) {
    for &object in transfer {
        if Moved::of(rt, object) == Some(Moved::Offscreen) {
            crate::canvas_offscreen::detach(rt, object);
        }
    }
}

/// The `MessagePort` objects of `transfer` are neutered.
fn detach_port_objects(rt: &mut Runtime, transfer: &[Gc<Object>]) -> b::Result<()> {
    let ports: Vec<Gc<Object>> = transfer
        .iter()
        .copied()
        .filter(|&object| message_port::port_info(rt, object).is_some())
        .collect();
    message_port::detach_ports(rt, &ports)?;
    Ok(())
}

/// `StructuredClone(value)` of the Streams Standard (§8): the serialization and
/// deserialization of `value` in `realm`, with no transfer.
pub(crate) fn clone_value(rt: &mut Runtime, realm: u32, value: Value) -> b::Result<Value> {
    let record = serialize(rt, value)?;
    deserialize(rt, realm, &record)
}

/// `structuredClone(value, options)` (HTML §2.7.1): the clone of `value`,
/// with the buffers of `options.transfer` moved.
pub(crate) fn structured_clone(
    cx: &mut Cx<'_>,
    value: Value,
    options: StructuredSerializeOptions,
) -> b::Result<Value> {
    let transfer = options.transfer;
    check_transfer(cx.rt, &transfer, None)?;
    let record = serialize_with(cx.rt, value, &transfer)?;
    check_images(cx.rt, &transfer)?;
    // The ports are neutered before the clone adopts them (a port object
    // that is neutered after the adoption would lose its entry); a clone that
    // fails closes them. The buffers are detached only after the clone
    // succeeded, as before ports existed: the record holds their bytes, and
    // a failed clone leaves them attached. The canvases are detached before
    // it, as HTML's transfer says: the clone of a canvas needs the memory
    // of its source in the canvas budget.
    detach_port_objects(cx.rt, &transfer)?;
    detach_canvases(cx.rt, &transfer);
    let result = match deserialize(cx.rt, cx.realm(), &record) {
        Ok(result) => result,
        Err(error) => {
            message_port::release_ports(cx.rt, record.ports());
            return Err(error);
        }
    };
    detach_buffers(cx.rt, &transfer)?;
    Ok(result)
}
