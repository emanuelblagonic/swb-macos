//! The fixed-function state calls of M23 step 5b1 (OpenGL ES 3.0.6 §4.1,
//! §4.2, §3.6, §2.13, §5.3; WebGL 1 §6.11, §6.12, §6.13; WebGL 2 §5.14.3
//! and §5.14.11), their `getParameter` answers, the stencil consistency
//! rule of the draws (WebGL 1 §6.11) and `clearBuffer*` (OpenGL ES 3.0.6
//! §4.2.3, WebGL 2 §5.14.11).
//!
//! The order of the checks of a call and the values that a query gives are
//! Chromium's (measured: probe cases `state-calls-5b`,
//! `stencil-consistency` and `clear-buffer-calls` of
//! `tools/probes/webgl-design.json`): the clear color and the blend color
//! are kept as given (not clamped), the clear depth, the depth range and
//! the sample coverage value are clamped to [0, 1] with NaN as 0, the
//! polygon offset factor NaN is 0, `STENCIL_REF` reads clamped to [0, 255].

use swb_gpu_ipc::{
    BlendEquation, BlendFactor, ClearValue, Command, CompareFunc, ErrorCode, Face, FrontFace,
    HintMode, HintTarget, StencilAction, Vec4Value,
};

use super::context::{CONSTANT_ALPHAS, CONSTANT_COLORS, Context, Param};
use super::limits::MAX_DRAW_BUFFERS;
use super::uniforms::ValueClass;

const COLOR: u32 = 0x1800;
const DEPTH: u32 = 0x1801;
const STENCIL: u32 = 0x1802;
const DEPTH_STENCIL: u32 = 0x84F9;
const COLOR_BUFFER_BIT: u32 = 0x4000;

/// The fixed-function state that the calls of this module set.
#[derive(Clone, Debug)]
pub(super) struct FixedState {
    clear_color: [f32; 4],
    clear_depth: f32,
    clear_stencil: i32,
    color_mask: [bool; 4],
    depth_func: CompareFunc,
    depth_range: [f32; 2],
    cull_face: Face,
    front_face: FrontFace,
    /// The equations of the color and of the alpha.
    blend_equation: [BlendEquation; 2],
    blend_color: [f32; 4],
    /// Front and back: the function, the reference, the value mask.
    stencil_func: [(CompareFunc, i32, u32); 2],
    /// Front and back: the actions on a stencil fail, a depth fail, a pass.
    stencil_op: [[StencilAction; 3]; 2],
    /// Front and back write masks.
    stencil_mask: [u32; 2],
    scissor: [i32; 4],
    line_width: f32,
    polygon_offset: [f32; 2],
    sample_coverage: (f32, bool),
    /// `GENERATE_MIPMAP_HINT`, `FRAGMENT_SHADER_DERIVATIVE_HINT`.
    hints: [HintMode; 2],
}

impl FixedState {
    /// True if the color mask writes no component.
    pub(super) fn color_masked(&self) -> bool {
        self.color_mask == [false; 4]
    }

    /// The color mask of `colorMask`.
    pub(super) fn color_write_mask(&self) -> [bool; 4] {
        self.color_mask
    }

    /// The initial state (OpenGL ES 3.0.6 Tables 6.13 to 6.22); the
    /// scissor box is the drawing buffer at creation (WebGL 1 §2.3).
    pub(super) fn new(size: (u32, u32)) -> FixedState {
        let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        let keep = [StencilAction::Keep; 3];
        FixedState {
            clear_color: [0.0; 4],
            clear_depth: 1.0,
            clear_stencil: 0,
            color_mask: [true; 4],
            depth_func: CompareFunc::Less,
            depth_range: [0.0, 1.0],
            cull_face: Face::Back,
            front_face: FrontFace::Ccw,
            blend_equation: [BlendEquation::FuncAdd; 2],
            blend_color: [0.0; 4],
            stencil_func: [(CompareFunc::Always, 0, u32::MAX); 2],
            stencil_op: [keep; 2],
            stencil_mask: [u32::MAX; 2],
            scissor: [0, 0, side(size.0), side(size.1)],
            line_width: 1.0,
            polygon_offset: [0.0, 0.0],
            sample_coverage: (1.0, false),
            hints: [HintMode::DontCare; 2],
        }
    }
}

/// A value clamped to [0, 1], NaN as 0 (Chromium, measured).
fn unit(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// The faces that a `*Separate` call with `face` changes (front, back).
fn faces(face: Face) -> [bool; 2] {
    [face != Face::Back, face != Face::Front]
}

/// What a `clearBuffer*` call clears with: its function's values (the
/// list from `srcOffset`, `None` past the end of the list).
#[derive(Clone, Debug)]
pub(crate) enum ClearInput {
    /// `clearBufferfv`.
    Float(Option<Vec<f32>>),
    /// `clearBufferiv`.
    Int(Option<Vec<i32>>),
    /// `clearBufferuiv`.
    Uint(Option<Vec<u32>>),
    /// `clearBufferfi`.
    DepthStencil(f32, i32),
}

/// The first four values of a list, or `None` with fewer than `needed`.
fn first_four<T: Copy + Default>(values: &[T], needed: usize) -> Option<[T; 4]> {
    if values.len() < needed {
        return None;
    }
    let mut out = [T::default(); 4];
    for (slot, value) in out.iter_mut().zip(values) {
        *slot = *value;
    }
    Some(out)
}

impl Context {
    /// `clearColor`: kept as given.
    pub(crate) fn clear_color(&mut self, color: [f32; 4]) {
        if !self.live() {
            return;
        }
        self.shadow.fixed.clear_color = color;
        self.record(&Command::ClearColor { color });
    }

    /// `clearDepth`: clamped to [0, 1].
    pub(crate) fn clear_depth(&mut self, depth: f32) {
        if !self.live() {
            return;
        }
        let depth = unit(depth);
        self.shadow.fixed.clear_depth = depth;
        self.record(&Command::ClearDepth { depth });
    }

    /// `clearStencil`: kept as given.
    pub(crate) fn clear_stencil(&mut self, value: i32) {
        if !self.live() {
            return;
        }
        self.shadow.fixed.clear_stencil = value;
        self.record(&Command::ClearStencil { value });
    }

    /// `colorMask`.
    pub(crate) fn color_mask(&mut self, mask: [bool; 4]) {
        if !self.live() {
            return;
        }
        self.shadow.fixed.color_mask = mask;
        self.record(&Command::ColorMask { mask });
    }

    /// `depthFunc`.
    pub(crate) fn depth_func(&mut self, func: u32) {
        if !self.live() {
            return;
        }
        let Some(func) = CompareFunc::from_gl(func) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        self.shadow.fixed.depth_func = func;
        self.record(&Command::DepthFunc { func });
    }

    /// `depthRange`: `near` above `far` is `INVALID_OPERATION` (WebGL 1
    /// §6.12); both are clamped to [0, 1].
    pub(crate) fn depth_range(&mut self, near: f32, far: f32) {
        if !self.live() {
            return;
        }
        if near > far {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let (near, far) = (unit(near), unit(far));
        self.shadow.fixed.depth_range = [near, far];
        self.record(&Command::DepthRange { near, far });
    }

    /// `cullFace`.
    pub(crate) fn cull_face(&mut self, mode: u32) {
        if !self.live() {
            return;
        }
        let Some(face) = Face::from_gl(mode) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        self.shadow.fixed.cull_face = face;
        self.record(&Command::CullFace { face });
    }

    /// `frontFace`.
    pub(crate) fn front_face(&mut self, mode: u32) {
        if !self.live() {
            return;
        }
        let Some(mode) = FrontFace::from_gl(mode) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        self.shadow.fixed.front_face = mode;
        self.record(&Command::FrontFace { mode });
    }

    /// `blendEquation` and `blendEquationSeparate` (OpenGL ES 3.0.6
    /// §4.1.7: `MIN` and `MAX` too).
    pub(crate) fn blend_equation(&mut self, rgb: u32, alpha: u32) {
        if !self.live() {
            return;
        }
        let (Some(rgb), Some(alpha)) = (BlendEquation::from_gl(rgb), BlendEquation::from_gl(alpha))
        else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        self.shadow.fixed.blend_equation = [rgb, alpha];
        self.record(&Command::BlendEquation { rgb, alpha });
    }

    /// `blendFuncSeparate`: the color factors, then a constant color with a
    /// constant alpha among them (WebGL 1 §6.13, `INVALID_OPERATION`), then
    /// the alpha factors (Chromium's order, measured).
    pub(crate) fn blend_func_separate(&mut self, factors: [u32; 4]) {
        if !self.live() {
            return;
        }
        let [src_rgb, dst_rgb, src_alpha, dst_alpha] = factors;
        let (Some(source_rgb), Some(destination_rgb)) =
            (BlendFactor::from_gl(src_rgb), BlendFactor::from_gl(dst_rgb))
        else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let mixed = |a: u32, b: u32| CONSTANT_COLORS.contains(&a) && CONSTANT_ALPHAS.contains(&b);
        if mixed(src_rgb, dst_rgb) || mixed(dst_rgb, src_rgb) {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let (Some(source_alpha), Some(destination_alpha)) = (
            BlendFactor::from_gl(src_alpha),
            BlendFactor::from_gl(dst_alpha),
        ) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        self.shadow.blend = factors;
        self.record(&Command::BlendFuncSeparate {
            source_rgb,
            destination_rgb,
            source_alpha,
            destination_alpha,
        });
    }

    /// `blendColor`: kept as given.
    pub(crate) fn blend_color(&mut self, color: [f32; 4]) {
        if !self.live() {
            return;
        }
        self.shadow.fixed.blend_color = color;
        self.record(&Command::BlendColor { color });
    }

    /// `stencilFunc` (`face` `None`) and `stencilFuncSeparate`: the face,
    /// then the function.
    pub(crate) fn stencil_func(&mut self, face: Option<u32>, func: u32, reference: i32, mask: u32) {
        if !self.live() {
            return;
        }
        let Some(face) = self.face(face) else { return };
        let Some(func) = CompareFunc::from_gl(func) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        for (slot, on) in self.shadow.fixed.stencil_func.iter_mut().zip(faces(face)) {
            if on {
                *slot = (func, reference, mask);
            }
        }
        self.record(&Command::StencilFunc {
            face,
            func,
            reference,
            mask,
        });
    }

    /// `stencilOp` (`face` `None`) and `stencilOpSeparate`.
    pub(crate) fn stencil_op(&mut self, face: Option<u32>, actions: [u32; 3]) {
        if !self.live() {
            return;
        }
        let Some(face) = self.face(face) else { return };
        let Some([fail, depth_fail, pass]) = actions
            .iter()
            .map(|&a| StencilAction::from_gl(a))
            .collect::<Option<Vec<_>>>()
            .and_then(|v| <[StencilAction; 3]>::try_from(v).ok())
        else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        for (slot, on) in self.shadow.fixed.stencil_op.iter_mut().zip(faces(face)) {
            if on {
                *slot = [fail, depth_fail, pass];
            }
        }
        self.record(&Command::StencilOp {
            face,
            fail,
            depth_fail,
            pass,
        });
    }

    /// `stencilMask` (`face` `None`) and `stencilMaskSeparate`.
    pub(crate) fn stencil_mask(&mut self, face: Option<u32>, mask: u32) {
        if !self.live() {
            return;
        }
        let Some(face) = self.face(face) else { return };
        for (slot, on) in self.shadow.fixed.stencil_mask.iter_mut().zip(faces(face)) {
            if on {
                *slot = mask;
            }
        }
        self.record(&Command::StencilMask { face, mask });
    }

    /// The face of a `*Separate` call (`FRONT_AND_BACK` for the others);
    /// `INVALID_ENUM` for another value.
    fn face(&mut self, face: Option<u32>) -> Option<Face> {
        let Some(value) = face else {
            return Some(Face::FrontAndBack);
        };
        let face = Face::from_gl(value);
        if face.is_none() {
            self.error(ErrorCode::InvalidEnum);
        }
        face
    }

    /// `scissor`: a negative side is `INVALID_VALUE`; the box is kept as
    /// given (OpenGL ES 3.0.6 §4.1.2).
    pub(crate) fn scissor(&mut self, x: i32, y: i32, width: i32, height: i32) {
        if !self.live() {
            return;
        }
        let (Ok(w), Ok(h)) = (u32::try_from(width), u32::try_from(height)) else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        self.shadow.fixed.scissor = [x, y, width, height];
        self.record(&Command::Scissor {
            x,
            y,
            width: w,
            height: h,
        });
    }

    /// `lineWidth`: 0, less or NaN is `INVALID_VALUE` (OpenGL ES 3.0.6
    /// §3.5; NaN measured); the value is kept as given.
    pub(crate) fn line_width(&mut self, width: f32) {
        if !self.live() {
            return;
        }
        if width.is_nan() || width <= 0.0 {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        self.shadow.fixed.line_width = width;
        self.record(&Command::LineWidth { width });
    }

    /// `polygonOffset`: NaN is 0.
    pub(crate) fn polygon_offset(&mut self, factor: f32, units: f32) {
        if !self.live() {
            return;
        }
        let zero_nan = |v: f32| if v.is_nan() { 0.0 } else { v };
        let (factor, units) = (zero_nan(factor), zero_nan(units));
        self.shadow.fixed.polygon_offset = [factor, units];
        self.record(&Command::PolygonOffset { factor, units });
    }

    /// `sampleCoverage`: the value clamped to [0, 1].
    pub(crate) fn sample_coverage(&mut self, value: f32, invert: bool) {
        if !self.live() {
            return;
        }
        let value = unit(value);
        self.shadow.fixed.sample_coverage = (value, invert);
        self.record(&Command::SampleCoverage { value, invert });
    }

    /// `hint`: the target, then the mode (OpenGL ES 3.0.6 §5.3).
    pub(crate) fn hint(&mut self, target: u32, mode: u32) {
        if !self.live() {
            return;
        }
        let Some(target) = HintTarget::from_gl(target) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let Some(mode) = HintMode::from_gl(mode) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let slot = usize::from(target == HintTarget::FragmentShaderDerivative);
        self.shadow.fixed.hints[slot] = mode;
        self.record(&Command::Hint { target, mode });
    }

    /// The answers of `getParameter` for the state of this module.
    pub(super) fn fixed_parameter(&self, pname: u32) -> Option<Param> {
        let f = &self.shadow.fixed;
        let int = |v: u32| Param::Int(i64::from(v));
        let face = |i: usize| f.stencil_func[i];
        // STENCIL_REF reads clamped to the stencil bits (8; measured with
        // a stencil buffer).
        let reference = |r: i32| Param::Int(i64::from(r.clamp(0, 255)));
        Some(match pname {
            0x0C22 => Param::Float32Array(f.clear_color.to_vec()), // COLOR_CLEAR_VALUE
            0x0B73 => Param::Float(f64::from(f.clear_depth)),      // DEPTH_CLEAR_VALUE
            0x0B91 => Param::Int(i64::from(f.clear_stencil)),      // STENCIL_CLEAR_VALUE
            0x0C23 => Param::Bools(f.color_mask.to_vec()),         // COLOR_WRITEMASK
            0x0B74 => int(f.depth_func.gl()),                      // DEPTH_FUNC
            0x0B70 => Param::Float32Array(f.depth_range.to_vec()), // DEPTH_RANGE
            0x0B45 => int(f.cull_face.gl()),                       // CULL_FACE_MODE
            0x0B46 => int(f.front_face.gl()),                      // FRONT_FACE
            0x8009 => int(f.blend_equation[0].gl()),               // BLEND_EQUATION_RGB
            0x883D => int(f.blend_equation[1].gl()),               // BLEND_EQUATION_ALPHA
            0x8005 => Param::Float32Array(f.blend_color.to_vec()), // BLEND_COLOR
            0x0B92 => int(face(0).0.gl()),                         // STENCIL_FUNC
            0x0B97 => reference(face(0).1),                        // STENCIL_REF
            0x0B93 => int(face(0).2),                              // STENCIL_VALUE_MASK
            0x8800 => int(face(1).0.gl()),                         // STENCIL_BACK_FUNC
            0x8CA3 => reference(face(1).1),                        // STENCIL_BACK_REF
            0x8CA4 => int(face(1).2),                              // STENCIL_BACK_VALUE_MASK
            0x0B94 => int(f.stencil_op[0][0].gl()),                // STENCIL_FAIL
            0x0B95 => int(f.stencil_op[0][1].gl()),                // STENCIL_PASS_DEPTH_FAIL
            0x0B96 => int(f.stencil_op[0][2].gl()),                // STENCIL_PASS_DEPTH_PASS
            0x8801 => int(f.stencil_op[1][0].gl()),                // STENCIL_BACK_FAIL
            0x8802 => int(f.stencil_op[1][1].gl()),                // STENCIL_BACK_PASS_DEPTH_FAIL
            0x8803 => int(f.stencil_op[1][2].gl()),                // STENCIL_BACK_PASS_DEPTH_PASS
            0x0B98 => int(f.stencil_mask[0]),                      // STENCIL_WRITEMASK
            0x8CA5 => int(f.stencil_mask[1]),                      // STENCIL_BACK_WRITEMASK
            0x0C10 => Param::Int32Array(f.scissor.to_vec()),       // SCISSOR_BOX
            0x0B21 => Param::Float(f64::from(f.line_width)),       // LINE_WIDTH
            0x8038 => Param::Float(f64::from(f.polygon_offset[0])), // POLYGON_OFFSET_FACTOR
            0x2A00 => Param::Float(f64::from(f.polygon_offset[1])), // POLYGON_OFFSET_UNITS
            0x80AA => Param::Float(f64::from(f.sample_coverage.0)), // SAMPLE_COVERAGE_VALUE
            0x80AB => Param::Bool(f.sample_coverage.1),            // SAMPLE_COVERAGE_INVERT
            0x8192 => int(f.hints[0].gl()),                        // GENERATE_MIPMAP_HINT
            0x8B8B => int(f.hints[1].gl()), // FRAGMENT_SHADER_DERIVATIVE_HINT
            _ => return None,
        })
    }

    /// WebGL 1 §6.11: with the stencil test on and a stencil buffer of `s`
    /// bits, the front and back reference values (clamped to [0, 2^s - 1])
    /// and the value and write masks (of their lowest `s` bits) must agree.
    /// Chromium checks it only with the stencil test on (measured).
    pub(super) fn stencil_consistent(&self) -> bool {
        if !self.capability_on(swb_gpu_ipc::Capability::StencilTest) {
            return true;
        }
        let bits = self.draw_stencil_bits();
        if bits == 0 {
            return true;
        }
        let max = (1u32 << bits) - 1;
        let f = &self.shadow.fixed;
        let [(_, front_ref, front_mask), (_, back_ref, back_mask)] = f.stencil_func;
        let clamp = |r: i32| r.clamp(0, max.cast_signed());
        clamp(front_ref) == clamp(back_ref)
            && front_mask & max == back_mask & max
            && f.stencil_mask[0] & max == f.stencil_mask[1] & max
    }

    /// True if `clear` of `mask` would clear an integer color buffer, which
    /// WebGL 2 §5.14.11 forbids (`INVALID_OPERATION`).
    pub(super) fn clears_integer_buffer(&self, mask: u32) -> bool {
        mask & COLOR_BUFFER_BIT != 0
            && (0..self.limits.count(MAX_DRAW_BUFFERS) as usize).any(|i| {
                matches!(
                    self.draw_buffer_class(i),
                    Some(ValueClass::Int | ValueClass::Uint)
                )
            })
    }

    /// `clearBufferfv`, `clearBufferiv`, `clearBufferuiv` and
    /// `clearBufferfi`: the buffer of the function (`INVALID_ENUM`), the
    /// draw buffer index and the values (`INVALID_VALUE`), the draw
    /// framebuffer (`INVALID_FRAMEBUFFER_OPERATION`), the type of the color
    /// buffer (`INVALID_OPERATION`); a draw buffer that is `NONE` clears
    /// nothing and is no error (Chromium, measured).
    pub(crate) fn clear_buffer(&mut self, buffer: u32, drawbuffer: i32, input: ClearInput) {
        if !self.live() {
            return;
        }
        let allowed = match input {
            ClearInput::Float(_) => [COLOR, DEPTH].contains(&buffer),
            ClearInput::Int(_) => [COLOR, STENCIL].contains(&buffer),
            ClearInput::Uint(_) => buffer == COLOR,
            ClearInput::DepthStencil(..) => buffer == DEPTH_STENCIL,
        };
        if !allowed {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let draw_buffers = self.limits.count(MAX_DRAW_BUFFERS);
        let index = u32::try_from(drawbuffer).ok().filter(|&i| {
            if buffer == COLOR {
                i < draw_buffers
            } else {
                i == 0
            }
        });
        let needed = if buffer == COLOR { 4 } else { 1 };
        let value =
            match (index, input) {
                (None, _) => None,
                (Some(_), ClearInput::Float(values)) => values
                    .and_then(|v| first_four(&v, needed))
                    .map(|v| match buffer {
                        COLOR => ClearValue::Color(Vec4Value::Float(v)),
                        _ => ClearValue::Depth(v[0]),
                    }),
                (Some(_), ClearInput::Int(values)) => values
                    .and_then(|v| first_four(&v, needed))
                    .map(|v| match buffer {
                        COLOR => ClearValue::Color(Vec4Value::Int(v)),
                        _ => ClearValue::Stencil(v[0]),
                    }),
                (Some(_), ClearInput::Uint(values)) => values
                    .and_then(|v| first_four(&v, needed))
                    .map(|v| ClearValue::Color(Vec4Value::Uint(v))),
                (Some(_), ClearInput::DepthStencil(depth, stencil)) => {
                    Some(ClearValue::DepthStencil { depth, stencil })
                }
            };
        let (Some(index), Some(value)) = (index, value) else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        if !self.draw_framebuffer_complete() {
            self.error(ErrorCode::InvalidFramebufferOperation);
            return;
        }
        if let ClearValue::Color(color) = value {
            let Some(class) = self.draw_buffer_class(index as usize) else {
                return;
            };
            let wanted = match color {
                Vec4Value::Float(_) => ValueClass::Float,
                Vec4Value::Int(_) => ValueClass::Int,
                Vec4Value::Uint(_) => ValueClass::Uint,
            };
            if class != wanted {
                self.error(ErrorCode::InvalidOperation);
                return;
            }
        }
        self.record(&Command::ClearBuffer {
            drawbuffer: index,
            value,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{context, error};
    use super::{ClearInput, FixedState, first_four, unit};
    use crate::webgl::context::Param;

    const INVALID_ENUM: u32 = 0x0500;
    const INVALID_VALUE: u32 = 0x0501;
    const INVALID_OPERATION: u32 = 0x0502;

    #[test]
    fn clamps_and_lists() {
        assert_eq!(unit(f32::NAN), 0.0);
        assert_eq!(unit(2.0), 1.0);
        assert_eq!(unit(-1.0), 0.0);
        assert_eq!(first_four(&[1, 2], 4), None);
        assert_eq!(first_four(&[1, 2, 3, 4, 5], 4), Some([1, 2, 3, 4]));
        assert_eq!(first_four(&[7], 1), Some([7, 0, 0, 0]));
        assert_eq!(
            FixedState::new((3, 4)).scissor,
            [0, 0, 3, 4],
            "the scissor box starts at the drawing buffer's size"
        );
    }

    /// The rules of the state calls with their codes, in Chromium's order
    /// (probe case `state-calls-5b`).
    #[test]
    fn state_calls_check_their_arguments() {
        let (mut gl, recorder) = context();
        let before = recorder.borrow().commands.len();
        gl.depth_func(0x1234);
        assert_eq!(error(&mut gl), INVALID_ENUM);
        gl.depth_range(0.75, 0.25);
        assert_eq!(error(&mut gl), INVALID_OPERATION);
        gl.cull_face(0x0406);
        assert_eq!(error(&mut gl), INVALID_ENUM);
        gl.blend_equation(0x8007, 0x1234);
        assert_eq!(error(&mut gl), INVALID_ENUM);
        // The color pair's constants before the alpha factors' enums.
        gl.blend_func_separate([0x8001, 0x8003, 0x1234, 1]);
        assert_eq!(error(&mut gl), INVALID_OPERATION);
        gl.blend_func_separate([0x1234, 0x8003, 0x8001, 1]);
        assert_eq!(error(&mut gl), INVALID_ENUM);
        gl.blend_func_separate([1, 1, 0x8001, 0x8003]);
        assert_eq!(error(&mut gl), 0);
        gl.stencil_func(Some(0x1234), 0x1234, 0, 0);
        assert_eq!(error(&mut gl), INVALID_ENUM);
        gl.stencil_op(Some(0x0404), [0x1E00, 0x1E00, 0x1234]);
        assert_eq!(error(&mut gl), INVALID_ENUM);
        gl.scissor(1, 2, -3, 4);
        assert_eq!(error(&mut gl), INVALID_VALUE);
        for width in [0.0, -1.0, f32::NAN] {
            gl.line_width(width);
            assert_eq!(error(&mut gl), INVALID_VALUE);
        }
        gl.hint(0x8192, 0x1234);
        assert_eq!(error(&mut gl), INVALID_ENUM);
        gl.hint(0x0C50, 0x1102);
        assert_eq!(error(&mut gl), INVALID_ENUM);
        assert_eq!(
            recorder.borrow().commands.len(),
            before + 1,
            "only the valid blendFuncSeparate is recorded"
        );
    }

    #[test]
    fn state_calls_set_what_get_parameter_reads() {
        let (mut gl, _) = context();
        gl.clear_color([2.0, -1.0, 0.25, 1.0]);
        gl.clear_depth(f32::NAN);
        gl.stencil_func(None, 0x0203, 300, 0x0f);
        gl.stencil_mask(Some(0x0405), 0x0f);
        gl.sample_coverage(2.0, true);
        gl.polygon_offset(f32::NAN, f32::INFINITY);
        gl.line_width(3.5);
        assert_eq!(error(&mut gl), 0);
        assert_eq!(
            gl.parameter(0x0C22),
            Param::Float32Array(vec![2.0, -1.0, 0.25, 1.0])
        );
        assert_eq!(gl.parameter(0x0B73), Param::Float(0.0));
        assert_eq!(gl.parameter(0x0B97), Param::Int(255), "STENCIL_REF");
        assert_eq!(gl.parameter(0x8CA3), Param::Int(255), "STENCIL_BACK_REF");
        assert_eq!(gl.parameter(0x0B98), Param::Int(i64::from(u32::MAX)));
        assert_eq!(gl.parameter(0x8CA5), Param::Int(15));
        assert_eq!(gl.parameter(0x80AA), Param::Float(1.0));
        assert_eq!(gl.parameter(0x80AB), Param::Bool(true));
        assert_eq!(gl.parameter(0x8038), Param::Float(0.0));
        assert_eq!(gl.parameter(0x2A00), Param::Float(f64::INFINITY));
        assert_eq!(gl.parameter(0x0B21), Param::Float(3.5));
        assert_eq!(gl.parameter(0x0C10), Param::Int32Array(vec![0, 0, 64, 64]));
    }

    /// `clearBuffer*` on the drawing buffer (probe case
    /// `clear-buffer-calls`).
    #[test]
    fn clear_buffer_rules() {
        let (mut gl, recorder) = context();
        let float = |v: &[f32]| ClearInput::Float(Some(v.to_vec()));
        let cases: Vec<(u32, i32, ClearInput, u32)> = vec![
            (0x1800, 0, float(&[1.0, 0.0, 0.0, 1.0]), 0),
            (0x1800, 0, float(&[1.0, 0.0, 0.0]), INVALID_VALUE),
            (0x1800, 0, ClearInput::Float(None), INVALID_VALUE),
            (0x1800, 1, float(&[1.0; 4]), 0),
            (0x1800, -1, float(&[1.0; 4]), INVALID_VALUE),
            (0x1800, 6, float(&[1.0; 4]), INVALID_VALUE),
            (0x1801, 1, float(&[0.5]), INVALID_VALUE),
            (0x1801, 0, float(&[]), INVALID_VALUE),
            (0x1802, 0, float(&[1.0]), INVALID_ENUM),
            (0x1234, 7, float(&[1.0]), INVALID_ENUM),
            (
                0x1800,
                0,
                ClearInput::Int(Some(vec![1; 4])),
                INVALID_OPERATION,
            ),
            (0x1802, 0, ClearInput::Int(Some(vec![3])), 0),
            (0x1801, 0, ClearInput::Int(Some(vec![3])), INVALID_ENUM),
            (
                0x1800,
                0,
                ClearInput::Uint(Some(vec![1; 4])),
                INVALID_OPERATION,
            ),
            (0x84F9, 0, ClearInput::DepthStencil(0.5, 3), 0),
            (0x84F9, 1, ClearInput::DepthStencil(0.5, 3), INVALID_VALUE),
            (0x1800, 0, ClearInput::DepthStencil(0.5, 3), INVALID_ENUM),
        ];
        for (i, (buffer, drawbuffer, input, code)) in cases.into_iter().enumerate() {
            gl.clear_buffer(buffer, drawbuffer, input);
            assert_eq!(error(&mut gl), code, "case {i}");
        }
        let records = recorder.borrow().commands_of(1);
        let clears = records
            .iter()
            .filter(|c| c.starts_with("ClearBuffer"))
            .count();
        // Draw buffer 1 of the drawing buffer is NONE: nothing recorded.
        assert_eq!(clears, 3, "{records:?}");
    }
}
