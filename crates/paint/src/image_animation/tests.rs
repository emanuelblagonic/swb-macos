use super::*;

fn timing(delays: &[u32], plays: Plays) -> Timing {
    Timing::new(delays, plays).expect("two frames or more")
}

#[test]
fn fewer_than_two_frames_do_not_animate() {
    assert!(Timing::new(&[], Plays::Infinite).is_none());
    assert!(Timing::new(&[100], Plays::Infinite).is_none());
}

#[test]
fn the_frame_follows_the_delays() {
    let t = timing(&[300, 200, 100], Plays::Infinite);
    assert_eq!(t.play_ms(), 600);
    let at = |ms| (t.at(ms).index, t.at(ms).next_change);
    assert_eq!(at(0), (0, Some(300)));
    assert_eq!(at(299), (0, Some(300)));
    assert_eq!(at(300), (1, Some(500)));
    assert_eq!(at(499), (1, Some(500)));
    assert_eq!(at(500), (2, Some(600)));
    assert_eq!(at(599), (2, Some(600)));
    // The second play.
    assert_eq!(at(600), (0, Some(900)));
    assert_eq!(at(900), (1, Some(1100)));
    // A time far away costs the same as a time near.
    assert_eq!(
        at(600 * 1_000_000_000 + 350),
        (1, Some(600 * 1_000_000_000 + 500))
    );
    assert!(t.at(u64::MAX).next_change.is_some());
}

#[test]
fn a_finite_animation_stops_on_its_last_frame() {
    let t = timing(&[200, 200], Plays::Times(2));
    let at = |ms| (t.at(ms).index, t.at(ms).next_change);
    assert_eq!(at(0), (0, Some(200)));
    assert_eq!(at(200), (1, Some(400)));
    assert_eq!(at(400), (0, Some(600)));
    // The last frame of the last play stays for ever: no further change.
    assert_eq!(at(600), (1, None));
    assert_eq!(at(799), (1, None));
    assert_eq!(at(800), (1, None));
    assert_eq!(at(1_000_000), (1, None));
    let once = timing(&[200, 200], Plays::Times(1));
    assert_eq!(
        once.at(0),
        Position {
            index: 0,
            next_change: Some(200)
        }
    );
    assert_eq!(
        once.at(200),
        Position {
            index: 1,
            next_change: None
        }
    );
}

#[test]
fn a_loop_count_of_65535_does_not_overflow() {
    let t = timing(&[u32::MAX, u32::MAX], Plays::Times(u32::MAX));
    assert_eq!(t.at(u64::MAX).index, 1);
    assert_eq!(t.at(0).index, 0);
}

#[test]
fn short_delays_are_raised() {
    for ms in [0, 1, 5, 10] {
        assert_eq!(adjust_delay(ms), 100, "{ms}");
    }
    for ms in [11, 20, 33, 100, 125, 5000] {
        assert_eq!(adjust_delay(ms), ms);
    }
}

/// A GIF of 2 x 1 pixels with one frame per entry of `frames`: the delay in hundredths of a
/// second and the palette index of both pixels (0: red, 1: green, 2: blue).
fn gif(frames: &[(u16, u8)], loops: Option<u16>) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&[2, 0, 1, 0, 0x80 | 1, 0, 0]);
    out.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0]);
    if let Some(n) = loops {
        out.extend_from_slice(b"\x21\xff\x0bNETSCAPE2.0\x03\x01");
        out.extend_from_slice(&n.to_le_bytes());
        out.push(0);
    }
    for &(delay, index) in frames {
        out.extend_from_slice(&[0x21, 0xf9, 4, 4]);
        out.extend_from_slice(&delay.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&[0x2c, 0, 0, 0, 0, 2, 0, 1, 0, 0]);
        // LZW, minimum code size 2: clear (4), the index twice, end (5), 3 bits each.
        let bits = [4u32, u32::from(index), u32::from(index), 5];
        let mut value = 0u32;
        for (i, b) in bits.iter().enumerate() {
            value |= b << (3 * i);
        }
        out.extend_from_slice(&[2, 2, value as u8, (value >> 8) as u8, 0]);
    }
    out.push(0x3b);
    out
}

#[test]
fn a_gif_gives_its_delays_and_loops() {
    let a = Animation::probe(&gif(&[(30, 0), (20, 1), (0, 2), (1, 0), (2, 1)], Some(2))).unwrap();
    assert_eq!(a.size(), (2, 1));
    assert_eq!(a.timing().frames(), 5);
    // 300, 200, 100 (0 raised), 100 (1 raised), 20.
    assert_eq!(a.timing().play_ms(), 300 + 200 + 100 + 100 + 20);
    // A loop count of 2 plays three times.
    let last = a.timing().play_ms() * 3;
    assert_eq!(a.timing().at(last - 1).next_change, None);
    assert_eq!(a.timing().at(last).next_change, None);
    assert!(a.timing().at(last - 21).next_change.is_some());
    assert!(
        a.timing()
            .at(a.timing().play_ms() * 2 + 700)
            .next_change
            .is_none()
    );

    let infinite = Animation::probe(&gif(&[(10, 0), (10, 1)], Some(0))).unwrap();
    assert!(infinite.timing().at(1 << 40).next_change.is_some());
    let none = Animation::probe(&gif(&[(10, 0), (10, 1)], None)).unwrap();
    assert_eq!(
        none.timing().at(199),
        Position {
            index: 1,
            next_change: None
        }
    );
    assert_eq!(
        none.timing().at(99),
        Position {
            index: 0,
            next_change: Some(100)
        }
    );
}

/// A GIF of `side` x `side` pixels with `frames` frames of 1 x 1 pixel at the origin, 100 ms
/// each, for ever: the color of frame `i` is red, green, blue by `i % 3`.
fn gif_of_dots(side: u16, frames: usize) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&side.to_le_bytes());
    out.extend_from_slice(&side.to_le_bytes());
    out.extend_from_slice(&[0x80 | 1, 0, 0]);
    out.extend_from_slice(&[0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
    out.extend_from_slice(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
    for i in 0..frames {
        out.extend_from_slice(&[0x21, 0xf9, 4, 0, 10, 0, 0, 0]);
        out.extend_from_slice(&[0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0]);
        // LZW, minimum code size 2: clear (4), the index, end (5), 3 bits each.
        let value = 4u32 | (1 + (i % 3) as u32) << 3 | 5 << 6;
        out.extend_from_slice(&[2, 2, value as u8, (value >> 8) as u8, 0]);
    }
    out.push(0x3b);
    out
}

#[test]
fn the_memory_and_the_work_follow_the_canvas() {
    let a = Animation::probe(&gif_of_dots(100, 3)).unwrap();
    assert_eq!(a.memory(), 100 * 100 * 4 * 4);
    assert_eq!(a.frame_work(), 100 * 100);
    // A tiny canvas costs the least work.
    let tiny = Animation::probe(&gif(&[(10, 0), (10, 1)], Some(0))).unwrap();
    assert_eq!(tiny.frame_work(), MIN_FRAME_WORK);
}

#[test]
fn an_animation_whose_play_is_over_the_work_bound_does_not_animate() {
    // 256 frames of 2048 x 2048 are exactly 1 Gi units: they animate.
    let at_the_bound = Animation::probe(&gif_of_dots(2048, 256)).unwrap();
    assert_eq!(
        at_the_bound.timing().frames() as u64 * at_the_bound.frame_work(),
        MAX_PLAY_WORK
    );
    // One frame more: the first frame only (the reviewer's 3,000 frames are far over).
    assert!(Animation::probe(&gif_of_dots(2048, 257)).is_none());
    assert!(Animation::probe(&gif_of_dots(2048, 3000)).is_none());
    // Many frames of a small canvas stay under the bound.
    assert!(Animation::probe(&gif_of_dots(1, 5000)).is_some());
}

#[test]
fn a_webp_chunk_too_short_for_a_frame_header_is_no_animation() {
    // RIFF header, a VP8X chunk (animated flag, canvas 1 x 1), then two ANMF chunks of 4 bytes.
    let mut data = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
    data.extend_from_slice(&10u32.to_le_bytes());
    data.extend_from_slice(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    for _ in 0..2 {
        data.extend_from_slice(b"ANMF");
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&[0; 4]);
    }
    assert!(Animation::probe(&data).is_none());
}

#[test]
fn a_gif_with_one_frame_does_not_animate() {
    assert!(Animation::probe(&gif(&[(10, 0)], Some(0))).is_none());
    assert!(Animation::probe(&gif(&[], None)).is_none());
}

#[test]
fn a_gif_cut_short_plays_its_complete_frames() {
    let data = gif(&[(10, 0), (10, 1), (10, 2)], Some(0));
    // Without the trailer: all three frames.
    let a = Animation::probe(&data[..data.len() - 1]).unwrap();
    assert_eq!(a.timing().frames(), 3);
    // Inside the third frame: two.
    let a = Animation::probe(&data[..data.len() - 4]).unwrap();
    assert_eq!(a.timing().frames(), 2);
    // Inside the second: one, which is no animation.
    assert_eq!(
        Animation::probe(&data[..data.len() - 14])
            .unwrap()
            .timing()
            .frames(),
        2
    );
    // Each frame is 23 bytes: inside the second there is one complete frame.
    assert!(Animation::probe(&data[..data.len() - 30]).is_none());
    for n in 0..data.len() {
        let _ = Animation::probe(&data[..n]);
    }
}

#[test]
fn the_frames_of_a_gif_decode_in_order_and_again() {
    let mut a = Animation::probe(&gif(&[(10, 0), (10, 1), (10, 2)], Some(0))).unwrap();
    let mut budget = u64::MAX;
    let color = |a: &mut Animation, i: usize, budget: &mut u64| {
        let (at, pixmap) = a.frame(i, budget).unwrap();
        let p = pixmap.pixel(0, 0).unwrap();
        (at, (p.red(), p.green(), p.blue(), p.alpha()))
    };
    assert_eq!(color(&mut a, 0, &mut budget), (0, (255, 0, 0, 255)));
    assert_eq!(color(&mut a, 1, &mut budget), (1, (0, 255, 0, 255)));
    // A frame ahead skips the ones in between.
    assert_eq!(color(&mut a, 2, &mut budget), (2, (0, 0, 255, 255)));
    // A frame behind decodes from the start again.
    assert_eq!(color(&mut a, 1, &mut budget), (1, (0, 255, 0, 255)));
    assert_eq!(color(&mut a, 0, &mut budget), (0, (255, 0, 0, 255)));
    // The same frame again costs nothing.
    let mut none = 0;
    assert_eq!(color(&mut a, 0, &mut none).0, 0);
}

#[test]
fn a_small_budget_stops_the_decoder_early() {
    let frames: Vec<(u16, u8)> = (0..10).map(|i| (10, i % 3)).collect();
    let mut a = Animation::probe(&gif(&frames, Some(0))).unwrap();
    // Each frame costs the least work, 4,096 units; a budget of three frames decodes 3.
    let mut budget = 3 * MIN_FRAME_WORK;
    let (at, _) = a.frame(9, &mut budget).unwrap();
    assert_eq!(at, 2);
    assert_eq!(budget, 0);
    // With no budget left one frame still decodes.
    let (at, _) = a.frame(9, &mut budget).unwrap();
    assert_eq!(at, 3);
    let mut budget = u64::MAX;
    assert_eq!(a.frame(9, &mut budget).unwrap().0, 9);
}

#[test]
fn a_damaged_frame_freezes_the_animation() {
    let mut data = gif(&[(10, 0), (10, 1), (10, 2)], Some(0));
    // The LZW data of the third frame: a code above the table.
    let n = data.len();
    data[n - 4] = 0xff;
    data[n - 3] = 0xff;
    let mut a = Animation::probe(&data).unwrap();
    let mut budget = u64::MAX;
    let (at, _) = a.frame(2, &mut budget).unwrap();
    assert!(at <= 2);
    assert!(a.frame(0, &mut budget).is_some());
}

#[test]
fn other_data_is_no_animation() {
    for data in [
        &b""[..],
        b"GIF89a",
        b"RIFF\0\0\0\0WEBP",
        b"\x89PNG\r\n\x1a\n",
        b"not an image",
    ] {
        assert!(Animation::probe(data).is_none());
    }
}

/// An APNG file of 64 x 32 px with two frames (the second has a yellow bar of
/// 16 x 8 px at x 40, y 24) and the Exif orientation 6: every frame turns as a
/// still image does (Chromium 148: 32 x 64 px). The Exif data of an animated
/// WebP file turns nothing, as for a still one.
#[test]
fn the_exif_orientation_turns_every_frame_of_an_apng() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/exif");
    let data = std::fs::read(dir.join("apng-o6.png")).unwrap();
    let mut animation = Animation::probe(&data).unwrap();
    assert_eq!(animation.size(), (32, 64));
    let still = crate::image::decode(&data).unwrap();
    for index in 0..2 {
        let (at, frame) = animation.frame(index, &mut u64::MAX.clone()).unwrap();
        assert_eq!((at, frame.width(), frame.height()), (index, 32, 64));
        // The green square at the top left goes to the top right.
        let green = frame.pixel(24, 8).unwrap();
        assert_eq!((green.red(), green.green()), (0, 255), "{index}");
        // The yellow bar of the second frame: (x, y) goes to (31 - y, x).
        let bar = frame.pixel(4, 48).unwrap();
        assert_eq!(
            (bar.red(), bar.green(), bar.blue()),
            if index == 0 {
                (255, 0, 0)
            } else {
                (255, 255, 0)
            },
            "{index}"
        );
        if index == 0 {
            assert_eq!(frame.data(), still.raster().unwrap().data());
        }
    }
    let plain = std::fs::read(dir.join("apng-none.png")).unwrap();
    assert_eq!(Animation::probe(&plain).unwrap().size(), (64, 32));
    let webp = std::fs::read(dir.join("awebp-o6.webp")).unwrap();
    assert_eq!(Animation::probe(&webp).unwrap().size(), (64, 32));
}

/// Two frames of 64x32 px with a green corner and the Exif orientation 6: they turn as a still
/// image does (Chrome 159: 32x64).
#[test]
fn the_exif_orientation_turns_every_frame() {
    let data = include_bytes!("../../tests/data/apng-turned.png");
    let mut animation = Animation::probe(data).unwrap();
    assert_eq!(animation.size(), (32, 64));
    let still = crate::image::decode(data).unwrap();
    for index in 0..2 {
        let (at, frame) = animation.frame(index, &mut u64::MAX.clone()).unwrap();
        assert_eq!((at, frame.width(), frame.height()), (index, 32, 64));
        let corner = frame.pixel(24, 8).unwrap();
        assert_eq!((corner.red(), corner.green()), (0, 255), "{index}");
        // The frames differ below the corner.
        let below = frame.pixel(16, 40).unwrap();
        assert_eq!(
            (below.red(), below.blue()),
            if index == 0 { (0, 255) } else { (255, 0) }
        );
        if index == 0 {
            assert_eq!(frame.data(), still.raster().unwrap().data());
        }
    }
}
