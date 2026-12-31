//! `canPlayType()` (HTML "can play type",
//! <https://html.spec.whatwg.org/multipage/media.html#dom-navigator-canplaytype>):
//! what this build answers for a MIME type with an optional `codecs`
//! parameter.
//!
//! The answers are Chromium 148's (probe `media-can-play-type.json`, 149
//! types, `video` and `audio` elements agree) limited to what this build
//! decodes (ADR 0047 section 1): without the feature `ffmpeg` every answer
//! is `""`. The departures from Chromium, on purpose:
//!
//! - HLS types (`application/vnd.apple.mpegurl` and the like) are `""`
//!   (ground rules: until swb has native HLS, sites must use hls.js).
//!
//! The AV1 strings follow Chrome 159 (54 strings in 7 containers, ADR 0207),
//! and on macOS the HEVC strings (107 strings, ADR 0209). On other systems
//! HEVC is `""`, as in Chromium without a decoder of the system.
//!
//! Parsing follows the measured rules: the type is case-insensitive and
//! white space around it and the codecs is ignored; a `codecs` parameter
//! that is missing, empty or unterminated gives `maybe` for a known
//! container; the codec strings are case-sensitive in their prefix; one
//! unknown codec makes the whole answer `""`; single quotes are not quotes;
//! other parameters are ignored.

/// The answer of `canPlayType()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanPlay {
    /// `""`: the type is not supported.
    No,
    /// `"maybe"`: the container is supported, the codecs are not known.
    Maybe,
    /// `"probably"`: the container and every codec are supported.
    Probably,
}

impl CanPlay {
    /// The string that `canPlayType()` returns.
    pub fn as_str(self) -> &'static str {
        match self {
            CanPlay::No => "",
            CanPlay::Maybe => "maybe",
            CanPlay::Probably => "probably",
        }
    }
}

/// What a codec string is, for a container.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Codec {
    Known,
    /// The family is right but the parameters are not (`avc1.F4001F`):
    /// `maybe`.
    Unsure,
    Unknown,
}

/// The codec families of a container.
#[derive(Clone, Copy)]
enum Container {
    Mp4,
    Webm,
    Ogg,
    Matroska,
    /// MP3, AAC and FLAC files, WAV: one codec, the codec strings that the
    /// type allows, and the answer for the type without codecs.
    Audio(&'static [&'static str], CanPlay),
}

/// The answer of `canPlayType(mime_type)` in this build.
pub fn can_play_type(mime_type: &str) -> CanPlay {
    if !crate::ENABLED {
        return CanPlay::No;
    }
    // A NUL character gives "" (measured).
    if mime_type.contains('\0') {
        return CanPlay::No;
    }
    let (essence, params) = match mime_type.split_once(';') {
        Some((essence, params)) => (essence, Some(params)),
        None => (mime_type, None),
    };
    let essence = essence.trim().to_ascii_lowercase();
    let Some(container) = container_of(&essence) else {
        return CanPlay::No;
    };
    let codecs = params.and_then(codecs_parameter);
    let Some(codecs) = codecs else {
        return match container {
            Container::Audio(_, bare) => bare,
            _ => CanPlay::Maybe,
        };
    };
    let av1_plays = matches!(&*essence, "video/mp4" | "video/webm" | "video/x-matroska");
    let hevc_plays =
        cfg!(target_os = "macos") && matches!(&*essence, "video/mp4" | "video/x-matroska");
    let mut answer = CanPlay::Probably;
    let mut any = false;
    for codec in codecs.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        any = true;
        let known = match codec.split_once('.') {
            Some(("av01", rest)) if av1_plays && av1(rest) => Codec::Known,
            Some(("hvc1" | "hev1", rest)) if hevc_plays && hevc(rest) => Codec::Known,
            Some(("av01" | "hvc1" | "hev1", _)) => Codec::Unknown,
            _ => check_codec(container, codec),
        };
        match known {
            Codec::Known => {}
            Codec::Unsure => answer = CanPlay::Maybe,
            Codec::Unknown => return CanPlay::No,
        }
    }
    if any { answer } else { CanPlay::Maybe }
}

/// The container of a MIME essence, or `None` for a type that swb does not
/// play (and for the HLS types).
fn container_of(essence: &str) -> Option<Container> {
    Some(match essence {
        "video/mp4" | "audio/mp4" | "audio/x-m4a" | "video/x-m4v" | "video/3gpp" => Container::Mp4,
        "video/webm" | "audio/webm" => Container::Webm,
        "video/ogg" | "audio/ogg" | "application/ogg" => Container::Ogg,
        "video/x-matroska" | "audio/x-matroska" => Container::Matroska,
        "audio/mpeg" | "audio/mp3" | "audio/x-mp3" => Container::Audio(&["mp3"], CanPlay::Probably),
        // PCM: the codec string `1` (the format tag of PCM) is `probably`;
        // the bare type is `maybe`.
        "audio/wav" | "audio/x-wav" => Container::Audio(&["1"], CanPlay::Maybe),
        "audio/aac" | "audio/flac" => Container::Audio(&[], CanPlay::Probably),
        _ => return None,
    })
}

/// The value of the `codecs` parameter in `params` (the text after the
/// first `;`): `None` when it is missing, empty or its quote is not closed.
fn codecs_parameter(params: &str) -> Option<&str> {
    for param in params.split(';') {
        let Some((name, value)) = param.split_once('=') else {
            continue;
        };
        if !name.trim().eq_ignore_ascii_case("codecs") {
            continue;
        }
        let value = value.trim();
        let value = match value.strip_prefix('"') {
            Some(rest) => rest.strip_suffix('"')?,
            None => value,
        };
        let value = value.trim();
        return (!value.is_empty()).then_some(value);
    }
    None
}

fn check_codec(container: Container, codec: &str) -> Codec {
    match container {
        Container::Mp4 => check_mp4(codec),
        Container::Webm => check_webm(codec),
        Container::Ogg => match codec {
            "vorbis" | "opus" | "flac" | "vp8" => Codec::Known,
            _ => Codec::Unknown,
        },
        Container::Matroska => match check_mp4(codec) {
            Codec::Unknown => check_webm(codec),
            known => known,
        },
        Container::Audio(allowed, _) => {
            if allowed.contains(&codec) {
                Codec::Known
            } else {
                Codec::Unknown
            }
        }
    }
}

fn check_mp4(codec: &str) -> Codec {
    match codec {
        "opus" | "flac" | "mp4a.40.2" | "mp4a.40.5" | "mp4a.40.29" | "mp4a.69" | "mp4a.6B" => {
            Codec::Known
        }
        // `avc1` alone: the family without a profile.
        "avc1" | "avc3" => Codec::Unsure,
        _ => {
            if let Some(rest) = codec
                .strip_prefix("avc1.")
                .or_else(|| codec.strip_prefix("avc3."))
            {
                avc(rest)
            } else if let Some(rest) = codec.strip_prefix("vp09.") {
                vp9(rest)
            } else {
                Codec::Unknown
            }
        }
    }
}

fn check_webm(codec: &str) -> Codec {
    match codec {
        "vp8" | "vp8.0" | "vp9" | "opus" | "vorbis" => Codec::Known,
        _ => match codec.strip_prefix("vp09.") {
            Some(rest) => vp9(rest),
            None => Codec::Unknown,
        },
    }
}

/// `avc1.PPCCLL` (six hex digits: profile, constraints, level). The decoder
/// plays Baseline (0x42), Main (0x4D) and High (0x64) with any level; the
/// other profiles are `maybe` (`avc1.F4001F` is, measured).
fn avc(rest: &str) -> Codec {
    if rest.len() != 6 || !rest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Codec::Unknown;
    }
    match rest.get(..2).map(str::to_ascii_uppercase).as_deref() {
        Some("42" | "4D" | "64") => Codec::Known,
        _ => Codec::Unsure,
    }
}

/// `vp09.PP.LL.DD[.CC.cp.tc.mc.FF]`: numeric fields (profile 0 to 3, level,
/// bit depth 8, 10 or 12).
fn vp9(rest: &str) -> Codec {
    let fields: Vec<&str> = rest.split('.').collect();
    if fields.len() < 3
        || !fields
            .iter()
            .all(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
    {
        return Codec::Unknown;
    }
    let profile_ok = fields
        .first()
        .is_some_and(|p| matches!(*p, "00" | "01" | "02" | "03"));
    let depth_ok = fields
        .get(2)
        .is_some_and(|d| matches!(*d, "08" | "10" | "12"));
    if profile_ok && depth_ok {
        Codec::Known
    } else {
        Codec::Unknown
    }
}

/// The part of `av01.P.LLT.DD[.M[.CCC[.cp[.tc[.mc[.F]]]]]]` after `av01.`
/// (AV1 Codec ISO Media File Format Binding section 5): profile 0 to 2, level
/// 00 to 31, tier `M` or `H`, bit depth 08, 10 or 12, then optional fields
/// of a fixed number of digits.
fn av1(rest: &str) -> bool {
    let digits = |f: &str, n: usize| f.len() == n && f.bytes().all(|b| b.is_ascii_digit());
    let mut fields = rest.split('.');
    let profile = fields.next().is_some_and(|f| matches!(f, "0" | "1" | "2"));
    let level = fields
        .next()
        .and_then(|f| f.strip_suffix(['M', 'H']))
        .is_some_and(|f| digits(f, 2) && f <= "31");
    let depth = fields
        .next()
        .is_some_and(|f| matches!(f, "08" | "10" | "12"));
    let mut lengths = [1, 3, 2, 2, 2, 1].into_iter();
    profile && level && depth && fields.all(|f| lengths.next().is_some_and(|n| digits(f, n)))
}

/// The part of `hvc1.PP.CC.TLL[.B[.B[.B[.B[.B[.B]]]]]]` after `hvc1.` or
/// `hev1.` (ISO/IEC 14496-15 annex E.3): the profile with an optional profile
/// space `A` to `C`, the compatibility flags in hexadecimal, tier `L` or `H`
/// with the level, and up to six bytes of constraints. Chrome looks at the
/// profile, not at the level: 1 to 4 (Main, Main 10, Main Still Picture and
/// the range extensions), or a stream that says it is compatible with one of
/// them.
fn hevc(rest: &str) -> bool {
    let hex = |f: &str, digits: usize| {
        u32::from_str_radix(f, 16)
            .ok()
            .filter(|_| f.len() <= digits && !f.starts_with('+'))
    };
    let number = |f: &str| {
        f.parse::<u8>()
            .ok()
            .filter(|_| f.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut fields = rest.split('.');
    let profile = fields
        .next()
        .and_then(|f| number(f.strip_prefix(['A', 'B', 'C']).unwrap_or(f)))
        .filter(|p| *p < 32);
    let flags = fields.next().and_then(|f| hex(f, 8));
    let level = fields
        .next()
        .and_then(|f| f.strip_prefix(['L', 'H']))
        .and_then(number);
    let (Some(profile), Some(flags), Some(_)) = (profile, flags, level) else {
        return false;
    };
    let constraints: Vec<&str> = fields.collect();
    constraints.len() <= 6
        && constraints.iter().all(|f| hex(f, 2).is_some())
        && ((1..=4).contains(&profile) || flags & 0b1_1110 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(t: &str) -> &'static str {
        can_play_type(t).as_str()
    }

    #[test]
    fn answers_follow_the_measured_rows_with_media() {
        if !crate::ENABLED {
            assert_eq!(answer("video/mp4"), "");
            return;
        }
        let rows: &[(&str, &str)] = &[
            ("video/mp4", "maybe"),
            ("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\"", "probably"),
            ("video/mp4; codecs=\"avc1.F4001F\"", "maybe"),
            ("video/mp4; codecs=\"avc1\"", "maybe"),
            ("video/mp4; codecs=\"vp9\"", ""),
            ("video/mp4; codecs=\"av01.0.05M.08\"", "probably"),
            ("video/webm; codecs=\"av01.0.31H.10, opus\"", "probably"),
            ("video/webm; codecs=\"av01.0.08M.08, mp4a.40.2\"", ""),
            ("video/x-matroska; codecs=\"av01.2.05M.12\"", "probably"),
            (
                "video/mp4; codecs=\"av01.0.05M.10.0.110.09.16.09.0\"",
                "probably",
            ),
            (
                "video/mp4; codecs=\"av01.0.05M.08.0.110.01.01\"",
                "probably",
            ),
            ("video/mp4; codecs=\"av01.0.05M.08.0.110.1.1.1.0\"", ""),
            ("video/mp4; codecs=\"av01.0.05M.08.0.110.01.01.01.0.0\"", ""),
            ("video/mp4; codecs=\"av01\"", ""),
            ("video/mp4; codecs=\"av1\"", ""),
            ("video/mp4; codecs=\"av01.0.05M\"", ""),
            ("video/mp4; codecs=\"av01.3.05M.08\"", ""),
            ("video/mp4; codecs=\"av01.0.32M.08\"", ""),
            ("video/mp4; codecs=\"av01.0.5M.08\"", ""),
            ("video/mp4; codecs=\"av01.0.05m.08\"", ""),
            ("video/mp4; codecs=\"av01.0.05M.09\"", ""),
            ("audio/mp4; codecs=\"av01.0.05M.08\"", ""),
            ("video/ogg; codecs=\"av01.0.05M.08\"", ""),
            ("video/3gpp; codecs=\"av01.0.05M.08\"", ""),
            ("video/mp4; codecs=\"avc1.42E01E, vorbis\"", ""),
            ("audio/m4a", ""),
            ("audio/aac", "probably"),
            ("audio/aacp", ""),
            ("video/webm; codecs=\"vp8.0\"", "probably"),
            ("video/webm; codecs=\"VP8, Vorbis\"", ""),
            ("video/webm; codecs=\"avc1.42E01E\"", ""),
            ("audio/ogg; codecs=speex", ""),
            ("video/ogg; codecs=\"theora\"", ""),
            ("audio/mpeg", "probably"),
            ("audio/mpeg3", ""),
            ("audio/wav", "maybe"),
            ("audio/wav; codecs=1", "probably"),
            ("audio/wav; codecs=\"pcm\"", ""),
            ("audio/flac", "probably"),
            ("audio/flac; codecs=flac", ""),
            ("application/vnd.apple.mpegurl", ""),
            ("video/mp4;", "maybe"),
            ("video/mp4; codecs=", "maybe"),
            ("video/mp4; codecs=\"\"", "maybe"),
            ("video/mp4; codecs=\"", "maybe"),
            ("video/mp4; codecs='avc1.42E01E'", ""),
            ("video/mp4 ; codecs=\"avc1.42E01E\"", "probably"),
            (" video/mp4", "maybe"),
            ("VIDEO/MP4", "maybe"),
            ("Video/Mp4; Codecs=\"AVC1.42E01E\"", ""),
            ("video/mp4; codecs=\"avc1.42e01e\"", "probably"),
            ("video/mp4; codecs=\"avc1.42E01E, unknown\"", ""),
            ("video/mp4; profile=foo", "maybe"),
            ("video/mp4; codecs=\"avc1.42E01E\"; foo=bar", "probably"),
            ("video/mp4\0", ""),
            ("", ""),
            ("video/", ""),
            ("video/x-matroska; codecs=\"avc1.42E01E\"", "probably"),
        ];
        for (t, want) in rows {
            assert_eq!(answer(t), *want, "{t:?}");
        }
    }

    /// Chrome 159 on macOS. It also takes a sign, spaces and `0x` before a
    /// number, and more than 8 digits of flags; swb does not.
    #[test]
    fn hevc_plays_on_macos_as_in_chrome() {
        let known = [
            "hvc1.1.6.L93",
            "hvc1.1.6.L93.B0",
            "hev1.1.6.L93.B0",
            "hvc1.1.0.L93.B0",
            "hvc1.1.60000000.H93.B0",
            "hvc1.1.6.L0.B0",
            "hvc1.1.6.L255.B0",
            "hvc1.2.4.L153.B0",
            "hvc1.3.E.L93.B0",
            "hvc1.4.10.L93.9E.08",
            "hvc1.4.a.L93.b0",
            "hvc1.0.6.L93.B0",
            "hvc1.5.10.L93.B0",
            "hvc1.31.8.L93.B0",
            "hvc1.A1.6.L93.B0",
            "hvc1.C1.6.L93.B0",
            "hvc1.01.06.L093.B0",
            "hvc1.1.6.L93.B0.1.2.3.4.5",
            "hvc1.1.6.L93.B0, mp4a.40.2",
            "hvc1.1.6.L93.B0, opus",
        ];
        let unknown = [
            "hvc1",
            "hev1",
            "hvc1.",
            "hvc1.1",
            "hvc1.1.6",
            "hvc1.0.0.L93.B0",
            "hvc1.5.20.L93.B0",
            "hvc1.9.200.L93.B0",
            "hvc1.32.6.L93.B0",
            "hvc1.D1.6.L93.B0",
            "hvc1.a1.6.L93.B0",
            "hvc1.A.6.L93",
            "hvc1..6.L93.B0",
            "hvc1.1..L93.B0",
            "hvc1.1.G.L93.B0",
            "hvc1.1.100000000.L93.B0",
            "hvc1.1.6.L",
            "hvc1.1.6.L256.B0",
            "hvc1.1.6.L-1",
            "hvc1.1.6.93.B0",
            "hvc1.1.6.l93.b0",
            "hvc1.1.6.L93.",
            "hvc1.1.6.L93.100",
            "hvc1.1.6.L93.G",
            "hvc1.1.6.L93.B0..0",
            "hvc1.1.6.L93.B0.0.0.0.0.0.0",
            "HVC1.1.6.L93.B0",
            "hvc2.1.6.L93.B0",
            "dvh1.05.06",
        ];
        let plays = crate::ENABLED && cfg!(target_os = "macos");
        for codecs in known {
            let want = if plays { "probably" } else { "" };
            assert_eq!(
                answer(&format!("video/mp4; codecs=\"{codecs}\"")),
                want,
                "{codecs}"
            );
        }
        for codecs in unknown {
            assert_eq!(
                answer(&format!("video/mp4; codecs=\"{codecs}\"")),
                "",
                "{codecs}"
            );
        }
        for (container, want) in [
            ("video/x-matroska", if plays { "probably" } else { "" }),
            ("video/webm", ""),
            ("video/ogg", ""),
            ("video/3gpp", ""),
            ("video/x-m4v", ""),
            ("audio/mp4", ""),
        ] {
            let t = format!("{container}; codecs=\"hvc1.1.6.L93.B0\"");
            assert_eq!(answer(&t), want, "{t}");
        }
    }

    #[test]
    fn nothing_plays_without_media() {
        if crate::ENABLED {
            return;
        }
        assert_eq!(answer("video/mp4; codecs=\"avc1.42E01E\""), "");
        assert_eq!(answer("audio/mpeg"), "");
    }
}
