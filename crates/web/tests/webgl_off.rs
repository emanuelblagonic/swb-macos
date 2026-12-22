//! A build without the Cargo feature `webgl` has no WebGL names (ADR 0060
//! section 9): the interfaces with `[SwbFeature=webgl]` do not exist, and
//! `getContext('webgl2')` returns `null` (`osm_gaps_limits.rs` checks the
//! event of the failed context).

#![cfg(not(feature = "webgl"))]
#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use common::{answer, load};

#[test]
fn no_webgl_names() {
    let mut rt = load("<!DOCTYPE html><canvas id=c></canvas>", false);
    let out = answer(
        &mut rt,
        "[typeof WebGL2RenderingContext, typeof WebGLBuffer, typeof WebGLContextEvent, \
         'WebGLObject' in window, Object.getOwnPropertyNames(window).filter(n => n.startsWith('WebGL')).length, \
         document.getElementById('c').getContext('webgl2')]",
    );
    assert_eq!(
        out,
        serde_json::json!(["undefined", "undefined", "undefined", false, 0, null])
    );
}
