//! Slow replay: late answers for the requests that match a rule (M15 step
//! 6b, ADR 0048 "Implementation notes (M15 step 6b)").
//!
//! The rules have the text of the Chromium replay tool's `--slow`
//! (`tools/swbtools/routing.py`, `SlowRule` and `parse_slow_rule`):
//! `after=N,count=N,delay=MS,rate=BYTES,stall,match=REGEX`. Of the requests
//! whose URL matches REGEX (searched in the URL) the first `after` are
//! served at once, the next `count` (all the rest without `count`) are
//! late by `delay` ms plus body size / `rate` seconds, or never with
//! `stall`. The first rule that matches a request counts it and decides.
//!
//! This module only decides which requests are late and by how much. The
//! [`Loader`](crate::Loader) asks at the start of a request (on the
//! caller's thread, so the count follows the order of the requests, not of
//! the worker threads) and puts the result on the
//! [`Completion`](crate::Completion); the page holds the completion until
//! its clock reaches the time (`crates/engine/src/page/late.rs`), so no
//! thread sleeps, and in virtual time the delay counts in page time.
//!
//! Bounds: at most [`MAX_RULES`] rules, a pattern of at most
//! [`MAX_PATTERN_BYTES`] bytes (the regular expression engine of the
//! JavaScript runtime also limits the size of the program), a match that
//! looks at the first [`MAX_URL_UNITS`] characters of the URL and runs at
//! most [`MATCH_STEPS`] steps, and a delay of at most [`MAX_DELAY_MS`].

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use log::warn;
use swb_js_regexp::{Flags, Regex};
use swb_js_text::{Str16, String16};
use thiserror::Error;
use url::Url;

use crate::error::NetError;
use crate::fetch::{Fetcher, StreamResponse};
use crate::request::Request;
use crate::response::Response;

/// The most rules in one list.
const MAX_RULES: usize = 32;

/// The longest pattern of a rule, in bytes.
const MAX_PATTERN_BYTES: usize = 1024;

/// The part of a URL that a pattern is matched against, in characters.
const MAX_URL_UNITS: usize = 8192;

/// The steps that one match may take.
const MATCH_STEPS: u64 = 1 << 20;

/// The memory that one match may use for backtracking, in bytes.
const MATCH_MEMORY: usize = 1 << 20;

/// The longest delay that a rule applies, in milliseconds (one hour).
const MAX_DELAY_MS: u64 = 3_600_000;

/// A rule that does not parse.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SlowRuleError {
    /// No `match=REGEX`, or an empty one.
    #[error("{0:?}: match=REGEX is required (and last)")]
    NoMatch(String),
    /// An item that is not `after`, `count`, `delay` or `rate` with a
    /// number, or `stall`.
    #[error("{rule:?}: bad item {item:?} (after=N, count=N, delay=MS, rate=BYTES, stall)")]
    BadItem {
        /// The rule text.
        rule: String,
        /// The item.
        item: String,
    },
    /// `rate=0`.
    #[error("{0:?}: rate must be above 0")]
    ZeroRate(String),
    /// The pattern is too long, or the regular expression does not
    /// compile.
    #[error("{rule:?}: bad regular expression: {reason}")]
    BadPattern {
        /// The rule text.
        rule: String,
        /// Why.
        reason: String,
    },
    /// More than [`MAX_RULES`] rules.
    #[error("at most {MAX_RULES} slow rules")]
    TooMany,
}

/// One rule. The fields are the keys of the text; the count of matching
/// requests is in [`SlowRules`].
#[derive(Clone)]
pub struct SlowRule {
    regex: Regex,
    /// The first `after` matching requests are served at once.
    pub after: u64,
    /// How many requests after those are late (`None`: all of them).
    pub count: Option<u64>,
    /// The delay in milliseconds (at most [`MAX_DELAY_MS`]: the parser
    /// clamps a longer one, as the replay tool's does).
    pub delay_ms: u64,
    /// The rate in bytes per second that adds body size / rate.
    pub rate: Option<u64>,
    /// The answer never comes.
    pub stall: bool,
}

impl fmt::Debug for SlowRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlowRule")
            .field("after", &self.after)
            .field("count", &self.count)
            .field("delay_ms", &self.delay_ms)
            .field("rate", &self.rate)
            .field("stall", &self.stall)
            .finish_non_exhaustive()
    }
}

impl SlowRule {
    /// Parses `after=N,count=N,delay=MS,rate=BYTES,stall,match=REGEX`:
    /// comma-separated `key=value` items; `match` is required and last (its
    /// value is the rest of the text, so that it can have commas); `stall`
    /// has no value. The text is read as `parse_slow_rule` of the replay
    /// tool reads it (`crates/net/tests/data/slow-rules.json` has the
    /// examples that both read): a number is ASCII digits and at most a
    /// `u64`, a `delay` above one hour is one hour, a key that repeats keeps
    /// its last value, `match=` is the first one in the text, and `stall`
    /// takes no value.
    pub fn parse(text: &str) -> Result<SlowRule, SlowRuleError> {
        let (head, pattern) = match text.split_once("match=") {
            Some((head, pattern)) if !pattern.is_empty() => (head, pattern),
            _ => return Err(SlowRuleError::NoMatch(text.to_owned())),
        };
        let (mut after, mut count, mut delay_ms, mut rate) = (0, None, 0, None);
        let mut stall = false;
        for item in head
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
        {
            if item == "stall" {
                stall = true;
                continue;
            }
            let bad = || SlowRuleError::BadItem {
                rule: text.to_owned(),
                item: item.to_owned(),
            };
            let (key, value) = item.split_once('=').ok_or_else(bad)?;
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            let number: u64 = value.parse().map_err(|_| bad())?;
            match key {
                "after" => after = number,
                "count" => count = Some(number),
                "delay" => delay_ms = number.min(MAX_DELAY_MS),
                "rate" => rate = Some(number),
                _ => return Err(bad()),
            }
        }
        if rate == Some(0) {
            return Err(SlowRuleError::ZeroRate(text.to_owned()));
        }
        let bad_pattern = |reason: String| SlowRuleError::BadPattern {
            rule: text.to_owned(),
            reason,
        };
        if pattern.len() > MAX_PATTERN_BYTES {
            return Err(bad_pattern(format!(
                "the pattern is longer than {MAX_PATTERN_BYTES} bytes"
            )));
        }
        let units = String16::from(pattern);
        let regex = Regex::new(units.as_str16(), Flags::empty())
            .map_err(|error| bad_pattern(error.to_string()))?;
        Ok(SlowRule {
            regex,
            after,
            count,
            delay_ms,
            rate,
            stall,
        })
    }

    /// True if the pattern is found in `url`. The part of the URL that is
    /// matched and the steps are bounded; a match that runs out counts as
    /// no match.
    fn matches(&self, url: &str) -> bool {
        url_matches(&self.regex, url)
    }
}

/// True if `regex` is found in `url`. The part of the URL that is matched
/// and the steps are bounded; a match that runs out counts as no match.
/// Also the matching of the replay routes ([`crate::route`]).
pub(crate) fn url_matches(regex: &Regex, url: &str) -> bool {
    // A URL is ASCII, so one byte is one code unit.
    let bytes = url.as_bytes();
    let bytes = bytes.get(..MAX_URL_UNITS).unwrap_or(bytes);
    match regex.exec(Str16::Latin1(bytes), 0, MATCH_STEPS, MATCH_MEMORY) {
        Ok(found) => found.is_some(),
        Err(error) => {
            warn!("URL pattern: {error}: the request counts as not matching");
            false
        }
    }
}

/// A list of rules and the number of requests that each has matched.
#[derive(Debug)]
pub struct SlowRules {
    rules: Vec<SlowRule>,
    matched: Vec<AtomicU64>,
}

impl SlowRules {
    /// A list of rules, in order (the first that matches a request decides).
    pub fn new(rules: Vec<SlowRule>) -> Result<SlowRules, SlowRuleError> {
        if rules.len() > MAX_RULES {
            return Err(SlowRuleError::TooMany);
        }
        let matched = rules.iter().map(|_| AtomicU64::new(0)).collect();
        Ok(SlowRules { rules, matched })
    }

    /// Parses the text of each rule ([`SlowRule::parse`]).
    pub fn parse_all<S: AsRef<str>>(texts: &[S]) -> Result<SlowRules, SlowRuleError> {
        if texts.len() > MAX_RULES {
            return Err(SlowRuleError::TooMany);
        }
        let rules = texts
            .iter()
            .map(|text| SlowRule::parse(text.as_ref()))
            .collect::<Result<_, _>>()?;
        SlowRules::new(rules)
    }

    /// The rules.
    pub fn rules(&self) -> &[SlowRule] {
        &self.rules
    }

    /// Counts a request for the first rule that matches its URL, and says
    /// whether it is late: `None` for a request that is served at once.
    /// Only `http:` and `https:` requests count, with the URL without its
    /// fragment, as the replay tool sees them. Call it once per request, in
    /// the order of the requests.
    pub fn claim(&self, url: &Url) -> Option<Claim> {
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        let text = url.as_str();
        let text = text.split_once('#').map_or(text, |(before, _)| before);
        let (number, rule) = self
            .rules
            .iter()
            .enumerate()
            .find(|(_, rule)| rule.matches(text))?;
        let seen = self.matched.get(number)?.fetch_add(1, Ordering::Relaxed) + 1;
        let late_number = seen.checked_sub(rule.after).filter(|&n| n > 0)?;
        if rule.count.is_some_and(|count| late_number > count) {
            return None;
        }
        Some(Claim {
            delay_ms: rule.delay_ms,
            rate: rule.rate,
            stall: rule.stall,
        })
    }
}

/// A request that a rule made late; [`Claim::lateness`] gives the time once
/// the size of the body is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claim {
    delay_ms: u64,
    rate: Option<u64>,
    stall: bool,
}

impl Claim {
    /// How late the answer of `body_len` bytes is: `None` for no delay
    /// (`delay=0` without a rate).
    pub fn lateness(self, body_len: usize) -> Option<Late> {
        if self.stall {
            return Some(Late::Never);
        }
        let by_rate = self
            .rate
            .map_or(0, |rate| (body_len as u64).saturating_mul(1000) / rate);
        let ms = self.delay_ms.saturating_add(by_rate).min(MAX_DELAY_MS);
        (ms > 0).then(|| Late::After(Duration::from_millis(ms)))
    }
}

/// How late a completion is ([`Completion::late`](crate::Completion::late)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Late {
    /// The page gets the completion this long after it started the
    /// request.
    After(Duration),
    /// The page never gets it (`stall`).
    Never,
}

/// A fetcher that carries slow rules for the [`Loader`](crate::Loader) that
/// uses it, and otherwise passes every call to the fetcher inside.
pub struct SlowFetcher {
    inner: Arc<dyn Fetcher>,
    rules: SlowRules,
}

impl SlowFetcher {
    /// Wraps `inner`.
    pub fn new(inner: Arc<dyn Fetcher>, rules: SlowRules) -> SlowFetcher {
        SlowFetcher { inner, rules }
    }
}

impl Fetcher for SlowFetcher {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        self.inner.fetch(request)
    }

    fn fetch_stream(&self, request: &Request) -> Result<StreamResponse, NetError> {
        self.inner.fetch_stream(request)
    }

    fn cookie_jar(&self) -> Option<&crate::cookies::CookieJar> {
        self.inner.cookie_jar()
    }

    fn slow_rules(&self) -> Option<&SlowRules> {
        Some(&self.rules)
    }

    fn socket_dialer(&self) -> Option<&crate::SocketDialer> {
        self.inner.socket_dialer()
    }

    fn http_cache(&self) -> Option<&crate::HttpCache> {
        self.inner.http_cache()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("a test URL")
    }

    fn rules(texts: &[&str]) -> SlowRules {
        SlowRules::parse_all(texts).expect("the test rules parse")
    }

    #[test]
    fn a_rule_has_its_keys_and_the_rest_of_the_text_as_the_pattern() {
        let rule = SlowRule::parse("after=1,count=2,delay=6000,rate=500,stall,match=/a,b\\.m4s")
            .expect("parses");
        assert_eq!(
            (rule.after, rule.count, rule.delay_ms, rule.rate, rule.stall),
            (1, Some(2), 6000, Some(500), true)
        );
        assert!(rule.matches("https://x.test/a,b.m4s"));
        assert!(!rule.matches("https://x.test/ab.m4s"));
    }

    #[test]
    fn bad_rules_are_errors() {
        for text in [
            "",
            "delay=5",
            "delay=5,match=",
            "delay=x,match=a",
            "delay=,match=a",
            "delay=-1,match=a",
            "speed=5,match=a",
            "rate=0,match=a",
            "after=99999999999999999999999,match=a",
            "match=(",
        ] {
            assert!(SlowRule::parse(text).is_err(), "{text}");
        }
        let long = format!("match={}", "a".repeat(MAX_PATTERN_BYTES + 1));
        assert!(SlowRule::parse(&long).is_err());
        let many = vec!["match=a"; MAX_RULES + 1];
        assert_eq!(
            SlowRules::parse_all(&many).unwrap_err(),
            SlowRuleError::TooMany
        );
    }

    #[test]
    fn the_window_of_late_requests_is_after_and_count() {
        let rules = rules(&["after=1,count=2,delay=100,match=/s"]);
        let late: Vec<bool> = (0..5)
            .map(|_| rules.claim(&url("https://x.test/s")).is_some())
            .collect();
        assert_eq!(late, [false, true, true, false, false]);
        // A request that matches nothing is not counted.
        assert!(rules.claim(&url("https://x.test/other")).is_none());
    }

    #[test]
    fn without_count_all_later_requests_are_late() {
        let rules = rules(&["after=1,delay=100,match=/s"]);
        let late: Vec<bool> = (0..4)
            .map(|_| rules.claim(&url("https://x.test/s")).is_some())
            .collect();
        assert_eq!(late, [false, true, true, true]);
    }

    #[test]
    fn count_0_makes_no_request_late() {
        let rules = rules(&["count=0,delay=100,match=/s"]);
        assert!((0..3).all(|_| rules.claim(&url("https://x.test/s")).is_none()));
    }

    #[test]
    fn the_first_rule_that_matches_counts_and_decides() {
        let rules = rules(&["count=1,delay=10,match=/a", "delay=20,match=/a|/b"]);
        let a = |n: usize| rules.claim(&url(&format!("https://x.test/a{n}")));
        assert_eq!(
            a(1).expect("late").lateness(0),
            Some(Late::After(Duration::from_millis(10)))
        );
        // The first rule has used its count: the request is served at once,
        // the second rule does not see it.
        assert!(a(2).is_none());
        let b = rules.claim(&url("https://x.test/b")).expect("late");
        assert_eq!(b.lateness(0), Some(Late::After(Duration::from_millis(20))));
    }

    #[test]
    fn the_delay_adds_the_size_over_the_rate_and_stall_never_ends() {
        let rules = rules(&[
            "delay=100,rate=1000,match=/rate",
            "stall,match=/stall",
            "match=/none",
            "delay=99999999999,match=/long",
        ]);
        let claim = |path: &str| rules.claim(&url(&format!("https://x.test/{path}")));
        assert_eq!(
            claim("rate").expect("late").lateness(2500),
            Some(Late::After(Duration::from_millis(2600)))
        );
        assert_eq!(claim("stall").expect("late").lateness(5), Some(Late::Never));
        assert_eq!(claim("none").expect("claimed").lateness(5), None);
        assert_eq!(
            claim("long").expect("late").lateness(5),
            Some(Late::After(Duration::from_millis(MAX_DELAY_MS)))
        );
    }

    #[test]
    fn the_pattern_is_searched_in_the_url_without_the_fragment() {
        let rules = rules(&["delay=1,match=\\?sig=1$|/x#"]);
        assert!(rules.claim(&url("https://x.test/p?sig=1")).is_some());
        // The fragment is not part of the URL that the pattern sees.
        assert!(rules.claim(&url("https://x.test/x#frag")).is_none());
    }

    #[test]
    fn only_http_requests_count() {
        let rules = rules(&["delay=1,match=."]);
        assert!(rules.claim(&url("data:text/plain,a")).is_none());
        assert!(rules.claim(&url("about:blank")).is_none());
        assert!(rules.claim(&url("http://x.test/")).is_some());
    }

    #[test]
    fn a_match_that_takes_too_many_steps_counts_as_no_match() {
        let rules = rules(&["delay=1,match=(a*)*b"]);
        let long = format!("https://x.test/{}", "a".repeat(5000));
        assert!(rules.claim(&url(&long)).is_none());
    }

    #[test]
    fn a_long_url_is_matched_on_its_first_characters() {
        let rules = rules(&["delay=1,match=end$"]);
        let long = format!("https://x.test/{}end", "a".repeat(MAX_URL_UNITS));
        assert!(rules.claim(&url(&long)).is_none());
    }

    /// The examples that the replay tool's parser reads too
    /// (`tools/tests/test_slow_replay.py`).
    #[test]
    fn the_examples_of_the_replay_tool_read_the_same_way() {
        let data: serde_json::Value =
            serde_json::from_str(include_str!("../tests/data/slow-rules.json"))
                .expect("the examples are JSON");
        let examples = data.as_array().expect("a list");
        assert!(examples.len() >= 8);
        for example in examples {
            let text = example["text"].as_str().expect("text");
            let parsed = SlowRule::parse(text);
            let Some(rule) = example.get("rule") else {
                assert!(parsed.is_err(), "{text}");
                continue;
            };
            let parsed = parsed.unwrap_or_else(|error| panic!("{text}: {error}"));
            assert_eq!(
                parsed.after,
                rule["after"].as_u64().expect("after"),
                "{text}"
            );
            assert_eq!(parsed.count, rule["count"].as_u64(), "{text}");
            assert_eq!(
                parsed.delay_ms,
                rule["delay"].as_u64().expect("delay"),
                "{text}"
            );
            assert_eq!(parsed.rate, rule["rate"].as_u64(), "{text}");
            assert_eq!(
                parsed.stall,
                rule["stall"].as_bool().expect("stall"),
                "{text}"
            );
            for probe in rule["urls"].as_array().expect("urls") {
                let url = probe["url"].as_str().expect("url");
                let want = probe["matches"].as_bool().expect("matches");
                assert_eq!(parsed.matches(url), want, "{text} on {url}");
            }
        }
    }
}
