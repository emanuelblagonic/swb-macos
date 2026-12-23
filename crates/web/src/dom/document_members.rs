//! Small members of `Document` (ADR 0073): `lastModified`, `dir` and the
//! colors of the body.

use swb_dom::{LocalName, NodeId, QualName, ns};

use super::attrs;
use crate::bindings::{self as b, Cx};
use crate::state::{dom, state};

/// `document.lastModified`: "MM/DD/YYYY hh:mm:ss" in the time zone of the
/// user. swb does not read the `Last-Modified` header, so it is the current
/// time, as for a document without the header.
/// <https://html.spec.whatwg.org/multipage/dom.html#dom-document-lastmodified>
pub(super) fn last_modified(cx: &mut Cx<'_>) -> b::Result<String> {
    let now = state(cx.rt)?.doc.clock.page.wall_now();
    let [year, month, day, hour, minute, second] = cx.rt.local_time_parts(now);
    Ok(format!(
        "{month:02}/{day:02}/{year:04} {hour:02}:{minute:02}:{second:02}"
    ))
}

/// `document.dir`: the `dir` of the `html` element.
/// <https://html.spec.whatwg.org/multipage/dom.html#dom-document-dir>
pub(super) fn dir(cx: &Cx<'_>, html: Option<NodeId>) -> String {
    let value = html.and_then(|html| dom(cx.rt).ok()?.element(html)?.attr("dir"));
    let known = ["ltr", "rtl", "auto"]
        .into_iter()
        .find(|known| value.is_some_and(|v| v.eq_ignore_ascii_case(known)));
    known.unwrap_or_default().to_owned()
}

/// The attribute `name` of `element` (the `html` element or the body), or
/// "" without one.
pub(super) fn attribute(cx: &Cx<'_>, element: Option<NodeId>, name: &str) -> String {
    let value = element.and_then(|e| dom(cx.rt).ok()?.element(e)?.attr(name));
    value.unwrap_or_default().to_owned()
}

/// Sets the attribute `name` of `element`, if there is one.
pub(super) fn set_attribute(
    cx: &mut Cx<'_>,
    element: Option<NodeId>,
    name: &str,
    value: &str,
) -> b::Result<()> {
    let Some(element) = element else {
        return Ok(());
    };
    let name = QualName::new(None, ns!(), LocalName::from(name));
    attrs::set_attribute(cx.rt, element, &name, value)
}
