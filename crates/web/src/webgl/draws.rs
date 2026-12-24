//! The draws (`drawArrays`, `drawElements`, and of M23 step 5b1
//! `drawArraysInstanced`, `drawElementsInstanced`, `drawRangeElements`)
//! with the checks of WebGL 1 §6.6 to §6.8 and §6.11, WebGL 2 §5.14.11 and
//! §6, and OpenGL ES 3.0.6 §2.9.3: the program in use (linked, and not
//! rejected by the driver, ADR 0060 section 3; checked first, as Chromium
//! does), the arguments, the draw framebuffer's completeness, the stencil
//! state of the two faces, the enabled attributes and their buffers, the
//! attribute types, the samplers (a feedback loop with the draw
//! framebuffer, a texture of another value class, two sampler types on one
//! unit), and the index range of ADR 0060 section 7 against the copy of the
//! element array buffer. A draw of no instances checks no index range
//! (Chromium, measured: probe case `instanced-calls`); `drawRangeElements`
//! checks the indices against the buffer, not against its range, which
//! Chromium does not check either.
//!
//! The vertex ranges are not checked on Linux: the GPU process's contexts
//! have robust buffer access, and Chromium gives no error for them (ADR
//! 0060 section 7, probe case `buffers-and-ranges`). On macOS
//! `array_bounds.rs` checks them at the call (`INVALID_OPERATION`, as
//! Chromium does there), and the GPU process checks every draw again (ADR
//! 0179 section 5).

use std::rc::Rc;

use swb_glsl::Program;
use swb_gpu_ipc::{Capability, Command, DrawMode, ErrorCode, IndexType};

use super::array_bounds::Reads;
use super::context::Context;
use super::limits::{MAX_DRAW_BUFFERS, MAX_ELEMENT_INDEX};
use super::textures::target_index;
use super::uniforms::ValueClass;

/// The bytes of an index type.
fn index_size(kind: IndexType) -> u64 {
    match kind {
        IndexType::UnsignedByte => 1,
        IndexType::UnsignedShort => 2,
        IndexType::UnsignedInt => 4,
    }
}

/// The indices in a block of the block maxima.
const BLOCK: usize = 4096;

/// The largest index of each block of [`BLOCK`] indices of an element array
/// buffer, per index type, for the index checks of ADR 0060 section 7. A
/// type's maxima are built on the first draw that needs them, and a write
/// to the buffer clears them. A range costs the blocks that it covers
/// fully and a scan of the two partial ends.
#[derive(Debug, Default)]
pub(super) struct IndexBlocks {
    /// By index type (byte, short, int); the largest index of a block that
    /// is not the restart index, `None` if all are.
    by_type: [Option<Vec<Option<u32>>>; 3],
}

impl IndexBlocks {
    /// Forgets the maxima (the buffer's data changed).
    pub(super) fn clear(&mut self) {
        self.by_type = [None, None, None];
    }
}

/// The index type of an indexed draw, and whether its maximum is the
/// primitive restart index (WebGL 2) or a vertex (WebGL 1, which has no
/// primitive restart).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Indices {
    kind: IndexType,
    restart: bool,
}

/// The largest index of `bytes` (indices of `kind`) that is not the
/// restart index.
fn scan_max(bytes: &[u8], Indices { kind, restart }: Indices) -> Option<u32> {
    match kind {
        IndexType::UnsignedByte => bytes
            .iter()
            .map(|&b| u32::from(b))
            .filter(|&v| !restart || v != 0xFF)
            .max(),
        IndexType::UnsignedShort => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u32::from(u16::from_le_bytes(*c)))
            .filter(|&v| !restart || v != 0xFFFF)
            .max(),
        IndexType::UnsignedInt => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .filter(|&v| !restart || v != u32::MAX)
            .max(),
    }
}

/// The type's slot in [`IndexBlocks::by_type`].
fn type_slot(kind: IndexType) -> usize {
    match kind {
        IndexType::UnsignedByte => 0,
        IndexType::UnsignedShort => 1,
        IndexType::UnsignedInt => 2,
    }
}

/// The largest index of `count` indices of `kind` at `offset` of `data`
/// that is not the primitive restart index (WebGL 2 §6.18: always on, the
/// maximum of the type; `None` if all are), or `Err` if they run past the
/// end. `offset` is a multiple of the index size. The block maxima of a
/// buffer are those of one context, so of one value of `kind.restart`.
fn largest_index(
    data: &[u8],
    blocks: &mut IndexBlocks,
    kind: Indices,
    offset: u64,
    count: u64,
) -> Result<Option<u32>, PastTheEnd> {
    let Indices { kind: ty, .. } = kind;
    let size = index_size(ty);
    let range = count
        .checked_mul(size)
        .and_then(|n| offset.checked_add(n))
        .and_then(|end| Some(usize::try_from(offset).ok()?..usize::try_from(end).ok()?));
    let range = range.filter(|r| r.end <= data.len()).ok_or(PastTheEnd)?;
    // The range in indices (`size` is 1, 2 or 4).
    let size = usize::try_from(size).unwrap_or(1);
    let (first, end) = (range.start / size, range.end / size);
    let bytes = |a: usize, b: usize| &data[a * size..b * size];
    let head = first.next_multiple_of(BLOCK);
    let tail = end - end % BLOCK;
    if head >= tail {
        return Ok(scan_max(bytes(first, end), kind));
    }
    let maxima = blocks.by_type[type_slot(ty)].get_or_insert_with(|| {
        let all = bytes(0, data.len() / size);
        all.chunks_exact(BLOCK * size)
            .map(|chunk| scan_max(chunk, kind))
            .collect()
    });
    let middle = maxima
        .get(head / BLOCK..tail / BLOCK)
        .unwrap_or_default()
        .iter()
        .flatten()
        .copied()
        .max();
    Ok([
        scan_max(bytes(first, head), kind),
        middle,
        scan_max(bytes(tail, end), kind),
    ]
    .into_iter()
    .flatten()
    .max())
}

/// Indices that run past the end of the element array buffer (or that no
/// draw takes: above `MAX_ELEMENT_INDEX`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PastTheEnd;

/// The arguments of an indexed draw: `drawElements`, and for
/// `drawElementsInstanced` and `drawRangeElements` the checks that come
/// first (Chromium, measured: their counts and range are checked before the
/// mode).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Elements {
    pub(crate) mode: u32,
    pub(crate) count: i32,
    pub(crate) kind: u32,
    pub(crate) offset: i64,
    /// `drawElementsInstanced`.
    pub(crate) instances: Option<i32>,
    /// `drawRangeElements`: `start` and `end`.
    pub(crate) range: Option<(u32, u32)>,
}

impl Context {
    /// `drawArrays`.
    pub(crate) fn draw_arrays(&mut self, mode: u32, first: i32, count: i32) {
        self.draw_arrays_instanced(mode, first, count, None);
    }

    /// `drawArraysInstanced` (`instances`; `drawArrays` without): a
    /// negative value before the mode for the instanced form (Chromium,
    /// measured).
    pub(crate) fn draw_arrays_instanced(
        &mut self,
        mode: u32,
        first: i32,
        count: i32,
        instances: Option<i32>,
    ) {
        if !self.live() {
            return;
        }
        let Some(program) = self.draw_program() else {
            return;
        };
        let negative = first < 0 || count < 0 || instances.is_some_and(|n| n < 0);
        if instances.is_some() && negative {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let Some(mode) = DrawMode::from_gl(mode) else {
            self.error(self.bad_mode_error(negative));
            return;
        };
        if negative {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let (id, link) = (program.0, Rc::clone(&program.1));
        let no_vertices = instances.is_some() && self.webgl1_instances_lack_vertices(&link);
        if !self.draw_state(program) {
            return;
        }
        if no_vertices {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        if instances == Some(0) {
            return;
        }
        let (first, count) = (first.cast_unsigned(), count.cast_unsigned());
        let copies = instances.map_or(1, i32::cast_unsigned);
        let reads = Reads {
            last_vertex: (u64::from(first) + u64::from(count)).checked_sub(1),
            instances: u64::from(copies),
        };
        if count > 0 && self.arrays_are_too_small(&link, reads) {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        // Transform feedback last: a draw that passes counts its vertices.
        if !self.feedback_draw(mode.gl(), count, copies, false) || count == 0 {
            return;
        }
        let hidden = self.webgl1_hide_textures(id);
        self.record(&match instances {
            None => Command::DrawArrays { mode, first, count },
            Some(n) => Command::DrawArraysInstanced {
                mode,
                first,
                count,
                instances: n.cast_unsigned(),
            },
        });
        self.webgl1_show_textures(&hidden);
    }

    /// `drawElements`: the index range against the copy of the element
    /// array buffer (ADR 0060 section 7).
    pub(crate) fn draw_elements(&mut self, mode: u32, count: i32, kind: u32, offset: i64) {
        self.draw_indexed(Elements {
            mode,
            count,
            kind,
            offset,
            instances: None,
            range: None,
        });
    }

    /// `drawElements`, `drawElementsInstanced` and `drawRangeElements`.
    pub(crate) fn draw_indexed(&mut self, draw: Elements) {
        if !self.live() {
            return;
        }
        let Some(program) = self.draw_program() else {
            return;
        };
        let early = draw.range.is_some_and(|(start, end)| start > end)
            || ((draw.instances.is_some() || draw.range.is_some())
                && (draw.count < 0 || draw.instances.is_some_and(|n| n < 0)));
        if early {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let Some(mode) = DrawMode::from_gl(draw.mode) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        if draw.count < 0 {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let Some(kind) = IndexType::from_gl(draw.kind) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let Ok(offset) = u64::try_from(draw.offset) else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        if !offset.is_multiple_of(index_size(kind)) {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let Some(buffer) = self.shadow.vertex.current().element_buffer else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let (id, link) = (program.0, Rc::clone(&program.1));
        let no_vertices = draw.instances.is_some() && self.webgl1_instances_lack_vertices(&link);
        if !self.draw_state(program) {
            return;
        }
        if no_vertices {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        // Transform feedback takes no draw with indices; without a
        // capture nothing is counted.
        if draw.instances == Some(0) || !self.feedback_draw(mode.gl(), 0, 0, true) {
            return;
        }
        let count = u64::from(draw.count.cast_unsigned());
        if count == 0 {
            return;
        }
        let too_small = match self.largest_checked_index(buffer, kind, offset, count) {
            Ok(largest) => self.arrays_are_too_small(
                &link,
                Reads {
                    last_vertex: largest.map(u64::from),
                    instances: draw.instances.map_or(1, |n| u64::from(n.cast_unsigned())),
                },
            ),
            Err(PastTheEnd) => true,
        };
        if too_small {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let (Ok(count), Ok(offset)) = (u32::try_from(count), u32::try_from(offset)) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let hidden = self.webgl1_hide_textures(id);
        self.record(&match draw.instances {
            None => Command::DrawElements {
                mode,
                count,
                kind,
                offset,
            },
            Some(n) => Command::DrawElementsInstanced {
                mode,
                count,
                kind,
                offset,
                instances: n.cast_unsigned(),
            },
        });
        self.webgl1_show_textures(&hidden);
    }

    /// The error of a draw whose mode is no draw mode: `INVALID_ENUM`.
    /// While a capture of transform feedback runs, every mode but the
    /// capture's is `INVALID_OPERATION`, also this one, and a negative
    /// count comes before that (Chrome, measured: probe case `tf-3`).
    fn bad_mode_error(&self, negative: bool) -> ErrorCode {
        match (self.shadow.feedback.capturing(), negative) {
            (false, _) => ErrorCode::InvalidEnum,
            (true, true) => ErrorCode::InvalidValue,
            (true, false) => ErrorCode::InvalidOperation,
        }
    }

    /// The largest index of the range that is a vertex (`None`: the range
    /// has restart indices only), by the block maxima of the buffer; `Err`
    /// if the indices do not lie in the buffer or one is above
    /// `MAX_ELEMENT_INDEX` (WebGL 1 §6.7, WebGL 2 §6.6).
    fn largest_checked_index(
        &mut self,
        buffer: u32,
        kind: IndexType,
        offset: u64,
        count: u64,
    ) -> Result<Option<u32>, PastTheEnd> {
        let state = self.shadow.buffers.get_mut(&buffer).ok_or(PastTheEnd)?;
        let copies = self.shared.copies.borrow();
        let data = copies.get(&buffer).map_or(&[][..], Vec::as_slice);
        let kind = Indices {
            kind,
            restart: self.version == super::webgl1::Version::WebGl2,
        };
        let largest = largest_index(data, &mut state.index_blocks, kind, offset, count)?;
        let max = u64::try_from(self.limits.int(MAX_ELEMENT_INDEX)).unwrap_or(0);
        if largest.is_some_and(|v| u64::from(v) > max) {
            return Err(PastTheEnd);
        }
        Ok(largest)
    }

    /// The program in use, linked and not rejected by the driver; else
    /// `INVALID_OPERATION`. Chromium checks it before the arguments
    /// (measured: probe case `draw-calls`, a bad mode without a program).
    fn draw_program(&mut self) -> Option<(u32, Rc<Program>)> {
        let program = self.shadow.programs.current.and_then(|id| {
            self.shadow
                .programs
                .programs
                .get(&id)
                .and_then(|p| p.linked_program().cloned())
                .map(|l| (id, l))
        });
        if program.is_none() {
            self.error(ErrorCode::InvalidOperation);
        }
        program
    }

    /// The checks of the state that every draw makes after its arguments,
    /// with their errors: the framebuffer, the attributes, the samplers.
    fn draw_state(&mut self, (id, link): (u32, Rc<Program>)) -> bool {
        if self.float_blend_missing() {
            self.error(ErrorCode::InvalidOperation);
            return false;
        }
        if !self.draw_framebuffer_complete() {
            self.error(ErrorCode::InvalidFramebufferOperation);
            return false;
        }
        // An enabled attribute without a buffer (WebGL 1 §6.6, WebGL 2
        // §5.14.10); the attribute types (WebGL 2 §5 "VertexAttrib function
        // must match shader attribute type"); the fragment outputs against
        // the color buffers (M23 step 5b3).
        let attributes_ok = self
            .shadow
            .vertex
            .current()
            .attribs
            .iter()
            .all(|a| !a.enabled || a.buffer.is_some())
            && self.attribute_types_match(&link)
            && self.outputs_match(&link)
            && self.uniform_blocks_backed(id, &link);
        if !self.stencil_consistent() || !attributes_ok || !self.samplers_ok(id) {
            self.error(ErrorCode::InvalidOperation);
            return false;
        }
        true
    }

    /// The fragment outputs of `link` against the color buffers of the
    /// draw framebuffer (WebGL 2 §5 "Fragment shader output types must
    /// match the color buffer"; Chromium, measured: probe case
    /// `output-types`): each draw buffer that has an image needs an active
    /// output at its location of the same class (float, signed or unsigned
    /// integer) as the image; a draw buffer that is `NONE` or has no image
    /// is not checked, and nothing is while rasterizer discard is on or
    /// the color mask is all false.
    fn outputs_match(&self, link: &Program) -> bool {
        if self.capability_on(Capability::RasterizerDiscard) || self.shadow.fixed.color_masked() {
            return true;
        }
        let draw_buffers = self.limits.count(MAX_DRAW_BUFFERS) as usize;
        (0..draw_buffers).all(|i| {
            let Some(image) = self.draw_buffer_image(i) else {
                return true;
            };
            let location = i as u32;
            link.outputs
                .iter()
                .find(|o| (o.location..o.location + o.size.unwrap_or(1)).contains(&location))
                .is_some_and(|o| output_class(o.ty) == image.info.class)
        })
    }

    /// The samplers of the program `id` (WebGL 2 §5 "A sampler type must
    /// match the internal texture format", WebGL 1 §6 "Feedback Loops
    /// Between Textures and the Framebuffer", OpenGL ES 3.0.6 §2.12.10 and
    /// §4.4.3; Chromium's answers of probe case `sampler-draws`): no two
    /// types on one unit; the texture's base image of the sampler's class
    /// (depth reads as float); a shadow sampler needs a depth texture that
    /// compares (`TEXTURE_COMPARE_MODE` of the unit's sampler object if one
    /// is bound, else of the texture), and another sampler a texture that
    /// does not; no sampled level attached to the draw framebuffer.
    /// Texture completeness does not matter for the class and the
    /// comparison (measured: an incomplete texture is checked as a
    /// complete one); a unit without a texture or a texture without a base
    /// image passes. A texture that is not complete for its filter is in
    /// no feedback loop: the draw reads none of its images (measured in
    /// both versions: probe case `fbo-rules`).
    fn samplers_ok(&self, id: u32) -> bool {
        if !self.samplers_agree(id) {
            return false;
        }
        let attached = self.draw_attachments();
        for (unit, sampler) in self.sampler_units(id) {
            let Some(texture) = self
                .shadow
                .textures
                .units
                .get(unit as usize)
                .and_then(|u| u[target_index(sampler.target)])
            else {
                continue;
            };
            let Some(state) = self.shadow.textures.textures.get(&texture) else {
                continue;
            };
            let Some(base) = state.base() else {
                continue;
            };
            let info = base.format.info();
            let params = self.sampling(unit, &state.params);
            let compares = info.depth && params.compares();
            if info.class != sampler.class || compares != sampler.shadow {
                return false;
            }
            let (first, last) = state.sampled_levels(params.min_filter());
            let read = state.complete(params.min_filter()) && !self.webgl1_samples_black(state);
            if read
                && attached
                    .iter()
                    .any(|a| a.texture() == Some(texture) && (first..=last).contains(&a.level()))
            {
                return false;
            }
        }
        true
    }
}

/// The class of the values of a fragment output of GL type `ty`.
fn output_class(ty: u32) -> ValueClass {
    match ty {
        0x1404 | 0x8B53..=0x8B55 => ValueClass::Int, // INT, INT_VEC2 to 4
        0x1405 | 0x8DC6..=0x8DC8 => ValueClass::Uint, // UNSIGNED_INT, _VEC2 to 4
        _ => ValueClass::Float,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn largest(
        data: &[u8],
        kind: IndexType,
        offset: u64,
        count: u64,
    ) -> Result<Option<u32>, PastTheEnd> {
        let kind = Indices {
            kind,
            restart: true,
        };
        largest_index(data, &mut IndexBlocks::default(), kind, offset, count)
    }

    /// A WebGL 1 context has no primitive restart: the maximum of the type
    /// is a vertex.
    #[test]
    fn largest_indices_count_the_maximum_without_primitive_restart() {
        let data: Vec<u8> = [0u16, 65535, 9]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let short = Indices {
            kind: IndexType::UnsignedShort,
            restart: false,
        };
        let mut blocks = IndexBlocks::default();
        assert_eq!(
            largest_index(&data, &mut blocks, short, 0, 3),
            Ok(Some(65535))
        );
        assert_eq!(largest_index(&data, &mut blocks, short, 4, 1), Ok(Some(9)));
        let byte = Indices {
            kind: IndexType::UnsignedByte,
            restart: false,
        };
        assert_eq!(
            largest_index(&[7, 255], &mut blocks, byte, 0, 2),
            Ok(Some(255))
        );
    }

    #[test]
    fn largest_indices_skip_the_restart_index() {
        let data: Vec<u8> = [0u16, 1, 2, 65535, 9]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let short = IndexType::UnsignedShort;
        assert_eq!(largest(&data, short, 0, 3), Ok(Some(2)));
        assert_eq!(largest(&data, short, 4, 3), Ok(Some(9)));
        assert_eq!(largest(&data, short, 6, 1), Ok(None));
        assert_eq!(largest(&data, short, 6, 3), Err(PastTheEnd));
        assert_eq!(largest(&data, short, 0, u64::MAX), Err(PastTheEnd));
        assert_eq!(
            largest(&[7, 255], IndexType::UnsignedByte, 0, 2),
            Ok(Some(7))
        );
    }

    /// Many distinct ranges of a large buffer give the answers of a plain
    /// scan, for the three types (the block maxima, the partial ends).
    #[test]
    fn block_maxima_agree_with_a_scan() {
        let n = BLOCK * 7 + 123;
        let value = |i: usize| ((i * 2_654_435_761) % 100_003) as u32;
        let types = [
            IndexType::UnsignedByte,
            IndexType::UnsignedShort,
            IndexType::UnsignedInt,
        ];
        let modes = [true, false];
        for (ty, restart) in types.into_iter().flat_map(|t| modes.map(|m| (t, m))) {
            let kind = Indices { kind: ty, restart };
            let size = index_size(ty) as usize;
            let mut data = Vec::new();
            for i in 0..n {
                let v = if i % 5000 == 77 { u32::MAX } else { value(i) };
                data.extend_from_slice(&v.to_le_bytes()[..size]);
            }
            let mut blocks = IndexBlocks::default();
            for k in 0..300usize {
                let first = (k * 977) % n;
                let count = ((k * 3911) % (n - first)) + 1;
                let got = largest_index(
                    &data,
                    &mut blocks,
                    kind,
                    (first * size) as u64,
                    count as u64,
                );
                let want = scan_max(&data[first * size..(first + count) * size], kind);
                assert_eq!(got, Ok(want), "{kind:?} {first} {count}");
            }
            let all = largest_index(&data, &mut blocks, kind, 0, n as u64);
            assert_eq!(all, Ok(scan_max(&data, kind)));
            assert_eq!(
                largest_index(&data, &mut blocks, kind, 0, n as u64 + 1),
                Err(PastTheEnd)
            );
        }
    }
}
