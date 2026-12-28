//! Small helpers for MIME type strings, shared by `navigator` (the
//! `sendBeacon` content type) and `xhr` (the response type). They do not
//! implement the MIME Sniffing parser
//! (<https://mimesniff.spec.whatwg.org/#parse-a-mime-type>): they cut the
//! essence at the first `;`, as the callers need.

/// The essence of a MIME type string: the text before the first `;`,
/// without surrounding whitespace, in ASCII lower case.
pub(crate) fn essence(mime: &str) -> String {
    mime.split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// The value of the `charset` parameter of a MIME type string, without quotes; `None` if it
/// has none.
pub(crate) fn charset(mime: &str) -> Option<&str> {
    mime.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("charset")
            .then(|| value.trim().trim_matches('"'))
    })
}

#[cfg(test)]
mod tests {
    use super::{charset, essence};

    #[test]
    fn the_charset_parameter() {
        assert_eq!(
            charset("text/event-stream;charset=iso-8859-1"),
            Some("iso-8859-1")
        );
        assert_eq!(charset("a/b; foo=bar; Charset=\"UTF-8\""), Some("UTF-8"));
        assert_eq!(charset("a/b; foo=bar"), None);
        assert_eq!(charset("a/b"), None);
    }

    #[test]
    fn the_essence_is_lower_case_and_has_no_parameters() {
        assert_eq!(essence("Text/HTML; charset=utf-8"), "text/html");
        assert_eq!(essence("  text/plain "), "text/plain");
        assert_eq!(essence(";charset=x"), "");
        assert_eq!(essence(""), "");
    }
}
