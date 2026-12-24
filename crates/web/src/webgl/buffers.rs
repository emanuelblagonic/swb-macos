//! The buffer ranges of M23 step 5b1 (OpenGL ES 3.0.6 §2.10.2 and
//! §2.10.5, WebGL 2 §5.14.5 and §6.1): `bufferSubData`,
//! `copyBufferSubData`, `getBufferSubData` (a sync point: the bytes come
//! through the read area, ADR 0060 section 3), and the upload of data over
//! the transfer area (64 MiB) in parts (ADR 0060 section 2). The copies of
//! the element array buffers follow every write (ADR 0060 section 7).
//!
//! The order of the checks is Chromium's (measured: probe case
//! `buffer-sub-calls` of `tools/probes/webgl-design.json`); it differs
//! between the three calls.

use swb_gpu_ipc::{BufferTarget, Command, Data, ErrorCode, INLINE_DATA_MAX, upload_parts};

use super::context::{BufferKind, Context};

/// The bytes of a `bufferSubData` call.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SubData<'a> {
    /// The bytes (a range of the source).
    Bytes(&'a [u8]),
    /// A `srcOffset` or `length` past the end of the view (`INVALID_VALUE`).
    OutOfRange,
}

/// Where `getBufferSubData` writes: the bytes of the destination view from
/// `dstOffset` for `length` elements, or past its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadInto {
    /// The number of bytes to read.
    Bytes(usize),
    /// `dstOffset` or `length` past the end of the view (`INVALID_VALUE`).
    OutOfRange,
}

/// `offset + len` within `size`.
fn fits(offset: u64, len: u64, size: u64) -> bool {
    offset.checked_add(len).is_some_and(|end| end <= size)
}

impl Context {
    /// Records `bytes` at `offset` of the buffer bound to `target`: inline,
    /// through the transfer area, or in parts of at most 64 MiB, each a
    /// record of its own (the sink waits for the GPU process when the area
    /// is full). False if a part could not be sent: the context is lost
    /// then (its state, the accounting and the copies are dropped), and the
    /// caller changes nothing as if the data had gone.
    pub(super) fn upload(&mut self, target: BufferTarget, offset: u64, bytes: &[u8]) -> bool {
        for (start, len) in upload_parts(bytes.len() as u64) {
            let Some(part) = usize::try_from(start)
                .ok()
                .zip(usize::try_from(len).ok())
                .and_then(|(s, n)| bytes.get(s..s + n))
            else {
                log::warn!("WebGL: an upload part is out of range: the context is lost");
                self.page.lose_restorable(&self.shared);
                self.live();
                return false;
            };
            let data = if part.len() <= INLINE_DATA_MAX {
                Data::Inline(part)
            } else {
                match self.data(part) {
                    Some(data) => data,
                    None => return false,
                }
            };
            self.record(&Command::BufferSubData {
                target,
                offset: offset + start,
                data,
            });
            if self.shared.lost.get() {
                return false;
            }
        }
        true
    }

    /// Writes `bytes` at `offset` into the copy of the element array buffer
    /// `id` (if it is one) and forgets its block maxima.
    fn patch_copy(&mut self, id: u32, offset: u64, bytes: &[u8]) {
        let Some(state) = self.shadow.buffers.get_mut(&id) else {
            return;
        };
        if state.kind != BufferKind::ElementArray {
            return;
        }
        state.index_blocks.clear();
        let mut copies = self.shared.copies.borrow_mut();
        let Some(copy) = copies.get_mut(&id) else {
            return;
        };
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        if let Some(slot) = copy.get_mut(start..start.saturating_add(bytes.len())) {
            slot.copy_from_slice(bytes);
        }
    }

    /// `bufferSubData`, all overloads: the target (`INVALID_ENUM`), a bound
    /// buffer (`INVALID_OPERATION`), the offset's sign, the range and the
    /// view's range (`INVALID_VALUE`).
    pub(crate) fn buffer_sub_data(&mut self, target: u32, offset: i64, input: SubData<'_>) {
        if !self.live() {
            return;
        }
        let target_kind = Self::buffer_target(target);
        if target_kind == Err(false) {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let (Some(id), Ok(kind)) = (self.bound(target_kind), target_kind) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        if !self.feedback_allows(id) {
            return;
        }
        let size = self.shadow.buffers.get(&id).map_or(0, |s| s.size);
        let Ok(offset) = u64::try_from(offset) else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        let SubData::Bytes(bytes) = input else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        if !fits(offset, bytes.len() as u64, size) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        if bytes.is_empty() {
            return;
        }
        if self.upload(kind, offset, bytes) {
            self.patch_copy(id, offset, bytes);
        }
    }

    /// `copyBufferSubData`: the targets (`INVALID_ENUM`), a negative value
    /// (`INVALID_VALUE`), the bound buffers (`INVALID_OPERATION`), the
    /// ranges and an overlap within one buffer (`INVALID_VALUE`), buffers
    /// of different WebGL types (`INVALID_OPERATION`, WebGL 2 §6.1).
    pub(crate) fn copy_buffer_sub_data(
        &mut self,
        targets: [u32; 2],
        read_offset: i64,
        write_offset: i64,
        size: i64,
    ) {
        if !self.live() {
            return;
        }
        let read_kind = Self::buffer_target(targets[0]);
        let write_kind = Self::buffer_target(targets[1]);
        if read_kind == Err(false) || write_kind == Err(false) {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let (Ok(r), Ok(w), Ok(n)) = (
            u64::try_from(read_offset),
            u64::try_from(write_offset),
            u64::try_from(size),
        ) else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        let (Some(source), Some(destination), Ok(read), Ok(write)) = (
            self.bound(read_kind),
            self.bound(write_kind),
            read_kind,
            write_kind,
        ) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        if !self.feedback_allows(source) || !self.feedback_allows(destination) {
            return;
        }
        let facts = |id: u32| {
            self.shadow
                .buffers
                .get(&id)
                .map_or((0, BufferKind::Undefined), |s| (s.size, s.kind))
        };
        let ((source_size, source_kind), (destination_size, destination_kind)) =
            (facts(source), facts(destination));
        let overlap = source == destination && r.max(w) < r.min(w).saturating_add(n);
        if !fits(r, n, source_size) || !fits(w, n, destination_size) || overlap {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        if source_kind != destination_kind {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        if n == 0 {
            return;
        }
        self.record(&Command::CopyBufferSubData {
            read,
            write,
            read_offset: r,
            write_offset: w,
            size: n,
        });
        if destination_kind == BufferKind::ElementArray && !self.shared.lost.get() {
            let bytes = self.shared.copies.borrow().get(&source).and_then(|c| {
                let start = usize::try_from(r).ok()?;
                c.get(start..start.checked_add(usize::try_from(n).ok()?)?)
                    .map(<[u8]>::to_vec)
            });
            if let Some(bytes) = bytes {
                self.patch_copy(destination, w, &bytes);
            }
        }
    }

    /// `getBufferSubData`: the target (`INVALID_ENUM`), a negative source
    /// offset (`INVALID_VALUE`), a bound buffer (`INVALID_OPERATION`), the
    /// destination's range (`INVALID_VALUE`); nothing more for 0 bytes;
    /// then the source range (`INVALID_VALUE`). The bytes, or `None` (an
    /// error, nothing to read, or a read that failed: the destination
    /// stays as it was).
    pub(crate) fn get_buffer_sub_data(
        &mut self,
        target: u32,
        source_offset: i64,
        into: ReadInto,
    ) -> Option<Vec<u8>> {
        if !self.live() {
            return None;
        }
        let target_kind = Self::buffer_target(target);
        if target_kind == Err(false) {
            self.error(ErrorCode::InvalidEnum);
            return None;
        }
        let Ok(offset) = u64::try_from(source_offset) else {
            self.error(ErrorCode::InvalidValue);
            return None;
        };
        let Some(id) = self.bound(target_kind) else {
            self.error(ErrorCode::InvalidOperation);
            return None;
        };
        if !self.feedback_allows(id) {
            return None;
        }
        let ReadInto::Bytes(len) = into else {
            self.error(ErrorCode::InvalidValue);
            return None;
        };
        if len == 0 {
            return None;
        }
        let size = self.shadow.buffers.get(&id).map_or(0, |s| s.size);
        if !fits(offset, len as u64, size) {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        if !self.page.apply_resize(&self.shared) {
            self.live();
            return None;
        }
        let mut bytes = Vec::with_capacity(len);
        for (start, part) in upload_parts(len as u64) {
            let read = match self.page.sink.try_borrow_mut() {
                Ok(mut sink) => sink.read_buffer(self.shared.id, id, offset + start, part),
                Err(_) => Err(swb_gpu_ipc::HostError::ProcessEnded),
            };
            match read {
                Ok(part) => bytes.extend_from_slice(&part),
                Err(error) => {
                    // A lost context shows at the end of the task, as for
                    // `readPixels`.
                    log::warn!("WebGL: getBufferSubData gave no bytes ({error})");
                    return None;
                }
            }
        }
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::super::context::{BufferInput, ObjectRef};
    use super::super::tests::{context, error};
    use super::{ReadInto, SubData, fits};

    const INVALID_ENUM: u32 = 0x0500;
    const INVALID_VALUE: u32 = 0x0501;
    const INVALID_OPERATION: u32 = 0x0502;
    const ARRAY_BUFFER: u32 = 0x8892;
    const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
    const COPY_READ_BUFFER: u32 = 0x8F36;
    const COPY_WRITE_BUFFER: u32 = 0x8F37;
    const UNIFORM_BUFFER: u32 = 0x8A11;
    const STATIC_DRAW: u32 = 0x88E4;

    #[test]
    fn ranges() {
        assert!(fits(8, 0, 8));
        assert!(!fits(9, 0, 8));
        assert!(!fits(u64::MAX, 2, 8));
    }

    /// The rules of the three calls in Chromium's order (probe case
    /// `buffer-sub-calls`), and the element array copy after each write.
    #[test]
    #[allow(clippy::too_many_lines, reason = "one line per case")]
    fn sub_data_copy_and_read_rules() {
        let (mut gl, recorder) = context();
        let key = gl.key();
        let object = |id| Some(ObjectRef { context: key, id });
        let b = gl.create_buffer().unwrap();
        gl.bind_buffer(ARRAY_BUFFER, object(b));
        gl.buffer_data(
            ARRAY_BUFFER,
            BufferInput::Bytes(&[0, 1, 2, 3, 4, 5, 6, 7]),
            STATIC_DRAW,
        );
        let one = SubData::Bytes(&[9]);
        let cases: Vec<(u32, i64, SubData<'_>, u32)> = vec![
            (ARRAY_BUFFER, 2, SubData::Bytes(&[9, 9]), 0),
            (0x1234, -1, one, INVALID_ENUM),
            (UNIFORM_BUFFER, 0, one, INVALID_OPERATION),
            (ELEMENT_ARRAY_BUFFER, -1, one, INVALID_OPERATION),
            (ARRAY_BUFFER, -1, one, INVALID_VALUE),
            (ARRAY_BUFFER, 7, SubData::Bytes(&[1, 2]), INVALID_VALUE),
            (ARRAY_BUFFER, 8, SubData::Bytes(&[]), 0),
            (ARRAY_BUFFER, 9, SubData::Bytes(&[]), INVALID_VALUE),
            (ARRAY_BUFFER, 0, SubData::OutOfRange, INVALID_VALUE),
        ];
        for (i, (target, offset, input, code)) in cases.into_iter().enumerate() {
            gl.buffer_sub_data(target, offset, input);
            assert_eq!(error(&mut gl), code, "bufferSubData case {i}");
        }
        let c = gl.create_buffer().unwrap();
        gl.bind_buffer(COPY_READ_BUFFER, object(c));
        gl.buffer_data(
            COPY_READ_BUFFER,
            BufferInput::Bytes(&[10, 11, 12, 13]),
            STATIC_DRAW,
        );
        gl.bind_buffer(COPY_WRITE_BUFFER, object(b));
        assert_eq!(error(&mut gl), 0);
        let copies = [
            ([COPY_READ_BUFFER, COPY_WRITE_BUFFER], (1, 2, 3), 0),
            ([0x1234, COPY_WRITE_BUFFER], (0, 0, 1), INVALID_ENUM),
            (
                [COPY_READ_BUFFER, ELEMENT_ARRAY_BUFFER],
                (-1, 0, 1),
                INVALID_VALUE,
            ),
            (
                [COPY_READ_BUFFER, ELEMENT_ARRAY_BUFFER],
                (0, 0, 1),
                INVALID_OPERATION,
            ),
            (
                [COPY_READ_BUFFER, COPY_WRITE_BUFFER],
                (2, 0, 3),
                INVALID_VALUE,
            ),
            (
                [COPY_READ_BUFFER, COPY_WRITE_BUFFER],
                (5, 9, 0),
                INVALID_VALUE,
            ),
            ([COPY_READ_BUFFER, COPY_WRITE_BUFFER], (4, 8, 0), 0),
            ([ARRAY_BUFFER, COPY_WRITE_BUFFER], (0, 2, 4), INVALID_VALUE),
            ([ARRAY_BUFFER, COPY_WRITE_BUFFER], (0, 4, 4), 0),
        ];
        for (i, (targets, (r, w, n), code)) in copies.into_iter().enumerate() {
            gl.copy_buffer_sub_data(targets, r, w, n);
            assert_eq!(error(&mut gl), code, "copyBufferSubData case {i}");
        }
        let reads = [
            (ARRAY_BUFFER, 2, ReadInto::Bytes(4), 0, true),
            (ARRAY_BUFFER, 6, ReadInto::Bytes(4), INVALID_VALUE, false),
            (
                ELEMENT_ARRAY_BUFFER,
                -1,
                ReadInto::Bytes(1),
                INVALID_VALUE,
                false,
            ),
            (
                ELEMENT_ARRAY_BUFFER,
                0,
                ReadInto::Bytes(1),
                INVALID_OPERATION,
                false,
            ),
            (ARRAY_BUFFER, 0, ReadInto::OutOfRange, INVALID_VALUE, false),
            (ARRAY_BUFFER, 9, ReadInto::Bytes(0), 0, false),
        ];
        for (i, (target, offset, into, code, data)) in reads.into_iter().enumerate() {
            let bytes = gl.get_buffer_sub_data(target, offset, into);
            assert_eq!(error(&mut gl), code, "getBufferSubData case {i}");
            assert_eq!(bytes.is_some(), data, "getBufferSubData case {i}");
        }
        // Element array copies follow bufferSubData and copies between
        // element array buffers.
        let e = gl.create_buffer().unwrap();
        gl.bind_buffer(ELEMENT_ARRAY_BUFFER, object(e));
        gl.buffer_data(
            ELEMENT_ARRAY_BUFFER,
            BufferInput::Bytes(&[1, 2, 3, 4]),
            STATIC_DRAW,
        );
        gl.bind_buffer(COPY_READ_BUFFER, object(e));
        gl.copy_buffer_sub_data([COPY_READ_BUFFER, ELEMENT_ARRAY_BUFFER], 0, 2, 2);
        gl.buffer_sub_data(ELEMENT_ARRAY_BUFFER, 0, SubData::Bytes(&[7]));
        assert_eq!(error(&mut gl), 0);
        assert_eq!(gl.element_data(e), Some(vec![7, 2, 1, 2]));
        let records = recorder.borrow().commands_of(1);
        assert_eq!(
            records
                .iter()
                .filter(|c| c.starts_with("CopyBufferSubData"))
                .count(),
            3,
            "{records:?}"
        );
    }

    /// Data over the transfer area goes in parts of 64 MiB.
    #[test]
    fn large_uploads_go_in_parts() {
        let (mut gl, recorder) = context();
        let key = gl.key();
        let b = gl.create_buffer().unwrap();
        gl.bind_buffer(
            ARRAY_BUFFER,
            Some(ObjectRef {
                context: key,
                id: b,
            }),
        );
        let big = vec![3u8; (64 << 20) + 5];
        gl.buffer_data(ARRAY_BUFFER, BufferInput::Bytes(&big), STATIC_DRAW);
        assert_eq!(error(&mut gl), 0);
        gl.buffer_sub_data(ARRAY_BUFFER, 1, SubData::Bytes(&big[1..]));
        assert_eq!(error(&mut gl), 0);
        let records = recorder.borrow().commands_of(1);
        let subs: Vec<&String> = records
            .iter()
            .filter(|c| c.starts_with("BufferSubData"))
            .collect();
        assert_eq!(subs.len(), 4, "{records:?}");
        assert!(subs[1].contains("offset: 67108864"), "{}", subs[1]);
        assert!(
            subs[1].contains("Inline"),
            "the 5 bytes inline: {}",
            subs[1]
        );
        assert!(
            records
                .iter()
                .any(|c| c.starts_with("BufferData") && c.contains("Zeroed(67108869)"))
        );
        assert_eq!(recorder.borrow().transferred.len(), 2 * (64 << 20));
    }
}
