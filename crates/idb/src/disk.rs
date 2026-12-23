//! The files of the databases (ADR 0069 section 4), and the thread that reads and writes
//! them.
//!
//! One file holds one database: a magic number, then frames. A frame is a length, a
//! checksum and a payload. The first frame says what the database is (storage key, name,
//! version), the second has its stores and indexes, and each other frame is what one
//! transaction changed. A frame counts only when it is whole, so a transaction is in the
//! file completely or not at all; a file that ends in the middle of a frame is cut there.
//! A version change and a file with much outdated data are written as a new file, which
//! then takes the place of the old one in one step.
//!
//! All jobs run in the order in which they were given, on one thread that sleeps when
//! there are none.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use crate::Error;
use crate::key::Key;
use crate::schema::{IndexInfo, Schema, StoreId, StoreInfo};
use crate::store::StoreData;
use crate::value::{KeyPath, Name, StoredValue, ValueOps};

const MAGIC: &[u8; 8] = b"swbidb01";
/// What the names of all formats start with: a file of a later format stays untouched.
const MAGIC_START: &[u8] = b"swbidb";
const FRAME_HEAD: usize = 8;
/// The size at which a new frame starts while a file is written whole.
const FRAME_SIZE: usize = 1 << 20;
/// The highest number of a file. A name with a greater one is not from this crate.
const MAX_NUMBER: u64 = 1 << 62;
/// The files that stay open.
const MAX_OPEN: usize = 32;

const PUT: u8 = 1;
const DELETE: u8 = 2;
const GENERATOR: u8 = 3;

/// What a database is: the first frame of its file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Identity {
    pub(crate) storage_key: Arc<str>,
    pub(crate) name: Name,
    pub(crate) version: u64,
}

/// The state of a store as a new file gets it.
pub(crate) struct Snapshot {
    pub(crate) store: StoreId,
    pub(crate) generator: u64,
    pub(crate) records: Vec<(Key, Arc<StoredValue>)>,
}

/// A database that was read.
pub(crate) struct Loaded {
    pub(crate) schema: Schema,
    pub(crate) stores: BTreeMap<StoreId, StoreData>,
    pub(crate) file_size: u64,
}

/// The work of the thread. `token` comes back in the report.
pub(crate) enum Job {
    /// Read which databases there are.
    Scan,
    /// Read the database of a file.
    Load { token: u64, file: u64 },
    /// Add the frame of a transaction to a file.
    Append {
        token: u64,
        file: u64,
        frame: Vec<u8>,
        sync: bool,
    },
    /// Write a file whole.
    Rewrite {
        token: u64,
        file: u64,
        identity: Identity,
        schema: Arc<Schema>,
        stores: Vec<Snapshot>,
    },
    /// Remove a file.
    Remove { token: u64, file: u64 },
    /// Remove all files, also those that this browser cannot read.
    RemoveAll,
    /// Say when all earlier jobs are done.
    Flush(Sender<()>),
}

/// What the thread did.
pub(crate) enum Report {
    /// The databases on the disk, and the highest number of a file, also of one that this
    /// browser cannot read.
    Scanned { found: Vec<Found>, last: u64 },
    /// A database, `None` if its file is damaged beyond use.
    Loaded {
        token: u64,
        result: Result<Option<Loaded>, Error>,
    },
    /// The new size of a file.
    Written {
        token: u64,
        result: Result<u64, Error>,
    },
    /// Whether a file is gone.
    Removed {
        token: u64,
        file: u64,
        result: Result<(), Error>,
    },
}

/// A database on the disk: the number of its file, what it is and the size of the file.
pub(crate) type Found = (u64, Identity, u64);

/// The thread.
pub(crate) struct Disk {
    jobs: Sender<Job>,
}

impl Disk {
    /// Starts the thread for the folder `dir`.
    pub(crate) fn start(
        dir: PathBuf,
        ops: &'static dyn ValueOps,
        report: impl Fn(Report) + Send + 'static,
    ) -> io::Result<Disk> {
        let (jobs, received) = mpsc::channel();
        let worker = Worker {
            dir,
            ops,
            open: HashMap::new(),
            sizes: HashMap::new(),
        };
        thread::Builder::new()
            .name("swb-idb".to_owned())
            .spawn(move || worker.run(&received, report))?;
        Ok(Disk { jobs })
    }

    pub(crate) fn send(&self, job: Job) {
        // The thread ends only with the sender.
        let _ = self.jobs.send(job);
    }

    /// Asks for a word when all jobs so far are done.
    pub(crate) fn flush(&self) -> Receiver<()> {
        let (done, wait) = mpsc::channel();
        self.send(Job::Flush(done));
        wait
    }
}

/// The time that the end of the browser waits for the disk.
pub(crate) const FLUSH_TIME: Duration = Duration::from_secs(10);

struct Worker {
    dir: PathBuf,
    ops: &'static dyn ValueOps,
    /// Files that are open for writing.
    open: HashMap<u64, File>,
    /// The valid bytes of the files that were read or written.
    sizes: HashMap<u64, u64>,
}

fn io_error(error: &io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::Quota,
        _ => Error::Unknown,
    }
}

impl Worker {
    fn run(mut self, jobs: &Receiver<Job>, report: impl Fn(Report)) {
        while let Ok(job) = jobs.recv() {
            match job {
                Job::Scan => {
                    let (found, last) = self.scan();
                    report(Report::Scanned { found, last });
                }
                Job::Load { token, file } => {
                    let result = self.load(file).map_err(|error| {
                        log::warn!("IndexedDB: cannot read database file {file}: {error}");
                        io_error(&error)
                    });
                    report(Report::Loaded { token, result });
                }
                Job::Append {
                    token,
                    file,
                    frame,
                    sync,
                } => {
                    let result = self.append(file, &frame, sync).map_err(|error| {
                        log::warn!("IndexedDB: cannot write database file {file}: {error}");
                        io_error(&error)
                    });
                    report(Report::Written { token, result });
                }
                Job::Rewrite {
                    token,
                    file,
                    identity,
                    schema,
                    stores,
                } => {
                    let result = self.rewrite(file, &identity, &schema, &stores);
                    let result = result.map_err(|error| {
                        log::warn!("IndexedDB: cannot write database file {file}: {error}");
                        io_error(&error)
                    });
                    report(Report::Written { token, result });
                }
                Job::Remove { token, file } => {
                    self.open.remove(&file);
                    let result = remove(&self.path(file)).map_err(|error| {
                        log::warn!("IndexedDB: cannot remove database file {file}: {error}");
                        io_error(&error)
                    });
                    if result.is_ok() {
                        self.sizes.remove(&file);
                    }
                    report(Report::Removed {
                        token,
                        file,
                        result,
                    });
                }
                Job::RemoveAll => self.remove_all(),
                Job::Flush(done) => {
                    let _ = done.send(());
                }
            }
        }
    }

    fn path(&self, file: u64) -> PathBuf {
        self.dir.join(format!("{file}.idb"))
    }

    /// The place of an older file for a database that has a newer one.
    fn aside(&self, file: u64) -> PathBuf {
        self.dir.join(format!("{file}.old"))
    }

    /// Puts an older file for a database aside. It is there when a start could not read it
    /// and the page made the database anew, so it can have the only copy of the data.
    fn put_aside(&self, file: u64) {
        let (from, to) = (self.path(file), self.aside(file));
        log::warn!("IndexedDB: {} is outdated and stays aside", from.display());
        // A file that cannot move stays: the next start tries again.
        if to.symlink_metadata().is_err()
            && let Err(error) = fs::rename(&from, &to)
        {
            log::warn!("IndexedDB: cannot rename {}: {error}", from.display());
        }
    }

    /// The number of a file with the name of a database file, or of one that is aside.
    fn number(&self, path: &Path) -> Option<u64> {
        let number = path.file_stem()?.to_str()?.parse().ok()?;
        let named = path == self.path(number) || path == self.aside(number);
        (number <= MAX_NUMBER && named).then_some(number)
    }

    /// Removes the files of all databases, whatever is in them.
    fn remove_all(&mut self) {
        self.open.clear();
        self.sizes.clear();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
            let unfinished = path.extension().is_some_and(|name| name == "tmp");
            if (unfinished || self.number(&path).is_some())
                && let Err(error) = remove(&path)
            {
                log::warn!("IndexedDB: cannot remove {}: {error}", path.display());
            }
        }
    }

    /// The databases of the folder, and the highest number of a file. Of two files for one
    /// database the later one counts and the other is put aside; files that were not
    /// finished and those without a usable first frame go. Files of a later format and those
    /// that cannot be read stay.
    fn scan(&mut self) -> (Vec<Found>, u64) {
        let mut last = 0;
        let mut found: BTreeMap<(Arc<str>, Name), Found> = BTreeMap::new();
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log::warn!("IndexedDB: cannot read {}: {error}", self.dir.display());
                }
                return (Vec::new(), last);
            }
        };
        let mut remove = Vec::new();
        for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
            if path.extension().is_some_and(|name| name == "tmp") {
                remove.push(path);
                continue;
            }
            let Some(number) = self.number(&path) else {
                continue;
            };
            last = last.max(number);
            if path == self.aside(number) {
                continue;
            }
            match identity(&path) {
                Ok(Header::Known(identity, size)) => {
                    let key = (identity.storage_key.clone(), identity.name.clone());
                    let other = found.get(&key).map(|(other, ..)| *other);
                    if other.is_some_and(|other| other > number) {
                        self.put_aside(number);
                    } else {
                        found.insert(key, (number, identity, size));
                        if let Some(other) = other {
                            self.put_aside(other);
                        }
                    }
                }
                Ok(Header::Damaged) => {
                    log::warn!("IndexedDB: {} is damaged and goes", path.display());
                    remove.push(path);
                }
                Ok(Header::Later) => {
                    log::warn!("IndexedDB: {} has a later format", path.display());
                }
                Err(error) => log::warn!("IndexedDB: cannot read {}: {error}", path.display()),
            }
        }
        for path in remove {
            let _ = fs::remove_file(path);
        }
        (found.into_values().collect(), last)
    }

    fn load(&mut self, file: u64) -> io::Result<Option<Loaded>> {
        let path = self.path(file);
        let handle = File::open(&path)?;
        let mut frames = Frames::new(handle)?;
        if frames.magic()? != Some(true) {
            return Ok(None);
        }
        let schema = match (frames.next()?, frames.next()?) {
            (Some(_), Some(schema)) => decode_schema(&mut Reader(&schema)),
            _ => None,
        };
        let Some(schema) = schema else {
            return Ok(None);
        };
        let mut stores: BTreeMap<StoreId, StoreData> = (schema.stores())
            .map(|(_, store)| (store.id, StoreData::default()))
            .collect();
        let mut good = frames.position;
        while let Some(frame) = frames.next()? {
            if apply(&mut Reader(&frame), &mut stores).is_none() {
                // The checksum fits but the content does not: nothing after it counts.
                break;
            }
            good = frames.position;
        }
        for (_, store) in schema.stores() {
            if let Some(data) = stores.get_mut(&store.id) {
                data.add_all_indexes(store, self.ops);
            }
        }
        if good < frames.size {
            log::warn!("IndexedDB: {} ends in a part of a frame", path.display());
            // Later frames overwrite it if this fails.
            if let Ok(handle) = OpenOptions::new().write(true).open(&path) {
                let _ = handle.set_len(good);
            }
        }
        self.sizes.insert(file, good);
        Ok(Some(Loaded {
            schema,
            stores,
            file_size: good,
        }))
    }

    fn append(&mut self, file: u64, frame: &[u8], sync: bool) -> io::Result<u64> {
        let Some(&size) = self.sizes.get(&file) else {
            return Err(io::Error::other("the file was not read"));
        };
        if !self.open.contains_key(&file) {
            if self.open.len() >= MAX_OPEN {
                self.open.clear();
            }
            step(&self.dir)?;
            let handle = OpenOptions::new().write(true).open(self.path(file))?;
            self.open.insert(file, handle);
        }
        let Some(handle) = self.open.get_mut(&file) else {
            return Err(io::Error::other("the file is not open"));
        };
        let dir = &self.dir;
        let write = |handle: &mut File| {
            handle.seek(SeekFrom::Start(size))?;
            write_frame(dir, handle, frame)?;
            if sync {
                step(dir)?;
                handle.sync_data()?;
            }
            Ok(())
        };
        if let Err(error) = write(handle) {
            // What was written of the frame goes, now or before the next one is written.
            let _ = handle.set_len(size);
            self.open.remove(&file);
            return Err(error);
        }
        let size = size + (FRAME_HEAD + frame.len()) as u64;
        self.sizes.insert(file, size);
        Ok(size)
    }

    fn rewrite(
        &mut self,
        file: u64,
        identity: &Identity,
        schema: &Schema,
        stores: &[Snapshot],
    ) -> io::Result<u64> {
        step(&self.dir)?;
        create_dir(&self.dir)?;
        if !self.sizes.contains_key(&file) && self.path(file).symlink_metadata().is_ok() {
            // A new database, and a file that the scan did not see.
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "another file has the number",
            ));
        }
        let path = self.dir.join(format!("{file}.tmp"));
        let written = write_whole(&self.dir, &path, identity, schema, stores).and_then(|size| {
            step(&self.dir)?;
            fs::rename(&path, self.path(file))?;
            Ok(size)
        });
        match written {
            Ok(size) => {
                self.open.remove(&file);
                self.sizes.insert(file, size);
                Ok(size)
            }
            Err(error) => {
                let _ = fs::remove_file(&path);
                Err(error)
            }
        }
    }
}

/// Lets a test make a step of the disk in the folder `dir` fail.
#[cfg(not(test))]
#[inline]
#[expect(clippy::unnecessary_wraps, reason = "only tests have failures")]
fn step(_dir: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
use faults::step;

/// Failures of the disk for the tests.
#[cfg(test)]
pub(crate) mod faults {
    use std::collections::BTreeMap;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// For a folder: the steps that still work, and how many fail after them.
    static FAULTS: Mutex<BTreeMap<PathBuf, (usize, usize)>> = Mutex::new(BTreeMap::new());

    /// Lets `count` steps in `dir` fail after `skip` steps that work.
    pub(crate) fn set(dir: &Path, skip: usize, count: usize) {
        FAULTS.lock().unwrap().insert(dir.to_owned(), (skip, count));
    }

    /// Ends the failures in `dir`; the number that did not happen.
    pub(crate) fn end(dir: &Path) -> usize {
        FAULTS
            .lock()
            .unwrap()
            .remove(dir)
            .map_or(0, |(_, count)| count)
    }

    pub(super) fn step(dir: &Path) -> io::Result<()> {
        match FAULTS.lock().unwrap().get_mut(dir) {
            Some((0, 0)) | None => Ok(()),
            Some((0, count)) => {
                *count -= 1;
                Err(io::ErrorKind::StorageFull.into())
            }
            Some((skip, _)) => {
                *skip -= 1;
                Ok(())
            }
        }
    }
}

/// Removes a file, or at least what is in it: an empty file is no database.
fn remove(path: &Path) -> io::Result<()> {
    let dir = path.parent().unwrap_or(path);
    match step(dir).and_then(|()| fs::remove_file(path)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => step(dir)
            .and_then(|()| OpenOptions::new().write(true).truncate(true).open(path))
            .map(drop)
            .map_err(|_| error),
        Ok(()) => Ok(()),
    }
}

/// Makes the folder, for the user alone.
fn create_dir(dir: &Path) -> io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn write_whole(
    dir: &Path,
    path: &Path,
    identity: &Identity,
    schema: &Schema,
    stores: &[Snapshot],
) -> io::Result<u64> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    step(dir)?;
    let mut file = BufWriter::new(options.open(path)?);
    file.write_all(MAGIC)?;
    let mut size = MAGIC.len();
    let mut write = |frame: &mut Writer| {
        size += FRAME_HEAD + frame.0.len();
        let written = write_frame(dir, &mut file, &frame.0);
        frame.0.clear();
        written
    };
    let mut frame = Writer::default();
    encode_identity(&mut frame, identity);
    write(&mut frame)?;
    encode_schema(&mut frame, schema);
    write(&mut frame)?;
    for store in stores {
        frame.generator(store.store, store.generator);
        for (key, value) in &store.records {
            frame.record(store.store, key, value);
            if frame.0.len() >= FRAME_SIZE {
                write(&mut frame)?;
            }
        }
    }
    if !frame.0.is_empty() {
        write(&mut frame)?;
    }
    file.flush()?;
    step(dir)?;
    // The new file must be whole before it takes the place of the old one.
    file.get_ref().sync_all()?;
    Ok(size as u64)
}

fn write_frame(dir: &Path, file: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    let length = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the frame is too large"))?;
    file.write_all(&length.to_le_bytes())?;
    file.write_all(&crc32fast::hash(payload).to_le_bytes())?;
    step(dir)?;
    file.write_all(payload)
}

enum Header {
    Known(Identity, u64),
    Damaged,
    /// A format that this browser does not know.
    Later,
}

fn identity(path: &Path) -> io::Result<Header> {
    let mut frames = Frames::new(File::open(path)?)?;
    match frames.magic()? {
        Some(true) => {}
        Some(false) => return Ok(Header::Later),
        None => return Ok(Header::Damaged),
    }
    let size = frames.size;
    Ok(frames
        .next()?
        .and_then(|frame| decode_identity(&mut Reader(&frame)))
        .map_or(Header::Damaged, |identity| Header::Known(identity, size)))
}

/// The frames of a file.
struct Frames {
    file: BufReader<File>,
    size: u64,
    /// The bytes of the whole frames so far.
    position: u64,
}

impl Frames {
    fn new(file: File) -> io::Result<Frames> {
        Ok(Frames {
            size: file.metadata()?.len(),
            file: BufReader::with_capacity(1 << 16, file),
            position: 0,
        })
    }

    /// Reads exactly `count` bytes, `None` if the file has fewer.
    fn read(&mut self, count: usize) -> io::Result<Option<Vec<u8>>> {
        // The size of the file bounds what a damaged length allocates.
        if self.position + count as u64 > self.size {
            return Ok(None);
        }
        let mut bytes = vec![0; count];
        match self.file.read_exact(&mut bytes) {
            Ok(()) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Whether the file has this format; `None` if it has none.
    fn magic(&mut self) -> io::Result<Option<bool>> {
        let magic = self.read(MAGIC.len())?;
        self.position = MAGIC.len() as u64;
        Ok(match magic {
            Some(magic) if magic == MAGIC => Some(true),
            Some(magic) if magic.starts_with(MAGIC_START) => Some(false),
            _ => None,
        })
    }

    /// The payload of the next frame; `None` at the end and at a part of a frame.
    fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        let Some(head) = self.read(FRAME_HEAD)? else {
            return Ok(None);
        };
        let mut head = Reader(&head);
        let (Some(length), Some(sum)) = (head.u32(), head.u32()) else {
            return Ok(None);
        };
        let whole = (FRAME_HEAD + length as usize) as u64;
        if self.position + whole > self.size {
            return Ok(None);
        }
        let Some(payload) = self.read(length as usize)? else {
            return Ok(None);
        };
        if crc32fast::hash(&payload) != sum {
            return Ok(None);
        }
        self.position += whole;
        Ok(Some(payload))
    }
}

/// A change of a store in the frame of a transaction.
enum Edit {
    Put(Key, StoredValue),
    Delete(Key),
    Generator(u64),
}

/// Applies the frame of a transaction to the stores; `None`, without a change, if it makes
/// no sense.
fn apply(frame: &mut Reader<'_>, stores: &mut BTreeMap<StoreId, StoreData>) -> Option<()> {
    let mut edits = Vec::new();
    while !frame.0.is_empty() {
        let what = frame.u8()?;
        let store = frame.u64()?;
        if !stores.contains_key(&store) {
            return None;
        }
        let edit = match what {
            PUT => Edit::Put(Key::from_bytes(frame.bytes()?)?, frame.value()?),
            DELETE => Edit::Delete(Key::from_bytes(frame.bytes()?)?),
            GENERATOR => Edit::Generator(frame.u64()?),
            _ => return None,
        };
        edits.push((store, edit));
    }
    for (store, edit) in edits {
        let Some(store) = stores.get_mut(&store) else {
            continue;
        };
        match edit {
            Edit::Put(key, value) => store.load(key, value),
            Edit::Delete(key) => store.unload(&key),
            Edit::Generator(next) => store.set_generator(next),
        }
    }
    Some(())
}

/// Writes numbers in little-endian order and bytes after their length.
#[derive(Default)]
pub(crate) struct Writer(pub(crate) Vec<u8>);

impl Writer {
    fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    fn u32(&mut self, value: usize) {
        // A length above 4 GiB is above every budget; the frame then has no valid content
        // and `write_frame` refuses it.
        let value = u32::try_from(value).unwrap_or(u32::MAX);
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.u32(bytes.len());
        self.0.extend_from_slice(bytes);
    }

    fn name(&mut self, name: &[u16]) {
        self.u32(name.len());
        for unit in name {
            self.0.extend_from_slice(&unit.to_le_bytes());
        }
    }

    fn path(&mut self, path: Option<&KeyPath>) {
        match path {
            None => self.u8(0),
            Some(KeyPath::One(path)) => {
                self.u8(1);
                self.name(path);
            }
            Some(KeyPath::Many(paths)) => {
                self.u8(2);
                self.u32(paths.len());
                for path in paths {
                    self.name(path);
                }
            }
        }
    }

    /// A record as a transaction left it.
    pub(crate) fn record(&mut self, store: StoreId, key: &Key, value: &StoredValue) {
        self.u8(PUT);
        self.u64(store);
        self.bytes(key.bytes());
        self.bytes(&value.bytes);
        self.u32(value.parts.len());
        for part in &value.parts {
            self.bytes(part);
        }
    }

    /// A record that a transaction removed.
    pub(crate) fn removed(&mut self, store: StoreId, key: &Key) {
        self.u8(DELETE);
        self.u64(store);
        self.bytes(key.bytes());
    }

    /// The number that a key generator gives next.
    pub(crate) fn generator(&mut self, store: StoreId, next: u64) {
        self.u8(GENERATOR);
        self.u64(store);
        self.u64(next);
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let length = self.u32()? as usize;
        self.take(length)
    }

    fn name(&mut self) -> Option<Name> {
        let length = (self.u32()? as usize).checked_mul(2)?;
        let (units, _) = self.take(length)?.as_chunks::<2>();
        Some(units.iter().map(|unit| u16::from_le_bytes(*unit)).collect())
    }

    #[allow(
        clippy::option_option,
        reason = "no path and bytes that are no path are different answers"
    )]
    fn path(&mut self) -> Option<Option<KeyPath>> {
        Some(match self.u8()? {
            0 => None,
            1 => Some(KeyPath::One(self.name()?)),
            2 => {
                let count = self.u32()?;
                Some(KeyPath::Many(
                    (0..count).map(|_| self.name()).collect::<Option<_>>()?,
                ))
            }
            _ => return None,
        })
    }

    fn value(&mut self) -> Option<StoredValue> {
        let bytes = self.bytes()?.to_vec();
        let count = self.u32()?;
        let parts = (0..count).map(|_| Some(Arc::new(self.bytes()?.to_vec())));
        Some(StoredValue {
            bytes,
            parts: parts.collect::<Option<_>>()?,
        })
    }
}

fn encode_identity(frame: &mut Writer, identity: &Identity) {
    frame.bytes(identity.storage_key.as_bytes());
    frame.name(&identity.name);
    frame.u64(identity.version);
}

fn decode_identity(frame: &mut Reader<'_>) -> Option<Identity> {
    let identity = Identity {
        storage_key: std::str::from_utf8(frame.bytes()?).ok()?.into(),
        name: frame.name()?,
        version: frame.u64()?,
    };
    (identity.version > 0).then_some(identity)
}

fn encode_schema(frame: &mut Writer, schema: &Schema) {
    frame.u64(schema.next);
    frame.u32(schema.len());
    for (name, store) in schema.stores() {
        frame.name(name);
        frame.u64(store.id);
        frame.path(store.key_path.as_ref());
        frame.u8(store.auto_increment.into());
        frame.u32(store.indexes.len());
        for (name, index) in &store.indexes {
            frame.name(name);
            frame.u64(index.id);
            frame.path(Some(&index.key_path));
            frame.u8(u8::from(index.multi_entry) | u8::from(index.unique) << 1);
        }
    }
}

fn decode_schema(frame: &mut Reader<'_>) -> Option<Schema> {
    let mut schema = Schema::default();
    schema.next = frame.u64()?;
    for _ in 0..frame.u32()? {
        let name = frame.name()?;
        let mut store = StoreInfo {
            id: frame.u64()?,
            key_path: frame.path()?,
            auto_increment: frame.u8()? != 0,
            indexes: BTreeMap::new(),
        };
        for _ in 0..frame.u32()? {
            let name = frame.name()?;
            let id = frame.u64()?;
            let key_path = frame.path()??;
            let flags = frame.u8()?;
            store.indexes.insert(
                name,
                IndexInfo {
                    id,
                    key_path,
                    multi_entry: flags & 1 != 0,
                    unique: flags & 2 != 0,
                },
            );
        }
        if store.id >= schema.next || schema.store_by_id(store.id).is_some() {
            return None;
        }
        schema.insert(name, store);
    }
    Some(schema)
}
