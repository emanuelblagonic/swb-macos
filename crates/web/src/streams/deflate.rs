//! The codecs of `CompressionStream` and `DecompressionStream`: raw DEFLATE
//! (`flate2`) with the frame of the format, which is made and checked here, so
//! that each defect has its own message (Chrome 159 shows zlib's).
//!
//! - `deflate`: RFC 1950 (two bytes, the data, Adler-32);
//! - `gzip`: RFC 1952 (a header, the data, CRC-32 and the length), one member;
//! - `deflate-raw`: RFC 1951, no frame.

use flate2::{Compress, Compression, Crc, Decompress, FlushCompress, FlushDecompress, Status};

/// The sizes of the output chunks, as in Chromium.
const COMPRESSED_CHUNK: usize = 16 << 10;
const PLAIN_CHUNK: usize = 64 << 10;

/// The most bytes that one input chunk may give. The data expand at most 1032
/// times, so this stops only a chunk that a page made for it.
const MAX_OUTPUT: usize = 256 << 20;

/// The longest gzip header (its extra field, name and comment).
const MAX_HEADER: usize = 128 << 10;

/// The compression format of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Deflate,
    DeflateRaw,
    Gzip,
}

impl Format {
    /// The format of the name `name` (case-sensitive).
    pub(super) fn from_name(name: &str) -> Option<Self> {
        match name {
            "deflate" => Some(Format::Deflate),
            "deflate-raw" => Some(Format::DeflateRaw),
            "gzip" => Some(Format::Gzip),
            _ => None,
        }
    }
}

/// The checksum of the plain data, and their length.
struct Check {
    crc: Crc,
    /// The two sums of Adler-32.
    adler: (u32, u32),
    format: Format,
}

impl Check {
    fn new(format: Format) -> Self {
        Check {
            crc: Crc::new(),
            adler: (1, 0),
            format,
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self.format {
            Format::Gzip => self.crc.update(data),
            Format::Deflate => {
                // The sums do not overflow within 5552 bytes (RFC 1950 section 9).
                for part in data.chunks(5552) {
                    for &byte in part {
                        self.adler.0 += u32::from(byte);
                        self.adler.1 += self.adler.0;
                    }
                    self.adler.0 %= 65521;
                    self.adler.1 %= 65521;
                }
            }
            Format::DeflateRaw => {}
        }
    }

    /// What follows the data in the format.
    fn trailer(&self) -> Vec<u8> {
        match self.format {
            Format::Deflate => (self.adler.1 << 16 | self.adler.0).to_be_bytes().to_vec(),
            Format::Gzip => [
                self.crc.sum().to_le_bytes(),
                self.crc.amount().to_le_bytes(),
            ]
            .concat(),
            Format::DeflateRaw => Vec::new(),
        }
    }
}

/// The compressor of a `CompressionStream`.
pub(super) struct Compressor {
    codec: Compress,
    check: Check,
    /// The header is out.
    started: bool,
}

impl Compressor {
    pub(super) fn new(format: Format) -> Self {
        Compressor {
            codec: Compress::new(Compression::default(), false),
            check: Check::new(format),
            started: false,
        }
    }

    /// Compresses `input`: the chunks that come out now.
    pub(super) fn push(&mut self, input: &[u8]) -> Vec<Vec<u8>> {
        self.check.update(input);
        self.run(input, FlushCompress::None)
    }

    /// The rest of the data.
    pub(super) fn finish(&mut self) -> Vec<Vec<u8>> {
        let mut chunks = self.run(&[], FlushCompress::Finish);
        let trailer = self.check.trailer();
        match chunks.last_mut() {
            Some(last) => last.extend(trailer),
            None => chunks.push(trailer),
        }
        chunks.retain(|chunk| !chunk.is_empty());
        chunks
    }

    fn run(&mut self, mut input: &[u8], flush: FlushCompress) -> Vec<Vec<u8>> {
        let mut chunks = Vec::new();
        if !std::mem::replace(&mut self.started, true) {
            match self.check.format {
                Format::Deflate => chunks.push(vec![0x78, 0x9C]),
                // No name and no time; the system is that of Chromium on macOS.
                Format::Gzip => chunks.push(vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0x13]),
                Format::DeflateRaw => {}
            }
        }
        loop {
            let mut chunk = Vec::with_capacity(COMPRESSED_CHUNK);
            let before = self.codec.total_in();
            let status = self.codec.compress_vec(input, &mut chunk, flush);
            let used = usize::try_from(self.codec.total_in() - before).unwrap_or(usize::MAX);
            input = input.get(used..).unwrap_or_default();
            let full = chunk.len() == chunk.capacity();
            let idle = used == 0 && chunk.is_empty();
            if !chunk.is_empty() {
                // The page can keep the chunk: no more memory than its bytes.
                chunk.shrink_to_fit();
                chunks.push(chunk);
            }
            let done = matches!(status, Ok(Status::StreamEnd) | Err(_));
            if done || idle || (input.is_empty() && !full && flush != FlushCompress::Finish) {
                return chunks;
            }
        }
    }
}

/// What is wrong with compressed data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Defect {
    /// Not in the format; the text says why.
    Invalid(&'static str),
    /// Data follow the end.
    Junk,
    /// The end is missing.
    Truncated,
    /// More than [`MAX_OUTPUT`].
    TooLarge,
}

/// Where a [`Decompressor`] is in the data.
enum Part {
    /// The header, of which these bytes came.
    Header(Vec<u8>),
    Data,
    /// The trailer, of which these bytes came.
    Trailer(Vec<u8>),
    End,
}

/// The decompressor of a `DecompressionStream`.
pub(super) struct Decompressor {
    codec: Decompress,
    check: Check,
    part: Part,
}

impl Decompressor {
    pub(super) fn new(format: Format) -> Self {
        Decompressor {
            codec: Decompress::new(false),
            check: Check::new(format),
            part: match format {
                Format::DeflateRaw => Part::Data,
                Format::Deflate | Format::Gzip => Part::Header(Vec::new()),
            },
        }
    }

    /// Decompresses `input`: the chunks that come out, and what is wrong after
    /// them.
    pub(super) fn push(&mut self, mut input: &[u8]) -> (Vec<Vec<u8>>, Option<Defect>) {
        let mut chunks = Vec::new();
        while !input.is_empty() {
            let step = match &mut self.part {
                Part::Header(bytes) => {
                    let before = bytes.len();
                    let room = MAX_HEADER.saturating_sub(before).min(input.len());
                    bytes.extend_from_slice(&input[..room]);
                    match header_length(self.check.format, bytes) {
                        Ok(Some(length)) => {
                            self.part = Part::Data;
                            Ok(length.saturating_sub(before))
                        }
                        Ok(None) if room == 0 => Err(Defect::Invalid("incorrect header check")),
                        Ok(None) => Ok(room),
                        Err(reason) => Err(Defect::Invalid(reason)),
                    }
                }
                Part::Data => self.inflate(input, &mut chunks),
                Part::Trailer(bytes) => {
                    let expected = self.check.trailer();
                    let used = expected.len().saturating_sub(bytes.len()).min(input.len());
                    bytes.extend_from_slice(&input[..used]);
                    if bytes.len() < expected.len() {
                        Ok(used)
                    } else if bytes.get(..4) != expected.get(..4) {
                        Err(Defect::Invalid("incorrect data check"))
                    } else if *bytes != expected {
                        Err(Defect::Invalid("incorrect length check"))
                    } else {
                        self.part = Part::End;
                        Ok(used)
                    }
                }
                Part::End => Err(Defect::Junk),
            };
            match step {
                Ok(used) => input = input.get(used..).unwrap_or_default(),
                Err(defect) => {
                    if matches!(defect, Defect::Invalid(_)) {
                        // As in Chromium: what came with the defect is lost.
                        chunks.retain(|chunk: &Vec<u8>| chunk.len() == PLAIN_CHUNK);
                    }
                    return (chunks, Some(defect));
                }
            }
        }
        (chunks, None)
    }

    /// The end of the input.
    pub(super) fn finish(&self) -> Option<Defect> {
        (!matches!(self.part, Part::End)).then_some(Defect::Truncated)
    }

    /// Decompresses data; the number of bytes of `input` that they have.
    fn inflate(&mut self, input: &[u8], chunks: &mut Vec<Vec<u8>>) -> Result<usize, Defect> {
        let start = self.codec.total_in();
        loop {
            let used = usize::try_from(self.codec.total_in() - start).unwrap_or(usize::MAX);
            let rest = input.get(used..).unwrap_or_default();
            let before = self.codec.total_in();
            let mut chunk = Vec::with_capacity(PLAIN_CHUNK);
            let status = self
                .codec
                .decompress_vec(rest, &mut chunk, FlushDecompress::None);
            let used = usize::try_from(self.codec.total_in() - start).unwrap_or(usize::MAX);
            let idle = self.codec.total_in() == before && chunk.is_empty();
            self.check.update(&chunk);
            if !chunk.is_empty() {
                // The page can keep the chunk: no more memory than its bytes.
                chunk.shrink_to_fit();
                chunks.push(chunk);
            }
            match status {
                Ok(Status::StreamEnd) => {
                    self.part = match self.check.format {
                        Format::DeflateRaw => Part::End,
                        Format::Deflate | Format::Gzip => Part::Trailer(Vec::new()),
                    };
                    return Ok(used);
                }
                // Not at a chunk that is not full: the decoder can hold output back
                // with the whole input read.
                Ok(_) if idle => return Ok(input.len()),
                Ok(_) if chunks.len() * PLAIN_CHUNK > MAX_OUTPUT => return Err(Defect::TooLarge),
                Ok(_) => {}
                Err(_) => return Err(Defect::Invalid("invalid deflate data")),
            }
        }
    }
}

/// The length of the header at the start of `bytes`; `None` if it goes on.
fn header_length(format: Format, bytes: &[u8]) -> Result<Option<usize>, &'static str> {
    match format {
        Format::DeflateRaw => Ok(Some(0)),
        Format::Deflate => {
            let &[cmf, flags, ..] = bytes else {
                return Ok(None);
            };
            if u16::from_be_bytes([cmf, flags]) % 31 != 0 {
                Err("incorrect header check")
            } else if cmf & 0x0F != 8 {
                Err("unknown compression method")
            } else if cmf >> 4 > 7 {
                Err("invalid window size")
            } else if flags & 0x20 != 0 {
                Err("the data need a dictionary")
            } else {
                Ok(Some(2))
            }
        }
        Format::Gzip => gzip_header_length(bytes),
    }
}

/// RFC 1952 section 2.3.
fn gzip_header_length(bytes: &[u8]) -> Result<Option<usize>, &'static str> {
    if bytes.first().is_some_and(|&b| b != 0x1F) || bytes.get(1).is_some_and(|&b| b != 0x8B) {
        return Err("incorrect header check");
    }
    if bytes.get(2).is_some_and(|&b| b != 8) {
        return Err("unknown compression method");
    }
    let Some(&flags) = bytes.get(3) else {
        return Ok(None);
    };
    if flags & 0xE0 != 0 {
        return Err("unknown header flags set");
    }
    let mut end = 10;
    if flags & 4 != 0 {
        let Some(&[low, high]) = bytes.get(end..end + 2) else {
            return Ok(None);
        };
        end += 2 + usize::from(u16::from_le_bytes([low, high]));
    }
    // The name and the comment end with a zero byte.
    for flag in [8, 16] {
        if flags & flag != 0 {
            let zero = bytes
                .get(end..)
                .and_then(|b| b.iter().position(|&b| b == 0));
            let Some(length) = zero else {
                return Ok(None);
            };
            end += length + 1;
        }
    }
    if flags & 2 != 0 {
        let (Some(header), Some(&[low, high])) = (bytes.get(..end), bytes.get(end..end + 2)) else {
            return Ok(None);
        };
        let mut crc = Crc::new();
        crc.update(header);
        if crc.sum() & 0xFFFF != u32::from(u16::from_le_bytes([low, high])) {
            return Err("header crc mismatch");
        }
        end += 2;
    }
    Ok((bytes.len() >= end).then_some(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMATS: [Format; 3] = [Format::Deflate, Format::DeflateRaw, Format::Gzip];

    fn compress(format: Format, chunks: &[&[u8]]) -> Vec<u8> {
        let mut codec = Compressor::new(format);
        let mut out: Vec<Vec<u8>> = chunks.iter().flat_map(|c| codec.push(c)).collect();
        out.extend(codec.finish());
        out.concat()
    }

    /// The plain data and the first defect.
    fn decompress<'a>(
        format: Format,
        chunks: impl IntoIterator<Item = &'a [u8]>,
    ) -> (Vec<u8>, Option<Defect>) {
        let mut codec = Decompressor::new(format);
        let mut out = Vec::new();
        for chunk in chunks {
            let (chunks, defect) = codec.push(chunk);
            out.extend(chunks.concat());
            if defect.is_some() {
                return (out, defect);
            }
        }
        (out, codec.finish())
    }

    #[test]
    fn every_format_gives_the_data_back() {
        // Bytes without a pattern, more than a chunk of output.
        let mut seed = 1u32;
        let noise: Vec<u8> = (0..200_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        let zeros = vec![0; 1_000_000];
        for format in FORMATS {
            for data in [&b""[..], b"hello hello hello", &noise, &zeros] {
                let packed = compress(format, &[data]);
                assert_eq!(decompress(format, [&packed[..]]), (data.to_vec(), None));
                assert_eq!(decompress(format, packed.chunks(7)), (data.to_vec(), None));
                let parts: Vec<&[u8]> = data.chunks(1000).collect();
                let packed = compress(format, &parts);
                assert_eq!(decompress(format, [&packed[..]]), (data.to_vec(), None));
            }
        }
    }

    #[test]
    fn output_that_the_decoder_holds_back_comes() {
        // 32769 zero bytes, compressed by zlib at the level 9.
        let mut packed = vec![237, 193, 1, 1, 0, 0, 0, 128, 144, 254, 175, 238, 8, 10];
        packed.resize(45, 0);
        packed.push(104);
        let (data, defect) = decompress(Format::DeflateRaw, [&packed[..]]);
        assert_eq!((data.len(), defect), (32769, None));
        let (data, defect) = decompress(Format::DeflateRaw, packed.chunks(1));
        assert_eq!((data.len(), defect), (32769, None));
    }

    #[test]
    fn the_frames_are_those_of_zlib() {
        let text = b"hello hello hello hello";
        let deflate = compress(Format::Deflate, &[text]);
        assert_eq!(deflate[..2], [0x78, 0x9C]);
        assert_eq!(deflate[deflate.len() - 4..], [0x68, 0x03, 0x08, 0xB1]);
        let gzip = compress(Format::Gzip, &[text]);
        assert_eq!(
            gzip[gzip.len() - 8..],
            [0xE3, 0x51, 0x3D, 0x8D, 23, 0, 0, 0]
        );
    }

    #[test]
    fn defects_of_the_data() {
        use Defect::{Invalid, Junk, Truncated};
        for format in FORMATS {
            let good = compress(format, &[b"hello hello hello hello"]);
            for length in 0..good.len() {
                let (_, defect) = decompress(format, [&good[..length]]);
                assert_eq!(defect, Some(Truncated), "{format:?} {length}");
            }
            let mut junk = good.clone();
            junk.push(0);
            let (text, defect) = decompress(format, [&junk[..]]);
            assert_eq!((text.len(), defect), (23, Some(Junk)));
            assert_eq!(decompress(format, [&good[..], &good]).1, Some(Junk));
            let (text, defect) = decompress(format, [&[255; 5][..]]);
            assert!(text.is_empty() && matches!(defect, Some(Invalid(_))));
            if format != Format::DeflateRaw {
                let mut bad = good.clone();
                let last = bad.len() - 1;
                bad[last] ^= 1;
                let reason = if format == Format::Gzip {
                    "incorrect length check"
                } else {
                    "incorrect data check"
                };
                let expected = (Vec::new(), Some(Invalid(reason)));
                assert_eq!(decompress(format, [&bad[..]]), expected);
            }
        }
    }

    #[test]
    fn gzip_headers_with_every_field() {
        let good = compress(Format::Gzip, &[b"text"]);
        let mut header = vec![
            0x1F,
            0x8B,
            8,
            2 | 4 | 8 | 16,
            0,
            0,
            0,
            0,
            0,
            3,
            3,
            0,
            1,
            2,
            3,
        ];
        header.extend(b"name\0comment\0");
        let mut crc = Crc::new();
        crc.update(&header);
        header.extend(&crc.sum().to_le_bytes()[..2]);
        let whole = [&header, &good[10..]].concat();
        assert_eq!(
            decompress(Format::Gzip, whole.chunks(1)),
            (b"text".to_vec(), None)
        );
        let endless = vec![b'a'; 4096];
        let mut codec = Decompressor::new(Format::Gzip);
        assert_eq!(codec.push(&[0x1F, 0x8B, 8, 8, 0, 0, 0, 0, 0, 3]).1, None);
        assert!((0..40).any(|_| codec.push(&endless).1.is_some()));
    }
}
