//! `FileList` and the files of a file input
//! (<https://w3c.github.io/FileAPI/#filelist-section>,
//! <https://html.spec.whatwg.org/multipage/input.html#dom-input-files>).
//!
//! The engine has the files of an input ([`crate::EngineHost::control_files`]). The list
//! with their `File` objects is made at the first look and stays the same object until the
//! files change.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmResult};

use super::{BlobBytes, BlobData, EngineFile, FileInfo, blob_of, new_blob_object};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::host::{ChosenFile, ChosenFiles, MAX_FILE_BYTES};
use crate::state::{
    Slot, WebState, engine_mut, remove_side_object, set_side_object, side_object, side_objects,
};

/// The state of a `FileList` object.
#[derive(Default)]
pub(crate) struct FileListState {
    files: Vec<Gc<Object>>,
    /// The engine's files of the objects; `None` for the list of a `DataTransfer` that no
    /// input had since its last change.
    chosen: Option<ChosenFiles>,
    /// The inputs that a script gave the list to.
    inputs: BTreeSet<NodeId>,
}

impl FileListState {
    fn is_for(&self, files: &ChosenFiles) -> bool {
        (self.files.is_empty() && files.is_empty())
            || (self.chosen.as_ref()).is_some_and(|chosen| Rc::ptr_eq(chosen, files))
    }
}

impl GenericData for FileListState {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for file in &self.files {
            tracer.object(*file);
        }
    }

    fn heap_size(&self) -> usize {
        let chosen = self.chosen.as_ref().map_or(0, |files| files.len());
        size_of::<FileListState>()
            + (self.files.capacity() + chosen + 2 * self.inputs.len()) * size_of::<Gc<Object>>()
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
            chosen: EngineFile::default(),
        }),
    };
    new_blob_object(rt, realm, data)
}

/// The engine's file for the data of a `File`: the same one while something has it.
pub(crate) fn chosen_file(data: &BlobData) -> Arc<ChosenFile> {
    let make = |name: &str, last_modified| {
        Arc::new(ChosenFile {
            name: name.to_owned(),
            content_type: data.kind.clone(),
            last_modified,
            data: data.bytes.shared(),
        })
    };
    match &data.file {
        Some(info) => info
            .chosen
            .get_or_make(|| make(&info.name, info.last_modified)),
        None => make("", 0),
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
        chosen: Some(Rc::clone(&files)),
        inputs: BTreeSet::new(),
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

/// A list with the `File` objects `files` (`DataTransfer.files`).
pub(crate) fn file_list_of(cx: &mut Cx<'_>, files: Vec<Gc<Object>>) -> b::Result<Gc<Object>> {
    let handle = cx.rt.alloc_host_data(FileListState {
        files,
        ..FileListState::default()
    })?;
    Ok(cx.rt.new_host_object(cx.realm(), g::FILE_LIST, handle)?)
}

/// The engine's files of `list`, made now if the list has none; `None` if they are larger than
/// the files of an input can be. Nothing is copied before that is known.
fn chosen_of(rt: &mut Runtime, list: Gc<Object>) -> b::Result<Option<ChosenFiles>> {
    let state = state_of(rt, list)?;
    if let Some(chosen) = &state.chosen {
        return Ok(Some(Rc::clone(chosen)));
    }
    let objects = state.files.clone();
    let mut size = 0_u64;
    for file in &objects {
        if let Some(data) = blob_of(rt, (*file).into()) {
            let name = data.file.as_ref().map_or(0, |info| info.name.len());
            size = size
                .saturating_add(data.bytes.len())
                .saturating_add((name + data.kind.len()) as u64);
        }
    }
    if size > MAX_FILE_BYTES as u64 {
        return Ok(None);
    }
    let files = objects
        .iter()
        .filter_map(|file| blob_of(rt, (*file).into()));
    let chosen: ChosenFiles = files.map(chosen_file).collect();
    state_of(rt, list)?.chosen = Some(Rc::clone(&chosen));
    Ok(Some(chosen))
}

/// Changes the files of `list`, the list of a `DataTransfer`, to `files`. The inputs that
/// still have the list get them too (measured).
pub(crate) fn replace_files(
    cx: &mut Cx<'_>,
    list: Gc<Object>,
    files: Vec<Gc<Object>>,
) -> b::Result<()> {
    let state = state_of(cx.rt, list)?;
    state.files = files;
    // The old files live until the inputs have the new ones: those in both are not made again.
    let old = state.chosen.take();
    let inputs = std::mem::take(&mut state.inputs);
    for node in inputs {
        let has_list = side_object(cx.rt, node, Slot::Files)? == Some(list);
        let now = engine_mut(cx.rt)?.control_files(node);
        let same = |(now, old): (&ChosenFiles, &ChosenFiles)| {
            Rc::ptr_eq(now, old) || (now.is_empty() && old.is_empty())
        };
        if has_list && now.as_ref().zip(old.as_ref()).is_some_and(same) {
            give_files(cx, node, list)?;
        }
        cx.rt.check_time()?;
    }
    Ok(())
}

/// Gives the input `node` the files of `list`; none if they are too large.
fn give_files(cx: &mut Cx<'_>, node: NodeId, list: Gc<Object>) -> b::Result<()> {
    let Some(files) = chosen_of(cx.rt, list)? else {
        log::warn!("the files of a list need too much memory: the input has none");
        engine_mut(cx.rt)?.set_control_files(node, ChosenFiles::default());
        return Ok(());
    };
    engine_mut(cx.rt)?.set_control_files(node, files);
    // `input.files === list` from now on (measured).
    set_side_object(cx.rt, node, Slot::Files, list)?;
    state_of(cx.rt, list)?.inputs.insert(node);
    Ok(())
}

/// `input.files = list`.
pub(crate) fn set_files_of_input(cx: &mut Cx<'_>, node: NodeId, list: Value) -> b::Result<()> {
    if matches!(list, Value::Null | Value::Undefined) {
        return Ok(());
    }
    let Value::Object(list) = list else {
        return Err(no_list());
    };
    state_of(cx.rt, list).map_err(|_| no_list())?;
    give_files(cx, node, list)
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
    let first = files.as_deref().and_then(<[_]>::first);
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
