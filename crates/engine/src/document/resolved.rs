//! Style and layout queries of scripts (ADR 0028 sections 9 and 10):
//! `getComputedStyle` (the computed style of an element or of its
//! pseudo-element, the resolved value of a property) and the layout flush
//! of a script task, which needs the page's font context: the page lends
//! it to its documents for each task ([`crate::Page`]'s
//! `take_document_state`), and [`DocumentState::with_lent_fonts`] gives it
//! to a query. The geometry of 7b (`getBoundingClientRect`, `offset*`,
//! `scroll*`, `elementFromPoint`) uses the same path.
//!
//! The values that layout resolves come from the box of the element in the
//! fragment tree ([`UsedBox`]): an index of all boxes is built after a
//! layout at the first query that needs it, so reading the width of every
//! element costs one walk of the fragment tree.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_layout::{BoxFragment, Fragment, FragmentTree, Rect, Size};
use swb_style::cssom::resolved::{self, BoxKind, PseudoElement, Resolver, UsedBox};
use swb_style::{ComputedStyle, Display, Position, PseudoKind};
use swb_text::FontContext;

use super::DocumentState;

/// The used boxes of a layout, by element and pseudo-element.
pub(crate) type BoxIndex = HashMap<(NodeId, Option<PseudoKind>), UsedBox>;

impl DocumentState {
    /// Runs `f` with the font context that the page lent with the state
    /// for a script task; `None` outside a task (the page keeps the
    /// context then).
    pub(crate) fn with_lent_fonts<R>(
        &mut self,
        f: impl FnOnce(&mut Self, &mut FontContext) -> R,
    ) -> Option<R> {
        if self.retired {
            return None;
        }
        let cell = Rc::clone(&self.lent_fonts);
        let mut fonts = cell.try_borrow_mut().ok()?.take()?;
        let result = if self.frame {
            self.with_own_fonts(&mut fonts, f)
        } else {
            f(self, &mut fonts)
        };
        if let Ok(mut slot) = cell.try_borrow_mut() {
            *slot = Some(fonts);
        }
        Some(result)
    }

    /// A layout flush for a query of a script task (the runs count as
    /// forced). False if there is no layout: the style sheets have not
    /// arrived, or the state is not lent to a task.
    pub(crate) fn script_layout_flush(&mut self) -> bool {
        let (ran, laid_out) = self.flush_layout();
        // The focus fixup rule follows a layout that a script read (a flush with the
        // fonts of a task: the page's own flushes, for a click, are not the script's).
        if ran {
            self.script_layout = true;
        }
        laid_out
    }

    /// The flush of [`DocumentState::script_layout_flush`] without noting a
    /// layout read of the script: the focus fixup task's own check of the
    /// layout must not arm another fixup check at the end of the task.
    pub(crate) fn unnoted_layout_flush(&mut self) -> bool {
        self.flush_layout().1
    }

    /// Processes the changes and runs the layout with the task's fonts.
    /// Returns whether it ran, and whether there is a layout.
    fn flush_layout(&mut self) -> (bool, bool) {
        self.process_changes();
        let ran = self.with_lent_fonts(DocumentState::query_layout).is_some();
        (ran, self.fragments.is_some())
    }

    /// The computed style of `node` or of its pseudo-element `pseudo`, for
    /// `getComputedStyle`; `None` if the element is not in the document (or
    /// the style sheets have not arrived). A pseudo-element gets a style
    /// also when it has no box.
    pub(crate) fn query_computed_style(
        &mut self,
        node: NodeId,
        pseudo: Option<PseudoElement>,
    ) -> Option<Arc<ComputedStyle>> {
        if !self.dom.is_connected(node) {
            return None;
        }
        let style = self.query_element_style(node)?;
        let kind = match pseudo {
            None => return Some(style),
            Some(PseudoElement::Unstyled) => {
                return Some(Arc::new(ComputedStyle::inherit_from(&style)));
            }
            Some(PseudoElement::Styled(kind)) => kind,
        };
        if let Some(style) = self.pseudo_styles.get(&(node, kind)) {
            return Some(Arc::clone(style));
        }
        let chain: Vec<(NodeId, Arc<ComputedStyle>)> = self
            .dom
            .flat_ancestors(node)
            .take_while(|&n| n != NodeId::DOCUMENT)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .chain(std::iter::once(node))
            .filter_map(|n| self.current_style(n).map(|s| (n, s)))
            .collect();
        let stylist = self.stylist.as_ref()?;
        let env = self.media_environment();
        let style = Arc::new(swb_style::compute_pseudo_element_style_animated(
            &self.dom,
            stylist,
            &env,
            &self.states,
            self.base_url.value(),
            &chain,
            kind,
            &self.container_sizes,
            Some(&self.animations),
        )?);
        self.pseudo_styles.insert((node, kind), Arc::clone(&style));
        Some(style)
    }

    /// The style of `node` from the full styles if they are current, else
    /// from the element styles of queries.
    fn current_style(&self, node: NodeId) -> Option<Arc<ComputedStyle>> {
        let full = (!self.styles_stale)
            .then(|| self.styles.as_ref().and_then(|s| s.get(node)))
            .flatten();
        full.or_else(|| self.element_styles.get(&node)).cloned()
    }

    /// The resolved value of `property` of `node` (or of its
    /// pseudo-element) for `getComputedStyle` (CSSOM §9): empty if the
    /// element has no style. A value that layout resolves flushes the
    /// layout first.
    pub(crate) fn resolved_value(
        &mut self,
        node: NodeId,
        pseudo: Option<PseudoElement>,
        property: &str,
    ) -> String {
        let styled = match pseudo {
            None => Some(None),
            Some(PseudoElement::Styled(kind)) => Some(Some(kind)),
            Some(PseudoElement::Unstyled) => None,
        };
        let used = match styled {
            Some(kind) if resolved::needs_layout(property) && self.dom.is_connected(node) => {
                self.query_used_box(node, kind)
            }
            _ => None,
        };
        let Some(style) = self.query_computed_style(node, pseudo) else {
            return String::new();
        };
        if pseudo.is_none()
            && used.is_none()
            && let Some(value) = self.svg_element_value(node, property, &style)
        {
            return value;
        }
        resolved::resolved_value(
            property,
            &Resolver {
                style: &style,
                used: used.as_ref(),
                pseudo: pseudo.and_then(PseudoElement::kind),
            },
        )
    }

    /// The value of the attribute `name` of `node` that a SMIL animation
    /// sets now (ADR 0049); `None` if none does or the animations are
    /// borrowed.
    fn animated_attribute(&self, node: NodeId, name: &str) -> Option<String> {
        let animations = self.animations.try_borrow().ok()?;
        animations.smil().attribute(node, name).map(str::to_owned)
    }

    /// The resolved value of `property` of an element inside inline SVG
    /// (no CSS box) where it differs from the computed style's: `transform`
    /// as a `matrix()`, and the geometry properties (`x`, `width`, `r`, ...)
    /// from their attributes with the values of SMIL animations (ADR 0049
    /// section 5; Chromium 148 has them as CSS properties, swb's layout reads
    /// the attributes). `None` for other elements and properties.
    fn svg_element_value(
        &self,
        node: NodeId,
        property: &str,
        style: &ComputedStyle,
    ) -> Option<String> {
        let e = self.dom.element(node)?;
        if e.name.ns != swb_dom::ns!(svg) || *e.local_name() == swb_dom::local_name!("svg") {
            return None;
        }
        let name = property.to_ascii_lowercase();
        if name == "transform" {
            return Some(resolved::svg_transform(style));
        }
        if name == "d" {
            // The property `d`: the path data of a `path` as `path("...")`
            // (swb's layout reads the attribute, with SMIL's value).
            if &**e.local_name() != "path" {
                return None;
            }
            let animated = self.animated_attribute(node, "d");
            return Some(match animated.or_else(|| e.attr("d").map(str::to_owned)) {
                Some(text) => swb_style::smil::computed_path(&text),
                None => "none".to_owned(),
            });
        }
        let applies = match name.as_str() {
            "cx" | "cy" => matches!(&**e.local_name(), "circle" | "ellipse"),
            "r" => &**e.local_name() == "circle",
            "rx" | "ry" => matches!(&**e.local_name(), "rect" | "ellipse"),
            "x" | "y" | "width" | "height" => matches!(
                &**e.local_name(),
                "rect" | "image" | "foreignObject" | "use"
            ),
            _ => return None,
        };
        let animated = self.animated_attribute(node, &name);
        let size = matches!(name.as_str(), "width" | "height" | "rx" | "ry");
        let css_size = match name.as_str() {
            "width" if !style.width.is_auto() => true,
            "height" if !style.height.is_auto() => true,
            _ => false,
        };
        if css_size && animated.is_none() {
            // An author rule sets the property (swb's layout ignores it).
            return None;
        }
        let text = animated.or_else(|| e.attr(&name).map(str::to_owned).filter(|_| applies));
        // `width` and `height` compute to px: a percentage is of the
        // viewport (measured: `percent-static`, `percent-viewbox`).
        let text = match (name.as_str(), self.svg_viewport(node)) {
            ("width", Some((w, _))) => text.map(|t| resolve_percentages(&t, w)),
            ("height", Some((_, h))) => text.map(|t| resolve_percentages(&t, h)),
            _ => text,
        };
        let value = text.and_then(|t| resolved::svg_geometry_value(&t, style.font_size, size));
        Some(value.unwrap_or_else(|| if size { "auto" } else { "0px" }.to_owned()))
    }

    /// The size of the viewport that the percentages of the SVG element
    /// `node` refer to: the view box of the nearest `svg` ancestor, else its
    /// `width` and `height` attributes when they are plain lengths. `None`
    /// if neither gives a size.
    fn svg_viewport(&self, node: NodeId) -> Option<(f64, f64)> {
        let svg = self.dom.ancestors(node).find(|&n| {
            self.dom.element(n).is_some_and(|e| {
                e.name.ns == swb_dom::ns!(svg) && *e.local_name() == swb_dom::local_name!("svg")
            })
        })?;
        let e = self.dom.element(svg)?;
        let positive = |v: f64| v.is_finite() && v > 0.0;
        if let Some(view_box) = e.attr("viewBox") {
            let numbers: Vec<f64> = view_box
                .split(|c: char| c == ',' || swb_dom::is_html_whitespace(c))
                .filter(|s| !s.is_empty())
                .filter_map(|s| s.parse().ok())
                .collect();
            if let [_, _, w, h] = numbers.as_slice()
                && positive(*w)
                && positive(*h)
            {
                return Some((*w, *h));
            }
        }
        let size = |name: &str| {
            let text = e.attr(name)?.trim();
            text.strip_suffix("px")
                .unwrap_or(text)
                .parse::<f64>()
                .ok()
                .filter(|v| positive(*v))
        };
        Some((size("width")?, size("height")?))
    }

    /// The used box of `node` (or of its pseudo-element) after a layout
    /// flush; `None` if it has no box.
    pub(crate) fn query_used_box(
        &mut self,
        node: NodeId,
        pseudo: Option<PseudoKind>,
    ) -> Option<UsedBox> {
        if !self.script_layout_flush() {
            return None;
        }
        let serial = self.layout_serial;
        if self.used_boxes.as_ref().is_none_or(|(s, _)| *s != serial) {
            let tree = self.fragments.as_ref()?;
            self.used_boxes = Some((serial, index_boxes(tree, self.view.viewport)));
        }
        self.used_boxes.as_ref()?.1.get(&(node, pseudo)).cloned()
    }
}

/// `text` with a percentage of `basis` as px: `N%` and the `calc(Apx +
/// B%)` that a SMIL animation makes between a length and a percentage.
/// Other text is unchanged.
fn resolve_percentages(text: &str, basis: f64) -> String {
    let t = text.trim();
    if let Some(pct) = t.strip_suffix('%').and_then(|n| n.parse::<f64>().ok()) {
        return format!("{}px", pct / 100.0 * basis);
    }
    match swb_style::smil::parse_mixed(t) {
        Some((px, pct)) => format!("{}px", px + pct / 100.0 * basis),
        None => text.to_owned(),
    }
}

/// What the walk keeps of an ancestor box.
struct Frame {
    /// The border box in document coordinates (layout positions, without
    /// scrolling).
    rect: Rect,
    padding: [f32; 4],
    border: [f32; 4],
    is_inline: bool,
    display: Display,
    /// The flex direction is a row.
    row: bool,
    /// It is the containing block of absolutely positioned boxes.
    positioned: bool,
    transformed: bool,
    scroll_container: bool,
}

impl Frame {
    fn padding_box(&self) -> Rect {
        inset(self.rect, self.border)
    }

    fn content_box(&self) -> Rect {
        inset(inset(self.rect, self.border), self.padding)
    }
}

/// `rect` without the sides `edges` (top, right, bottom, left).
fn inset(rect: Rect, [top, right, bottom, left]: [f32; 4]) -> Rect {
    Rect::new(
        rect.x + left,
        rect.y + top,
        (rect.width - left - right).max(0.0),
        (rect.height - top - bottom).max(0.0),
    )
}

/// The used boxes of all elements and pseudo-elements of a layout (the
/// first fragment of each), the boxes of the top layer included.
fn index_boxes(tree: &FragmentTree, viewport: Size) -> BoxIndex {
    let mut index = BoxIndex::new();
    let mut stack = Vec::new();
    for root in tree.roots() {
        visit(root, 0.0, 0.0, viewport, &mut stack, &mut index);
    }
    for used in index.values_mut() {
        used.scale = tree.scale;
    }
    index
}

/// Adds the box `b`, whose parent's border box is at (`x`, `y`), and its
/// descendants. The depth of the fragment tree is bounded by layout's box
/// depth limit.
fn visit(
    b: &BoxFragment,
    x: f32,
    y: f32,
    viewport: Size,
    stack: &mut Vec<Frame>,
    index: &mut BoxIndex,
) {
    let rect = Rect::new(
        x + b.border_rect.x,
        y + b.border_rect.y,
        b.border_rect.width,
        b.border_rect.height,
    );
    let edges = |e: &swb_layout::Edges| [e.top, e.right, e.bottom, e.left];
    let style = &b.style;
    // A box in several columns has the used values of the whole box
    // (measured in Chrome 159).
    let slice = b.slice();
    let (border, padding) = slice.map_or((b.border, b.padding), |s| {
        s.whole_edges(&b.border, &b.padding)
    });
    let whole = slice.map_or(rect, |s| s.whole(rect));
    if let Some(node) = b.node {
        index
            .entry((node, b.pseudo))
            .or_insert_with(|| match slice {
                Some(slice) => used_box(&slice.whole_box(b), whole, viewport, stack),
                None => used_box(b, rect, viewport, stack),
            });
    }
    stack.push(Frame {
        rect: whole,
        padding: edges(&padding),
        border: edges(&border),
        is_inline: b.is_inline,
        display: style.display,
        row: style.flex_direction.is_row(),
        positioned: style.position != Position::Static,
        transformed: style.is_transform_containing_block() || style.is_filter_containing_block(),
        scroll_container: style.overflow_x.is_scroll_container()
            || style.overflow_y.is_scroll_container(),
    });
    let children = b
        .children
        .iter()
        .chain(b.hidden.iter().flat_map(|h| h.iter()));
    for child in children {
        if let Fragment::Box(child) = child {
            visit(child, rect.x, rect.y, viewport, stack, index);
        }
    }
    stack.pop();
}

/// The used box of `b` at `rect`, inside the boxes `stack`.
fn used_box(b: &BoxFragment, rect: Rect, viewport: Size, stack: &[Frame]) -> UsedBox {
    let style = &b.style;
    let icb = Rect::new(0.0, 0.0, viewport.width, viewport.height);
    let parent = stack.iter().rev().find(|f| !f.is_inline);
    let (kind, cb) = match style.position {
        _ if b.is_inline => (BoxKind::Inline, parent.map_or(icb, Frame::content_box)),
        Position::Absolute => (
            BoxKind::Absolute,
            stack
                .iter()
                .rev()
                .find(|f| f.positioned || f.transformed)
                .map_or(icb, Frame::padding_box),
        ),
        Position::Fixed => (
            BoxKind::Absolute,
            stack
                .iter()
                .rev()
                .find(|f| f.transformed)
                .map_or(icb, Frame::padding_box),
        ),
        _ => {
            let direct = stack.last();
            let kind = match direct.map(|f| f.display) {
                Some(Display::Flex | Display::InlineFlex) => BoxKind::FlexItem {
                    row: direct.is_some_and(|f| f.row),
                },
                Some(Display::Grid | Display::InlineGrid) => BoxKind::GridItem,
                _ if style.is_floating()
                    || style.display.is_inline_level()
                    || style.display.is_table_internal()
                    || matches!(style.display, Display::Table) =>
                {
                    BoxKind::Other
                }
                _ => BoxKind::Block,
            };
            (kind, parent.map_or(icb, Frame::content_box))
        }
    };
    let scrollport = stack.iter().rev().find(|f| f.scroll_container).map_or(
        (viewport.width, viewport.height),
        |f| {
            let p = f.padding_box();
            (p.width, p.height)
        },
    );
    UsedBox {
        kind,
        x: rect.x - cb.x,
        y: rect.y - cb.y,
        width: rect.width,
        height: rect.height,
        padding: [
            b.padding.top,
            b.padding.right,
            b.padding.bottom,
            b.padding.left,
        ],
        border: [b.border.top, b.border.right, b.border.bottom, b.border.left],
        cb_width: cb.width,
        cb_height: cb.height,
        scrollport,
        // `index_boxes` sets the scale of the layout, the one path.
        scale: 0.0,
    }
}
