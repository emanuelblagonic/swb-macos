//! `window.open()` (HTML "window open steps",
//! <https://html.spec.whatwg.org/multipage/nav-history-apis.html#window-open-steps>;
//! ADR 0071).
//!
//! A new window is another tab of the browser. The call returns its `WindowProxy` at once
//! and the page opens the tab after the task; the document there is `about:blank` until
//! the load. With `noopener` or `noreferrer`, and where the front end has no tabs, the
//! result is `null`. A target that names a frame of the page, or a window that the page
//! knows, navigates that one and returns it.

use swb_js::{Gc, Object};

use crate::OpenWindow;
use crate::bindings::{self as b, Cx, Exception};
use crate::state::{engine_mut, state};

/// True if the `features` have `wanted`, `noopener` or `noreferrer`: no others count here
/// (<https://html.spec.whatwg.org/multipage/nav-history-apis.html#concept-window-open-features-tokenize>).
fn has_feature(features: &str, wanted: &str) -> bool {
    let space = |c: char| c.is_ascii_whitespace();
    let separator = |c: char| space(c) || c == ',' || c == '=';
    let mut found = false;
    let mut rest = features.trim_start_matches(separator);
    while !rest.is_empty() {
        let (name, after) = rest.split_at(rest.find(separator).unwrap_or(rest.len()));
        let (value, after) = match after.trim_start_matches(space).strip_prefix('=') {
            Some(value) => {
                let value = value.trim_start_matches(|c| space(c) || c == '=');
                value.split_at(value.find(separator).unwrap_or(value.len()))
            }
            None => ("", after),
        };
        if name.eq_ignore_ascii_case(wanted) {
            // The last one counts; what follows a number does not.
            let digits = value.trim_start_matches(['+', '-']);
            let digits = digits.split(|c: char| !c.is_ascii_digit()).next();
            found = matches!(value.to_ascii_lowercase().as_str(), "" | "yes" | "true")
                || digits.is_some_and(|digits| digits.contains(|c| c != '0'));
        }
        rest = after.trim_start_matches(separator);
    }
    found
}

pub(crate) fn open(
    cx: &mut Cx<'_>,
    url: &str,
    target: &str,
    features: &str,
) -> b::Result<Option<Gc<Object>>> {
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
    // An empty name is a new window in Chromium (HTML: the window of the script), and many
    // pages open their windows so. Without tabs the page itself navigates.
    let own = target.eq_ignore_ascii_case("_self")
        || (target.is_empty() && !crate::frames::knows_windows(cx.rt)?);
    let chosen = if own {
        Some(source)
    } else if target.is_empty() {
        None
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
    let no_referrer = has_feature(features, "noreferrer");
    let no_opener = no_referrer || has_feature(features, "noopener");
    // `_blank` never names a window.
    let name = if target.eq_ignore_ascii_case("_blank") {
        ""
    } else {
        target
    };
    if let Some(window) = crate::frames::find_window(cx.rt, name)? {
        // The refusal of a navigation is no error here.
        if let Some(url) = parsed.filter(|url| !url.starts_with("javascript:"))
            && crate::frames::may_navigate(cx.rt, source, window)?
        {
            crate::frames::request_navigation(cx.rt, window, &url, source, false)?;
        }
        if no_opener {
            return Ok(None);
        }
        crate::frames::adopt_window(cx.rt, window)?;
        crate::frames::focus_window(cx.rt, window)?;
        return Ok(crate::frames::window_of_frame(cx.rt, window)?);
    }
    let url = parsed.unwrap_or_else(|| "about:blank".to_owned());
    if url.starts_with("javascript:") {
        return Ok(None);
    }
    let now = state(cx.rt)?.doc.clock.page_now();
    if !engine_mut(cx.rt)?.may_open_window(now) {
        return Ok(None);
    }
    let window = OpenWindow {
        source,
        url: &url,
        name,
        no_opener,
        no_referrer,
    };
    match crate::frames::open_window(cx.rt, &window)? {
        Some(number) => Ok(crate::frames::window_of_frame(cx.rt, number)?),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::has_feature;

    #[test]
    fn the_feature_noreferrer() {
        for (features, expected) in [
            ("noreferrer", true),
            ("width=1, NoReferrer", true),
            ("noopener,noreferrer=yes", true),
            ("noreferrer=1", true),
            ("noreferrer=0", false),
            ("noreferrer=no", false),
            ("noreferrer = no", false),
            ("popup noreferrer", true),
            ("popup = 1 , noreferrer = , x", true),
            (" =,width", false),
            ("noreferrer=0,noreferrer", true),
            ("noreferrer,noreferrer=0", false),
            ("noreferrer=1px", true),
            ("noreferrer=px", false),
            ("noopener", false),
            ("noopener=0", false),
            ("", false),
        ] {
            assert_eq!(has_feature(features, "noreferrer"), expected, "{features}");
        }
        assert!(has_feature("width=3,NoOpener", "noopener"));
        assert!(!has_feature("noopener=0", "noopener"));
    }
}
