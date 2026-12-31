//! Where boxes are without any scroll offset, for the view timelines of scroll-driven animations
//! (ADR 0210): layout positions without transforms, and how far sticky positioning can move each
//! box.
//!
//! <https://drafts.csswg.org/scroll-animations-1/#view-timelines>

use std::collections::{HashMap, HashSet};

use swb_dom::NodeId;
use swb_style::PseudoKind;

use crate::fragment::{BoxFragment, Fragment, FragmentTree};
use crate::geom::{Edges, Point, Rect, clamp_length};
use crate::{Ancestry, GroupTransform, StickyCache};

/// An element, or a pseudo-element of it.
pub type BoxOwner = (NodeId, Option<PseudoKind>);

/// The place of the boxes of an element at scroll offset 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnscrolledBox {
    /// The union of its border boxes in document coordinates; for a box that continues in several
    /// columns the first piece, as high as the whole box (measured in Chrome 159).
    pub rect: Rect,
    /// The borders of the first box.
    pub border: Edges,
    /// The largest distances that sticky positioning moves the first box, with the sticky boxes
    /// around it up to the nearest scroll container: back (not positive) and forth.
    pub stick: (Point, Point),
}

impl FragmentTree {
    /// The places of the boxes of `wanted`. An element without a box is not in the result.
    pub fn unscrolled_boxes(&self, wanted: &HashSet<BoxOwner>) -> HashMap<BoxOwner, UnscrolledBox> {
        let mut walk = Walk {
            wanted,
            found: HashMap::new(),
            cache: StickyCache::default(),
            kept: Vec::new(),
        };
        if !wanted.is_empty() {
            for root in self.roots() {
                let ancestry = Ancestry::root(self.viewport);
                walk.visit(root, Point::default(), &ancestry, Default::default());
            }
        }
        walk.found
    }
}

struct Walk<'a> {
    wanted: &'a HashSet<BoxOwner>,
    found: HashMap<BoxOwner, UnscrolledBox>,
    cache: StickyCache,
    /// The sticky groups: the cache is keyed by their addresses.
    kept: Vec<GroupTransform>,
}

impl Walk<'_> {
    /// Visits `b`, whose parent's border box is at `origin`, and its descendants; `stick` are the
    /// distances of the boxes around it. The depth of the tree is bounded by layout's limit.
    fn visit(
        &mut self,
        b: &BoxFragment,
        origin: Point,
        ancestry: &Ancestry,
        mut stick: (Point, Point),
    ) {
        let rect = b.border_rect.translate(origin);
        let groups = ancestry.group_transforms(b, rect);
        for group in &groups {
            if let GroupTransform::Sticky(constraints) = group {
                let (back, forth) = constraints.offset_range_with(&mut self.cache);
                let clamp = |p: Point| Point::new(clamp_length(p.x), clamp_length(p.y));
                stick = (clamp(stick.0 + back), clamp(stick.1 + forth));
                self.kept.push(group.clone());
            }
        }
        if let Some(node) = b.node
            && self.wanted.contains(&(node, b.pseudo))
        {
            let whole = b.slice().map(crate::columns::Slice::total);
            let place = UnscrolledBox {
                rect: Rect::new(rect.x, rect.y, rect.width, whole.unwrap_or(rect.height)),
                border: b.border,
                stick,
            };
            self.found
                .entry((node, b.pseudo))
                .and_modify(|p| {
                    if whole.is_none() {
                        p.rect = p.rect.union(&rect);
                    }
                })
                .or_insert(place);
        }
        if crate::scroll::is_scroll_container(&b.style) {
            stick = Default::default();
        }
        let inner = ancestry.enter(b, rect, &groups, Point::default());
        for child in b.children.iter() {
            if let Fragment::Box(child) = child {
                self.visit(child, rect.origin(), &inner, stick);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::layout_html;

    /// The boxes of the elements `ids` of the page `html`.
    fn boxes(html: &str, ids: &[&str]) -> Vec<Option<UnscrolledBox>> {
        let layout = layout_html(html);
        let owners: Vec<BoxOwner> = ids.iter().map(|id| (layout.node(id), None)).collect();
        let found = layout
            .tree
            .unscrolled_boxes(&owners.iter().copied().collect());
        owners.iter().map(|o| found.get(o).copied()).collect()
    }

    #[test]
    fn transforms_do_not_count() {
        let found = boxes(
            "<!DOCTYPE html><body style='margin:0'><div style='transform:translateY(70px)'>\
             <p id=a style='margin:10px 0 0 5px;width:30px;height:20px;border-top:3px solid'></p></div>\
             <p id=b style='display:none'>",
            &["a", "b"],
        );
        let a = found[0].expect("a has a box");
        assert_eq!(a.rect, Rect::new(5.0, 10.0, 30.0, 23.0));
        assert_eq!(a.border.top, 3.0);
        assert_eq!(a.stick, Default::default());
        assert_eq!(found[1], None);
    }

    #[test]
    fn a_sticky_box_can_move_as_far_as_its_container_lets_it() {
        let found = boxes(
            "<!DOCTYPE html><body style='margin:0'><div id=c style='height:200px'>\
             <div id=s style='position:sticky;top:0;height:50px'><p id=i style='margin:0;height:9px'></p>\
             <div style='overflow:auto;height:20px'><p id=o style='margin:0;height:9px'></p></div></div>",
            &["c", "s", "i", "o"],
        );
        let stick = |i: usize| found[i].expect("a box").stick;
        assert_eq!(stick(0), Default::default());
        assert_eq!(stick(1), (Point::default(), Point::new(0.0, 150.0)));
        // Also what is in it, but not what is in a scroll container in it.
        assert_eq!(stick(2), stick(1));
        assert_eq!(stick(3), Default::default());
    }
}
