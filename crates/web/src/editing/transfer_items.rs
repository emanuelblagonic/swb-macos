//! `DataTransferItemList` and `DataTransferItem`
//! (<https://html.spec.whatwg.org/multipage/dnd.html#the-datatransferitemlist-interface>).
//!
//! Scripts use the list to put files in a file input: they add `File` objects to a
//! `DataTransfer` of their own and set `input.files` to its `files`. An input that has the
//! list follows later changes of it.
//!
//! An item is a copy of what the list had: it keeps its kind, type and data when the list
//! changes. `items`, and each look at an item, give a new object (all measured in
//! Chrome 159).

use swb_js::{Gc, GenericData, Object, Runtime, Tracer, Value};

use super::data_transfer::{TransferItem, data};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::event_loop::{Waiting, page_now, queue_waiting};
use crate::file_api::{blob_of, replace_files};
use crate::generated as g;
use crate::generated::types::FunctionStringCallback;
use crate::state::WebState;

/// The most files that one `DataTransfer` holds: `add` past it gives null, so that a script
/// cannot make each change of the list copy a longer one. Chrome has no such limit.
const MAX_TRANSFER_FILES: usize = 10_000;

/// The state of a `DataTransferItemList`: its `DataTransfer`.
#[derive(Debug)]
struct ItemList(Gc<Object>);

impl GenericData for ItemList {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.0);
    }

    fn heap_size(&self) -> usize {
        size_of::<ItemList>()
    }
}

/// The state of a `DataTransferItem`.
#[derive(Debug)]
struct Item(TransferItem);

impl GenericData for Item {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let TransferItem::File(file) = &self.0 {
            tracer.object(*file);
        }
    }

    /// An item can be the last holder of its string.
    fn heap_size(&self) -> usize {
        size_of::<Item>() + self.0.text_len()
    }
}

/// `transfer.items`.
pub(super) fn list_object(cx: &mut Cx<'_>, transfer: Platform) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    let list = cx.rt.alloc_host_data(ItemList(transfer.object))?;
    let list = cx
        .rt
        .new_host_object(realm, g::DATA_TRANSFER_ITEM_LIST, list)?;
    Ok(list)
}

/// The `DataTransfer` of the list `this`.
fn transfer_of(rt: &mut Runtime, this: Platform) -> b::Result<Platform> {
    let object = b::glue::generic_data_mut::<ItemList>(rt, this)?.0;
    let Some((_, data)) = rt.host_object(object.into()) else {
        return Err(Exception::type_error("Illegal invocation"));
    };
    Ok(Platform { object, data })
}

fn item_object(cx: &mut Cx<'_>, item: TransferItem) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    let item = cx.rt.alloc_host_data(Item(item))?;
    Ok(cx.rt.new_host_object(realm, g::DATA_TRANSFER_ITEM, item)?)
}

/// `files` gets the files that the list has now, and so do the inputs that have it.
fn update_files(cx: &mut Cx<'_>, transfer: Platform) -> b::Result<()> {
    let state = data(cx.rt, transfer)?;
    let Some(list) = state.files else {
        return Ok(());
    };
    let files = state.file_objects();
    replace_files(cx, list, files)
}

impl g::data_transfer_item_list::DataTransferItemListImpl for WebState {
    fn length(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        let transfer = transfer_of(cx.rt, this)?;
        let length = data(cx.rt, transfer)?.items.len();
        Ok(length.try_into().unwrap_or(u32::MAX))
    }

    /// The type stays as it is, also in upper case (measured; `setData` lowers it).
    fn add_1(
        cx: &mut Cx<'_>,
        this: Platform,
        value: String,
        ty: String,
    ) -> b::Result<Option<Gc<Object>>> {
        let transfer = transfer_of(cx.rt, this)?;
        let state = data(cx.rt, transfer)?;
        if !state.writable {
            return Ok(None);
        }
        if state.has_text(&ty) {
            return Err(Exception::dom(
                "NotSupportedError",
                format!("An item already exists for type '{ty}'."),
            ));
        }
        if !state.push_text(&ty, &value) {
            return Ok(None);
        }
        let item = state.items.last().cloned();
        cx.rt.check_time()?;
        item.map(|item| item_object(cx, item)).transpose()
    }

    fn add_2(cx: &mut Cx<'_>, this: Platform, file: Platform) -> b::Result<Option<Gc<Object>>> {
        let transfer = transfer_of(cx.rt, this)?;
        let state = data(cx.rt, transfer)?;
        if !state.writable || state.file_objects().len() >= MAX_TRANSFER_FILES {
            return Ok(None);
        }
        let item = TransferItem::File(file.object);
        state.items.push(item.clone());
        update_files(cx, transfer)?;
        cx.rt.check_time()?;
        item_object(cx, item).map(Some)
    }

    fn clear(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let transfer = transfer_of(cx.rt, this)?;
        let state = data(cx.rt, transfer)?;
        if !state.writable {
            return Ok(());
        }
        state.items.clear();
        update_files(cx, transfer)
    }

    fn remove(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<()> {
        let transfer = transfer_of(cx.rt, this)?;
        let state = data(cx.rt, transfer)?;
        if !state.writable {
            return Err(Exception::dom(
                "InvalidStateError",
                "The list is not writable.".to_owned(),
            ));
        }
        let index = index as usize;
        if index < state.items.len() {
            state.items.remove(index);
            update_files(cx, transfer)?;
            cx.rt.check_time()?;
        }
        Ok(())
    }

    fn index_count(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Self::length(cx, this)
    }

    fn indexed_getter(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<Gc<Object>> {
        let transfer = transfer_of(cx.rt, this)?;
        let item = data(cx.rt, transfer)?.items.get(index as usize).cloned();
        let item = item.ok_or_else(|| Exception::type_error("index out of range"))?;
        item_object(cx, item)
    }
}

fn item(rt: &mut Runtime, this: Platform) -> b::Result<TransferItem> {
    Ok(b::glue::generic_data_mut::<Item>(rt, this)?.0.clone())
}

impl g::data_transfer_item::DataTransferItemImpl for WebState {
    fn kind(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        let kind = match item(cx.rt, this)? {
            TransferItem::Text(..) => "string",
            TransferItem::File(_) => "file",
        };
        Ok(kind.to_owned())
    }

    fn type_(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(match item(cx.rt, this)? {
            TransferItem::Text(ty, _) => ty.to_string(),
            TransferItem::File(file) => {
                blob_of(cx.rt, file.into()).map_or_else(String::new, |blob| blob.kind.clone())
            }
        })
    }

    fn get_as_file(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        Ok(match item(cx.rt, this)? {
            TransferItem::File(file) => Some(file),
            TransferItem::Text(..) => None,
        })
    }

    /// The callback runs in a task.
    fn get_as_string(
        cx: &mut Cx<'_>,
        this: Platform,
        callback: Option<FunctionStringCallback>,
    ) -> b::Result<()> {
        let (Some(callback), TransferItem::Text(_, value)) = (callback, item(cx.rt, this)?) else {
            return Ok(());
        };
        let value: Value = b::to_js::string(cx.rt, &value)?;
        let now = page_now(cx.rt);
        Ok(queue_waiting(cx.rt, now, Waiting::Text(callback), value)?)
    }

    /// Null, as in Chrome for the items of a script; swb has no drag and drop.
    fn webkit_get_as_entry(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Value> {
        Ok(Value::Null)
    }
}
