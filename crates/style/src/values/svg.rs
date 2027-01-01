//! Computed values of the SVG paint properties `fill` and `stroke`, and the
//! references of styles to SVG elements.
//!
//! <https://svgwg.org/svg2-draft/painting.html#SpecifyingPaint>

use std::sync::Arc;

use swb_dom::NodeId;

use super::color::{Color, Rgba};
use super::shape::ShapeClip;

/// A reference of a style to an SVG element, with the tree that has the element: the
/// document or a shadow tree (ADR 0204).
///
/// The tree is that of the element whose declaration has the reference. An element that
/// inherits the value inherits the tree too, so an element in a shadow tree can refer to
/// a gradient of the document.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TreeReference {
    text: Arc<str>,
    /// The root of the tree; `None` in a style that is not complete.
    tree: Option<NodeId>,
}

impl TreeReference {
    /// A reference that has no tree yet.
    pub fn new(text: Arc<str>) -> Self {
        TreeReference { text, tree: None }
    }

    /// The `url()` as written, or the `id` alone in a mask layer.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The root of the tree in which the `id` is looked up.
    pub fn tree(&self) -> NodeId {
        self.tree.unwrap_or(NodeId::DOCUMENT)
    }

    /// True if the tree is set.
    pub(crate) fn has_tree(&self) -> bool {
        self.tree.is_some()
    }

    /// Sets the tree, if there is none yet.
    pub(crate) fn enter(&mut self, tree: NodeId) {
        self.tree.get_or_insert(tree);
    }
}

/// A computed `<paint>`: `none`, a color (which can be `currentColor`,
/// resolved against the element that paints) or a paint server reference.
#[derive(Clone, Debug, PartialEq)]
pub enum SvgPaint {
    /// `none`.
    None,
    /// A color.
    Color(Color),
    /// `url(...)` with an optional fallback: a paint server (ADR 0194). The
    /// fallback paints if there is none; without one the paint is `none`.
    Url {
        /// The reference, as written.
        url: TreeReference,
        /// The fallback color; `None` for no fallback or `none`.
        fallback: Option<Color>,
    },
    /// `context-fill`: the `fill` of the shape that draws the marker, or of the `use` element
    /// that draws the copy, that the element is in (ADR 0213).
    ContextFill,
    /// `context-stroke`: the same for `stroke`.
    ContextStroke,
}

/// A computed `clip-path`: `none`, a reference to a `clipPath` element, or
/// a basic shape and/or a geometry box (`shape()` is not supported: the
/// declaration is invalid).
/// <https://drafts.fxtf.org/css-masking/#the-clip-path>
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ClipPath {
    /// `none`.
    #[default]
    None,
    /// `url(...)`, as written (trimmed).
    Url(TreeReference),
    /// A basic shape and/or a geometry box. Shared between the elements
    /// that a rule with absolute lengths styles.
    Shape(Arc<ShapeClip>),
}

impl ClipPath {
    /// True for `none`. Any other value makes the element a stacking context,
    /// also a reference to an element that does not exist.
    pub fn is_none(&self) -> bool {
        matches!(self, ClipPath::None)
    }
}

impl SvgPaint {
    /// The initial value of `fill`: black.
    pub const BLACK: SvgPaint = SvgPaint::Color(Color::Rgba(Rgba::BLACK));

    /// The color that this paint uses, given the painting element's
    /// `color`, or `None` if it paints nothing.
    pub fn used_color(&self, current_color: Rgba) -> Option<Rgba> {
        match self {
            // What the context paints is not known here.
            SvgPaint::None | SvgPaint::ContextFill | SvgPaint::ContextStroke => None,
            SvgPaint::Color(c) => Some(c.resolve(current_color)),
            SvgPaint::Url { fallback, .. } => fallback.map(|c| c.resolve(current_color)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn used_colors() {
        let red = Rgba::rgb(255, 0, 0);
        assert_eq!(SvgPaint::BLACK.used_color(red), Some(Rgba::BLACK));
        assert_eq!(
            SvgPaint::Color(Color::CurrentColor).used_color(red),
            Some(red)
        );
        assert_eq!(SvgPaint::None.used_color(red), None);
        let url = |fallback| SvgPaint::Url {
            url: TreeReference::new(Arc::from("#a")),
            fallback,
        };
        assert_eq!(url(None).used_color(red), None);
        assert_eq!(url(Some(Color::CurrentColor)).used_color(red), Some(red));
    }
}
