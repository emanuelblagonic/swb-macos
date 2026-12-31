//! HEVC video on macOS (ADR 0209): the decoders of the system
//! (`VideoToolbox`) behind the shape of the FFmpeg decoders: packets in,
//! frames in presentation order out.
//!
//! The system decodes one sample at a time, in the order of the file, and
//! knows no order of presentation: this module reads from the parameter sets
//! how many pictures a stream holds back (H.265 section 7.4.3.2.1,
//! `sps_max_num_reorder_pics`, <https://www.itu.int/rec/T-REC-H.265>), and
//! which samples can start a decode (section 7.4.2.2).

use std::time::Duration;

use swb_media_ffi::ffmpeg as ff;
use swb_media_ffi::videotoolbox::{Error, Image, Session};

use crate::decode::Receive;
use crate::info::{ColorTags, RangeTag};
use crate::{MediaError, limits};

/// The types of NAL units that this module looks at (H.265 table 7-1).
const RASL: std::ops::RangeInclusive<u8> = 8..=9;
const SLICES: std::ops::RangeInclusive<u8> = 0..=31;
/// Intra random access points: BLA, IDR and CRA pictures.
const ACCESS_POINTS: std::ops::RangeInclusive<u8> = 16..=23;
const VPS: u8 = 32;
const SPS: u8 = 33;
const PPS: u8 = 34;

/// Parameter sets that a stream can have at the same time: 16 VPS, 16 SPS and
/// 64 PPS (sections 7.4.3.1 to 7.4.3.3).
const MAX_SETS: usize = 96;
/// The most pixels of a picture at the highest level (table A.8).
const MAX_LEVEL_PIXELS: u64 = 35_651_584;
/// The most bytes of one: a configuration has no longer ones.
const MAX_SET_BYTES: usize = u16::MAX as usize;
/// The longest wait for one picture. The largest take about 50 ms; the
/// decoders of the system never answer for some damaged streams.
const TIMEOUT: Duration = Duration::from_secs(5);
/// Sessions that the system may end one after the other without a picture.
const MAX_LOSSES: u32 = 3;

/// The bytes of the length before each NAL unit of a sample for a stream
/// that came with start codes (section B.2): it is rewritten.
const REWRITTEN: u8 = 4;

/// Where in the stream the decoder is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// At the start or after a seek: samples before the next access point
    /// need pictures that are not there.
    NeedsAccessPoint,
    /// Behind the first access point: its RASL pictures need earlier ones.
    SkipsRasl,
    Runs,
}

/// A parameter set without its length.
struct Set {
    /// Its type and its id.
    key: (u8, u32),
    bytes: Vec<u8>,
}

/// The decoder of an HEVC track.
pub(crate) struct HevcDecoder {
    /// The parameter sets in the order in which they came.
    sets: Vec<Set>,
    /// The session does not have all of `sets`.
    changed: bool,
    /// The sequence parameter set of the pictures of the session.
    format: Option<Sps>,
    /// Bytes of the length before each NAL unit of a sample; `None` for a
    /// stream with start codes.
    length_size: Option<u8>,
    session: Option<Session>,
    /// How many pictures the stream holds back.
    reorder: usize,
    /// Decoded pictures in the order of their times.
    waiting: Vec<HevcFrame>,
    state: State,
    /// Sessions that ended since the last picture.
    losses: u32,
    /// The time of the last sample, for one without a time.
    last_pts: i64,
    /// The stream ended: `receive` gives what is left.
    draining: bool,
}

impl HevcDecoder {
    /// A decoder from the configuration of the track (the payload of `hvcC`,
    /// ISO/IEC 14496-15 section 8.3.2.1). Without one the stream has start
    /// codes and its parameter sets in the samples: so Chrome records
    /// Matroska files.
    pub(crate) fn new(config: &[u8]) -> Result<HevcDecoder, MediaError> {
        let (length_size, sets) = if config.is_empty() || config.starts_with(&[0, 0]) {
            (None, start_code_units(config))
        } else {
            let (size, sets) =
                configuration(config).ok_or_else(|| unsupported("a damaged configuration"))?;
            (Some(size), sets)
        };
        let mut decoder = HevcDecoder {
            sets: Vec::new(),
            changed: false,
            format: None,
            length_size,
            session: None,
            reorder: 0,
            waiting: Vec::new(),
            state: State::NeedsAccessPoint,
            losses: 0,
            last_pts: 0,
            draining: false,
        };
        decoder.add_sets(&sets);
        // An early error for a format that the system does not know. `hev1`: some
        // of the parameter sets may come with the first sample only.
        let count = |kind| decoder.sets.iter().filter(|s| s.key.0 == kind).count();
        if count(VPS) > 0 && count(SPS) == 1 && count(PPS) > 0 {
            decoder.open_first()?;
        }
        Ok(decoder)
    }

    /// Takes over the parameter sets among the units of a configuration or a
    /// sample.
    fn add_sets(&mut self, units: &[&[u8]]) {
        // Sets of other layers (depth, alpha, a second view) are not used. A
        // sample has no reason to repeat one, so more than all are not read.
        let sets = units
            .iter()
            .filter(|u| matches!(nal_type(u), Some(VPS..=PPS)) && layer(u) == Some(0))
            .take(MAX_SETS);
        for set in sets {
            let Some(key) = set_key(set).filter(|_| set.len() <= MAX_SET_BYTES) else {
                continue;
            };
            let room = self.sets.len() < MAX_SETS;
            match self.sets.iter_mut().find(|s| s.key == key) {
                Some(old) if old.bytes == *set => continue,
                Some(old) => old.bytes = set.to_vec(),
                None if room => self.sets.push(Set {
                    key,
                    bytes: set.to_vec(),
                }),
                None => continue,
            }
            self.changed = true;
        }
    }

    fn set(&self, kind: u8, id: u32) -> Option<&[u8]> {
        let set = self.sets.iter().find(|s| s.key == (kind, id))?;
        Some(&set.bytes)
    }

    fn first_sps(&self) -> Result<Sps, MediaError> {
        let set = self.sets.iter().find(|s| s.key.0 == SPS);
        set.and_then(|s| Sps::parse(&s.bytes))
            .ok_or_else(|| unsupported("no sequence parameter set"))
    }

    /// A session before the first sample.
    fn open_first(&mut self) -> Result<(), MediaError> {
        self.open(self.first_sps()?)
    }

    /// The sequence parameter set that the picture of `slice` uses (section
    /// 7.3.6.1).
    fn sps_of(&self, slice: &[u8]) -> Option<Sps> {
        let mut bits = Bits::new(slice.get(2..)?);
        bits.skip(if ACCESS_POINTS.contains(&nal_type(slice)?) {
            2
        } else {
            1
        })?;
        let sps = sps_of_pps(self.set(PPS, bits.golomb()?)?)?;
        Sps::parse(self.set(SPS, sps)?)
    }

    /// A new session for the parameter sets; `sps` is the one of the next
    /// picture.
    fn open(&mut self, sps: Sps) -> Result<(), MediaError> {
        self.session = None;
        if sps.pixels() > limits::MAX_PIXELS {
            return Err(unsupported("the pictures are over the limit"));
        }
        let length_size = self.length_size.unwrap_or(REWRITTEN);
        let sets = of_format(&self.sets, &sps);
        let session = Session::open(&sets, length_size, sps.chroma, sps.bits)
            .map_err(|e| unsupported(&e.to_string()))?;
        self.session = Some(session);
        self.changed = false;
        self.reorder = sps.reorder.min(sps.most_reorder());
        self.format = Some(sps);
        Ok(())
    }

    /// Gives the session changed parameter sets, or makes a new one at an
    /// access point where it cannot take them; `slice` is of the next picture.
    fn prepare(&mut self, slice: &[u8], access_point: bool) -> Result<(), MediaError> {
        let same = !access_point || {
            // A damaged slice fails in the decoder.
            let sps = self.sps_of(slice);
            sps.is_none() || sps == self.format
        };
        if self.changed
            && same
            && let (Some(session), Some(sps)) = (&mut self.session, &self.format)
        {
            let length_size = self.length_size.unwrap_or(REWRITTEN);
            let taken = session.update(&of_format(&self.sets, sps), length_size);
            self.changed = taken.is_err();
        }
        if access_point && (self.changed || !same || self.session.is_none()) {
            self.reopen(slice)?;
        }
        Ok(())
    }

    /// A new session at the access point of `slice`: it has no earlier
    /// pictures.
    fn reopen(&mut self, slice: &[u8]) -> Result<(), MediaError> {
        let sps = match self.sps_of(slice) {
            Some(sps) => sps,
            None => self.first_sps()?,
        };
        self.open(sps)?;
        self.state = State::NeedsAccessPoint;
        Ok(())
    }

    /// Sends the data of a packet; `Ok(false)` when frames wait (receive them
    /// first).
    pub(crate) fn send(&mut self, data: &[u8], info: &ff::PacketInfo) -> Result<bool, MediaError> {
        self.draining = false;
        if self.waiting.len() > self.reorder {
            return Ok(false);
        }
        let rewritten;
        let (data, units) = if let Some(size) = self.length_size {
            let units = units(data, usize::from(size))
                .ok_or_else(|| damaged("the lengths of the NAL units are wrong"))?;
            (data, units)
        } else {
            let units = start_code_units(data);
            rewritten = with_lengths(&units);
            (&*rewritten, units)
        };
        self.add_sets(&units);
        let slice = units.iter().find(|u| {
            layer(u) == Some(0) && nal_type(u).is_some_and(|kind| SLICES.contains(&kind))
        });
        let Some((slice, kind)) = slice.and_then(|s| Some((*s, nal_type(s)?))) else {
            return Ok(true);
        };
        let access_point = ACCESS_POINTS.contains(&kind);
        self.prepare(slice, access_point)?;
        self.state = match self.state {
            State::NeedsAccessPoint if !access_point => return Ok(true),
            State::NeedsAccessPoint => State::SkipsRasl,
            State::SkipsRasl if RASL.contains(&kind) => return Ok(true),
            State::SkipsRasl if access_point => State::Runs,
            state => state,
        };
        let pts = info.pts_us.unwrap_or(self.last_pts);
        self.last_pts = pts;
        if let Some(image) = self.decode(data, slice, access_point)?
            && !info.discard
        {
            let at = self.waiting.partition_point(|f| f.pts_us <= pts);
            let frame = HevcFrame::new(image, pts, info.duration_us);
            self.waiting.insert(at, frame);
        }
        Ok(true)
    }

    /// Decodes a sample. A session that the system ended starts again at an
    /// access point.
    fn decode(
        &mut self,
        data: &[u8],
        slice: &[u8],
        access_point: bool,
    ) -> Result<Option<Image>, MediaError> {
        loop {
            let Some(session) = &mut self.session else {
                return Ok(None);
            };
            match session.decode(data, TIMEOUT) {
                Ok(image) => {
                    self.losses = 0;
                    return Ok(image);
                }
                Err(Error::Lost) if self.losses < MAX_LOSSES => {
                    self.losses += 1;
                    log::debug!("media: the HEVC decoder of the system is gone");
                    self.session = None;
                    self.state = State::NeedsAccessPoint;
                    if !access_point {
                        return Ok(None);
                    }
                    self.reopen(slice)?;
                    self.state = State::SkipsRasl;
                }
                Err(e) => return Err(damaged(&e.to_string())),
            }
        }
    }

    /// No more packets: `receive` gives the frames that wait, then `Ended`.
    pub(crate) fn finish(&mut self) {
        self.draining = true;
    }

    /// Drops the frames that wait (after a seek).
    pub(crate) fn flush(&mut self) {
        self.waiting.clear();
        self.state = State::NeedsAccessPoint;
        self.draining = false;
    }

    /// The next frame in presentation order.
    pub(crate) fn receive(&mut self) -> Receive<HevcFrame> {
        if self.waiting.len() > self.reorder || (self.draining && !self.waiting.is_empty()) {
            Receive::Ready(self.waiting.remove(0))
        } else if self.draining {
            Receive::Ended
        } else {
            Receive::NeedsInput
        }
    }
}

/// The parameter sets of the pictures with the format `sps`, in the order that
/// the system wants. It takes one SPS only.
fn of_format<'a>(sets: &'a [Set], sps: &Sps) -> Vec<&'a [u8]> {
    let mut sets: Vec<&Set> = sets
        .iter()
        .filter(|set| match set.key.0 {
            VPS => set.key.1 == sps.vps,
            SPS => set.key.1 == sps.id,
            _ => sps_of_pps(&set.bytes) == Some(sps.id),
        })
        .collect();
    sets.sort_by_key(|s| s.key.0);
    sets.into_iter().map(|s| &*s.bytes).collect()
}

/// The id of the SPS of a PPS (section 7.3.2.3.1).
fn sps_of_pps(pps: &[u8]) -> Option<u32> {
    let mut bits = Bits::new(pps.get(2..)?);
    bits.golomb()?;
    bits.golomb()
}

fn unsupported(what: &str) -> MediaError {
    MediaError::Unsupported(format!("video decoder: {what}"))
}

fn damaged(what: &str) -> MediaError {
    MediaError::Decode(format!("HEVC: {what}"))
}

/// A decoded picture in the memory of the system.
pub(crate) struct HevcFrame {
    image: Image,
    pub(crate) colors: ColorTags,
    pub(crate) pts_us: i64,
    pub(crate) duration_us: Option<i64>,
}

impl HevcFrame {
    fn new(image: Image, pts_us: i64, duration_us: Option<i64>) -> HevcFrame {
        let info = image.info();
        HevcFrame {
            colors: ColorTags {
                matrix: crate::decode::matrix_of_code(info.matrix),
                range: if info.full_range {
                    RangeTag::Full
                } else {
                    RangeTag::Limited
                },
            },
            image,
            pts_us,
            duration_us,
        }
    }

    /// The width and height in pixels.
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.image.info().width, self.image.info().height)
    }

    /// The picture as a frame that the scaler takes. Its result has 8 bits,
    /// and it takes three times as long for planes of 10: the copy has 8.
    pub(crate) fn to_ffmpeg(&self) -> Result<ff::Frame, MediaError> {
        let info = self.image.info();
        let planes = self.image.planes().map_err(|e| damaged(&e.to_string()))?;
        let planes: Vec<(&[u8], usize)> = planes.iter().map(|(p, s)| (&**p, *s)).collect();
        let layout = ff::PlaneLayout {
            width: info.width,
            height: info.height,
            // The matrix "identity": the planes are G, B and R.
            chroma: match info.chroma {
                ff::Chroma::Full if info.matrix == 0 => ff::Chroma::Rgb,
                chroma => chroma,
            },
            bits: 8,
        };
        ff::Frame::from_planes(&layout, &planes).map_err(|e| MediaError::Decode(e.to_string()))
    }
}

/// The type of a NAL unit (section 7.3.1.2).
fn nal_type(unit: &[u8]) -> Option<u8> {
    unit.first().map(|b| (b >> 1) & 0x3F)
}

/// The layer of a NAL unit (`nuh_layer_id`).
fn layer(unit: &[u8]) -> Option<u8> {
    Some((unit.first()? & 1) << 5 | unit.get(1)? >> 3)
}

/// The type and the id of a parameter set of the first layer; `None` for
/// other units.
fn set_key(unit: &[u8]) -> Option<(u8, u32)> {
    if layer(unit)? != 0 {
        return None;
    }
    let kind = nal_type(unit)?;
    let id = match kind {
        VPS => u32::from(unit.get(2)? >> 4),
        SPS => Sps::parse(unit)?.id,
        PPS => Bits::new(unit.get(2..)?).golomb()?,
        _ => return None,
    };
    Some((kind, id))
}

/// The NAL units of a sample, each with a length before it; `None` when a
/// length does not fit.
fn units(mut data: &[u8], length_size: usize) -> Option<Vec<&[u8]>> {
    let mut units = Vec::new();
    while !data.is_empty() {
        let (length, rest) = data.split_at_checked(length_size)?;
        let length = length.iter().fold(0, |v, b| v << 8 | usize::from(*b));
        let (unit, rest) = rest.split_at_checked(length)?;
        units.push(unit);
        data = rest;
    }
    Some(units)
}

/// The NAL units of a stream with start codes (section B.2): `00 00 01`
/// before each, and zeros between them that belong to none.
fn start_code_units(data: &[u8]) -> Vec<&[u8]> {
    let mut units = Vec::new();
    let mut start = None;
    let mut add = |start: Option<usize>, end: usize| {
        let unit = start.and_then(|s| data.get(s..end)).unwrap_or_default();
        let zeros = unit.iter().rev().take_while(|b| **b == 0).count();
        let unit = unit.get(..unit.len() - zeros).unwrap_or_default();
        if !unit.is_empty() {
            units.push(unit);
        }
    };
    let mut at = 0;
    while let Some(three) = data.get(at..at + 3) {
        if three == [0, 0, 1] {
            add(start, at);
            start = Some(at + 3);
            at += 3;
        } else {
            at += 1;
        }
    }
    add(start, data.len());
    units
}

/// The sample of these NAL units with lengths.
fn with_lengths(units: &[&[u8]]) -> Vec<u8> {
    let mut sample = Vec::new();
    for unit in units {
        // A packet is smaller than 4 GiB.
        sample.extend(u32::try_from(unit.len()).unwrap_or(0).to_be_bytes());
        sample.extend(*unit);
    }
    sample
}

/// The size of the lengths and the parameter sets of an
/// `HEVCDecoderConfigurationRecord`.
fn configuration(config: &[u8]) -> Option<(u8, Vec<&[u8]>)> {
    let length_size = (config.get(21)? & 3) + 1;
    if length_size == 3 {
        return None;
    }
    let mut sets = Vec::new();
    let mut rest = config.get(23..)?;
    for _ in 0..*config.get(22)? {
        let count = u16::from_be_bytes([*rest.get(1)?, *rest.get(2)?]);
        rest = rest.get(3..)?;
        for _ in 0..count {
            let length = usize::from(u16::from_be_bytes([*rest.first()?, *rest.get(1)?]));
            let (set, after) = rest.get(2..)?.split_at_checked(length)?;
            sets.push(set);
            rest = after;
        }
    }
    Some((length_size, sets))
}

/// What a sequence parameter set says (section 7.3.2.2.1).
#[derive(Debug, PartialEq, Eq)]
struct Sps {
    /// The id of its VPS.
    vps: u32,
    id: u32,
    chroma: ff::Chroma,
    /// The size of the coded pictures, before their cropping.
    width: u32,
    height: u32,
    bits: u32,
    /// How many pictures can come before one that is shown earlier.
    reorder: usize,
}

impl Sps {
    fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// The most pictures that a stream of this size can hold back:
    /// `MaxDpbSize` at the highest level (section A.4.2).
    fn most_reorder(&self) -> usize {
        match self.pixels() {
            n if n <= MAX_LEVEL_PIXELS / 4 => 16,
            n if n <= MAX_LEVEL_PIXELS / 2 => 12,
            n if n <= MAX_LEVEL_PIXELS / 4 * 3 => 8,
            _ => 6,
        }
    }

    fn parse(unit: &[u8]) -> Option<Sps> {
        let mut bits = Bits::new(unit.get(2..)?);
        let vps = bits.take(4)?;
        let sub_layers = bits.take(3)?;
        bits.skip(1)?;
        // `profile_tier_level` (section 7.3.3): 88 bits and the level.
        bits.skip(96)?;
        let mut present = Vec::new();
        for _ in 0..sub_layers {
            present.push((bits.take(1)? == 1, bits.take(1)? == 1));
        }
        if sub_layers > 0 {
            bits.skip(2 * (8 - sub_layers))?;
        }
        for (profile, level) in present {
            bits.skip(if profile { 88 } else { 0 } + if level { 8 } else { 0 })?;
        }
        let id = bits.golomb()?;
        let chroma = match bits.golomb()? {
            0 => ff::Chroma::None,
            1 => ff::Chroma::Half,
            2 => ff::Chroma::HalfWidth,
            3 => {
                bits.skip(1)?;
                ff::Chroma::Full
            }
            _ => return None,
        };
        let (width, height) = (bits.golomb()?, bits.golomb()?);
        if bits.take(1)? == 1 {
            for _ in 0..4 {
                bits.golomb()?;
            }
        }
        let (luma, _chroma_bits) = (bits.golomb()?, bits.golomb()?);
        bits.golomb()?;
        let all = bits.take(1)? == 1;
        let mut reorder = 0;
        for _ in 0..=if all { sub_layers } else { 0 } {
            bits.golomb()?;
            reorder = bits.golomb()?;
            bits.golomb()?;
        }
        Some(Sps {
            vps,
            id,
            chroma,
            width,
            height,
            bits: luma.checked_add(8)?,
            reorder: usize::try_from(reorder).unwrap_or(usize::MAX),
        })
    }
}

/// The bits of a NAL unit's payload, without its emulation prevention bytes
/// (section 7.3.1.1).
struct Bits {
    bytes: Vec<u8>,
    at: usize,
}

impl Bits {
    /// The sets that this module reads have the fields it needs in their
    /// first bytes.
    const LONGEST: usize = 256;

    fn new(payload: &[u8]) -> Bits {
        let mut bytes = Vec::with_capacity(payload.len().min(Bits::LONGEST));
        let mut zeros = 0;
        for byte in payload.iter().take(Bits::LONGEST) {
            if zeros >= 2 && *byte == 3 {
                zeros = 0;
                continue;
            }
            zeros = if *byte == 0 { zeros + 1 } else { 0 };
            bytes.push(*byte);
        }
        Bits { bytes, at: 0 }
    }

    fn skip(&mut self, count: u32) -> Option<()> {
        self.at = self.at.checked_add(count as usize)?;
        (self.at <= self.bytes.len() * 8).then_some(())
    }

    /// `u(n)` with `n` up to 32.
    fn take(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.bytes.get(self.at / 8)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }

    /// `ue(v)` (section 9.2).
    fn golomb(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.take(1)? == 0 {
            zeros += 1;
        }
        if zeros > 31 {
            return None;
        }
        Some((1 << zeros) - 1 + self.take(zeros)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sequence parameter set of `mp4-hevc-10bit-322x242.mp4`.
    const MAIN10: &str = "420101022000000300b0000003000003003ca00a8804071110d8815ee45954d404040402";

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hexadecimal"))
            .collect()
    }

    struct Bytes(std::io::Cursor<Vec<u8>>);

    impl ff::Input for Bytes {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            std::io::Read::read(&mut self.0, buf)
        }

        fn seek(&mut self, pos: u64) -> std::io::Result<u64> {
            std::io::Seek::seek(&mut self.0, std::io::SeekFrom::Start(pos))
        }

        fn size(&mut self) -> Option<u64> {
            Some(self.0.get_ref().len() as u64)
        }
    }

    type Samples = Vec<(Vec<u8>, ff::PacketInfo)>;

    /// The configuration and the samples of the file with an open group: 24
    /// pictures, one each 100 ms. The access point at 1.2 s is followed by
    /// three pictures that are shown before it.
    fn open_group() -> (Vec<u8>, Samples) {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/media/mp4-hevc-open-gop.mp4"
        );
        let file = std::fs::read(path).expect("the test media are in fixtures/media");
        let limits = ff::DemuxerLimits {
            max_streams: 16,
            probe_bytes: 5_000_000,
            max_analyze_us: 5_000_000,
        };
        let input = Bytes(std::io::Cursor::new(file));
        let mut demuxer = ff::Demuxer::open(Box::new(input), &limits).expect("opens");
        let mut samples = Vec::new();
        while let Some(packet) = demuxer.read().expect("reads") {
            samples.push((packet.data().to_vec(), *packet.info()));
        }
        (demuxer.config(0), samples)
    }

    fn is_access_point(sample: &[u8]) -> bool {
        let kind = |u: &&[u8]| nal_type(u).is_some_and(|k| ACCESS_POINTS.contains(&k));
        units(sample, 4).expect("lengths").iter().any(kind)
    }

    /// The times in tenths of a second of the pictures of `samples`; `before`
    /// runs before each sample.
    fn tenths(
        decoder: &mut HevcDecoder,
        samples: &Samples,
        before: impl Fn(&mut HevcDecoder, usize),
    ) -> Vec<i64> {
        let mut times = Vec::new();
        for i in 0..=samples.len() {
            if let Some((data, info)) = samples.get(i) {
                before(decoder, i);
                assert!(decoder.send(data, info).expect("decodes"), "{i}");
            } else {
                decoder.finish();
            }
            while let Receive::Ready(frame) = decoder.receive() {
                times.push(frame.pts_us / 100_000);
            }
        }
        times
    }

    /// `unit` with the Exp-Golomb number at the bit `at` of its payload
    /// replaced by `value`.
    fn with_number(unit: &[u8], at: usize, value: u32) -> Vec<u8> {
        let mut bits = Bits::new(&unit[2..]);
        let whole = bits.bytes.len() * 8;
        let mut out: Vec<bool> = (0..at).map(|_| bits.take(1) == Some(1)).collect();
        bits.golomb().expect("a number");
        let digits = format!("{:b}", value + 1);
        out.extend(std::iter::repeat_n(false, digits.len() - 1));
        out.extend(digits.bytes().map(|d| d == b'1'));
        while bits.at < whole {
            out.push(bits.take(1) == Some(1));
        }
        // The bits behind the last 1 fill the last byte.
        while out.last() == Some(&false) {
            out.pop();
        }
        let mut result = unit[..2].to_vec();
        for byte in out.chunks(8) {
            let byte = (0..8).fold(0, |v, i| v << 1 | u8::from(byte.get(i) == Some(&true)));
            if result.ends_with(&[0, 0]) && byte < 4 {
                result.push(3);
            }
            result.push(byte);
        }
        result
    }

    /// The payload bit of the id of an SPS without sub-layers.
    const SPS_ID: usize = 4 + 3 + 1 + 96;

    /// A new parameter set before the second access point: the pictures after
    /// it still have the earlier ones that they need.
    #[test]
    fn a_new_parameter_set_keeps_the_pictures() {
        let (config, mut samples) = open_group();
        let (_, sets) = configuration(&config).expect("parses");
        let pps = sets.iter().find(|s| nal_type(s) == Some(PPS));
        let pps = with_number(pps.expect("a PPS"), 0, 1);
        let points: Vec<usize> = (0..samples.len())
            .filter(|i| is_access_point(&samples[*i].0))
            .collect();
        assert_eq!(points.len(), 2);
        let mut data = with_lengths(&[&pps]);
        data.extend(&samples[points[1]].0);
        samples[points[1]].0 = data;
        let mut decoder = HevcDecoder::new(&config).expect("opens");
        let times = tenths(&mut decoder, &samples, |_, _| ());
        assert_eq!(times, (0..24).collect::<Vec<_>>());
        assert_eq!(decoder.sets.len(), sets.len() + 1);
    }

    /// The system ended the session before the second access point: the
    /// pictures that need the group before it are left out.
    #[test]
    fn a_new_session_leaves_the_leading_pictures_out() {
        let (config, samples) = open_group();
        let second = (1..samples.len())
            .find(|i| is_access_point(&samples[*i].0))
            .expect("a second access point");
        let mut decoder = HevcDecoder::new(&config).expect("opens");
        let times = tenths(&mut decoder, &samples, |decoder, i| {
            if i == second {
                decoder.session = None;
            }
        });
        let expected: Vec<i64> = (0..9).chain(12..24).collect();
        assert_eq!(times, expected);
    }

    /// The first SPS of the configuration is not the one of the pictures.
    #[test]
    fn the_picture_names_its_parameter_sets() {
        let (config, samples) = open_group();
        let (_, sets) = configuration(&config).expect("parses");
        let mut decoder = HevcDecoder::new(&[]).expect("no session yet");
        decoder.length_size = Some(4);
        let other = bytes(MAIN10);
        decoder.add_sets(&[&other]);
        for set in sets {
            let set = match nal_type(set) {
                Some(SPS) => with_number(set, SPS_ID, 1),
                // The id of the PPS is 0, one bit.
                Some(PPS) => with_number(set, 1, 1),
                _ => set.to_vec(),
            };
            decoder.add_sets(&[&set]);
        }
        let times = tenths(&mut decoder, &samples, |_, _| ());
        assert_eq!(times, (0..24).collect::<Vec<_>>());
        assert_eq!(decoder.format.map(|f| (f.id, f.bits)), Some((1, 8)));
    }

    /// The parameter sets come in a sample of their own.
    #[test]
    fn a_sample_can_have_parameter_sets_only() {
        let (config, mut samples) = open_group();
        let (_, sets) = configuration(&config).expect("parses");
        let info = samples[0].1;
        samples.insert(0, (with_lengths(&sets), info));
        let mut decoder = HevcDecoder::new(&[]).expect("no session yet");
        decoder.length_size = Some(4);
        let times = tenths(&mut decoder, &samples, |_, _| ());
        assert_eq!(times, (0..24).collect::<Vec<_>>());
    }

    #[test]
    fn a_sample_reads_a_limited_number_of_parameter_sets() {
        let sets: Vec<Vec<u8>> = (0..2 * u32::try_from(MAX_SETS).expect("small"))
            .map(|id| with_number(&[0x44, 1, 0xC0], 0, id))
            .collect();
        let sets: Vec<&[u8]> = sets.iter().map(|s| &**s).collect();
        let mut decoder = HevcDecoder::new(&[]).expect("no session yet");
        decoder.add_sets(&sets);
        assert_eq!(decoder.sets.len(), MAX_SETS);
        decoder.add_sets(&sets[MAX_SETS..]);
        assert_eq!(decoder.sets.len(), MAX_SETS);
    }

    #[test]
    fn large_pictures_hold_back_fewer() {
        let most = |width, height| {
            let sps = Sps::parse(&bytes(MAIN10)).expect("parses");
            Sps {
                width,
                height,
                ..sps
            }
            .most_reorder()
        };
        assert_eq!(most(4096, 2160), 16);
        assert_eq!(most(5120, 2880), 12);
        assert_eq!(most(6144, 3456), 8);
        assert_eq!(most(8192, 4320), 6);
    }

    #[test]
    fn a_sequence_parameter_set_gives_the_format_and_the_order() {
        let sps = Sps::parse(&bytes(MAIN10)).expect("parses");
        assert_eq!(
            sps,
            Sps {
                vps: 0,
                id: 0,
                chroma: ff::Chroma::Half,
                width: 336,
                height: 256,
                bits: 10,
                reorder: 2,
            }
        );
        // Every cut is refused or gives the same: nothing panics.
        let whole = bytes(MAIN10);
        for end in 0..whole.len() {
            let cut = Sps::parse(&whole[..end]);
            assert!(cut.is_none() || cut.as_ref() == Some(&sps), "{end}");
        }
    }

    #[test]
    fn units_have_a_length_or_a_start_code_before_them() {
        let data = [0, 2, 0x40, 1, 0, 3, 0x42, 1, 9];
        let two: Vec<&[u8]> = vec![&[0x40, 1], &[0x42, 1, 9]];
        assert_eq!(units(&data, 2), Some(two.clone()));
        assert_eq!(units(&[5, 1], 1), None);
        assert_eq!(units(&data[..8], 2), None);
        assert_eq!(units(&[], 4), Some(vec![]));
        let codes = [0, 0, 0, 1, 0x40, 1, 0, 0, 1, 0x42, 1, 9, 0, 0];
        assert_eq!(start_code_units(&codes), two);
        assert_eq!(
            with_lengths(&two),
            [0, 0, 0, 2, 0x40, 1, 0, 0, 0, 3, 0x42, 1, 9]
        );
        let none: Vec<&[u8]> = Vec::new();
        assert_eq!(start_code_units(&[0, 0, 1, 0, 0]), none);
        assert_eq!(start_code_units(&[1, 2, 3]), none);
    }

    #[test]
    fn a_damaged_configuration_is_refused() {
        assert!(HevcDecoder::new(&[1; 30]).is_err());
        assert!(HevcDecoder::new(&[2; 200]).is_err());
        assert!(configuration(&[1; 22]).is_none());
        // No parameter sets: they come with the first sample.
        assert!(HevcDecoder::new(&[]).is_ok());
    }

    #[test]
    fn exponential_golomb_codes_end() {
        assert_eq!(Bits::new(&[0b1010_0110]).golomb(), Some(0));
        assert_eq!(Bits::new(&[0b0011_1000]).golomb(), Some(6));
        assert_eq!(Bits::new(&[0; 40]).golomb(), None);
        assert_eq!(Bits::new(&[]).golomb(), None);
        // An emulation prevention byte is no part of the payload.
        let mut bits = Bits::new(&[0, 0, 3, 1]);
        assert_eq!(bits.take(24), Some(1));
        assert_eq!(bits.take(1), None);
    }
}
