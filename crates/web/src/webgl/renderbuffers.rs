//! Renderbuffers of a context (WebGL 2 §5.14.7, OpenGL ES 3.0.6 §4.4.2.2):
//! the objects with their storage (format, size, samples),
//! the binding, `renderbufferStorage(Multisample)`,
//! `getRenderbufferParameter` and `getInternalformatParameter`. The
//! binding is the browser's: the storage record names the renderbuffer, and
//! the GPU process binds it for the call. The bytes of each storage
//! (times its samples) count against the page's and the host's memory
//! (ADR 0060 section 6).
//!
//! The order of the checks is Chromium's (probe cases
//! `renderbuffer-calls` and `internalformat-calls`).
//!
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#5.14.7>

use std::collections::HashMap;

use swb_gpu_ipc::{Command, ErrorCode, RenderbufferFormat, SizedFormat};

use super::context::{Context, ObjectKind, ObjectRef, Param};
use super::framebuffers::{Attached, ImageFacts, stencil_index8_info};
use super::limits::MAX_RENDERBUFFER_SIZE;
use super::textures::{FormatInfo, format_info};

/// The most renderbuffers of a context (ADR 0060 section 6).
pub(crate) const MAX_RENDERBUFFERS: usize = 65_536;

const RENDERBUFFER: u32 = 0x8D41;
/// WebGL's name of `DEPTH24_STENCIL8` for renderbuffers (WebGL 1 §6.6).
const DEPTH_STENCIL: u32 = 0x84F9;
/// The internal format of a renderbuffer without storage (OpenGL ES 3.0.6
/// Table 6.16).
const RGBA4: u32 = 0x8056;
/// The unsized `RGBA`: `getInternalformatParameter` gives no sample counts
/// for it and no error (Chromium, measured).
const RGBA: u32 = 0x1908;
const SAMPLES: u32 = 0x80A9;

// `getRenderbufferParameter` names.
const WIDTH: u32 = 0x8D42;
const HEIGHT: u32 = 0x8D43;
const INTERNAL_FORMAT: u32 = 0x8D44;
const RED_SIZE: u32 = 0x8D50;
const GREEN_SIZE: u32 = 0x8D51;
const BLUE_SIZE: u32 = 0x8D52;
const ALPHA_SIZE: u32 = 0x8D53;
const DEPTH_SIZE: u32 = 0x8D54;
const STENCIL_SIZE: u32 = 0x8D55;
const RENDERBUFFER_SAMPLES: u32 = 0x8CAB;

/// The storage of a renderbuffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Storage {
    pub(super) format: RenderbufferFormat,
    /// The internal format as the page named it (`DEPTH_STENCIL` for
    /// `DEPTH24_STENCIL8`).
    pub(super) named: u32,
    pub(super) size: [u32; 2],
    pub(super) samples: u32,
}

/// A renderbuffer object.
#[derive(Debug, Default)]
pub(super) struct RenderbufferState {
    /// `None` until the first `renderbufferStorage*`.
    pub(super) storage: Option<Storage>,
    /// Bound once (`isRenderbuffer`, and `framebufferRenderbuffer` takes
    /// only such a renderbuffer).
    pub(super) bound_once: bool,
    /// `deleteRenderbuffer` was called; the state stays while a framebuffer
    /// that is not bound has it attached.
    pub(super) deleted: bool,
    /// The attachment points that have it.
    pub(super) attachments: u32,
    /// The bytes charged for its storage.
    bytes: u64,
}

/// The renderbuffers of a context and the binding.
#[derive(Debug, Default)]
pub(crate) struct Renderbuffers {
    pub(super) objects: HashMap<u32, RenderbufferState>,
    pub(super) bound: Option<u32>,
}

/// The format facts of a renderbuffer format.
pub(super) fn renderbuffer_info(format: RenderbufferFormat) -> FormatInfo {
    match SizedFormat::from_gl(format.gl()) {
        Some(sized) => format_info(sized),
        None => stencil_index8_info(),
    }
}

/// The depth and stencil bits of a renderbuffer format.
fn depth_stencil_bits(format: RenderbufferFormat) -> (u32, u32) {
    use RenderbufferFormat as F;
    match format {
        F::DepthComponent16 => (16, 0),
        F::DepthComponent24 => (24, 0),
        F::DepthComponent32f => (32, 0),
        F::Depth24Stencil8 => (24, 8),
        F::Depth32fStencil8 => (32, 8),
        F::StencilIndex8 => (0, 8),
        _ => (0, 0),
    }
}

impl Context {
    /// The facts of the image of renderbuffer `id` (`None` without
    /// storage).
    pub(super) fn renderbuffer_image(&self, id: u32) -> Option<ImageFacts> {
        let storage = self.shadow.renderbuffers.objects.get(&id)?.storage?;
        Some(ImageFacts {
            size: storage.size,
            // A floating-point format is color-renderable with its
            // extension, as a texture of the format is.
            info: self.extended_info(
                SizedFormat::from_gl(storage.format.gl()),
                renderbuffer_info(storage.format),
            ),
            samples: storage.samples,
            format: storage.format.gl(),
        })
    }

    /// `createRenderbuffer`.
    pub(crate) fn create_renderbuffer(&mut self) -> Option<u32> {
        if !self.live() {
            return None;
        }
        let live = self.shadow.renderbuffers.objects.len();
        let id = self.new_id(ObjectKind::Renderbuffer, live, MAX_RENDERBUFFERS)?;
        self.shadow
            .renderbuffers
            .objects
            .insert(id, RenderbufferState::default());
        self.record(&Command::CreateRenderbuffer { renderbuffer: id });
        Some(id)
    }

    /// `isRenderbuffer`: a renderbuffer of this context that was bound
    /// once and is not deleted.
    pub(crate) fn is_renderbuffer(&mut self, renderbuffer: Option<ObjectRef>) -> bool {
        if !self.live() {
            return false;
        }
        renderbuffer.is_some_and(|r| {
            r.context == self.shared.key
                && self
                    .shadow
                    .renderbuffers
                    .objects
                    .get(&r.id)
                    .is_some_and(|r| r.bound_once && !r.deleted)
        })
    }

    /// `bindRenderbuffer`: the target (`INVALID_ENUM`), then another
    /// context's or a deleted renderbuffer (`INVALID_OPERATION`).
    pub(crate) fn bind_renderbuffer(&mut self, target: u32, renderbuffer: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        if target != RENDERBUFFER {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let id = match renderbuffer {
            None => None,
            Some(object) => {
                let Some(id) = self.object_arg(
                    object,
                    |shadow, id| {
                        shadow
                            .renderbuffers
                            .objects
                            .get(&id)
                            .is_some_and(|r| !r.deleted)
                    },
                    ErrorCode::InvalidOperation,
                ) else {
                    return;
                };
                if let Some(state) = self.shadow.renderbuffers.objects.get_mut(&id) {
                    state.bound_once = true;
                }
                Some(id)
            }
        };
        self.shadow.renderbuffers.bound = id;
    }

    /// `deleteRenderbuffer`: unbinds it and detaches it from the bound
    /// framebuffers (OpenGL ES 3.0.6 §4.4.2.2); a framebuffer that is not
    /// bound keeps it (Chromium, measured). Its bytes go back at once.
    pub(crate) fn delete_renderbuffer(&mut self, renderbuffer: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(renderbuffer) = renderbuffer else {
            return;
        };
        let Some(id) = self.own(renderbuffer) else {
            return;
        };
        let Some(state) = self
            .shadow
            .renderbuffers
            .objects
            .get_mut(&id)
            .filter(|r| !r.deleted)
        else {
            return;
        };
        state.deleted = true;
        if self.shadow.renderbuffers.bound == Some(id) {
            self.shadow.renderbuffers.bound = None;
        }
        self.detach_from_bound_framebuffers(|a| a == Attached::Renderbuffer(id));
        self.end_renderbuffer_if_free(id);
        self.record(&Command::DeleteRenderbuffer { renderbuffer: id });
    }

    /// Drops the state of a deleted renderbuffer that no framebuffer has
    /// and gives its bytes back.
    pub(super) fn end_renderbuffer_if_free(&mut self, id: u32) {
        let objects = &mut self.shadow.renderbuffers.objects;
        if objects
            .get(&id)
            .is_some_and(|r| r.deleted && r.attachments == 0)
            && let Some(state) = objects.remove(&id)
        {
            self.page.refund(&self.shared, state.bytes, state.bytes);
        }
    }

    /// `renderbufferStorage` (`multisample` false) and
    /// `renderbufferStorageMultisample` (OpenGL ES 3.0.6 §4.4.2.2) in
    /// Chromium's order: the target (`INVALID_ENUM`), the bound
    /// renderbuffer (`INVALID_OPERATION`), negative samples or sides
    /// (`INVALID_VALUE`), the format (`INVALID_ENUM`: only the
    /// color-renderable and the depth and stencil formats, and WebGL's
    /// `DEPTH_STENCIL`), a side over `MAX_RENDERBUFFER_SIZE`
    /// (`INVALID_VALUE`), more samples than the format has (an integer
    /// format has none) and `DEPTH_STENCIL` with samples
    /// (`INVALID_OPERATION`). The samples
    /// become the smallest count of the format that is not smaller; the
    /// memory limits give `OUT_OF_MEMORY`.
    pub(crate) fn renderbuffer_storage(
        &mut self,
        target: u32,
        samples: i32,
        internal: u32,
        [width, height]: [i32; 2],
        multisample: bool,
    ) {
        if !self.live() {
            return;
        }
        if target != RENDERBUFFER {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let Some(id) = self.shadow.renderbuffers.bound else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        if samples < 0 || width < 0 || height < 0 {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let format = if internal == DEPTH_STENCIL {
            Some(RenderbufferFormat::Depth24Stencil8)
        } else {
            self.renderbuffer_format(internal)
        };
        let Some(format) = format else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let max = self.limits.count(MAX_RENDERBUFFER_SIZE);
        let size = [width.cast_unsigned(), height.cast_unsigned()];
        if size[0] > max || size[1] > max {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let samples = samples.cast_unsigned();
        let actual = if samples == 0 {
            Some(0)
        } else {
            self.limits
                .sample_counts(format)
                .into_iter()
                .filter(|&c| c >= samples)
                .min()
        };
        // `DEPTH_STENCIL` is a format of WebGL 1: with samples it is
        // refused (Chromium, measured: probe case
        // `renderbuffer-depth-stencil`; the conformance suite wants the
        // call without samples).
        let unsized_with_samples = multisample && internal == DEPTH_STENCIL && samples > 0;
        let Some(actual) = actual.filter(|_| !unsized_with_samples) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let bytes = u64::from(size[0])
            * u64::from(size[1])
            * u64::from(renderbuffer_info(format).bytes)
            * u64::from(actual.max(1));
        let old = self
            .shadow
            .renderbuffers
            .objects
            .get(&id)
            .map_or(0, |r| r.bytes);
        if bytes > old {
            if !self.page.charge(&self.shared, bytes - old, bytes - old) {
                self.error(ErrorCode::OutOfMemory);
                return;
            }
        } else {
            self.page.refund(&self.shared, old - bytes, old - bytes);
        }
        if let Some(state) = self.shadow.renderbuffers.objects.get_mut(&id) {
            state.bytes = bytes;
            state.storage = Some(Storage {
                format,
                named: internal,
                size,
                samples: actual,
            });
        }
        self.record(&Command::RenderbufferStorage {
            renderbuffer: id,
            samples: actual,
            format,
            width: size[0],
            height: size[1],
        });
    }

    /// `getRenderbufferParameter`: the target and the name
    /// (`INVALID_ENUM`), then the bound renderbuffer (`INVALID_OPERATION`).
    /// Without storage the format is `RGBA4` and the rest 0.
    pub(crate) fn renderbuffer_parameter(&mut self, target: u32, pname: u32) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let names = [
            WIDTH,
            HEIGHT,
            INTERNAL_FORMAT,
            RED_SIZE,
            GREEN_SIZE,
            BLUE_SIZE,
            ALPHA_SIZE,
            DEPTH_SIZE,
            STENCIL_SIZE,
            RENDERBUFFER_SAMPLES,
        ];
        if target != RENDERBUFFER || !names.contains(&pname) {
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        }
        let Some(state) = self
            .shadow
            .renderbuffers
            .bound
            .and_then(|id| self.shadow.renderbuffers.objects.get(&id))
        else {
            self.error(ErrorCode::InvalidOperation);
            return Param::Null;
        };
        let Some(storage) = state.storage else {
            return Param::Int(i64::from(if pname == INTERNAL_FORMAT { RGBA4 } else { 0 }));
        };
        let info = renderbuffer_info(storage.format);
        let (depth, stencil) = depth_stencil_bits(storage.format);
        let value = match pname {
            WIDTH => storage.size[0],
            HEIGHT => storage.size[1],
            INTERNAL_FORMAT => storage.named,
            RED_SIZE..=ALPHA_SIZE => u32::from(info.bits[(pname - RED_SIZE) as usize]),
            DEPTH_SIZE => depth,
            STENCIL_SIZE => stencil,
            _ => storage.samples,
        };
        Param::Int(i64::from(value))
    }

    /// `getInternalformatParameter(RENDERBUFFER, format, SAMPLES)` (WebGL 2
    /// §5.14.7): the sample counts of the format (from the driver's,
    /// `Ready`, ADR 0060 section 6), a new `Int32Array` each time; an empty
    /// list for an integer format and for `RGBA`; `null` and `INVALID_ENUM`
    /// for another target, format or name (Chromium, measured: probe case
    /// `internalformat-calls`).
    pub(crate) fn internalformat_parameter(
        &mut self,
        target: u32,
        internal: u32,
        pname: u32,
    ) -> Param {
        if !self.live() {
            return Param::Null;
        }
        if target != RENDERBUFFER {
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        }
        let counts = if internal == RGBA {
            Some(Vec::new())
        } else {
            self.renderbuffer_format(internal)
                .map(|f| self.limits.sample_counts(f))
        };
        let Some(counts) = counts.filter(|_| pname == SAMPLES) else {
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        };
        Param::Int32Array(
            counts
                .into_iter()
                .map(|c| i32::try_from(c).unwrap_or(i32::MAX))
                .collect(),
        )
    }

    /// The `getParameter` answer `RENDERBUFFER_BINDING`.
    pub(super) fn renderbuffer_binding(&self) -> Param {
        self.shadow.renderbuffers.bound.map_or(Param::Null, |id| {
            Param::Object(ObjectKind::Renderbuffer, id)
        })
    }
}
