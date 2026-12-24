//! Blits on Apple's driver (ADR 0181 section 6). Two faults of its
//! `glBlitFramebuffer`, measured on its two renderers (the driver tests
//! `blits`):
//!
//! - It copies the stored values of an sRGB buffer. OpenGL ES 3.0.6 §4.3.3
//!   decodes the values of an sRGB read buffer before the filter and
//!   encodes them again for each sRGB draw buffer, so a blit between an
//!   sRGB buffer and another one changes the stored values, and `LINEAR`
//!   mixes linear values.
//! - With `LINEAR` and rectangles of different sizes it writes the
//!   destination pixels whose source point is outside the read buffer,
//!   with the color of the nearest edge. Those pixels keep their values in
//!   OpenGL ES (`NEAREST`, and `LINEAR` with equal sizes, are right).
//!
//! The layer asks the driver for the images of the read buffer and of the
//! draw buffers of the bound framebuffers (their encoding and size), and:
//!
//! - gives the blit to the driver when the driver does it right;
//! - for the second fault alone, sets the scissor box for the driver's
//!   blit to the pixels that the blit writes (`mac/blit_math.rs`);
//! - for the first fault does the color buffers itself: it reads the rows
//!   of the read buffer that the blit needs, decodes, filters and encodes
//!   them in memory, uploads the result into a texture of its own, and has
//!   the driver copy that texture into the draw buffers pixel for pixel
//!   (a copy that the driver does right, and that follows the scissor
//!   test of the page). The work goes in bands of rows whose pixels have
//!   at most [`BAND_BYTES`]. The depth and stencil buffers of the same
//!   call stay with the driver.
//!
//! The sizes come from the driver, so no read leaves the read buffer and
//! the time of a blit follows the size of the page's own images.

use super::mac_attachments::Extent;
use super::mac_levels::{bind_read_framebuffer, bind_texture, integer};
use super::{delete, driver_blit, generate};
use crate::Error;
use crate::consts::{
    GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT, GL_DRAW_FRAMEBUFFER, GL_FLOAT, GL_INT, GL_LINEAR,
    GL_MAX_DRAW_BUFFERS, GL_NEAREST, GL_READ_FRAMEBUFFER, GL_RENDERBUFFER, GL_RGBA,
    GL_SCISSOR_TEST, GL_TEXTURE_2D, GL_TEXTURE_2D_ARRAY, GL_TEXTURE_3D, GL_UNSIGNED_BYTE,
    GL_UNSIGNED_INT,
};
use crate::context::GlContext;
use crate::data::{Bytes, BytesMut};
use crate::loader::GlFunctions;
use crate::mac::blit_math::{
    Axis, Rows, Tap, decode_table, float_bytes, floats_of_bytes, linear_of_srgb_bytes, srgb_bytes,
};
use crate::mac::consts::{
    GL_DRAW_BUFFER0, GL_DRAW_FRAMEBUFFER_BINDING, GL_FRAMEBUFFER_ATTACHMENT_COLOR_ENCODING,
    GL_FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE, GL_FRAMEBUFFER_ATTACHMENT_OBJECT_NAME,
    GL_FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE, GL_FRAMEBUFFER_ATTACHMENT_TEXTURE_CUBE_MAP_FACE,
    GL_FRAMEBUFFER_ATTACHMENT_TEXTURE_LEVEL, GL_READ_BUFFER, GL_READ_FRAMEBUFFER_BINDING,
    GL_RENDERBUFFER_BINDING, GL_RENDERBUFFER_HEIGHT, GL_RENDERBUFFER_SAMPLES,
    GL_RENDERBUFFER_WIDTH, GL_RGBA32F, GL_SCISSOR_BOX, GL_SRGB, GL_SRGB8_ALPHA8, GL_TEXTURE,
    GL_TEXTURE_BINDING_2D, GL_TEXTURE_BINDING_2D_ARRAY, GL_TEXTURE_BINDING_3D,
    GL_TEXTURE_BINDING_CUBE_MAP, GL_TEXTURE_CUBE_MAP, GL_TEXTURE_HEIGHT, GL_TEXTURE_WIDTH,
};
use crate::pixels::PixelLayout;

/// The bytes of the pixels that one band of a converted blit holds at
/// most: those of the rows that it reads, or those of the rows that it
/// writes (a band of one destination row can hold more: it reads at most
/// two rows).
const BAND_BYTES: u64 = 4 << 20;

/// The bytes that the layer holds for one pixel of the read buffer (its
/// bytes from the driver and its four linear values) and for one pixel of
/// the destination (four values and their bytes for each encoding).
const SOURCE_PIXEL_BYTES: u64 = 32;
const DESTINATION_PIXEL_BYTES: u64 = 36;

/// No image of the driver has a longer side (`MAX_TEXTURE_SIZE` and
/// `MAX_RENDERBUFFER_SIZE` of both renderers are 16384): the rectangle of
/// a blit is cut to it, so its sides fit the driver's types.
const MAX_SIDE: i64 = 1 << 16;

/// The most draw buffers that the layer looks at (the driver has 8).
pub(super) const MAX_BUFFERS: u32 = 16;

/// An image attached to a color attachment point.
#[derive(Clone, Copy, Debug)]
struct Image {
    /// The width and the height.
    size: [u32; 2],
    /// True for an sRGB format.
    srgb: bool,
    /// True for a renderbuffer with samples.
    multisampled: bool,
    /// True for an integer format.
    integer: bool,
}

/// The color part of a blit that the layer does in memory.
#[derive(Debug)]
struct Conversion {
    /// The two axes of the blit.
    x: Axis,
    y: Axis,
    /// The filter `LINEAR`.
    linear: bool,
    /// The image of the read buffer.
    read: Image,
    /// The destination pixels to write: x0, y0, x1, y1.
    rect: [i64; 4],
    /// The draw buffers of the draw framebuffer as the page has them.
    buffers: Vec<u32>,
    /// For each of them: true for an sRGB image, false for another one,
    /// `None` without an image.
    encodings: Vec<Option<bool>>,
}

impl Conversion {
    /// True if a draw buffer has an image of the encoding `srgb`.
    fn has(&self, srgb: bool) -> bool {
        self.encodings.contains(&Some(srgb))
    }

    /// The draw buffers with `NONE` for those whose image does not have
    /// the encoding `srgb`.
    fn buffers_of(&self, srgb: bool) -> Vec<u32> {
        let chosen = |(buffer, encoding): (&u32, &Option<bool>)| {
            if *encoding == Some(srgb) { *buffer } else { 0 }
        };
        self.buffers
            .iter()
            .zip(&self.encodings)
            .map(chosen)
            .collect()
    }
}

/// What the layer does for the color buffers of a blit.
#[derive(Debug)]
enum Plan {
    /// The driver's blit is right.
    Driver,
    /// The blit writes no pixel.
    Nothing,
    /// The driver's blit, limited to the rectangle x0, y0, x1, y1.
    Clip([i64; 4]),
    /// The layer converts the pixels.
    Convert(Conversion),
}

/// The layer's own framebuffer of a converted blit, and the bindings of the
/// page that the blit replaces.
#[derive(Clone, Copy, Debug)]
struct Scratch {
    framebuffer: u32,
    page_read: u32,
    page_texture: u32,
}

impl GlContext {
    /// [`GlContext::blit`] on macOS (the module docs).
    pub(super) fn blit_as_opengl_es(
        &mut self,
        source: [i32; 4],
        destination: [i32; 4],
        mask: u32,
        filter: u32,
    ) -> Result<(), Error> {
        let gl = self.gl()?;
        let plan = if mask & GL_COLOR_BUFFER_BIT == 0 {
            Plan::Driver
        } else {
            self.blit_plan(gl, source, destination, filter == GL_LINEAR)
        };
        if matches!(plan, Plan::Driver) {
            driver_blit(gl, source, destination, mask, filter);
            return Ok(());
        }
        // The depth and stencil buffers: the driver copies them right.
        let rest = mask & !GL_COLOR_BUFFER_BIT;
        if rest != 0 {
            driver_blit(gl, source, destination, rest, filter);
        }
        match plan {
            Plan::Driver | Plan::Nothing => Ok(()),
            Plan::Clip(rect) => {
                clipped_blit(gl, source, destination, filter, rect);
                Ok(())
            }
            Plan::Convert(conversion) => self.converted_blit(gl, &conversion),
        }
    }

    /// One integer parameter of an attachment of the framebuffer bound to
    /// `target`.
    pub(super) fn attachment_parameter(&self, target: u32, attachment: u32, pname: u32) -> u32 {
        let mut value = 0;
        let get = self.display.api.mac.get_framebuffer_attachment_parameteriv;
        // SAFETY: the query gives one integer; a wrong name is an error
        // flag and leaves the 0.
        unsafe { get(target, attachment, pname, &raw mut value) };
        value as u32
    }

    /// One integer parameter of the bound renderbuffer.
    fn renderbuffer_parameter(&self, pname: u32) -> u32 {
        let mut value = 0;
        let get = self.display.api.mac.get_renderbuffer_parameteriv;
        // SAFETY: the query gives one integer.
        unsafe { get(GL_RENDERBUFFER, pname, &raw mut value) };
        value as u32
    }

    /// The image at the color attachment point `attachment` of the
    /// framebuffer object bound to `target`. `None` for another value of a
    /// read or draw buffer (`NONE`), for a point without an image, and for
    /// a texture whose target the layer does not know.
    fn attached_image(&self, gl: &GlFunctions, target: u32, attachment: u32) -> Option<Image> {
        if !(GL_COLOR_ATTACHMENT0..GL_COLOR_ATTACHMENT0 + MAX_BUFFERS).contains(&attachment) {
            return None;
        }
        let parameter = |pname: u32| self.attachment_parameter(target, attachment, pname);
        let kind = parameter(GL_FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE);
        if kind != GL_TEXTURE && kind != GL_RENDERBUFFER {
            return None;
        }
        let name = parameter(GL_FRAMEBUFFER_ATTACHMENT_OBJECT_NAME);
        // The name of an image that the page deleted is free, or belongs to
        // another object.
        let deleted = self.deleted_size(gl, target, attachment);
        let (size, multisampled) = if let Some(extent) = deleted {
            extent
        } else if kind == GL_RENDERBUFFER {
            self.renderbuffer_size(gl, name)
        } else {
            let level = parameter(GL_FRAMEBUFFER_ATTACHMENT_TEXTURE_LEVEL);
            let face = parameter(GL_FRAMEBUFFER_ATTACHMENT_TEXTURE_CUBE_MAP_FACE);
            (self.texture_level_size(gl, name, level, face)?, false)
        };
        let component = parameter(GL_FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE);
        Some(Image {
            size,
            srgb: parameter(GL_FRAMEBUFFER_ATTACHMENT_COLOR_ENCODING) == GL_SRGB,
            multisampled,
            integer: component == GL_INT || component == GL_UNSIGNED_INT,
        })
    }

    /// True if the image at the color attachment point `attachment` of the
    /// draw framebuffer is sRGB; `None` without an image.
    pub(super) fn srgb_encoding(&self, attachment: u32) -> Option<bool> {
        let parameter =
            |pname: u32| self.attachment_parameter(GL_DRAW_FRAMEBUFFER, attachment, pname);
        let kind = parameter(GL_FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE);
        (kind == GL_TEXTURE || kind == GL_RENDERBUFFER)
            .then(|| parameter(GL_FRAMEBUFFER_ATTACHMENT_COLOR_ENCODING) == GL_SRGB)
    }

    /// The size of the renderbuffer `name`, and true if it has samples.
    pub(super) fn renderbuffer_size(&self, gl: &GlFunctions, name: u32) -> Extent {
        let bound = integer(gl, GL_RENDERBUFFER_BINDING);
        bind_renderbuffer(gl, name);
        let size = [GL_RENDERBUFFER_WIDTH, GL_RENDERBUFFER_HEIGHT]
            .map(|pname| self.renderbuffer_parameter(pname));
        let samples = self.renderbuffer_parameter(GL_RENDERBUFFER_SAMPLES);
        bind_renderbuffer(gl, bound);
        (size, samples > 0)
    }

    /// The size of the level `level` of the texture `name` (`face`: the
    /// image target of a face of a cube map, else 0). `None` for a texture
    /// that was never bound through the layer.
    pub(super) fn texture_level_size(
        &self,
        gl: &GlFunctions,
        name: u32,
        level: u32,
        face: u32,
    ) -> Option<[u32; 2]> {
        let target = self.mac.texture_targets.borrow().get(&name).copied()?;
        let binding = match target {
            GL_TEXTURE_2D => GL_TEXTURE_BINDING_2D,
            GL_TEXTURE_3D => GL_TEXTURE_BINDING_3D,
            GL_TEXTURE_2D_ARRAY => GL_TEXTURE_BINDING_2D_ARRAY,
            GL_TEXTURE_CUBE_MAP => GL_TEXTURE_BINDING_CUBE_MAP,
            _ => return None,
        };
        let image = if target == GL_TEXTURE_CUBE_MAP {
            face
        } else {
            target
        };
        let level = i32::try_from(level).ok()?;
        let bound = integer(gl, binding);
        bind_texture(gl, target, name);
        let size = [GL_TEXTURE_WIDTH, GL_TEXTURE_HEIGHT]
            .map(|pname| self.level_parameter(image, level, pname).max(0) as u32);
        bind_texture(gl, target, bound);
        Some(size)
    }

    /// What to do for the color buffers of a blit (the module docs).
    fn blit_plan(
        &self,
        gl: &GlFunctions,
        source: [i32; 4],
        destination: [i32; 4],
        linear: bool,
    ) -> Plan {
        let [sx0, sy0, sx1, sy1] = source;
        let [dx0, dy0, dx1, dy1] = destination;
        let (Some(x), Some(y)) = (Axis::new(sx0, sx1, dx0, dx1), Axis::new(sy0, sy1, dy0, dy1))
        else {
            return Plan::Driver;
        };
        // Framebuffer 0 has no attachment points (a context of the layer
        // has no surface, and no caller blits with it).
        let bindings = [GL_READ_FRAMEBUFFER_BINDING, GL_DRAW_FRAMEBUFFER_BINDING];
        if bindings.iter().any(|&binding| integer(gl, binding) == 0) {
            return Plan::Driver;
        }
        let read_buffer = integer(gl, GL_READ_BUFFER);
        let Some(read) = self.attached_image(gl, GL_READ_FRAMEBUFFER, read_buffer) else {
            return Plan::Driver;
        };
        let count = integer(gl, GL_MAX_DRAW_BUFFERS).min(MAX_BUFFERS);
        let buffers: Vec<u32> = (0..count)
            .map(|i| integer(gl, GL_DRAW_BUFFER0 + i))
            .collect();
        let images: Vec<Option<Image>> = buffers
            .iter()
            .map(|&buffer| self.attached_image(gl, GL_DRAW_FRAMEBUFFER, buffer))
            .collect();
        let draws: Vec<Image> = images.iter().flatten().copied().collect();
        // The driver refuses a blit between an integer buffer and another
        // one, and has nothing to write without a draw buffer.
        let unusual = read.integer || read.size.contains(&0) || draws.iter().any(|d| d.integer);
        if unusual || draws.is_empty() {
            return Plan::Driver;
        }
        let same_scale = x.same_scale() && y.same_scale();
        // The driver's copy of the stored values is right between two
        // buffers of one encoding, except when `LINEAR` mixes sRGB values.
        let right = |draw: &Image| draw.srgb == read.srgb && !(linear && read.srgb && !same_scale);
        // A multisampled read buffer has the format of the draw buffers
        // (§4.3.3), and the driver resolves it.
        let convert = !read.multisampled && !draws.iter().all(right);
        if !convert && !linear {
            return Plan::Driver;
        }
        let (columns, rows) = (x.written(read.size[0]), y.written(read.size[1]));
        if !convert && columns == x.destination() && rows == y.destination() {
            return Plan::Driver;
        }
        let mut rect = [
            columns.0.max(0),
            rows.0.max(0),
            columns.1.min(MAX_SIDE),
            rows.1.min(MAX_SIDE),
        ];
        if convert {
            // The pixels that the driver's copy would write.
            for draw in &draws {
                rect[2] = rect[2].min(i64::from(draw.size[0]));
                rect[3] = rect[3].min(i64::from(draw.size[1]));
            }
            if let Some(scissor) = scissor_rect(gl) {
                rect = intersection(rect, scissor);
            }
        }
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            return Plan::Nothing;
        }
        if !convert {
            return Plan::Clip(rect);
        }
        Plan::Convert(Conversion {
            x,
            y,
            linear,
            read,
            rect,
            buffers,
            encodings: images.iter().map(|image| image.map(|i| i.srgb)).collect(),
        })
    }

    /// The color buffers of a blit by the layer (the module docs). The
    /// bindings of the page are as before afterwards.
    fn converted_blit(&mut self, gl: &GlFunctions, job: &Conversion) -> Result<(), Error> {
        let framebuffer = generate(gl.gen_framebuffers)?;
        let Ok(texture) = generate(gl.gen_textures) else {
            delete(gl.delete_framebuffers, framebuffer);
            return Err(Error::Refused("the driver gave no name"));
        };
        let scratch = Scratch {
            framebuffer,
            page_read: integer(gl, GL_READ_FRAMEBUFFER_BINDING),
            page_texture: integer(gl, GL_TEXTURE_BINDING_2D),
        };
        bind_texture(gl, GL_TEXTURE_2D, texture);
        bind_read_framebuffer(gl, framebuffer);
        // SAFETY: values only; the two names are this function's.
        unsafe {
            (gl.framebuffer_texture_2d)(
                GL_READ_FRAMEBUFFER,
                GL_COLOR_ATTACHMENT0,
                GL_TEXTURE_2D,
                texture,
                0,
            );
        };
        bind_read_framebuffer(gl, scratch.page_read);
        let result = self.convert_bands(gl, job, scratch);
        if job.has(false) && job.has(true) {
            draw_buffers(gl, &job.buffers);
        }
        bind_texture(gl, GL_TEXTURE_2D, scratch.page_texture);
        bind_read_framebuffer(gl, scratch.page_read);
        delete(gl.delete_textures, texture);
        delete(gl.delete_framebuffers, framebuffer);
        result
    }

    /// The bands of a converted blit, from the first destination row on.
    fn convert_bands(
        &mut self,
        gl: &GlFunctions,
        job: &Conversion,
        scratch: Scratch,
    ) -> Result<(), Error> {
        let [x0, y0, x1, y1] = job.rect;
        let columns: Vec<Tap> = (x0..x1)
            .map(|x| job.x.tap(x, job.read.size[0], job.linear))
            .collect();
        let table = decode_table();
        let mut y = y0;
        while y < y1 {
            let rows = band_rows(job, &columns, y);
            self.convert_band(gl, job, scratch, &columns, &table, y..y + rows)?;
            y += rows;
        }
        Ok(())
    }

    /// One band of a converted blit: the destination rows `rows`.
    fn convert_band(
        &mut self,
        gl: &GlFunctions,
        job: &Conversion,
        scratch: Scratch,
        columns: &[Tap],
        table: &[f32; 256],
        rows: std::ops::Range<i64>,
    ) -> Result<(), Error> {
        let taps: Vec<Tap> = rows
            .clone()
            .map(|y| job.y.tap(y, job.read.size[1], job.linear))
            .collect();
        let (Some(across), Some(down)) = (span(columns), span(&taps)) else {
            return Ok(());
        };
        let (kind, pixel_bytes) = if job.read.srgb {
            (GL_UNSIGNED_BYTE, 4)
        } else {
            (GL_FLOAT, 16)
        };
        // At most `BAND_BYTES` / 2, or two rows of the read buffer
        // (`band_rows`).
        let mut bytes = vec![0; across.1 as usize * down.1 as usize * pixel_bytes];
        let tight = PixelLayout::TIGHT;
        let out = BytesMut::Slice(&mut bytes);
        let (x, y) = (across.0 as i32, down.0 as i32);
        self.read_pixels(x, y, across.1, down.1, GL_RGBA, kind, &tight, out)?;
        let pixels = if job.read.srgb {
            linear_of_srgb_bytes(&bytes, table)
        } else {
            floats_of_bytes(&bytes)
        };
        drop(bytes);
        let source = Rows {
            pixels: &pixels,
            width: across.1 as usize,
            x0: across.0,
            y0: down.0,
        };
        let mut band = Vec::with_capacity(columns.len() * taps.len() * 4);
        for &tap in &taps {
            source.filter_row(columns, tap, &mut band);
        }
        let size = [columns.len() as u32, taps.len() as u32];
        let (width, height) = (size[0] as i32, size[1] as i32);
        let to = [job.rect[0] as i32, rows.start as i32];
        for srgb in [false, true] {
            if !job.has(srgb) {
                continue;
            }
            let (internal, kind, bytes) = if srgb {
                (GL_SRGB8_ALPHA8, GL_UNSIGNED_BYTE, srgb_bytes(&band))
            } else {
                (GL_RGBA32F, GL_FLOAT, float_bytes(&band))
            };
            let pixels = Some(Bytes::Slice(&bytes));
            self.tex_image_2d(
                GL_TEXTURE_2D,
                0,
                internal,
                size,
                GL_RGBA,
                kind,
                &tight,
                pixels,
            )?;
            if job.has(!srgb) {
                draw_buffers(gl, &job.buffers_of(srgb));
            }
            bind_read_framebuffer(gl, scratch.framebuffer);
            // The driver copies the stored values, pixel for pixel.
            let from = [0, 0, width, height];
            let to = [to[0], to[1], to[0] + width, to[1] + height];
            driver_blit(gl, from, to, GL_COLOR_BUFFER_BIT, GL_NEAREST);
            bind_read_framebuffer(gl, scratch.page_read);
        }
        Ok(())
    }
}

/// The first of the pixels that `taps` take and their count; `None`
/// without a tap.
fn span(taps: &[Tap]) -> Option<(u32, u32)> {
    let first = taps.iter().map(|tap| tap.first).min()?;
    let last = taps.iter().map(|tap| tap.second).max()?;
    Some((first, last.saturating_sub(first) + 1))
}

/// The destination rows of the band of a converted blit that starts at
/// the row `y`: as many as [`BAND_BYTES`] allows, and at least one.
fn band_rows(job: &Conversion, columns: &[Tap], y: i64) -> i64 {
    let width = columns.len().max(1) as u64;
    let across = span(columns).map_or(1, |(_, count)| u64::from(count));
    let fit = (BAND_BYTES / (DESTINATION_PIXEL_BYTES * width)).max(1);
    let mut rows = (job.rect[3] - y).min(fit as i64).max(1);
    // The rows of the read buffer between those of the first and of the
    // last destination row (an axis goes one way).
    let read_rows = |rows: i64| {
        let ends = [y, y + rows - 1].map(|y| job.y.tap(y, job.read.size[1], job.linear));
        span(&ends).map_or(1, |(_, count)| u64::from(count))
    };
    while rows > 1 && read_rows(rows) * across * SOURCE_PIXEL_BYTES > BAND_BYTES {
        rows /= 2;
    }
    rows
}

/// The common part of two rectangles (x0, y0, x1, y1); it can be empty.
fn intersection(a: [i64; 4], b: [i64; 4]) -> [i64; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// The scissor box of the driver: x, y, width, height.
fn scissor_box(gl: &GlFunctions) -> [i32; 4] {
    let mut values = [0; 4];
    // SAFETY: the query gives four integers.
    unsafe { (gl.get_integerv)(GL_SCISSOR_BOX, values.as_mut_ptr()) };
    values
}

/// The scissor box as a rectangle (x0, y0, x1, y1), if the scissor test
/// is on.
fn scissor_rect(gl: &GlFunctions) -> Option<[i64; 4]> {
    if integer(gl, GL_SCISSOR_TEST) == 0 {
        return None;
    }
    let [x, y, width, height] = scissor_box(gl).map(i64::from);
    Some([x, y, x + width, y + height])
}

/// The driver's blit of the color buffers, limited to the destination
/// pixels of `rect` (x0, y0, x1, y1, from 0 to [`MAX_SIDE`]) by the
/// scissor test. The scissor state is as before afterwards.
fn clipped_blit(
    gl: &GlFunctions,
    source: [i32; 4],
    destination: [i32; 4],
    filter: u32,
    rect: [i64; 4],
) {
    let page = scissor_box(gl);
    let page_rect = scissor_rect(gl);
    let rect = page_rect.map_or(rect, |page| intersection(rect, page));
    if rect[0] >= rect[2] || rect[1] >= rect[3] {
        return;
    }
    let [x, y, width, height] = [rect[0], rect[1], rect[2] - rect[0], rect[3] - rect[1]];
    set_scissor(gl, [x as i32, y as i32, width as i32, height as i32]);
    // SAFETY: one enum.
    unsafe { (gl.enable)(GL_SCISSOR_TEST) };
    driver_blit(gl, source, destination, GL_COLOR_BUFFER_BIT, filter);
    set_scissor(gl, page);
    if page_rect.is_none() {
        // SAFETY: one enum.
        unsafe { (gl.disable)(GL_SCISSOR_TEST) };
    }
}

/// `glScissor` of a box x, y, width, height (the sizes at least 0).
fn set_scissor(gl: &GlFunctions, [x, y, width, height]: [i32; 4]) {
    // SAFETY: values only.
    unsafe { (gl.scissor)(x, y, width, height) };
}

/// `glBindRenderbuffer`.
fn bind_renderbuffer(gl: &GlFunctions, name: u32) {
    // SAFETY: a name that the driver gave, or the name that was bound.
    unsafe { (gl.bind_renderbuffer)(GL_RENDERBUFFER, name) };
}

/// `glDrawBuffers`.
fn draw_buffers(gl: &GlFunctions, buffers: &[u32]) {
    let count = buffers.len().min(MAX_BUFFERS as usize) as i32;
    // SAFETY: the driver reads `count` enums, at most the slice's length.
    unsafe { (gl.draw_buffers)(count, buffers.as_ptr()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(source: [i32; 2], rect: [i64; 4], read: [u32; 2], linear: bool) -> Conversion {
        Conversion {
            x: Axis::new(0, read[0] as i32, 0, rect[2] as i32).expect("an axis"),
            y: Axis::new(source[0], source[1], 0, rect[3] as i32).expect("an axis"),
            linear,
            read: Image {
                size: read,
                srgb: true,
                multisampled: false,
                integer: false,
            },
            rect,
            buffers: vec![GL_COLOR_ATTACHMENT0, 0, GL_COLOR_ATTACHMENT0 + 2],
            encodings: vec![Some(false), None, Some(true)],
        }
    }

    fn columns(job: &Conversion) -> Vec<Tap> {
        (job.rect[0]..job.rect[2])
            .map(|x| job.x.tap(x, job.read.size[0], job.linear))
            .collect()
    }

    #[test]
    fn the_rows_of_a_band() {
        // A small blit is one band.
        let small = job([0, 8], [0, 0, 8, 8], [8, 8], true);
        assert_eq!(band_rows(&small, &columns(&small), 0), 8);
        assert_eq!(band_rows(&small, &columns(&small), 5), 3);
        // 4096 pixels a row: the destination rows of 4 MiB.
        let wide = job([0, 4096], [0, 0, 4096, 4096], [4096, 4096], false);
        let rows = band_rows(&wide, &columns(&wide), 0);
        assert_eq!(rows, (BAND_BYTES / (36 * 4096)) as i64);
        // 16384 rows of the read buffer for 4 destination rows: one row a
        // band, which reads two rows.
        let tall = job([0, 16384], [0, 0, 16384, 4], [16384, 16384], true);
        assert_eq!(band_rows(&tall, &columns(&tall), 0), 1);
        let taps = [tall.y.tap(0, 16384, true)];
        assert_eq!(span(&taps), Some((2047, 2)));
    }

    #[test]
    fn the_draw_buffers_of_an_encoding() {
        let job = job([0, 8], [0, 0, 8, 8], [8, 8], true);
        assert!(job.has(false) && job.has(true));
        assert_eq!(job.buffers_of(false), [GL_COLOR_ATTACHMENT0, 0, 0]);
        assert_eq!(job.buffers_of(true), [0, 0, GL_COLOR_ATTACHMENT0 + 2]);
        assert_eq!(intersection([0, 2, 8, 8], [3, 0, 20, 5]), [3, 2, 8, 5]);
        assert_eq!(span(&[]), None);
    }
}
