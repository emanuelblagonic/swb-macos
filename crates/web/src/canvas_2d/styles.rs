//! The fill and stroke styles of the 2D context: the `fillStyle` and
//! `strokeStyle` members (colors, `CanvasGradient` and `CanvasPattern`
//! objects) and the
//! `CanvasGradient` interface (HTML "the 2D rendering context",
//! <https://html.spec.whatwg.org/multipage/canvas.html#fill-and-stroke-styles>).

use std::rc::Rc;

use swb_canvas::{FillStyle, Gradient, GradientRef, PatternRef};
use swb_dom::NodeId;
use swb_js::{Gc, GenericData, NativeCall, NativeReturn, Object, Runtime, Tracer, Value, VmResult};
use swb_js_text::Str16;
use swb_style::Color;

use super::pattern::pattern_of;
use super::{ContextData, GRADIENTS_PRUNE, data_of, with_canvas};
use crate::bindings::{self as b, Context, Cx, Exception, Platform};
use crate::generated as g;
use crate::state::WebState;

/// The most entries of the cache of parsed `fillStyle` strings of a
/// context; a full cache starts over.
const COLOR_CACHE_ENTRIES: usize = 256;

/// The longest `fillStyle` string that the setter reads without a copy on
/// the heap (a color the game sets is 7 code units).
const SHORT_STRING: usize = 64;

/// The data of a `CanvasGradient` object.
struct GradientData {
    gradient: Rc<Gradient>,
    /// The canvas element that made it (`currentcolor` in a stop is its
    /// color), `None` for an `OffscreenCanvas` (black).
    element: Option<NodeId>,
}

impl GenericData for GradientData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    /// The stops (up to 6.3 MB) count against the script heap, so that many
    /// large gradients end the script at the heap limit.
    fn heap_size(&self) -> usize {
        size_of::<GradientData>() + self.gradient.heap_bytes()
    }
}

// ----- fillStyle -----

/// The fill style of a parsed color: `currentcolor` (alone or in a mix) is
/// the canvas element's `color` now (black if it has no style, also for an
/// `OffscreenCanvas`).
pub(super) fn fill_of(
    rt: &mut Runtime,
    element: Option<NodeId>,
    color: Color,
) -> VmResult<FillStyle> {
    let current = match color {
        Color::Rgba(_) => swb_style::Rgba::BLACK,
        _ => super::element_style(rt, element)?.map_or(swb_style::Rgba::BLACK, |s| s.color),
    };
    let (rgba, text) = swb_style::canvas_color_parts(color, current);
    Ok(FillStyle {
        color: [rgba.r, rgba.g, rgba.b, rgba.a],
        text: text.map(Rc::from),
        gradient: None,
        pattern: None,
    })
}

/// The color of the string `units`: from the cache of the context, else
/// parsed and cached. `None` for an invalid color.
fn cached_color(rt: &mut Runtime, this: Platform, key: &[u8]) -> b::Result<Option<Color>> {
    if let Some(found) = data_of(rt, this)?.colors.get(key) {
        return Ok(*found);
    }
    let text: String = key.iter().map(|&b| char::from(b)).collect();
    let color = swb_style::parse_canvas_color(&text);
    let data = b::glue::generic_data_mut::<ContextData>(rt, this)?;
    if data.colors.len() >= COLOR_CACHE_ENTRIES {
        data.colors.clear();
    }
    data.colors.insert(key.to_vec(), color);
    Ok(color)
}

/// What the setter of `fillStyle` reads of its value.
enum StyleValue {
    /// A Latin-1 string of at most [`SHORT_STRING`] bytes, copied to the
    /// stack.
    Short([u8; SHORT_STRING], usize),
    /// Another value: converted with `ToString`.
    Other(Value),
}

/// The bytes of `value` if it is a short Latin-1 string.
fn style_value(rt: &Runtime, value: Value) -> StyleValue {
    if let Value::String(s) = value
        && let Ok(string) = rt.heap().string(s)
        && let Some(Str16::Latin1(bytes)) = string.as_flat()
        && bytes.len() <= SHORT_STRING
    {
        let mut buffer = [0u8; SHORT_STRING];
        buffer[..bytes.len()].copy_from_slice(bytes);
        return StyleValue::Short(buffer, bytes.len());
    }
    StyleValue::Other(value)
}

/// Which of the two styles of the state: `fillStyle` or `strokeStyle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    Fill,
    Stroke,
}

impl Which {
    /// The member's name.
    fn name(self) -> &'static str {
        match self {
            Which::Fill => "fillStyle",
            Which::Stroke => "strokeStyle",
        }
    }

    /// The style in the drawing state.
    fn style(self, state: &swb_canvas::DrawState) -> &FillStyle {
        match self {
            Which::Fill => &state.fill,
            Which::Stroke => &state.stroke,
        }
    }

    /// The style in the drawing state, to change it.
    fn style_mut(self, state: &mut swb_canvas::DrawState) -> &mut FillStyle {
        match self {
            Which::Fill => &mut state.fill,
            Which::Stroke => &mut state.stroke,
        }
    }
}

/// The setter of `fillStyle` and `strokeStyle` (HTML: a string that parses
/// as a color sets it; anything else is ignored). The common case allocates
/// nothing: a hex color is read from the string's bytes, another short
/// string from the context's cache.
pub(super) fn set_style(
    rt: &mut Runtime,
    call: &NativeCall,
    which: Which,
) -> VmResult<NativeReturn> {
    let interface =
        super::this_context(rt, call).map_or("CanvasRenderingContext2D", |(_, name)| name);
    b::glue::run(
        rt,
        call,
        Context::Setter(interface, which.name()),
        g::DOM_EXCEPTION,
        |rt| {
            let (this, _) = super::this_context(rt, call)?;
            let value = rt.arg(call, 0);
            if let Value::Object(object) = value
                && rt.implements(value, g::CANVAS_GRADIENT)
            {
                set_gradient_style(rt, this, object, which)?;
                return Ok(Value::Undefined);
            }
            if let Value::Object(object) = value
                && rt.implements(value, g::CANVAS_PATTERN)
            {
                set_pattern_style(rt, this, object, which)?;
                return Ok(Value::Undefined);
            }
            let color = match style_value(rt, value) {
                StyleValue::Short(buffer, len) => {
                    let key = &buffer[..len];
                    match std::str::from_utf8(key)
                        .ok()
                        .and_then(swb_style::parse_hex_color)
                    {
                        Some(rgba) => Some(Color::Rgba(rgba)),
                        None => cached_color(rt, this, key)?,
                    }
                }
                StyleValue::Other(value) => {
                    let text = b::convert::dom_string(rt, value)?;
                    swb_style::parse_canvas_color(&text)
                }
            };
            let Some(color) = color else {
                return Ok(Value::Undefined);
            };
            let element = data_of(rt, this)?.element;
            let fill = fill_of(rt, element, color)?;
            with_canvas(rt, this, |canvas| {
                *which.style_mut(canvas.state_mut()) = fill;
            })?;
            Ok(Value::Undefined)
        },
    )
}

/// The getter of `fillStyle` and `strokeStyle`: `#rrggbb` for an opaque
/// color, else `rgba(...)`, or the CSS form of a wide color; the object of a
/// gradient.
pub(super) fn get_style(
    rt: &mut Runtime,
    call: &NativeCall,
    which: Which,
) -> VmResult<NativeReturn> {
    let interface =
        super::this_context(rt, call).map_or("CanvasRenderingContext2D", |(_, name)| name);
    b::glue::run(
        rt,
        call,
        Context::Getter(interface, which.name()),
        g::DOM_EXCEPTION,
        |rt| {
            let (this, _) = super::this_context(rt, call)?;
            let fill = with_canvas(rt, this, |canvas| which.style(canvas.state()).clone())?;
            if let Some(gradient) = &fill.gradient
                && let Some(object) = data_of(rt, this)?.gradients.get(&gradient.id())
            {
                return Ok(Value::Object(*object));
            }
            if let Some(pattern) = &fill.pattern
                && let Some(object) = data_of(rt, this)?.patterns.get(&pattern.id())
            {
                return Ok(Value::Object(*object));
            }
            let [r, g, b, a] = fill.color;
            let text = fill.text.as_deref().map_or_else(
                || swb_style::canvas_color_text(swb_style::Rgba::new(r, g, b, a)),
                str::to_owned,
            );
            Ok(b::to_js::string(rt, &text)?)
        },
    )
}

// ----- gradients -----

/// The gradient of a `CanvasGradient` object.
fn gradient_of(rt: &Runtime, object: Gc<Object>) -> Option<Rc<Gradient>> {
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(object.into())? else {
        return None;
    };
    rt.heap()
        .generic::<GradientData>(handle)
        .ok()
        .map(|data| Rc::clone(&data.gradient))
}

/// `fillStyle = gradient` (or `strokeStyle`): the state holds the gradient,
/// the context remembers the object for the getter.
fn set_gradient_style(
    rt: &mut Runtime,
    this: Platform,
    object: Gc<Object>,
    which: Which,
) -> b::Result<()> {
    let Some(gradient) = gradient_of(rt, object) else {
        return Err(b::glue::illegal_invocation());
    };
    let reference = GradientRef(gradient);
    let id = reference.id();
    with_canvas(rt, this, |canvas| {
        let fill = which.style_mut(canvas.state_mut());
        fill.gradient = Some(reference);
        fill.pattern = None;
        fill.text = None;
    })?;
    remember_gradient(rt, this, id, object)
}

/// Records `object` as the object of the gradient `id`. When the table has
/// grown to its limit, the entries of gradients that no state holds are
/// dropped (the limit then doubles the size that is left, so a loop that
/// makes a gradient per frame prunes in constant time on average).
fn remember_gradient(
    rt: &mut Runtime,
    this: Platform,
    id: usize,
    object: Gc<Object>,
) -> b::Result<()> {
    let data = b::glue::generic_data_mut::<ContextData>(rt, this)?;
    data.gradients.insert(id, object);
    if data.gradients.len() < data.gradients_limit {
        return Ok(());
    }
    // The walk of the save stack costs as much as the stack is deep; the
    // doubling limit makes it rare.
    let live = with_canvas(rt, this, |canvas| canvas.gradient_ids())?;
    let data = b::glue::generic_data_mut::<ContextData>(rt, this)?;
    data.gradients.retain(|id, _| live.contains(id));
    data.gradients_limit = (data.gradients.len() * 2).max(GRADIENTS_PRUNE);
    Ok(())
}

/// `fillStyle = pattern` (or `strokeStyle`). A pattern of another origin's
/// image makes the canvas not origin-clean (HTML).
fn set_pattern_style(
    rt: &mut Runtime,
    this: Platform,
    object: Gc<Object>,
    which: Which,
) -> b::Result<()> {
    let Some(pattern) = pattern_of(rt, object) else {
        return Err(b::glue::illegal_invocation());
    };
    let reference = PatternRef(pattern);
    let id = reference.id();
    let clean = reference.0.origin_clean();
    with_canvas(rt, this, |canvas| {
        if !clean {
            canvas.taint();
        }
        let fill = which.style_mut(canvas.state_mut());
        fill.pattern = Some(reference);
        fill.gradient = None;
        fill.text = None;
    })?;
    remember_pattern(rt, this, id, object)
}

/// Records `object` as the object of the pattern `id` (see
/// [`remember_gradient`]).
fn remember_pattern(
    rt: &mut Runtime,
    this: Platform,
    id: usize,
    object: Gc<Object>,
) -> b::Result<()> {
    let data = b::glue::generic_data_mut::<ContextData>(rt, this)?;
    data.patterns.insert(id, object);
    if data.patterns.len() < data.patterns_limit {
        return Ok(());
    }
    prune_patterns(rt, this)
}

/// Drops the objects of the patterns that no state holds any more.
pub(super) fn prune_patterns(rt: &mut Runtime, this: Platform) -> b::Result<()> {
    let live = with_canvas(rt, this, |canvas| canvas.pattern_ids())?;
    let data = b::glue::generic_data_mut::<ContextData>(rt, this)?;
    data.patterns.retain(|id, _| live.contains(id));
    data.patterns_limit = (data.patterns.len() * 2).max(GRADIENTS_PRUNE);
    Ok(())
}

/// A `CanvasGradient` object for `gradient`.
pub(super) fn new_gradient(
    cx: &mut Cx<'_>,
    this: Platform,
    gradient: Rc<Gradient>,
) -> b::Result<Gc<Object>> {
    let element = data_of(cx.rt, this)?.element;
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(GradientData { gradient, element })?;
    Ok(cx.rt.new_host_object(realm, g::CANVAS_GRADIENT, data)?)
}

impl g::canvas_gradient::CanvasGradientImpl for WebState {
    /// `addColorStop(offset, color)`: an offset outside 0 to 1 is an
    /// `IndexSizeError`, a color that does not parse a `SyntaxError`
    /// (Chromium's order and messages, measured).
    fn add_color_stop(
        cx: &mut Cx<'_>,
        this: Platform,
        offset: f64,
        color: String,
    ) -> b::Result<()> {
        let data = b::glue::generic_data::<GradientData>(cx.rt, this)?;
        let (gradient, element) = (Rc::clone(&data.gradient), data.element);
        if !(0.0..=1.0).contains(&offset) {
            return Err(Exception::dom(
                "IndexSizeError",
                format!("The provided value ({offset}) is outside the range (0.0, 1.0)."),
            ));
        }
        let Some(parsed) = swb_style::parse_canvas_color(&color) else {
            return Err(Exception::dom(
                "SyntaxError",
                format!("The value provided ('{color}') could not be parsed as a color."),
            ));
        };
        let fill = fill_of(cx.rt, element, parsed)?;
        // The stops grow with each call: charge the growth to the heap now,
        // not at the next collection.
        let swb_js::HostData::Generic(handle) = this.data else {
            return Err(b::glue::illegal_invocation());
        };
        cx.rt
            .heap_mut()
            .generic_resized::<GradientData, _>(handle, |_| {
                gradient.add_color_stop(offset, fill.color);
            })
            .map_err(|_| b::glue::illegal_invocation())?;
        Ok(())
    }
}
