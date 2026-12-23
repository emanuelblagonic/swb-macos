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

/// True if the `features` have `noreferrer`, the only one that counts here
/// (<https://html.spec.whatwg.org/multipage/nav-history-apis.html#concept-window-open-features-tokenize>).
fn has_no_referrer(features: &str) -> bool {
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
        if name.eq_ignore_ascii_case("noreferrer") {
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
        engine_mut(cx.rt)?.open_window(&url, has_no_referrer(features), now);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::has_no_referrer;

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
            ("", false),
        ] {
            assert_eq!(has_no_referrer(features), expected, "{features}");
        }
    }
}
