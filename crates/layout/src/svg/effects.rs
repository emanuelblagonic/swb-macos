//! `clip-path: url(#id)`, `mask: url(#id)`, `filter: url(#id)` and
//! `backdrop-filter: url(#id)` on boxes: on all that is not
//! inside an `<svg>`, and on the `<svg>` itself (CSS Masking 1 §5 and §8; ADR
//! 0194).
//!
//! The box tree notes the styles with such a reference; the definitions are read
//! when it is complete ([`BoxEffects`]), with those of inline SVG, and the
//! painter asks for the commands of each box.
//!
//! Measured in Chrome 159:
//!
//! - The user space has its origin at the top left corner of the border box, and
//!   the bounding box is the border box. `mask-position`, `mask-size`,
//!   `mask-origin` and `mask-clip` have no effect.
//! - A reference without a `clipPath` clips nothing, but the box is a stacking
//!   context. A reference without a `mask` is transparent black: alone it hides
//!   the box (on an element inside an `<svg>` it has no effect).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use swb_dom::Document;
use swb_style::smil::SmilDocument;
use swb_style::{ClipPath, ComputedStyle, Filter, FilterFunction, StyleMap, TreeReference};

use super::clip::{ClipDef, ClipRegion};
use super::draw::{SvgMaskLayer, Viewport, box_clip_region, box_mask_layer};
use super::references::{References, mask_ids};
use super::{Builder, DefinitionStyles, ImageSizes, MAX_COPIES, SvgBudget, SvgContent, filter};
use crate::geom::{Rect, Size};

/// The clip paths, masks and filters that the boxes of a document refer to.
#[derive(Clone, Debug, Default)]
pub struct BoxEffects {
    /// By the text of the `url()`; `None` for a reference without effect.
    clips: BTreeMap<TreeReference, Option<Arc<ClipDef>>>,
    references: References,
    /// The log has the warning about [`MAX_COPIES`]: one for all the passes.
    warned: Arc<AtomicBool>,
}

/// One pass over the boxes of a document, which makes a display list. It draws at
/// most [`MAX_COPIES`] groups and shapes of clip paths and masks: a box can be in
/// thousands of fragments, and each has its own commands. A box whose clip path or
/// mask is more than what is left is drawn without it.
#[derive(Debug)]
pub struct BoxEffectsPass<'a> {
    effects: &'a BoxEffects,
    left: Cell<usize>,
}

/// What a `mask` layer that refers to a `mask` element shows.
#[derive(Debug)]
pub enum BoxMask {
    /// The content of the element, in the space of the border box.
    Layer(SvgMaskLayer),
    /// There is no such element: transparent black.
    Missing,
    /// The element is past the limits: the box is drawn as without this layer.
    PastLimits,
}

/// True if a box with `style` refers to a clip path, a mask or a filter.
pub(crate) fn refers(style: &ComputedStyle) -> bool {
    matches!(style.clip_path, ClipPath::Url(_))
        || mask_ids(style).next().is_some()
        || filter::refers(style)
}

/// Reads what `boxes`, the styles of the boxes that [`refers`] found, refer to.
pub(crate) fn box_effects(
    doc: &Document,
    styles: &StyleMap,
    smil: Option<&SmilDocument>,
    images: ImageSizes<'_>,
    boxes: &[Arc<ComputedStyle>],
    budget: &mut SvgBudget,
) -> BoxEffects {
    let mut effects = BoxEffects::default();
    let mut nodes = Vec::new();
    let mut builder = Builder {
        doc,
        styles,
        smil,
        images,
        budget,
        nodes: &mut nodes,
        references: &mut effects.references,
        scope: None,
        copy: true,
        rotated: false,
        hit: None,
    };
    for style in boxes {
        if let ClipPath::Url(url) = &style.clip_path
            && !effects.clips.contains_key(url)
        {
            let clip = builder.clip_reference(style);
            effects.clips.insert(url.clone(), clip);
        }
        builder.read_masks(style);
        builder.read_filters(style);
    }
    effects
}

impl<'a> BoxEffectsPass<'a> {
    /// A pass that has drawn nothing yet.
    pub fn new(effects: &'a BoxEffects) -> Self {
        BoxEffectsPass {
            effects,
            left: Cell::new(MAX_COPIES),
        }
    }

    /// The part of a box with `style` and a border box of `size` that its clip
    /// path shows, in the space of the border box. `None` if it has no clip path
    /// or refers to none.
    pub fn clip(&self, style: &ComputedStyle, size: Size) -> Option<ClipRegion> {
        let ClipPath::Url(url) = &style.clip_path else {
            return None;
        };
        let clip = self.effects.clips.get(url)?.as_deref()?;
        // One of the cost is for the clip path itself.
        let cost = (clip.cost - 1).saturating_add(clip.placed);
        self.take(cost).then(|| box_clip_region(clip, size))?
    }

    /// The layer `index` of the masks of a box with `style` and a border box of
    /// `size`: the `mask` element `id`.
    pub fn mask(
        &self,
        id: &TreeReference,
        (style, index): (&ComputedStyle, usize),
        size: Size,
    ) -> BoxMask {
        let Some(Some(mask)) = self.effects.references.masks.get(id) else {
            return BoxMask::Missing;
        };
        if !self.take(mask.cost()) {
            return BoxMask::PastLimits;
        }
        BoxMask::Layer(box_mask_layer(mask, style, index, size))
    }

    /// The functions of `filter`, the `filter` or the `backdrop-filter` of a box, with
    /// what its references give for a border box of `size` and the bounding box `bbox`,
    /// both in the space of the border box. `None` if nothing is left to do.
    pub fn filter(
        &self,
        filter: &Filter,
        size: Size,
        bbox: impl FnOnce() -> Option<Rect>,
    ) -> Option<Arc<[FilterFunction]>> {
        let filters = &self.effects.references.filters;
        let defs = filter
            .references()
            .filter_map(|id| filters.get(id)?.as_ref());
        let cost = defs.fold(0, |cost, def| def.cost().saturating_add(cost));
        let bbox = if cost > 0 { bbox()? } else { Rect::default() };
        if cost > 0 && !self.take(cost) {
            return None;
        }
        let viewport = Viewport::of(size.width, size.height);
        filter::functions(filter, filters, (Some(bbox), viewport), false)
    }

    /// Takes `cost` groups and shapes; false (with a warning, once per box
    /// tree) if fewer are left.
    fn take(&self, cost: usize) -> bool {
        let Some(left) = self.left.get().checked_sub(cost) else {
            if !self.effects.warned.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "the clip paths and masks of the boxes draw more than {MAX_COPIES} groups and \
                     shapes; the rest are ignored"
                );
            }
            return false;
        };
        self.left.set(left);
        true
    }
}

impl BoxEffects {
    /// Shapes the characters of the `<text>` elements in the definitions, for a page
    /// with `scale` device pixels per px.
    pub(crate) fn shape_text(&self, fonts: &mut swb_text::FontContext, scale: f32) {
        let mut segments = super::text::MAX_OUTLINE_SEGMENTS;
        for clip in self.clips.values().flatten() {
            clip.shape_text(fonts, scale, &mut segments);
        }
        for content in self.references.contents() {
            SvgContent::with_text_shaped(content, fonts, scale);
        }
    }

    /// True if everything that `style` of a box refers to was read.
    pub(crate) fn cover(&self, style: &ComputedStyle) -> bool {
        let clip = match &style.clip_path {
            ClipPath::Url(url) => self.clips.contains_key(url),
            _ => true,
        };
        clip && mask_ids(style).all(|id| self.references.masks.contains_key(id))
            && filter::filter_ids(style).all(|id| self.references.filters.contains_key(id))
    }

    /// True if a style in the definitions satisfies `pred`: a paint-only restyle
    /// cannot replace them.
    pub(crate) fn any_style(&self, pred: impl FnMut(&Arc<ComputedStyle>) -> bool) -> bool {
        let mut walk = DefinitionStyles {
            pred,
            seen: std::collections::HashSet::new(),
        };
        self.clips.values().flatten().any(|clip| walk.clip(clip))
            || walk.references(&self.references)
    }
}
