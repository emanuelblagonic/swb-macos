//! Saves the files of pages ([`swb_engine::Download`]) and shows them (ADR 0164). A
//! thread for each file writes it as `NAME.part` in the user's folder for downloads
//! and gives it its name when it is whole. The browser opens a file only when the
//! user asks for it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use swb_engine::Download;
use swb_layout::{Point, Rect};
use swb_paint::{DisplayItem, DisplayList};
use swb_text::FontContext;

use super::chrome::{CROSS, Look, fitted_line, line_icon, round};
use super::toolbar::{TOOLBAR_HEIGHT, UiLine, rect, shape_line};
use super::{App, UserEvent};

/// How often a thread tells how far it is.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// How long the end of the browser waits for threads that have their files at that moment.
const LAST_WAIT: Duration = Duration::from_millis(200);
/// The most files that arrive at once; more fail.
const MAX_RUNNING: usize = 20;
/// The attribute of files from the internet.
#[cfg(target_os = "macos")]
const QUARANTINE: &str = "com.apple.quarantine";
/// The most files in the list of the window.
const MAX_ROWS: usize = 6;
/// The most files that the browser remembers.
const MAX_KEPT: usize = 100;

/// What a thread says about its file.
#[derive(Clone, Debug)]
pub(super) enum News {
    /// The file has this place, name and size.
    Started {
        name: String,
        size: Option<u64>,
    },
    /// This many bytes arrived.
    Progress(u64),
    Done(PathBuf),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
enum State {
    Running,
    Done(PathBuf),
    Failed(String),
    Canceled,
}

/// The unfinished file, shared by the thread that writes it and the window. A server
/// may stall for ever, and the thread with it, so the window must be able to end the
/// file alone.
#[derive(Debug, Default)]
struct Part {
    canceled: AtomicBool,
    path: Mutex<Option<PathBuf>>,
}

impl Part {
    fn is_canceled(&self) -> bool {
        self.canceled.load(Ordering::SeqCst)
    }

    fn path(&self) -> MutexGuard<'_, Option<PathBuf>> {
        self.path.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Removes the file; the thread gives up when it runs again. False if the thread
    /// is about to create the file or to give it its name: then it removes the file
    /// itself ([`Part::take`]). The window does not wait for that, because macOS can ask
    /// the user first whether swb may use the folder.
    fn cancel(&self) -> bool {
        self.canceled.store(true, Ordering::SeqCst);
        let mut path = match self.path.try_lock() {
            Ok(path) => path,
            Err(TryLockError::Poisoned(path)) => path.into_inner(),
            Err(TryLockError::WouldBlock) => return false,
        };
        if let Some(path) = path.take() {
            let _ = fs::remove_file(path);
        }
        true
    }

    /// The unfinished file, for the thread, from the lock that it holds. `None` if the
    /// user canceled it; then it is gone.
    fn take(&self, place: &mut Option<PathBuf>) -> Option<PathBuf> {
        let path = place.take()?;
        if self.is_canceled() {
            let _ = fs::remove_file(path);
            return None;
        }
        Some(path)
    }
}

/// A file.
#[derive(Debug)]
struct Item {
    id: u32,
    name: String,
    size: Option<u64>,
    received: u64,
    state: State,
    part: Arc<Part>,
}

impl Item {
    fn note(&self) -> String {
        match (&self.state, self.size) {
            (State::Running, Some(size)) => {
                format!("{} of {}", readable(self.received), readable(size))
            }
            (State::Running, None) => readable(self.received),
            (State::Done(_), _) => format!("{} \u{2014} Show in Finder", readable(self.received)),
            (State::Failed(error), _) => format!("Failed: {error}"),
            (State::Canceled, _) => "Canceled".to_owned(),
        }
    }
}

/// The files of this run of the browser.
#[derive(Debug, Default)]
pub(super) struct Downloads {
    items: Vec<Item>,
    next_id: u32,
    /// The threads that run, also those of canceled files.
    threads: Arc<()>,
    pub(super) open: bool,
}

impl Downloads {
    fn get_mut(&mut self, id: u32) -> Option<&mut Item> {
        self.items.iter_mut().find(|item| item.id == id)
    }

    /// Notes what the thread of the file `id` says.
    pub(super) fn note(&mut self, id: u32, news: News) {
        let Some(item) = self.get_mut(id) else {
            return;
        };
        match news {
            News::Started { name, size } => {
                item.name = name;
                item.size = size;
            }
            News::Progress(bytes) => item.received = bytes,
            News::Done(path) => {
                if let Some(name) = path.file_name() {
                    item.name = name.to_string_lossy().into_owned();
                }
                // Also after a "cancel" that came too late.
                item.state = State::Done(path);
            }
            News::Failed(error) => {
                if item.state == State::Running {
                    log::warn!("download of {}: {error}", item.name);
                    item.state = State::Failed(error);
                }
            }
        }
    }

    /// What the window shows, the newest file first.
    pub(super) fn list(&self) -> Option<DownloadList> {
        if !self.open {
            return None;
        }
        let rows = self.items.iter().rev().take(MAX_ROWS).map(|item| Row {
            id: item.id,
            name: item.name.clone(),
            note: item.note(),
            running: item.state == State::Running,
            progress: match (&item.state, item.size) {
                (State::Running, Some(size)) if size > 0 => {
                    Some((item.received as f32 / size as f32).min(1.0))
                }
                _ => None,
            },
        });
        Some(DownloadList {
            rows: rows.collect(),
        })
    }

    /// The browser ends: unfinished files go.
    pub(super) fn end(&mut self) {
        let until = Instant::now() + LAST_WAIT;
        for item in &self.items {
            // A thread that gives a file its name is done in a moment.
            while !item.part.cancel() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

/// A size for people: `12 KB`, `3.4 MB`.
fn readable(bytes: u64) -> String {
    let units = ["KB", "MB", "GB", "TB"];
    let mut value = bytes as f64 / 1000.0;
    let mut unit = "KB";
    for next in units {
        unit = next;
        if value < 1000.0 {
            break;
        }
        if next != "TB" {
            value /= 1000.0;
        }
    }
    if unit == "KB" {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}")
    }
}

/// The folder for the files: `$SWB_DOWNLOADS` (tests), or the user's.
fn folder() -> io::Result<PathBuf> {
    let named = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let folder = named("SWB_DOWNLOADS")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(named("HOME")?).join("Downloads")))
        .ok_or_else(|| io::Error::other("no folder for downloads"))?;
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// `name` with a number before its ending: `a (2).pdf`.
fn numbered(name: &str, number: usize) -> String {
    if number < 2 {
        return name.to_owned();
    }
    match name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()) {
        Some((stem, ending)) => format!("{stem} ({number}).{ending}"),
        None => format!("{name} ({number})"),
    }
}

/// The first name like `name` that `take` takes: it fails with "already exists" for
/// a name in use.
fn free_name<T>(
    name: &str,
    mut take: impl FnMut(&str) -> io::Result<T>,
) -> io::Result<(String, T)> {
    for number in 1..1000 {
        let name = numbered(name, number);
        match take(&name) {
            Ok(taken) => return Ok((name, taken)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn part_of(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.part"))
}

/// Creates the unfinished file for `name` in `folder`.
fn create_part(folder: &Path, name: &str) -> io::Result<(PathBuf, File)> {
    let (name, file) = free_name(name, |name| {
        if folder.join(name).symlink_metadata().is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let part = part_of(folder, name);
        OpenOptions::new().write(true).create_new(true).open(part)
    })?;
    let part = part_of(folder, &name);
    #[cfg(target_os = "macos")]
    if let Err(e) = quarantine(&file) {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    Ok((part, file))
}

/// Marks the file as one from the internet, so that Gatekeeper checks it before it is
/// opened. A link or a new name keeps the mark. The application asks macOS for the
/// same (`LSFileQuarantineEnabled`), but a program outside a bundle cannot.
#[cfg(target_os = "macos")]
fn quarantine(file: &File) -> io::Result<()> {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    // The flags of a download that nobody opened yet, the time, the program.
    let mark = format!("0081;{time:08x};swb;");
    let flags = rustix::fs::XattrFlags::empty();
    rustix::fs::fsetxattr(file, QUARANTINE, mark.as_bytes(), flags)?;
    Ok(())
}

/// Gives the finished file its name. A file that came there meanwhile stays.
fn finish(folder: &Path, part: &Path, name: &str) -> io::Result<PathBuf> {
    let place = |name: &str| {
        let path = folder.join(name);
        match fs::hard_link(part, &path) {
            Ok(()) => fs::remove_file(part),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
            // A volume without links: another program can take the name in between.
            Err(_) if path.symlink_metadata().is_ok() => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => fs::rename(part, &path),
        }
    };
    let (name, ()) = free_name(name, place)?;
    Ok(folder.join(name))
}

/// Writes the file; `tell` gets the news. Returns `None` if the user canceled it.
fn save(
    download: Download,
    folder: &Path,
    part: &Part,
    tell: &dyn Fn(News),
) -> Result<Option<PathBuf>, String> {
    let mut open = download.open().map_err(|e| e.to_string())?;
    let mut file = {
        let mut place = part.path();
        if part.is_canceled() {
            return Ok(None);
        }
        let (path, file) = create_part(folder, &open.name).map_err(|e| e.to_string())?;
        *place = Some(path);
        file
    };
    tell(News::Started {
        name: open.name.clone(),
        size: open.size,
    });
    let copied = copy(&mut *open.body, &mut file, &part.canceled, tell).and_then(|received| {
        let whole = open.size.is_none_or(|size| size == received);
        if whole {
            Ok(received)
        } else {
            Err(io::Error::other("the connection was lost"))
        }
    });
    // The window cannot remove the file while it gets its name.
    let mut place = part.path();
    let Some(path) = part.take(&mut place) else {
        return Ok(None);
    };
    let result = copied.and_then(|received| {
        tell(News::Progress(received));
        finish(folder, &path, &open.name)
    });
    if result.is_err() {
        let _ = fs::remove_file(&path);
    }
    result.map(Some).map_err(|e| e.to_string())
}

/// Copies until the end or until the user cancels.
fn copy(
    from: &mut dyn Read,
    to: &mut File,
    cancel: &AtomicBool,
    tell: &dyn Fn(News),
) -> io::Result<u64> {
    let mut chunk = vec![0; 256 * 1024];
    let mut received = 0;
    let mut told = Instant::now();
    while !cancel.load(Ordering::SeqCst) {
        let n = match from.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        to.write_all(chunk.get(..n).unwrap_or_default())?;
        received += n as u64;
        if told.elapsed() >= PROGRESS_INTERVAL {
            told = Instant::now();
            tell(News::Progress(received));
        }
    }
    to.sync_data()?;
    Ok(received)
}

// ----- The list in the window -----

const WIDTH: f32 = 340.0;
const HEAD: f32 = 40.0;
const ROW: f32 = 54.0;
const BUTTON: f32 = 28.0;

#[derive(Clone, Debug, PartialEq)]
struct Row {
    id: u32,
    name: String,
    note: String,
    running: bool,
    progress: Option<f32>,
}

/// The list under the toolbar.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct DownloadList {
    rows: Vec<Row>,
}

/// A part of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DownloadHit {
    /// The file with this number.
    File(u32),
    /// Its cancel button.
    Cancel(u32),
    Close,
    Nothing,
}

fn list_rect(rows: usize, width: f32) -> Rect {
    Rect::new(
        (width - WIDTH - 12.0).max(4.0),
        TOOLBAR_HEIGHT + 8.0,
        WIDTH,
        HEAD + rows.max(1) as f32 * ROW + 6.0,
    )
}

fn row_rect(list: Rect, index: usize) -> Rect {
    Rect::new(
        list.x + 6.0,
        list.y + HEAD + index as f32 * ROW,
        list.width - 12.0,
        ROW,
    )
}

/// The button at the right of `r`.
fn side_button(r: Rect) -> Rect {
    Rect::new(
        r.right() - BUTTON - 6.0,
        r.y + (r.height - BUTTON) / 2.0,
        BUTTON,
        BUTTON,
    )
}

fn head_rect(list: Rect) -> Rect {
    Rect::new(list.x, list.y, list.width, HEAD)
}

/// What is at (x, y) in CSS px of the window; `None` outside the list.
pub(super) fn hit(list: &DownloadList, x: f32, y: f32, width: f32) -> Option<DownloadHit> {
    let r = list_rect(list.rows.len(), width);
    let p = Point::new(x, y);
    if !r.contains(p) {
        return None;
    }
    if side_button(head_rect(r)).contains(p) {
        return Some(DownloadHit::Close);
    }
    let rows = list.rows.iter().enumerate();
    let mut found = rows.filter(|(k, _)| row_rect(r, *k).contains(p));
    Some(found.next().map_or(DownloadHit::Nothing, |(k, row)| {
        if row.running && side_button(row_rect(r, k)).contains(p) {
            DownloadHit::Cancel(row.id)
        } else {
            DownloadHit::File(row.id)
        }
    }))
}

/// The name of a file on one line. A long one loses its middle, so that its ending
/// shows what the file is.
fn file_line(fonts: &mut FontContext, name: &str, width: f32) -> UiLine {
    let line = shape_line(fonts, name, 13.0);
    let start = name.ceil_char_boundary(name.len().saturating_sub(12));
    if line.width <= width || start == 0 {
        return line;
    }
    let mut cut = start;
    loop {
        cut = name.floor_char_boundary(cut * 7 / 8);
        let (head, tail) = (name.get(..cut), name.get(start..));
        let short = format!("{}\u{2026}{}", head.unwrap_or(""), tail.unwrap_or(""));
        let line = shape_line(fonts, &short, 13.0);
        if line.width <= width || cut == 0 {
            return line;
        }
    }
}

impl DownloadList {
    pub(super) fn display_list(
        &self,
        fonts: &mut FontContext,
        look: &Look,
        width: f32,
    ) -> (DisplayList, Rect) {
        let colors = look.colors();
        let list = list_rect(self.rows.len(), width);
        let around = Rect::new(
            list.x - 1.0,
            list.y - 1.0,
            list.width + 2.0,
            list.height + 2.0,
        );
        let mut items: Vec<DisplayItem> = vec![
            round(around, 11.0, colors.line),
            round(list, 10.0, colors.bar),
        ];
        let x = list.x + 16.0;
        shape_line(fonts, "Downloads", 13.0).push_items(
            &mut items,
            Point::new(x, list.y + 25.0),
            colors.text,
        );
        line_icon(&mut items, side_button(head_rect(list)), CROSS, colors.text);
        if self.rows.is_empty() {
            shape_line(fonts, "No downloads yet", 13.0).push_items(
                &mut items,
                Point::new(x, list.y + HEAD + 24.0),
                colors.faint,
            );
        }
        for (index, row) in self.rows.iter().enumerate() {
            let r = row_rect(list, index);
            let end = if row.running {
                side_button(r).x - 8.0
            } else {
                r.right() - 10.0
            };
            file_line(fonts, &row.name, end - x).push_items(
                &mut items,
                Point::new(x, r.y + 20.0),
                colors.text,
            );
            fitted_line(fonts, &row.note, 12.0, end - x).push_items(
                &mut items,
                Point::new(x, r.y + 37.0),
                colors.faint,
            );
            if row.running {
                line_icon(&mut items, side_button(r), CROSS, colors.text);
            }
            if let Some(progress) = row.progress {
                let bar = Rect::new(x, r.y + 44.0, end - x, 3.0);
                items.push(rect(bar, colors.line));
                let done = Rect::new(bar.x, bar.y, bar.width * progress, bar.height);
                items.push(rect(done, colors.accent));
            }
        }
        (DisplayList { items }, around)
    }
}

impl App {
    /// Saves the files that the page of the tab `id` asked for. A tab that was opened
    /// only for a file (`empty`: its page shows nothing) closes.
    pub(super) fn save_downloads(&mut self, id: u32, files: Vec<Download>, empty: bool) {
        if empty
            && let Some(index) = self.tabs.index_of(id)
            && self.tabs.has_opener(index)
        {
            self.close_tab(index);
        }
        for download in files {
            self.save_download(download);
        }
    }

    fn save_download(&mut self, download: Download) {
        let id = self.downloads.next_id;
        self.downloads.next_id += 1;
        let part = Arc::new(Part::default());
        let full = Arc::strong_count(&self.downloads.threads) > MAX_RUNNING;
        self.downloads.items.push(Item {
            id,
            name: download
                .url
                .host_str()
                .unwrap_or(download.url.scheme())
                .to_owned(),
            size: None,
            received: 0,
            state: State::Running,
            part: Arc::clone(&part),
        });
        self.downloads.open = true;
        if self.downloads.items.len() > MAX_KEPT
            && let Some(old) = self
                .downloads
                .items
                .iter()
                .position(|item| item.state != State::Running)
        {
            self.downloads.items.remove(old);
        }
        if full {
            let news = News::Failed("too many downloads at once".to_owned());
            self.downloads.note(id, news);
            return;
        }
        let running = Arc::clone(&self.downloads.threads);
        let proxy = self.maker.proxy.clone();
        let tell = move |news| {
            // The event loop may already be gone at shutdown.
            let _ = proxy.send_event(UserEvent::Download(id, news));
        };
        let thread = std::thread::Builder::new()
            .name("swb-download".to_owned())
            .spawn(move || {
                let saved = folder()
                    .map_err(|e| e.to_string())
                    .and_then(|folder| save(download, &folder, &part, &tell));
                match saved {
                    Ok(Some(path)) => tell(News::Done(path)),
                    Ok(None) => {}
                    Err(error) => tell(News::Failed(error)),
                }
                drop(running);
            });
        if let Err(e) = thread {
            self.downloads.note(id, News::Failed(e.to_string()));
        }
    }

    pub(super) fn press_download(&mut self, hit: DownloadHit) {
        match hit {
            DownloadHit::Close => self.downloads.open = false,
            DownloadHit::Nothing => {}
            DownloadHit::Cancel(id) => {
                if let Some(item) = self.downloads.get_mut(id) {
                    item.part.cancel();
                    item.state = State::Canceled;
                }
            }
            DownloadHit::File(id) => {
                if let Some(Item {
                    state: State::Done(path),
                    ..
                }) = self.downloads.get_mut(id)
                {
                    show_in_finder(path);
                }
            }
        }
    }
}

/// Shows the file in the Finder: from there macOS opens it with its own checks.
fn show_in_finder(path: &Path) {
    let shown = std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .spawn();
    match shown {
        // The program ends at once; the thread takes its result.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => log::warn!("cannot show {}: {e}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_numbers_are_readable() {
        assert_eq!(readable(0), "0 KB");
        assert_eq!(readable(12_400), "12 KB");
        assert_eq!(readable(3_400_000), "3.4 MB");
        assert_eq!(readable(2_000_000_000), "2.0 GB");
        assert_eq!(numbered("a.pdf", 1), "a.pdf");
        assert_eq!(numbered("a.b.pdf", 2), "a.b (2).pdf");
        assert_eq!(numbered("name", 3), "name (3)");
    }

    #[test]
    fn a_file_gets_a_name_that_is_not_in_use() {
        let folder = std::env::temp_dir().join(format!("swb-downloads-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        fs::write(folder.join("a.txt"), "old").expect("a file");
        let (part, mut file) = create_part(&folder, "a.txt").expect("a part");
        assert_eq!(part, folder.join("a (2).txt.part"));
        let (other, _) = create_part(&folder, "a.txt").expect("a second part");
        assert_eq!(other, folder.join("a (3).txt.part"));
        let cancel = AtomicBool::new(false);
        let bytes = vec![7_u8; 600_000];
        let size = copy(&mut &bytes[..], &mut file, &cancel, &|_| {}).expect("a copy");
        assert_eq!(size, 600_000);
        let path = finish(&folder, &part, "a.txt").expect("a name");
        assert_eq!(path, folder.join("a (2).txt"));
        assert_eq!(fs::read(&path).expect("the file"), bytes);
        assert_eq!(
            fs::read(folder.join("a.txt")).expect("the old file"),
            b"old"
        );
        assert!(!part.exists());
        #[cfg(target_os = "macos")]
        {
            let mut mark = [0_u8; 64];
            let size = rustix::fs::getxattr(&path, QUARANTINE, &mut mark).expect("the mark");
            assert!(mark[..size].starts_with(b"0081;"));
        }
        fs::remove_dir_all(&folder).expect("the folder goes");
    }

    #[test]
    fn a_long_name_keeps_its_ending() {
        let mut fonts = FontContext::for_tests();
        let long = format!("{}photo.jpg.exe", "a".repeat(190));
        let line = file_line(&mut fonts, &long, 200.0);
        assert!(line.width <= 200.0 && line.width > 120.0, "{}", line.width);
        assert_eq!(file_line(&mut fonts, "a.zip", 200.0).boundaries.len(), 6);
    }

    #[test]
    fn a_canceled_file_goes_and_gets_no_name() {
        let folder = std::env::temp_dir().join(format!("swb-cancel-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        let part = Part::default();
        let (path, _file) = create_part(&folder, "a.txt").expect("a part");
        *part.path() = Some(path);
        assert!(part.cancel());
        assert!(part.is_canceled() && part.path().is_none());
        assert_eq!(fs::read_dir(&folder).expect("the folder").count(), 0);
        // The thread has the file at this moment: the window does not wait, and the
        // thread removes the file.
        let part = Part::default();
        let mut place = part.path();
        *place = Some(create_part(&folder, "b.txt").expect("a part").0);
        assert!(!part.cancel(), "the thread has the file");
        assert_eq!(part.take(&mut place), None);
        drop(place);
        assert_eq!(fs::read_dir(&folder).expect("the folder").count(), 0);
        assert!(part.cancel());
        fs::remove_dir_all(&folder).expect("the folder goes");
    }

    #[test]
    fn the_list_answers_at_its_place_and_follows_the_news() {
        let mut downloads = Downloads {
            open: true,
            ..Downloads::default()
        };
        for id in 0..2 {
            downloads.items.push(Item {
                id,
                name: "x".to_owned(),
                size: Some(200),
                received: 0,
                state: State::Running,
                part: Arc::default(),
            });
        }
        downloads.note(0, News::Done(PathBuf::from("/d/a.pdf")));
        downloads.note(1, News::Progress(100));
        downloads.note(7, News::Progress(1));
        let list = downloads.list().expect("it is open");
        assert_eq!(list.rows[0].progress, Some(0.5));
        assert_eq!(list.rows[1].name, "a.pdf");
        let r = list_rect(2, 1000.0);
        let at = |r: Rect| hit(&list, r.x + r.width / 2.0, r.y + r.height / 2.0, 1000.0);
        assert_eq!(at(row_rect(r, 0)), Some(DownloadHit::File(1)));
        assert_eq!(
            at(side_button(row_rect(r, 0))),
            Some(DownloadHit::Cancel(1))
        );
        assert_eq!(at(side_button(row_rect(r, 1))), Some(DownloadHit::File(0)));
        assert_eq!(at(side_button(head_rect(r))), Some(DownloadHit::Close));
        assert_eq!(hit(&list, r.x - 1.0, r.y, 1000.0), None);
        downloads.open = false;
        assert_eq!(downloads.list(), None);
    }
}
