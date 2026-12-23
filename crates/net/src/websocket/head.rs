//! The opening handshake of a WebSocket connection: the text of the request
//! and the checks of the response.
//!
//! swb writes and reads the heads itself, because `tungstenite`'s client
//! handshake accepts an extension that nobody asked for and a `Connection`
//! header of one value only.
//!
//! - <https://websockets.spec.whatwg.org/#concept-websocket-establish>
//! - <https://www.rfc-editor.org/rfc/rfc6455#section-4.1>

use tungstenite::handshake::derive_accept_key;
use url::Url;

use super::SocketRequest;
use super::dial::SocketError;
use crate::cookies::CookieJar;
use crate::headers::{Headers, is_token};
use crate::network::{ACCEPT_ENCODING, ACCEPT_LANGUAGE, USER_AGENT};

/// The largest response head.
pub(super) const MAX_HEAD: usize = 64 << 10;

/// `host` with the port, unless it is the default one of the scheme.
fn host_header(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

/// The request of the opening handshake with the key `key`, in Chromium's
/// order. No extension is offered: swb has no `permessage-deflate`.
pub(super) fn request(request: &SocketRequest, jar: Option<&CookieJar>, key: &str) -> String {
    let url = &request.url;
    let mut target = url.path().to_owned();
    if let Some(query) = url.query() {
        target.push('?');
        target.push_str(query);
    }
    // Always there, also for the server's own origin; an opaque origin is
    // `null`.
    let origin = request
        .http
        .initiator
        .as_ref()
        .map_or_else(|| "null".to_owned(), url::Origin::ascii_serialization);
    let cookie = jar.and_then(|jar| jar.cookie_header(&request.http));
    let protocols = (!request.protocols.is_empty()).then(|| request.protocols.join(", "));
    let lines = [
        ("Host", Some(host_header(url))),
        ("Connection", Some("Upgrade".to_owned())),
        ("Pragma", Some("no-cache".to_owned())),
        ("Cache-Control", Some("no-cache".to_owned())),
        ("User-Agent", Some(USER_AGENT.to_owned())),
        ("Upgrade", Some("websocket".to_owned())),
        ("Origin", Some(origin)),
        ("Sec-WebSocket-Version", Some("13".to_owned())),
        ("Accept-Encoding", Some(ACCEPT_ENCODING.to_owned())),
        ("Accept-Language", Some(ACCEPT_LANGUAGE.to_owned())),
        ("Cookie", cookie),
        ("Sec-WebSocket-Key", Some(key.to_owned())),
        ("Sec-WebSocket-Protocol", protocols),
    ];
    let mut head = format!("GET {target} HTTP/1.1\r\n");
    for (name, value) in lines {
        // No value can have a line break: the URL parser, the cookie jar and
        // the token check see to it. A second look costs nothing.
        if let Some(value) = value.filter(|v| !v.contains(['\r', '\n', '\0'])) {
            head.push_str(name);
            head.push_str(": ");
            head.push_str(&value);
            head.push_str("\r\n");
        }
    }
    head.push_str("\r\n");
    head
}

/// The `CONNECT` request for a tunnel through an HTTP proxy (RFC 9110,
/// section 9.3.6) to the server of `url`, with the value of
/// `Proxy-Authorization`.
pub(super) fn connect_request(url: &Url, authorization: Option<&str>) -> String {
    let host = url.host_str().unwrap_or_default();
    let port = url.port_or_known_default().unwrap_or(443);
    let mut head = format!(
        "CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\nUser-Agent: {USER_AGENT}\r\n"
    );
    if let Some(value) = authorization {
        head.push_str("Proxy-Authorization: ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    head
}

/// The status and the headers of a response head (without the empty line at
/// its end); `None` if it is no HTTP/1.1 head.
pub(super) fn parse(head: &[u8]) -> Option<(u16, Headers)> {
    let mut lines = head.split(|&b| b == b'\n').map(<[u8]>::trim_ascii_end);
    let status = std::str::from_utf8(lines.next()?).ok()?;
    let mut parts = status.splitn(3, ' ');
    if parts.next()? != "HTTP/1.1" {
        return None;
    }
    let code = parts.next()?;
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let code = code.parse().ok()?;
    let mut headers = Headers::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let colon = line.iter().position(|&b| b == b':')?;
        let name = std::str::from_utf8(line.get(..colon)?).ok()?;
        // A continued line (obsolete) has no token here.
        if !is_token(name) {
            return None;
        }
        let value = line.get(colon + 1..)?.trim_ascii();
        let value = match std::str::from_utf8(value) {
            Ok(text) => text.to_owned(),
            Err(_) => value.iter().map(|&b| char::from(b)).collect(),
        };
        headers.append(name, value);
    }
    Some((code, headers))
}

/// Checks the response to the request with the key `key` that offered
/// `protocols`: the subprotocol of the connection, or why it fails.
pub(super) fn check(
    status: u16,
    headers: &Headers,
    key: &str,
    protocols: &[String],
) -> Result<String, SocketError> {
    let refused = |reason: &str| Err(SocketError::Handshake(reason.to_owned()));
    if status != 101 {
        // Also a redirect: the standard has none here.
        return Err(SocketError::Status(status));
    }
    let has_token = |name: &str, token: &str| {
        headers
            .get_all(name)
            .flat_map(|value| value.split(','))
            .any(|part| part.trim().eq_ignore_ascii_case(token))
    };
    if !has_token("upgrade", "websocket") {
        return refused("no `Upgrade: websocket`");
    }
    if !has_token("connection", "upgrade") {
        return refused("no `Connection: Upgrade`");
    }
    let mut accept = headers.get_all("sec-websocket-accept");
    if accept.next() != Some(derive_accept_key(key.as_bytes()).as_str()) || accept.next().is_some()
    {
        return refused("a wrong `Sec-WebSocket-Accept`");
    }
    if headers.contains("sec-websocket-extensions") {
        return refused("an extension that was not asked for");
    }
    let mut chosen = headers.get_all("sec-websocket-protocol");
    match (chosen.next(), chosen.next()) {
        (None, _) if protocols.is_empty() => Ok(String::new()),
        (None, _) => refused("no subprotocol, but the page asked for one"),
        (Some(name), None) if protocols.iter().any(|p| p == name) => Ok(name.to_owned()),
        _ => refused("a subprotocol that the page did not ask for"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::Request;

    fn socket(url: &str, protocols: &[&str]) -> SocketRequest {
        let protocols = protocols.iter().map(|&p| p.to_owned()).collect();
        SocketRequest::new(Url::parse(url).unwrap(), protocols).unwrap()
    }

    #[test]
    fn the_request_has_the_origin_the_cookies_and_the_protocols() {
        let mut ws = socket("ws://a.test:8080/chat?x=1", &["p1", "p2"]);
        ws.http.initiator = Some(Url::parse("http://a.test/").unwrap().origin());
        let jar = CookieJar::new();
        let page = Request::get(ws.http.url.clone(), crate::Destination::Document);
        let mut set = Headers::new();
        set.append("Set-Cookie", "k=v; HttpOnly");
        jar.store_response_cookies(&page, &set);
        let head = request(&ws, Some(&jar), "key==");
        let lines: Vec<&str> = head.split("\r\n").collect();
        assert_eq!(lines[0], "GET /chat?x=1 HTTP/1.1");
        for line in [
            "Host: a.test:8080",
            "Origin: http://a.test",
            "Cookie: k=v",
            "Sec-WebSocket-Protocol: p1, p2",
            "Sec-WebSocket-Key: key==",
            "Connection: Upgrade",
            "Upgrade: websocket",
        ] {
            assert!(lines.contains(&line), "{line}");
        }
        assert!(head.ends_with("\r\n\r\n"));
        // Without an initiator, and the default port.
        let head = request(&socket("wss://a.test:443", &[]), None, "k");
        assert!(head.contains("\r\nHost: a.test\r\n"));
        assert!(head.contains("\r\nOrigin: null\r\n"));
        assert!(!head.contains("Protocol") && !head.contains("Cookie"));
    }

    #[test]
    fn heads_are_parsed() {
        let (status, headers) =
            parse(b"HTTP/1.1 101 Switching\r\nUpgrade:  WebSocket \r\nX-Y: a:b\r\nl: \xe9")
                .unwrap();
        assert_eq!(status, 101);
        assert_eq!(headers.get("upgrade"), Some("WebSocket"));
        assert_eq!(headers.get("x-y"), Some("a:b"));
        assert_eq!(headers.get("l"), Some("\u{e9}"));
        assert!(parse(b"HTTP/1.1 200").is_some());
        for bad in [
            &b""[..],
            b"HTTP/1.0 101 x",
            b"HTTP/1.1 10 x",
            b"HTTP/1.1 +01 x",
            b"HTTP/1.1 101 x\r\nnocolon",
            b"HTTP/1.1 101 x\r\n folded: 1",
            b"HTTP/1.1 101 x\r\n: 1",
            b"\xff",
        ] {
            assert!(parse(bad).is_none(), "{:?}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn the_response_is_checked() {
        let accept = derive_accept_key(b"k");
        let good = [
            ("Upgrade", "WebSocket"),
            ("Connection", "keep-alive, Upgrade"),
            ("Sec-WebSocket-Accept", accept.as_str()),
        ];
        let asked = ["p1".to_owned(), "p2".to_owned()];
        let run = |extra: &[(&str, &str)], without: &str, protocols: &[String]| {
            let headers: Headers = good
                .iter()
                .chain(extra)
                .filter(|(name, _)| *name != without)
                .copied()
                .collect();
            check(101, &headers, "k", protocols).ok()
        };
        let none = Some(String::new());
        assert_eq!(run(&[], "", &[]), none);
        assert_eq!(run(&[], "Upgrade", &[]), None);
        assert_eq!(run(&[], "Connection", &[]), None);
        assert_eq!(run(&[], "Sec-WebSocket-Accept", &[]), None);
        assert_eq!(run(&[("Sec-WebSocket-Accept", "x")], "", &[]), None);
        assert_eq!(run(&[("Sec-WebSocket-Extensions", "x")], "", &[]), None);
        assert_eq!(run(&[], "", &asked), None);
        let p = "Sec-WebSocket-Protocol";
        assert_eq!(run(&[(p, "p2")], "", &asked), Some("p2".to_owned()));
        assert_eq!(run(&[(p, "p3")], "", &asked), None);
        assert_eq!(run(&[(p, "p1"), (p, "p2")], "", &asked), None);
        assert_eq!(run(&[(p, "p1")], "", &[]), None);
        assert!(check(302, &Headers::new(), "k", &[]).is_err());
    }
}
