//! `DataTransfer` and `ClipboardEvent`
//! (<https://html.spec.whatwg.org/multipage/dnd.html#the-datatransfer-interface>,
//! <https://w3c.github.io/clipboard-apis/#clipboardevent>).
//!
//! A `DataTransfer` holds strings by type. swb has no drag and drop: the
//! objects are those of the clipboard and input events, and of scripts.
//! The data of a `paste` event and of an input event can be read and not
//! changed (`setData` and `clearData` do nothing); that of `copy` and `cut` can
//! be changed. After the event the object is empty and stays so (all measured
//! in Chromium 148). Departures: `items` is an empty array (Chromium has a
//! `DataTransferItemList`), `files` is the empty `FileList`, and there is no
//! `setDragImage`.

use swb_dom::NodeId;
use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, VmResult};

use crate::bindings::{self as b, Cx, Platform};
use crate::events::misc::Other;
use crate::events::{Extra, base, construct};
use crate::generated as g;
use crate::generated::types::ClipboardEventInit;
use crate::state::WebState;

/// The most bytes that the strings of one `DataTransfer` hold: `setData` past
/// it does nothing, so that a listener of `copy` cannot make the page, and
/// the clipboard of the window, take memory without limit (Chromium has a
/// limit of its own that was not measured).
const MAX_TRANSFER_BYTES: usize = 32 << 20;

/// The most types that one `DataTransfer` holds: `setData` with a new type
/// past it does nothing, so that a listener cannot make each call walk a
/// longer list. Chromium 148 has no limit (100,000 types stayed, and the
/// calls took 175 s); real pages use a handful of types.
const MAX_TRANSFER_TYPES: usize = 1024;

/// Strings by type (`text/plain`, `text/html`), in the order of the types.
pub type TransferItems = Vec<(String, String)>;

/// The state of a `DataTransfer` object.
#[derive(Debug, Default)]
pub(crate) struct TransferData {
    items: TransferItems,
    /// `setData` and `clearData` change the data: an object of a script, or of
    /// `copy` and `cut` while the event runs.
    writable: bool,
    /// `effectAllowed`; `None`: the object of an event.
    effect_allowed: Option<String>,
    /// The list that `files` returns.
    files: Option<Gc<Object>>,
}

impl GenericData for TransferData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(files) = self.files {
            tracer.object(files);
        }
    }

    fn heap_size(&self) -> usize {
        let strings: usize = self
            .items
            .iter()
            .map(|(k, v)| k.capacity() + v.capacity())
            .sum();
        size_of::<TransferData>() + strings
    }
}

/// A `DataTransfer` with `items`, for an event; `writable` if the listeners
/// can change the data.
pub(crate) fn transfer_object(
    rt: &mut Runtime,
    realm: u32,
    items: TransferItems,
    writable: bool,
) -> VmResult<Gc<Object>> {
    let data = rt.alloc_host_data(TransferData {
        items,
        writable,
        ..TransferData::default()
    })?;
    rt.new_host_object(realm, g::DATA_TRANSFER, data)
}

/// Ends the event of a `DataTransfer`: it has no data from now on, and keeps
/// none.
pub(crate) fn disable(rt: &mut Runtime, object: Gc<Object>) {
    let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return;
    };
    if let Ok(data) = rt.heap_mut().generic_mut::<TransferData>(handle) {
        data.items = Vec::new();
        data.writable = false;
    }
}

/// The strings that a `DataTransfer` has now.
pub(crate) fn items_of(rt: &mut Runtime, object: Gc<Object>) -> TransferItems {
    let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return Vec::new();
    };
    rt.heap_mut()
        .generic_mut::<TransferData>(handle)
        .map(|data| data.items.clone())
        .unwrap_or_default()
}

/// The type that a format names (HTML, `getData` steps 2 to 5).
fn type_of(format: &str) -> String {
    match format.trim().to_ascii_lowercase().as_str() {
        "text" => "text/plain".to_owned(),
        "url" => "text/uri-list".to_owned(),
        other => other.to_owned(),
    }
}

fn data(rt: &mut Runtime, this: Platform) -> b::Result<&mut TransferData> {
    b::glue::generic_data_mut(rt, this)
}

impl g::data_transfer::DataTransferImpl for WebState {
    fn constructor(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
        let realm = cx.realm();
        let data = cx.rt.alloc_host_data(TransferData {
            writable: true,
            effect_allowed: Some("none".to_owned()),
            ..TransferData::default()
        })?;
        Ok(cx.rt.new_host_object(realm, g::DATA_TRANSFER, data)?)
    }

    fn drop_effect(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok("none".to_owned())
    }

    /// Without a drag it stays `none` (measured).
    fn set_drop_effect(_cx: &mut Cx<'_>, _this: Platform, _value: String) -> b::Result<()> {
        Ok(())
    }

    fn effect_allowed(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        let effect = data(cx.rt, this)?.effect_allowed.clone();
        Ok(effect.unwrap_or_else(|| "uninitialized".to_owned()))
    }

    /// Only a `dragstart` event can change it (measured: a constructed object
    /// keeps `none`).
    fn set_effect_allowed(_cx: &mut Cx<'_>, _this: Platform, _value: String) -> b::Result<()> {
        Ok(())
    }

    fn items(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn types(cx: &mut Cx<'_>, this: Platform) -> b::Result<Vec<String>> {
        let items = &data(cx.rt, this)?.items;
        Ok(items.iter().map(|(ty, _)| ty.clone()).collect())
    }

    fn files(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        if let Some(files) = data(cx.rt, this)?.files {
            return Ok(files);
        }
        let files = crate::file_api::empty_file_list(cx)?;
        data(cx.rt, this)?.files = Some(files);
        Ok(files)
    }

    fn get_data(cx: &mut Cx<'_>, this: Platform, format: String) -> b::Result<String> {
        let ty = type_of(&format);
        let items = &data(cx.rt, this)?.items;
        let found = items.iter().find(|(t, _)| *t == ty);
        Ok(found.map(|(_, value)| value.clone()).unwrap_or_default())
    }

    fn set_data(cx: &mut Cx<'_>, this: Platform, format: String, value: String) -> b::Result<()> {
        let ty = type_of(&format);
        let state = data(cx.rt, this)?;
        if !state.writable {
            return Ok(());
        }
        let items = &mut state.items;
        items.retain(|(t, _)| *t != ty);
        if items.len() >= MAX_TRANSFER_TYPES {
            log::debug!("a DataTransfer does not take more than {MAX_TRANSFER_TYPES} types");
            return Ok(());
        }
        let held: usize = items.iter().map(|(t, v)| t.len() + v.len()).sum();
        if held + ty.len() + value.len() > MAX_TRANSFER_BYTES {
            log::warn!("a DataTransfer does not take {} bytes more", value.len());
            return Ok(());
        }
        items.push((ty, value));
        Ok(cx.rt.check_time()?)
    }

    fn clear_data(cx: &mut Cx<'_>, this: Platform, format: Option<String>) -> b::Result<()> {
        let state = data(cx.rt, this)?;
        if !state.writable {
            return Ok(());
        }
        let items = &mut state.items;
        match format {
            Some(format) => {
                let ty = type_of(&format);
                items.retain(|(t, _)| *t != ty);
            }
            None => items.clear(),
        }
        Ok(())
    }
}

impl g::clipboard_event::ClipboardEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: ClipboardEventInit,
    ) -> b::Result<Gc<Object>> {
        let other = Other::Clipboard {
            data: init.clipboard_data.map(|d| d.object),
        };
        construct(
            cx,
            kind,
            &base(init.bubbles, init.cancelable, init.composed),
            Extra::Other(Box::new(other)),
        )
    }

    fn clipboard_data(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        crate::events::misc::clipboard_data(cx, this)
    }
}

/// The element that the clipboard events go to (measured): the text control
/// that has the selection, the element of its start, or the body.
pub(crate) fn event_target(rt: &Runtime) -> VmResult<NodeId> {
    let dom = crate::state::dom(rt)?;
    let selection = dom.selection();
    let node = selection.map(|s| s.control.unwrap_or(s.range.start.node));
    let element = node.filter(|&n| dom.is_connected(n)).and_then(|n| {
        if dom.element(n).is_some() {
            Some(n)
        } else {
            dom.parent(n).filter(|&p| dom.element(p).is_some())
        }
    });
    Ok(element.or_else(|| dom.body()).unwrap_or(NodeId::DOCUMENT))
}
