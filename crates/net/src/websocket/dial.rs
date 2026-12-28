//! The opening of a WebSocket connection, on a thread that may block: the
//! host, TCP, the proxy, TLS and the opening handshake.
//!
//! The TLS settings are those of the HTTP client
//! ([`crate::network::socket_tls`]): one set of root certificates and one
//! policy for all connections of swb. Every wait ends at a deadline, and
//! soon after the page has gone.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs as _};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection};
use tungstenite::handshake::client::generate_key;
use url::{Host, Url};

use super::{SocketRequest, head};
use crate::cookies::CookieJar;
use crate::network::CONNECT_TIMEOUT;
use crate::site;

/// The time for everything after the TCP connection.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(60);

/// How often a thread that waits for the server looks whether the page has
/// gone or closed the socket. Chromium 148 ends the TCP connection of a socket that
/// connects within 30 ms of `close()` (`ws-no-answer` of `tools/probes/websocket.json`).
const LOOK: Duration = Duration::from_millis(20);

/// The ports that no connection may use.
/// <https://fetch.spec.whatwg.org/#port-blocking>
const BAD_PORTS: [u16; 83] = [
    0, 1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101,
    102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427,
    465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990,
    993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667,
    6668, 6669, 6679, 6697, 10080,
];

/// True if `url` has a port of [`BAD_PORTS`].
pub(super) fn is_bad_port(url: &Url) -> bool {
    url.port().is_some_and(|port| BAD_PORTS.contains(&port))
}

/// Why a connection did not open.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SocketError {
    /// The page closed the socket or has gone.
    #[error("the page closed it")]
    Cancelled,
    /// The host has no address.
    #[error("host not found: {0}")]
    HostNotFound(String),
    /// A read or a write failed, or took too long.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// The certificate or the TLS handshake.
    #[error("TLS error: {0}")]
    Tls(String),
    /// The proxy did not make a tunnel.
    #[error("the proxy {0}")]
    Proxy(String),
    /// The response has another status than 101.
    #[error("the response has the status {0}")]
    Status(u16),
    /// The response breaks a rule of the opening handshake.
    #[error("the response of the opening handshake has {0}")]
    Handshake(String),
}

/// True once the page does not want the connection any more.
pub(super) type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

/// The rules of a wait while the connection opens.
struct Guard {
    deadline: Instant,
    cancelled: Cancelled,
}

impl Guard {
    /// Waits on; an error at the deadline or when the page has gone.
    fn check(&self) -> io::Result<()> {
        if (self.cancelled)() {
            return Err(io::Error::other("the page closed the connection"));
        }
        if Instant::now() >= self.deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }
}

/// The TCP connection. While it opens, each read and write has a timeout of
/// [`LOOK`] and is repeated until the [`Guard`] says no, which it can say before
/// each one: a server that sends a byte now and then gets no more time. An open
/// connection does not block.
pub(super) struct Link {
    tcp: TcpStream,
    guard: Option<Guard>,
}

impl Link {
    fn wait<T>(&mut self, mut step: impl FnMut(&mut TcpStream) -> io::Result<T>) -> io::Result<T> {
        loop {
            if let Some(guard) = &self.guard {
                guard.check()?;
            }
            match (step(&mut self.tcp), &self.guard) {
                (Err(error), Some(_))
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) => {}
                (Err(error), None) if error.kind() == io::ErrorKind::Interrupted => {}
                (result, _) => return result,
            }
        }
    }

    fn open(self: &mut Link) -> io::Result<()> {
        self.guard = None;
        self.tcp.set_read_timeout(None)?;
        self.tcp.set_write_timeout(None)?;
        self.tcp.set_nonblocking(true)
    }
}

impl Read for Link {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.wait(|tcp| tcp.read(buf))
    }
}

impl Write for Link {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.wait(|tcp| tcp.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

/// A connection to a server, with TLS for `wss:`.
pub(super) enum Stream {
    Plain(Link),
    Tls(Box<Tls>),
}

/// A TLS connection. Not a `rustls::Stream`: that one reads only after it has
/// written all that waits, so two sides that both send would wait for each
/// other, and `poll` would report again and again that there is something to
/// read.
pub(super) struct Tls {
    connection: ClientConnection,
    link: Link,
}

impl Read for Tls {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.connection.reader().read(buf) {
                // The server closed TCP without the end of TLS: WebSocket has
                // a close frame of its own, so this is an end as any other.
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(0),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                result => return result,
            }
            self.connection.read_tls(&mut self.link)?;
            if let Err(error) = self.connection.process_new_packets() {
                // The alert for the server.
                let _ = self.send_records();
                return Err(io::Error::new(io::ErrorKind::InvalidData, error));
            }
        }
    }
}

impl Tls {
    fn send_records(&mut self) -> io::Result<()> {
        while self.connection.wants_write() {
            if self.connection.write_tls(&mut self.link)? == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
        }
        Ok(())
    }
}

impl Write for Tls {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            // Zero if the records that wait fill the buffer of `rustls`.
            let taken = self.connection.writer().write(buf)?;
            match self.send_records() {
                Err(error) if taken > 0 && error.kind() == io::ErrorKind::WouldBlock => {
                    return Ok(taken);
                }
                Err(error) => return Err(error),
                Ok(()) if taken > 0 || buf.is_empty() => return Ok(taken),
                Ok(()) => {}
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send_records()?;
        self.link.flush()
    }
}

impl Stream {
    fn link(&mut self) -> &mut Link {
        match self {
            Stream::Plain(link) => link,
            Stream::Tls(tls) => &mut tls.link,
        }
    }

    /// The TCP connection, for `poll`.
    pub(super) fn tcp(&self) -> &TcpStream {
        match self {
            Stream::Plain(link) => &link.tcp,
            Stream::Tls(tls) => &tls.link.tcp,
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(link) => link.read(buf),
            Stream::Tls(tls) => tls.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(link) => link.write(buf),
            Stream::Tls(tls) => tls.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Plain(link) => link.flush(),
            Stream::Tls(tls) => tls.flush(),
        }
    }
}

/// An open connection.
pub(super) struct Opened {
    pub(super) stream: Stream,
    /// What came after the response head: the first frames.
    pub(super) tail: Vec<u8>,
    pub(super) protocol: String,
}

/// Opens WebSocket connections with the proxy and the TLS settings of the
/// HTTP client (a [`Fetcher`](crate::Fetcher) with a network has one).
#[derive(Debug)]
pub struct SocketDialer {
    proxy: Option<ureq::Proxy>,
    /// Every connection goes to this address (tests, [`SocketDialer::to_address`]).
    address: Option<SocketAddr>,
    /// `None`: the settings of the process.
    tls: Option<Arc<ClientConfig>>,
}

impl SocketDialer {
    pub(crate) fn new(proxy: Option<ureq::Proxy>) -> SocketDialer {
        SocketDialer {
            proxy,
            address: None,
            tls: None,
        }
    }

    /// A dialer for the tests of other crates, whose pages name hosts that do not exist: every
    /// connection goes to `address`, without a proxy, and the handshake names the URL's host
    /// as always. The tests serve the sockets from a local server and give the fetcher of the
    /// page this dialer ([`Fetcher::socket_dialer`](crate::Fetcher::socket_dialer)).
    pub fn to_address(address: SocketAddr) -> SocketDialer {
        SocketDialer {
            proxy: None,
            address: Some(address),
            tls: None,
        }
    }

    /// A dialer that trusts the certificates of `tls`.
    #[cfg(test)]
    pub(super) fn with_tls(tls: Arc<ClientConfig>) -> SocketDialer {
        SocketDialer {
            proxy: None,
            address: None,
            tls: Some(tls),
        }
    }

    /// "Establish a WebSocket connection". Blocks the thread.
    pub(super) fn dial(
        &self,
        request: &SocketRequest,
        jar: Option<&CookieJar>,
        cancelled: &Cancelled,
    ) -> Result<Opened, SocketError> {
        let result = self.connect(request, jar, Arc::clone(cancelled));
        if cancelled() {
            return Err(SocketError::Cancelled);
        }
        result
    }

    fn connect(
        &self,
        request: &SocketRequest,
        jar: Option<&CookieJar>,
        cancelled: Cancelled,
    ) -> Result<Opened, SocketError> {
        let url = &request.url;
        let link = match (self.address, self.proxy_for(&request.http.url)) {
            (Some(address), _) => connect_tcp(&[address], cancelled)?,
            (None, Some(proxy)) => tunnel(proxy, url, cancelled)?,
            (None, None) => connect_tcp(&addresses(url)?, cancelled)?,
        };
        let mut stream = if url.scheme() == "wss" {
            self.start_tls(url, link)?
        } else {
            Stream::Plain(link)
        };
        let key = generate_key();
        stream.write_all(head::request(request, jar, &key).as_bytes())?;
        stream.flush()?;
        let (response, tail) = read_head(&mut stream)?;
        let Some((status, headers)) = head::parse(&response) else {
            return Err(SocketError::Handshake("no HTTP/1.1 head".to_owned()));
        };
        let protocol = head::check(status, &headers, &key, &request.protocols)?;
        // Chromium stores the cookies of an accepted handshake only
        // (measured: not those of a 404).
        if let Some(jar) = jar {
            jar.store_response_cookies(&request.http, &headers);
        }
        stream.link().open()?;
        Ok(Opened {
            stream,
            tail,
            protocol,
        })
    }

    /// The proxy for the server of `http`, as the HTTP client chooses it:
    /// none for loopback hosts.
    fn proxy_for(&self, http: &Url) -> Option<&ureq::Proxy> {
        let proxy = self.proxy.as_ref()?;
        let uri = ureq::http::Uri::try_from(http.as_str()).ok()?;
        (!site::is_loopback(http) && !proxy.is_no_proxy(&uri)).then_some(proxy)
    }

    fn start_tls(&self, url: &Url, mut link: Link) -> Result<Stream, SocketError> {
        let tls = |error: &dyn std::fmt::Display| SocketError::Tls(error.to_string());
        let name = match url.host() {
            Some(Host::Domain(name)) => {
                ServerName::try_from(name.to_owned()).map_err(|error| tls(&error))?
            }
            Some(Host::Ipv4(address)) => ServerName::from(std::net::IpAddr::from(address)),
            Some(Host::Ipv6(address)) => ServerName::from(std::net::IpAddr::from(address)),
            None => return Err(SocketError::HostNotFound(String::new())),
        };
        let config = match &self.tls {
            Some(config) => Arc::clone(config),
            None => crate::network::socket_tls().map_err(|error| tls(&error))?,
        };
        let mut connection = ClientConnection::new(config, name).map_err(|error| tls(&error))?;
        while connection.is_handshaking() {
            connection
                .complete_io(&mut link)
                .map_err(|error| tls(&error))?;
        }
        Ok(Stream::Tls(Box::new(Tls { connection, link })))
    }
}

fn addresses(url: &Url) -> Result<Vec<SocketAddr>, SocketError> {
    let not_found = |error: &dyn std::fmt::Display| SocketError::HostNotFound(error.to_string());
    let found = url
        .socket_addrs(|| None)
        .map_err(|error| not_found(&error))?;
    if found.is_empty() {
        return Err(not_found(&"no address"));
    }
    Ok(found)
}

/// Connects to the first of `addresses` that answers.
fn connect_tcp(addresses: &[SocketAddr], cancelled: Cancelled) -> Result<Link, SocketError> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let mut last = io::Error::from(io::ErrorKind::TimedOut);
    for (index, address) in addresses.iter().enumerate() {
        if cancelled() {
            return Err(SocketError::Cancelled);
        }
        // Each address has its share of the time that is left.
        let left = u32::try_from(addresses.len() - index).unwrap_or(u32::MAX);
        let time = deadline.saturating_duration_since(Instant::now()) / left;
        if time.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(address, time) {
            Ok(tcp) => {
                // A small message goes out at once.
                tcp.set_nodelay(true)?;
                tcp.set_read_timeout(Some(LOOK))?;
                tcp.set_write_timeout(Some(LOOK))?;
                let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
                return Ok(Link {
                    tcp,
                    guard: Some(Guard {
                        deadline,
                        cancelled,
                    }),
                });
            }
            Err(error) => last = error,
        }
    }
    Err(last.into())
}

/// A tunnel through an HTTP proxy (RFC 6455, section 4.1, step 3).
fn tunnel(proxy: &ureq::Proxy, url: &Url, cancelled: Cancelled) -> Result<Link, SocketError> {
    if proxy.protocol() != ureq::ProxyProtocol::Http {
        return Err(SocketError::Proxy(
            "has a protocol that WebSocket connections do not support".to_owned(),
        ));
    }
    let addresses: Vec<SocketAddr> = (proxy.host(), proxy.port())
        .to_socket_addrs()
        .map_err(|error| SocketError::HostNotFound(error.to_string()))?
        .collect();
    let mut link = connect_tcp(&addresses, cancelled)?;
    let authorization = proxy.username().map(|user| {
        let password = proxy.password().unwrap_or_default();
        format!("Basic {}", base64(format!("{user}:{password}").as_bytes()))
    });
    link.write_all(head::connect_request(url, authorization.as_deref()).as_bytes())?;
    let (response, tail) = read_head(&mut link)?;
    match head::parse(&response) {
        // The server speaks only after the client: a tail is no answer of it.
        Some((200..=299, _)) if tail.is_empty() => Ok(link),
        Some((status, _)) => Err(SocketError::Proxy(format!("answered {status}"))),
        None => Err(SocketError::Proxy("sent no HTTP/1.1 head".to_owned())),
    }
}

/// Reads up to the empty line after a response head: the head without it, and
/// the bytes after it.
fn read_head(stream: &mut impl Read) -> Result<(Vec<u8>, Vec<u8>), SocketError> {
    let mut head = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        // The end can lie across two reads.
        let from = head.len().saturating_sub(3);
        head.extend_from_slice(chunk.get(..read).unwrap_or_default());
        let end = head
            .get(from..)
            .and_then(|new| new.windows(4).position(|w| w == b"\r\n\r\n"));
        if let Some(end) = end {
            let tail = head.split_off(from + end + 4);
            head.truncate(from + end);
            return Ok((head, tail));
        }
        if head.len() > head::MAX_HEAD {
            return Err(SocketError::Handshake("too many headers".to_owned()));
        }
    }
}

/// Base64 (RFC 4648, section 4) for `Proxy-Authorization`.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for group in bytes.chunks(3) {
        let byte = |i: usize| u32::from(group.get(i).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            if i <= group.len() {
                let index = (bits >> (18 - 6 * i)) & 63;
                out.push(char::from(ALPHABET[index as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads_end_across_reads() {
        struct Slow(Vec<u8>);
        impl Read for Slow {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.0.is_empty() {
                    return Ok(0);
                }
                buf[0] = self.0.remove(0);
                Ok(1)
            }
        }
        let (head, tail) = read_head(&mut Slow(b"A\r\nB\r\n\r\nxy".to_vec())).unwrap();
        assert_eq!(
            (head.as_slice(), tail.as_slice()),
            (&b"A\r\nB"[..], &b""[..])
        );
        let (head, tail) = read_head(&mut &b"A\r\n\r\nxy"[..]).unwrap();
        assert_eq!((head.as_slice(), tail.as_slice()), (&b"A"[..], &b"xy"[..]));
        assert!(read_head(&mut &b"A\r\n"[..]).is_err());
        assert!(read_head(&mut io::repeat(b'a')).is_err(), "bounded");
    }

    #[test]
    fn base64_has_padding() {
        for (bytes, text) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v")] {
            assert_eq!(base64(bytes.as_bytes()), text);
        }
    }

    #[test]
    fn bad_ports_are_blocked() {
        let bad = |url: &str| is_bad_port(&Url::parse(url).unwrap());
        assert!(bad("ws://a.test:25/"));
        assert!(bad("ws://a.test:0/"));
        assert!(bad("wss://a.test:6667/"));
        assert!(!bad("ws://a.test/"));
        assert!(!bad("ws://a.test:8080/"));
    }
}
