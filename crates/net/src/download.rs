//! Downloads: a navigation whose response is a file to save.
//!
//! A navigation finds out at the response head whether it gets a document or a
//! file ([`DownloadSlot`]). The body of a file then does not go into memory: the
//! open response waits in the slot, and the loader completes with its head.
//!
//! [`file_name`] gives the name of the file: from `Content-Disposition` (RFC 6266,
//! <https://httpwg.org/specs/rfc6266.html>), else from the URL.

use std::fmt;
use std::sync::{Mutex, PoisonError};

use url::Url;

use crate::data_url::percent_decode;
use crate::fetch::StreamResponse;
use crate::response::Response;

/// Where the response of a navigation goes if it is a file
/// ([`Request::download`](crate::Request::download)).
pub struct DownloadSlot {
    is_file: fn(&Response) -> bool,
    response: Mutex<Option<StreamResponse>>,
}

impl DownloadSlot {
    /// A slot for the responses for whose head `is_file` is true.
    pub fn new(is_file: fn(&Response) -> bool) -> Self {
        DownloadSlot {
            is_file,
            response: Mutex::new(None),
        }
    }

    /// True if the response with this head is a file.
    pub(crate) fn takes(&self, head: &Response) -> bool {
        (self.is_file)(head)
    }

    pub(crate) fn put(&self, response: StreamResponse) {
        *self.response.lock().unwrap_or_else(PoisonError::into_inner) = Some(response);
    }

    /// The open response of a file, once.
    pub fn take(&self) -> Option<StreamResponse> {
        self.response
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl fmt::Debug for DownloadSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DownloadSlot")
    }
}

/// Two requests are equal if they have the same slot.
impl PartialEq for DownloadSlot {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for DownloadSlot {}

/// The parameters of a `Content-Disposition` value: the names in lower case, the
/// values without quotes.
fn parameters(value: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = value.split_once(';').map_or("", |(_, rest)| rest);
    while let Some((name, after)) = rest.split_once('=') {
        // A part without a value before the name.
        let name = name.rsplit(';').next().unwrap_or("").trim();
        let after = after.trim_start();
        let mut text = String::new();
        if let Some(quoted) = after.strip_prefix('"') {
            let mut chars = quoted.char_indices();
            let mut end = quoted.len();
            while let Some((index, c)) = chars.next() {
                match c {
                    '"' => {
                        end = index + 1;
                        break;
                    }
                    '\\' => text.extend(chars.next().map(|(_, c)| c)),
                    _ => text.push(c),
                }
            }
            rest = quoted.get(end..).unwrap_or("");
        } else {
            let (token, tail) = after.split_once(';').unwrap_or((after, ""));
            token.trim().clone_into(&mut text);
            rest = tail;
        }
        found.push((name.to_ascii_lowercase(), text));
    }
    found
}

/// The file name in a `Content-Disposition` value: `filename*` before `filename`.
fn disposition_name(value: &str) -> Option<String> {
    let parameters = parameters(value);
    let get = |name: &str| {
        let found = parameters.iter().find(|p| p.0 == name);
        found.map(|p| p.1.as_str())
    };
    // `filename*=UTF-8''na%C3%AFve.txt` (RFC 8187).
    let extended = get("filename*").and_then(|value| {
        let mut parts = value.splitn(3, '\'');
        let (charset, _language, name) = (parts.next()?, parts.next()?, parts.next()?);
        let bytes = percent_decode(name.as_bytes());
        if charset.eq_ignore_ascii_case("utf-8") {
            String::from_utf8(bytes).ok()
        } else {
            Some(bytes.into_iter().map(char::from).collect())
        }
    });
    extended.or_else(|| get("filename").map(str::to_owned))
}

/// True if the response asks to be saved (`Content-Disposition` with a type other
/// than `inline`; an unknown type counts as `attachment`, RFC 6266 section 4.2).
pub fn is_attachment(response: &Response) -> bool {
    response
        .headers
        .get("content-disposition")
        .is_some_and(|value| {
            let kind = value.split(';').next().unwrap_or("").trim();
            // A value that starts with a parameter has no type.
            !kind.is_empty() && !kind.contains('=') && !kind.eq_ignore_ascii_case("inline")
        })
}

/// The name for the file of `response`, safe as the name of a file in a folder:
/// `wanted` (the `download` attribute) after `Content-Disposition`, else the last
/// part of the URL's path, else `download`.
pub fn file_name(response: &Response, wanted: Option<&str>) -> String {
    let from_url = |url: &Url| {
        if !matches!(url.scheme(), "http" | "https" | "file") {
            return None;
        }
        let last = url.path_segments()?.next_back()?;
        Some(String::from_utf8_lossy(&percent_decode(last.as_bytes())).into_owned())
    };
    let named = |name: &String| !name.is_empty();
    response
        .headers
        .get("content-disposition")
        .and_then(disposition_name)
        .map(|name| safe_name(&name))
        .filter(named)
        .or_else(|| wanted.map(safe_name).filter(named))
        .or_else(|| from_url(&response.url).map(|n| safe_name(&n)).filter(named))
        .unwrap_or_else(|| "download".to_owned())
}

/// The most bytes of a file name (a file system allows 255, and a number and an
/// ending are added).
const MAX_NAME: usize = 200;

/// A name that stays in its folder, is not hidden and has no control characters
/// and no characters that change the direction of the text (`gpj.exe` that looks
/// like `exe.jpg`).
fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{2069}' | '\u{feff}')
        })
        .map(|c| if c == ':' { '_' } else { c })
        .collect();
    let clean = clean
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end();
    if clean.len() <= MAX_NAME {
        return clean.to_owned();
    }
    // The ending of a long name stays.
    let ending = clean
        .rfind('.')
        .filter(|&dot| clean.len() - dot <= 16)
        .and_then(|dot| clean.get(dot..))
        .unwrap_or("");
    let stem = clean.floor_char_boundary(MAX_NAME - ending.len());
    format!("{}{ending}", clean.get(..stem).unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::Headers;

    fn response(url: &str, disposition: Option<&str>) -> Response {
        let headers: Headers = disposition
            .into_iter()
            .map(|value| ("content-disposition", value.to_owned()))
            .collect();
        Response {
            url: Url::parse(url).expect("a valid URL"),
            status: 200,
            headers,
            body: Vec::new(),
            redirected: false,
        }
    }

    fn name(disposition: &str) -> String {
        file_name(&response("https://a.test/x.bin", Some(disposition)), None)
    }

    #[test]
    fn names_come_from_the_header() {
        assert_eq!(name("attachment; filename=a.pdf"), "a.pdf");
        assert_eq!(name("attachment; filename=\"a; b.pdf\"; x=1"), "a; b.pdf");
        assert_eq!(name(r#"attachment; filename="a\"b.pdf""#), "a\"b.pdf");
        assert_eq!(
            name("attachment; filename=\"e.txt\"; filename*=UTF-8''%C4%8Da%20b.txt"),
            "\u{10d}a b.txt"
        );
        assert_eq!(
            name("attachment; filename*=iso-8859-1'en'%A3.txt"),
            "\u{a3}.txt"
        );
        assert_eq!(name("attachment"), "x.bin");
        assert_eq!(name("attachment; filename=\"open"), "open");
        assert_eq!(name("attachment; filename="), "x.bin");
        assert_eq!(name("attachment; filename=\"a\\"), "a");
    }

    #[test]
    fn names_come_from_the_attribute_and_the_url() {
        let at = |url: &str, wanted| file_name(&response(url, None), wanted);
        assert_eq!(
            at("https://a.test/d/r%C4%8D.pdf?x=/y.z", None),
            "r\u{10d}.pdf"
        );
        assert_eq!(at("https://a.test/d/f.pdf", Some("own.pdf")), "own.pdf");
        assert_eq!(at("https://a.test/d/f.pdf", Some("")), "f.pdf");
        assert_eq!(at("https://a.test/", None), "download");
        assert_eq!(at("data:text/plain,abc/def", None), "download");
    }

    #[test]
    fn a_name_stays_in_its_folder() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("C:\\a\\b.exe"), "b.exe");
        assert_eq!(safe_name(".bashrc"), "bashrc");
        assert_eq!(safe_name(".."), "");
        assert_eq!(safe_name(". .bashrc"), "bashrc");
        assert_eq!(safe_name(" . .. "), "");
        assert_eq!(safe_name("a:b\n\0.txt"), "a_b.txt");
        assert_eq!(safe_name("exe\u{202e}gpj.exe"), "exegpj.exe");
        let long = safe_name(&format!("{}.pdf", "\u{10d}".repeat(300)));
        assert!(long.len() <= MAX_NAME);
        assert_eq!(long.rsplit_once('.').map(|n| n.1), Some("pdf"));
    }

    #[test]
    fn attachments() {
        let is = |value: Option<&str>| is_attachment(&response("https://a.test/", value));
        assert!(is(Some("attachment")) && is(Some("Attachment; filename=a")));
        assert!(is(Some("unknown")));
        assert!(!is(None) && !is(Some("inline; filename=a")) && !is(Some("filename=a")));
        assert!(!is(Some("")));
    }
}
