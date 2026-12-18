//! The asynchronous iteration of a `ReadableStream` (Streams §4.2.5,
//! <https://streams.spec.whatwg.org/#rs-asynciterator>): the three
//! algorithms that the generated glue of `async_iterable<any>` calls
//! (`bindings::async_iterable` has the rest of Web IDL §3.7.10). The
//! iterator keeps its reader ([`b::async_iterable::set_slot`]); "prevent
//! cancel" is a field of the reader.

use swb_js::{Gc, Object, Runtime, Value, VmError, VmResult};

use super::default_reader::{self as reader, ReadRequest};
use crate::bindings::{self as b, Cx};
use crate::state::WebState;

/// The asynchronous iterator initialization steps.
pub(crate) fn init(
    cx: &mut Cx<'_>,
    stream: Gc<Object>,
    iterator: Gc<Object>,
    prevent_cancel: bool,
) -> b::Result<()> {
    let realm = cx.realm();
    let r = reader::acquire(cx.rt, realm, stream)?;
    reader::data(cx.rt, r)?.prevent_cancel = prevent_cancel;
    b::async_iterable::set_slot(cx.rt, iterator, r.into())?;
    Ok(())
}

/// The reader of an iterator.
fn reader_of(rt: &mut Runtime, iterator: Gc<Object>) -> VmResult<Gc<Object>> {
    match b::async_iterable::slot(rt, iterator)? {
        Value::Object(r) => Ok(r),
        _ => Err(VmError::invariant(
            "an iterator of a stream without its reader",
        )),
    }
}

/// "Get the next iteration result". A released reader ends the iteration
/// (see [`released`]).
pub(crate) fn next(rt: &mut Runtime, iterator: Gc<Object>) -> VmResult<Gc<Object>> {
    let r = reader_of(rt, iterator)?;
    let realm = super::realm_of(rt, iterator);
    let promise = rt.new_pending_promise(realm)?;
    if released(rt, r)? {
        let end = b::async_iterable::end_of_iteration::<WebState>(rt)?;
        rt.fulfill_pending_promise(promise, end)?;
        return Ok(promise);
    }
    reader::read(rt, r, ReadRequest::Iterate { promise, reader: r })?;
    Ok(promise)
}

/// Whether the reader of an iterator is released. The standard asserts
/// that it is not, in the next and the return steps, but Web IDL can reach
/// them with a released reader: the `next` that settles first sets the
/// ongoing promise to null, even when a second `next` waits behind it.
/// Then a `next` or `return` runs at once, while the read of the second is
/// pending, and a `close()` or `cancel()` before it releases the reader
/// (the close and error steps of the read) before "is finished" is set.
/// Chromium 148 hangs on such a script (M22 step 5.1 review); swb ends the
/// iteration: `{done: true}`.
fn released(rt: &mut Runtime, reader: Gc<Object>) -> VmResult<bool> {
    Ok(reader::data(rt, reader)?.stream.is_none())
}

/// The asynchronous iterator return steps.
pub(crate) fn return_steps(
    rt: &mut Runtime,
    iterator: Gc<Object>,
    value: Value,
) -> VmResult<Gc<Object>> {
    let r = reader_of(rt, iterator)?;
    let realm = super::realm_of(rt, iterator);
    if released(rt, r)? {
        return super::resolved_undefined(rt, realm);
    }
    if !reader::data(rt, r)?.prevent_cancel {
        let result = reader::generic_cancel(rt, r, value)?;
        reader::release(rt, r)?;
        return Ok(result);
    }
    reader::release(rt, r)?;
    super::resolved_undefined(rt, realm)
}
