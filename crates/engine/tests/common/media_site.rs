//! A simulated media server for the media tests (M14 feature 6a): the page
//! of a probe case and its files under `http://main.test/case-N/`, as the
//! probe's case server answers (`tools/swbtools/probe_server.py`): `Range`
//! requests get 206 with `Content-Range`, `Accept-Ranges: bytes`; a case
//! can ignore `Range` with or without claiming ranges; `__log` answers the
//! requests since the page loaded (path, `Range` header, status and bytes
//! sent). The fetcher answers whole responses (a body in memory); the media
//! byte source reads them as streams.

// Test helpers unwrap too.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use swb_engine::{ClockMode, Page, PageClock, Size, Url};
use swb_net::{Fetcher, Headers, NetError, Request, Response, StreamResponse};

use super::{new_page, repo_root};

/// The folder of the page of a case (`http://main.test/case-1/`).
pub(crate) const FOLDER: &str = "case-1";
/// 320 x 240, 25 fps, 2 s, H.264 and AAC.
pub(crate) const MP4: &str = "fixtures/media/mp4-h264-high-aac.mp4";
/// The viewport of the media pages.
pub(crate) const VIEW: Size = Size::new(800.0, 600.0);
/// Script helpers of the media pages: `sleep(ms)` and `once(m, name)`, which
/// gives the event's name or `timeout` after 8 s.
pub(crate) const JS_HELPERS: &str = "<script>\
    const sleep = ms => new Promise(r => setTimeout(r, ms));\
    const once = (m, n, ms = 8000) => new Promise(r => { const to = setTimeout(() => r('timeout'), ms); m.addEventListener(n, () => { clearTimeout(to); r(n); }, {once: true}); });\
    </script>";

/// A page of `site` (the folder [`FOLDER`]) in the viewport `view` with the
/// clock `mode`, loaded (30 s). `configure` runs before the navigation
/// (JavaScript, `isolate_media`, `set_paints_frames`, ...).
pub(crate) fn open_page(
    site: MediaSite,
    view: Size,
    mode: ClockMode,
    configure: impl FnOnce(&mut Page),
) -> (Page, Arc<MediaSite>) {
    let site = Arc::new(site);
    let mut page = new_page(Arc::clone(&site) as Arc<dyn Fetcher>, 2, view);
    configure(&mut page);
    page.set_clock(PageClock::new(mode, None));
    page.navigate(Url::parse(&MediaSite::page_url(FOLDER)).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    (page, site)
}

impl MediaSite {
    /// A page of `site` (its own folder) in the viewport `view` with 2
    /// network threads, JavaScript on and the virtual clock, loaded within
    /// `wait_s` seconds of real time; the page's evaluations give a user
    /// activation if `activation` (as the probe tool's do).
    pub(crate) fn load_virtual(
        site: MediaSite,
        view: Size,
        wait_s: u64,
        activation: bool,
    ) -> (Page, Arc<MediaSite>) {
        let site = Arc::new(site);
        let mut page = new_page(Arc::clone(&site) as Arc<dyn Fetcher>, 2, view);
        page.set_javascript(true);
        page.set_clock(PageClock::new(ClockMode::Virtual, None));
        if activation {
            page.set_evaluation_activation(true);
        }
        page.navigate(Url::parse(&MediaSite::page_url(&site.folder)).unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(wait_s)));
        (page, site)
    }
}

/// A page in real time with JavaScript that paints frames, as the GUI's
/// page does.
pub(crate) fn real_page(site: MediaSite) -> Page {
    open_page(site, VIEW, ClockMode::Real, |page| {
        page.set_javascript(true);
        page.set_paints_frames(true);
    })
    .0
}

/// How a file answers `Range`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RangeMode {
    /// 206 and `Accept-Ranges: bytes`.
    Honor,
    /// 200, no `Accept-Ranges` (a server that cannot seek).
    Ignore,
    /// 200 with `Accept-Ranges: bytes` (a server that claims ranges).
    ClaimButIgnore,
}

/// The text of a `swbtools probe --json` output with the `NaN` of a number
/// (Python writes it) and of `Infinity` and `-Infinity` made `null`, so
/// that it is JSON. Text in strings stays.
pub(crate) fn chromium_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
        } else if let Some(after) = rest
            .strip_prefix("NaN")
            .or_else(|| rest.strip_prefix("-Infinity"))
            .or_else(|| rest.strip_prefix("Infinity"))
        {
            // `JSON.stringify` writes `null` for these too (M15: the
            // `duration` of Media Source Extensions is often +Infinity).
            out.push_str("null");
            rest = after;
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// One file of a case.
#[derive(Clone)]
pub(crate) struct File {
    pub(crate) body: Arc<Vec<u8>>,
    pub(crate) content_type: String,
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    /// A `resources` entry of a probe case: the probe's server answers it
    /// as a plain file (200 with the whole body, no `Range` logic).
    pub(crate) plain: bool,
}

/// An entry of `__log`.
#[derive(Clone, Debug)]
pub(crate) struct Logged {
    pub(crate) path: String,
    pub(crate) range: Option<String>,
    pub(crate) status: u16,
    pub(crate) sent: usize,
}

/// A server that sends ranges of a file to another URL (ADR 0181 section
/// 1): the first `bodies` requests for `name` on `host` get the file with a
/// body that ends after `cut` bytes (the headers claim the whole range),
/// and each later one a 302 to `to`. The media byte source asks again where
/// a body ended, so the next range comes from `to`.
///
/// A detour that is [held](Detour::held) answers its redirects only after
/// [`Detour::release`]. The demuxer needs the bytes after the cut before
/// it gives the first frame; while they do not come it waits for the
/// limit of the pipeline (10 s) and then decodes what it has. So a test
/// with a held detour has a video with frames of the first body only,
/// reads it, and lets the later range through after that. (Without the
/// hold, the failure of the later range and the first decode race, and a
/// video that lost has no frame at all.)
pub(crate) struct Detour {
    pub(crate) host: &'static str,
    pub(crate) name: &'static str,
    pub(crate) bodies: usize,
    pub(crate) cut: usize,
    pub(crate) to: &'static str,
    /// The requests that it got.
    pub(crate) seen: AtomicUsize,
    /// Its redirects wait (see the type).
    held: AtomicBool,
}

impl Detour {
    /// A detour that answered no request.
    pub(crate) fn new(
        (host, name): (&'static str, &'static str),
        bodies: usize,
        cut: usize,
        to: &'static str,
    ) -> Detour {
        Detour {
            host,
            name,
            bodies,
            cut,
            to,
            seen: AtomicUsize::new(0),
            held: AtomicBool::new(false),
        }
    }

    /// The same detour; its redirects wait for [`Detour::release`].
    pub(crate) fn held(self) -> Detour {
        self.held.store(true, Ordering::Relaxed);
        self
    }

    /// Lets the redirects through.
    pub(crate) fn release(&self) {
        self.held.store(false, Ordering::Relaxed);
    }

    /// Waits (on the network thread of the request) while the detour is
    /// held, at most 60 s.
    fn wait_released(&self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while self.held.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// The server of one case.
pub(crate) struct MediaSite {
    pub(crate) folder: String,
    pub(crate) html: String,
    pub(crate) files: HashMap<String, File>,
    pub(crate) mode: RangeMode,
    pub(crate) log: Mutex<Vec<Logged>>,
    /// A slow link for the media byte source (`fetch_stream`): each read of
    /// a body gives at most `.0` bytes, and every read but the first waits
    /// `.1` before it.
    pub(crate) slow: Option<(usize, Duration)>,
    /// `data:` URLs are fetched (the WebGL cases make images of them).
    pub(crate) data_urls: bool,
    /// Files whose ranges go to another URL.
    pub(crate) detours: Vec<Detour>,
}

/// A body that arrives in pieces (see [`MediaSite::slow`]).
struct SlowBody {
    data: std::io::Cursor<Vec<u8>>,
    chunk: usize,
    pause: Duration,
    first: bool,
}

impl Read for SlowBody {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if !std::mem::replace(&mut self.first, false) {
            std::thread::sleep(self.pause);
        }
        let n = buf.len().min(self.chunk);
        self.data.read(&mut buf[..n])
    }
}

/// The type of a file by its extension, as the probe's case server guesses it.
fn content_type_of(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("mp4" | "m4a") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mp3") => "audio/mpeg",
        Some("ogg" | "oga" | "opus") => "audio/ogg",
        Some("wav") => "audio/x-wav",
        Some("flac") => "audio/flac",
        Some("aac") => "audio/aac",
        Some("png") => "image/png",
        Some("html") => "text/html",
        _ => "application/octet-stream",
    }
}

impl MediaSite {
    /// The URL of the page of a case.
    pub(crate) fn page_url(folder: &str) -> String {
        format!("http://main.test/{folder}/{folder}.html")
    }

    /// A server for `html` with no files.
    pub(crate) fn new(folder: &str, html: &str) -> MediaSite {
        MediaSite {
            folder: folder.to_owned(),
            html: html.to_owned(),
            files: HashMap::new(),
            mode: RangeMode::Honor,
            log: Mutex::new(Vec::new()),
            slow: None,
            data_urls: false,
            detours: Vec::new(),
        }
    }

    /// Serves the file at `path` (relative to the repository) as `name`.
    pub(crate) fn add_file(&mut self, name: &str, path: &str) {
        let body = std::fs::read(Path::new(&repo_root()).join(path))
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        self.add_bytes(name, body);
    }

    /// Serves `body` as `name`.
    pub(crate) fn add_bytes(&mut self, name: &str, body: Vec<u8>) {
        self.files.insert(
            name.to_owned(),
            File {
                body: Arc::new(body),
                content_type: content_type_of(name).to_owned(),
                status: 200,
                headers: Vec::new(),
                plain: false,
            },
        );
    }

    /// Serves a `resources` entry of a probe case (`text`, `content_type`,
    /// `status`, `headers`).
    pub(crate) fn add_resource(&mut self, name: &str, resource: &Value) {
        let text = resource["text"].as_str().unwrap_or_default();
        let headers = resource["headers"]
            .as_object()
            .map(|h| {
                h.iter()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned()))
                    .collect()
            })
            .unwrap_or_default();
        self.files.insert(
            name.to_owned(),
            File {
                body: Arc::new(text.as_bytes().to_vec()),
                content_type: resource["content_type"]
                    .as_str()
                    .unwrap_or_else(|| content_type_of(name))
                    .to_owned(),
                status: resource["status"].as_u64().map_or(200, |s| s as u16),
                headers,
                plain: true,
            },
        );
    }

    /// The requests that the media files got, in the form of the probe's
    /// `log()`: `path range -> status sent`.
    pub(crate) fn log_lines(&self) -> Vec<String> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .map(|e| {
                format!(
                    "{} {} -> {} {}",
                    e.path,
                    e.range.as_deref().unwrap_or("-"),
                    e.status,
                    e.sent
                )
            })
            .collect()
    }

    fn reply(
        request: &Request,
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> Response {
        let mut all = Headers::default();
        for (name, value) in headers {
            all.set(&name, value);
        }
        all.set("content-length", body.len().to_string());
        Response {
            url: request.url.clone(),
            status,
            headers: all,
            body,
            redirected: false,
        }
    }

    fn serve_file(&self, request: &Request, name: &str, file: &File) -> Response {
        let range = request.headers.get("range").map(str::to_owned);
        let mut headers = vec![("content-type".to_owned(), file.content_type.clone())];
        headers.extend(file.headers.iter().cloned());
        let body = &file.body;
        let size = body.len();
        let (status, out) = if file.status != 200 || file.plain {
            (file.status, file.body.to_vec())
        } else if self.mode == RangeMode::Honor {
            headers.push(("accept-ranges".to_owned(), "bytes".to_owned()));
            match range
                .as_deref()
                .map_or(Spec::Ignored, |r| parse_range(r, size))
            {
                Spec::Bytes(start, end) => {
                    headers.push((
                        "content-range".to_owned(),
                        format!("bytes {start}-{end}/{size}"),
                    ));
                    (206, body[start..=end].to_vec())
                }
                Spec::Unsatisfiable => {
                    headers.push(("content-range".to_owned(), format!("bytes */{size}")));
                    (416, Vec::new())
                }
                Spec::Ignored => (200, body.to_vec()),
            }
        } else {
            if self.mode == RangeMode::ClaimButIgnore {
                headers.push(("accept-ranges".to_owned(), "bytes".to_owned()));
            }
            (200, body.to_vec())
        };
        self.log.lock().unwrap().push(Logged {
            path: name.to_owned(),
            range,
            status,
            sent: out.len(),
        });
        MediaSite::reply(request, status, headers, out)
    }
}

/// What a `Range` header asks for.
enum Spec {
    /// A satisfiable single `bytes` range: the first and the last byte.
    Bytes(usize, usize),
    /// A range past the end.
    Unsatisfiable,
    /// No header, or one that a server ignores (RFC 9110 section 14).
    Ignored,
}

fn parse_range(header: &str, size: usize) -> Spec {
    parse_bytes(header, size).unwrap_or(Spec::Ignored)
}

fn parse_bytes(header: &str, size: usize) -> Option<Spec> {
    let spec = header.strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (first, last) = spec.trim().split_once('-')?;
    if first.is_empty() {
        let count: usize = last.parse().ok()?;
        if count == 0 || size == 0 {
            return Some(Spec::Unsatisfiable);
        }
        return Some(Spec::Bytes(size.saturating_sub(count), size - 1));
    }
    let start: usize = first.parse().ok()?;
    let end = if last.is_empty() {
        size.saturating_sub(1)
    } else {
        let end: usize = last.parse().ok()?;
        if end < start {
            return None;
        }
        end.min(size.saturating_sub(1))
    };
    if start >= size {
        return Some(Spec::Unsatisfiable);
    }
    Some(Spec::Bytes(start, end))
}

impl Fetcher for MediaSite {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if self.data_urls && request.url.scheme() == "data" {
            return swb_net::NetworkFetcher::new().fetch(request);
        }
        let prefix = format!("/{}/", self.folder);
        let path = request.url.path().to_owned();
        let Some(name) = path.strip_prefix(&prefix) else {
            return Err(NetError::NotInFixture(request.url.clone()));
        };
        if name == format!("{}.html", self.folder) {
            return Ok(MediaSite::reply(
                request,
                200,
                vec![("content-type".to_owned(), "text/html".to_owned())],
                self.html.as_bytes().to_vec(),
            ));
        }
        if name == "__log" {
            let entries: Vec<Value> = self
                .log
                .lock()
                .unwrap()
                .iter()
                .map(|e| {
                    json!({
                        "path": e.path,
                        "headers": { "range": e.range },
                        "status": e.status,
                        "sent": e.sent,
                    })
                })
                .collect();
            return Ok(MediaSite::reply(
                request,
                200,
                vec![("content-type".to_owned(), "application/json".to_owned())],
                Value::Array(entries).to_string().into_bytes(),
            ));
        }
        let host = request.url.host_str().unwrap_or_default();
        let detour = self
            .detours
            .iter()
            .find(|d| d.name == name && d.host == host);
        if let Some(detour) = detour
            && detour.seen.fetch_add(1, Ordering::Relaxed) >= detour.bodies
        {
            detour.wait_released();
            let location = ("location".to_owned(), detour.to.to_owned());
            return Ok(MediaSite::reply(request, 302, vec![location], Vec::new()));
        }
        if let Some(file) = self.files.get(name) {
            let mut response = self.serve_file(request, name, file);
            if let Some(detour) = detour {
                response.body.truncate(detour.cut);
            }
            return Ok(response);
        }
        self.log.lock().unwrap().push(Logged {
            path: name.to_owned(),
            range: request.headers.get("range").map(str::to_owned),
            status: 404,
            sent: 0,
        });
        Ok(MediaSite::reply(request, 404, Vec::new(), Vec::new()))
    }

    fn fetch_stream(&self, request: &Request) -> Result<StreamResponse, NetError> {
        let mut response = self.fetch(request)?;
        Ok(match self.slow {
            Some((chunk, pause)) => {
                let body = std::mem::take(&mut response.body);
                StreamResponse {
                    head: response,
                    body: Box::new(SlowBody {
                        data: std::io::Cursor::new(body),
                        chunk: chunk.max(1),
                        pause,
                        first: true,
                    }),
                }
            }
            None => StreamResponse::buffered(response),
        })
    }
}
