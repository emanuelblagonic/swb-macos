//! `HTMLCanvasElement.getContext()` (HTML §4.12.5,
//! <https://html.spec.whatwg.org/multipage/canvas.html#dom-canvas-getcontext>).
//!
//! swb has the 2D context (`2d`, M18 step 2a, ADR 0051: `crate::canvas_2d`),
//! in a build with the Cargo feature `webgl` the WebGL 2 context (`webgl2`,
//! ADR 0060) and the WebGL 1 context (`webgl` and its old name
//! `experimental-webgl`, ADR 0180 section 6; both in `crate::webgl`), and
//! no `bitmaprenderer`, so the method answers `null` for every other
//! context id (`OffscreenCanvas.getContext` is in
//! `crate::canvas_offscreen`):
//! the standard says `null` when the user agent does not support the
//! context type. A canvas has one context: with a 2D context it answers
//! `null` for the WebGL ids, with a WebGL context `null` for `2d` and for
//! the other WebGL version (measured in Chromium, probe case `contexts` of
//! `tools/probes/webgl-design.json` and `webgl1-context` of
//! `tools/probes/webgl-shaders.json`). In a build without the feature, a
//! page that feature-detects WebGL (`MapLibre`, Matomo, Leaflet's
//! `L.Browser.canvas` test of `getContext`) takes its path for a browser
//! without WebGL; this is also what Chromium does when WebGL is off, and
//! the OSM site shows its WebGL message then. The checks of the
//! arguments are Chromium's (measured, probe cases `canvas-2d-context` and
//! `webgl-detection` in `tools/probes/web-osm-gaps.json`): the context id
//! is required and converted to a string; the options are read for `2d`
//! (`alpha`, the settings of `getContextAttributes()`) and ignored for the
//! other ids.
//!
//! `transferControlToOffscreen()` (ADR 0183 section 3) makes the element the
//! placeholder of an `OffscreenCanvas` (`crate::canvas_offscreen`): it gets
//! no context after that, and `width` and `height` cannot be set (the
//! content attributes can; measured in Chrome 159, probe case
//! `offscreen-transfer` of `tools/probes/webgl-complete.json`).

use std::ops::ControlFlow;

use swb_dom::NodeId;
use swb_js::{Gc, Object, Runtime, Value};

use crate::bindings::reflect::UnsignedLimit;
use crate::bindings::{self as b, Cx, Exception};
use crate::events::{DispatchTarget, TrustedEvent, fire_trusted};
use crate::generated as g;
use crate::generated::types::BlobCallback;
use crate::state::{Slot, WebState, side_object};

/// The context ids of WebGL (the WebGL specification: `webgl` and `webgl2`;
/// `experimental-webgl` is the legacy alias that Matomo and older pages
/// try).
fn is_webgl(context_id: &str) -> bool {
    matches!(context_id, "webgl" | "webgl2" | "experimental-webgl")
}

/// The `InvalidStateError` of a new size for a canvas that transferred its
/// control (HTML; the words are Chrome's).
fn check_resizable(cx: &mut Cx<'_>, node: NodeId) -> b::Result<()> {
    if crate::canvas_offscreen::is_placeholder(cx.rt, node)? {
        return Err(Exception::dom(
            "InvalidStateError",
            "Cannot resize canvas after call to transferControlToOffscreen().",
        ));
    }
    Ok(())
}

/// The kinds of context of a canvas element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContextKind {
    TwoD,
    #[cfg(feature = "webgl")]
    WebGl(crate::webgl::Version),
}

/// `InvalidStateError` for a canvas element that transferred its control.
fn check_no_placeholder(rt: &Runtime, node: NodeId) -> b::Result<()> {
    if crate::canvas_offscreen::is_placeholder(rt, node)? {
        return Err(Exception::dom(
            "InvalidStateError",
            "Cannot get context from a canvas that has transferred its control to offscreen.",
        ));
    }
    Ok(())
}

/// The answer of `getContext` for the canvas element `node` when no context
/// is made: its context if it is of the kind `wanted`; `null` for another
/// kind (a canvas has one context, measured in Chromium); an
/// `InvalidStateError` after `transferControlToOffscreen()`. `Continue`: the
/// caller makes the context. It asks before it reads the options and after,
/// because a getter of them can call `getContext` or transfer the canvas.
pub(crate) fn existing_context(
    rt: &mut Runtime,
    node: NodeId,
    wanted: ContextKind,
) -> b::Result<ControlFlow<Option<Gc<Object>>>> {
    check_no_placeholder(rt, node)?;
    if let Some(context) = side_object(rt, node, Slot::Canvas2d)? {
        let context = (wanted == ContextKind::TwoD).then_some(context);
        return Ok(ControlFlow::Break(context));
    }
    #[cfg(feature = "webgl")]
    if let Some(context) = side_object(rt, node, Slot::WebGl)? {
        let version = crate::webgl::context_version(rt, node)?;
        let same = version.is_some_and(|v| wanted == ContextKind::WebGl(v));
        return Ok(ControlFlow::Break(same.then_some(context)));
    }
    Ok(ControlFlow::Continue(()))
}

impl g::html_canvas_element::HTMLCanvasElementImpl for WebState {
    fn width(cx: &mut Cx<'_>, this: NodeId) -> b::Result<u32> {
        b::reflect::get_unsigned_long::<WebState>(cx, this, "width", UnsignedLimit::None, Some(300))
    }

    fn set_width(cx: &mut Cx<'_>, this: NodeId, value: u32) -> b::Result<()> {
        check_resizable(cx, this)?;
        let limit = UnsignedLimit::None;
        b::reflect::set_unsigned_long::<WebState>(cx, this, "width", limit, Some(300), value)
    }

    fn height(cx: &mut Cx<'_>, this: NodeId) -> b::Result<u32> {
        b::reflect::get_unsigned_long::<WebState>(
            cx,
            this,
            "height",
            UnsignedLimit::None,
            Some(150),
        )
    }

    fn set_height(cx: &mut Cx<'_>, this: NodeId, value: u32) -> b::Result<()> {
        check_resizable(cx, this)?;
        let limit = UnsignedLimit::None;
        b::reflect::set_unsigned_long::<WebState>(cx, this, "height", limit, Some(150), value)
    }

    /// `transferControlToOffscreen()` (HTML): the element becomes the
    /// placeholder of a new `OffscreenCanvas` of its size. A canvas with a
    /// context, and one that did this before, is an `InvalidStateError`
    /// (the words are Chrome's).
    fn transfer_control_to_offscreen(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Gc<Object>> {
        if crate::canvas_offscreen::is_placeholder(cx.rt, this)? {
            return Err(Exception::dom(
                "InvalidStateError",
                "Cannot transfer control from a canvas for more than one time.",
            ));
        }
        let has_2d = side_object(cx.rt, this, Slot::Canvas2d)?.is_some();
        #[cfg(feature = "webgl")]
        let has_webgl = crate::webgl::has_context(cx.rt, this)?;
        #[cfg(not(feature = "webgl"))]
        let has_webgl = false;
        if has_2d || has_webgl {
            return Err(Exception::dom(
                "InvalidStateError",
                "Cannot transfer control from a canvas that has a rendering context.",
            ));
        }
        let size = crate::state::dom(cx.rt)?
            .element(this)
            .map_or((300, 150), swb_dom::canvas_size);
        crate::canvas_offscreen::transfer_control(cx, this, size)
    }

    /// For a WebGL context id the canvas gets a `webglcontextcreationerror`
    /// event first, as the WebGL specification says when the context cannot
    /// be created (§5.2.1, "fire a WebGL context event named
    /// `webglcontextcreationerror`", before the method returns `null`):
    /// `MapLibre` listens to it and puts its `type` in the message of its
    /// error, which OpenStreetMap's code reads (`JSON.parse(error.message).type`).
    /// Departure without the feature `webgl`: the event is an `Event`, not a
    /// `WebGLContextEvent` (no such interface then); with it, a WebGL
    /// context of either version that cannot be made fires a
    /// `WebGLContextEvent` (`crate::webgl::get_context`).
    fn get_context(
        cx: &mut Cx<'_>,
        this: NodeId,
        context_id: String,
        options: Value,
    ) -> b::Result<Option<Gc<Object>>> {
        if context_id == "2d" {
            return crate::canvas_2d::get_context(cx, this, options);
        }
        #[cfg(feature = "webgl")]
        if is_webgl(&context_id) {
            // `webgl` and its old name `experimental-webgl` are WebGL 1
            // (ADR 0180 section 6).
            let version = if context_id == "webgl2" {
                crate::webgl::Version::WebGl2
            } else {
                crate::webgl::Version::WebGl1
            };
            return crate::webgl::get_context(cx, this, options, version);
        }
        check_no_placeholder(cx.rt, this)?;
        let has_2d = side_object(cx.rt, this, Slot::Canvas2d)?.is_some();
        #[cfg(feature = "webgl")]
        let has_webgl = crate::webgl::has_context(cx.rt, this)?;
        #[cfg(not(feature = "webgl"))]
        let has_webgl = false;
        log::debug!("canvas.getContext({context_id:?}): swb has no such context; null");
        if is_webgl(&context_id) && !has_2d && !has_webgl {
            let event = TrustedEvent {
                cancelable: true,
                ..TrustedEvent::new("webglcontextcreationerror")
            };
            fire_trusted(cx.rt, DispatchTarget::Node(this), &event)?;
        }
        Ok(None)
    }

    /// `toDataURL(type, quality)`: see [`crate::canvas_blob::to_data_url`].
    fn to_data_url(
        cx: &mut Cx<'_>,
        this: NodeId,
        type_: String,
        quality: Value,
    ) -> b::Result<String> {
        crate::canvas_blob::to_data_url(cx, this, &type_, quality)
    }

    /// `toBlob(callback, type, quality)`: see [`crate::canvas_blob::to_blob`].
    fn to_blob(
        cx: &mut Cx<'_>,
        this: NodeId,
        callback: BlobCallback,
        type_: String,
        quality: Value,
    ) -> b::Result<()> {
        crate::canvas_blob::to_blob(cx, this, callback, &type_, quality)
    }
}
