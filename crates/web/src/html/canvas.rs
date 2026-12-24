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
//! other ids. `getContext` is the only member of the
//! `HTMLCanvasElement` prototype besides the reflected `width` and `height`.

use swb_dom::NodeId;
use swb_js::{Gc, Object, Value};

use crate::bindings::{self as b, Cx};
use crate::events::{DispatchTarget, TrustedEvent, fire_trusted};
use crate::generated as g;
use crate::state::WebState;

/// The context ids of WebGL (the WebGL specification: `webgl` and `webgl2`;
/// `experimental-webgl` is the legacy alias that Matomo and older pages
/// try).
fn is_webgl(context_id: &str) -> bool {
    matches!(context_id, "webgl" | "webgl2" | "experimental-webgl")
}

impl g::html_canvas_element::HTMLCanvasElementImpl for WebState {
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
        let has_2d =
            crate::state::side_object(cx.rt, this, crate::state::Slot::Canvas2d)?.is_some();
        #[cfg(feature = "webgl")]
        let has_webgl = crate::webgl::has_context(cx.rt, this)?;
        #[cfg(not(feature = "webgl"))]
        let has_webgl = false;
        if context_id == "2d" {
            // A canvas has one kind of context (measured in Chromium:
            // `getContext('2d')` after `'webgl2'` is `null`).
            if has_webgl {
                return Ok(None);
            }
            return crate::canvas_2d::get_context(cx, this, options);
        }
        #[cfg(feature = "webgl")]
        if is_webgl(&context_id) {
            // `webgl` and its old name `experimental-webgl` are WebGL 1
            // (ADR 0180 section 6). A canvas has one context: the other
            // version is `null` then (measured in Chromium).
            let version = if context_id == "webgl2" {
                crate::webgl::Version::WebGl2
            } else {
                crate::webgl::Version::WebGl1
            };
            let other = crate::webgl::context_version(cx.rt, this)?.is_some_and(|v| v != version);
            if has_2d || other {
                return Ok(None);
            }
            return crate::webgl::get_context(cx, this, options, version);
        }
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
        callback: crate::generated::types::BlobCallback,
        type_: String,
        quality: Value,
    ) -> b::Result<()> {
        crate::canvas_blob::to_blob(cx, this, callback, &type_, quality)
    }
}
