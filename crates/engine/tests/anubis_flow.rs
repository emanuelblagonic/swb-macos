//! The challenge of git.kernel.org from its first request to the list of repositories (M22
//! step 4), without the network: a site in memory serves the challenge page of the local fixture
//! `fixtures/js/git-kernel-org-challenge` (Anubis 1.28.2, method `fast`) and, for a visitor
//! with the cookie, the list page of `fixtures/js/git-kernel-org`. Both fixtures are local (they
//! hold the site's scripts): without them the tests skip. `SWB_FIXTURES_JS` names another
//! directory of fixtures (a worktree has none of its own).
//!
//! How the server checks, from the page's own scripts and the exchange in the fixture: the page
//! takes `challenge.randomData` and `rules.difficulty` from the JSON in its head, its workers
//! look for a nonce for which the SHA-256 of `randomData` and the decimal nonce, in lower case
//! hex, starts with `difficulty` zeros, and the page then sends the browser to
//! `/.within.website/x/cmd/anubis/api/pass-challenge?id=...&response=HASH&nonce=N&redir=/&
//! elapsedTime=MS`. The test's site recomputes the hash from `randomData` and the nonce,
//! compares it with `response`, checks the zeros and the challenge `id`, and answers with a
//! redirect to `redir` and the cookie `techaro.lol-anubis-auth` (the live cookie has `Secure`,
//! `SameSite=None` and `Partitioned`; the test's too). A request of `/` with that cookie gets
//! the list. The difficulty of the tests that run in virtual time is 3 (the page's two numbers
//! are changed in the text that the site serves), so that they take seconds.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a test program")]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use swb_engine::{ClockMode, Page, PageClock, Size, Url};
use swb_net::{
    CookieJar, Destination, Fetcher, Headers, NetError, ReplayFetcher, Request, Response,
};

mod common;
use common::{evaluate_json, new_page, on_page_thread};

const LONG: Duration = Duration::from_secs(300);

/// The directory of the local fixtures.
fn fixtures() -> PathBuf {
    std::env::var_os("SWB_FIXTURES_JS").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/js"),
        PathBuf::from,
    )
}

/// What the site did, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    /// The challenge page.
    Challenge,
    /// The answer to the challenge was right, with the nonce.
    Passed(u64),
    /// The answer was refused, with the reason.
    Refused(String),
    /// The list of repositories.
    List,
}

struct Anubis {
    /// The challenge of the page with this text instead of the recorded `randomData`.
    page_text: Option<(String, String)>,
    challenge: ReplayFetcher,
    list: ReplayFetcher,
    jar: CookieJar,
    difficulty: usize,
    id: String,
    random_data: String,
    log: Mutex<Vec<(Instant, Event)>>,
}

const AUTH_COOKIE: &str = "techaro.lol-anubis-auth";
const PASS: &str = "/.within.website/x/cmd/anubis/api/pass-challenge";

/// The lower case hex of the SHA-256 of `text`.
fn sha256_hex(text: &str) -> String {
    use std::fmt::Write;
    Sha256::digest(text)
        .iter()
        .fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// The text between `start` and `end` in `text` (the first one).
fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let from = text.find(start).expect("the start") + start.len();
    let to = text[from..].find(end).expect("the end") + from;
    &text[from..to]
}

impl Anubis {
    fn new(challenge: &Path, list: &Path, difficulty: usize) -> Anubis {
        let challenge = ReplayFetcher::load(challenge).unwrap();
        let page = challenge
            .fetch(&Request::get(
                Url::parse("https://git.kernel.org/").unwrap(),
                Destination::Document,
            ))
            .unwrap();
        let html = String::from_utf8(page.body).unwrap();
        let json = between(
            &html,
            r#"<script id="anubis_challenge" type="application/json">"#,
            "</script>",
        );
        let json: serde_json::Value = serde_json::from_str(json.trim()).unwrap();
        Anubis {
            page_text: None,
            challenge,
            list: ReplayFetcher::load(list).unwrap(),
            jar: CookieJar::default(),
            difficulty,
            id: json["challenge"]["id"].as_str().unwrap().to_owned(),
            random_data: json["challenge"]["randomData"].as_str().unwrap().to_owned(),
            log: Mutex::new(Vec::new()),
        }
    }

    /// The same site with another `randomData`: another challenge with another solution.
    fn with_random_data(mut self, random_data: String) -> Anubis {
        self.page_text = Some((self.random_data.clone(), random_data.clone()));
        self.random_data = random_data;
        self
    }

    fn note(&self, event: Event) {
        self.log.lock().unwrap().push((Instant::now(), event));
    }

    fn events(&self) -> Vec<Event> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .map(|(_, e)| e.clone())
            .collect()
    }

    /// When the first event `wanted` happened.
    fn when(&self, wanted: impl Fn(&Event) -> bool) -> Option<Instant> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .find(|(_, e)| wanted(e))
            .map(|(t, _)| *t)
    }

    fn respond(request: &Request, status: u16, headers: Headers, body: Vec<u8>) -> Response {
        Response {
            url: request.url.clone(),
            status,
            headers,
            body,
            redirected: false,
        }
    }

    /// The answer to the request of the challenge's result.
    fn pass(&self, request: &Request) -> Response {
        let query: std::collections::HashMap<String, String> = request
            .url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let get = |name: &str| query.get(name).map_or("", String::as_str);
        let nonce = get("nonce").parse::<u64>();
        let expected = nonce
            .as_ref()
            .ok()
            .map(|n| sha256_hex(&format!("{}{n}", self.random_data)));
        let refusal = if get("id") != self.id {
            Some("the id")
        } else if expected.as_deref() != Some(get("response")) {
            Some("the hash does not follow from the nonce")
        } else if !get("response").starts_with(&"0".repeat(self.difficulty)) {
            Some("too few zeros")
        } else {
            None
        };
        let mut headers = Headers::default();
        if let Some(reason) = refusal {
            self.note(Event::Refused(reason.to_owned()));
            headers.append("content-type", "text/plain");
            return Anubis::respond(request, 403, headers, reason.as_bytes().to_vec());
        }
        self.note(Event::Passed(nonce.unwrap()));
        let redir = get("redir");
        let location = request.url.join(redir).unwrap();
        headers.append("location", location.as_str());
        headers.append(
            "set-cookie",
            format!(
                "{AUTH_COOKIE}=token; Path=/; Max-Age=604800; Secure; SameSite=None; Partitioned"
            ),
        );
        Anubis::respond(request, 302, headers, Vec::new())
    }

    fn challenge_page(&self, request: &Request) -> Response {
        self.note(Event::Challenge);
        let mut response = self.challenge.fetch(request).unwrap();
        // The page has the difficulty twice: in the rules and in the challenge.
        let html = String::from_utf8(response.body).unwrap();
        let mut html = html.replace(
            r#""difficulty":5"#,
            &format!(r#""difficulty":{}"#, self.difficulty),
        );
        if let Some((old, new)) = &self.page_text {
            assert!(
                html.contains(old.as_str()),
                "the recorded randomData is in the page"
            );
            html = html.replace(old, new);
        }
        response.body = html.into_bytes();
        response
    }
}

impl Fetcher for Anubis {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let cookie = self.jar.cookie_header(request).unwrap_or_default();
        let url = request.url.as_str();
        let mut response = if request.url.path() == PASS {
            self.pass(request)
        } else if url == "https://git.kernel.org/" && !cookie.contains(AUTH_COOKIE) {
            self.challenge_page(request)
        } else if url == "https://git.kernel.org/" {
            self.note(Event::List);
            self.list.fetch(request)?
        } else if request.url.path().starts_with("/.within.website/") {
            self.challenge.fetch(request)?
        } else {
            self.list.fetch(request)?
        };
        self.jar.store_response_cookies(request, &response.headers);
        response.url = request.url.clone();
        Ok(response)
    }

    fn cookie_jar(&self) -> Option<&CookieJar> {
        Some(&self.jar)
    }
}

/// The fixtures, or `None` (the test skips).
fn local_fixtures() -> Option<(PathBuf, PathBuf)> {
    let root = fixtures();
    let (challenge, list) = (
        root.join("git-kernel-org-challenge"),
        root.join("git-kernel-org"),
    );
    if challenge.join("fixture.json").exists() && list.join("fixture.json").exists() {
        Some((challenge, list))
    } else {
        eprintln!("skipped: no fixtures in {}", root.display());
        None
    }
}

fn open(site: Arc<Anubis>, mode: ClockMode) -> Page {
    let mut page = new_page(site, 2, Size::new(1000.0, 700.0));
    page.set_javascript(true);
    if mode == ClockMode::Virtual {
        page.set_clock(PageClock::new(mode, Some(1_700_000_000_000.0)));
    }
    page.navigate(Url::parse("https://git.kernel.org/").unwrap());
    assert!(page.wait_until_loaded(LONG));
    let runtime = page.script_runtime_mut().unwrap();
    runtime.set_time_limit(LONG);
    runtime.set_script_budget(LONG);
    page
}

/// Runs the page until `source` is true.
fn until(page: &mut Page, source: &str) {
    let end = Instant::now() + LONG;
    let mut report = Instant::now() + Duration::from_secs(10);
    while evaluate_json(page, source) != serde_json::json!(true) {
        if Instant::now() > report {
            report += Duration::from_secs(10);
            eprintln!(
                "waiting: {:?}",
                evaluate_json(
                    page,
                    "[location.href, document.getElementById('status')?.innerText]"
                )
            );
        }
        assert!(
            Instant::now() < end,
            "{source}: {:?} {:?}",
            evaluate_json(
                page,
                "[location.href, document.title, document.body.innerText.slice(0, 200)]"
            ),
            page.console_messages()
        );
        page.run_event_loop(Duration::from_millis(5), LONG);
    }
}

const LIST_SHOWS: &str = "document.title === 'Kernel.org git repositories' \
     && document.querySelectorAll('table.list tr').length > 100";

#[test]
fn the_challenge_solves_itself_and_the_list_shows() {
    let Some((challenge, list)) = local_fixtures() else {
        return;
    };
    on_page_thread(move || {
        let site = Arc::new(Anubis::new(&challenge, &list, 3));
        let mut page = open(Arc::clone(&site), ClockMode::Virtual);
        assert_eq!(
            evaluate_json(&mut page, "document.title"),
            serde_json::json!("Making sure you're not a bot!")
        );
        until(&mut page, LIST_SHOWS);
        let events = site.events();
        assert!(
            matches!(
                events.as_slice(),
                [Event::Challenge, Event::Passed(_), Event::List]
            ),
            "{events:?}"
        );
        assert_eq!(
            evaluate_json(
                &mut page,
                "document.getElementById('anubis_challenge') === null"
            ),
            serde_json::json!(true)
        );
        // The cookie is in the jar: a reload shows the list and no challenge.
        let seen = site.events().len();
        page.reload();
        assert!(page.wait_until_loaded(LONG));
        until(&mut page, LIST_SHOWS);
        assert_eq!(&site.events()[seen..], [Event::List]);
        assert_eq!(page.worker_threads().count(), 0);
    });
}

/// A solution that does not follow from the challenge gets no cookie: the site checks.
#[test]
fn the_site_refuses_a_wrong_answer() {
    let Some((challenge, list)) = local_fixtures() else {
        return;
    };
    let site = Anubis::new(&challenge, &list, 3);
    let url = |query: &str| {
        Request::get(
            Url::parse(&format!("https://git.kernel.org{PASS}?{query}")).unwrap(),
            Destination::Document,
        )
    };
    let id = site.id.clone();
    let good = (0u64..).find_map(|n| {
        let hex = sha256_hex(&format!("{}{n}", site.random_data));
        hex.starts_with("000").then_some((n, hex))
    });
    let (nonce, hash) = good.unwrap();
    let ok = site
        .fetch(&url(&format!(
            "id={id}&response={hash}&nonce={nonce}&redir=/"
        )))
        .unwrap();
    assert_eq!(ok.status, 302);
    let wrong_nonce = site
        .fetch(&url(&format!(
            "id={id}&response={hash}&nonce={}&redir=/",
            nonce + 1
        )))
        .unwrap();
    let wrong_id = site
        .fetch(&url(&format!("id=x&response={hash}&nonce={nonce}&redir=/")))
        .unwrap();
    let no_zeros = site
        .fetch(&url(&format!(
            "id={id}&response={}&nonce=1&redir=/",
            "f".repeat(64)
        )))
        .unwrap();
    assert_eq!(
        [wrong_nonce.status, wrong_id.status, no_zeros.status],
        [403, 403, 403]
    );
}

/// The challenge as the GUI runs it: difficulty 5 (the live page's), real time, two workers
/// (swb reports four cores, so the page starts two). Prints the time to the answer and the
/// hash rate of one worker; `cargo test --release -p swb-engine --test anubis_flow --
/// --ignored --nocapture`. The recorded challenge has its first solution at the nonce
/// 205,090, which the first of two workers finds after 102,546 hashes.
#[test]
#[ignore = "a measurement in real time"]
fn the_challenge_at_difficulty_5_in_real_time() {
    let Some((challenge, list)) = local_fixtures() else {
        return;
    };
    on_page_thread(move || {
        let site = Arc::new(Anubis::new(&challenge, &list, 5));
        let start = Instant::now();
        let mut page = open(Arc::clone(&site), ClockMode::Real);
        until(&mut page, LIST_SHOWS);
        let passed = site.when(|e| matches!(e, Event::Passed(_))).unwrap();
        let seconds = passed.duration_since(start).as_secs_f64();
        let events = site.events();
        eprintln!(
            "answer after {seconds:.2} s; list shown after {:.2} s; {events:?}",
            start.elapsed().as_secs_f64()
        );
        eprintln!(
            "per worker {:.1} kH/s (102,546 hashes); the mean challenge (1,048,576 hashes, two workers) would take {:.1} s",
            102.546 / seconds,
            1_048_576.0 / 2.0 / (102_546.0 / seconds)
        );
        assert!(matches!(
            events.as_slice(),
            [Event::Challenge, Event::Passed(205_090), Event::List]
        ));
    });
}

/// Ten other challenges of difficulty 5, one after the other, as the GUI runs them: the times to
/// the answer, their mean (the goal of the works list is a mean below 30 s) and the hash rate of
/// a worker. Run as the test above.
#[test]
#[ignore = "a measurement in real time"]
fn ten_challenges_at_difficulty_5_in_real_time() {
    let Some((challenge, list)) = local_fixtures() else {
        return;
    };
    on_page_thread(move || {
        let mut times = Vec::new();
        let mut rates = Vec::new();
        for i in 0..10u32 {
            let random = sha256_hex(&format!("challenge {i}"));
            let site = Arc::new(Anubis::new(&challenge, &list, 5).with_random_data(random));
            let start = Instant::now();
            let mut page = open(Arc::clone(&site), ClockMode::Real);
            until(&mut page, LIST_SHOWS);
            let passed = site.when(|e| matches!(e, Event::Passed(_))).unwrap();
            let seconds = passed.duration_since(start).as_secs_f64();
            let Some(Event::Passed(nonce)) = site.events().into_iter().nth(1) else {
                panic!("{:?}", site.events());
            };
            let hashes = (nonce / 2 + 1) as f64;
            eprintln!(
                "challenge {i}: nonce {nonce}, {seconds:.2} s, {:.0} kH/s a worker",
                hashes / seconds / 1000.0
            );
            times.push(seconds);
            rates.push(hashes / seconds / 1000.0);
        }
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let rate = rates.iter().sum::<f64>() / rates.len() as f64;
        eprintln!(
            "mean {mean:.2} s, longest {:.2} s, {rate:.0} kH/s a worker",
            times.iter().copied().fold(0.0, f64::max)
        );
    });
}
