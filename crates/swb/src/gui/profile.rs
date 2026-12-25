//! What the browser keeps after it ends: cookies with an expiry, `localStorage`,
//! the history, the bookmarks, the zoom of hosts and the tabs that were open
//! (ADR 0164). One JSON file for each, readable only by the user. The databases of
//! `IndexedDB` have a folder in the profile (ADR 0169).
//!
//! One browser at a time uses a profile (a lock on a file): a second one keeps
//! nothing. A file that cannot be read counts as empty and stays under another
//! name.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use swb_engine::{StorageKey, StorageKind, StorageStore, Url};
use swb_net::{Cookie, CookieJar, SameSite};

/// The least time between two writes of what changed.
const SAVE_INTERVAL: Duration = Duration::from_secs(5);
/// The most pages in the history; the ones that were not visited longest go.
const MAX_PAGES: usize = 10_000;
/// The longest URL and title that are kept, in bytes.
const MAX_URL: usize = 2_000;
const MAX_TITLE: usize = 300;
/// The files with data of sites.
const FILES: [&str; 5] = [
    "cookies.json",
    "storage.json",
    "history.json",
    "session.json",
    "zoom.json",
];
/// The most pages and bookmarks in the menus, which only macOS has.
#[cfg(target_os = "macos")]
const MENU_PAGES: usize = 15;
#[cfg(target_os = "macos")]
const MENU_BOOKMARKS: usize = 100;

/// A page in the history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Visited {
    pub(super) url: String,
    #[serde(default)]
    pub(super) title: String,
    /// The last visit, in seconds since 1970.
    pub(super) time: u64,
    /// The number of visits.
    pub(super) count: u32,
}

/// A bookmark.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Bookmark {
    pub(super) url: String,
    #[serde(default)]
    pub(super) title: String,
}

/// The tabs of a window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Session {
    pub(super) urls: Vec<String>,
    pub(super) active: usize,
}

#[derive(Serialize, Deserialize)]
struct SavedCookie {
    name: String,
    value: String,
    domain: String,
    host_only: bool,
    path: String,
    secure: bool,
    http_only: bool,
    same_site: String,
    expires: i64,
}

/// The areas of `localStorage`: the storage key and the entries, in order.
type SavedStorage = Vec<(String, Vec<(String, String)>)>;

/// A line under the address field.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Suggestion {
    pub(super) url: String,
    pub(super) title: String,
    pub(super) bookmark: bool,
}

/// The pages in the menus: their URLs and titles.
#[derive(Debug, Default, PartialEq)]
pub(super) struct MenuLists {
    pub(super) recent: Vec<(String, String)>,
    pub(super) bookmarks: Vec<(String, String)>,
}

/// What of the profile changed since it was written.
#[derive(Default)]
struct Changed {
    history: bool,
    bookmarks: bool,
    session: bool,
    zooms: bool,
}

/// The open profile.
pub(super) struct Profile {
    dir: PathBuf,
    /// Held as long as the profile is open.
    _lock: File,
    history: Vec<Visited>,
    /// The place of each URL in `history`.
    pages: HashMap<String, usize>,
    bookmarks: Vec<Bookmark>,
    session: Session,
    /// The tabs of the last time.
    last_session: Session,
    zooms: HashMap<String, f32>,
    changed: Changed,
    /// The lists for the menus, until the history or the bookmarks change.
    menu: RefCell<Option<Rc<MenuLists>>>,
    /// The revisions of the cookies and of the storage that the files have.
    saved_revisions: (u64, u64),
    saved_at: Instant,
}

/// The folder of the profile: `$SWB_PROFILE`, or the one for applications.
pub(super) fn default_dir() -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").filter(|home| !home.is_empty());
    std::env::var_os("SWB_PROFILE")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(home()?).join("Library/Application Support/swb")))
}

impl Profile {
    /// Opens the profile in `dir`. `None` if another browser uses it or the folder
    /// cannot be used.
    pub(super) fn open(dir: &Path) -> Option<Profile> {
        let lock = match lock(dir) {
            Ok(Some(lock)) => lock,
            Ok(None) => {
                log::warn!("another swb uses the profile: this one keeps nothing");
                return None;
            }
            Err(e) => {
                log::warn!("no profile in {}: {e}", dir.display());
                return None;
            }
        };
        // An empty profile would soon take the place of files that are only unreadable.
        for name in FILES.iter().chain(&["bookmarks.json"]) {
            if let Err(e) = fs::read(dir.join(name))
                && e.kind() != io::ErrorKind::NotFound
            {
                log::warn!("cannot read {name}, so this swb keeps nothing: {e}");
                return None;
            }
        }
        let last_session: Session = read(dir, "session.json");
        let mut profile = Profile {
            history: read(dir, "history.json"),
            pages: HashMap::new(),
            bookmarks: read(dir, "bookmarks.json"),
            session: Session::default(),
            last_session,
            zooms: read(dir, "zoom.json"),
            changed: Changed::default(),
            menu: RefCell::new(None),
            saved_revisions: (0, 0),
            saved_at: Instant::now(),
            dir: dir.to_owned(),
            _lock: lock,
        };
        profile.index();
        Some(profile)
    }

    /// The folder for the databases of `IndexedDB` (ADR 0169), which `swb-idb` writes.
    pub(super) fn databases(&self) -> PathBuf {
        self.dir.join("indexeddb")
    }

    /// The folder of the HTTP cache (ADR 0172).
    pub(super) fn cache_dir(&self) -> PathBuf {
        self.dir.join("cache")
    }

    fn index(&mut self) {
        let pages = self.history.iter().enumerate();
        self.pages = pages.map(|(k, page)| (page.url.clone(), k)).collect();
    }

    /// Puts the saved cookies and the saved `localStorage` into the browser's.
    pub(super) fn restore(&mut self, jar: Option<&CookieJar>, storage: &mut StorageStore) {
        if let Some(jar) = jar {
            let cookies: Vec<SavedCookie> = read(&self.dir, "cookies.json");
            jar.restore(cookies.into_iter().map(SavedCookie::cookie));
        }
        let areas: SavedStorage = read(&self.dir, "storage.json");
        for (key, entries) in &areas {
            let area = StorageKey::from_text(key);
            for (key, value) in entries {
                // Entries past the bounds are left out.
                let _ = storage.set(StorageKind::Local, &area, key, value);
            }
        }
        self.saved_revisions = (jar.map_or(0, CookieJar::revision), storage.revision());
    }

    // ----- History -----

    /// The user visits `url` now.
    pub(super) fn visit(&mut self, url: &Url, title: &str) {
        let has_login = !url.username().is_empty() || url.password().is_some();
        if !matches!(url.scheme(), "http" | "https") || url.as_str().len() > MAX_URL || has_login {
            return;
        }
        self.menu.take();
        let time = now();
        if let Some(page) = self.page_mut(url) {
            page.time = time;
            page.count = page.count.saturating_add(1);
            if !title.is_empty() {
                page.title = shortened(title);
            }
        } else {
            if self.history.len() >= MAX_PAGES {
                self.history
                    .sort_by_key(|page| std::cmp::Reverse(page.time));
                self.history.truncate(MAX_PAGES - MAX_PAGES / 10);
                self.index();
            }
            self.pages
                .insert(url.as_str().to_owned(), self.history.len());
            self.history.push(Visited {
                url: url.as_str().to_owned(),
                title: shortened(title),
                time,
                count: 1,
            });
        }
        self.changed.history = true;
    }

    fn page_mut(&mut self, url: &Url) -> Option<&mut Visited> {
        self.history.get_mut(*self.pages.get(url.as_str())?)
    }

    /// The page has this title now.
    pub(super) fn set_title(&mut self, url: &Url, title: &str) {
        let title = shortened(title);
        if let Some(page) = self.page_mut(url)
            && !title.is_empty()
            && page.title != title
        {
            page.title = title;
            self.changed.history = true;
            self.menu.take();
        }
    }

    /// The last `count` pages, the newest first.
    #[cfg(any(target_os = "macos", test))]
    pub(super) fn recent(&self, count: usize) -> Vec<&Visited> {
        let mut pages: Vec<&Visited> = self.history.iter().collect();
        pages.sort_by_key(|page| std::cmp::Reverse(page.time));
        pages.truncate(count);
        pages
    }

    /// The pages and bookmarks that `text` can mean, the best first: every word of it
    /// is in the address or the title.
    pub(super) fn suggestions(&self, text: &str, count: usize) -> Vec<Suggestion> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let now = now();
        let mut found: Vec<(f64, Suggestion)> = Vec::new();
        for page in &self.history {
            if let Some(quality) = quality(&words, &page.url, &page.title) {
                let days = now.saturating_sub(page.time) as f64 / 86_400.0;
                let score = quality * f64::from(page.count).ln_1p() / (1.0 + days / 30.0);
                found.push((
                    score,
                    Suggestion {
                        url: page.url.clone(),
                        title: page.title.clone(),
                        bookmark: self.bookmarks.iter().any(|b| b.url == page.url),
                    },
                ));
            }
        }
        for bookmark in &self.bookmarks {
            if let Some(quality) = quality(&words, &bookmark.url, &bookmark.title)
                && !self.pages.contains_key(&bookmark.url)
            {
                found.push((
                    quality,
                    Suggestion {
                        url: bookmark.url.clone(),
                        title: bookmark.title.clone(),
                        bookmark: true,
                    },
                ));
            }
        }
        for (score, suggestion) in &mut found {
            if suggestion.bookmark {
                *score *= 2.0;
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.into_iter().map(|f| f.1).take(count).collect()
    }

    /// The last pages and the bookmarks, for the menus.
    #[cfg(target_os = "macos")]
    pub(super) fn menu_lists(&self) -> Rc<MenuLists> {
        let mut kept = self.menu.borrow_mut();
        let lists = kept.get_or_insert_with(|| {
            let recent = self.recent(MENU_PAGES).into_iter();
            let bookmarks = self.bookmarks.iter().take(MENU_BOOKMARKS);
            Rc::new(MenuLists {
                recent: recent.map(|p| (p.url.clone(), p.title.clone())).collect(),
                bookmarks: bookmarks
                    .map(|b| (b.url.clone(), b.title.clone()))
                    .collect(),
            })
        });
        Rc::clone(lists)
    }

    // ----- Bookmarks -----

    pub(super) fn is_bookmark(&self, url: &Url) -> bool {
        let url = kept_url(url);
        self.bookmarks.iter().any(|bookmark| bookmark.url == url)
    }

    /// Adds the page to the bookmarks, or removes it.
    pub(super) fn toggle_bookmark(&mut self, url: &Url, title: &str) {
        let count = self.bookmarks.len();
        let url = kept_url(url);
        self.bookmarks.retain(|bookmark| bookmark.url != url);
        if self.bookmarks.len() == count {
            self.bookmarks.push(Bookmark {
                url,
                title: shortened(title),
            });
        }
        self.changed.bookmarks = true;
        self.menu.take();
    }

    // ----- Tabs and zoom -----

    /// The open tabs, for the next start.
    pub(super) fn set_session(&mut self, session: Session) {
        // A window without a page keeps the last session.
        if session != self.session && !session.urls.is_empty() {
            self.session = session;
            self.changed.session = true;
        }
    }

    /// The tabs of the last time, once.
    pub(super) fn take_last_session(&mut self) -> Option<Session> {
        let session = std::mem::take(&mut self.last_session);
        (!session.urls.is_empty()).then_some(session)
    }

    #[cfg(any(target_os = "macos", test))]
    pub(super) fn has_last_session(&self) -> bool {
        !self.last_session.urls.is_empty()
    }

    pub(super) fn zooms(&self) -> HashMap<String, f32> {
        let valid = |zoom: &f32| (0.25..=4.0).contains(zoom);
        let zooms = self.zooms.iter().filter(|(_, zoom)| valid(zoom));
        zooms.map(|(host, zoom)| (host.clone(), *zoom)).collect()
    }

    pub(super) fn set_zooms(&mut self, zooms: &HashMap<String, f32>) {
        if *zooms != self.zooms {
            self.zooms.clone_from(zooms);
            self.changed.zooms = true;
        }
    }

    // ----- Files -----

    /// Removes the history, the last tabs, the zoom, the cookies and the storage of
    /// all sites.
    #[cfg(any(target_os = "macos", test))]
    pub(super) fn clear(&mut self, jar: Option<&CookieJar>, storage: &mut StorageStore) {
        self.history.clear();
        self.pages.clear();
        self.last_session = Session::default();
        self.session = Session::default();
        self.zooms.clear();
        self.menu.take();
        self.changed = Changed {
            history: true,
            session: true,
            zooms: true,
            ..std::mem::take(&mut self.changed)
        };
        for name in FILES {
            for ending in ["broken", "new"] {
                let _ = fs::remove_file(self.dir.join(format!("{name}.{ending}")));
            }
        }
        if let Some(jar) = jar {
            jar.clear();
        }
        storage.clear_kind(StorageKind::Local);
    }

    /// Writes what changed: when the last write is long enough ago, or at once with
    /// `now`. Returns when the next write is due.
    pub(super) fn save(
        &mut self,
        jar: Option<&CookieJar>,
        storage: &StorageStore,
        now: bool,
    ) -> Option<Instant> {
        let revisions = (jar.map_or(0, CookieJar::revision), storage.revision());
        let changed = &self.changed;
        if revisions == self.saved_revisions
            && !(changed.history || changed.bookmarks || changed.session || changed.zooms)
        {
            return None;
        }
        let due = self.saved_at + SAVE_INTERVAL;
        if !now && due > Instant::now() {
            return Some(due);
        }
        // What a failed write did not save stays changed for the next one.
        let changed = std::mem::take(&mut self.changed);
        self.changed = Changed {
            history: changed.history && !self.write("history.json", &self.history),
            bookmarks: changed.bookmarks && !self.write("bookmarks.json", &self.bookmarks),
            session: changed.session && !self.write("session.json", &self.session),
            zooms: changed.zooms && !self.write("zoom.json", &self.zooms),
        };
        if let Some(jar) = jar.filter(|_| revisions.0 != self.saved_revisions.0) {
            let cookies = jar.cookies();
            let cookies: Vec<SavedCookie> =
                cookies.into_iter().filter_map(SavedCookie::of).collect();
            if self.write("cookies.json", &cookies) {
                self.saved_revisions.0 = revisions.0;
            }
        }
        if revisions.1 != self.saved_revisions.1 {
            let areas: SavedStorage = storage
                .areas(StorageKind::Local)
                .map(|(key, entries)| {
                    let entries = entries.map(|(k, v)| (k.to_owned(), v.to_owned()));
                    (key.text().to_owned(), entries.collect())
                })
                .collect();
            if self.write("storage.json", &areas) {
                self.saved_revisions.1 = revisions.1;
            }
        }
        self.saved_at = Instant::now();
        None
    }

    /// False if the file could not be written.
    fn write(&self, name: &str, value: &impl Serialize) -> bool {
        let result = serde_json::to_vec(value)
            .map_err(io::Error::other)
            .and_then(|bytes| write_whole(&self.dir, name, &bytes));
        if let Err(e) = &result {
            log::warn!("cannot write {name} of the profile: {e}");
        }
        result.is_ok()
    }
}

impl SavedCookie {
    /// `None` for a session cookie: it ends with the browser.
    fn of(cookie: Cookie) -> Option<SavedCookie> {
        Some(SavedCookie {
            expires: cookie.expires?,
            same_site: cookie.same_site.as_str().to_owned(),
            name: cookie.name,
            value: cookie.value,
            domain: cookie.domain,
            host_only: cookie.host_only,
            path: cookie.path,
            secure: cookie.secure,
            http_only: cookie.http_only,
        })
    }

    fn cookie(self) -> Cookie {
        Cookie {
            name: self.name,
            value: self.value,
            domain: self.domain,
            host_only: self.host_only,
            path: self.path,
            secure: self.secure,
            http_only: self.http_only,
            same_site: match self.same_site.as_str() {
                "Strict" => SameSite::Strict,
                "Lax" => SameSite::Lax,
                "None" => SameSite::None,
                _ => SameSite::Default,
            },
            expires: Some(self.expires),
        }
    }
}

/// How well a page fits the words: `None` if one is missing, more if the address
/// starts with the first one.
fn quality(words: &[String], url: &str, title: &str) -> Option<f64> {
    let address = url.split_once("://").map_or(url, |(_, rest)| rest);
    let address = address.strip_prefix("www.").unwrap_or(address);
    let (address, title) = (address.to_lowercase(), title.to_lowercase());
    if !words
        .iter()
        .all(|word| address.contains(word.as_str()) || title.contains(word.as_str()))
    {
        return None;
    }
    let first = words.first()?;
    let short = !address.trim_end_matches('/').contains('/');
    Some(if address.starts_with(first.as_str()) {
        if short { 12.0 } else { 5.0 }
    } else if title.starts_with(first.as_str()) {
        2.0
    } else {
        1.0
    })
}

fn shortened(title: &str) -> String {
    let title = title.trim();
    let end = title.floor_char_boundary(MAX_TITLE);
    title.get(..end).unwrap_or_default().to_owned()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// `url` as the profile keeps it: without a user name and a password.
pub(super) fn kept_url(url: &Url) -> String {
    let mut url = url.clone();
    // A URL that cannot have them has none.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.into()
}

/// Makes the folder and takes its lock; `None` if another browser has it.
fn lock(dir: &Path) -> io::Result<Option<File>> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    let file = private(OpenOptions::new().create(true).truncate(false).write(true))
        .open(dir.join("lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

/// New files are readable only by the user.
fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options
}

/// Writes a file beside the old one and puts it in its place, so that a crash
/// leaves one of them whole.
fn write_whole(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let new = dir.join(format!("{name}.new"));
    let mut file =
        private(OpenOptions::new().create(true).truncate(true).write(true)).open(&new)?;
    file.write_all(bytes)?;
    file.sync_data()?;
    fs::rename(&new, dir.join(name))
}

/// The contents of a file; the default if there is none. A file that is not valid
/// stays as `NAME.broken`.
fn read<T: DeserializeOwned + Default>(dir: &Path, name: &str) -> T {
    let path = dir.join(name);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                log::warn!("cannot read {name} of the profile: {e}");
            }
            return T::default();
        }
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        log::warn!("{name} of the profile is not valid: {e}");
        let _ = fs::rename(&path, dir.join(format!("{name}.broken")));
        T::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir =
                std::env::temp_dir().join(format!("swb-profile-{name}-{}", std::process::id()));
            fs::remove_dir_all(&dir).ok();
            Folder(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn url(text: &str) -> Url {
        Url::parse(text).expect("a valid URL")
    }

    #[test]
    fn everything_comes_back() {
        let folder = Folder::new("all");
        let jar = CookieJar::new();
        let mut storage = StorageStore::new();
        let mut profile = Profile::open(&folder.0).expect("a new profile");
        profile.restore(Some(&jar), &mut storage);
        assert_eq!(profile.save(Some(&jar), &storage, true), None);
        assert!(!folder.0.join("cookies.json").exists(), "nothing changed");
        assert!(Profile::open(&folder.0).is_none(), "it is locked");

        let page = url("https://a.test/x");
        jar.set_script_cookie(&page, "kept=1; max-age=1000; secure");
        jar.set_script_cookie(&page, "session=1");
        let area = StorageKey::first_party("https://a.test");
        storage
            .set(StorageKind::Local, &area, "k", "\u{10d}")
            .expect("a small value");
        profile.visit(&page, "Page A");
        profile.visit(&url("about:blank"), "not kept");
        profile.toggle_bookmark(&page, "Page A");
        profile.set_zooms(&HashMap::from([("a.test".to_owned(), 1.5)]));
        let session = Session {
            urls: vec![page.as_str().to_owned()],
            active: 0,
        };
        profile.set_session(session.clone());
        assert!(profile.save(Some(&jar), &storage, false).is_some(), "later");
        assert_eq!(profile.save(Some(&jar), &storage, true), None);
        drop(profile);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |name: &str| {
                let data = fs::metadata(folder.0.join(name)).expect("it exists");
                data.permissions().mode() & 0o777
            };
            assert_eq!((mode("cookies.json"), mode("")), (0o600, 0o700));
        }
        let jar = CookieJar::new();
        let mut storage = StorageStore::new();
        let mut profile = Profile::open(&folder.0).expect("the same profile");
        profile.restore(Some(&jar), &mut storage);
        let cookies = jar.cookies();
        assert_eq!(cookies.len(), 1, "no session cookie");
        assert!(cookies[0].name == "kept" && cookies[0].secure && cookies[0].host_only);
        assert_eq!(
            storage.get(StorageKind::Local, &area, "k").as_deref(),
            Some("\u{10d}")
        );
        assert_eq!(profile.recent(5).len(), 1);
        assert!(profile.is_bookmark(&page));
        assert_eq!(profile.zooms().get("a.test"), Some(&1.5));
        assert_eq!(profile.take_last_session(), Some(session));
        assert_eq!(profile.take_last_session(), None);

        profile.clear(Some(&jar), &mut storage);
        profile.save(Some(&jar), &storage, true);
        assert!(profile.recent(5).is_empty() && jar.cookies().is_empty());
        assert_eq!(storage.len(StorageKind::Local, &area), 0);
        assert!(profile.is_bookmark(&page), "bookmarks stay");
        profile.toggle_bookmark(&url("https://me:secret@b.test/"), "B");
        profile.save(Some(&jar), &storage, true);
        for file in fs::read_dir(&folder.0).expect("the folder") {
            let text = fs::read_to_string(file.expect("a file").path()).expect("text");
            assert!(!text.contains("secret") && !text.contains("/x\",\"title\":\"Page A\",\"time"));
        }
        assert!(profile.zooms().is_empty());
        drop(profile);
        let profile = Profile::open(&folder.0).expect("the same profile");
        assert!(!profile.has_last_session());
    }

    #[test]
    fn a_broken_file_is_empty_and_stays() {
        let folder = Folder::new("broken");
        fs::create_dir_all(&folder.0).expect("a folder");
        fs::write(folder.0.join("history.json"), "[{").expect("a file");
        let profile = Profile::open(&folder.0).expect("it opens");
        assert_eq!(profile.recent(1).len(), 0);
        assert!(folder.0.join("history.json.broken").exists());
    }

    #[test]
    fn suggestions_prefer_the_start_of_the_address_and_bookmarks() {
        let folder = Folder::new("suggest");
        let mut profile = Profile::open(&folder.0).expect("a new profile");
        profile.visit(&url("https://news.test/github"), "News about GitHub");
        profile.visit(&url("https://github.com/"), "GitHub");
        profile.visit(&url("https://github.com/a/b"), "a/b");
        profile.toggle_bookmark(&url("https://docs.test/"), "GitHub docs");
        let found = |text: &str| -> Vec<String> {
            let found = profile.suggestions(text, 9);
            found.into_iter().map(|s| s.url).collect()
        };
        let all = found("GitH");
        assert_eq!(all.len(), 4);
        assert_eq!(all[0], "https://github.com/");
        assert_eq!(found("github docs"), ["https://docs.test/"]);
        assert!(found("absent").is_empty() && found(" ").is_empty());
    }

    #[test]
    fn the_history_has_a_bound() {
        let folder = Folder::new("bound");
        let mut profile = Profile::open(&folder.0).expect("a new profile");
        for k in 0..=MAX_PAGES {
            profile.visit(&url(&format!("https://a.test/{k}")), "");
        }
        assert!(profile.history.len() <= MAX_PAGES);
        profile.set_title(&url(&format!("https://a.test/{MAX_PAGES}")), "last");
        assert_eq!(profile.suggestions("last", 1).len(), 1);
    }
}
