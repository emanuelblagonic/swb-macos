//! The bounds of a draw's reads (ADR 0179): what replaces robust buffer
//! access on macOS, whose OpenGL 4.1 does not have it. Plain data and
//! arithmetic, no driver calls; `mac/draws.rs` feeds it from the driver's
//! state and refuses the draws that it rejects.
//!
//! A draw reads, for each enabled attribute, the elements `0..=last` of
//! the attribute's array: `last` is the largest vertex index of the draw
//! (`first + count - 1`, or the largest index of the element array that is
//! not the primitive restart index), or `(instances - 1) / divisor` for an
//! attribute with a divisor (OpenGL 4.1 §2.8.3, OpenGL ES 3.0.6 §2.9.3).
//! Element `i` is the `element_size` bytes at `offset + i * stride` of the
//! buffer (§2.8). The draw is inside the bounds when the last element of
//! every attribute ends at or before the end of its buffer. All sums are
//! checked: an overflow is outside the bounds.
//!
//! The layer keeps the size of each buffer (what the driver reported after
//! `glBufferData`), by the buffer's serial number of `vertex.rs`, and a
//! copy of the contents of each buffer that an indexed draw used as its
//! element array, read back from the driver. A write to the buffer drops
//! the copy. The largest index of a range comes from the largest index of
//! each block of [`BLOCK`] indices (made once for a copy and an index
//! type) and a scan of the two partial blocks at the ends of the range, so
//! a draw costs the same whatever ranges the draws before it had.
//!
//! A deleted buffer stays attached to the vertex array objects that are
//! not bound (OpenGL ES 3.0.6 Appendix D.1.2), and a draw through such an
//! object reads it. So the layer keeps the size and the copy of a deleted
//! buffer while a vertex array object still refers to it. It counts the
//! references of the vertex array objects to each buffer (an attribute's
//! pointer, the element array binding), so that a deletion costs no search
//! through the vertex array objects.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use crate::consts::{
    GL_BYTE, GL_FIXED, GL_FLOAT, GL_HALF_FLOAT, GL_INT, GL_INT_2_10_10_10_REV, GL_SHORT,
    GL_UNSIGNED_BYTE, GL_UNSIGNED_INT, GL_UNSIGNED_INT_2_10_10_10_REV, GL_UNSIGNED_SHORT,
};

/// Where an attribute's array lies in its buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The bytes of one element (the components times the type's size).
    pub(crate) element_size: u64,
    /// The bytes from one element to the next (never 0).
    pub(crate) stride: u64,
    /// The offset of element 0.
    pub(crate) offset: u64,
    /// The divisor; 0 for an attribute per vertex.
    pub(crate) divisor: u32,
}

/// The bytes of one element of `size` components of the type `kind`
/// (OpenGL ES 3.0.6 Table 2.9); `None` for a type or size outside the
/// table.
pub(crate) fn element_size(size: i32, kind: u32) -> Option<u64> {
    let size = u64::try_from(size).ok().filter(|n| (1..=4).contains(n))?;
    match kind {
        GL_BYTE | GL_UNSIGNED_BYTE => Some(size),
        GL_SHORT | GL_UNSIGNED_SHORT | GL_HALF_FLOAT => Some(size * 2),
        GL_INT | GL_UNSIGNED_INT | GL_FLOAT | GL_FIXED => Some(size * 4),
        GL_INT_2_10_10_10_REV | GL_UNSIGNED_INT_2_10_10_10_REV => Some(4),
        _ => None,
    }
}

/// The bytes of one index of the type `kind`; `None` for another type.
pub(crate) fn index_size(kind: u32) -> Option<u64> {
    match kind {
        GL_UNSIGNED_BYTE => Some(1),
        GL_UNSIGNED_SHORT => Some(2),
        GL_UNSIGNED_INT => Some(4),
        _ => None,
    }
}

/// The primitive restart index of an index type: the type's maximum
/// (WebGL 2 §5.18, OpenGL ES 3.0.6 §2.9.1).
pub(crate) fn restart_index(kind: u32) -> u32 {
    match kind {
        GL_UNSIGNED_BYTE => 0xFF,
        GL_UNSIGNED_SHORT => 0xFFFF,
        _ => u32::MAX,
    }
}

/// What a draw reads of the arrays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reads {
    /// The largest vertex index; `None` when the draw reads no vertex (no
    /// vertices, or only restart indices).
    pub(crate) last_vertex: Option<u64>,
    /// The number of instances (1 for a draw without instances).
    pub(crate) instances: u64,
}

impl Layout {
    /// True if every element that a draw with `reads` takes from the array
    /// lies inside a buffer of `buffer_size` bytes.
    pub(crate) fn fits(&self, reads: Reads, buffer_size: u64) -> bool {
        let last = if self.divisor == 0 {
            reads.last_vertex
        } else {
            reads
                .instances
                .checked_sub(1)
                .map(|n| n / u64::from(self.divisor))
        };
        let Some(last) = last else {
            return true;
        };
        last.checked_mul(self.stride)
            .and_then(|n| n.checked_add(self.offset))
            .and_then(|n| n.checked_add(self.element_size))
            .is_some_and(|end| end <= buffer_size)
    }
}

/// The largest index of `bytes` (little-endian indices of the type `kind`)
/// that is not the restart index; `None` if all are, or for no index.
/// Without primitive restart (`restart` false) the maximum of the type is
/// an index as the others.
pub(crate) fn largest_index(bytes: &[u8], kind: u32, restart: bool) -> Option<u32> {
    let vertex = |&v: &u32| !restart || v != restart_index(kind);
    match kind {
        GL_UNSIGNED_BYTE => bytes.iter().map(|&b| u32::from(b)).filter(vertex).max(),
        GL_UNSIGNED_SHORT => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u32::from(u16::from_le_bytes(*c)))
            .filter(vertex)
            .max(),
        GL_UNSIGNED_INT => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .filter(vertex)
            .max(),
        _ => None,
    }
}

/// A range of indices in an element array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IndexRange {
    /// The index type.
    pub(crate) kind: u32,
    /// The offset of the first index, in bytes.
    pub(crate) offset: u64,
    /// The number of indices.
    pub(crate) count: u64,
    /// True if primitive restart is on: the maximum of the type is the
    /// restart index and no vertex.
    pub(crate) restart: bool,
}

impl IndexRange {
    /// The bytes of the range in a buffer of `buffer_size` bytes; `None` if
    /// the range leaves the buffer (or for another index type).
    pub(crate) fn bytes(&self, buffer_size: u64) -> Option<std::ops::Range<usize>> {
        let end = self
            .count
            .checked_mul(index_size(self.kind)?)?
            .checked_add(self.offset)?;
        if end > buffer_size {
            return None;
        }
        Some(usize::try_from(self.offset).ok()?..usize::try_from(end).ok()?)
    }
}

/// The indices of one block of the block maxima.
const BLOCK: usize = 4096;

/// The contents of an element array buffer and, for each index type that a
/// draw used, the largest index of each whole block of [`BLOCK`] indices
/// (`None` for a block of restart indices only).
#[derive(Debug, Default)]
struct IndexCopy {
    data: Vec<u8>,
    /// Without and with primitive restart, then by index type: bytes,
    /// shorts, ints.
    blocks: [[Option<Vec<Option<u32>>>; 3]; 2],
}

impl IndexCopy {
    /// The largest index of the indices of `bytes` (a range of the data
    /// that starts at a multiple of the index size) that is not the restart
    /// index (`restart`: primitive restart is on).
    fn largest(&mut self, bytes: std::ops::Range<usize>, kind: u32, restart: bool) -> Option<u32> {
        let (size, slot) = match kind {
            GL_UNSIGNED_BYTE => (1, 0),
            GL_UNSIGNED_SHORT => (2, 1),
            GL_UNSIGNED_INT => (4, 2),
            _ => return None,
        };
        let data = &self.data;
        let scan = |from: usize, to: usize| {
            largest_index(data.get(from..to).unwrap_or_default(), kind, restart)
        };
        // The whole blocks inside the range, in blocks of the buffer (a
        // range that starts between two indices of the type has none: its
        // indices are not those of the blocks).
        let block = BLOCK * size;
        let first = bytes.start.div_ceil(block);
        let last = bytes.end / block;
        if !bytes.start.is_multiple_of(size) || first >= last {
            return scan(bytes.start, bytes.end);
        }
        let maxima = self.blocks[usize::from(restart)][slot].get_or_insert_with(|| {
            data.chunks_exact(block)
                .map(|chunk| largest_index(chunk, kind, restart))
                .collect()
        });
        let middle = maxima
            .get(first..last)
            .unwrap_or_default()
            .iter()
            .flatten()
            .copied()
            .max();
        [
            scan(bytes.start, first * block),
            middle,
            scan(last * block, bytes.end),
        ]
        .into_iter()
        .flatten()
        .max()
    }
}

/// The buffer sizes and index copies of one context; see the module docs.
#[derive(Debug, Default)]
pub(crate) struct Bounds {
    /// The size and the driver's name of each buffer with storage, by
    /// serial.
    sizes: HashMap<u64, (u64, u32)>,
    /// The copies of the element array buffers, by serial.
    indices: HashMap<u64, IndexCopy>,
    /// The number of references of the vertex array objects to each buffer
    /// that has one, by serial.
    references: HashMap<u64, u32>,
    /// The deleted buffers that a vertex array object still refers to.
    deleted: HashSet<u64>,
    /// The bytes that the driver has for each buffer whose storage is
    /// larger than its size (the padding of `mac/uniform_blocks.rs`), by
    /// serial.
    storage: HashMap<u64, u64>,
}

impl Bounds {
    /// Records the size of the buffer `serial`, whose name in the driver
    /// is `name`, and drops its copy (its storage is new).
    pub(crate) fn set_size(&mut self, serial: u64, name: u32, size: u64) {
        if serial != 0 {
            self.sizes.insert(serial, (size, name));
            self.indices.remove(&serial);
            self.storage.remove(&serial);
        }
    }

    /// Records the bytes that the driver has for the buffer `serial`,
    /// after [`Bounds::set_size`].
    pub(crate) fn set_storage(&mut self, serial: u64, storage: u64) {
        if serial != 0 && storage > self.size(serial) {
            self.storage.insert(serial, storage);
        } else {
            self.storage.remove(&serial);
        }
    }

    /// The bytes that the driver has for the buffer `serial`: its size and
    /// the padding.
    pub(crate) fn storage(&self, serial: u64) -> u64 {
        let size = self.size(serial);
        self.storage.get(&serial).copied().unwrap_or(size).max(size)
    }

    /// The size of the buffer `serial`; 0 for a buffer without storage, a
    /// forgotten buffer and no buffer.
    pub(crate) fn size(&self, serial: u64) -> u64 {
        self.sizes.get(&serial).map_or(0, |&(size, _)| size)
    }

    /// The driver's name of the buffer `serial`, if it has storage.
    pub(crate) fn name(&self, serial: u64) -> Option<u32> {
        self.sizes.get(&serial).map(|&(_, name)| name)
    }

    /// Records that a reference of a vertex array object (an attribute's
    /// pointer, or the element array binding) names the buffer `new` and no
    /// longer the buffer `old` (0: no buffer).
    pub(crate) fn moved(&mut self, old: u64, new: u64) {
        if old == new {
            return;
        }
        if new != 0 {
            *self.references.entry(new).or_default() += 1;
        }
        self.released(old, 1);
    }

    /// Records that `count` references to the buffer `serial` are gone.
    /// The layer forgets a deleted buffer without references.
    pub(crate) fn released(&mut self, serial: u64, count: u32) {
        let Entry::Occupied(mut references) = self.references.entry(serial) else {
            return;
        };
        let left = references.get().saturating_sub(count);
        if left > 0 {
            *references.get_mut() = left;
            return;
        }
        references.remove();
        if self.deleted.remove(&serial) {
            self.forget(serial);
        }
    }

    /// Records the deletion of the buffer `serial`, after the references
    /// that the deletion took away were released. The layer forgets the
    /// buffer unless a vertex array object still refers to it.
    pub(crate) fn delete(&mut self, serial: u64) {
        if self.references.contains_key(&serial) {
            self.deleted.insert(serial);
        } else {
            self.forget(serial);
        }
    }

    /// Drops the copy of the buffer `serial`: its contents changed.
    pub(crate) fn written(&mut self, serial: u64) {
        self.indices.remove(&serial);
    }

    /// Forgets the buffer `serial`.
    fn forget(&mut self, serial: u64) {
        self.storage.remove(&serial);
        self.sizes.remove(&serial);
        self.indices.remove(&serial);
    }

    /// The largest index of `range` of the element array buffer `serial`
    /// that is not the restart index of the range (`Ok(None)` if there is none), or
    /// `Err` if the range leaves the buffer or the contents are not known.
    /// `read` gives the contents of the whole buffer (as many bytes as the
    /// size that it gets) when the layer has no copy.
    pub(crate) fn largest_index(
        &mut self,
        serial: u64,
        range: IndexRange,
        read: impl FnOnce(u64) -> Option<Vec<u8>>,
    ) -> Result<Option<u32>, OutOfBounds> {
        let size = self.size(serial);
        let bytes = range.bytes(size).ok_or(OutOfBounds)?;
        let copy = match self.indices.entry(serial) {
            Entry::Occupied(copy) => copy.into_mut(),
            Entry::Vacant(slot) => {
                let data = read(size).ok_or(OutOfBounds)?;
                if data.len() as u64 != size {
                    return Err(OutOfBounds);
                }
                slot.insert(IndexCopy {
                    data,
                    blocks: Default::default(),
                })
            }
        };
        if bytes.end > copy.data.len() {
            return Err(OutOfBounds);
        }
        Ok(copy.largest(bytes, range.kind, range.restart))
    }
}

/// A read that leaves its buffer, or that the layer cannot check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OutOfBounds;

#[cfg(test)]
mod tests {
    use super::{
        BLOCK, Bounds, IndexRange, Layout, OutOfBounds, Reads, element_size, index_size,
        largest_index, restart_index,
    };
    use crate::consts::{
        GL_FLOAT, GL_INT_2_10_10_10_REV, GL_UNSIGNED_BYTE, GL_UNSIGNED_INT, GL_UNSIGNED_SHORT,
    };

    fn layout(element_size: u64, stride: u64, offset: u64, divisor: u32) -> Layout {
        Layout {
            element_size,
            stride,
            offset,
            divisor,
        }
    }

    fn reads(last_vertex: Option<u64>, instances: u64) -> Reads {
        Reads {
            last_vertex,
            instances,
        }
    }

    #[test]
    fn element_and_index_sizes() {
        assert_eq!(element_size(3, GL_FLOAT), Some(12));
        assert_eq!(element_size(4, GL_UNSIGNED_BYTE), Some(4));
        assert_eq!(element_size(4, GL_INT_2_10_10_10_REV), Some(4));
        assert_eq!(element_size(0, GL_FLOAT), None);
        assert_eq!(element_size(5, GL_FLOAT), None);
        assert_eq!(element_size(-1, GL_FLOAT), None);
        assert_eq!(element_size(4, 0x140A), None, "GL_DOUBLE");
        assert_eq!(index_size(GL_UNSIGNED_SHORT), Some(2));
        assert_eq!(index_size(GL_FLOAT), None);
        assert_eq!(restart_index(GL_UNSIGNED_BYTE), 0xFF);
        assert_eq!(restart_index(GL_UNSIGNED_INT), u32::MAX);
    }

    #[test]
    fn the_last_element_must_end_inside_the_buffer() {
        // 3 vec4 of floats in 48 bytes.
        let a = layout(16, 16, 0, 0);
        assert!(a.fits(reads(Some(2), 1), 48));
        assert!(!a.fits(reads(Some(3), 1), 48));
        assert!(!a.fits(reads(Some(2), 1), 47));
        // No vertex: nothing is read, whatever the buffer.
        assert!(a.fits(reads(None, 1), 0));
        // A stride larger than the element: the last element needs only
        // its own bytes.
        let wide = layout(16, 32, 0, 0);
        assert!(wide.fits(reads(Some(1), 1), 48));
        assert!(!wide.fits(reads(Some(2), 1), 79));
        assert!(wide.fits(reads(Some(2), 1), 80));
        // An offset.
        assert!(!layout(16, 16, 40, 0).fits(reads(Some(0), 1), 48));
        assert!(layout(16, 16, 32, 0).fits(reads(Some(0), 1), 48));
    }

    #[test]
    fn a_divisor_counts_instances_not_vertices() {
        // One float per instance in 4 bytes.
        let per_instance = layout(4, 4, 0, 1);
        assert!(per_instance.fits(reads(Some(1000), 1), 4));
        assert!(!per_instance.fits(reads(Some(0), 2), 4));
        let per_two = layout(4, 4, 0, 2);
        assert!(per_two.fits(reads(Some(0), 2), 4));
        assert!(!per_two.fits(reads(Some(0), 3), 4));
        // No instance: nothing is read.
        assert!(per_two.fits(reads(Some(0), 0), 0));
    }

    #[test]
    fn overflow_is_outside_the_bounds() {
        let a = layout(16, u64::from(u32::MAX), u64::MAX - 8, 0);
        assert!(!a.fits(reads(Some(0), 1), u64::MAX));
        let b = layout(16, u64::MAX, 0, 0);
        assert!(!b.fits(reads(Some(2), 1), u64::MAX));
        assert!(!layout(u64::MAX, 1, 1, 0).fits(reads(Some(0), 1), u64::MAX));
    }

    #[test]
    fn largest_indices_skip_the_restart_index() {
        assert_eq!(
            largest_index(&[1, 0xFF, 7], GL_UNSIGNED_BYTE, true),
            Some(7)
        );
        assert_eq!(largest_index(&[0xFF, 0xFF], GL_UNSIGNED_BYTE, true), None);
        assert_eq!(largest_index(&[], GL_UNSIGNED_INT, true), None);
        let shorts: Vec<u8> = [0u16, 1, 2, 0xFFFF, 9]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(largest_index(&shorts, GL_UNSIGNED_SHORT, true), Some(9));
        // The bytes of a short restart index are not a restart index of
        // bytes.
        assert_eq!(
            largest_index(&[0xFE, 0xFF], GL_UNSIGNED_BYTE, true),
            Some(0xFE)
        );
        let ints: Vec<u8> = [u32::MAX, u32::MAX - 1]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(
            largest_index(&ints, GL_UNSIGNED_INT, true),
            Some(u32::MAX - 1)
        );
    }

    fn range(kind: u32, offset: u64, count: u64) -> IndexRange {
        IndexRange {
            kind,
            offset,
            count,
            restart: true,
        }
    }

    /// Without primitive restart (a WebGL 1 context) the maximum of the
    /// type is a vertex: the largest index counts it, in a scan and in the
    /// block maxima, and the maxima of the two modes do not mix.
    #[test]
    fn largest_indices_count_the_maximum_without_primitive_restart() {
        assert_eq!(
            largest_index(&[1, 0xFF, 7], GL_UNSIGNED_BYTE, false),
            Some(0xFF)
        );
        let ints: Vec<u8> = [3, u32::MAX].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(largest_index(&ints, GL_UNSIGNED_INT, false), Some(u32::MAX));
        // Three blocks of shorts; the maximum of the type is in the second.
        let mut values = vec![5u16; 3 * BLOCK];
        values[BLOCK + 9] = 0xFFFF;
        let data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut bounds = Bounds::default();
        bounds.set_size(1, 10, data.len() as u64);
        let all = range(GL_UNSIGNED_SHORT, 0, 3 * BLOCK as u64);
        let off = IndexRange {
            restart: false,
            ..all
        };
        for _ in 0..2 {
            assert_eq!(
                bounds.largest_index(1, off, |_| Some(data.clone())),
                Ok(Some(0xFFFF))
            );
            assert_eq!(
                bounds.largest_index(1, all, |_| Some(data.clone())),
                Ok(Some(5))
            );
        }
    }

    #[test]
    fn index_ranges_stay_inside_the_buffer() {
        assert_eq!(range(GL_UNSIGNED_SHORT, 2, 3).bytes(8), Some(2..8));
        assert_eq!(range(GL_UNSIGNED_SHORT, 2, 4).bytes(8), None);
        assert_eq!(range(GL_UNSIGNED_INT, 0, u64::MAX).bytes(u64::MAX), None);
        assert_eq!(range(GL_UNSIGNED_BYTE, u64::MAX, 1).bytes(u64::MAX), None);
        assert_eq!(range(GL_FLOAT, 0, 1).bytes(8), None);
        assert_eq!(range(GL_UNSIGNED_BYTE, 8, 0).bytes(8), Some(8..8));
    }

    #[test]
    fn the_copy_is_read_once_and_dropped_on_a_write() {
        let mut bounds = Bounds::default();
        let data: Vec<u8> = [0u16, 1, 2, 0xFFFF, 9, 3]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        bounds.set_size(7, 70, data.len() as u64);
        let reads = std::cell::Cell::new(0);
        let largest = |bounds: &mut Bounds, offset, count| {
            bounds.largest_index(7, range(GL_UNSIGNED_SHORT, offset, count), |size| {
                reads.set(reads.get() + 1);
                assert_eq!(size, 12);
                Some(data.clone())
            })
        };
        assert_eq!(largest(&mut bounds, 0, 3), Ok(Some(2)));
        assert_eq!(largest(&mut bounds, 6, 1), Ok(None));
        assert_eq!(largest(&mut bounds, 6, 2), Ok(Some(9)));
        assert_eq!(largest(&mut bounds, 0, 3), Ok(Some(2)));
        assert_eq!(largest(&mut bounds, 0, 7), Err(OutOfBounds));
        assert_eq!(reads.get(), 1);
        bounds.written(7);
        assert_eq!(largest(&mut bounds, 0, 6), Ok(Some(9)));
        assert_eq!(reads.get(), 2);
        // Many ranges: the copy is still read once.
        for offset in 0..6 {
            for count in 0..2 {
                assert!(largest(&mut bounds, offset * 2, count).is_ok());
            }
        }
        assert_eq!(largest(&mut bounds, 0, 6), Ok(Some(9)));
        assert_eq!(reads.get(), 2);
    }

    /// The largest index of every kind of range equals a plain scan: ranges
    /// inside one block, across blocks, with whole blocks, at an offset
    /// between two indices, and blocks of restart indices only.
    #[test]
    fn the_block_maxima_give_the_largest_index_of_a_plain_scan() {
        let count = 3 * BLOCK + 100;
        let mut state = 12_345u32;
        let mut values: Vec<u16> = (0..count)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 16) as u16 % 60_000
            })
            .collect();
        // The second block has restart indices only.
        values[BLOCK..2 * BLOCK].fill(0xFFFF);
        let data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        for kind in [GL_UNSIGNED_BYTE, GL_UNSIGNED_SHORT, GL_UNSIGNED_INT] {
            let size = index_size(kind).unwrap();
            let mut bounds = Bounds::default();
            bounds.set_size(1, 10, data.len() as u64);
            let total = data.len() as u64 / size;
            let block = BLOCK as u64;
            let ranges = [
                (0, total),
                (0, 1),
                (5, block),
                (block - 1, 2),
                (block, block),
                (block, block + 1),
                (block - 1, block + 2),
                (1, total - 1),
                (block + 7, total.saturating_sub(block + 7)),
                (total - 1, 1),
                (total, 0),
            ];
            for (first, count) in ranges.into_iter().filter(|&(f, c)| f + c <= total) {
                // Offset 0 and an offset between two indices.
                for shift in [0, 1] {
                    let offset = first * size + shift;
                    let range = range(kind, offset, count - shift.min(count));
                    let Some(bytes) = range.bytes(data.len() as u64) else {
                        continue;
                    };
                    assert_eq!(
                        bounds.largest_index(1, range, |_| Some(data.clone())),
                        Ok(largest_index(&data[bytes], kind, true)),
                        "{range:?}"
                    );
                }
            }
        }
        // A block of restart indices only has no largest index.
        let mut bounds = Bounds::default();
        bounds.set_size(1, 10, data.len() as u64);
        let restart = range(GL_UNSIGNED_SHORT, 2 * BLOCK as u64, BLOCK as u64);
        assert_eq!(
            bounds.largest_index(1, restart, |_| Some(data.clone())),
            Ok(None)
        );
    }

    /// A draw of a long range scans at most the two blocks at its ends:
    /// 1,000 draws of a million indices each take the time of a few scans.
    #[test]
    fn a_range_costs_its_ends_only() {
        let data = vec![1u8; 4 << 20];
        let mut bounds = Bounds::default();
        bounds.set_size(1, 10, data.len() as u64);
        let start = std::time::Instant::now();
        for draw in 0..1000u64 {
            let range = range(GL_UNSIGNED_INT, draw * 4, 1_000_000);
            let largest = bounds.largest_index(1, range, |_| Some(data.clone()));
            assert_eq!(largest, Ok(Some(0x0101_0101)));
        }
        // A plain scan of each range is 4 GB of indices.
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn unknown_contents_and_deleted_buffers_are_outside_the_bounds() {
        let mut bounds = Bounds::default();
        let one = range(GL_UNSIGNED_BYTE, 0, 1);
        // No storage.
        assert_eq!(
            bounds.largest_index(1, one, |_| Some(vec![0])),
            Err(OutOfBounds)
        );
        bounds.set_size(1, 10, 4);
        assert_eq!(bounds.name(1), Some(10));
        // The driver gave nothing, or another length.
        assert_eq!(bounds.largest_index(1, one, |_| None), Err(OutOfBounds));
        assert_eq!(
            bounds.largest_index(1, one, |_| Some(vec![0; 3])),
            Err(OutOfBounds)
        );
        assert_eq!(
            bounds.largest_index(1, one, |_| Some(vec![5; 4])),
            Ok(Some(5))
        );
        // New storage drops the copy and the size.
        bounds.set_size(1, 10, 2);
        assert_eq!(bounds.size(1), 2);
        assert_eq!(
            bounds.largest_index(1, one, |_| Some(vec![6; 2])),
            Ok(Some(6))
        );
        // Deleted, but two references of vertex array objects still read
        // it.
        bounds.moved(0, 1);
        bounds.moved(0, 1);
        bounds.delete(1);
        assert_eq!(bounds.size(1), 2);
        assert_eq!(
            bounds.largest_index(1, one, |_| Some(vec![0; 2])),
            Ok(Some(6))
        );
        bounds.released(1, 1);
        assert_eq!(bounds.size(1), 2);
        // The last reference moves to another buffer.
        bounds.set_size(2, 20, 8);
        bounds.moved(1, 2);
        assert_eq!(bounds.size(1), 0);
        assert_eq!(bounds.name(1), None);
        // A buffer without references is forgotten at its deletion; a live
        // buffer stays when its references go.
        bounds.released(2, 1);
        assert_eq!(bounds.size(2), 8);
        bounds.delete(2);
        assert_eq!(bounds.size(2), 0);
        assert_eq!(
            bounds.largest_index(1, one, |_| Some(vec![0; 2])),
            Err(OutOfBounds)
        );
        // No buffer.
        bounds.set_size(0, 0, 100);
        assert_eq!(bounds.size(0), 0);
        bounds.moved(0, 0);
        bounds.released(0, 3);
        bounds.delete(0);
        assert!(bounds.references.is_empty() && bounds.deleted.is_empty());
    }

    /// 20,000 buffers, each read by a vertex array object of its own, are
    /// deleted, then the vertex array objects: each step costs the same,
    /// whatever the number of buffers and vertex array objects (a search
    /// through them for each deletion took minutes here).
    #[test]
    fn deletions_cost_the_same_with_many_buffers_and_arrays() {
        const COUNT: u64 = 20_000;
        let mut bounds = Bounds::default();
        let start = std::time::Instant::now();
        for serial in 1..=COUNT {
            bounds.set_size(serial, serial as u32, 16);
            // An attribute's pointer and the element array binding.
            bounds.moved(0, serial);
            bounds.moved(0, serial);
        }
        for serial in 1..=COUNT {
            bounds.delete(serial);
        }
        assert_eq!(bounds.deleted.len() as u64, COUNT);
        assert_eq!(bounds.size(COUNT), 16);
        for serial in 1..=COUNT {
            bounds.released(serial, 1);
            bounds.released(serial, 1);
        }
        assert!(bounds.sizes.is_empty() && bounds.references.is_empty());
        assert!(bounds.deleted.is_empty());
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
    }
}
