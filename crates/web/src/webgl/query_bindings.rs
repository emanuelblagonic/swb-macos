//! The members of `WebGL2RenderingContext` for query and sync objects (M23
//! step 5b3): the conversions between the script's values and
//! [`Context`](super::context::Context); `members.rs` calls them from the
//! trait of the generated glue. A `WebGLQuery` is kept in the context's
//! data by id (`getQuery` returns it); a `WebGLSync` holds its own state
//! ([`SyncData`]): no query returns it, so a sync that the script drops is
//! collected.

use swb_js::{Gc, Object, Value};

use super::bindings::{ctx, data, param_value};
use super::context::ObjectKind;
use super::object_bindings::made;
use super::queries::{SyncData, WAIT_FAILED};
use crate::bindings::{self as b, Cx, Platform};
use crate::generated as g;

pub(crate) fn create_query(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let id = ctx(cx, this)?.create_query();
    made(cx, this, ObjectKind::Query, id)
}

pub(crate) fn begin_query(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    query: Platform,
) -> b::Result<()> {
    let object = super::bindings::object_ref(cx.rt, query)?;
    ctx(cx, this)?.begin_query(target, object);
    Ok(())
}

pub(crate) fn end_query(cx: &mut Cx<'_>, this: Platform, target: u32) -> b::Result<()> {
    ctx(cx, this)?.end_query(target);
    Ok(())
}

pub(crate) fn get_query(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    pname: u32,
) -> b::Result<Option<Gc<Object>>> {
    let data = data(cx, this)?;
    let id = data.ctx.get_query(target, pname);
    Ok(id.and_then(|id| data.objects.get(&(ObjectKind::Query, id)).copied()))
}

pub(crate) fn get_query_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    query: Platform,
    pname: u32,
) -> b::Result<Value> {
    let object = super::bindings::object_ref(cx.rt, query)?;
    let param = ctx(cx, this)?.query_parameter(object, pname);
    param_value(cx, this, param)
}

/// `fenceSync`: a new `WebGLSync`, or `null` on an error or a lost
/// context.
pub(crate) fn fence_sync(
    cx: &mut Cx<'_>,
    this: Platform,
    condition: u32,
    flags: u32,
) -> b::Result<Option<Gc<Object>>> {
    let ctx = ctx(cx, this)?;
    let key = ctx.key();
    let Some(epoch) = ctx.fence_sync(condition, flags) else {
        return Ok(None);
    };
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(SyncData {
        context: key,
        epoch,
        deleted: false,
        observed: false,
    })?;
    Ok(Some(cx.rt.new_host_object(realm, g::WEB_GL_SYNC, data)?))
}

/// The state of a `WebGLSync` argument (a copy; `store` writes it back).
fn sync_of(cx: &mut Cx<'_>, sync: Platform) -> b::Result<SyncData> {
    let data = b::glue::generic_data::<SyncData>(cx.rt, sync)?;
    Ok(*data)
}

/// Writes the state of a `WebGLSync` back.
fn store(cx: &mut Cx<'_>, sync: Platform, state: SyncData) -> b::Result<()> {
    *b::glue::generic_data_mut::<SyncData>(cx.rt, sync)? = state;
    Ok(())
}

pub(crate) fn is_sync(cx: &mut Cx<'_>, this: Platform, sync: Option<Platform>) -> b::Result<bool> {
    let state = sync.map(|s| sync_of(cx, s)).transpose()?;
    Ok(ctx(cx, this)?.is_sync(state.as_ref()))
}

pub(crate) fn delete_sync(
    cx: &mut Cx<'_>,
    this: Platform,
    sync: Option<Platform>,
) -> b::Result<()> {
    let state = sync.map(|s| sync_of(cx, s)).transpose()?;
    if ctx(cx, this)?.delete_sync(state.as_ref())
        && let (Some(sync), Some(mut state)) = (sync, state)
    {
        state.deleted = true;
        store(cx, sync, state)?;
    }
    Ok(())
}

pub(crate) fn client_wait_sync(
    cx: &mut Cx<'_>,
    this: Platform,
    sync: Platform,
    flags: u32,
    timeout: u64,
) -> b::Result<u32> {
    let mut state = sync_of(cx, sync)?;
    let answer = ctx(cx, this)?.client_wait_sync(&mut state, flags, timeout);
    if answer != WAIT_FAILED {
        store(cx, sync, state)?;
    }
    Ok(answer)
}

pub(crate) fn wait_sync(
    cx: &mut Cx<'_>,
    this: Platform,
    sync: Platform,
    flags: u32,
    timeout: i64,
) -> b::Result<()> {
    let state = sync_of(cx, sync)?;
    ctx(cx, this)?.wait_sync(&state, flags, timeout);
    Ok(())
}

pub(crate) fn get_sync_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    sync: Platform,
    pname: u32,
) -> b::Result<Value> {
    let state = sync_of(cx, sync)?;
    let param = ctx(cx, this)?.sync_parameter(&state, pname);
    param_value(cx, this, param)
}
