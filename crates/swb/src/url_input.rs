//! Turns what the user typed (or passed on the command line) into a URL.

use std::path::Path;

use swb_net::Url;

/// Parses what the user typed into the address bar:
///
/// - an absolute file path becomes a `file:` URL;
/// - input with a scheme is parsed as is;
/// - anything else gets `https://` prepended.
///
/// Relative paths are not looked up, so that `news` opens `https://news/`
/// even if the working directory has a file with that name.
pub(crate) fn parse_address(input: &str) -> Result<Url, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("empty address".to_owned());
    }
    if Path::new(input).is_absolute() {
        return Url::from_file_path(input).map_err(|()| format!("{input}: not a valid path"));
    }
    if has_scheme(input) {
        return Url::parse(input).map_err(|e| format!("{input}: {e}"));
    }
    Url::parse(&format!("https://{input}")).map_err(|e| format!("{input}: {e}"))
}

/// The address that a search for `text` opens.
pub(crate) fn search_url(text: &str) -> Option<Url> {
    Url::parse_with_params("https://duckduckgo.com/", [("q", text)]).ok()
}

/// As [`parse_address`], but input that is not an address is a search: words with
/// spaces, or one word without a dot that is no address of this machine. A word
/// with a slash at the end (`router/`) is an address.
pub(crate) fn parse_address_or_search(input: &str) -> Result<Url, String> {
    let input = input.trim();
    if input.is_empty() || Path::new(input).is_absolute() {
        return parse_address(input);
    }
    let known_scheme = ["http", "https", "file", "data", "about", "blob"]
        .iter()
        .any(|s| {
            input
                .split_once(':')
                .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(s))
        });
    if known_scheme {
        return parse_address(input);
    }
    let host = input.split(['/', '?', '#']).next().unwrap_or("");
    let name = host.rsplit_once(':').map_or(host, |(name, port)| {
        if port.chars().all(|c| c.is_ascii_digit()) {
            name
        } else {
            host
        }
    });
    let local = name.eq_ignore_ascii_case("localhost") || name.ends_with(".localhost");
    if local {
        // A server on this machine seldom has a certificate.
        return Url::parse(&format!("http://{input}")).map_err(|e| format!("{input}: {e}"));
    }
    let dotted = name.contains('.') && !name.starts_with('.') && !name.ends_with('.');
    let address = !input.contains(char::is_whitespace)
        && (dotted || name.starts_with('[') || input.contains('/') && !host.is_empty())
        && !name.contains('@');
    if address && let Ok(url) = parse_address(input) {
        return Ok(url);
    }
    search_url(input).ok_or_else(|| format!("{input}: cannot search"))
}

/// Parses the URL argument of the command line: an existing file path
/// (relative to the working directory or absolute) becomes a `file:` URL;
/// anything else is parsed as by [`parse_address`].
pub(crate) fn parse_command_line_url(input: &str) -> Result<Url, String> {
    let trimmed = input.trim();
    let path = Path::new(trimmed);
    if !trimmed.is_empty() && path.exists() {
        let absolute = path.canonicalize().map_err(|e| format!("{trimmed}: {e}"))?;
        return Url::from_file_path(&absolute).map_err(|()| format!("{trimmed}: not a valid path"));
    }
    parse_address(input)
}

/// True if the input starts with `scheme:` (and is not `host:port`).
fn has_scheme(input: &str) -> bool {
    let Some((scheme, rest)) = input.split_once(':') else {
        return false;
    };
    let valid_scheme = scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    let looks_like_port = rest
        .split('/')
        .next()
        .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    valid_scheme && !looks_like_port
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_https() {
        assert_eq!(
            parse_address("senko.net").unwrap().as_str(),
            "https://senko.net/"
        );
        assert_eq!(
            parse_address("localhost:8080/x").unwrap().as_str(),
            "https://localhost:8080/x"
        );
    }

    #[test]
    fn keeps_schemes() {
        assert_eq!(
            parse_address("http://a.b/").unwrap().as_str(),
            "http://a.b/"
        );
        assert_eq!(
            parse_address("about:blank").unwrap().as_str(),
            "about:blank"
        );
        assert!(parse_address("data:text/html,hi").is_ok());
    }

    #[test]
    fn words_are_a_search() {
        let typed = |s: &str| parse_address_or_search(s).unwrap().as_str().to_owned();
        assert_eq!(typed("rust"), "https://duckduckgo.com/?q=rust");
        assert_eq!(
            typed("what is 1.5 & more"),
            "https://duckduckgo.com/?q=what+is+1.5+%26+more"
        );
        assert_eq!(
            typed("site:a.b c"),
            "https://duckduckgo.com/?q=site%3Aa.b+c"
        );
        assert_eq!(typed("me@a.b"), "https://duckduckgo.com/?q=me%40a.b");
        assert_eq!(typed("senko.net"), "https://senko.net/");
        assert_eq!(
            typed("example.com:81/a b"),
            "https://duckduckgo.com/?q=example.com%3A81%2Fa+b"
        );
        assert_eq!(typed("router/"), "https://router/");
        assert_eq!(typed("localhost:3000"), "http://localhost:3000/");
        assert_eq!(typed("192.168.1.1"), "https://192.168.1.1/");
        assert_eq!(typed("about:blank"), "about:blank");
        assert_eq!(typed("/tmp/a.html"), "file:///tmp/a.html");
        assert!(parse_address_or_search(" ").is_err());
    }

    #[test]
    fn rejects_empty() {
        assert!(parse_address("  ").is_err());
        assert!(parse_command_line_url("").is_err());
    }

    #[test]
    fn address_bar_ignores_relative_paths() {
        // `src` exists in the crate directory, where tests run.
        assert!(Path::new("src").exists());
        assert_eq!(parse_address("src").unwrap().as_str(), "https://src/");
        assert_eq!(
            parse_command_line_url("src").unwrap().scheme(),
            "file",
            "the command line opens existing files"
        );
        assert_eq!(
            parse_address("/tmp/a.html").unwrap().as_str(),
            "file:///tmp/a.html"
        );
    }
}
