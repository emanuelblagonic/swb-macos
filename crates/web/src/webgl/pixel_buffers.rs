//! Pixel buffer objects (ADR 0181 section 3; WebGL 2 §3.7.1 and §5.14,
//! OpenGL ES 3.0.6 §3.7.1 and §4.3.2): the bindings `PIXEL_PACK_BUFFER`
//! and `PIXEL_UNPACK_BUFFER`, and the forms of `texImage2D`, `texImage3D`,
//! `texSubImage2D`, `texSubImage3D`, `compressedTex*` and `readPixels`
//! that take an offset into the bound buffer in the place of a view.
//!
//! A transfer through a buffer has every check here: the buffer, the
//! offset (not negative, a multiple of the size of the type), and the
//! bytes that the transfer reads or writes against the size of the buffer,
//! with the pixel store parameters. The GPU process and the layer of
//! `swb-gl-ffi` repeat the last one with the size that the driver has.
//! The order of the errors is Chromium's (measured: probe case `pbo`).
//!
//! With a buffer bound to `PIXEL_UNPACK_BUFFER`, the forms with a view,
//! `null` or an image source are `INVALID_OPERATION`, and so is a
//! `readPixels` into a view while `PIXEL_PACK_BUFFER` has a buffer.
//! `UNPACK_FLIP_Y_WEBGL` and `UNPACK_PREMULTIPLY_ALPHA_WEBGL` do not work
//! on the bytes of a buffer: an upload with one of them is
//! `INVALID_OPERATION` (WebGL 2 §5.14.8).

use swb_gpu_ipc::{Command, ErrorCode, ExtCommand, PixelStore};

use super::context::Context;
use super::formats::{transfer_size, view_types};
use super::textures::Image;
use super::uploads::{
    Checked, ImageSpec, Region, SourceKind, flat, image_target, slot, store_takes,
};

/// The buffers bound to the pixel buffer targets.
#[derive(Debug, Default)]
pub(super) struct PixelBuffers {
    /// `PIXEL_PACK_BUFFER_BINDING`.
    pub(super) pack: Option<u32>,
    /// `PIXEL_UNPACK_BUFFER_BINDING`.
    pub(super) unpack: Option<u32>,
}

/// The bytes of one element of the pixel type `kind` (OpenGL ES 3.0.6
/// Table 3.2; a packed type is one element). An offset into a pixel
/// buffer is a multiple of it (§3.7.1, §4.3.2).
pub(super) fn type_bytes(kind: u32) -> u64 {
    match view_types(kind).first() {
        Some(&("Uint8" | "Uint8Clamped" | "Int8")) => 1,
        Some(&("Uint16" | "Int16")) => 2,
        // The types of 32 bits, and FLOAT_32_UNSIGNED_INT_24_8_REV (two
        // elements of 32 bits; no view has it).
        _ => 4,
    }
}

/// True if `needed` bytes from `offset` end inside a buffer of `size`
/// bytes.
pub(super) fn ends_inside(offset: u64, needed: u64, size: u64) -> bool {
    offset.checked_add(needed).is_some_and(|end| end <= size)
}

impl Context {
    /// The size of the buffer `id`.
    pub(super) fn buffer_size(&self, id: u32) -> u64 {
        self.shadow.buffers.get(&id).map_or(0, |state| state.size)
    }

    /// True, with `INVALID_OPERATION`, for an upload from a view, `null`
    /// or an image source while a buffer is bound to
    /// `PIXEL_UNPACK_BUFFER`. This check comes before the others of the
    /// call.
    pub(super) fn other_form_with_unpack_buffer(&mut self, source: SourceKind) -> bool {
        let refused = source != SourceKind::Buffer && self.shadow.pixel.unpack.is_some();
        if refused {
            self.error(ErrorCode::InvalidOperation);
        }
        refused
    }

    /// True, with `INVALID_OPERATION`, for an upload of an image source
    /// while a buffer is bound to `PIXEL_UNPACK_BUFFER`: the bindings ask
    /// before they look at the source, because a source without pixels
    /// is an error of its own.
    pub(crate) fn image_form_with_unpack_buffer(&mut self) -> bool {
        self.live() && self.other_form_with_unpack_buffer(SourceKind::Image)
    }

    /// The offset of an upload from the pixel unpack buffer:
    /// `INVALID_OPERATION` without a buffer, then `negative` for an offset
    /// under 0.
    pub(super) fn unpack_offset(&mut self, offset: i64, negative: ErrorCode) -> Option<u64> {
        if self.shadow.pixel.unpack.is_none() {
            return self.fail(ErrorCode::InvalidOperation);
        }
        match u64::try_from(offset) {
            Ok(offset) => Some(offset),
            Err(_) => self.fail(negative),
        }
    }

    /// The checks of an upload from the pixel unpack buffer after the
    /// checks of the call, each `INVALID_OPERATION`: the flip and
    /// premultiply flags, a buffer that transform feedback holds, the
    /// pixel store constraints, an offset that is not a multiple of the
    /// type's size, and a transfer that does not end inside the buffer.
    /// The unpack parameters of the upload.
    fn unpack_range(
        &mut self,
        checked: &Checked,
        three_d: bool,
        offset: u64,
    ) -> Option<PixelStore> {
        let (flip, premultiplied) = self.unpack_flags();
        let unpack = self.shadow.textures.store.unpack;
        let store = if three_d { unpack } else { flat(unpack) };
        let buffer = self.shadow.pixel.unpack?;
        let size = self.buffer_size(buffer);
        // Also not a buffer that transform feedback holds
        // (`transform_feedback.rs`).
        let fits = !flip
            && !premultiplied
            && !self.feedback_refuses(buffer)
            && store_takes(&store, checked.size, three_d)
            && offset.is_multiple_of(type_bytes(checked.kind.gl()))
            && transfer_size(checked.group, checked.size, &store)
                .is_some_and(|needed| ends_inside(offset, needed, size));
        if !fits {
            return self.fail(ErrorCode::InvalidOperation);
        }
        Some(store)
    }

    /// `texImage2D` and `texImage3D` with an offset into the pixel unpack
    /// buffer: the target (`INVALID_ENUM`), the buffer
    /// (`INVALID_OPERATION`), the offset (`INVALID_VALUE`), the checks of
    /// the other forms, then those of the buffer's range.
    pub(crate) fn tex_image_from_buffer(&mut self, spec: ImageSpec, three_d: bool, offset: i64) {
        if !self.live() {
            return;
        }
        if image_target(spec.target, three_d).is_none() {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let Some(offset) = self.unpack_offset(offset, ErrorCode::InvalidValue) else {
            return;
        };
        let Some(checked) = self.tex_image_checks(spec, three_d, SourceKind::Buffer) else {
            return;
        };
        let Some(store) = self.unpack_range(&checked, three_d, offset) else {
            return;
        };
        let Some(format) = checked.new_format else {
            return;
        };
        let image = Image {
            format,
            size: checked.size,
        };
        let (face, level) = slot(checked.target, checked.level);
        if !self.set_image(checked.texture, face, level, Some(image)) {
            return;
        }
        let Some(internal) = format.internal() else {
            return;
        };
        self.record(&Command::Ext(ExtCommand::UnpackImage {
            target: checked.target,
            level: checked.level,
            internal,
            size: checked.size,
            format: checked.format,
            kind: checked.kind,
            store,
            source: offset,
        }));
    }

    /// `texSubImage2D` and `texSubImage3D` with an offset into the pixel
    /// unpack buffer, as [`Context::tex_image_from_buffer`].
    pub(crate) fn tex_sub_image_from_buffer(
        &mut self,
        target: u32,
        region: Region,
        format_type: (u32, u32),
        three_d: bool,
        offset: i64,
    ) {
        if !self.live() {
            return;
        }
        if image_target(target, three_d).is_none() {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let Some(offset) = self.unpack_offset(offset, ErrorCode::InvalidValue) else {
            return;
        };
        let source = SourceKind::Buffer;
        let Some(checked) = self.tex_sub_image_checks(target, region, format_type, three_d, source)
        else {
            return;
        };
        let Some(store) = self.unpack_range(&checked, three_d, offset) else {
            return;
        };
        if checked.size.contains(&0) {
            return;
        }
        self.record(&Command::Ext(ExtCommand::UnpackSubImage {
            target: checked.target,
            level: checked.level,
            offset: checked.offset,
            size: checked.size,
            format: checked.format,
            kind: checked.kind,
            store,
            source: offset,
        }));
    }
}
