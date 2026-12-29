//! What the window gives to the profile and takes from it ([`Profile`], ADR 0164):
//! visits, the star, the tabs and the zoom.

use std::time::{Duration, Instant};

use swb_engine::{LoadState, Url};

use super::App;
use super::profile::{Profile, Session};

/// How often the list of the open tabs is made again.
const SESSION_INTERVAL: Duration = Duration::from_secs(2);
/// The longest wait at the end of the browser for the files of the HTTP cache.
const CACHE_FLUSH: Duration = Duration::from_secs(2);

impl App {
    /// Uses `profile` for everything that the window keeps. Call it before the first
    /// navigation.
    pub(super) fn use_profile(&mut self, mut profile: Profile) {
        self.maker.parts.zooms.replace(profile.zooms().clone());
        let parts = &mut self.maker.parts;
        profile.restore(parts.fetcher.cookie_jar(), &mut parts.local_storage.lock());
        parts.databases = swb_engine::databases_in_folder(profile.databases());
        let databases = parts.databases.clone();
        self.page.tell(move |h| h.page.set_databases(&databases));
        if let Some(cache) = parts.fetcher.http_cache() {
            cache.open_disk(&profile.cache_dir());
        }
        self.toolbar.look.bookmarks = true;
        self.profile = Some(profile);
    }

    /// Notes what changed, and writes it now and then. Returns when the next write is
    /// due.
    pub(super) fn sync_profile(&mut self) -> Option<Instant> {
        let profile = self.profile.as_mut()?;
        let url = self.page.url();
        self.toolbar.look.starred = url.is_some_and(|url| profile.is_bookmark(url));
        if let Some(url) = url
            && self.page.load_state() != LoadState::LoadingDocument
            && !self.page.has_failed()
        {
            let title = self.page.title();
            if self.visited.as_deref() == Some(url.as_str()) {
                profile.set_title(url, title);
            } else {
                profile.visit(url, title);
                self.visited = Some(url.as_str().to_owned());
            }
        }
        let session_due = if self.session_at.elapsed() >= SESSION_INTERVAL {
            self.session_at = Instant::now();
            profile.set_zooms(self.maker.parts.zooms.to_map());
            let session = self.tabs.session(&self.page);
            profile.set_session(session);
            None
        } else {
            // The list is made then, also if nothing else wakes the window.
            Some(self.session_at + SESSION_INTERVAL)
        };
        let parts = &self.maker.parts;
        let storage = parts.local_storage.lock();
        let save = profile.save(parts.fetcher.cookie_jar(), &storage, false);
        drop(storage);
        super::earliest(save, session_due)
    }

    /// The browser ends: everything is written.
    pub(super) fn close_profile(&mut self) {
        self.downloads.end();
        let parts = &self.maker.parts;
        parts.databases.flush();
        if let Some(profile) = &mut self.profile {
            profile.set_zooms(parts.zooms.to_map());
            profile.set_session(self.tabs.session(&self.page));
            let storage = parts.local_storage.lock();
            profile.save(parts.fetcher.cookie_jar(), &storage, true);
        }
        if let Some(cache) = parts.fetcher.http_cache() {
            cache.flush(CACHE_FLUSH);
        }
    }

    /// The star, or the command: adds or removes the bookmark of the page.
    pub(super) fn toggle_bookmark(&mut self) {
        if let Some(profile) = &mut self.profile
            && let Some(url) = self.page.url()
            && matches!(url.scheme(), "http" | "https" | "file")
        {
            profile.toggle_bookmark(url, self.page.title());
        }
    }

    /// Opens the tabs of the last time.
    pub(super) fn reopen_session(&mut self) {
        let Some(Session { urls, active }) =
            self.profile.as_mut().and_then(Profile::take_last_session)
        else {
            return;
        };
        let mut show = None;
        for (k, url) in urls.iter().enumerate() {
            if let Ok(url) = Url::parse(url) {
                self.open_tab(url);
                if k == active {
                    show = Some(self.tabs.slots.active());
                }
            }
        }
        if let Some(index) = show {
            self.show_tab(index);
        }
    }

    /// Removes the history, the cookies, the storage and the cached responses of
    /// all sites. Only the menu of macOS has the command.
    #[cfg(target_os = "macos")]
    pub(super) fn clear_data(&mut self) {
        let parts = &self.maker.parts;
        if let Some(cache) = parts.fetcher.http_cache() {
            cache.clear();
        }
        self.tabs.forget_closed();
        self.visited = self.page.url().map(|url| url.as_str().to_owned());
        parts.zooms.replace(std::collections::HashMap::new());
        self.page.tell(|h| h.page.refresh_zoom());
        parts.databases.clear();
        let jar = parts.fetcher.cookie_jar();
        let mut storage = parts.local_storage.lock();
        if let Some(profile) = &mut self.profile {
            profile.clear(jar, &mut storage);
            profile.save(jar, &storage, true);
        } else {
            if let Some(jar) = jar {
                jar.clear();
            }
            storage.clear_kind(swb_engine::StorageKind::Local);
        }
    }
}
