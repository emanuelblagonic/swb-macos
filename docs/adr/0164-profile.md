# ADR 0164: The profile on macOS: history, bookmarks, cookies, downloads

- Status: accepted (2026-12-22)
- Applies to: `crates/swb/src/gui/profile.rs`, `crates/swb/src/gui/remember.rs`,
  `crates/swb/src/gui/suggest.rs`, `crates/swb/src/gui/downloads.rs`, `crates/engine/src/page/downloads.rs`,
  `crates/net/src/download.rs`, `swb_net::CookieJar`, `swb_web::StorageStore`

## Context

swb forgot everything when it ended. A browser for daily use keeps logins,
history and bookmarks, and saves files, as Chrome, Firefox and
Safari do.

## Decision

**A folder.** `~/Library/Application Support/swb` (`SWB_PROFILE` names another
one) has one JSON file for each kind of data: `cookies.json`, `storage.json`
(`localStorage`), `history.json`, `bookmarks.json`, `zoom.json` and
`session.json` (the open tabs). Its folder `indexeddb` has the databases of `IndexedDB`
(ADR 0169). Both folders have the mode 0700 and the files 0600.
JSON needs no new dependency, and the files are small. A write goes to a new file
that takes the place of the old one. What changed is written at most every five
seconds and at the end.

**Only for the user's browser.** The window on macOS uses the profile. Headless
mode, replays, a fixed clock and the automation server do not, unless
`SWB_PROFILE` is set, so tests start empty. One process at a time has the
profile (a file lock); a second one keeps nothing.

**Cookies are not encrypted.** The files are readable by every program of the user,
as Firefox's are. Chrome keeps a key in the keychain; that needs a signed
application, or macOS asks for the password at each new build. Session cookies
are not kept.

**History** has at most 10,000 pages, only `http` and `https`. The address field
suggests pages and bookmarks from it, on this machine only. A URL with a user name
or a password is not kept; tabs and bookmarks are kept without them.

**Tabs of the last time** open again on request (History, "Reopen Last
Session"), not by themselves.

**Downloads.** A navigation whose response is an attachment, or has a type that
swb cannot show, and a link with `download` give a file; the page keeps its
document. The engine offers this to front ends that ask for it
(`Page::set_takes_downloads`); headless mode and Linux do not.

- `download` counts only for a URL of the page's origin, `blob:` and `data:`. The
  content of a blob is read at the click, because pages revoke its URL at once.
- A sandboxed frame saves files only with `allow-downloads`, also through a
  navigation of the page or a new window. A page saves at most ten files without a
  click of the user in between.
- A navigation is a file or a document only when its response is there, so in such a
  front end the document keeps loading until another one takes its place. The
  request has a thread of its own, because the images and the API calls of the old
  document may fill the other queues. A script of the old document does not replace
  a page that the user typed or chose. Without downloads, a navigation cancels
  the loads of the document at once, as before.
- HTTP 204 and 205 leave the page as it is, in such a front end.
- The file goes to `~/Downloads` under a name that is not in use, without a
  question. A thread writes the body from the network to `NAME.part`, which gets
  its name when it is whole. The size has no bound; the user sees the progress
  and can cancel. A server that stops sending holds the thread until it closes the
  connection, so the window removes the file itself, and at most 20 threads run.
- The file gets the quarantine attribute before its first byte, so Gatekeeper checks
  it before it is opened; without the attribute the download fails. The application
  also asks macOS to mark its files (`LSFileQuarantineEnabled`). swb never opens a
  file; it shows it in the Finder.
- XML, JSON and scripts show as text. In media builds, a sound or a video shows in
  a document with a player.

**Clear.** History, "Clear History and Site Data" removes the history, the last
tabs, the zoom, the cookies, `localStorage` and the databases of `IndexedDB` at once, after a question. Bookmarks
and downloaded files stay.

## Consequences

- The data of all sites is in memory and one file; a write of `storage.json`
  writes all of it (at most the bound of `localStorage`, ADR 0036).
- Unfinished downloads end with the browser and do not continue.
- There is no private window yet.
