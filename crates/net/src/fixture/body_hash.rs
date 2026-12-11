//! The request body hash with the `request_body_ignore` rules of
//! `fixture.json` (M20 step 6a).
//!
//! A page can send a request body that holds a value that changes with
//! every visit (`YouTube`'s `adSignalsInfo`, a time stamp). A rule gives a URL
//! pattern and JSON member names; the hash of a body of a matching URL is
//! the hash of its canonical JSON text without those members. This module
//! implements the rule of the capture tool (`tools/swbtools/manifest.py`,
//! `BodyIgnore.normalize`), byte for byte: both sides read the shared test
//! vectors `crates/net/testdata/body_ignore_vectors.json`.
//!
//! The rule:
//!
//! 1. A body that starts with the gzip magic bytes is decompressed (all
//!    members; zero bytes after a member are skipped, as Python's `gzip`
//!    does); more than [`MAX_DECOMPRESSED`] bytes, or any error, keeps the
//!    plain hash. A plain body of more than [`MAX_DECOMPRESSED`] bytes
//!    keeps the plain hash too.
//! 2. The text is UTF-8 (a leading byte order mark is skipped) and a JSON
//!    text as Python's `json.loads` reads it: it also accepts `NaN`,
//!    `Infinity` and `-Infinity`, takes the last of equal member names, and
//!    keeps a lone surrogate escape. An integer of more than 4300 digits,
//!    and containers nested more than [`MAX_DEPTH`] deep, are errors. Any
//!    other error keeps the plain hash.
//! 3. The members named in the rule are left out at any depth.
//! 4. The text is written as Python's
//!    `json.dumps(value, sort_keys=True)`: members sorted by code point,
//!    `", "` and `": "` as separators, non-ASCII as `\uXXXX` escapes
//!    (surrogate pairs above U+FFFF), a float as Python's `repr`.
//! 5. The hash is that of the written text.
//!
//! The URL pattern is an ECMAScript regular expression here and a Python
//! regular expression in the tool, searched in the URL without the
//! fragment; a rule uses only the syntax that both read in the same way.

use std::collections::BTreeMap;
use std::io::Read;

use flate2::bufread::GzDecoder;
use swb_js_regexp::{Flags, Regex};
use swb_js_text::String16;

use super::request_body_hash;
use crate::slow::url_matches;

/// The largest decompressed gzip body that a rule reads. A larger body (a
/// gzip bomb from a page in replay mode) keeps its plain hash.
pub(crate) const MAX_DECOMPRESSED: u64 = 16 << 20;

/// The deepest nesting of arrays and objects that a rule reads.
pub(crate) const MAX_DEPTH: usize = 512;

/// The longest integer (in digits) that Python's `int` reads.
const MAX_INT_DIGITS: usize = 4300;

/// A rule of `request_body_ignore`.
#[derive(Debug)]
pub(crate) struct BodyIgnore {
    url: Regex,
    /// The member names as code points.
    keys: Vec<Vec<u32>>,
}

impl BodyIgnore {
    /// A rule for the URLs where `pattern` is found, leaving out the members
    /// `keys`. The error is the text of the pattern error.
    pub(crate) fn new(pattern: &str, keys: &[String]) -> Result<BodyIgnore, String> {
        let units = String16::from(pattern);
        let url = Regex::new(units.as_str16(), Flags::empty()).map_err(|e| e.to_string())?;
        let keys = keys
            .iter()
            .map(|key| key.chars().map(u32::from).collect())
            .collect();
        Ok(BodyIgnore { url, keys })
    }

    /// The canonical text of `body` without the ignored members, or `None`
    /// if the body is not JSON in the sense of the module documentation.
    fn normalize(&self, body: &[u8]) -> Option<String> {
        let unpacked;
        let body = if body.starts_with(&[0x1f, 0x8b]) {
            unpacked = gunzip(body)?;
            &unpacked
        } else if body.len() as u64 > MAX_DECOMPRESSED {
            return None;
        } else {
            body
        };
        let text = std::str::from_utf8(body).ok()?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let value = Parser { text, pos: 0 }.parse_document()?;
        let mut out = String::new();
        write_value(&value, &self.keys, &mut out);
        Some(out)
    }
}

/// The request body hash (`request_body` of an entry) of `body` for a
/// request to `url` (without fragment): the first rule that matches the URL
/// and reads the body decides; else the plain hash.
pub(crate) fn body_hash(rules: &[BodyIgnore], url: &str, body: &[u8]) -> String {
    for rule in rules {
        if url_matches(&rule.url, url)
            && let Some(text) = rule.normalize(body)
        {
            return request_body_hash(text.as_bytes());
        }
    }
    request_body_hash(body)
}

/// All members of a gzip body, or `None` if it is damaged or larger than
/// [`MAX_DECOMPRESSED`]. As Python's `gzip` module, it skips zero bytes
/// after a member and reads the next member, if any.
fn gunzip(body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        let zeros = rest.iter().take_while(|&&b| b == 0).count();
        rest = rest.get(zeros..)?;
        if rest.is_empty() {
            break;
        }
        // The bufread decoder takes exactly the bytes of one member.
        let room = (MAX_DECOMPRESSED + 1).saturating_sub(out.len() as u64);
        GzDecoder::new(&mut rest)
            .take(room)
            .read_to_end(&mut out)
            .ok()?;
        if out.len() as u64 > MAX_DECOMPRESSED {
            return None;
        }
    }
    Some(out)
}

/// A parsed JSON value. Objects are sorted by code point and keep the last
/// value of a name, as Python's `dict` after `sort_keys`.
enum Json {
    Null,
    Bool(bool),
    /// The integer as Python writes it (no sign for zero).
    Int(String),
    Float(f64),
    Str(Vec<u32>),
    Array(Vec<Json>),
    Object(BTreeMap<Vec<u32>, Json>),
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn parse_document(mut self) -> Option<Json> {
        self.skip_space();
        let value = self.parse_value(0)?;
        self.skip_space();
        (self.pos == self.text.len()).then_some(value)
    }

    fn rest(&self) -> &[u8] {
        self.text.as_bytes().get(self.pos..).unwrap_or_default()
    }

    fn skip_space(&mut self) {
        while matches!(self.rest().first(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.rest().first() == Some(&byte);
        if found {
            self.pos += 1;
        }
        found
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let found = self.rest().starts_with(word.as_bytes());
        if found {
            self.pos += word.len();
        }
        found
    }

    /// A value with `depth` containers around it.
    fn parse_value(&mut self, depth: usize) -> Option<Json> {
        match *self.rest().first()? {
            b'"' => {
                self.pos += 1;
                self.parse_string().map(Json::Str)
            }
            b'{' if depth < MAX_DEPTH => {
                self.pos += 1;
                self.parse_object(depth + 1)
            }
            b'[' if depth < MAX_DEPTH => {
                self.pos += 1;
                self.parse_array(depth + 1)
            }
            b'n' => self.eat_word("null").then_some(Json::Null),
            b't' => self.eat_word("true").then_some(Json::Bool(true)),
            b'f' => self.eat_word("false").then_some(Json::Bool(false)),
            b'N' => self.eat_word("NaN").then_some(Json::Float(f64::NAN)),
            b'I' => (self.eat_word("Infinity")).then_some(Json::Float(f64::INFINITY)),
            b'-' if self.rest().starts_with(b"-Infinity") => {
                self.pos += "-Infinity".len();
                Some(Json::Float(f64::NEG_INFINITY))
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => None,
        }
    }

    /// After `{`; `depth` counts this object.
    fn parse_object(&mut self, depth: usize) -> Option<Json> {
        let mut members = BTreeMap::new();
        self.skip_space();
        if self.eat(b'}') {
            return Some(Json::Object(members));
        }
        loop {
            self.skip_space();
            if !self.eat(b'"') {
                return None;
            }
            let key = self.parse_string()?;
            self.skip_space();
            if !self.eat(b':') {
                return None;
            }
            self.skip_space();
            let value = self.parse_value(depth)?;
            members.insert(key, value);
            self.skip_space();
            if self.eat(b'}') {
                return Some(Json::Object(members));
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }

    /// After `[`; `depth` counts this array.
    fn parse_array(&mut self, depth: usize) -> Option<Json> {
        let mut items = Vec::new();
        self.skip_space();
        if self.eat(b']') {
            return Some(Json::Array(items));
        }
        loop {
            self.skip_space();
            items.push(self.parse_value(depth)?);
            self.skip_space();
            if self.eat(b']') {
                return Some(Json::Array(items));
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }

    /// `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][-+]?[0-9]+)?`: an integer if it has
    /// neither a fraction nor an exponent, else a float.
    fn parse_number(&mut self) -> Option<Json> {
        let bytes = self.rest();
        let digits = |from: usize| {
            bytes
                .get(from..)
                .unwrap_or_default()
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count()
        };
        let mut end = usize::from(bytes.first() == Some(&b'-'));
        let int_digits = digits(end);
        // "-" alone is no number. A leading zero followed by a digit ("01")
        // is the number "0" and then a digit, which no JSON text allows.
        if int_digits == 0 || (bytes.get(end) == Some(&b'0') && int_digits > 1) {
            return None;
        }
        end += int_digits;
        let mut is_float = false;
        if bytes.get(end) == Some(&b'.') && digits(end + 1) > 0 {
            end += 1 + digits(end + 1);
            is_float = true;
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
            let exp_digits = digits(end + 1 + sign);
            if exp_digits > 0 {
                end += 1 + sign + exp_digits;
                is_float = true;
            }
        }
        if is_float {
            let token = std::str::from_utf8(bytes.get(..end)?).ok()?;
            let value: f64 = token.parse().ok()?;
            self.pos += end;
            return Some(Json::Float(value));
        }
        self.finish_int(end)
    }

    /// The integer token of `end` bytes.
    fn finish_int(&mut self, end: usize) -> Option<Json> {
        let token = std::str::from_utf8(self.rest().get(..end)?).ok()?;
        let (negative, digits) = match token.strip_prefix('-') {
            Some(digits) => (true, digits),
            None => (false, token),
        };
        if digits.len() > MAX_INT_DIGITS {
            return None;
        }
        let zero = digits.bytes().all(|b| b == b'0');
        let text = if negative && !zero { token } else { digits }.to_owned();
        self.pos += end;
        Some(Json::Int(text))
    }

    /// The characters of a string after its opening quote, as code points
    /// (a lone surrogate escape stays a surrogate code point).
    fn parse_string(&mut self) -> Option<Vec<u32>> {
        let mut out = Vec::new();
        loop {
            let rest = self.rest();
            let run = rest
                .iter()
                .position(|&b| b == b'"' || b == b'\\' || b < 0x20)?;
            // The run ends at an ASCII byte, so it is on a character boundary.
            let plain = self.text.get(self.pos..self.pos + run)?;
            out.extend(plain.chars().map(u32::from));
            let stop = *rest.get(run)?;
            self.pos += run + 1;
            match stop {
                b'"' => return Some(out),
                b'\\' => self.parse_escape(&mut out)?,
                _ => return None,
            }
        }
    }

    /// After a backslash.
    fn parse_escape(&mut self, out: &mut Vec<u32>) -> Option<()> {
        let escape = *self.rest().first()?;
        self.pos += 1;
        let unit = match escape {
            b'"' | b'\\' | b'/' => u32::from(escape),
            b'b' => 0x08,
            b'f' => 0x0c,
            b'n' => 0x0a,
            b'r' => 0x0d,
            b't' => 0x09,
            b'u' => {
                let high = self.parse_hex4()?;
                if (0xd800..0xdc00).contains(&high) && self.rest().starts_with(b"\\u") {
                    let saved = self.pos;
                    self.pos += 2;
                    match self.parse_hex4() {
                        Some(low) if (0xdc00..0xe000).contains(&low) => {
                            out.push(0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00));
                            return Some(());
                        }
                        _ => self.pos = saved,
                    }
                }
                high
            }
            _ => return None,
        };
        out.push(unit);
        Some(())
    }

    fn parse_hex4(&mut self) -> Option<u32> {
        let digits = self.rest().get(..4)?;
        let mut value = 0;
        for &digit in digits {
            value = value * 16 + char::from(digit).to_digit(16)?;
        }
        self.pos += 4;
        Some(value)
    }
}

/// Writes `value` as Python's `json.dumps(sort_keys=True)`, without the
/// object members named in `ignored`.
fn write_value(value: &Json, ignored: &[Vec<u32>], out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Int(text) => out.push_str(text),
        Json::Float(number) => out.push_str(&python_float(*number)),
        Json::Str(chars) => write_string(chars, out),
        Json::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_value(item, ignored, out);
            }
            out.push(']');
        }
        Json::Object(members) => {
            out.push('{');
            let kept = members.iter().filter(|(key, _)| !ignored.contains(key));
            for (index, (key, item)) in kept.enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_string(key, out);
                out.push_str(": ");
                write_value(item, ignored, out);
            }
            out.push('}');
        }
    }
}

/// A string as Python writes it with `ensure_ascii`: only the printable
/// ASCII characters stay, the others are `\uXXXX` escapes in lowercase.
fn write_string(chars: &[u32], out: &mut String) {
    use std::fmt::Write as _;
    out.push('"');
    for &c in chars {
        match c {
            0x22 => out.push_str("\\\""),
            0x5c => out.push_str("\\\\"),
            0x0a => out.push_str("\\n"),
            0x0d => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            0x20..=0x7e => out.extend(char::from_u32(c)),
            0..=0xffff => {
                let _ = write!(out, "\\u{c:04x}");
            }
            _ => {
                let v = c - 0x10000;
                let _ = write!(
                    out,
                    "\\u{:04x}\\u{:04x}",
                    0xd800 + (v >> 10),
                    0xdc00 + (v & 0x3ff)
                );
            }
        }
    }
    out.push('"');
}

/// A float as Python's `float.__repr__` (the shortest digits that read back
/// as the same number; an exponent below -4 or at 16 and above), and as
/// `json.dumps` writes the three special values.
fn python_float(number: f64) -> String {
    if number.is_nan() {
        return "NaN".to_owned();
    }
    if number.is_infinite() {
        return if number > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        }
        .to_owned();
    }
    let sign = if number.is_sign_negative() { "-" } else { "" };
    let (digits, exponent) = shortest_digits(number.abs());
    // The value is 0.DIGITS * 10^point.
    let point = exponent + 1;
    if point > -4 && point <= 16 {
        format!("{sign}{}", plain_float(&digits, point))
    } else {
        format!("{sign}{}", exponent_float(&digits, exponent))
    }
}

/// The digits and the decimal exponent (of the first digit) of the shortest
/// text that reads back as `number` (finite, not negative); of the texts of
/// that length, the one nearest to `number`, half to even, as Python's
/// `repr` chooses. Rust's `{:e}` finds the digit count, but at an exact
/// decimal tie it rounds up (`849888528764458.25` is `849888528764458.2` in
/// Python), so the digits come from a second, exact format. At a power of
/// two the gap below `number` is half the gap above it, and the nearest
/// text can read back as another number (2^-24 is `5.960464477539063e-08`,
/// not `...062e-08`); then the text of `{:e}` is the only one of its length.
fn shortest_digits(number: f64) -> (String, i32) {
    let shortest = format!("{number:e}");
    let mantissa = shortest.split_once('e').map_or(&*shortest, |(m, _)| m);
    let count = mantissa.chars().filter(char::is_ascii_digit).count();
    let exact = format!("{:.*e}", count.saturating_sub(1), number);
    let chosen = if exact.parse::<f64>() == Ok(number) {
        exact
    } else {
        shortest
    };
    let (mantissa, exponent) = chosen.split_once('e').unwrap_or((&chosen, "0"));
    let digits = mantissa.chars().filter(char::is_ascii_digit).collect();
    (digits, exponent.parse().unwrap_or(0))
}

/// The digits as a number without an exponent: `0.0001`, `123.45`, `1e15`
/// as `1000000000000000.0`. `point` is the position of the decimal point
/// relative to the first digit.
fn plain_float(digits: &str, point: i32) -> String {
    let count = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    if point <= 0 {
        format!("0.{}{digits}", "0".repeat(point.unsigned_abs() as usize))
    } else if point >= count {
        format!("{digits}{}.0", "0".repeat((point - count) as usize))
    } else {
        let (whole, fraction) = digits.split_at(point as usize);
        format!("{whole}.{fraction}")
    }
}

/// The digits with an exponent: `1.5e-07`, `1e+16`.
fn exponent_float(digits: &str, exponent: i32) -> String {
    let (first, rest) = digits.split_at(1);
    let fraction = if rest.is_empty() {
        String::new()
    } else {
        format!(".{rest}")
    };
    let exp_sign = if exponent < 0 { '-' } else { '+' };
    format!("{first}{fraction}e{exp_sign}{:02}", exponent.abs())
}

#[cfg(test)]
mod tests;
