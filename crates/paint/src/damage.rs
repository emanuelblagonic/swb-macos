//! The damage of a frame (ADR 0044 section 18): the device rectangles in
//! which a raster of a new display list can differ from a raster of the
//! list that the last frame drew, found by comparing the two lists.
//!
//! [`list_damage`] walks both lists in paint order, with the transform and
//! the clip of the open groups (one state: the walk only goes into groups
//! that are equal on both sides, so both sides are in the same state):
//!
//! - equal items add nothing (shared values compare by pointer first); an
//!   `Image`, a `Frame` and a mask with images also compare their media
//!   keys ([`media_keys`]: the decoded image and its content generation,
//!   the generation of a frame's document);
//! - two different groups of one kind add the bounds of both whole groups
//!   (the bounds that `group_bounds` stored) and the walk goes on after
//!   them; an opacity group whose opacity and blend mode are equal, and a
//!   transform group whose transform is an equal translation, are entered
//!   instead (their bounds only follow their content);
//! - other differences (different drawing items, a group that starts on
//!   one side only, a different clip, inserted items): a lookahead of at
//!   most `RESYNC` items per side finds the place where the lists meet
//!   again (two equal items in a row, only whole groups and clips skipped),
//!   and the skipped items are damage (a replaced item is the case of one
//!   step on each side); without such a place, the longest common suffix of
//!   the enclosing group is kept, cut to a place at the depth of the
//!   difference, and every item between is damage on both sides (whole
//!   groups for the groups that start there);
//! - inside a filter group the content is not clipped by the enclosing
//!   clips, and its damage grows by the filter's reach when the group ends.
//!
//! Every step goes forward over the items or skips whole groups (`ends`),
//! the suffix of a group is scanned once and the lookaheads have a budget
//! per diff (`RESYNC_BUDGET`), so the walk is linear in the lengths of
//! the lists; it keeps its own stack (no recursion).
//!
//! [`merge_damage`] rounds the rectangles out to whole pixels plus 1 px,
//! merges them into at most [`MAX_RECTS`] (a grid first when there are
//! many), makes each rectangle that touches a `backdrop-filter` box hold the
//! whole box (the filter reads the whole box: [`backdrop_boxes`]), and gives
//! a full raster when the damage covers more than half of the target.
//!
//! After a scroll of the viewport the caller moves the pixels of the last
//! frame first; `scroll.rs` has what differs then ([`scroll_damage`],
//! [`merge_scroll_damage`]).

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use swb_dom::NodeId;
use swb_layout::svg::DrawPaint;
use swb_layout::{GroupTransform, Matrix, Point, Rect, StickyCache};

use crate::border_image::BorderImageSource;
use crate::display_list::{DisplayItem, DisplayList, ImageRef};
use crate::filter::{self, Margins};
use crate::mask::MaskLayerImage;
use crate::raster::{ImageSource, PixelRect, RasterParams};

mod scroll;

use scroll::{Covered, Cut, Group, Scrolled};
pub use scroll::{MAX_SCROLL_RECTS, Shift, merge_scroll_damage, overlay_damage, scroll_damage};

/// The most rectangles of damage that a frame rasterizes.
pub const MAX_RECTS: usize = 8;

/// The most rectangles before the merge clusters them on a grid of
/// `GRID` x `GRID` cells.
const MAX_LOOSE_RECTS: usize = 64;

/// The cells per side of the grid of the first merge.
const GRID: u32 = 8;

/// How far the diff looks ahead on each side for the place where the lists
/// meet again after different items.
const RESYNC: usize = 64;

/// The most places that the lookaheads of one diff test ([`RESYNC`]): a list
/// that differs at every item falls back to the common suffix, so the diff
/// stays linear.
const RESYNC_BUDGET: usize = 200_000;

/// The most rounds of the merge with `backdrop-filter` boxes before the
/// damage becomes a full raster.
const MAX_BACKDROP_ROUNDS: usize = 8;

/// The second half of the media key of a `Frame` item whose document is
/// drawn: [`FRAME_READS_PIXELS`] if its list reads the pixels around it.
const FRAME_DRAWN: u64 = 1;

/// The second half of the media key of a `Frame` item whose list has a
/// `backdrop-filter` or a frame: a part that touches it holds all of it.
const FRAME_READS_PIXELS: u64 = 2;

/// The media keys of a display list: for each `Image`, `Frame` and
/// `PushMask` item and each path with a pattern (by index, in order), what its pixels
/// depend on beyond the item: the decoded image and its content generation, the generation
/// of a frame's document, the images of a mask or a pattern.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaKeys(Vec<(usize, [u64; 2])>);

impl MediaKeys {
    /// The key of the item at `index`, if it has one.
    fn get(&self, index: usize) -> Option<[u64; 2]> {
        let at = self.0.partition_point(|(i, _)| *i < index);
        self.0.get(at).filter(|(i, _)| *i == index).map(|(_, k)| *k)
    }
}

/// The media keys of `list` with the images and frames of `images`.
pub fn media_keys(list: &DisplayList, images: &dyn ImageSource) -> MediaKeys {
    MediaKeys(keys_of(&list.items, images))
}

/// The media keys of `items`, with their indices.
pub(crate) fn keys_of(items: &[DisplayItem], images: &dyn ImageSource) -> Vec<(usize, [u64; 2])> {
    let mut reader = KeyReader {
        images,
        lists: HashMap::new(),
    };
    let keys = items.iter().enumerate();
    keys.filter_map(|(i, item)| reader.key(item).map(|key| (i, key)))
        .collect()
}

/// Makes media keys.
struct KeyReader<'a> {
    images: &'a dyn ImageSource,
    /// The keys of the images in patterns, by the address of the list: many shapes can
    /// have one pattern.
    lists: HashMap<*const NodeId, u64>,
}

impl KeyReader<'_> {
    /// The media key of `item` (images, frames, and masks and patterns with images), if
    /// it has one.
    fn key(&mut self, item: &DisplayItem) -> Option<[u64; 2]> {
        let images = self.images;
        match item {
            DisplayItem::Image { image, .. } => Some(image_key(image, images)),
            DisplayItem::BorderImage { image, .. } => match &image.source {
                BorderImageSource::Image(image) => Some(image_key(image, images)),
                _ => None,
            },
            DisplayItem::Frame { node, .. } => Some(images.frame(*node).map_or([0, 0], |f| {
                [
                    f.generation,
                    if has_readers(f.list) {
                        FRAME_READS_PIXELS
                    } else {
                        FRAME_DRAWN
                    },
                ]
            })),
            DisplayItem::PushMask { layers, .. } => {
                let mut hasher = DefaultHasher::new();
                let mut any = false;
                for layer in layers.iter() {
                    match &layer.image {
                        MaskLayerImage::Image { image, .. } => {
                            image_key(image, images).hash(&mut hasher);
                            any = true;
                        }
                        MaskLayerImage::Content { images, .. } => {
                            any |= !images.is_empty();
                            self.list_key(images).hash(&mut hasher);
                        }
                        _ => {}
                    }
                }
                any.then(|| [hasher.finish(), 0])
            }
            DisplayItem::FillPath {
                paint: DrawPaint::Pattern(pattern),
                ..
            }
            | DisplayItem::StrokePath {
                paint: DrawPaint::Pattern(pattern),
                ..
            } => self.list_key(&pattern.images).map(|key| [key, 0]),
            _ => None,
        }
    }

    /// The key of the images of the elements `nodes`, if there are any.
    fn list_key(&mut self, nodes: &Arc<[NodeId]>) -> Option<u64> {
        if nodes.is_empty() {
            return None;
        }
        let images = self.images;
        let key = self.lists.entry(nodes.as_ptr()).or_insert_with(|| {
            let mut hasher = DefaultHasher::new();
            for node in nodes.iter() {
                image_key(&ImageRef::Node(*node), images).hash(&mut hasher);
            }
            hasher.finish()
        });
        Some(*key)
    }
}

/// The media key of an image: the decoded image (0 if it is not loaded)
/// and its content generation.
fn image_key(image: &ImageRef, images: &dyn ImageSource) -> [u64; 2] {
    let id = images.image(image).map_or(0, crate::DecodedImage::id);
    [id, images.generation(image)]
}

/// True if a frame's list has items that read pixels around them: a
/// `backdrop-filter` or a frame (whose list can have one).
fn has_readers(list: &DisplayList) -> bool {
    list.items.iter().any(|item| {
        matches!(
            item,
            DisplayItem::BackdropFilter { .. } | DisplayItem::Frame { .. }
        )
    })
}

/// A display list with its media keys.
#[derive(Clone, Copy)]
pub struct Side<'a> {
    /// The list.
    pub list: &'a DisplayList,
    /// Its media keys ([`media_keys`]).
    pub keys: &'a MediaKeys,
}

/// The damage of a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Damage {
    /// Nothing changed.
    None,
    /// These rectangles changed (inside the target, not overlapping; at most
    /// [`MAX_RECTS`], or [`MAX_SCROLL_RECTS`] after a scroll).
    Rects(Vec<PixelRect>),
    /// Rasterize everything.
    Full,
}

/// The damage found by [`list_damage`], before [`merge_damage`].
#[derive(Clone, Debug, Default)]
pub struct ListDamage {
    /// Device rectangles (target device px, not rounded).
    pub rects: Vec<Rect>,
    /// True if the lists cannot be compared (a group without its end), or
    /// after a scroll if the damage surely covers so much of the target that
    /// the walk stopped ([`scroll_damage`]): the frame needs a full raster.
    pub full: bool,
}

/// The state of the walk at a place in a list.
#[derive(Clone, Copy, Debug)]
struct State {
    /// From the current coordinates to the list's coordinates.
    list: Matrix,
    /// The clip in device px; `None` for none.
    clip: Option<Rect>,
    /// True inside a transform that is not a translation: its layer is
    /// resampled, which spreads a change by up to one more device pixel.
    resampled: bool,
    /// After a scroll of the viewport: where the content is cut (see
    /// [`scroll::Cut`]).
    cut: Cut,
}

/// What the walk needs besides the state.
struct Walk<'a> {
    /// From list coordinates to device px.
    base: Matrix,
    /// The scroll offset of the viewport at the old and at the new list.
    viewport_scroll: [Point; 2],
    /// The offsets of sticky boxes at these scroll offsets.
    sticky: [StickyCache; 2],
    /// How the pixels of the old list moved; `None` if the viewport did not
    /// scroll.
    scrolled: Option<Scrolled<'a>>,
    /// After a scroll: what the damage surely covers, to stop the walk once
    /// only a full raster is right. `None`: the walk goes to the end.
    covered: Option<Covered>,
    /// The open filter groups: their end clips the damage inside them, so
    /// that damage does not count in `covered`.
    filters: usize,
    out: &'a mut Vec<Rect>,
}

/// A group that the walk went into.
struct Open {
    /// The state before the group.
    before: State,
    /// The ends of the interior of the enclosing group (old, new).
    outer_ends: (usize, usize),
    /// For a filter group: where its damage starts in `out`, and its reach
    /// in device px.
    filter: Option<(usize, f32)>,
}

impl Open {
    /// The entry of a group that the walk enters; counts the open filter
    /// groups.
    fn new(
        walk: &mut Walk<'_>,
        before: State,
        outer_ends: (usize, usize),
        filter: Option<(usize, f32)>,
    ) -> Open {
        walk.filters += usize::from(filter.is_some());
        Open {
            before,
            outer_ends,
            filter,
        }
    }
}

/// The device rectangles in which a raster of `new` can differ from a raster
/// of `old`, both drawn with `params` (see the module documentation).
pub fn list_damage(old: Side<'_>, new: Side<'_>, params: RasterParams) -> ListDamage {
    walk_lists(old, new, params, params.viewport_scroll, (None, None))
}

/// [`list_damage`], and with `scrolled` after a scroll of the viewport:
/// `params` are those of the new raster, `old_scroll` is the viewport scroll
/// offset of the old one. With `covered`, the walk stops as soon as the
/// damage surely covers so much of the target that only a full raster is
/// right, and the result is `full`.
fn walk_lists(
    old: Side<'_>,
    new: Side<'_>,
    params: RasterParams,
    old_scroll: Point,
    (scrolled, covered): (Option<Scrolled<'_>>, Option<Covered>),
) -> ListDamage {
    let mut out = Vec::new();
    let (Some(old_ends), Some(new_ends)) =
        (group_ends(&old.list.items), group_ends(&new.list.items))
    else {
        return ListDamage {
            rects: out,
            full: true,
        };
    };
    let s = params.scale;
    let mut walk = Walk {
        base: Matrix::new(s, 0.0, 0.0, s, -params.scroll.x * s, -params.scroll.y * s),
        viewport_scroll: [old_scroll, params.viewport_scroll],
        sticky: [StickyCache::default(), StickyCache::default()],
        scrolled,
        covered,
        filters: 0,
        out: &mut out,
    };
    let lists = Lists {
        old,
        new,
        old_ends: &old_ends,
        new_ends: &new_ends,
        resync_budget: std::cell::Cell::new(RESYNC_BUDGET),
    };
    lists.walk(&mut walk);
    let full = walk.covers_enough();
    ListDamage { rects: out, full }
}

/// The two lists and their group ends.
struct Lists<'a> {
    old: Side<'a>,
    new: Side<'a>,
    old_ends: &'a [usize],
    new_ends: &'a [usize],
    /// What is left of [`RESYNC_BUDGET`].
    resync_budget: std::cell::Cell<usize>,
}

impl Lists<'_> {
    fn old_item(&self, i: usize) -> Option<&DisplayItem> {
        self.old.list.items.get(i)
    }

    fn new_item(&self, j: usize) -> Option<&DisplayItem> {
        self.new.list.items.get(j)
    }

    /// True if old item `i` and new item `j` are equal with equal media
    /// keys.
    fn same(&self, i: usize, j: usize) -> bool {
        match (self.old_item(i), self.new_item(j)) {
            (Some(a), Some(b)) => a == b && self.same_keys(i, j, a),
            _ => false,
        }
    }

    /// True if old item `i` and new item `j` (equal items) have equal
    /// media keys.
    fn same_keys(&self, i: usize, j: usize, item: &DisplayItem) -> bool {
        match item {
            DisplayItem::Image { .. }
            | DisplayItem::BorderImage { .. }
            | DisplayItem::Frame { .. }
            | DisplayItem::PushMask { .. }
            | DisplayItem::FillPath {
                paint: DrawPaint::Pattern(_),
                ..
            }
            | DisplayItem::StrokePath {
                paint: DrawPaint::Pattern(_),
                ..
            } => self.old.keys.get(i) == self.new.keys.get(j),
            _ => true,
        }
    }

    /// The synchronized walk.
    fn walk(&self, walk: &mut Walk<'_>) {
        let (mut i, mut j) = (0, 0);
        let (mut oe, mut ne) = (self.old.list.items.len(), self.new.list.items.len());
        let mut state = State {
            list: Matrix::IDENTITY,
            clip: None,
            resampled: false,
            cut: Cut::default(),
        };
        let mut stack: Vec<Open> = Vec::new();
        loop {
            if walk.covers_enough() {
                log::trace!("damage: the walk stops, the damage covers too much");
                break;
            }
            while i < oe && self.old_item(i).is_some_and(is_hit) {
                i += 1;
            }
            while j < ne && self.new_item(j).is_some_and(is_hit) {
                j += 1;
            }
            if i >= oe || j >= ne {
                // The end of the interior of a group: what is left on one
                // side is damage.
                self.span(walk, Which::Old, i..oe, state);
                self.span(walk, Which::New, j..ne, state);
                let Some(open) = stack.pop() else {
                    break;
                };
                if let Some((start, reach)) = open.filter {
                    grow_filter_damage(walk.out, start, reach, open.before.clip);
                    walk.filters = walk.filters.saturating_sub(1);
                }
                state = open.before;
                (i, j) = (oe + 1, ne + 1);
                (oe, ne) = open.outer_ends;
                continue;
            }
            let (Some(a), Some(b)) = (self.old_item(i), self.new_item(j)) else {
                break;
            };
            if a == b {
                if !self.same_keys(i, j, a) {
                    // Equal items with new content.
                    if is_push(a) {
                        walk.group(a, state, Which::Old);
                        walk.group(b, state, Which::New);
                        (i, j) = (self.old_end(i) + 1, self.new_end(j) + 1);
                    } else {
                        walk.item(a, state);
                        walk.item(b, state);
                        (i, j) = (i + 1, j + 1);
                    }
                    continue;
                }
                if opens(a) {
                    let Some(next) = self.enter_equal(walk, (i, j), b, state) else {
                        (i, j) = (self.old_end(i) + 1, self.new_end(j) + 1);
                        continue;
                    };
                    let filter = filter_reach(a, &state, walk);
                    stack.push(Open::new(walk, state, (oe, ne), filter));
                    state = next;
                    (oe, ne) = (self.old_end(i), self.new_end(j));
                    (i, j) = (i + 1, j + 1);
                } else {
                    walk.scrolled_item(a, state);
                    (i, j) = (i + 1, j + 1);
                }
                continue;
            }
            if is_push(a) && same_kind(a, b) {
                if enterable(a, b) {
                    let Some(next) = self.enter_equal(walk, (i, j), b, state) else {
                        (i, j) = (self.old_end(i) + 1, self.new_end(j) + 1);
                        continue;
                    };
                    stack.push(Open::new(walk, state, (oe, ne), None));
                    state = next;
                    (oe, ne) = (self.old_end(i), self.new_end(j));
                } else {
                    walk.group(a, state, Which::Old);
                    walk.group(b, state, Which::New);
                    // The walk goes on after the two groups.
                    (i, j) = (self.old_end(i), self.new_end(j));
                }
                (i, j) = (i + 1, j + 1);
                continue;
            }
            // Different items: replaced, or items or groups were added or
            // removed here. Where the lists meet again soon, the items up to
            // there are damage; else the common suffix decides.
            if let Some((da, db)) = self.resync((i, j), (oe, ne)) {
                self.span(walk, Which::Old, i..i + da, state);
                self.span(walk, Which::New, j..j + db, state);
                (i, j) = (i + da, j + db);
                continue;
            }
            (i, j) = self.mismatch(walk, (i, j), (oe, ne), state);
        }
    }

    /// The state inside the group or clip that `item` starts, which is
    /// equal on both sides (old item `i`, new item `j`; the bounds can
    /// differ). `None` after a scroll of the viewport that does not move the
    /// group with the page's pixels: its damage is added, and the walk goes
    /// on after it.
    fn enter_equal(
        &self,
        walk: &mut Walk<'_>,
        (i, j): (usize, usize),
        item: &DisplayItem,
        state: State,
    ) -> Option<State> {
        match walk.scrolled_group(item, state) {
            Group::Moves(state) => Some(state),
            Group::Skip => None,
            Group::Whole => {
                log::trace!("scroll damage: the whole {}", scroll::item_kind(item));
                for (which, item) in [
                    (Which::Old, self.old_item(i)),
                    (Which::New, self.new_item(j)),
                ] {
                    if let Some(item) = item {
                        walk.group(item, state, which);
                    }
                }
                None
            }
            Group::Items => {
                log::trace!("scroll damage: the items of a {}", scroll::item_kind(item));
                for (which, from, end) in [
                    (Which::Old, i, self.old_end(i)),
                    (Which::New, j, self.new_end(j)),
                ] {
                    let inside = walk.enter(item, state, which);
                    self.span(walk, which, from + 1..end, inside);
                }
                None
            }
        }
    }

    /// Where the lists meet again after old item `i` and new item `j`
    /// differ: the smallest steps `(da, db)` (at most [`RESYNC`] each, the
    /// smallest sum first) after which two items in a row are equal, or the
    /// interiors (which end at `oe` and `ne`) end together, and the skipped
    /// items on each side hold whole groups and clips (they start and end at
    /// the depth of `i`). `None` if there is none, or when the lookahead
    /// budget of the diff is used up: the caller falls back to the common
    /// suffix.
    fn resync(&self, (i, j): (usize, usize), (oe, ne): (usize, usize)) -> Option<(usize, usize)> {
        let budget = self.resync_budget.get();
        if budget == 0 {
            return None;
        }
        let old_ok = self.balanced(Which::Old, i, oe);
        let new_ok = self.balanced(Which::New, j, ne);
        let mut spent = 0;
        let mut found = None;
        'search: for total in 1..=2 * RESYNC {
            for da in total.saturating_sub(RESYNC)..=total.min(RESYNC) {
                let db = total - da;
                let (x, y) = (i + da, j + db);
                if x > oe || y > ne {
                    continue;
                }
                if !(old_ok.get(da).copied().unwrap_or(false)
                    && new_ok.get(db).copied().unwrap_or(false))
                {
                    continue;
                }
                spent += 1;
                let meet = (x == oe && y == ne)
                    || (self.same(x, y)
                        && ((x + 1 == oe && y + 1 == ne) || self.same(x + 1, y + 1)));
                if meet {
                    found = Some((da, db));
                    break 'search;
                }
            }
        }
        self.resync_budget.set(budget.saturating_sub(spent));
        found
    }

    /// For each `d` in `0..=RESYNC`: true if the items `from..from + d` of
    /// one list (inside an interior that ends at `end`) hold whole groups
    /// and clips: the depth never goes below the depth of `from` and ends
    /// there.
    fn balanced(&self, which: Which, from: usize, end: usize) -> Vec<bool> {
        let mut ok = Vec::with_capacity(RESYNC + 1);
        ok.push(true);
        let mut depth: i64 = 0;
        let mut broken = false;
        for q in from..(from + RESYNC).min(end) {
            let item = match which {
                Which::Old => self.old_item(q),
                Which::New => self.new_item(q),
            };
            match item {
                Some(item) if opens(item) => depth += 1,
                Some(item) if is_pop(item) => depth -= 1,
                _ => {}
            }
            broken |= depth < 0;
            ok.push(!broken && depth == 0);
        }
        ok
    }

    /// The end of the group that old item `i` starts (`i` if none).
    fn old_end(&self, i: usize) -> usize {
        self.old_ends.get(i).copied().unwrap_or(i).max(i)
    }

    /// The end of the group that new item `j` starts (`j` if none).
    fn new_end(&self, j: usize) -> usize {
        self.new_ends.get(j).copied().unwrap_or(j).max(j)
    }

    /// Where the kinds of old item `i` and new item `j` differ, inside a
    /// group whose interior ends at `oe` and `ne`: the damage up to the
    /// common suffix (cut to the depth of `i` and `j`), and the places where
    /// the walk goes on.
    fn mismatch(
        &self,
        walk: &mut Walk<'_>,
        (i, j): (usize, usize),
        (oe, ne): (usize, usize),
        state: State,
    ) -> (usize, usize) {
        let mut k = 0;
        while i + k < oe && j + k < ne && self.same(oe - 1 - k, ne - 1 - k) {
            k += 1;
        }
        // The first place of the suffix at depth 0 (the depth of `i`): the
        // depth before each item, counted back from the end of the
        // interior, which is at depth 0.
        let mut depth: i64 = 0;
        let mut start = oe;
        for q in (oe - k..oe).rev() {
            if let Some(item) = self.old_item(q) {
                if is_pop(item) {
                    depth += 1;
                } else if opens(item) {
                    depth -= 1;
                }
            }
            if depth == 0 {
                start = q;
            }
        }
        let new_start = ne - (oe - start);
        self.span(walk, Which::Old, i..start, state);
        self.span(walk, Which::New, j..new_start, state);
        (start, new_start)
    }

    /// Adds the damage of the items `range` of one list, which start at
    /// the depth of `state`: drawing items and whole groups; the walk goes
    /// into clips.
    fn span(&self, walk: &mut Walk<'_>, which: Which, range: std::ops::Range<usize>, state: State) {
        let (items, ends) = match which {
            Which::Old => (&self.old.list.items, self.old_ends),
            Which::New => (&self.new.list.items, self.new_ends),
        };
        let mut clips: Vec<State> = Vec::new();
        let mut state = state;
        let mut q = range.start;
        while q < range.end {
            let Some(item) = items.get(q) else {
                break;
            };
            match item {
                DisplayItem::PushClip(_) | DisplayItem::PushViewportClip => {
                    clips.push(state);
                    state = walk.enter(item, state, which);
                }
                DisplayItem::PopClip => {
                    if let Some(before) = clips.pop() {
                        state = before;
                    }
                }
                item if is_push(item) => {
                    walk.group(item, state, which);
                    q = ends.get(q).copied().unwrap_or(q).max(q);
                }
                item => walk.item(item, state),
            }
            q += 1;
        }
    }
}

/// One of the two lists.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Old,
    New,
}

impl Walk<'_> {
    /// The matrix from the coordinates of `state` to device px.
    fn device(&self, state: &State) -> Matrix {
        self.base.multiply(&state.list)
    }

    /// True if the damage found so far surely gives a full raster: the walk
    /// can stop.
    fn covers_enough(&self) -> bool {
        self.covered.as_ref().is_some_and(Covered::enough)
    }

    /// Adds `rect` (device px), clipped by `clip`.
    fn add(&mut self, rect: Rect, clip: Option<Rect>, resampled: bool) {
        if self.covers_enough() {
            return;
        }
        let rect = if resampled {
            Rect::new(
                rect.x - 1.0,
                rect.y - 1.0,
                rect.width + 2.0,
                rect.height + 2.0,
            )
        } else {
            rect
        };
        let rect = match clip {
            Some(c) => match rect.intersection(&c.outset(1.0)) {
                Some(r) => r,
                None => return,
            },
            None => rect,
        };
        if self.filters == 0
            && let Some(covered) = &mut self.covered
        {
            covered.add(&rect);
        }
        self.out.push(rect);
    }

    /// Adds the area that the drawing item `item` draws in.
    fn item(&mut self, item: &DisplayItem, state: State) {
        if let Some(bounds) = item.bounds() {
            let device = self.device(&state).map_visible(&bounds);
            self.add(device, state.clip, state.resampled);
        }
    }

    /// Adds the area of the whole group that `item` starts, a group of the
    /// list `which`.
    fn group(&mut self, item: &DisplayItem, state: State, which: Which) {
        let device = self.device(&state);
        let viewport_scroll = self.viewport_scroll[which as usize];
        // Content fixed to the viewport, at the viewport scroll offset; the
        // enclosing clips do not clip it.
        let fixed = |walk: &mut Walk<'_>, f: Option<Rect>, grow: &dyn Fn(Rect) -> Rect| {
            if let Some(f) = f {
                let at = walk.base.map_visible(&grow(f.translate(viewport_scroll)));
                walk.add(at, None, state.resampled);
            }
        };
        match item {
            DisplayItem::PushTransform {
                transform,
                bounds,
                fixed_bounds,
                ..
            } => {
                let m = self.resolve(transform, &state, which);
                let resampled = state.resampled || !m.is_translation();
                let rect = self.base.multiply(&m).map_visible(bounds);
                if fixed_bounds.is_some() {
                    self.add(rect, None, resampled);
                } else {
                    self.add(rect, state.clip, resampled);
                }
                fixed(self, *fixed_bounds, &|r| r);
            }
            DisplayItem::PushOpacity {
                bounds,
                fixed_bounds,
                escapes_clips,
                ..
            } => {
                let clip = if *escapes_clips { None } else { state.clip };
                self.add(device.map_visible(bounds), clip, state.resampled);
                fixed(self, *fixed_bounds, &|r| r);
            }
            DisplayItem::PushFilter {
                filter,
                bounds,
                fixed_bounds,
                escapes_clips,
                ..
            } => {
                let clip = if *escapes_clips { None } else { state.clip };
                let grown = filter::css_output_of(Some(*bounds), filter).unwrap_or_default();
                self.add(device.map_visible(&grown), clip, state.resampled);
                fixed(self, *fixed_bounds, &|r| filter::css_output(r, filter));
            }
            DisplayItem::PushMask { bounds, .. } | DisplayItem::PushSvgClip { bounds, .. } => {
                self.add(device.map_visible(bounds), state.clip, state.resampled);
            }
            _ => {}
        }
    }

    /// The matrix from the coordinates of a transform group of the list
    /// `which` to the list's coordinates.
    fn resolve(&mut self, transform: &GroupTransform, state: &State, which: Which) -> Matrix {
        let side = which as usize;
        transform.resolve_with(
            &state.list,
            self.viewport_scroll[side],
            &mut self.sticky[side],
        )
    }

    /// The state inside the group or clip that `item` starts, a group of
    /// the list `which`.
    fn enter(&mut self, item: &DisplayItem, state: State, which: Which) -> State {
        match item {
            DisplayItem::PushTransform { transform, .. } => {
                let m = self.resolve(transform, &state, which);
                State {
                    list: m,
                    resampled: state.resampled || !m.is_translation(),
                    ..state
                }
            }
            DisplayItem::PushClip(rect) => {
                let device = round_out(self.device(&state).map_visible(rect));
                let clip = match state.clip {
                    Some(c) => c
                        .intersection(&device)
                        .unwrap_or(Rect::new(c.x, c.y, 0.0, 0.0)),
                    None => device,
                };
                State {
                    clip: Some(clip),
                    ..state
                }
            }
            // A viewport clip replaces the enclosing clips; the content of a
            // filter is drawn without them (they clip the result).
            DisplayItem::PushViewportClip | DisplayItem::PushFilter { .. } => State {
                clip: None,
                ..state
            },
            _ => state,
        }
    }
}

/// The reach of the filter group that `item` starts (device px) and where
/// its damage starts, or `None` if it is no filter group.
fn filter_reach(item: &DisplayItem, state: &State, walk: &Walk<'_>) -> Option<(usize, f32)> {
    let DisplayItem::PushFilter { filter, .. } = item else {
        return None;
    };
    let reach = filter::list_reach(filter, walk.device(state).max_scale());
    Some((walk.out.len(), reach))
}

/// Grows the damage `out[start..]` of the content of a filter group by its
/// reach `reach` (device px) and clips it by `clip`, the clip around the
/// group.
fn grow_filter_damage(out: &mut Vec<Rect>, start: usize, reach: f32, clip: Option<Rect>) {
    let grown: Vec<Rect> = out
        .get(start..)
        .unwrap_or(&[])
        .iter()
        .map(|r| r.outset(reach))
        .filter_map(|r| match clip {
            Some(c) => r.intersection(&c.outset(1.0)),
            None => Some(r),
        })
        .collect();
    out.truncate(start);
    out.extend(grown);
}

/// The smallest rectangle of whole pixels that contains `r`.
fn round_out(r: Rect) -> Rect {
    let x = r.x.floor();
    let y = r.y.floor();
    Rect::new(x, y, r.right().ceil() - x, r.bottom().ceil() - y)
}

/// True for items that hit testing uses and that draw nothing.
fn is_hit(item: &DisplayItem) -> bool {
    matches!(
        item,
        DisplayItem::HitRegion { .. } | DisplayItem::HitShape { .. }
    )
}

/// True for the items that start a group with bounds.
fn is_push(item: &DisplayItem) -> bool {
    matches!(
        item,
        DisplayItem::PushTransform { .. }
            | DisplayItem::PushOpacity { .. }
            | DisplayItem::PushFilter { .. }
            | DisplayItem::PushMask { .. }
            | DisplayItem::PushSvgClip { .. }
    )
}

/// True for the items that start a group or a clip.
fn opens(item: &DisplayItem) -> bool {
    is_push(item)
        || matches!(
            item,
            DisplayItem::PushClip(_) | DisplayItem::PushViewportClip
        )
}

/// True for the items that end a group or a clip.
fn is_pop(item: &DisplayItem) -> bool {
    matches!(
        item,
        DisplayItem::PopTransform
            | DisplayItem::PopOpacity
            | DisplayItem::PopFilter
            | DisplayItem::PopMask
            | DisplayItem::PopSvgClip
            | DisplayItem::PopClip
    )
}

/// True if two group items are of one kind.
fn same_kind(a: &DisplayItem, b: &DisplayItem) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// True if two different groups of one kind draw their content in the same
/// way, so that only their content can differ: transform groups with an
/// equal translation (a fixed or sticky box, or a translation matrix).
/// Their bounds follow their content and only cull it. Opacity groups are
/// never entered when they differ: their layer has the extent of their
/// bounds, and the anti-aliasing of equal content changes with that extent.
fn enterable(a: &DisplayItem, b: &DisplayItem) -> bool {
    match (a, b) {
        (
            DisplayItem::PushTransform { transform, .. },
            DisplayItem::PushTransform { transform: t2, .. },
        ) => {
            transform == t2
                && match transform {
                    GroupTransform::Matrix(m) => m.is_translation(),
                    GroupTransform::Fixed | GroupTransform::Sticky(_) => true,
                }
        }
        _ => false,
    }
}

/// The index of the matching end of each group and clip of `items` (0 for
/// other items), or `None` if the groups do not nest (an end without its
/// start, of another kind, or a start without its end).
pub(crate) fn group_ends(items: &[DisplayItem]) -> Option<Vec<usize>> {
    let mut ends = vec![0; items.len()];
    let mut open: Vec<usize> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if opens(item) {
            open.push(i);
        } else if is_pop(item) {
            let start = open.pop()?;
            if !closes(items.get(start)?, item) {
                return None;
            }
            *ends.get_mut(start)? = i;
        }
    }
    open.is_empty().then_some(ends)
}

/// True if `end` ends the group or clip that `start` starts.
fn closes(start: &DisplayItem, end: &DisplayItem) -> bool {
    matches!(
        (start, end),
        (DisplayItem::PushTransform { .. }, DisplayItem::PopTransform)
            | (DisplayItem::PushOpacity { .. }, DisplayItem::PopOpacity)
            | (DisplayItem::PushFilter { .. }, DisplayItem::PopFilter)
            | (DisplayItem::PushMask { .. }, DisplayItem::PopMask)
            | (DisplayItem::PushSvgClip { .. }, DisplayItem::PopSvgClip)
            | (
                DisplayItem::PushClip(_) | DisplayItem::PushViewportClip,
                DisplayItem::PopClip
            )
    )
}

/// The boxes of the `backdrop-filter` items of `list` in device px (with
/// `params`), and of the frames whose lists can have them: a rectangle of
/// damage that touches one must hold all of it, because the filter reads
/// the whole box. Inside a filter group a box grows by the filter's reach
/// (the filter's content is drawn where it reads), inside a resampled
/// transform by 4 px.
pub fn backdrop_boxes(list: &DisplayList, keys: &MediaKeys, params: RasterParams) -> Vec<Rect> {
    let backdrops = backdrops(list, keys, params);
    backdrops.into_iter().map(|b| b.rect).collect()
}

/// A box that reads pixels of the target below it.
pub(crate) struct Backdrop {
    /// The box in device px, as [`backdrop_boxes`] gives it.
    pub(crate) rect: Rect,
    /// How far from a pixel of the box the filter reads for it, inside the
    /// box; `None`: a pixel can depend on the whole box.
    pub(crate) reach: Option<Margins>,
}

/// The boxes of [`backdrop_boxes`], in the order of the list.
pub(crate) fn backdrops(
    list: &DisplayList,
    keys: &MediaKeys,
    params: RasterParams,
) -> Vec<Backdrop> {
    let mut boxes = Vec::new();
    if !list.items.iter().any(|item| {
        matches!(
            item,
            DisplayItem::BackdropFilter { .. } | DisplayItem::Frame { .. }
        )
    }) {
        return boxes;
    }
    let s = params.scale;
    let base = Matrix::new(s, 0.0, 0.0, s, -params.scroll.x * s, -params.scroll.y * s);
    let mut sticky = StickyCache::default();
    // The list matrix, the growth, and whether the group is a transform.
    let mut stack: Vec<(Matrix, f32)> = Vec::new();
    let mut matrix = Matrix::IDENTITY;
    let mut grow = 0.0_f32;
    for (i, item) in list.items.iter().enumerate() {
        match item {
            DisplayItem::PushTransform { transform, .. } => {
                stack.push((matrix, grow));
                matrix = transform.resolve_with(&matrix, params.viewport_scroll, &mut sticky);
                if !matrix.is_translation() {
                    grow = grow.max(4.0);
                }
            }
            DisplayItem::PushFilter { filter, .. } => {
                stack.push((matrix, grow));
                grow += filter::list_reach(filter, base.multiply(&matrix).max_scale());
            }
            DisplayItem::PushOpacity { .. }
            | DisplayItem::PushMask { .. }
            | DisplayItem::PushSvgClip { .. } => stack.push((matrix, grow)),
            DisplayItem::PopTransform
            | DisplayItem::PopFilter
            | DisplayItem::PopOpacity
            | DisplayItem::PopMask
            | DisplayItem::PopSvgClip => {
                if let Some((m, g)) = stack.pop() {
                    matrix = m;
                    grow = g;
                }
            }
            DisplayItem::BackdropFilter {
                rect,
                filter,
                current_color,
                ..
            } => {
                // Outside filters and resampled layers, the box is drawn
                // straight into the pixels that it reads.
                let direct = grow == 0.0 && matrix.is_translation();
                boxes.push(Backdrop {
                    rect: base.multiply(&matrix).map_visible(rect).outset(grow),
                    reach: direct.then(|| {
                        let ops = filter::device_ops(filter, *current_color, s, Point::default());
                        filter::backward_reach(&ops)
                    }),
                });
            }
            DisplayItem::Frame { rect, .. }
                if keys.get(i).is_some_and(|k| k[1] == FRAME_READS_PIXELS) =>
            {
                boxes.push(Backdrop {
                    rect: base.multiply(&matrix).map_visible(rect).outset(grow),
                    reach: None,
                });
            }
            _ => {}
        }
    }
    boxes
}

/// The damage of a target of `size` device px from the device rectangles
/// `rects` (see the module documentation); `boxes` from
/// [`backdrop_boxes`].
pub fn merge_damage(rects: &[Rect], boxes: &[Rect], size: (u32, u32)) -> Damage {
    let (width, height) = size;
    let mut merged = Vec::with_capacity(rects.len().min(MAX_LOOSE_RECTS));
    for r in rects {
        let Some(p) = pixel_rect(*r, 1.0, size) else {
            if !(r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite())
            {
                return Damage::Full;
            }
            continue;
        };
        merged.push(p);
    }
    if merged.is_empty() {
        return Damage::None;
    }
    if merged.len() > MAX_LOOSE_RECTS {
        merged = on_grid(&merged, size);
    }
    merge_pairs(&mut merged, MAX_RECTS);
    let boxes: Vec<PixelRect> = boxes
        .iter()
        .filter_map(|b| pixel_rect(*b, 1.0, size))
        .collect();
    let mut rounds = 0;
    while hold_boxes(&mut merged, &boxes) {
        rounds += 1;
        if rounds > MAX_BACKDROP_ROUNDS {
            return Damage::Full;
        }
        merge_pairs(&mut merged, MAX_RECTS);
    }
    let area: u64 = merged.iter().map(PixelRect::area).sum();
    if area.saturating_mul(2) > u64::from(width) * u64::from(height) {
        return Damage::Full;
    }
    Damage::Rects(merged)
}

/// `rects` (inside a target of `size`) made disjoint (overlapping ones
/// become their bounding box) and grown so that each one that touches one
/// of `boxes` (from [`backdrop_boxes`]) holds all of it. For a raster of
/// parts that are not the damage of a frame (the oracle of the region
/// raster); after [`MAX_BACKDROP_ROUNDS`] rounds of growth, the whole
/// target.
pub fn hold_backdrop_boxes(
    rects: &[PixelRect],
    boxes: &[Rect],
    size: (u32, u32),
) -> Vec<PixelRect> {
    let boxes: Vec<PixelRect> = boxes
        .iter()
        .filter_map(|b| pixel_rect(*b, 1.0, size))
        .collect();
    let mut rects: Vec<PixelRect> = rects
        .iter()
        .map(|r| r.clamp_to(size.0, size.1))
        .filter(|r| !r.is_empty())
        .collect();
    if rects.len() > MAX_LOOSE_RECTS {
        rects = on_grid(&rects, size);
    }
    for _ in 0..MAX_BACKDROP_ROUNDS {
        merge_overlaps(&mut rects);
        if !hold_boxes(&mut rects, &boxes) {
            return rects;
        }
    }
    vec![PixelRect::from_edges(0, 0, size.0, size.1)]
}

/// Merges overlapping rectangles into their bounding box until none
/// overlap.
fn merge_overlaps(rects: &mut Vec<PixelRect>) {
    merge_until_disjoint(rects, overlaps, union);
}

/// Replaces the first pair of `items` that `overlap` finds by its `union`
/// (the second item leaves by `swap_remove`) and starts again, until no pair
/// overlaps. For few items.
pub(crate) fn merge_until_disjoint<T: Copy>(
    items: &mut Vec<T>,
    overlap: impl Fn(T, T) -> bool,
    union: impl Fn(T, T) -> T,
) {
    let mut merged = true;
    while merged {
        merged = false;
        'pairs: for a in 0..items.len() {
            for b in a + 1..items.len() {
                let (Some(&ia), Some(&ib)) = (items.get(a), items.get(b)) else {
                    continue;
                };
                if overlap(ia, ib) {
                    items.swap_remove(b);
                    if let Some(i) = items.get_mut(a) {
                        *i = union(ia, ib);
                    }
                    merged = true;
                    break 'pairs;
                }
            }
        }
    }
}

/// `r` (device px) rounded out to whole pixels and grown by `margin` px,
/// inside the target; `None` if nothing is left or `r` is not finite.
fn pixel_rect(r: Rect, margin: f32, (width, height): (u32, u32)) -> Option<PixelRect> {
    let finite = [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite());
    if !finite || r.width < 0.0 || r.height < 0.0 {
        return None;
    }
    let clamp = |v: f32, max: u32| v.clamp(0.0, max as f32) as u32;
    let p = PixelRect::from_edges(
        clamp((r.x - margin).floor(), width),
        clamp((r.y - margin).floor(), height),
        clamp((r.right() + margin).ceil(), width),
        clamp((r.bottom() + margin).ceil(), height),
    );
    (!p.is_empty()).then_some(p)
}

/// The rectangles merged by grid cell: each goes to the cell of its center.
fn on_grid(rects: &[PixelRect], (width, height): (u32, u32)) -> Vec<PixelRect> {
    let cell_w = width.div_ceil(GRID).max(1);
    let cell_h = height.div_ceil(GRID).max(1);
    let mut cells: Vec<Option<PixelRect>> = vec![None; (GRID * GRID) as usize];
    for r in rects {
        let cx = ((r.x + r.width / 2) / cell_w).min(GRID - 1);
        let cy = ((r.y + r.height / 2) / cell_h).min(GRID - 1);
        if let Some(cell) = cells.get_mut((cy * GRID + cx) as usize) {
            *cell = Some(cell.map_or(*r, |c| union(c, *r)));
        }
    }
    cells.into_iter().flatten().collect()
}

/// Merges rectangles until none overlap and there are at most `max`: each
/// step merges the pair whose bounding box adds the least area
/// (overlapping pairs first). At most [`MAX_LOOSE_RECTS`] rectangles come
/// in, so the steps are bounded.
fn merge_pairs(rects: &mut Vec<PixelRect>, max: usize) {
    loop {
        let mut best: Option<(bool, i64, usize, usize)> = None;
        for a in 0..rects.len() {
            for b in a + 1..rects.len() {
                let (Some(&ra), Some(&rb)) = (rects.get(a), rects.get(b)) else {
                    continue;
                };
                let overlap = overlaps(ra, rb);
                let cost = union(ra, rb).area() as i64 - ra.area() as i64 - rb.area() as i64;
                let better = match best {
                    None => true,
                    Some((o, c, _, _)) => (overlap && !o) || (overlap == o && cost < c),
                };
                if better {
                    best = Some((overlap, cost, a, b));
                }
            }
        }
        let Some((overlap, _, a, b)) = best else {
            return;
        };
        if !overlap && rects.len() <= max {
            return;
        }
        let rb = rects.swap_remove(b);
        if let Some(ra) = rects.get_mut(a) {
            *ra = union(*ra, rb);
        }
    }
}

/// Makes each rectangle that touches a box hold the whole box. True if a
/// rectangle grew.
fn hold_boxes(rects: &mut [PixelRect], boxes: &[PixelRect]) -> bool {
    let mut grew = false;
    for b in boxes {
        for r in rects.iter_mut() {
            if overlaps(*r, *b) && !contains(*r, *b) {
                *r = union(*r, *b);
                grew = true;
            }
        }
    }
    grew
}

fn overlaps(a: PixelRect, b: PixelRect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn contains(outer: PixelRect, inner: PixelRect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && outer.right() >= inner.right()
        && outer.bottom() >= inner.bottom()
}

fn union(a: PixelRect, b: PixelRect) -> PixelRect {
    PixelRect::from_edges(
        a.x.min(b.x),
        a.y.min(b.y),
        a.right().max(b.right()),
        a.bottom().max(b.bottom()),
    )
}

#[cfg(test)]
pub(crate) mod random_bands;
#[cfg(test)]
pub(crate) mod random_pairs;
#[cfg(test)]
mod tests;
