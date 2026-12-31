//! The boundary to the video decoders of macOS (ADR 0209): arguments that no
//! caller may pass, a stream that the system does not know, and the picture of
//! one sample.
#![cfg(all(feature = "ffmpeg", target_os = "macos"))]

use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::time::Duration;

use swb_media_ffi::ffmpeg::{Chroma, Demuxer, DemuxerLimits, Input};
use swb_media_ffi::videotoolbox::{Error, Session};

const SECOND: Duration = Duration::from_secs(1);

/// The configuration of the track and its first sample.
fn first_sample() -> (Vec<u8>, Vec<u8>) {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/media/mp4-hevc.mp4"
    );
    let bytes = std::fs::read(path).expect("the test media are in fixtures/media");
    let limits = DemuxerLimits {
        max_streams: 16,
        probe_bytes: 5_000_000,
        max_analyze_us: 5_000_000,
    };
    let input = Bytes(Cursor::new(bytes));
    let mut demuxer = Demuxer::open(Box::new(input), &limits).expect("opens");
    let packet = demuxer.read().expect("reads").expect("a packet");
    (demuxer.config(0), packet.data().to_vec())
}

struct Bytes(Cursor<Vec<u8>>);

impl Input for Bytes {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }

    fn seek(&mut self, pos: u64) -> io::Result<u64> {
        self.0.seek(SeekFrom::Start(pos))
    }

    fn size(&mut self) -> Option<u64> {
        u64::try_from(self.0.get_ref().len()).ok()
    }
}

/// The parameter sets of an `hvcC` payload.
fn sets(config: &[u8]) -> Vec<&[u8]> {
    let word = |at: usize| usize::from(u16::from_be_bytes([config[at], config[at + 1]]));
    let mut at = 23;
    let mut sets = Vec::new();
    for _ in 0..config[22] {
        let count = word(at + 1);
        at += 3;
        for _ in 0..count {
            let length = word(at);
            sets.push(&config[at + 2..at + 2 + length]);
            at += 2 + length;
        }
    }
    sets
}

#[test]
fn a_sample_gives_its_picture() {
    let (config, sample) = first_sample();
    let sets = sets(&config);
    let mut session = Session::open(&sets, 4, Chroma::Half, 8).expect("a session");
    let image = session
        .decode(&sample, SECOND)
        .expect("decodes")
        .expect("a picture");
    // The picture outlives its session.
    drop(session);
    let info = *image.info();
    assert_eq!((info.width, info.height), (320, 240));
    assert_eq!((info.chroma, info.full_range), (Chroma::Half, true));
    assert_eq!(info.matrix, 1);
    let [y, cb, cr] = image.planes().expect("planes");
    assert_eq!((y.0.len(), y.1), (320 * 240, 320));
    assert_eq!((cb.0.len(), cb.1), (160 * 120, 160));
    assert_eq!((cr.0.len(), cr.1), (160 * 120, 160));
    // White in the upper left quarter.
    let at = 60 * 320 + 80;
    assert!(y.0[at] > 252, "{}", y.0[at]);
    let at = 30 * 160 + 40;
    assert!(cb.0[at].abs_diff(128) < 3 && cr.0[at].abs_diff(128) < 3);
}

/// A session that did not answer in time decodes nothing more, and its end
/// waits for nothing.
#[test]
fn a_late_answer_ends_the_session() {
    let (config, sample) = first_sample();
    let sets = sets(&config);
    let mut late = 0;
    for _ in 0..30 {
        let mut session = match Session::open(&sets, 4, Chroma::Half, 8) {
            Ok(session) => session,
            Err(Error::Stuck) => {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            Err(e) => panic!("{e}"),
        };
        // The first picture of a session takes longer.
        if let Err(e) = session.decode(&sample, Duration::from_millis(1)) {
            assert_eq!(e, Error::Stuck);
            late += 1;
            let again = session.decode(&sample, SECOND);
            assert_eq!(again.err(), Some(Error::Local("invalid arguments")));
        }
    }
    assert!(late > 0);
}

#[test]
fn bad_arguments_are_errors() {
    let (config, sample) = first_sample();
    let sets = sets(&config);
    let open = |sets: &[&[u8]], length, chroma, bits| Session::open(sets, length, chroma, bits);
    assert!(open(&[], 4, Chroma::Half, 8).is_err());
    assert!(open(&[&[]], 4, Chroma::Half, 8).is_err());
    assert!(open(&sets, 3, Chroma::Half, 8).is_err());
    assert!(open(&sets, 0, Chroma::Half, 8).is_err());
    assert!(open(&sets, 4, Chroma::Half, 12).is_err());
    assert!(open(&sets, 4, Chroma::None, 8).is_err());
    assert!(open(&sets, 4, Chroma::Rgb, 8).is_err());
    assert!(open(&[&[1, 2, 3]], 4, Chroma::Half, 8).is_err());
    // Parameter sets without their SPS.
    assert!(open(&sets[..1], 4, Chroma::Half, 8).is_err());
    let mut session = open(&sets, 4, Chroma::Half, 8).expect("a session");
    assert_eq!(
        session.decode(&[], SECOND).err(),
        Some(Error::Local("invalid arguments"))
    );
    // Bytes that are no sample end with an error or no picture, and the
    // session goes on.
    for end in [1, 3, 4, 5, 20] {
        let _ = session.decode(&sample[..end], SECOND);
    }
    let _ = session.decode(&[0xFF; 64], SECOND);
    assert!(matches!(session.decode(&sample, SECOND), Ok(Some(_))));
}
