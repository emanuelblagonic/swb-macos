//! The orientation of a video track: how its display matrix turns and mirrors the decoded frames.
//!
//! A phone stores the frames as its sensor gives them and writes the turn into the matrix of the
//! `tkhd` box (ISO/IEC 14496-12 section 8.3.2). Chrome 159 shows the eight orientations of quarter
//! turns and mirrors, and swaps `videoWidth` and `videoHeight` for a turned frame. It shows the
//! frame as stored for any other matrix (another angle, unequal scales).

/// A quarter turn and mirrors of a frame. The default is the frame as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Orientation {
    /// The rows of the frame are the columns of the picture.
    swap: bool,
    /// The picture's x axis runs against the axis of the frame that it shows.
    flip_x: bool,
    /// The same for the picture's y axis.
    flip_y: bool,
}

/// What the decoder does with it.
#[cfg(feature = "ffmpeg")]
impl Orientation {
    /// The side of the blocks that [`Orientation::turn`] copies: a block of the source and one of
    /// the destination fit in the first cache level.
    const BLOCK: usize = 32;

    /// The bytes of an RGBA pixel.
    const PIXEL: usize = 4;

    /// The orientation of the display matrix whose upper left part is `[a, b, c, d]`: the pixel
    /// (x, y) of the frame is at (a x + c y, b x + d y) of the picture, plus an offset.
    pub(crate) fn from_matrix([a, b, c, d]: [i32; 4]) -> Orientation {
        let same = |p: i32, q: i32| p != 0 && p.unsigned_abs() == q.unsigned_abs();
        if (b, c) == (0, 0) && same(a, d) {
            Orientation {
                swap: false,
                flip_x: a < 0,
                flip_y: d < 0,
            }
        } else if (a, d) == (0, 0) && same(b, c) {
            Orientation {
                swap: true,
                flip_x: c < 0,
                flip_y: b < 0,
            }
        } else {
            Orientation::default()
        }
    }

    /// Whether the picture is the frame as stored.
    pub(crate) fn is_stored(self) -> bool {
        self == Orientation::default()
    }

    /// The size of the picture of a frame of `size`.
    pub(crate) fn size(self, size: (u32, u32)) -> (u32, u32) {
        if self.swap { (size.1, size.0) } else { size }
    }

    /// Writes the picture of the RGBA frame `from` of `size` pixels to `to`. Both have the bytes
    /// of the frame; nothing is written otherwise.
    pub(crate) fn turn(self, from: &[u8], size: (u32, u32), to: &mut [u8]) {
        let (from_width, from_height) = (size.0 as usize, size.1 as usize);
        let (width, height) = (self.size(size).0 as usize, self.size(size).1 as usize);
        let bytes = from_width * from_height * Self::PIXEL;
        if bytes == 0 || from.len() != bytes || to.len() != bytes {
            return;
        }
        for (band, rows) in to.chunks_mut(Self::BLOCK * width * Self::PIXEL).enumerate() {
            for left in (0..width).step_by(Self::BLOCK) {
                let right = (left + Self::BLOCK).min(width);
                for (row, line) in rows.chunks_exact_mut(width * Self::PIXEL).enumerate() {
                    let y = band * Self::BLOCK + row;
                    let y = if self.flip_y { height - 1 - y } else { y };
                    let Some(pixels) = line.get_mut(left * Self::PIXEL..right * Self::PIXEL) else {
                        continue;
                    };
                    for (x, pixel) in (left..right).zip(pixels.as_chunks_mut::<{ Self::PIXEL }>().0)
                    {
                        let x = if self.flip_x { width - 1 - x } else { x };
                        let at = if self.swap {
                            x * from_width + y
                        } else {
                            y * from_width + x
                        };
                        if let Some(source) = from.get(at * Self::PIXEL..(at + 1) * Self::PIXEL) {
                            pixel.copy_from_slice(source);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(all(test, feature = "ffmpeg"))]
mod tests {
    use super::*;

    const ONE: i32 = 1 << 16;

    /// The picture of a frame of 3 x 2 pixels, by the first byte of each pixel.
    fn picture(matrix: [i32; 4]) -> ((u32, u32), Vec<u8>) {
        let frame: Vec<u8> = (1..=6).flat_map(|v| [v, 0, 0, 255]).collect();
        let orientation = Orientation::from_matrix(matrix);
        let mut to = vec![0; frame.len()];
        orientation.turn(&frame, (3, 2), &mut to);
        (
            orientation.size((3, 2)),
            to.as_chunks::<4>().0.iter().map(|p| p[0]).collect(),
        )
    }

    /// The corners of the pictures are those of Chrome 159 for a file with each matrix.
    #[test]
    fn a_matrix_turns_and_mirrors_the_frame() {
        let stored = ((3, 2), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(picture([ONE, 0, 0, ONE]), stored);
        assert_eq!(picture([0, ONE, -ONE, 0]), ((2, 3), vec![4, 1, 5, 2, 6, 3]));
        assert_eq!(
            picture([-ONE, 0, 0, -ONE]),
            ((3, 2), vec![6, 5, 4, 3, 2, 1])
        );
        assert_eq!(picture([0, -ONE, ONE, 0]), ((2, 3), vec![3, 6, 2, 5, 1, 4]));
        assert_eq!(picture([-ONE, 0, 0, ONE]), ((3, 2), vec![3, 2, 1, 6, 5, 4]));
        assert_eq!(picture([ONE, 0, 0, -ONE]), ((3, 2), vec![4, 5, 6, 1, 2, 3]));
        assert_eq!(picture([0, ONE, ONE, 0]), ((2, 3), vec![1, 4, 2, 5, 3, 6]));
        assert_eq!(
            picture([0, -ONE, -ONE, 0]),
            ((2, 3), vec![6, 3, 5, 2, 4, 1])
        );
    }

    #[test]
    fn another_angle_or_scale_shows_the_frame_as_stored() {
        for matrix in [
            [46341, 46341, -46341, 46341],
            [2 * ONE, 0, 0, ONE],
            [0, 2 * ONE, -ONE, 0],
            [0; 4],
            [i32::MIN, 1, 0, i32::MIN],
        ] {
            assert!(Orientation::from_matrix(matrix).is_stored(), "{matrix:?}");
        }
        assert!(!Orientation::from_matrix([i32::MIN, 0, 0, i32::MIN]).is_stored());
    }

    #[test]
    fn a_frame_larger_than_a_block_turns_whole() {
        let (w, h) = (70_u32, 41_u32);
        let frame: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % 251) as u8, (i / 251) as u8, 7, 255])
            .collect();
        let quarter = Orientation::from_matrix([0, ONE, -ONE, 0]);
        let back = Orientation::from_matrix([0, -ONE, ONE, 0]);
        let mut turned = vec![0; frame.len()];
        quarter.turn(&frame, (w, h), &mut turned);
        assert_ne!(turned, frame);
        let mut again = vec![0; frame.len()];
        back.turn(&turned, (h, w), &mut again);
        assert_eq!(again, frame);
        // A buffer of another size: nothing is written, nothing panics.
        let mut short = vec![9; 8];
        quarter.turn(&frame, (w, h), &mut short);
        assert_eq!(short, [9; 8]);
    }
}
