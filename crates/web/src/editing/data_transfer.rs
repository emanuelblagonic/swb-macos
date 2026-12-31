//! `DataTransfer` and `ClipboardEvent`
//! (<https://html.spec.whatwg.org/multipage/dnd.html#the-datatransfer-interface>,
//! <https://w3c.github.io/clipboard-apis/#clipboardevent>).
//!
//! A `DataTransfer` holds strings by type. swb has no drag and drop: the
//! objects are those of the clipboard and input events, and of scripts.
//! The data of a `paste` event and of an input event can be read and not
//! changed (`setData` and `clearData` do nothing); that of `copy` and `cut` can
//! be changed. After the event the object is empty and stays so (all measured
//! in Chromium 148). A script can also put files in an object of its own
//! (`transfer_items.rs`) and give them to an input: `input.files = data.files`.
//! `setDragImage` does nothing.

use std::sync::Arc;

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

/// One item of a `DataTransfer`.
#[derive(Clone, Debug)]
pub(super) enum TransferItem {
    /// A string and its type.
    Text(Arc<str>, Arc<str>),
    /// A `File` object.
    File(Gc<Object>),
}

impl TransferItem {
    /// True for a string of the type `ty`.
    fn is_text(&self, ty: &str) -> bool {
        matches!(self, TransferItem::Text(t, _) if **t == *ty)
    }

    /// The bytes of the string and its type; 0 for a file.
    pub(super) fn text_len(&self) -> usize {
        match self {
            TransferItem::Text(ty, value) => ty.len() + value.len(),
            TransferItem::File(_) => 0,
        }
    }
}

/// The state of a `DataTransfer` object.
#[derive(Debug, Default)]
pub(super) struct TransferData {
    pub(super) items: Vec<TransferItem>,
    /// `setData`, `clearData` and `items` change the data: an object of a script,
    /// or of `copy` and `cut` while the event runs.
    pub(super) writable: bool,
    /// `effectAllowed`; `None`: the object of an event.
    effect_allowed: Option<String>,
    /// The list that `files` returns.
    pub(super) files: Option<Gc<Object>>,
}

impl GenericData for TransferData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(files) = self.files {
            tracer.object(files);
        }
        for item in &self.items {
            if let TransferItem::File(file) = item {
                tracer.object(*file);
            }
        }
    }

    fn heap_size(&self) -> usize {
        size_of::<TransferData>() + self.items.capacity() * size_of::<TransferItem>() + self.held()
    }
}

impl TransferData {
    /// The bytes of the strings and their types.
    fn held(&self) -> usize {
        self.items.iter().map(TransferItem::text_len).sum()
    }

    /// The strings by type.
    fn texts(&self) -> impl Iterator<Item = (&Arc<str>, &Arc<str>)> {
        self.items.iter().filter_map(|item| match item {
            TransferItem::Text(ty, value) => Some((ty, value)),
            TransferItem::File(_) => None,
        })
    }

    /// The `File` objects.
    pub(super) fn file_objects(&self) -> Vec<Gc<Object>> {
        let file = |item: &TransferItem| match item {
            TransferItem::File(file) => Some(*file),
            TransferItem::Text(..) => None,
        };
        self.items.iter().filter_map(file).collect()
    }

    /// True if there is a string of the type `ty`.
    pub(super) fn has_text(&self, ty: &str) -> bool {
        self.items.iter().any(|item| item.is_text(ty))
    }

    /// Adds the string `value` of the type `ty`, which has none, unless a limit is
    /// reached: false then.
    pub(super) fn push_text(&mut self, ty: &str, value: &str) -> bool {
        if self.texts().count() >= MAX_TRANSFER_TYPES {
            log::debug!("a DataTransfer does not take more than {MAX_TRANSFER_TYPES} types");
            return false;
        }
        if self.held() + ty.len() + value.len() > MAX_TRANSFER_BYTES {
            log::warn!("a DataTransfer does not take {} bytes more", value.len());
            return false;
        }
        self.items
            .push(TransferItem::Text(Arc::from(ty), Arc::from(value)));
        true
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
    let text = |(ty, value): (String, String)| TransferItem::Text(ty.into(), value.into());
    let data = rt.alloc_host_data(TransferData {
        items: items.into_iter().map(text).collect(),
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
        .map(|data| {
            let texts = data.texts();
            texts
                .map(|(ty, value)| (ty.to_string(), value.to_string()))
                .collect()
        })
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

pub(super) fn data(rt: &mut Runtime, this: Platform) -> b::Result<&mut TransferData> {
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

    fn items(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        super::transfer_items::list_object(cx, this)
    }

    /// The types of the strings, then `Files` if there is a file (measured).
    fn types(cx: &mut Cx<'_>, this: Platform) -> b::Result<Vec<String>> {
        let state = data(cx.rt, this)?;
        let mut types: Vec<String> = state.texts().map(|(ty, _)| ty.to_string()).collect();
        let is_file = |item: &TransferItem| matches!(item, TransferItem::File(_));
        if state.items.iter().any(is_file) {
            types.push("Files".to_owned());
        }
        Ok(types)
    }

    fn files(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let state = data(cx.rt, this)?;
        if let Some(files) = state.files {
            return Ok(files);
        }
        let objects = state.file_objects();
        let files = crate::file_api::file_list_of(cx, objects)?;
        data(cx.rt, this)?.files = Some(files);
        Ok(files)
    }

    fn get_data(cx: &mut Cx<'_>, this: Platform, format: String) -> b::Result<String> {
        let ty = type_of(&format);
        let mut texts = data(cx.rt, this)?.texts();
        let found = texts.find(|(t, _)| ***t == *ty);
        Ok(found
            .map(|(_, value)| value.to_string())
            .unwrap_or_default())
    }

    fn set_data(cx: &mut Cx<'_>, this: Platform, format: String, value: String) -> b::Result<()> {
        let ty = type_of(&format);
        let state = data(cx.rt, this)?;
        if !state.writable {
            return Ok(());
        }
        state.items.retain(|item| !item.is_text(&ty));
        state.push_text(&ty, &value);
        Ok(cx.rt.check_time()?)
    }

    fn clear_data(cx: &mut Cx<'_>, this: Platform, format: Option<String>) -> b::Result<()> {
        let state = data(cx.rt, this)?;
        if !state.writable {
            return Ok(());
        }
        // The files stay (measured).
        let ty = format.map(|format| type_of(&format));
        state.items.retain(|item| match &ty {
            Some(ty) => !item.is_text(ty),
            None => matches!(item, TransferItem::File(_)),
        });
        Ok(())
    }

    fn set_drag_image(
        _cx: &mut Cx<'_>,
        _this: Platform,
        _image: NodeId,
        _x: i32,
        _y: i32,
    ) -> b::Result<()> {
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
