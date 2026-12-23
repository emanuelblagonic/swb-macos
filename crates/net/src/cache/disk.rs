//! The part of the HTTP cache that is on the disk (ADR 0172 section 4): one
//! file per response in a folder of the profile.
//!
//! - **Threads.** A thread of the cache writes and removes files
//!   ([`Disk::put`], [`Disk::remove`] only note what is to do); the threads
//!   that load resources read them. The page's thread does neither. An idle
//!   cache uses no CPU: the thread waits for work.
//!   No lock is held during work with a file, except for the empty mark of a
//!   clear: nobody waits for the files but [`Disk::flush`].
//! - **One state.** What waits for the thread is in [`State::pending`], one
//!   entry per file, the last one counts; a lookup looks there first. A file
//!   appears under its name only when it is complete (a rename).
//! - **Files.** The name is the SHA-256 of the key. A file has [`MAGIC`], the
//!   lengths of the two parts, a header in JSON with the key, the body, and the
//!   SHA-256 of all that. A file that is damaged, cut or of another key is a
//!   miss, and it is removed. Only the user can read the files.
//! - **Clear.** [`Disk::clear`] closes the folder for lookups at once. The thread
//!   opens it again when no old file is left; if it cannot remove them, the
//!   folder stays closed. A mark beside the folder ([`mark_of`]) lets the next
//!   browser go on with a clear that did not end.
//! - **Limits.** The files take at most [`MAX_BYTES`], less if the disk has
//!   little space ([`allowed_bytes`]), and are at most [`MAX_FILES`]; the least
//!   recently used go first (the time of the last change of the file, which a
//!   use sets). At most [`MAX_PENDING_BYTES`] of bodies wait for the thread; a
//!   response past that is not written.
//! - One browser uses the folder at a time: the profile has a lock.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use super::{Stored, policy};

/// The first bytes of a file; another version of the format has others.
const MAGIC: &[u8; 8] = b"swbhttp1";
/// The magic and the lengths of the header (4 bytes) and of the body (8).
const START: usize = 8 + 4 + 8;
/// The length of the checksum at the end.
const CHECKSUM: usize = 32;
/// The most bytes of a header.
const MAX_HEADER: usize = 1 << 20;
/// The most bytes of all files.
const MAX_BYTES: u64 = 512 << 20;
/// The part of the free space of the disk that the files may take.
const PART_OF_FREE: u64 = 20;
/// The most files.
const MAX_FILES: usize = 50_000;
/// The most bytes of bodies that wait for the thread.
const MAX_PENDING_BYTES: usize = 64 << 20;
/// The files that are written between two looks at the free space.
const CHECK_EVERY: u32 = 64;
/// The space that a file takes is a multiple of this.
const BLOCK: u64 = 4096;

/// The header of a file.
#[derive(Serialize, Deserialize)]
struct Header {
    key: String,
    url: String,
    status: u16,
    headers: Vec<(String, String)>,
    request_time: u64,
    response_time: u64,
    vary: Option<String>,
    personal: bool,
}

/// What the thread has to do with one file.
enum Work {
    Write(String, Arc<Stored>),
    Remove,
}

#[derive(Default)]
struct State {
    pending: HashMap<String, Work>,
    /// The names in `pending`, in order.
    queue: VecDeque<String>,
    /// The bytes of the bodies in `pending`.
    bytes: usize,
    /// The files that were used; the thread notes it with its next work.
    used: HashSet<String>,
    /// The files are those of a cleared cache: no lookup reads them, and the
    /// thread removes them.
    cleared: bool,
    /// The thread could not remove them: nothing is written either, until the
    /// next clear.
    broken: bool,
    /// The number of clears: a lookup that reads a file meanwhile has nothing.
    clears: u64,
    /// The browser ends.
    closed: bool,
}

impl State {
    fn has_work(&self) -> bool {
        !self.queue.is_empty() || (self.cleared && !self.broken)
    }

    fn set(&mut self, name: String, work: Work) {
        if let Work::Write(_, stored) = &work {
            self.bytes += stored.body.len();
        }
        match self.pending.insert(name.clone(), work) {
            Some(Work::Write(_, old)) => self.bytes -= old.body.len(),
            Some(Work::Remove) => {}
            None => self.queue.push_back(name),
        }
    }

    fn unset(&mut self, name: &str) {
        if let Some(Work::Write(_, old)) = self.pending.remove(name) {
            self.bytes -= old.body.len();
        }
    }
}

/// The files, as the thread knows them.
#[derive(Default)]
struct Files {
    /// The size and the last use of each file.
    known: HashMap<String, (u64, SystemTime)>,
    order: BTreeSet<(SystemTime, String)>,
    total: u64,
    /// The most bytes now.
    allowed: u64,
    /// The writes until the next look at the free space.
    until_check: u32,
}

impl Files {
    fn note(&mut self, name: &str, size: u64, used: SystemTime) {
        self.forget(name);
        self.known.insert(name.to_owned(), (size, used));
        self.order.insert((used, name.to_owned()));
        self.total += size;
    }

    fn forget(&mut self, name: &str) {
        if let Some((size, used)) = self.known.remove(name) {
            self.order.remove(&(used, name.to_owned()));
            self.total -= size;
        }
    }

    /// Takes a file out that has to go.
    fn next_to_go(&mut self) -> Option<String> {
        if self.total <= self.allowed && self.known.len() <= MAX_FILES {
            return None;
        }
        let (_, name) = self.order.first()?.clone();
        self.forget(&name);
        Some(name)
    }
}

struct Shared {
    dir: PathBuf,
    /// The most bytes of a body.
    entry: usize,
    state: Mutex<State>,
    /// Signalled when there is work, and when there is none any more.
    changed: Condvar,
}

/// The cache on the disk: see the module comment.
pub(super) struct Disk {
    shared: Arc<Shared>,
}

/// The name of the file for a key.
fn name_of(key: &str) -> String {
    policy::hex(&Sha256::digest(key.as_bytes()))
}

fn is_name(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Disk {
    /// Opens or makes the folder `dir` and starts the thread. `entry`: the
    /// most bytes of a body.
    pub(super) fn open(dir: &Path, entry: usize) -> io::Result<Disk> {
        make_folder(dir)?;
        let shared = Arc::new(Shared {
            dir: dir.to_owned(),
            entry,
            state: Mutex::new(State {
                cleared: mark_of(dir).exists(),
                ..State::default()
            }),
            changed: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("swb-http-cache".to_owned())
            .spawn(move || worker.run())?;
        Ok(Disk { shared })
    }

    /// The response for `key`.
    pub(super) fn get(&self, key: &str) -> Option<Arc<Stored>> {
        let name = name_of(key);
        let clears = {
            let state = self.shared.state();
            match state.pending.get(&name) {
                Some(Work::Write(_, stored)) => return Some(Arc::clone(stored)),
                Some(Work::Remove) => return None,
                None if state.cleared => return None,
                None => state.clears,
            }
        };
        match self.shared.read(&name, key) {
            Ok(Some(stored)) => {
                let mut state = self.shared.state();
                if state.clears != clears {
                    return None;
                }
                state.used.insert(name);
                Some(Arc::new(stored))
            }
            Ok(None) => None,
            Err(error) => {
                log::warn!("a damaged file in the HTTP cache: {error}");
                self.remove(key);
                None
            }
        }
    }

    /// Notes that the response for `key` was used from memory.
    pub(super) fn touch(&self, key: &str) {
        let mut state = self.shared.state();
        if state.used.len() < MAX_FILES {
            state.used.insert(name_of(key));
        }
    }

    /// Writes `stored` soon.
    pub(super) fn put(&self, key: &str, stored: Arc<Stored>) {
        let mut state = self.shared.state();
        if state.broken {
            return;
        }
        let work = if state.bytes + stored.body.len() > MAX_PENDING_BYTES {
            // The old file must not stay.
            Work::Remove
        } else {
            Work::Write(key.to_owned(), stored)
        };
        state.set(name_of(key), work);
        self.shared.changed.notify_all();
    }

    /// Removes the file of `key` soon.
    pub(super) fn remove(&self, key: &str) {
        let mut state = self.shared.state();
        if !state.broken {
            state.set(name_of(key), Work::Remove);
            self.shared.changed.notify_all();
        }
    }

    /// Forgets everything: see the module comment.
    pub(super) fn clear(&self) {
        let mut state = self.shared.state();
        // Before anything else, so that the next browser does not serve the files
        // if this one ends now. Under the lock: the thread removes it.
        if let Err(error) = File::create(mark_of(&self.shared.dir)) {
            log::warn!("cannot mark the HTTP cache as cleared: {error}");
        }
        *state = State {
            cleared: true,
            clears: state.clears + 1,
            closed: state.closed,
            ..State::default()
        };
        self.shared.changed.notify_all();
    }

    /// Waits until the files are written, at most for `time`.
    pub(super) fn flush(&self, time: Duration) {
        let end = Instant::now() + time;
        let mut state = self.shared.state();
        while state.has_work() {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                log::warn!("the HTTP cache is not written completely");
                return;
            }
            let waited = self.shared.changed.wait_timeout(state, left);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.shared.state().closed = true;
        self.shared.changed.notify_all();
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The thread of the cache.
    fn run(&self) {
        self.remove_trash();
        let mut files = Files::default();
        if !self.state().cleared {
            self.scan(&mut files);
        }
        loop {
            let cleared = {
                let mut state = self.state();
                while !state.has_work() && !state.closed {
                    state = self
                        .changed
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                if !state.has_work() {
                    return;
                }
                state.cleared
            };
            if cleared {
                self.remove_all(&mut files);
            } else {
                self.work(&mut files);
            }
            self.changed.notify_all();
        }
    }

    /// Removes the files of a cleared cache and opens the folder again.
    fn remove_all(&self, files: &mut Files) {
        *files = Files::default();
        let trash = trash_name(&self.dir);
        let empty = match fs::rename(&self.dir, &trash) {
            Ok(()) => make_folder(&self.dir),
            Err(error) if error.kind() == io::ErrorKind::NotFound => make_folder(&self.dir),
            // One by one, then.
            Err(_) => remove_files(&self.dir),
        };
        match empty {
            Ok(()) => {
                self.look_at_space(files);
                // A second clear meanwhile has nothing more to remove.
                let mut state = self.state();
                let _ = fs::remove_file(mark_of(&self.dir));
                state.cleared = false;
            }
            Err(error) => {
                log::warn!("cannot clear the HTTP cache, it stays in memory: {error}");
                let mut state = self.state();
                *state = State {
                    cleared: true,
                    broken: true,
                    clears: state.clears,
                    closed: state.closed,
                    ..State::default()
                };
            }
        }
        remove_folder(&trash);
    }

    /// One step of the thread. The state shows the work until it is done.
    fn work(&self, files: &mut Files) {
        let (used, next) = {
            let mut state = self.state();
            let next = state.queue.front().cloned().map(|name| {
                let work = match state.pending.get(&name) {
                    Some(Work::Write(key, stored)) => Some((key.clone(), Arc::clone(stored))),
                    _ => None,
                };
                (name, work)
            });
            (std::mem::take(&mut state.used), next)
        };
        let now = SystemTime::now();
        for name in used {
            if let Some(&(size, _)) = files.known.get(&name) {
                files.note(&name, size, now);
                let file = File::options().append(true).open(self.dir.join(&name));
                let _ = file.and_then(|file| file.set_modified(now));
            }
        }
        let Some((name, work)) = next else {
            return;
        };
        match &work {
            Some((key, stored)) => self.write(files, &name, key, stored),
            None => self.delete(files, &name),
        }
        let mut state = self.state();
        // A cleared cache has neither, and other work may be there now.
        let done = match (state.pending.get(&name), &work) {
            (Some(Work::Write(_, now)), Some((_, stored))) => Arc::ptr_eq(now, stored),
            (Some(Work::Remove), None) => true,
            _ => false,
        };
        if done {
            state.unset(&name);
        }
        if state.queue.front() == Some(&name) {
            state.queue.pop_front();
            if state.pending.contains_key(&name) {
                state.queue.push_back(name);
            }
        }
    }

    /// Removes the folders of a clear that did not end.
    fn remove_trash(&self) {
        let Some(parent) = self.dir.parent() else {
            return;
        };
        for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
            if is_trash(&self.dir, &entry.path()) {
                remove_folder(&entry.path());
            }
        }
    }

    /// Reads the folder: the sizes and the times, not the files.
    fn scan(&self, files: &mut Files) {
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let data = entry.metadata().ok().filter(fs::Metadata::is_file);
            match data {
                Some(data) if is_name(&name) => {
                    let used = data.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    files.note(&name, on_disk(data.len()), used);
                }
                // A file that was not finished.
                Some(_) => {
                    let _ = fs::remove_file(entry.path());
                }
                None => {}
            }
        }
        self.look_at_space(files);
        self.make_room(files);
        log::debug!(
            "HTTP cache: {} files, {} of {} bytes",
            files.known.len(),
            files.total,
            files.allowed
        );
    }

    fn look_at_space(&self, files: &mut Files) {
        files.until_check = CHECK_EVERY;
        files.allowed = allowed_bytes(free_bytes(&self.dir), files.total);
    }

    fn make_room(&self, files: &mut Files) {
        while let Some(name) = files.next_to_go() {
            let _ = fs::remove_file(self.dir.join(name));
        }
    }

    fn delete(&self, files: &mut Files, name: &str) {
        files.forget(name);
        if let Err(error) = fs::remove_file(self.dir.join(name))
            && error.kind() != io::ErrorKind::NotFound
        {
            log::warn!("cannot remove a file of the HTTP cache: {error}");
        }
    }

    fn write(&self, files: &mut Files, name: &str, key: &str, stored: &Stored) {
        if files.until_check == 0 {
            self.look_at_space(files);
        }
        files.until_check = files.until_check.saturating_sub(1);
        let size = match self.write_file(name, key, stored) {
            Ok(size) => size,
            Err(error) => {
                // The old file must not stay for the new response.
                log::warn!("cannot write to the HTTP cache: {error}");
                self.delete(files, name);
                files.until_check = 0;
                return;
            }
        };
        files.note(name, on_disk(size), SystemTime::now());
        self.make_room(files);
    }

    fn write_file(&self, name: &str, key: &str, stored: &Stored) -> io::Result<u64> {
        let header = Header {
            key: key.to_owned(),
            url: stored.url.as_str().to_owned(),
            status: stored.status,
            headers: stored
                .headers
                .iter()
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
            request_time: stored.request_time,
            response_time: stored.response_time,
            vary: stored.vary.clone(),
            personal: stored.personal,
        };
        let header = serde_json::to_vec(&header)?;
        if header.len() > MAX_HEADER {
            return Err(io::Error::other("the header is too long"));
        }
        let mut start = MAGIC.to_vec();
        start.extend_from_slice(&(header.len() as u32).to_le_bytes());
        start.extend_from_slice(&(stored.body.len() as u64).to_le_bytes());
        start.extend_from_slice(&header);
        let mut hash = Sha256::new();
        hash.update(&start);
        hash.update(stored.body.as_slice());
        let temporary = self.dir.join("new");
        let _ = fs::remove_file(&temporary);
        let written = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .and_then(|mut file| {
                file.write_all(&start)?;
                file.write_all(&stored.body)?;
                file.write_all(&hash.finalize())
            })
            .and_then(|()| fs::rename(&temporary, self.dir.join(name)));
        if let Err(error) = written {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        Ok((start.len() + stored.body.len() + CHECKSUM) as u64)
    }

    /// The response in the file `name`; `None` if there is no file, an error
    /// if it is not a file of `key`.
    fn read(&self, name: &str, key: &str) -> io::Result<Option<Stored>> {
        let file = match File::open(self.dir.join(name)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let most = START + MAX_HEADER + self.entry + CHECKSUM;
        let mut data = Vec::new();
        file.take(most as u64 + 1).read_to_end(&mut data)?;
        parse(data, key)
            .map(Some)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("{name} for {key}")))
    }
}

/// Reads a file of `key`.
fn parse(mut data: Vec<u8>, key: &str) -> Option<Stored> {
    let checked = data.len().checked_sub(CHECKSUM)?;
    let (content, checksum) = data.split_at_checked(checked)?;
    if Sha256::digest(content).as_slice() != checksum || !content.starts_with(MAGIC) {
        return None;
    }
    let header_length = u32::from_le_bytes(content.get(8..12)?.try_into().ok()?);
    let body_length = u64::from_le_bytes(content.get(12..START)?.try_into().ok()?);
    let body_start = START.checked_add(usize::try_from(header_length).ok()?)?;
    let header: Header = serde_json::from_slice(content.get(START..body_start)?).ok()?;
    if header.key != key
        || body_start.checked_add(usize::try_from(body_length).ok()?) != Some(checked)
    {
        return None;
    }
    let url = Url::parse(&header.url).ok()?;
    data.truncate(checked);
    data.drain(..body_start);
    Some(Stored {
        url,
        status: header.status,
        headers: header.headers.into_iter().collect(),
        body: Arc::new(data),
        request_time: header.request_time,
        response_time: header.response_time,
        vary: header.vary,
        personal: header.personal,
    })
}

/// The bytes that the files may take: at most [`MAX_BYTES`], and at most a part
/// of what would be free without them.
fn allowed_bytes(free: Option<u64>, own: u64) -> u64 {
    match free {
        Some(free) => (free.saturating_add(own) / PART_OF_FREE).min(MAX_BYTES),
        None => MAX_BYTES,
    }
}

/// The free space of the disk with `dir`.
fn free_bytes(dir: &Path) -> Option<u64> {
    let stat = rustix::fs::statvfs(dir).ok()?;
    stat.f_bavail.checked_mul(stat.f_frsize)
}

fn on_disk(size: u64) -> u64 {
    size.div_ceil(BLOCK) * BLOCK
}

fn make_folder(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

/// The file that says that the files in `dir` are those of a cleared cache.
fn mark_of(dir: &Path) -> PathBuf {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    dir.with_file_name(format!("{name}.cleared"))
}

/// Removes all files in `dir`; an error if one is left.
fn remove_files(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        match fs::remove_file(entry?.path()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// The names of cleared folders: `<dir>.old-<number>`.
fn trash_prefix(dir: &Path) -> Option<String> {
    Some(format!("{}.old-", dir.file_name()?.to_str()?))
}

/// A free name for the cleared folder `dir`.
fn trash_name(dir: &Path) -> PathBuf {
    let prefix = trash_prefix(dir).unwrap_or_else(|| "old-".to_owned());
    let time = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |t| t.as_nanos());
    dir.with_file_name(format!("{prefix}{time}"))
}

fn is_trash(dir: &Path, path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    trash_prefix(dir).is_some_and(|prefix| {
        name.and_then(|name| name.strip_prefix(&prefix))
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn remove_folder(path: &Path) {
    if let Err(error) = fs::remove_dir_all(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        log::warn!("cannot remove a cleared HTTP cache: {error}");
    }
}

#[cfg(test)]
mod tests;
