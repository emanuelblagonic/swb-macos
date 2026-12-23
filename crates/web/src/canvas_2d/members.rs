//! The members of the two 2D context interfaces: the canvas element's
//! `CanvasRenderingContext2D` and `OffscreenCanvas`'s
//! `OffscreenCanvasRenderingContext2D` have the same ones, which differ only
//! in the `canvas` attribute.

use std::rc::Rc;

use swb_canvas::{
    Canvas, Composite, FontKerning, Gradient, Length, LineCap, LineJoin, Matrix, Quality,
    TextAlign, TextBaseline, TextDirection, TextRendering,
};
use swb_js::{Gc, NativeCall, NativeReturn, Object, Runtime, Value, VmResult};

use super::styles::{Which, get_style, new_gradient, set_style};
use super::{
    attributes_of, data_of, draw_image, effects, fill_text, image_bytes, negative_radius,
    new_image_data, path_members, pattern, put, set_font, side, with_canvas,
};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{
    CanvasDirection, CanvasFontKerning, CanvasFontStretch, CanvasFontVariantCaps, CanvasLineCap,
    CanvasLineJoin, CanvasRenderingContext2DSettings, CanvasTextAlign, CanvasTextBaseline,
    CanvasTextRendering, DOMMatrix2DInit, ImageDataSettings, ImageSmoothingQuality,
    PredefinedColorSpace,
};
use crate::state::WebState;

macro_rules! context_members {
    ($trait:path, { $($canvas:item)* }) => {
        impl $trait for WebState {
            $($canvas)*

    fn global_alpha(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().global_alpha)
    }

    fn set_global_alpha(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.set_global_alpha(value))
    }

    fn global_composite_operation(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| c.state().composite.name().to_owned())
    }

    fn set_global_composite_operation(
        cx: &mut Cx<'_>,
        this: Platform,
        value: String,
    ) -> b::Result<()> {
        if let Some(op) = Composite::from_name(&value) {
            with_canvas(cx.rt, this, |c| c.state_mut().composite = op)?;
        }
        Ok(())
    }

    fn image_smoothing_enabled(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        with_canvas(cx.rt, this, |c| c.state().smoothing)
    }

    fn set_image_smoothing_enabled(cx: &mut Cx<'_>, this: Platform, value: bool) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.state_mut().smoothing = value)
    }

    fn image_smoothing_quality(
        cx: &mut Cx<'_>,
        this: Platform,
    ) -> b::Result<ImageSmoothingQuality> {
        with_canvas(cx.rt, this, |c| match c.state().smoothing_quality {
            Quality::Low => ImageSmoothingQuality::Low,
            Quality::Medium => ImageSmoothingQuality::Medium,
            Quality::High => ImageSmoothingQuality::High,
        })
    }

    fn set_image_smoothing_quality(
        cx: &mut Cx<'_>,
        this: Platform,
        value: ImageSmoothingQuality,
    ) -> b::Result<()> {
        let quality = match value {
            ImageSmoothingQuality::Low => Quality::Low,
            ImageSmoothingQuality::Medium => Quality::Medium,
            ImageSmoothingQuality::High => Quality::High,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().smoothing_quality = quality)
    }

    fn fill_style(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        get_style(rt, call, Which::Fill)
    }

    fn set_fill_style(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        set_style(rt, call, Which::Fill)
    }

    fn stroke_style(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        get_style(rt, call, Which::Stroke)
    }

    fn set_stroke_style(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        set_style(rt, call, Which::Stroke)
    }

    // ----- line styles -----

    fn line_width(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().line.width())
    }

    fn set_line_width(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.state_mut().line.set_width(value))
    }

    fn line_cap(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasLineCap> {
        with_canvas(cx.rt, this, |c| match c.state().line.cap {
            LineCap::Butt => CanvasLineCap::Butt,
            LineCap::Round => CanvasLineCap::Round,
            LineCap::Square => CanvasLineCap::Square,
        })
    }

    fn set_line_cap(cx: &mut Cx<'_>, this: Platform, value: CanvasLineCap) -> b::Result<()> {
        let cap = match value {
            CanvasLineCap::Butt => LineCap::Butt,
            CanvasLineCap::Round => LineCap::Round,
            CanvasLineCap::Square => LineCap::Square,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().line.cap = cap)
    }

    fn line_join(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasLineJoin> {
        with_canvas(cx.rt, this, |c| match c.state().line.join {
            LineJoin::Miter => CanvasLineJoin::Miter,
            LineJoin::Round => CanvasLineJoin::Round,
            LineJoin::Bevel => CanvasLineJoin::Bevel,
        })
    }

    fn set_line_join(cx: &mut Cx<'_>, this: Platform, value: CanvasLineJoin) -> b::Result<()> {
        let join = match value {
            CanvasLineJoin::Miter => LineJoin::Miter,
            CanvasLineJoin::Round => LineJoin::Round,
            CanvasLineJoin::Bevel => LineJoin::Bevel,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().line.join = join)
    }

    fn miter_limit(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().line.miter_limit())
    }

    fn set_miter_limit(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.state_mut().line.set_miter_limit(value))
    }

    fn line_dash_offset(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().line.dash_offset())
    }

    fn set_line_dash_offset(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.state_mut().line.set_dash_offset(value))
    }

    fn set_line_dash(cx: &mut Cx<'_>, this: Platform, segments: Vec<f64>) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.set_line_dash(&segments))
    }

    fn get_line_dash(cx: &mut Cx<'_>, this: Platform) -> b::Result<Vec<f64>> {
        with_canvas(cx.rt, this, |c| c.state().line.dash().to_vec())
    }

    fn stroke_rect(
        cx: &mut Cx<'_>,
        this: Platform,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.stroke_rect(x, y, w, h))
    }


    fn save(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, Canvas::save)
    }

    fn restore(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, Canvas::restore)
    }

    fn reset(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, Canvas::reset)
    }

    fn is_context_lost(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<bool> {
        Ok(false)
    }

    fn scale(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.scale(x, y))
    }

    fn rotate(cx: &mut Cx<'_>, this: Platform, angle: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.rotate(angle))
    }

    fn translate(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.translate(x, y))
    }

    fn transform(
        cx: &mut Cx<'_>,
        this: Platform,
        a: f64,
        b: f64,
        c: f64,
        d: f64,
        e: f64,
        f: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |canvas| {
            canvas.transform(&Matrix::new(a, b, c, d, e, f));
        })
    }

    fn get_transform(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let values = with_canvas(cx.rt, this, |c| c.state().transform.values())?;
        let realm = cx.realm();
        Ok(crate::dom_matrix::new_matrix_2d(cx.rt, realm, values)?)
    }

    fn set_transform_1(
        cx: &mut Cx<'_>,
        this: Platform,
        a: f64,
        b: f64,
        c: f64,
        d: f64,
        e: f64,
        f: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |canvas| {
            canvas.set_transform(&Matrix::new(a, b, c, d, e, f));
        })
    }

    fn set_transform_2(
        cx: &mut Cx<'_>,
        this: Platform,
        transform: DOMMatrix2DInit,
    ) -> b::Result<()> {
        let [a, b, c, d, e, f] = crate::dom_matrix::values_of_2d_init(&transform)?;
        with_canvas(cx.rt, this, |canvas| {
            canvas.set_transform(&Matrix::new(a, b, c, d, e, f));
        })
    }

    fn reset_transform(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.set_transform(&Matrix::IDENTITY))
    }

    fn clear_rect(
        cx: &mut Cx<'_>,
        this: Platform,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.clear_rect(x, y, w, h))
    }

    fn fill_rect(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64, w: f64, h: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.fill_rect(x, y, w, h))
    }


    fn create_linear_gradient(
        cx: &mut Cx<'_>,
        this: Platform,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    ) -> b::Result<Gc<Object>> {
        new_gradient(cx, this, Gradient::linear(x0, y0, x1, y1))
    }

    /// A negative radius is an `IndexSizeError`.
    fn create_radial_gradient(
        cx: &mut Cx<'_>,
        this: Platform,
        x0: f64,
        y0: f64,
        r0: f64,
        x1: f64,
        y1: f64,
        r1: f64,
    ) -> b::Result<Gc<Object>> {
        for r in [r0, r1] {
            if r < 0.0 {
                return Err(negative_radius("", r));
            }
        }
        new_gradient(cx, this, Gradient::radial(x0, y0, r0, x1, y1, r1))
    }

    fn create_conic_gradient(
        cx: &mut Cx<'_>,
        this: Platform,
        start_angle: f64,
        x: f64,
        y: f64,
    ) -> b::Result<Gc<Object>> {
        new_gradient(cx, this, Gradient::conic(start_angle, x, y))
    }





    // ----- text -----

    fn font(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| c.state().text.font.text.clone())
    }

    fn set_font(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set_font(cx.rt, this, &value)
    }

    fn text_align(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasTextAlign> {
        with_canvas(cx.rt, this, |c| match c.state().text.align {
            TextAlign::Start => CanvasTextAlign::Start,
            TextAlign::End => CanvasTextAlign::End,
            TextAlign::Left => CanvasTextAlign::Left,
            TextAlign::Right => CanvasTextAlign::Right,
            TextAlign::Center => CanvasTextAlign::Center,
        })
    }

    fn set_text_align(cx: &mut Cx<'_>, this: Platform, value: CanvasTextAlign) -> b::Result<()> {
        let align = match value {
            CanvasTextAlign::Start => TextAlign::Start,
            CanvasTextAlign::End => TextAlign::End,
            CanvasTextAlign::Left => TextAlign::Left,
            CanvasTextAlign::Right => TextAlign::Right,
            CanvasTextAlign::Center => TextAlign::Center,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().text.align = align)
    }

    fn text_baseline(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasTextBaseline> {
        with_canvas(cx.rt, this, |c| match c.state().text.baseline {
            TextBaseline::Top => CanvasTextBaseline::Top,
            TextBaseline::Hanging => CanvasTextBaseline::Hanging,
            TextBaseline::Middle => CanvasTextBaseline::Middle,
            TextBaseline::Alphabetic => CanvasTextBaseline::Alphabetic,
            TextBaseline::Ideographic => CanvasTextBaseline::Ideographic,
            TextBaseline::Bottom => CanvasTextBaseline::Bottom,
        })
    }

    fn set_text_baseline(
        cx: &mut Cx<'_>,
        this: Platform,
        value: CanvasTextBaseline,
    ) -> b::Result<()> {
        let baseline = match value {
            CanvasTextBaseline::Top => TextBaseline::Top,
            CanvasTextBaseline::Hanging => TextBaseline::Hanging,
            CanvasTextBaseline::Middle => TextBaseline::Middle,
            CanvasTextBaseline::Alphabetic => TextBaseline::Alphabetic,
            CanvasTextBaseline::Ideographic => TextBaseline::Ideographic,
            CanvasTextBaseline::Bottom => TextBaseline::Bottom,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().text.baseline = baseline)
    }

    fn direction(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasDirection> {
        with_canvas(cx.rt, this, |c| match c.state().text.direction {
            TextDirection::Ltr => CanvasDirection::Ltr,
            TextDirection::Rtl => CanvasDirection::Rtl,
            TextDirection::Inherit => CanvasDirection::Inherit,
        })
    }

    fn set_direction(cx: &mut Cx<'_>, this: Platform, value: CanvasDirection) -> b::Result<()> {
        let direction = match value {
            CanvasDirection::Ltr => TextDirection::Ltr,
            CanvasDirection::Rtl => TextDirection::Rtl,
            CanvasDirection::Inherit => TextDirection::Inherit,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().text.direction = direction)
    }




    fn close_path(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, Canvas::close_path)
    }

    fn move_to(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.move_to(x, y))
    }

    fn line_to(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.line_to(x, y))
    }

    fn quadratic_curve_to(
        cx: &mut Cx<'_>,
        this: Platform,
        cpx: f64,
        cpy: f64,
        x: f64,
        y: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.quadratic_curve_to(cpx, cpy, x, y))
    }

    fn bezier_curve_to(
        cx: &mut Cx<'_>,
        this: Platform,
        cp1x: f64,
        cp1y: f64,
        cp2x: f64,
        cp2y: f64,
        x: f64,
        y: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| {
            c.bezier_curve_to(cp1x, cp1y, cp2x, cp2y, x, y);
        })
    }

    fn arc_to(
        cx: &mut Cx<'_>,
        this: Platform,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        radius: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.arc_to((x1, y1), (x2, y2), radius))?
            .map_err(|_| negative_radius("", radius))
    }

    fn rect(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64, w: f64, h: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.rect(x, y, w, h))
    }

    fn arc(
        cx: &mut Cx<'_>,
        this: Platform,
        x: f64,
        y: f64,
        radius: f64,
        start_angle: f64,
        end_angle: f64,
        counterclockwise: bool,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| {
            c.arc((x, y), radius, (start_angle, end_angle), counterclockwise)
        })?
        .map_err(|_| negative_radius("", radius))
    }

    fn ellipse(
        cx: &mut Cx<'_>,
        this: Platform,
        x: f64,
        y: f64,
        radius_x: f64,
        radius_y: f64,
        rotation: f64,
        start_angle: f64,
        end_angle: f64,
        counterclockwise: bool,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| {
            c.ellipse(
                (x, y),
                (radius_x, radius_y),
                rotation,
                (start_angle, end_angle),
                counterclockwise,
            )
        })?
        .map_err(|_| {
            if radius_x < 0.0 {
                negative_radius("major-axis ", radius_x)
            } else {
                negative_radius("minor-axis ", radius_y)
            }
        })
    }

    /// `createImageData(sw, sh)`: negative sizes count by their absolute
    /// value.
    fn create_image_data_1(
        cx: &mut Cx<'_>,
        this: Platform,
        sw: i32,
        sh: i32,
        settings: ImageDataSettings,
    ) -> b::Result<Gc<Object>> {
        let _ = data_of(cx.rt, this)?;
        let (w, h) = (side(sw, "width")?, side(sh, "height")?);
        let p3 = settings.color_space == Some(PredefinedColorSpace::DisplayP3);
        new_image_data(cx, w, h, p3)
    }

    fn create_image_data_2(
        cx: &mut Cx<'_>,
        this: Platform,
        image_data: Platform,
    ) -> b::Result<Gc<Object>> {
        let _ = data_of(cx.rt, this)?;
        let Some(pixels) = crate::image_data::pixels_of(cx.rt, image_data.object)? else {
            return Err(Exception::NotOfType("ImageData".into()));
        };
        new_image_data(cx, pixels.width, pixels.height, pixels.display_p3)
    }

    /// `getImageData(sx, sy, sw, sh)`: a negative size flips the rectangle.
    fn get_image_data(
        cx: &mut Cx<'_>,
        this: Platform,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        settings: ImageDataSettings,
    ) -> b::Result<Gc<Object>> {
        // The origin-clean flag comes first (Chromium, measured: a tainted
        // canvas answers `getImageData(0, 0, 0, 1)` with a `SecurityError`,
        // not an `IndexSizeError`).
        if !with_canvas(cx.rt, this, |c| c.origin_clean())? {
            return Err(Exception::security(
                "The canvas has been tainted by cross-origin data.",
            ));
        }
        let (w, h) = (side(sw, "width")?, side(sh, "height")?);
        let x = if sw < 0 {
            i64::from(sx) + i64::from(sw)
        } else {
            i64::from(sx)
        };
        let y = if sh < 0 {
            i64::from(sy) + i64::from(sh)
        } else {
            i64::from(sy)
        };
        let bytes = image_bytes(cx.rt, w, h)?;
        let mut out = Vec::new();
        out.try_reserve_exact(bytes)
            .map_err(|_| Exception::range_error("Out of memory at ImageData creation"))?;
        out.resize(bytes, 0u8);
        with_canvas(cx.rt, this, |c| c.read_pixels(x, y, w, h, &mut out))?;
        let p3 = settings.color_space == Some(PredefinedColorSpace::DisplayP3);
        let realm = cx.realm();
        crate::image_data::create(cx.rt, realm, w, h, p3, out)
    }

    fn put_image_data_1(
        cx: &mut Cx<'_>,
        this: Platform,
        image_data: Platform,
        dx: i32,
        dy: i32,
    ) -> b::Result<()> {
        put(cx, this, image_data, (dx, dy), None)
    }

    fn put_image_data_2(
        cx: &mut Cx<'_>,
        this: Platform,
        image_data: Platform,
        dx: i32,
        dy: i32,
        dirty_x: i32,
        dirty_y: i32,
        dirty_width: i32,
        dirty_height: i32,
    ) -> b::Result<()> {
        put(
            cx,
            this,
            image_data,
            (dx, dy),
            Some((dirty_x, dirty_y, dirty_width, dirty_height)),
        )
    }

    // ----- the hand-written members -----

    fn draw_image(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        draw_image(rt, call)
    }

    fn create_pattern(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        pattern::create_pattern(rt, call)
    }

    fn fill(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        path_members::fill(rt, call)
    }

    fn stroke(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        path_members::stroke(rt, call)
    }

    fn clip(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        path_members::clip(rt, call)
    }

    fn is_point_in_path(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        path_members::is_point_in_path(rt, call)
    }

    fn is_point_in_stroke(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        path_members::is_point_in_stroke(rt, call)
    }

    fn begin_path(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, Canvas::begin_path)
    }

    fn round_rect(
        cx: &mut Cx<'_>,
        this: Platform,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        radii: Value,
    ) -> b::Result<()> {
        let radii = crate::canvas_path2d::read_radii(cx.rt, radii)?;
        if let Some(radii) = radii {
            with_canvas(cx.rt, this, |c| c.round_rect((x, y, w, h), radii))?;
        }
        Ok(())
    }

    fn fill_text(
        cx: &mut Cx<'_>,
        this: Platform,
        text: String,
        x: f64,
        y: f64,
        max_width: Option<f64>,
    ) -> b::Result<()> {
        fill_text(cx.rt, this, &text, (x, y), max_width)
    }

    fn stroke_text(
        cx: &mut Cx<'_>,
        this: Platform,
        text: String,
        x: f64,
        y: f64,
        max_width: Option<f64>,
    ) -> b::Result<()> {
        effects::stroke_text(cx.rt, this, &text, (x, y), max_width)
    }

    fn measure_text(cx: &mut Cx<'_>, this: Platform, text: String) -> b::Result<Gc<Object>> {
        effects::measure_text(cx, this, &text)
    }

    // ----- shadows, filter and text styles -----

    fn shadow_offset_x(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().shadow.dx)
    }

    fn set_shadow_offset_x(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        if value.is_finite() {
            with_canvas(cx.rt, this, |c| c.state_mut().shadow.dx = value)?;
        }
        Ok(())
    }

    fn shadow_offset_y(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().shadow.dy)
    }

    fn set_shadow_offset_y(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        if value.is_finite() {
            with_canvas(cx.rt, this, |c| c.state_mut().shadow.dy = value)?;
        }
        Ok(())
    }

    fn shadow_blur(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().shadow.blur)
    }

    fn set_shadow_blur(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        if value.is_finite() && value >= 0.0 {
            with_canvas(cx.rt, this, |c| c.state_mut().shadow.blur = value)?;
        }
        Ok(())
    }

    fn shadow_color(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        effects::shadow_color(cx.rt, this)
    }

    fn set_shadow_color(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        effects::set_shadow_color(cx.rt, this, &value)
    }

    fn filter(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| c.state().filter.text.to_string())
    }

    fn set_filter(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        effects::set_filter(cx.rt, this, &value)
    }

    fn lang(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| {
            c.state()
                .text
                .style
                .lang
                .as_deref()
                .map_or_else(|| "inherit".to_owned(), str::to_owned)
        })
    }

    fn set_lang(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        let lang = (value != "inherit").then(|| Rc::from(value.as_str()));
        with_canvas(cx.rt, this, |c| c.state_mut().text.style.lang = lang)
    }

    fn letter_spacing(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| c.state().text.style.letter_spacing.text())
    }

    fn set_letter_spacing(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        if let Some(length) = Length::parse(&value) {
            with_canvas(cx.rt, this, |c| c.state_mut().text.style.letter_spacing = length)?;
        }
        Ok(())
    }

    fn word_spacing(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| c.state().text.style.word_spacing.text())
    }

    fn set_word_spacing(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        if let Some(length) = Length::parse(&value) {
            with_canvas(cx.rt, this, |c| c.state_mut().text.style.word_spacing = length)?;
        }
        Ok(())
    }

    fn font_kerning(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasFontKerning> {
        let value = with_canvas(cx.rt, this, |c| c.state().text.style.kerning)?;
        Ok(match value {
            FontKerning::Auto => CanvasFontKerning::Auto,
            FontKerning::Normal => CanvasFontKerning::Normal,
            FontKerning::None => CanvasFontKerning::None,
        })
    }

    fn set_font_kerning(
        cx: &mut Cx<'_>,
        this: Platform,
        value: CanvasFontKerning,
    ) -> b::Result<()> {
        let kerning = match value {
            CanvasFontKerning::Auto => FontKerning::Auto,
            CanvasFontKerning::Normal => FontKerning::Normal,
            CanvasFontKerning::None => FontKerning::None,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().text.style.kerning = kerning)
    }

    fn font_stretch(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasFontStretch> {
        let value = with_canvas(cx.rt, this, |c| c.state().text.style.stretch)?;
        Ok(effects::stretch_of(value.map_or("normal", |s| s.0)))
    }

    fn set_font_stretch(
        cx: &mut Cx<'_>,
        this: Platform,
        value: CanvasFontStretch,
    ) -> b::Result<()> {
        let stretch = effects::stretch_value(value);
        with_canvas(cx.rt, this, |c| c.state_mut().text.style.stretch = Some(stretch))
    }

    fn font_variant_caps(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasFontVariantCaps> {
        let value = with_canvas(cx.rt, this, |c| c.state().text.style.caps)?;
        Ok(effects::caps_of(value))
    }

    fn set_font_variant_caps(
        cx: &mut Cx<'_>,
        this: Platform,
        value: CanvasFontVariantCaps,
    ) -> b::Result<()> {
        let caps = effects::caps_value(value);
        with_canvas(cx.rt, this, |c| c.state_mut().text.style.caps = caps)
    }

    fn text_rendering(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasTextRendering> {
        let value = with_canvas(cx.rt, this, |c| c.state().text.style.rendering)?;
        Ok(match value {
            TextRendering::Auto => CanvasTextRendering::Auto,
            TextRendering::OptimizeSpeed => CanvasTextRendering::OptimizeSpeed,
            TextRendering::OptimizeLegibility => CanvasTextRendering::OptimizeLegibility,
            TextRendering::GeometricPrecision => CanvasTextRendering::GeometricPrecision,
        })
    }

    fn set_text_rendering(
        cx: &mut Cx<'_>,
        this: Platform,
        value: CanvasTextRendering,
    ) -> b::Result<()> {
        let rendering = match value {
            CanvasTextRendering::Auto => TextRendering::Auto,
            CanvasTextRendering::OptimizeSpeed => TextRendering::OptimizeSpeed,
            CanvasTextRendering::OptimizeLegibility => TextRendering::OptimizeLegibility,
            CanvasTextRendering::GeometricPrecision => TextRendering::GeometricPrecision,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().text.style.rendering = rendering)
    }

    fn get_context_attributes(
        cx: &mut Cx<'_>,
        this: Platform,
    ) -> b::Result<CanvasRenderingContext2DSettings> {
        attributes_of(cx.rt, this)
    }
        }
    };
}

context_members!(
    g::canvas_rendering_context2_d::CanvasRenderingContext2DImpl,
    {
        fn canvas(cx: &mut Cx<'_>, this: Platform) -> b::Result<swb_dom::NodeId> {
            data_of(cx.rt, this)?
                .element
                .ok_or_else(b::glue::illegal_invocation)
        }

        fn draw_focus_if_needed(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
            path_members::draw_focus_if_needed(rt, call)
        }
    }
);

context_members!(
    g::offscreen_canvas_rendering_context2_d::OffscreenCanvasRenderingContext2DImpl,
    {
        fn canvas(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
            data_of(cx.rt, this)?
                .offscreen
                .ok_or_else(b::glue::illegal_invocation)
        }
    }
);
