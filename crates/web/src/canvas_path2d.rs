//! `Path2D` (HTML "path objects",
//! <https://html.spec.whatwg.org/multipage/canvas.html#path2d-objects>) and
//! the radii of `roundRect`.

use std::rc::Rc;

use swb_canvas::{Matrix, Path2d, PathCommand, Radii, corner_radii};
use swb_js::{Gc, GenericData, Object, Runtime, Tracer, Value};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::DOMMatrix2DInit;
use crate::state::{WebState, engine_mut};

/// The data of a `Path2D` object. A draw shares the path; a change after a
/// draw copies it only while the draw holds it.
struct PathData(Rc<Path2d>);

impl GenericData for PathData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        size_of::<PathData>() + self.0.heap_bytes()
    }
}

/// The path of a value that is a `Path2D`, `None` for another value.
pub(crate) fn path_of(rt: &Runtime, value: Value) -> Option<Rc<Path2d>> {
    if !rt.implements(value, g::PATH2_D) {
        return None;
    }
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(value)? else {
        return None;
    };
    rt.heap()
        .generic::<PathData>(handle)
        .ok()
        .map(|data| Rc::clone(&data.0))
}

/// The path of the `Path2D` that `this` is.
fn path_of_this(rt: &Runtime, this: &Platform) -> Option<Rc<Path2d>> {
    let swb_js::HostData::Generic(handle) = this.data else {
        return None;
    };
    rt.heap()
        .generic::<PathData>(handle)
        .ok()
        .map(|data| Rc::clone(&data.0))
}

/// Adds commands to the path of `this` and charges the memory to the heap.
fn add(rt: &mut Runtime, this: Platform, f: impl FnOnce(&mut Path2d)) -> b::Result<()> {
    let swb_js::HostData::Generic(handle) = this.data else {
        return Err(b::glue::illegal_invocation());
    };
    rt.heap_mut()
        .generic_resized::<PathData, _>(handle, |data| f(Rc::make_mut(&mut data.0)))
        .map_err(|_| b::glue::illegal_invocation())?;
    Ok(())
}

fn push(rt: &mut Runtime, this: Platform, command: PathCommand) -> b::Result<()> {
    rt.check_time()?;
    add(rt, this, |path| path.push(command))
}

/// True if all numbers are finite.
fn finite(values: &[f64]) -> bool {
    values.iter().all(|v| v.is_finite())
}

/// A corner radius of `roundRect`: a number (`.2` is false), or a
/// `DOMPointInit` (`.2` is true; so `undefined` and `null` are the point 0,
/// 0, measured).
fn read_radius(rt: &mut Runtime, value: Value) -> b::Result<(f64, f64, bool)> {
    if matches!(value, Value::Undefined | Value::Null) {
        return Ok((0.0, 0.0, true));
    }
    let Value::Object(object) = value else {
        let r = b::convert::unrestricted_double(rt, value)?;
        return Ok((r, r, false));
    };
    let member = |rt: &mut Runtime, name: &str| -> b::Result<f64> {
        let key = rt.key_from_str(name)?;
        let v = rt.get_key(object.into(), key)?;
        if v.is_undefined() {
            return Ok(0.0);
        }
        b::convert::unrestricted_double(rt, v)
    };
    Ok((member(rt, "x")?, member(rt, "y")?, true))
}

/// The `RangeError` of a negative radius.
fn negative_radius((x, y, point): (f64, f64, bool)) -> Exception {
    let text = match (point, x < 0.0 && x.is_finite()) {
        (false, _) => format!("Radius value {x} is negative."),
        (true, true) => format!("X-radius value {x} is negative."),
        (true, false) => format!("Y-radius value {y} is negative."),
    };
    Exception::range_error(text)
}

/// The `radii` of `roundRect` (a radius or a sequence of 1 to 4 radii) for
/// the rectangle `rect`. The order of the checks is Chromium's (measured):
/// another count than 1 to 4 is a `RangeError` always; a negative radius is
/// one only if the rectangle's numbers are finite; `None` (the call does
/// nothing) for a number of the rectangle or a radius that is not finite.
pub(crate) fn read_radii(
    rt: &mut Runtime,
    value: Value,
    rect: [f64; 4],
) -> b::Result<Option<Radii>> {
    let mut list = Vec::new();
    if value.is_undefined() {
        list.push((0.0, 0.0, false));
    } else if matches!(value, Value::Object(_))
        && let Some(method) = b::convert::iterator_method(rt, value)?
    {
        list = b::convert::sequence_from_method(rt, value, method, |rt, item| {
            rt.check_time()?;
            read_radius(rt, item)
        })?;
    } else {
        list.push(read_radius(rt, value)?);
    }
    let pairs: Vec<(f64, f64)> = list.iter().map(|r| (r.0, r.1)).collect();
    let count = pairs.len();
    let Some(radii) = corner_radii(&pairs) else {
        return Err(Exception::range_error(format!(
            "{count} radii provided. Between one and four radii are necessary."
        )));
    };
    if !finite(&rect) {
        return Ok(None);
    }
    // A radius of minus infinity is "not finite", not "negative".
    let negative = |v: f64| v < 0.0 && v.is_finite();
    if let Some(r) = list.iter().find(|r| negative(r.0) || negative(r.1)) {
        return Err(negative_radius(*r));
    }
    // A radius that is not finite as a `float` is not drawn either.
    let limit = f64::from(f32::MAX);
    if pairs.iter().any(|r| !(r.0 <= limit && r.1 <= limit)) {
        return Ok(None);
    }
    Ok(Some(radii))
}

impl g::path2_d::Path2DImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, path: Value) -> b::Result<Gc<Object>> {
        let mut new = Rc::new(Path2d::new());
        if !path.is_undefined() {
            cx.rt.check_time()?;
            if let Some(other) = path_of(cx.rt, path) {
                // Shared until one of the two paths changes.
                new = other;
            } else {
                let data = b::convert::dom_string(cx.rt, path)?;
                cx.rt.check_time()?;
                let new = Rc::make_mut(&mut new);
                for command in engine_mut(cx.rt)?.svg_path(&data) {
                    new.push(command);
                }
                cx.rt.check_time()?;
            }
        }
        let realm = cx.realm();
        let data = cx.rt.alloc_host_data(PathData(new))?;
        Ok(cx.rt.new_host_object(realm, g::PATH2_D, data)?)
    }

    fn add_path(
        cx: &mut Cx<'_>,
        this: Platform,
        path: Value,
        transform: DOMMatrix2DInit,
    ) -> b::Result<()> {
        let [m11, m12, m21, m22, dx, dy] = crate::dom_matrix::values_of_2d_init(&transform)?;
        let Some(other) = path_of(cx.rt, path) else {
            return Err(Exception::type_error(
                "parameter 1 is not of type 'Path2D'.",
            ));
        };
        cx.rt.check_time()?;
        // Past the limit nothing is added: do not copy the path (`other` can
        // be the path itself, which makes `Rc::make_mut` copy it).
        if path_of_this(cx.rt, &this).is_some_and(|p| p.add_path_overflows(other.commands().len()))
        {
            log::debug!("addPath: the Path2D is full");
            return Ok(());
        }
        add(cx.rt, this, |p| {
            p.add_path(other.commands(), &Matrix::new(m11, m12, m21, m22, dx, dy));
        })
    }

    fn close_path(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        push(cx.rt, this, PathCommand::Close)
    }

    fn move_to(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64) -> b::Result<()> {
        push(cx.rt, this, PathCommand::MoveTo(x, y))
    }

    fn line_to(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64) -> b::Result<()> {
        push(cx.rt, this, PathCommand::LineTo(x, y))
    }

    fn quadratic_curve_to(
        cx: &mut Cx<'_>,
        this: Platform,
        cpx: f64,
        cpy: f64,
        x: f64,
        y: f64,
    ) -> b::Result<()> {
        push(cx.rt, this, PathCommand::Quad(cpx, cpy, x, y))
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
        push(
            cx.rt,
            this,
            PathCommand::Cubic(cp1x, cp1y, cp2x, cp2y, x, y),
        )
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
        if finite(&[x1, y1, x2, y2, radius]) && radius < 0.0 {
            return Err(negative(radius));
        }
        push(cx.rt, this, PathCommand::ArcTo((x1, y1), (x2, y2), radius))
    }

    fn rect(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64, w: f64, h: f64) -> b::Result<()> {
        push(cx.rt, this, PathCommand::Rect(x, y, w, h))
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
        if finite(&[x, y, radius, start_angle, end_angle]) && radius < 0.0 {
            return Err(negative(radius));
        }
        let command = PathCommand::Ellipse(
            (x, y),
            (radius, radius),
            0.0,
            (start_angle, end_angle),
            counterclockwise,
        );
        push(cx.rt, this, command)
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
        let all = [x, y, radius_x, radius_y, rotation, start_angle, end_angle];
        if finite(&all) && radius_x < 0.0 {
            return Err(negative_axis("major-axis ", radius_x));
        }
        if finite(&all) && radius_y < 0.0 {
            return Err(negative_axis("minor-axis ", radius_y));
        }
        let command = PathCommand::Ellipse(
            (x, y),
            (radius_x, radius_y),
            rotation,
            (start_angle, end_angle),
            counterclockwise,
        );
        push(cx.rt, this, command)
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
        if let Some(radii) = read_radii(cx.rt, radii, [x, y, w, h])? {
            push(cx.rt, this, PathCommand::RoundRect((x, y, w, h), radii))?;
        }
        Ok(())
    }
}

/// The `IndexSizeError` of a negative radius.
fn negative(radius: f64) -> Exception {
    negative_axis("", radius)
}

/// The `IndexSizeError` of a negative radius of an ellipse (`what` names
/// the axis).
fn negative_axis(what: &str, radius: f64) -> Exception {
    Exception::dom(
        "IndexSizeError",
        format!("The {what}radius provided ({radius}) is negative."),
    )
}
