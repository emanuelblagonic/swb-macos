//! What a document keeps from one layout for the next (ADR 0190).
//!
//! A layout is a function of the box tree, the viewport, the page scale, the
//! quirks and the fonts. So the result for a box depends on its subtree and
//! on the constraints that its container gives it, and stays valid as long as
//! both are the same. Each layout builds a new box tree, which is cheap;
//! [`LayoutMemory::adopt`] compares it with the tree of the layout before and
//! gives each box whose subtree is the same its old number. The results are
//! kept by number, so a box that is the same finds them, and a box that is
//! new or changed, or that has a changed descendant, has a new number and is
//! laid out.
//!
//! Three kinds of results are kept:
//!
//! - the shaped text of an inline formatting context (the most expensive part
//!   of a layout, and independent of all sizes);
//! - the fragment of a box that establishes a formatting context, and of a
//!   block box in a formatting context without floats, for its sizes;
//! - the content sizes of a box.
//!
//! The kept fragments are those before the out-of-flow pass: they hold
//! placeholders (`positioned.rs`). They share their children with the
//! fragment tree, so what changes the tree after that copies the way to the
//! place that it changes.

use std::collections::HashMap;
use std::rc::Rc;

use swb_dom::QuirksMode;
use swb_style::{ComputedStyle, TextAlign};

use crate::LayoutContext;
use crate::block::{ContainingBlock, KeptBlock};
use crate::box_tree::{BoxTree, InlineFormattingContext};
use crate::fragment::BoxFragment;
use crate::geom::{Edges, Size};
use crate::inline::ShapedText;
use crate::intrinsic::ContentSizes;
use crate::missing::MissingStyles;
use crate::same::Matcher;
use crate::svg::ParsedPaths;

/// The results of boxes, by box number and by what they were computed for.
#[derive(Debug)]
struct Kept<K, V> {
    boxes: HashMap<usize, Vec<Entry<K, V>>>,
}

#[derive(Debug)]
struct Entry<K, V> {
    key: K,
    /// The last layout that used it.
    used: u64,
    value: V,
}

impl<K, V> Default for Kept<K, V> {
    fn default() -> Self {
        Kept {
            boxes: HashMap::new(),
        }
    }
}

impl<K: PartialEq, V> Kept<K, V> {
    /// The result of box `id` for `key`, used by the layout `now`, and
    /// whether that layout uses it for the first time.
    fn get(&mut self, id: usize, key: &K, now: u64) -> Option<(&V, bool)> {
        let entry = self
            .boxes
            .get_mut(&id)?
            .iter_mut()
            .find(|e| e.key == *key)?;
        let first = std::mem::replace(&mut entry.used, now) != now;
        Some((&entry.value, first))
    }

    /// Keeps `value` for box `id` and `key`. The results of the box that
    /// neither this layout nor the one before used go: a box whose container
    /// changes its size again and again would collect them.
    fn insert(&mut self, id: usize, key: K, value: V, now: u64) {
        let entries = self.boxes.entry(id).or_default();
        entries.retain(|e| e.used + 1 >= now && e.key != key);
        entries.push(Entry {
            key,
            used: now,
            value,
        });
    }

    /// Drops the results of the boxes `gone`.
    fn drop_boxes(&mut self, gone: &[usize]) {
        for id in gone {
            self.boxes.remove(id);
        }
        if self.boxes.capacity() > 1024.max(8 * self.boxes.len()) {
            self.boxes.shrink_to(2 * self.boxes.len());
        }
    }
}

/// The sizes that a box is laid out with, by their bits, and the parts of the
/// state of the layout that its result depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LayoutKey {
    kind: LayoutKind,
    width: u32,
    height: Option<u32>,
    cb_width: u32,
    cb_height: Option<u32>,
    mode: Mode,
}

/// What a [`LayoutKey`] is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayoutKind {
    /// A box with a given content width and, maybe, content height.
    Sized,
    /// A box with a given content width and a given content height that is not definite.
    Fixed,
    /// A box with a given content width and its `height`, `min-height` and
    /// `max-height` left out.
    Natural,
    /// A table cell with these borders (top, right, bottom, left, by their
    /// bits): with collapsed borders they come from the table.
    Cell([u32; 4]),
    /// A table with a given width of its border box. `natural`: with a style without
    /// `height`, `min-height` and `max-height`, which can be that of
    /// [`LayoutKind::Natural`].
    Table { natural: bool },
    /// A table that takes its width from its content, with this space.
    TableIn { natural: bool },
    /// A block box in the formatting context of its container; the width is
    /// the x of the container's content box there. `align` is how the
    /// container moves its children: 1 for `-webkit-center`, 2 for
    /// `-webkit-right`.
    Block { align: u8 },
}

impl LayoutKind {
    pub(crate) fn cell(border: &Edges) -> Self {
        let Edges {
            top,
            right,
            bottom,
            left,
        } = *border;
        LayoutKind::Cell([top, right, bottom, left].map(f32::to_bits))
    }

    /// A block box in a container with the style `container`.
    pub(crate) fn block(container: &ComputedStyle) -> Self {
        LayoutKind::Block {
            align: match container.text_align {
                TextAlign::WebkitCenter => 1,
                TextAlign::WebkitRight => 2,
                _ => 0,
            },
        }
    }
}

/// The state of the layout that a result depends on besides the sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mode {
    /// 0 outside multi-column containers, else their number.
    columns: usize,
    /// See [`crate::table::TableCache`].
    percent_free: bool,
    /// [`LayoutContext::skip_spanners`].
    skip_spanners: bool,
}

/// What the content sizes of a box depend on besides the box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SizesKey {
    /// [`LayoutContext::intrinsic_height_base`], by its bits.
    height_base: Option<u32>,
    /// [`LayoutContext::intrinsic_stretch`], by its bits.
    stretch: Option<u32>,
    /// [`LayoutContext::intrinsic_content_only`].
    content_only: bool,
    mode: Mode,
}

impl LayoutContext<'_> {
    fn mode(&self) -> Mode {
        Mode {
            columns: self.columns.map_or(0, |columns| columns.nesting() + 1),
            percent_free: self.tables.is_percent_free(),
            skip_spanners: self.skip_spanners,
        }
    }

    /// The key of a box that is laid out as `kind` with `width` and, if
    /// given, `height` in `cb`.
    pub(crate) fn layout_key(
        &self,
        kind: LayoutKind,
        width: f32,
        height: Option<f32>,
        cb: ContainingBlock,
    ) -> LayoutKey {
        LayoutKey {
            kind,
            width: width.to_bits(),
            height: height.map(f32::to_bits),
            cb_width: cb.width.to_bits(),
            cb_height: cb.height.map(f32::to_bits),
            mode: self.mode(),
        }
    }

    /// The fragment of box `id` for `key`: a kept one, or the result of
    /// `compute`.
    ///
    /// The first time that a layout takes a fragment of an earlier one, it
    /// counts as work: so the search for a place next to floats
    /// (`block::try_opportunity`), which gives up after some layouts, ends
    /// where it would without a memory.
    pub(crate) fn layout_of(
        &mut self,
        id: usize,
        key: LayoutKey,
        compute: impl FnOnce(&mut Self) -> BoxFragment,
    ) -> BoxFragment {
        let now = self.memory.now;
        if let Some((fragment, first)) = self.memory.layouts.get(id, &key, now) {
            let fragment = fragment.clone();
            self.layout_units += u64::from(first);
            return fragment;
        }
        self.uncached_layouts += 1;
        // A container can measure the box while it computes content sizes:
        // the height of that container does not count in the box.
        let base = self.intrinsic_height_base.take();
        let stretch = self.intrinsic_stretch.take();
        let content_only = std::mem::take(&mut self.intrinsic_content_only);
        let fragment = compute(self);
        self.intrinsic_height_base = base;
        self.intrinsic_stretch = stretch;
        self.intrinsic_content_only = content_only;
        self.memory.layouts.insert(id, key, fragment.clone(), now);
        fragment
    }

    /// The kept layout of block box `id` for `key`; counts like a fragment
    /// in [`Self::layout_of`].
    pub(crate) fn kept_block(&mut self, id: usize, key: &LayoutKey) -> Option<KeptBlock> {
        let (block, first) = self.memory.blocks.get(id, key, self.memory.now)?;
        let block = block.clone();
        self.layout_units += u64::from(first);
        Some(block)
    }

    pub(crate) fn keep_block(&mut self, id: usize, key: LayoutKey, block: KeptBlock) {
        self.memory.blocks.insert(id, key, block, self.memory.now);
    }

    /// The content sizes of box `id`: the kept ones, or those that `compute`
    /// gives, which are kept. `compute` gets the height that the box stretches to
    /// ([`Self::intrinsic_stretch`]) and whether its ratio does not count
    /// ([`Self::intrinsic_content_only`]): neither is so for the boxes in it.
    pub(crate) fn content_sizes_of(
        &mut self,
        id: usize,
        compute: impl FnOnce(&mut Self, Option<f32>, bool) -> ContentSizes,
    ) -> ContentSizes {
        let key = SizesKey {
            height_base: self.intrinsic_height_base.map(f32::to_bits),
            stretch: self.intrinsic_stretch.map(f32::to_bits),
            content_only: self.intrinsic_content_only,
            mode: self.mode(),
        };
        let now = self.memory.now;
        if let Some((sizes, _)) = self.memory.sizes.get(id, &key, now) {
            return *sizes;
        }
        let stretched = self.intrinsic_stretch.take();
        let content_only = std::mem::take(&mut self.intrinsic_content_only);
        let sizes = compute(self, stretched, content_only);
        self.intrinsic_stretch = stretched;
        self.intrinsic_content_only = content_only;
        self.memory.sizes.insert(id, key, sizes, now);
        sizes
    }

    /// The shaped text of an inline formatting context (kept). `root_wraps`
    /// is true if the text of its container wraps (part of the key: the
    /// callers pass the style that they lay the context out with).
    pub(crate) fn shaped(
        &mut self,
        ifc: &InlineFormattingContext,
        root_wraps: bool,
    ) -> Rc<ShapedText> {
        let now = self.memory.now;
        if let Some((shaped, _)) = self.memory.shaped.get(ifc.id, &root_wraps, now) {
            return Rc::clone(shaped);
        }
        let shaped = Rc::new(crate::inline::shape_ifc(
            self.fonts, ifc, root_wraps, self.scale,
        ));
        self.memory
            .shaped
            .insert(ifc.id, root_wraps, Rc::clone(&shaped), now);
        shaped
    }
}

/// What all results of a memory depend on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Setting {
    pub(crate) scale: f32,
    pub(crate) quirks: QuirksMode,
    /// [`swb_text::FontContext::font_set`].
    pub(crate) fonts: u64,
}

/// What a document keeps from one layout for the next: see the module
/// documentation. [`crate::layout_again`] takes and fills it.
#[derive(Default)]
pub struct LayoutMemory {
    /// The boxes of the last layout.
    tree: BoxTree,
    /// The last box number given out.
    last_id: usize,
    setting: Option<Setting>,
    viewport: Size,
    /// The number of the current layout.
    now: u64,
    /// By inline formatting context, and whether its container's text wraps.
    shaped: Kept<bool, Rc<ShapedText>>,
    layouts: Kept<LayoutKey, BoxFragment>,
    blocks: Kept<LayoutKey, KeptBlock>,
    sizes: Kept<SizesKey, ContentSizes>,
}

impl std::fmt::Debug for LayoutMemory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LayoutMemory")
            .field("shaped", &self.shaped.boxes.len())
            .field("layouts", &self.layouts.boxes.len())
            .field("blocks", &self.blocks.boxes.len())
            .field("sizes", &self.sizes.boxes.len())
            .finish_non_exhaustive()
    }
}

impl LayoutMemory {
    /// True if no layout left something here: there was none, or a limit of
    /// its work acted (then the next one can differ from it).
    pub fn is_empty(&self) -> bool {
        self.tree.root.is_none() && self.tree.top_layer.is_empty()
    }

    /// Starts a layout with `setting` in `viewport`: drops what does not hold
    /// for it.
    pub(crate) fn begin(&mut self, setting: Setting, viewport: Size) {
        self.now += 1;
        if self.setting != Some(setting) {
            self.clear();
            self.setting = Some(setting);
        }
        if self.viewport != viewport {
            // Most boxes get other sizes: the kept ones would only take room.
            self.viewport = viewport;
            self.layouts = Kept::default();
            self.blocks = Kept::default();
        }
    }

    /// The number to count the boxes of the next box tree from.
    pub(crate) fn last_id(&self) -> usize {
        self.last_id
    }

    /// The path data that the last box tree parsed.
    pub(crate) fn svg_paths(&mut self) -> ParsedPaths {
        std::mem::take(&mut self.tree.svg_paths)
    }

    /// The styles of the missing images of the box tree before.
    pub(crate) fn missing_styles(&mut self) -> MissingStyles {
        std::mem::take(&mut self.tree.missing)
    }

    /// Gives the boxes of `tree` that are the same as in the last layout
    /// their old numbers, and drops the results of all others. They can be
    /// large: each holds the list of its children, or all glyphs of a text.
    pub(crate) fn adopt(&mut self, tree: &mut BoxTree) {
        self.last_id = tree.last_id;
        let gone = Matcher::adopt_numbers(tree, &self.tree);
        self.shaped.drop_boxes(&gone);
        self.layouts.drop_boxes(&gone);
        self.blocks.drop_boxes(&gone);
        self.sizes.drop_boxes(&gone);
    }

    /// Ends a layout of `tree`. `complete` is false if a limit of the work of
    /// a layout acted: which boxes it reached depends on the order of the
    /// work, so nothing is kept.
    pub(crate) fn end(&mut self, tree: BoxTree, complete: bool) {
        if !complete {
            self.clear();
            return;
        }
        self.tree = tree;
    }

    /// The numbers with kept results that no box of the last layout has.
    #[cfg(test)]
    pub(crate) fn left_over(&self) -> Vec<usize> {
        let mut ids = Vec::new();
        self.tree.ids(&mut ids);
        let live: std::collections::HashSet<usize> = ids.into_iter().collect();
        let kept = self.shaped.boxes.keys().chain(self.layouts.boxes.keys());
        kept.chain(self.blocks.boxes.keys())
            .chain(self.sizes.boxes.keys())
            .copied()
            .filter(|id| !live.contains(id))
            .collect()
    }

    /// Forgets everything but the numbers given out.
    fn clear(&mut self) {
        *self = LayoutMemory {
            last_id: self.last_id,
            now: self.now,
            viewport: self.viewport,
            ..LayoutMemory::default()
        };
    }
}
