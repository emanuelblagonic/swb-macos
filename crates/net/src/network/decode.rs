//! Decoding of `Content-Encoding`: `gzip`, `deflate` and `br`.
//!
//! <https://www.rfc-editor.org/rfc/rfc9110#name-content-encoding>

use std::io::{self, Read};

use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
use log::warn;

use crate::error::NetError;
use crate::headers::Headers;

/// Called with the bytes that a response holds while it is read; an error
/// (the memory budget is over) stops the read.
pub(crate) type Account<'a> = &'a dyn Fn(usize) -> Result<(), NetError>;

/// The size of the chunks in which a body is read.
pub(super) const CHUNK_SIZE: usize = 64 * 1024;

/// What [`read_all`] needs to know about one coding.
struct Output<'a> {
    coding: &'a str,
    limit: u64,
    /// The bytes of the coded input, held while the output grows.
    held: usize,
    account: Account<'a>,
}

/// The buffer size of the brotli decoder.
const BROTLI_BUFFER_SIZE: usize = 4096;

/// The most content codings a response may have. Real servers use one;
/// a long chain of nested codings only costs CPU time.
const MAX_CODINGS: usize = 4;

/// Undoes the content codings in the `Content-Encoding` headers, last coding
/// first. An unknown coding stops decoding and leaves the body as it is at
/// that point. The decoded body must not be larger than `limit` bytes.
/// `account` is called with the bytes held (input and output of the
/// coding) while the output grows; an error stops the decoding.
pub(crate) fn decode_body(
    body: Vec<u8>,
    headers: &Headers,
    limit: u64,
    account: Account<'_>,
) -> Result<Vec<u8>, NetError> {
    let codings = codings_of(headers);
    check_count(&codings)?;
    let mut body = body;
    for coding in codings.iter().rev() {
        // Responses to HEAD, 204 and 304 have no body, but can have a
        // Content-Encoding header.
        if body.is_empty() {
            break;
        }
        let held = body.len();
        let out = Output {
            coding,
            limit,
            held,
            account,
        };
        let Some(kind) = Coding::from_name(coding) else {
            return Ok(body);
        };
        body = match kind {
            Coding::Gzip => read_all(MultiGzDecoder::new(body.as_slice()), &out)?,
            Coding::Deflate if has_zlib_header(&body) => {
                read_all(ZlibDecoder::new(body.as_slice()), &out)?
            }
            // Some servers send raw deflate data without the zlib wrapper.
            Coding::Deflate => read_all(DeflateDecoder::new(body.as_slice()), &out)?,
            Coding::Brotli => read_all(
                brotli_decompressor::Decompressor::new(body.as_slice(), BROTLI_BUFFER_SIZE),
                &out,
            )?,
        };
    }
    Ok(body)
}

/// The error of a response with more than [`MAX_CODINGS`] codings.
fn check_count(codings: &[String]) -> Result<(), NetError> {
    if codings.len() > MAX_CODINGS {
        return Err(NetError::ContentDecoding {
            coding: codings.join(", "),
            source: io::Error::new(io::ErrorKind::InvalidData, "too many content codings"),
        });
    }
    Ok(())
}

/// The codings of the `Content-Encoding` headers, in the order applied
/// (identity left out).
fn codings_of(headers: &Headers) -> Vec<String> {
    headers
        .get_all("content-encoding")
        .flat_map(|value| value.split(','))
        .map(|coding| coding.trim().to_ascii_lowercase())
        .filter(|coding| !coding.is_empty() && coding != "identity")
        .collect()
}

/// A body that is read as it arrives (a streamed `fetch()` body, M22 step 6):
/// `body` with the content codings of `headers` undone, last coding first.
/// An unknown coding leaves the body as it is from there on, as
/// [`decode_body`] does. Too many codings are an error. Each decoder is made
/// at the first read ([`LazyDecoder`]), so an empty body is a clean end, as
/// in [`decode_body`].
pub(crate) fn stream_decoder(
    body: Box<dyn Read + Send>,
    headers: &Headers,
) -> Result<Box<dyn Read + Send>, NetError> {
    let codings = codings_of(headers);
    check_count(&codings)?;
    let mut body = body;
    for coding in codings.iter().rev() {
        let Some(coding) = Coding::from_name(coding) else {
            return Ok(body);
        };
        body = Box::new(LazyDecoder::Waiting {
            input: body,
            coding,
        });
    }
    Ok(body)
}

/// A content coding that [`decode_body`] and [`stream_decoder`] undo.
#[derive(Clone, Copy, Debug)]
enum Coding {
    Gzip,
    /// With or without the zlib header (RFC 1950), as the first two bytes
    /// show.
    Deflate,
    Brotli,
}

impl Coding {
    /// The coding of the name `name` (lower case); `None`, with a warning, for a coding that
    /// swb does not undo.
    fn from_name(name: &str) -> Option<Coding> {
        match name {
            "gzip" | "x-gzip" => Some(Coding::Gzip),
            "deflate" => Some(Coding::Deflate),
            "br" => Some(Coding::Brotli),
            _ => {
                warn!("unsupported content coding {name:?}, body is not decoded");
                None
            }
        }
    }
}

/// The decoder of one coding of a body that arrives in parts, made at the
/// first read from the first bytes of the input:
///
/// - an empty input is a clean end for every coding (the responses to
///   `HEAD`, 204 and 304, and a 200 with `Content-Length: 0`, can have a
///   `Content-Encoding`), as [`decode_body`] does;
/// - `deflate` tells a zlib header from the first two bytes, and the head of
///   the response does not wait for them.
enum LazyDecoder {
    Waiting {
        input: Box<dyn Read + Send>,
        coding: Coding,
    },
    Decoding(Box<dyn Read + Send>),
    /// The input was empty.
    Empty,
    /// The read of the first bytes failed: every later read fails too.
    Broken(io::ErrorKind),
}

impl LazyDecoder {
    /// The decoder of `coding` over `input`, or `None` for an empty input.
    fn start(mut input: Box<dyn Read + Send>, coding: Coding) -> io::Result<Option<Self>> {
        // The first two bytes (a zlib header has two), or fewer at the end.
        let mut first = [0u8; 2];
        let mut have = 0;
        while let Some(rest) = first.get_mut(have..)
            && !rest.is_empty()
        {
            match input.read(rest) {
                Ok(0) => break,
                Ok(n) => have += n,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        if have == 0 {
            return Ok(None);
        }
        let prefix = first.get(..have).unwrap_or_default().to_vec();
        let zlib = has_zlib_header(&prefix);
        let whole = io::Cursor::new(prefix).chain(input);
        let decoder: Box<dyn Read + Send> = match coding {
            Coding::Gzip => Box::new(MultiGzDecoder::new(whole)),
            Coding::Deflate if zlib => Box::new(ZlibDecoder::new(whole)),
            // Some servers send raw deflate data without the zlib wrapper.
            Coding::Deflate => Box::new(DeflateDecoder::new(whole)),
            Coding::Brotli => Box::new(brotli_decompressor::Decompressor::new(
                whole,
                BROTLI_BUFFER_SIZE,
            )),
        };
        Ok(Some(LazyDecoder::Decoding(decoder)))
    }
}

impl Read for LazyDecoder {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let LazyDecoder::Waiting { .. } = self
            && let LazyDecoder::Waiting { input, coding } =
                std::mem::replace(self, LazyDecoder::Empty)
        {
            match LazyDecoder::start(input, coding) {
                Ok(Some(decoder)) => *self = decoder,
                Ok(None) => {}
                Err(error) => {
                    *self = LazyDecoder::Broken(error.kind());
                    return Err(error);
                }
            }
        }
        match self {
            LazyDecoder::Decoding(decoder) => decoder.read(buf),
            LazyDecoder::Broken(kind) => Err(io::Error::new(
                *kind,
                "the first bytes of the coded body could not be read",
            )),
            LazyDecoder::Waiting { .. } | LazyDecoder::Empty => Ok(0),
        }
    }
}

/// Returns true if `data` starts with a valid zlib header (RFC 1950,
/// section 2.2): compression method 8 and a valid check value.
fn has_zlib_header(data: &[u8]) -> bool {
    match data {
        [cmf, flg, ..] => cmf & 0x0F == 8 && ((u16::from(*cmf) << 8) | u16::from(*flg)) % 31 == 0,
        _ => false,
    }
}

/// Reads the decoder to the end. If the data is damaged after some decoded
/// bytes, returns the decoded part and logs a warning: a truncated page is
/// more useful than no page.
fn read_all(decoder: impl Read, out: &Output<'_>) -> Result<Vec<u8>, NetError> {
    let Output {
        coding,
        limit,
        held,
        account,
    } = *out;
    let mut output = Vec::new();
    let mut decoder = decoder.take(limit.saturating_add(1));
    let mut chunk = vec![0; CHUNK_SIZE];
    let result = loop {
        match decoder.read(&mut chunk) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                output.extend_from_slice(chunk.get(..n).unwrap_or_default());
                if output.len() as u64 > limit {
                    return Err(NetError::BodyTooLarge { limit });
                }
                account(held + output.len())?;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => break Err(error),
        }
    };
    match result {
        Ok(()) => Ok(output),
        Err(source) if output.is_empty() => Err(NetError::ContentDecoding {
            coding: coding.to_string(),
            source,
        }),
        Err(error) => {
            warn!(
                "{coding} body is damaged after {} decoded bytes: {error}",
                output.len()
            );
            super::lost::note_damage();
            Ok(output)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};

    use super::*;

    const TEXT: &[u8] = b"hello hello hello hello compressed world";

    /// "hello brotli", compressed with Python's `brotli.compress`.
    const BROTLI_HELLO: &[u8] = b"\x8b\x05\x80hello brotli\x03";

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn raw_deflate(data: &[u8]) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn decode(body: Vec<u8>, encodings: &[&str]) -> Result<Vec<u8>, NetError> {
        let headers: Headers = encodings.iter().map(|e| ("Content-Encoding", *e)).collect();
        decode_body(body, &headers, 1000, &|_| Ok(()))
    }

    #[test]
    fn the_budget_stops_the_output() {
        let headers: Headers = [("Content-Encoding", "gzip")].into_iter().collect();
        let big = vec![b'a'; 500];
        let body = gzip(&big);
        let held = body.len();
        let over = |bytes: usize| {
            if bytes > held + 100 {
                Err(NetError::OverBudget { limit: 7 })
            } else {
                Ok(())
            }
        };
        assert!(matches!(
            decode_body(body, &headers, 1000, &over),
            Err(NetError::OverBudget { limit: 7 })
        ));
    }

    #[test]
    fn no_encoding() {
        assert_eq!(decode(TEXT.to_vec(), &[]).unwrap(), TEXT);
        assert_eq!(decode(TEXT.to_vec(), &["identity"]).unwrap(), TEXT);
    }

    #[test]
    fn gzip_and_x_gzip() {
        assert_eq!(decode(gzip(TEXT), &["gzip"]).unwrap(), TEXT);
        assert_eq!(decode(gzip(TEXT), &["X-GZIP"]).unwrap(), TEXT);
    }

    #[test]
    fn deflate_with_and_without_zlib_wrapper() {
        assert_eq!(decode(zlib(TEXT), &["deflate"]).unwrap(), TEXT);
        assert_eq!(decode(raw_deflate(TEXT), &["deflate"]).unwrap(), TEXT);
    }

    #[test]
    fn brotli() {
        assert_eq!(
            decode(BROTLI_HELLO.to_vec(), &["br"]).unwrap(),
            b"hello brotli"
        );
    }

    #[test]
    fn several_codings_are_undone_in_reverse_order() {
        let body = gzip(&zlib(TEXT));
        assert_eq!(decode(body.clone(), &["deflate, gzip"]).unwrap(), TEXT);
        assert_eq!(decode(body, &["deflate", "gzip"]).unwrap(), TEXT);
    }

    #[test]
    fn unknown_coding_leaves_body() {
        assert_eq!(decode(TEXT.to_vec(), &["zstd"]).unwrap(), TEXT);
    }

    #[test]
    fn empty_body_is_not_decoded() {
        assert_eq!(decode(Vec::new(), &["gzip"]).unwrap(), b"");
    }

    /// A reader that gives one byte per read, as a slow network may.
    struct OneByOne(Vec<u8>, usize);

    impl Read for OneByOne {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match (self.0.get(self.1), buf.first_mut()) {
                (Some(byte), Some(slot)) => {
                    *slot = *byte;
                    self.1 += 1;
                    Ok(1)
                }
                _ => Ok(0),
            }
        }
    }

    fn stream(body: Vec<u8>, encodings: &[&str]) -> io::Result<Vec<u8>> {
        let headers: Headers = encodings.iter().map(|e| ("Content-Encoding", *e)).collect();
        let mut reader = stream_decoder(Box::new(OneByOne(body, 0)), &headers).unwrap();
        let mut out = Vec::new();
        reader.read_to_end(&mut out)?;
        Ok(out)
    }

    /// M22 step 6 review (D1): a 200 with `Content-Length: 0` and a content
    /// coding is an empty body, as with `decode_body`.
    #[test]
    fn an_empty_streamed_body_is_a_clean_end_for_every_coding() {
        for coding in ["gzip", "deflate", "br", "gzip, br"] {
            assert_eq!(stream(Vec::new(), &[coding]).unwrap(), b"", "{coding}");
        }
    }

    #[test]
    fn a_streamed_body_is_decoded_as_it_arrives() {
        assert_eq!(stream(gzip(TEXT), &["gzip"]).unwrap(), TEXT);
        assert_eq!(stream(zlib(TEXT), &["deflate"]).unwrap(), TEXT);
        assert_eq!(stream(raw_deflate(TEXT), &["deflate"]).unwrap(), TEXT);
        assert_eq!(
            stream(BROTLI_HELLO.to_vec(), &["br"]).unwrap(),
            b"hello brotli"
        );
        assert_eq!(stream(gzip(&zlib(TEXT)), &["deflate, gzip"]).unwrap(), TEXT);
        assert!(stream(TEXT.to_vec(), &["gzip"]).is_err());
    }

    #[test]
    fn invalid_data_is_an_error() {
        assert!(matches!(
            decode(TEXT.to_vec(), &["gzip"]),
            Err(NetError::ContentDecoding { .. })
        ));
    }

    #[test]
    fn truncated_data_gives_the_decoded_part() {
        // 643 bytes, below the limit of 1000.
        let long: Vec<u8> = (0..250u32)
            .flat_map(|i| i.to_string().into_bytes())
            .collect();
        let mut body = gzip(&long);
        body.truncate(body.len() - 20);
        let decoded = decode(body, &["gzip"]).unwrap();
        assert_ne!(decoded, b"");
        assert!(long.starts_with(&decoded));
    }

    #[test]
    fn limit_applies_to_decoded_size() {
        let big = vec![b'a'; 1001];
        assert!(matches!(
            decode(gzip(&big), &["gzip"]),
            Err(NetError::BodyTooLarge { limit: 1000 })
        ));
        let fits = vec![b'a'; 1000];
        assert_eq!(decode(gzip(&fits), &["gzip"]).unwrap(), fits);
    }
}
