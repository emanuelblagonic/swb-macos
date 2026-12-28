//! `FileList`
//! (<https://w3c.github.io/FileAPI/#filelist-section>): swb has the interface
//! for `DataTransfer.files` only, and that list is always empty (there is no
//! drag and drop and no file input with `files` yet).

use swb_js::{Gc, GenericData, Object, Tracer};

use crate::bindings::{self as b, Cx, Platform};
use crate::generated as g;
use crate::state::WebState;

/// The state of a `FileList` object: no files.
#[derive(Debug, Default)]
pub(crate) struct FileListState;

impl GenericData for FileListState {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        size_of::<FileListState>()
    }
}

/// A list without files (`DataTransfer.files`).
pub(crate) fn empty_file_list(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
    let handle = cx.rt.alloc_host_data(FileListState)?;
    Ok(cx.rt.new_host_object(cx.realm(), g::FILE_LIST, handle)?)
}

impl g::file_list::FileListImpl for WebState {
    fn length(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<u32> {
        Ok(0)
    }

    fn index_count(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<u32> {
        Ok(0)
    }

    fn item(_cx: &mut Cx<'_>, _this: Platform, _index: u32) -> b::Result<Option<Gc<Object>>> {
        Ok(None)
    }
}
