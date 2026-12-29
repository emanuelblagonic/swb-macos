//! The codecs of `CompressionStream` and `DecompressionStream` (Compression
//! Standard, <https://compression.spec.whatwg.org/>): raw DEFLATE (`flate2`,
//! RFC 1951) with the frame of the format, which is made and checked here,
//! so that each defect has its own message (Chromium shows zlib's).
//!
//! - `deflate`: RFC 1950 (two bytes, the data, Adler-32);
//! - `gzip`: RFC 1952 (a header, the data, CRC-32 and the length), one member;
//! - `deflate-raw`: RFC 1951, no frame.
//!
//! The compressor gives all the output of one input chunk at once (it is
//! at most about the size of the chunk). The decompressor gives its output
//! one chunk at a time ([`Decompressor::next`]), so that the stream can wait
//! for its reader between chunks: a small input that expands a thousand
//! times (a decompression bomb) is never held as a whole.
//!
//! The sizes of the output chunks are Chromium 148's (measured, case
//! `compression-bytes` and `decompression-chunks` of
//! `tools/probes/streams-compression.json`): 16 KiB for the compressor, 64
//! KiB for the decompressor, and a smaller last chunk at the end of each
//! input chunk.

use flate2::{Compress, Compression, Crc, Decompress, FlushCompress, FlushDecompress, Status};

/// The size of the output chunks of the compressor, as in Chromium.
const COMPRESSED_CHUNK: usize = 16 << 10;

/// The size of the output chunks of the decompressor.
pub(super) const PLAIN_CHUNK: usize = 64 << 10;

/// The longest gzip header (its extra field, name and comment). A longer one fails with
/// "incorrect header check"; zlib accepts any length (a departure, ADR 0058). The parse looks
/// at the whole stored header again for each input chunk, which this bound keeps finite.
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

    /// Compresses `input`: the chunks that come out now. The header comes
    /// with the first call, as zlib writes it (a call that outputs nothing
    /// else gives a chunk of the header alone).
    pub(super) fn push(&mut self, input: &[u8]) -> Vec<Vec<u8>> {
        self.check.update(input);
        let mut out = self.header();
        self.run(input, FlushCompress::None, &mut out);
        split(&out)
    }

    /// The rest of the data and the trailer.
    pub(super) fn finish(&mut self) -> Vec<Vec<u8>> {
        let mut out = self.header();
        self.run(&[], FlushCompress::Finish, &mut out);
        out.extend(self.check.trailer());
        split(&out)
    }

    /// The header of the format, once.
    fn header(&mut self) -> Vec<u8> {
        if std::mem::replace(&mut self.started, true) {
            return Vec::new();
        }
        match self.check.format {
            Format::Deflate => vec![0x78, 0x9C],
            // No name and no time; the system byte is 3 (Unix), as on Linux.
            Format::Gzip => vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 3],
            Format::DeflateRaw => Vec::new(),
        }
    }

    /// Runs the codec over `input` and appends the output to `out`.
    fn run(&mut self, mut input: &[u8], flush: FlushCompress, out: &mut Vec<u8>) {
        loop {
            out.reserve(COMPRESSED_CHUNK);
            let room = out.capacity() - out.len();
            let (in_before, out_before) = (self.codec.total_in(), out.len());
            let status = self.codec.compress_vec(input, out, flush);
            let used = usize::try_from(self.codec.total_in() - in_before).unwrap_or(usize::MAX);
            input = input.get(used..).unwrap_or_default();
            let made = out.len() - out_before;
            let full = made >= room;
            match status {
                Ok(Status::StreamEnd) | Err(_) => return,
                Ok(_) if flush == FlushCompress::Finish => {}
                Ok(_) if input.is_empty() && !full => return,
                Ok(_) if used == 0 && made == 0 => return,
                Ok(_) => {}
            }
        }
    }
}

/// `out` in chunks of [`COMPRESSED_CHUNK`], the last one smaller.
fn split(out: &[u8]) -> Vec<Vec<u8>> {
    out.chunks(COMPRESSED_CHUNK).map(<[u8]>::to_vec).collect()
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
}

/// What [`Decompressor::next`] found.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// A chunk of plain data.
    Chunk(Vec<u8>),
    /// The input chunk is used up.
    NeedInput,
    /// The data are wrong.
    Defect(Defect),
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

/// The decompressor of a `DecompressionStream`: it takes one input chunk
/// ([`Decompressor::feed`]) and gives its output in chunks of
/// [`PLAIN_CHUNK`] bytes ([`Decompressor::next`]), a smaller last one when
/// the input chunk is used up.
pub(super) struct Decompressor {
    codec: Decompress,
    check: Check,
    part: Part,
    /// The input chunk and the bytes of it that are used.
    input: Vec<u8>,
    used: usize,
    /// The chunk that is being filled.
    out: Vec<u8>,
    /// A defect that [`Decompressor::next`] gives after the chunk that
    /// `out` holds.
    defect: Option<Defect>,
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
            input: Vec::new(),
            used: 0,
            out: Vec::new(),
            defect: None,
        }
    }

    /// The input bytes that wait for [`Decompressor::next`], for the
    /// accounting of memory.
    pub(super) fn pending(&self) -> usize {
        self.input.len() - self.used
    }

    /// Sets the next input chunk. The one before must be used up.
    pub(super) fn feed(&mut self, input: Vec<u8>) {
        self.input = input;
        self.used = 0;
    }

    /// The next step: a chunk of output, the need for more input, or a
    /// defect. A defect that is not in the format (`Invalid`) drops the
    /// chunk that was being filled, as Chromium does; data after the end
    /// (`Junk`) come after it. A defect repeats on each call.
    pub(super) fn next(&mut self) -> Step {
        loop {
            if self.out.len() >= PLAIN_CHUNK {
                return Step::Chunk(std::mem::take(&mut self.out));
            }
            if let Some(defect) = self.defect {
                return match self.take_out() {
                    Some(chunk) if defect == Defect::Junk => Step::Chunk(chunk),
                    _ => Step::Defect(defect),
                };
            }
            match self.advance() {
                Ok(true) => {}
                Ok(false) => {
                    return match self.take_out() {
                        Some(chunk) => Step::Chunk(chunk),
                        None => Step::NeedInput,
                    };
                }
                Err(defect) => {
                    if matches!(defect, Defect::Invalid(_)) {
                        self.out.clear();
                    }
                    self.defect = Some(defect);
                }
            }
        }
    }

    /// The end of the input: a defect if the data are not complete.
    pub(super) fn finish(&self) -> Option<Defect> {
        (!matches!(self.part, Part::End)).then_some(Defect::Truncated)
    }

    /// The chunk that was being filled, if it has bytes, with no spare room.
    fn take_out(&mut self) -> Option<Vec<u8>> {
        if self.out.is_empty() {
            return None;
        }
        let mut chunk = std::mem::take(&mut self.out);
        // The page can keep the chunk: no more memory than its bytes.
        chunk.shrink_to_fit();
        Some(chunk)
    }

    /// One step over the input. `Ok(true)` if it made progress; `Ok(false)`
    /// if the input is used up or the chunk is full and nothing else can
    /// come now.
    fn advance(&mut self) -> Result<bool, Defect> {
        match &mut self.part {
            Part::Header(bytes) => {
                let rest = &self.input[self.used..];
                if rest.is_empty() {
                    return Ok(false);
                }
                let before = bytes.len();
                let room = MAX_HEADER.saturating_sub(before).min(rest.len());
                bytes.extend_from_slice(&rest[..room]);
                match header_length(self.check.format, bytes) {
                    Ok(Some(length)) => {
                        self.used += length.saturating_sub(before);
                        self.part = Part::Data;
                    }
                    Ok(None) if room == 0 => {
                        return Err(Defect::Invalid("incorrect header check"));
                    }
                    Ok(None) => self.used += room,
                    Err(reason) => return Err(Defect::Invalid(reason)),
                }
                Ok(true)
            }
            Part::Data => self.inflate(),
            Part::Trailer(bytes) => {
                let rest = &self.input[self.used..];
                if rest.is_empty() {
                    return Ok(false);
                }
                let expected = self.check.trailer();
                let used = expected.len().saturating_sub(bytes.len()).min(rest.len());
                bytes.extend_from_slice(&rest[..used]);
                self.used += used;
                // zlib compares the checksum when its four bytes are there and the
                // length when the other four are.
                if bytes.len() >= 4 && bytes.get(..4) != expected.get(..4) {
                    return Err(Defect::Invalid("incorrect data check"));
                }
                if bytes.len() == expected.len() {
                    if *bytes != expected {
                        return Err(Defect::Invalid("incorrect length check"));
                    }
                    self.part = Part::End;
                }
                Ok(true)
            }
            Part::End => {
                if self.used < self.input.len() {
                    Err(Defect::Junk)
                } else {
                    Ok(false)
                }
            }
        }
    }

    /// Decompresses data into the chunk that is being filled.
    fn inflate(&mut self) -> Result<bool, Defect> {
        if self.out.capacity() == 0 {
            self.out.reserve_exact(PLAIN_CHUNK);
        }
        let (in_before, out_before) = (self.codec.total_in(), self.out.len());
        let rest = &self.input[self.used..];
        let status = self
            .codec
            .decompress_vec(rest, &mut self.out, FlushDecompress::None);
        let used = usize::try_from(self.codec.total_in() - in_before).unwrap_or(usize::MAX);
        self.used += used;
        let made = self.out.len() - out_before;
        self.check.update(&self.out[out_before..]);
        match status {
            Ok(Status::StreamEnd) => {
                self.part = match self.check.format {
                    Format::DeflateRaw => Part::End,
                    Format::Deflate | Format::Gzip => Part::Trailer(Vec::new()),
                };
                Ok(true)
            }
            // The decoder can hold output back with the whole input read, so
            // a call that made output is progress; the chunk is full or the
            // next call finds that it is not.
            Ok(_) => Ok(used > 0 || made > 0),
            Err(_) => Err(Defect::Invalid("invalid deflate data")),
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
    // zlib looks at two bytes at a time: the magic number, then the method
    // and the flags.
    let [first, second, ..] = *bytes else {
        return Ok(None);
    };
    if first != 0x1F || second != 0x8B {
        return Err("incorrect header check");
    }
    let [_, _, method, flags, ..] = *bytes else {
        return Ok(None);
    };
    if method != 8 {
        return Err("unknown compression method");
    }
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

    /// The plain data and the first defect (a defect that follows
    /// output keeps the output).
    fn decompress<'a>(
        format: Format,
        chunks: impl IntoIterator<Item = &'a [u8]>,
    ) -> (Vec<u8>, Option<Defect>) {
        let (chunks, defect) = decompress_chunks(format, chunks);
        (chunks.concat(), defect)
    }

    /// The output chunks and the first defect.
    fn decompress_chunks<'a>(
        format: Format,
        chunks: impl IntoIterator<Item = &'a [u8]>,
    ) -> (Vec<Vec<u8>>, Option<Defect>) {
        let mut codec = Decompressor::new(format);
        let mut out = Vec::new();
        for chunk in chunks {
            codec.feed(chunk.to_vec());
            loop {
                match codec.next() {
                    Step::Chunk(chunk) => out.push(chunk),
                    Step::NeedInput => break,
                    Step::Defect(defect) => return (out, Some(defect)),
                }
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
    fn the_chunks_of_the_output_have_the_sizes_of_chromium() {
        // Chromium 148 (`tools/probes/streams-compression.json`).
        let text = b"hello hello hello hello";
        let sizes = |chunks: &[Vec<u8>]| chunks.iter().map(Vec::len).collect::<Vec<_>>();
        for (format, header, total) in [
            (Format::Deflate, 2, 16),
            (Format::DeflateRaw, 0, 10),
            (Format::Gzip, 10, 28),
        ] {
            let mut codec = Compressor::new(format);
            let first = codec.push(text);
            let last = codec.finish();
            let all = [first.clone(), last.clone()].concat();
            let mut want = vec![header, total - header];
            want.retain(|&n| n > 0);
            assert_eq!(sizes(&all), want, "{format:?}");
            // Without a write the header comes with the data.
            let mut codec = Compressor::new(format);
            let all = codec.finish();
            assert_eq!(all.len(), 1, "{format:?}");
            // An empty write gives the header alone.
            let mut codec = Compressor::new(format);
            let first = codec.push(&[]);
            assert_eq!(sizes(&first).iter().sum::<usize>(), header, "{format:?}");
        }
        // Noise: the first chunk is full and has the header.
        let mut seed = 7u32;
        let noise: Vec<u8> = (0..200_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        let packed = Compressor::new(Format::Deflate).push(&noise);
        assert!(packed.len() > 4);
        assert!(packed[..packed.len() - 1].iter().all(|c| c.len() == 16384));
        assert_eq!(packed[0][..2], [0x78, 0x9C]);
        // The decompressor: chunks of 64 KiB, the rest at the end of the
        // input chunk.
        let zeros = vec![0; 200_000];
        let packed = compress(Format::Gzip, &[&zeros]);
        let (chunks, defect) = decompress_chunks(Format::Gzip, [&packed[..]]);
        assert_eq!(
            (sizes(&chunks), defect),
            (vec![65536, 65536, 65536, 3392], None)
        );
        let parts: Vec<&[u8]> = packed.chunks(packed.len() / 2 + 1).collect();
        let (chunks, _) = decompress_chunks(Format::Gzip, parts);
        assert_eq!(chunks.iter().map(Vec::len).sum::<usize>(), 200_000);
        assert!(chunks.iter().all(|c| c.len() <= 65536));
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
        assert_eq!(gzip[..10], [0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 3]);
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
            // The data come, then the defect.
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
                // The output of the chunk is lost with its defect.
                let expected = (Vec::new(), Some(Invalid(reason)));
                assert_eq!(decompress(format, [&bad[..]]), expected);
            }
        }
    }

    #[test]
    fn a_defect_repeats_and_ends_the_output() {
        let mut codec = Decompressor::new(Format::Gzip);
        codec.feed(vec![1, 2, 3]);
        let step = Step::Defect(Defect::Invalid("incorrect header check"));
        assert_eq!(codec.next(), step);
        assert_eq!(codec.next(), step);
    }

    #[test]
    fn a_bomb_comes_one_chunk_at_a_time() {
        // 64 MiB of zeros are about 64 KiB of data; `next` never holds
        // more than one chunk of the output.
        let zeros = vec![0; 64 << 20];
        let packed = compress(Format::DeflateRaw, &[&zeros]);
        assert!(packed.len() < 100_000, "{}", packed.len());
        let mut codec = Decompressor::new(Format::DeflateRaw);
        codec.feed(packed);
        let mut total = 0;
        loop {
            match codec.next() {
                Step::Chunk(chunk) => {
                    assert!(chunk.len() <= PLAIN_CHUNK);
                    total += chunk.len();
                }
                Step::NeedInput => break,
                Step::Defect(defect) => panic!("{defect:?}"),
            }
        }
        assert_eq!(total, 64 << 20);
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
        // A header that does not end is a defect, not unbounded memory.
        let endless = vec![b'a'; 4096];
        let mut codec = Decompressor::new(Format::Gzip);
        codec.feed(vec![0x1F, 0x8B, 8, 8, 0, 0, 0, 0, 0, 3]);
        assert_eq!(codec.next(), Step::NeedInput);
        let defect = (0..40).any(|_| {
            codec.feed(endless.clone());
            matches!(codec.next(), Step::Defect(_))
        });
        assert!(defect);
    }
}
