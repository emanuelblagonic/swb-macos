//! `FileList` and the files of a file input
//! (<https://w3c.github.io/FileAPI/#filelist-section>,
//! <https://html.spec.whatwg.org/multipage/input.html#dom-input-files>).
//!
//! The engine has the files of an input ([`crate::EngineHost::control_files`]). The list
//! with their `File` objects is made at the first look and stays the same object until the
//! files change.

use std::rc::Rc;

use swb_dom::NodeId;
use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmResult};

use super::{BlobBytes, BlobData, FileInfo, new_blob_object};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::host::ChosenFile;
use crate::state::{
    Slot, WebState, engine_mut, remove_side_object, set_side_object, side_object, side_objects,
};

/// The state of a `FileList` object.
pub(crate) struct FileListState {
    files: Vec<Gc<Object>>,
    /// The engine's files that the objects are made from.
    chosen: Rc<[ChosenFile]>,
}

impl FileListState {
    fn is_for(&self, files: &Rc<[ChosenFile]>) -> bool {
        Rc::ptr_eq(&self.chosen, files) || (self.chosen.is_empty() && files.is_empty())
    }
}

impl GenericData for FileListState {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for file in &self.files {
            tracer.object(*file);
        }
    }

    fn heap_size(&self) -> usize {
        size_of::<FileListState>() + self.files.capacity() * size_of::<Gc<Object>>()
    }
}

/// A `File` object for `file`; it shares the bytes.
pub(crate) fn file_object(
    rt: &mut Runtime,
    realm: u32,
    file: &ChosenFile,
) -> b::Result<Gc<Object>> {
    let data = BlobData {
        bytes: BlobBytes::from_shared(file.data.clone()),
        kind: file.content_type.clone(),
        file: Some(FileInfo {
            name: file.name.clone(),
            last_modified: file.last_modified,
        }),
    };
    new_blob_object(rt, realm, data)
}

/// The engine's file for the data of a `File`.
pub(crate) fn chosen_file(data: &BlobData) -> ChosenFile {
    let (name, last_modified) = match &data.file {
        Some(file) => (file.name.clone(), file.last_modified),
        None => (String::new(), 0),
    };
    ChosenFile {
        name,
        content_type: data.kind.clone(),
        last_modified,
        data: data.bytes.shared(),
    }
}

/// `input.files`: the list of the input `node`; `None` if it has another type.
pub(crate) fn files_of_input(cx: &mut Cx<'_>, node: NodeId) -> b::Result<Option<Gc<Object>>> {
    let Some(files) = engine_mut(cx.rt)?.control_files(node) else {
        return Ok(None);
    };
    if let Some(list) = side_object(cx.rt, node, Slot::Files)?
        && state_of(cx.rt, list)?.is_for(&files)
    {
        return Ok(Some(list));
    }
    let mut list = FileListState {
        files: Vec::with_capacity(files.len()),
        chosen: Rc::clone(&files),
    };
    for file in &*files {
        let object = file_object(cx.rt, cx.realm(), file)?;
        b::keep(cx.rt, object.into());
        list.files.push(object);
    }
    let handle = cx.rt.alloc_host_data(list)?;
    let object = cx.rt.new_host_object(cx.realm(), g::FILE_LIST, handle)?;
    set_side_object(cx.rt, node, Slot::Files, object)?;
    Ok(Some(object))
}

/// A list without files (`DataTransfer.files`).
pub(crate) fn empty_file_list(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
    let handle = cx.rt.alloc_host_data(FileListState {
        files: Vec::new(),
        chosen: Rc::new([]),
    })?;
    Ok(cx.rt.new_host_object(cx.realm(), g::FILE_LIST, handle)?)
}

/// `input.files = list`.
pub(crate) fn set_files_of_input(cx: &mut Cx<'_>, node: NodeId, list: Value) -> b::Result<()> {
    if matches!(list, Value::Null | Value::Undefined) {
        return Ok(());
    }
    let Value::Object(list) = list else {
        return Err(no_list());
    };
    let files = Rc::clone(&state_of(cx.rt, list).map_err(|_| no_list())?.chosen);
    engine_mut(cx.rt)?.set_control_files(node, files);
    // `input.files === list` from now on (measured).
    set_side_object(cx.rt, node, Slot::Files, list)?;
    Ok(())
}

/// The lists of inputs that have other files now let their bytes go: the engine drops the
/// files of old inputs when the user chooses new ones.
pub(crate) fn drop_old_lists(rt: &mut Runtime) -> VmResult<()> {
    for (node, list) in side_objects(rt, Slot::Files)? {
        let files = engine_mut(rt)?.control_files(node).unwrap_or_default();
        if state_of(rt, list).is_ok_and(|state| !state.is_for(&files)) {
            remove_side_object(rt, node, Slot::Files)?;
        }
    }
    Ok(())
}

fn no_list() -> Exception {
    Exception::type_error("Failed to convert value to 'FileList'.")
}

/// The `value` of a file input: the name of its first file after a path that is always the
/// same.
pub(crate) fn file_input_value(rt: &mut Runtime, node: NodeId) -> VmResult<String> {
    let files = engine_mut(rt)?.control_files(node);
    let first = files.as_deref().and_then(<[ChosenFile]>::first);
    Ok(first.map_or_else(String::new, |file| format!("C:\\fakepath\\{}", file.name)))
}

fn state_of(rt: &mut Runtime, object: Gc<Object>) -> b::Result<&mut FileListState> {
    let illegal = || Exception::type_error("Illegal invocation");
    let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return Err(illegal());
    };
    rt.heap_mut()
        .generic_mut::<FileListState>(handle)
        .map_err(|_| illegal())
}

impl g::file_list::FileListImpl for WebState {
    fn length(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        let length = state_of(cx.rt, this.object)?.files.len();
        Ok(length.try_into().unwrap_or(u32::MAX))
    }

    fn index_count(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Self::length(cx, this)
    }

    fn item(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<Option<Gc<Object>>> {
        let files = &state_of(cx.rt, this.object)?.files;
        Ok(files.get(index as usize).copied())
    }
}
