//! `window.open()` (HTML "window open steps",
//! <https://html.spec.whatwg.org/multipage/nav-history-apis.html#window-open-steps>).
//!
//! A new window is another tab of the browser, whose page is separate: the call
//! returns `null`, as with the feature `noopener`, and the new window has no
//! `opener`. A target that names a frame of the page navigates that frame and
//! returns its window.

use swb_js::{Gc, Object};

use crate::bindings::{self as b, Cx, Exception};
use crate::state::{engine_mut, state};

pub(crate) fn open(cx: &mut Cx<'_>, url: &str, target: &str) -> b::Result<Option<Gc<Object>>> {
    // A document that has no window any more.
    if state(cx.rt)?.doc.retired {
        return Ok(None);
    }
    let parsed = if url.is_empty() {
        None
    } else {
        Some(engine_mut(cx.rt)?.parse_url(url).ok_or_else(|| {
            Exception::dom(
                "SyntaxError",
                format!("Unable to open a window with invalid URL '{url}'."),
            )
        })?)
    };
    let source = state(cx.rt)?.doc.frame;
    let own = target.is_empty() || target.eq_ignore_ascii_case("_self");
    let chosen = if own {
        Some(source)
    } else {
        crate::frames::choose(cx.rt, target)?
    };
    if let Some(frame) = chosen {
        if let Some(url) = &parsed {
            if frame == source {
                crate::location::assign_url(cx, url, false)?;
            } else {
                crate::frames::request_navigation(cx.rt, frame, url, source, false)?;
            }
        }
        return Ok(crate::frames::window_of_frame(cx.rt, frame)?);
    }
    let url = parsed.unwrap_or_else(|| "about:blank".to_owned());
    if !url.starts_with("javascript:") {
        let now = state(cx.rt)?.doc.clock.page_now();
        engine_mut(cx.rt)?.open_window(&url, now);
    }
    Ok(None)
}
