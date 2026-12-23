//! A script that runs before every other script of a page: the headless
//! runner's `--init-script FILE`, and the tests of the player on videojs.org,
//! as the replay tool's `--init-script` does in Chromium
//! (`tools/player/player-log.js`, docs/testing.md "The videojs.org player").
//! [`InitScriptFetcher`] inserts the script as an inline `script` at the
//! start of the `head` of one document; frames and other documents are not
//! changed. The insertion works on the bytes of the document: the rest of it
//! stays byte for byte as it was, whatever its encoding.

use swb_net::{CookieJar, Fetcher, NetError, Request, Response, StreamResponse, Url};

/// A fetcher that inserts a script into one document of another fetcher.
pub struct InitScriptFetcher<F> {
    inner: F,
    url: Url,
    script: String,
}

impl<F> InitScriptFetcher<F> {
    /// Wraps `inner`: the response for `url` gets `script` at the start of
    /// its `head`.
    pub fn new(inner: F, url: Url, script: String) -> Self {
        Self { inner, url, script }
    }
}

impl<F: Fetcher> Fetcher for InitScriptFetcher<F> {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let mut response = self.inner.fetch(request)?;
        if request.url == self.url && response.status == 200 {
            response.body = insert_init_script(&response.body, &self.script);
        }
        Ok(response)
    }

    fn fetch_stream(&self, request: &Request) -> Result<StreamResponse, NetError> {
        if request.url == self.url {
            self.fetch(request).map(StreamResponse::buffered)
        } else {
            self.inner.fetch_stream(request)
        }
    }

    fn cookie_jar(&self) -> Option<&CookieJar> {
        self.inner.cookie_jar()
    }

    fn slow_rules(&self) -> Option<&swb_net::SlowRules> {
        self.inner.slow_rules()
    }

    fn socket_dialer(&self) -> Option<&swb_net::SocketDialer> {
        self.inner.socket_dialer()
    }

    fn http_cache(&self) -> Option<&swb_net::HttpCache> {
        self.inner.http_cache()
    }
}

/// `html` with `<script>SCRIPT</script>` after its opening `head` tag (at the
/// start, after a UTF-8 byte order mark, when there is none). The other bytes
/// are unchanged. The script text cannot end its element early (`</script`,
/// in any case) or open a comment (`<!--`): a `\` goes after the `<`.
pub fn insert_init_script(html: &[u8], script: &str) -> Vec<u8> {
    let at = head_end(html).unwrap_or_else(|| {
        if html.starts_with(b"\xEF\xBB\xBF") {
            3
        } else {
            0
        }
    });
    let escaped = escape_script(script.as_bytes());
    let mut out = Vec::with_capacity(html.len() + escaped.len() + 17);
    out.extend_from_slice(&html[..at]);
    out.extend_from_slice(b"<script>");
    out.extend_from_slice(&escaped);
    out.extend_from_slice(b"</script>");
    out.extend_from_slice(&html[at..]);
    out
}

/// `script` with `</script` (any case) as `<\/script` and `<!--` as `<\!--`.
fn escape_script(script: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(script.len() + 8);
    for (i, &b) in script.iter().enumerate() {
        out.push(b);
        let rest = &script[i + 1..];
        let closes =
            rest.len() >= 7 && rest[0] == b'/' && rest[1..7].eq_ignore_ascii_case(b"script");
        if b == b'<' && (closes || rest.starts_with(b"!--")) {
            out.push(b'\\');
        }
    }
    out
}

/// The offset after the end of the first `head` start tag of `html`, if
/// there is one: `<head` in any case, followed by white space, `/` or `>`
/// (`<header` is not one), outside comments. A quoted attribute value may
/// hold a `>`. One linear pass.
fn head_end(html: &[u8]) -> Option<usize> {
    let mut i = 0;
    while let Some(lt) = html[i..].iter().position(|&b| b == b'<') {
        let start = i + lt;
        let rest = &html[start..];
        if rest.starts_with(b"<!--") {
            let close = find(&rest[4..], b"-->")?;
            i = start + 4 + close + 3;
            continue;
        }
        let named = rest.len() > 5 && rest[1..5].eq_ignore_ascii_case(b"head");
        if named && matches!(rest[5], b' ' | b'\t' | b'\n' | b'\r' | 0x0c | b'/' | b'>') {
            return tag_end(&html[start + 5..]).map(|e| start + 5 + e);
        }
        i = start + 1;
    }
    None
}

/// The offset after the `>` that ends a tag whose attributes start `rest`.
fn tag_end(rest: &[u8]) -> Option<usize> {
    let mut quote = None;
    for (i, &b) in rest.iter().enumerate() {
        match (quote, b) {
            (None, b'>') => return Some(i + 1),
            (None, b'"' | b'\'') => quote = Some(b),
            (Some(q), _) if b == q => quote = None,
            _ => {}
        }
    }
    None
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert(html: &str, script: &str) -> String {
        String::from_utf8(insert_init_script(html.as_bytes(), script)).expect("UTF-8")
    }

    #[test]
    fn the_script_comes_after_the_head_tag() {
        let got = insert("<!doctype html><html><head lang=x><title>t</title>", "a()");
        assert_eq!(
            got,
            "<!doctype html><html><head lang=x><script>a()</script><title>t</title>"
        );
    }

    #[test]
    fn a_header_is_not_a_head() {
        assert_eq!(
            insert("<body><header>x</header>", "a()"),
            "<script>a()</script><body><header>x</header>"
        );
        // The `head` after it is the one.
        assert_eq!(
            insert("<header></header><head>", "a()"),
            "<header></header><head><script>a()</script>"
        );
    }

    #[test]
    fn the_tag_name_has_any_case() {
        assert_eq!(
            insert("<HTML><HeAd >", "a()"),
            "<HTML><HeAd ><script>a()</script>"
        );
        assert_eq!(insert("<head/>", "a()"), "<head/><script>a()</script>");
    }

    #[test]
    fn a_head_in_a_comment_or_a_quoted_value_is_skipped() {
        assert_eq!(
            insert("<!-- <head> --><head a=\">\">", "a()"),
            "<!-- <head> --><head a=\">\"><script>a()</script>"
        );
        // An unclosed comment or tag: no head, the start.
        assert_eq!(
            insert("<!-- <head>", "a()"),
            "<script>a()</script><!-- <head>"
        );
        assert_eq!(
            insert("<head a=\"", "a()"),
            "<script>a()</script><head a=\""
        );
    }

    #[test]
    fn a_document_without_head_gets_it_first() {
        assert_eq!(insert("<p>x", "a()"), "<script>a()</script><p>x");
        assert_eq!(insert("", "a()"), "<script>a()</script>");
        assert_eq!(
            insert_init_script(b"\xEF\xBB\xBF<p>", "a()"),
            b"\xEF\xBB\xBF<script>a()</script><p>"
        );
    }

    #[test]
    fn the_script_cannot_close_its_element_or_open_a_comment() {
        assert_eq!(
            insert("<head>", "x='</script>'+'</SCRIPT '+'<!--'+'<!-'+'</scrip'"),
            "<head><script>x='<\\/script>'+'<\\/SCRIPT '+'<\\!--'+'<!-'+'</scrip'</script>"
        );
    }

    #[test]
    fn the_other_bytes_stay_as_they_were() {
        // A windows-1250 page: "a" with caron (0xE8) and s with caron (0x9A).
        let page: &[u8] = b"<html><head><title>\xE8\x9A</title></head><body>\xFF\xFE</body>";
        let got = insert_init_script(page, "a()");
        let (head, tail) = page.split_at(12);
        assert_eq!(
            got,
            [head, b"<script>a()</script>".as_slice(), tail].concat()
        );
    }
}
