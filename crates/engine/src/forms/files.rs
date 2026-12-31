//! The files of file inputs
//! (<https://html.spec.whatwg.org/multipage/input.html#file-upload-state-(type=file)>).
//!
//! The user chooses them in a panel of the front end ([`FileRequest`]), or a
//! script sets `input.files`. Their bytes are read when they are chosen and
//! shared by the control, the `File` objects and the submission.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use swb_dom::{Document, NodeId};
use swb_web::{ChosenFile, ChosenFiles, MAX_FILE_BYTES};

use super::{ControlType, Forms, InputType};

/// The most files of an input.
const MAX_FILES: usize = 10_000;

/// The files of the file inputs of a document that have some, also of the inputs
/// outside the document: pages make one for a click and then forget it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Files {
    /// The files, with the time of the change (a counter).
    map: HashMap<NodeId, (u64, ChosenFiles)>,
    time: u64,
    /// The memory of the files.
    held: Held,
}

/// The memory that the files of inputs hold. Several inputs can share a file, and several files
/// can share their bytes.
#[derive(Clone, Debug, Default)]
struct Held {
    /// The number of holders for the address of a file or of its bytes.
    holders: HashMap<*const (), usize>,
    /// The bytes of `holders`.
    bytes: usize,
}

impl Held {
    /// The parts of `file`: their address and size.
    fn parts(file: &Arc<ChosenFile>) -> [(*const (), usize); 2] {
        let data = file.data.len();
        [
            (Arc::as_ptr(file).cast(), file.size() - data),
            (Arc::as_ptr(&file.data).cast(), data),
        ]
    }

    fn take(&mut self, file: &Arc<ChosenFile>) {
        for (part, size) in Held::parts(file) {
            let holders = self.holders.entry(part).or_insert(0);
            if *holders == 0 {
                self.bytes += size;
            }
            *holders += 1;
        }
    }

    fn release(&mut self, file: &Arc<ChosenFile>) {
        for (part, size) in Held::parts(file) {
            if let Entry::Occupied(mut holders) = self.holders.entry(part) {
                *holders.get_mut() -= 1;
                if *holders.get() == 0 {
                    holders.remove();
                    self.bytes -= size;
                }
            }
        }
    }
}

impl Files {
    /// True if a control that left the arena `dom` has files here.
    pub(super) fn has_gone(&self, dom: &Document) -> bool {
        self.map.keys().any(|node| !dom.has(*node))
    }

    /// Forgets the controls that left the arena `dom`.
    pub(super) fn drop_gone(&mut self, dom: &Document) {
        let gone: Vec<NodeId> = self.map.keys().filter(|n| !dom.has(**n)).copied().collect();
        for node in gone {
            self.remove(node);
        }
    }

    /// The control `node` has no files any more.
    fn remove(&mut self, node: NodeId) {
        let Some((_, files)) = self.map.remove(&node) else {
            return;
        };
        for file in &*files {
            self.held.release(file);
        }
    }

    fn insert(&mut self, node: NodeId, files: ChosenFiles) {
        self.remove(node);
        for file in &*files {
            self.held.take(file);
        }
        self.time += 1;
        if !files.is_empty() {
            self.map.insert(node, (self.time, files));
        }
    }

    /// Drops the oldest files of inputs outside the document, except those of `node`,
    /// while there are too many bytes. False if there still are.
    fn make_room(&mut self, doc: &Document, node: NodeId) -> bool {
        if self.held.bytes <= MAX_FILE_BYTES {
            return true;
        }
        let mut old: Vec<(u64, NodeId)> = self
            .map
            .iter()
            .filter(|(other, _)| **other != node && !doc.is_connected(**other))
            .map(|(other, (time, _))| (*time, *other))
            .collect();
        old.sort_unstable();
        for (_, other) in old {
            self.remove(other);
            if self.held.bytes <= MAX_FILE_BYTES {
                return true;
            }
        }
        false
    }
}

impl Forms {
    /// The files of `node`.
    pub(crate) fn files(&self, node: NodeId) -> ChosenFiles {
        let files = self.files.map.get(&node);
        files.map(|(_, files)| Rc::clone(files)).unwrap_or_default()
    }

    /// Sets the files of the file input `node`, which can be outside the
    /// document. False if they are too large: then it has none.
    pub(crate) fn set_files(&mut self, doc: &Document, node: NodeId, files: ChosenFiles) -> bool {
        let all = Rc::make_mut(&mut self.files);
        let size: usize = files.iter().map(|file| file.size()).sum();
        let fits = files.len() <= MAX_FILES && size <= MAX_FILE_BYTES && {
            all.insert(node, files);
            all.make_room(doc, node)
        };
        if !fits {
            all.remove(node);
        }
        self.show_files(node);
        fits
    }

    /// The input `node` has another type now, or it is reset: it loses its files.
    pub(crate) fn drop_files(&mut self, node: NodeId) {
        if self.files.map.contains_key(&node) {
            Rc::make_mut(&mut self.files).remove(node);
        }
        self.show_files(node);
    }

    /// Gives the state of `node` its files.
    fn show_files(&mut self, node: NodeId) {
        let files = self.files(node);
        if let Some(state) = self.get_mut(node) {
            state.files = files;
        }
    }

    /// Takes the files of the states before a rebuild.
    pub(super) fn take_files(&mut self, old: &Rc<Files>) {
        self.files = Rc::clone(old);
        for (node, (_, files)) in &old.map {
            if let Some(state) = self.controls.get_mut(node)
                && state.ty == ControlType::Input(InputType::File)
            {
                state.files = Rc::clone(files);
            }
        }
    }
}

/// The `value` of a file input: the path is not for the page to see.
/// <https://html.spec.whatwg.org/multipage/input.html#dom-input-value-filename>
pub(crate) fn file_value(files: &[Arc<ChosenFile>]) -> String {
    match files.first() {
        Some(file) => format!("C:\\fakepath\\{}", file.name),
        None => String::new(),
    }
}

/// What the front end asks the user for ([`Page::take_file_request`](crate::Page::take_file_request)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRequest {
    /// The user may choose several files.
    pub multiple: bool,
    /// The kinds of files that the page wants, in lower case: an extension with
    /// its dot, a MIME type, or `audio/*`, `video/*`, `image/*`. Empty: all. A
    /// hint only: the user can choose another file.
    pub accept: Vec<String>,
}

impl FileRequest {
    pub(crate) fn of(doc: &Document, input: NodeId) -> Option<FileRequest> {
        let e = doc.element(input)?;
        let accept = e.attr("accept").unwrap_or_default().split(',');
        Some(FileRequest {
            multiple: e.has_attr("multiple"),
            accept: accept
                .map(|kind| kind.trim().to_ascii_lowercase())
                .filter(|kind| !kind.is_empty())
                .take(100)
                .collect(),
        })
    }

    /// The extensions (without the dot) of the files with the MIME type `kind`.
    pub fn extensions_of(kind: &str) -> impl Iterator<Item = &'static str> {
        TYPES
            .iter()
            .filter(move |known| known.1 == kind)
            .map(|known| known.0)
    }
}

/// Reads the files at `paths` for a file input. An error if one cannot be read or is larger
/// than a `Blob` can be, or if all are larger than a page can have.
pub fn read_files(paths: &[PathBuf]) -> io::Result<Vec<ChosenFile>> {
    let mut left = MAX_FILE_BYTES as u64;
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let file = read_file(path, left).map_err(|e| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            io::Error::new(e.kind(), format!("{name}: {e}"))
        })?;
        left -= file.data.len() as u64;
        files.push(file);
    }
    Ok(files)
}

/// Reads the file at `path`, of `left` bytes at the most.
fn read_file(path: &Path, left: u64) -> io::Result<ChosenFile> {
    // Not a pipe or a device: reading it might not end.
    let metadata = std::fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::other("this is not a file"));
    }
    let limit = left.min(swb_web::MAX_BLOB_BYTES);
    let mut data = Vec::new();
    // One byte more shows a file that is too large, also one that grows now.
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(io::Error::other(format!(
            "swb can give a page files of {} MB, and {} MB in all",
            swb_web::MAX_BLOB_BYTES >> 20,
            MAX_FILE_BYTES >> 20
        )));
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let modified = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
    Ok(ChosenFile {
        content_type: mime_type(&name).to_owned(),
        name: name.into_owned(),
        last_modified: modified.as_millis().try_into().unwrap_or(0),
        data: Arc::new(data),
    })
}

/// The MIME type for the extension of `name`; empty for one that is not in
/// [`TYPES`].
fn mime_type(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    let known = |known: &&(&str, &str)| known.0.eq_ignore_ascii_case(extension);
    TYPES.iter().find(known).map_or("", |known| known.1)
}

/// The extensions of files and their MIME types: those that pages ask for.
const TYPES: &[(&str, &str)] = &[
    ("aac", "audio/aac"),
    ("avif", "image/avif"),
    ("bmp", "image/bmp"),
    ("css", "text/css"),
    ("csv", "text/csv"),
    ("doc", "application/msword"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    ("epub", "application/epub+zip"),
    ("flac", "audio/flac"),
    ("gif", "image/gif"),
    ("gz", "application/x-gzip"),
    ("heic", "image/heic"),
    ("heif", "image/heif"),
    ("htm", "text/html"),
    ("html", "text/html"),
    ("ico", "image/x-icon"),
    ("ics", "text/calendar"),
    ("jpeg", "image/jpeg"),
    ("jpg", "image/jpeg"),
    ("js", "text/javascript"),
    ("mjs", "text/javascript"),
    ("json", "application/json"),
    ("m4a", "audio/x-m4a"),
    ("m4v", "video/x-m4v"),
    ("md", "text/markdown"),
    ("mkv", "video/x-matroska"),
    ("mov", "video/quicktime"),
    ("mp3", "audio/mpeg"),
    ("mp4", "video/mp4"),
    ("odt", "application/vnd.oasis.opendocument.text"),
    ("ogg", "audio/ogg"),
    ("otf", "font/otf"),
    ("pdf", "application/pdf"),
    ("png", "image/png"),
    ("ppt", "application/vnd.ms-powerpoint"),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("rtf", "text/rtf"),
    ("svg", "image/svg+xml"),
    ("tar", "application/x-tar"),
    ("tif", "image/tiff"),
    ("tiff", "image/tiff"),
    ("ttf", "font/ttf"),
    ("txt", "text/plain"),
    ("wasm", "application/wasm"),
    ("wav", "audio/wav"),
    ("webm", "video/webm"),
    ("webp", "image/webp"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("xls", "application/vnd.ms-excel"),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    ("xml", "text/xml"),
    ("zip", "application/zip"),
];
