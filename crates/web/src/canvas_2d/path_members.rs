//! `fill`, `stroke`, `clip`, `isPointInPath`, `isPointInStroke` and
//! `drawFocusIfNeeded` of the 2D context, each with its `Path2D` overload
//! (HTML "drawing paths to the canvas",
//! <https://html.spec.whatwg.org/multipage/canvas.html#drawing-paths-to-the-canvas>).

use std::rc::Rc;

use swb_canvas::{Canvas, FillRule, Path2d, PathCommand};
use swb_js::{NativeCall, NativeReturn, Runtime, Value, VmResult};

use super::with_canvas;
use crate::bindings::{self as b, Context, Exception, Platform};
use crate::canvas_path2d::path_of;
use crate::generated as g;

/// Runs the body of a path member with the context of `this`.
fn member(
    rt: &mut Runtime,
    call: &NativeCall,
    name: &'static str,
    body: impl FnOnce(&mut Runtime, Platform) -> b::Result<Value>,
) -> VmResult<NativeReturn> {
    let interface =
        super::this_context(rt, call).map_or("CanvasRenderingContext2D", |(_, name)| name);
    b::glue::run(
        rt,
        call,
        Context::Operation(interface, name),
        g::DOM_EXCEPTION,
        |rt| {
            let (this, _) = super::this_context(rt, call)?;
            body(rt, this)
        },
    )
}

/// The `TypeError` of an argument that must be a `Path2D`.
fn not_a_path() -> Exception {
    Exception::type_error("parameter 1 is not of type 'Path2D'.")
}

/// The fill rule of an argument (`undefined` is `nonzero`).
fn rule(rt: &mut Runtime, value: Value) -> b::Result<FillRule> {
    if value.is_undefined() {
        return Ok(FillRule::NonZero);
    }
    let index = b::convert::enumeration(rt, value, &["nonzero", "evenodd"], "CanvasFillRule")?;
    Ok(if index == 0 {
        FillRule::NonZero
    } else {
        FillRule::EvenOdd
    })
}

/// The leading `Path2D` argument, if there is one, and the index of the next
/// argument.
fn path_argument(rt: &mut Runtime, call: &NativeCall) -> (Option<Rc<Path2d>>, usize) {
    let first = rt.arg(call, 0);
    match path_of(rt, first) {
        Some(path) => (Some(path), 1),
        None => (None, 0),
    }
}

/// `fill(path, fillRule)` and `clip(path, fillRule)`.
fn fill_or_clip(
    rt: &mut Runtime,
    call: &NativeCall,
    name: &'static str,
    with_path: fn(&mut Canvas, &[PathCommand], FillRule),
    current: fn(&mut Canvas, FillRule),
) -> VmResult<NativeReturn> {
    member(rt, call, name, |rt, this| {
        let (path, next) = path_argument(rt, call);
        if path.is_none() && call.argc() >= 2 {
            return Err(not_a_path());
        }
        let value = rt.arg(call, next);
        let rule = rule(rt, value)?;
        with_canvas(rt, this, |c| match &path {
            Some(path) => with_path(c, path.commands(), rule),
            None => current(c, rule),
        })?;
        Ok(Value::Undefined)
    })
}

/// `fill()`.
pub(super) fn fill(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    fill_or_clip(rt, call, "fill", Canvas::fill_path2d, Canvas::fill)
}

/// `clip()`.
pub(super) fn clip(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    fill_or_clip(rt, call, "clip", Canvas::clip_path2d, Canvas::clip)
}

/// `stroke()` and `stroke(path)`.
pub(super) fn stroke(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    member(rt, call, "stroke", |rt, this| {
        let (path, _) = path_argument(rt, call);
        if path.is_none() && call.argc() > 0 {
            return Err(not_a_path());
        }
        with_canvas(rt, this, |c| match &path {
            Some(path) => c.stroke_path2d(path.commands()),
            None => c.stroke(),
        })?;
        Ok(Value::Undefined)
    })
}

/// The two numbers from argument `first`.
fn point(rt: &mut Runtime, call: &NativeCall, first: usize) -> b::Result<(f64, f64)> {
    let x = rt.arg(call, first);
    let x = b::convert::unrestricted_double(rt, x)?;
    let y = rt.arg(call, first + 1);
    let y = b::convert::unrestricted_double(rt, y)?;
    Ok((x, y))
}

/// `isPointInPath(path, x, y, fillRule)`.
pub(super) fn is_point_in_path(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    member(rt, call, "isPointInPath", |rt, this| {
        // With two arguments the form is `(x, y)`, whatever the first is.
        let (path, next) = if call.argc() >= 3 {
            path_argument(rt, call)
        } else {
            (None, 0)
        };
        let count = call.argc();
        if path.is_none() && count >= 4 {
            return Err(not_a_path());
        }
        if count < next + 2 {
            return Err(Exception::type_error(format!(
                "{} arguments required, but only {count} present.",
                next + 2
            )));
        }
        let (x, y) = point(rt, call, next)?;
        let value = rt.arg(call, next + 2);
        let rule = rule(rt, value)?;
        let inside = with_canvas(rt, this, |c| match &path {
            Some(path) => c.is_point_in_path2d(path.commands(), x, y, rule),
            None => c.is_point_in_path(x, y, rule),
        })?;
        Ok(Value::Bool(inside))
    })
}

/// `isPointInStroke(path, x, y)`.
pub(super) fn is_point_in_stroke(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    member(rt, call, "isPointInStroke", |rt, this| {
        let (path, next) = if call.argc() >= 3 {
            path_argument(rt, call)
        } else {
            (None, 0)
        };
        let count = call.argc();
        if path.is_none() && count >= 3 {
            return Err(not_a_path());
        }
        if count < next + 2 {
            return Err(Exception::type_error(format!(
                "{} arguments required, but only {count} present.",
                next + 2
            )));
        }
        let (x, y) = point(rt, call, next)?;
        let inside = with_canvas(rt, this, |c| match &path {
            Some(path) => c.is_point_in_stroke_path2d(path.commands(), x, y),
            None => c.is_point_in_stroke(x, y),
        })?;
        Ok(Value::Bool(inside))
    })
}

/// `drawFocusIfNeeded(element)`: swb draws no focus ring.
pub(super) fn draw_focus_if_needed(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    member(rt, call, "drawFocusIfNeeded", |_, _| Ok(Value::Undefined))
}
