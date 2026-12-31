//! The timelines of the animations that follow a scroll offset (`animation-timeline`, ADR 0210):
//! finds the scroll container and the subject of each, measures them in the layout and gives the
//! samples to the animation records ([`swb_style::animation::DocumentAnimations::set_samples`]).
//!
//! A frame samples once: the rendering update of the page before its `scroll` events, and a paint
//! after its layout, if that changed something. A read of a script does not sample: it sees the
//! values of the last frame (measured in Chrome 159).
//!
//! - `scroll()` and `view()` take the nearest scroll container in the chain of containing blocks.
//! - A name is looked up from the animated element through its ancestors in the flat tree: its
//!   own `scroll-timeline-name` first, then its `view-timeline-name`, then its `timeline-scope`,
//!   which gives the name of the only element below that defines it; two of them, or none, make
//!   an inactive timeline.
//!
//! <https://drafts.csswg.org/scroll-animations-1/>

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use swb_dom::{Document, NodeId};
use swb_layout::{BoxOwner, Point, Size, UnscrolledBox};
use swb_style::animation::{
    AnimationId, AnimationTimeline, SubjectPlace, TimelineAxis, TimelineInset, TimelineRequest,
    TimelineSample, TimelineScroller, TimelineSpan,
};
use swb_style::{ComputedStyle, StyleMap};
use swb_text::FontContext;

use super::DocumentState;
use super::queries::scroll_padding;
use crate::scrollers::{NearestScrollers, Scrollers};

/// How often a frame lays out again because the samples of its layout changed styles: the values
/// of a page whose animations change what they measure follow in the next frames.
const MAX_PASSES: usize = 2;

/// How many frames in a row follow a mere change of the layout: a page whose animations change
/// their own timelines at each frame comes to rest.
const MAX_SETTLING_FRAMES: u8 = 4;

/// The longest list of names that a lookup reads from end to end.
const SHORT_LIST: usize = 8;

/// What the document keeps of its scroll timelines between the frames.
#[derive(Debug, Default)]
pub(super) struct ScrollTimelines {
    /// The state of the last samples; `None` before the first ones.
    seen: Option<Seen>,
    /// The frames in a row that sampled only because of a new layout.
    settling: u8,
    /// The boxes of the subjects and their scroll containers in the layout with the serial.
    boxes: Option<MeasuredBoxes>,
}

/// What a sample depends on.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    layout: u64,
    styles: u64,
    offsets: SeenOffsets,
}

/// The part of [`Seen`] that does not come from the animations.
#[derive(Clone, Debug, PartialEq)]
struct SeenOffsets {
    generation: u64,
    viewport: Size,
    scroll: Point,
    scrollers: HashMap<NodeId, Point>,
}

#[derive(Debug)]
struct MeasuredBoxes {
    layout: u64,
    wanted: HashSet<BoxOwner>,
    boxes: HashMap<BoxOwner, UnscrolledBox>,
}

/// The element whose scroll offset a timeline follows.
#[derive(Clone, Debug, PartialEq)]
struct Source {
    /// The scroll container; `None` for the viewport.
    scroller: Option<NodeId>,
    axis: TimelineAxis,
    /// For a view timeline its subject, and the insets.
    subject: Option<(BoxOwner, TimelineInset)>,
}

/// The timeline that a name or a function stands for.
#[derive(Clone, Debug, PartialEq)]
enum Found {
    /// No element has the name.
    Missing,
    /// The timeline never has a time.
    Inactive,
    Source(Source),
}

/// A list of names in a style. Equal styles share it, so its address stands for it.
type NameList = [Option<Arc<str>>];

/// Finds the sources of timelines, with the answers so far. Only the names that an animation
/// asks for cost work.
struct Finder<'a> {
    dom: &'a Document,
    styles: &'a StyleMap,
    scrollers: &'a Scrollers,
    nearest: NearestScrollers,
    /// The timelines of names, looked up from an element.
    names: HashMap<(NodeId, Arc<str>), Found>,
    /// The names that animations ask for.
    asked: HashSet<&'a str>,
    /// The places of these names in the long lists of names, by the address of the list.
    places: HashMap<usize, HashMap<&'a str, usize>>,
    /// The elements with a timeline of a name; made at the first need.
    definers: Option<HashMap<&'a str, Vec<NodeId>>>,
    /// The timelines that a name stands for at the elements with the name in their
    /// `timeline-scope`.
    scopes: HashMap<Arc<str>, HashMap<NodeId, Found>>,
}

impl<'a> Finder<'a> {
    /// The timeline of an animation of `owner`.
    fn find(&mut self, owner: BoxOwner, timeline: &AnimationTimeline) -> Found {
        match timeline {
            // The records of these ask for no sample.
            AnimationTimeline::Auto | AnimationTimeline::None => Found::Missing,
            AnimationTimeline::Named(name) => self.named(owner, name),
            AnimationTimeline::Scroll(TimelineScroller::Own, axis) => self.own(owner, *axis),
            AnimationTimeline::Scroll(scroller, axis) => Found::Source(Source {
                scroller: match scroller {
                    TimelineScroller::Nearest => self.nearest(owner),
                    _ => None,
                },
                axis: *axis,
                subject: None,
            }),
            AnimationTimeline::View(axis, inset) => self.view(owner, *axis, inset.clone()),
        }
    }

    fn nearest(&mut self, owner: BoxOwner) -> Option<NodeId> {
        self.scrollers
            .nearest(self.dom, self.styles, owner, &mut self.nearest)
    }

    /// The scroll timeline of the box of `owner` itself. The root element stands for the viewport.
    fn own(&self, owner: BoxOwner, axis: TimelineAxis) -> Found {
        let (node, pseudo) = owner;
        let scrolls = pseudo.is_none() && self.scrollers.get(node).is_some();
        if !scrolls && (pseudo.is_some() || self.dom.document_element() != Some(node)) {
            return Found::Inactive;
        }
        Found::Source(Source {
            scroller: scrolls.then_some(node),
            axis,
            subject: None,
        })
    }

    /// The view timeline with the subject `owner`.
    fn view(&mut self, owner: BoxOwner, axis: TimelineAxis, inset: TimelineInset) -> Found {
        Found::Source(Source {
            scroller: self.nearest(owner),
            axis,
            subject: Some((owner, inset)),
        })
    }

    /// The timeline `name` for `owner`: from itself up through its ancestors.
    fn named(&mut self, owner: BoxOwner, name: &Arc<str>) -> Found {
        let (node, pseudo) = owner;
        let styles = self.styles;
        if let Some(style) = pseudo.and_then(|kind| styles.pseudo(node, kind))
            && let Some(found) = self.defined(owner, style, name)
        {
            return found;
        }
        let mut passed = Vec::new();
        let mut found = Found::Missing;
        let mut current = Some(node);
        while let Some(element) = current {
            if let Some(known) = self.names.get(&(element, Arc::clone(name))) {
                found = known.clone();
                break;
            }
            passed.push(element);
            if let Some(style) = styles.get(element) {
                if let Some(own) = self.defined((element, None), style, name) {
                    found = own;
                    break;
                }
                if self.in_scope(style, name) {
                    if !self.scopes.contains_key(name) {
                        let scopes = self.scopes_of(name);
                        self.scopes.insert(Arc::clone(name), scopes);
                    }
                    let at = self.scopes.get(name).and_then(|s| s.get(&element));
                    found = at.cloned().unwrap_or(Found::Inactive);
                    break;
                }
            }
            current = self.dom.flat_parent_element(element);
        }
        for element in passed {
            self.names
                .insert((element, Arc::clone(name)), found.clone());
        }
        found
    }

    /// The timeline that the style of `owner` calls `name`: a scroll timeline comes first.
    fn defined(&mut self, owner: BoxOwner, style: &'a ComputedStyle, name: &str) -> Option<Found> {
        let rare = style.rare();
        let axis = |axes: &[TimelineAxis], i: usize| {
            let axis = axes.get(i % axes.len().max(1));
            axis.copied().unwrap_or_default()
        };
        if let Some(i) = self.place(&rare.scroll_timeline_name, name) {
            return Some(self.own(owner, axis(&rare.scroll_timeline_axis, i)));
        }
        let i = self.place(&rare.view_timeline_name, name)?;
        let insets = &rare.view_timeline_inset;
        let inset = insets.get(i % insets.len().max(1)).cloned();
        let axis = axis(&rare.view_timeline_axis, i);
        Some(self.view(owner, axis, inset.unwrap_or_default()))
    }

    /// The place of `name`, which an animation asks for, in `names`: the last one of a name
    /// counts, as for the other lists of names.
    fn place(&mut self, names: &'a NameList, name: &str) -> Option<usize> {
        if names.len() <= SHORT_LIST {
            return names.iter().rposition(|n| n.as_deref() == Some(name));
        }
        let asked = &self.asked;
        let places = self
            .places
            .entry(names.as_ptr() as usize)
            .or_insert_with(|| {
                let names = names.iter().enumerate();
                names
                    .filter_map(|(i, n)| Some((n.as_deref().filter(|n| asked.contains(n))?, i)))
                    .collect()
            });
        places.get(name).copied()
    }

    /// True if the `timeline-scope` of `style` has `name`, which an animation asks for.
    fn in_scope(&mut self, style: &'a ComputedStyle, name: &str) -> bool {
        let names = &style.rare().timeline_scope;
        if names.len() <= SHORT_LIST {
            return names.iter().any(|n| **n == *name);
        }
        let asked = &self.asked;
        let places = self
            .places
            .entry(names.as_ptr() as usize)
            .or_insert_with(|| {
                let names = names.iter().map(|n| (&**n, 0));
                names.filter(|(n, _)| asked.contains(n)).collect()
            });
        places.contains_key(name)
    }

    /// The timelines of `name` at the elements that have it in their `timeline-scope`: each
    /// element with a timeline of the name gives it to the nearest such ancestor.
    fn scopes_of(&mut self, name: &str) -> HashMap<NodeId, Found> {
        let styles = self.styles;
        let mut definers = self.definers.take().unwrap_or_else(|| self.all_definers());
        let elements = definers.remove(name).unwrap_or_default();
        self.definers = Some(definers);
        let mut scopes: HashMap<NodeId, Found> = HashMap::new();
        // The nearest scope at or above an element.
        let mut nearest: HashMap<NodeId, Option<NodeId>> = HashMap::new();
        for node in elements {
            let style = styles.get(node);
            let Some(found) = style.and_then(|s| self.defined((node, None), s, name)) else {
                continue;
            };
            let mut passed = Vec::new();
            let mut scope = None;
            for ancestor in self.dom.flat_ancestors(node) {
                if let Some(&known) = nearest.get(&ancestor) {
                    scope = known;
                    break;
                }
                passed.push(ancestor);
                if let Some(style) = styles.get(ancestor)
                    && self.in_scope(style, name)
                {
                    scope = Some(ancestor);
                    break;
                }
            }
            nearest.extend(passed.into_iter().map(|a| (a, scope)));
            if let Some(scope) = scope {
                scopes
                    .entry(scope)
                    .and_modify(|f| *f = Found::Inactive)
                    .or_insert(found);
            }
        }
        scopes
    }

    /// The elements with a timeline of each name that an animation asks for.
    fn all_definers(&self) -> HashMap<&'a str, Vec<NodeId>> {
        let mut definers: HashMap<&'a str, Vec<NodeId>> = HashMap::new();
        // The asked names in each list, by its address.
        let mut hits: HashMap<usize, Vec<&'a str>> = HashMap::new();
        for (node, style) in self.styles.elements() {
            let rare = style.rare();
            for list in [&rare.scroll_timeline_name, &rare.view_timeline_name] {
                let names = hits.entry(list.as_ptr() as usize).or_insert_with(|| {
                    let names: HashSet<&str> = list.iter().flatten().map(|n| &**n).collect();
                    names.intersection(&self.asked).copied().collect()
                });
                for name in names {
                    let nodes = definers.entry(name).or_default();
                    // An element can have the name in both lists.
                    if nodes.last() != Some(&node) {
                        nodes.push(node);
                    }
                }
            }
        }
        definers
    }
}

impl DocumentState {
    /// True if the document has animations that follow a scroll offset.
    pub(crate) fn has_scroll_timelines(&self) -> bool {
        self.animations
            .try_borrow()
            .is_ok_and(|a| a.has_scroll_driven())
    }

    /// True if a frame has to sample the scroll timelines: something that they measure changed
    /// since the last samples.
    pub(crate) fn scroll_timelines_due(&self) -> bool {
        if self.retired || !self.has_scroll_timelines() || !self.stylesheets_settled() {
            return false;
        }
        let Some(seen) = &self.scroll_timelines.seen else {
            return true;
        };
        let settles = self.scroll_timelines.settling < MAX_SETTLING_FRAMES;
        !self.same_offsets(seen) || (settles && seen.layout != self.layout_serial)
    }

    /// True if the document scrolled nowhere and has the same nodes as at the samples `seen`.
    fn same_offsets(&self, seen: &Seen) -> bool {
        seen.offsets.generation == self.dom.generation()
            && seen.offsets.viewport == self.view.viewport
            && seen.offsets.scroll == self.scroll
            && seen.offsets.scrollers == *self.scrollers.offsets()
    }

    /// True if a paint has to sample the scroll timelines: the last samples are of another
    /// layout, of other styles or of other offsets, or an animation waits for one.
    fn scroll_samples_outdated(&self) -> bool {
        self.has_scroll_timelines()
            && (self.animations.borrow().waits_for_samples()
                || self.scroll_timelines.seen.as_ref().is_none_or(|seen| {
                    seen.layout != self.layout_serial
                        || seen.styles != self.styles_serial
                        || !self.same_offsets(seen)
                }))
    }

    /// Samples the scroll timelines in the current layout. True if a sample changed: then an
    /// update of the animations applies it.
    pub(crate) fn sample_scroll_timelines(&mut self) -> bool {
        let requests = self.animations.get_mut().timeline_requests();
        if requests.is_empty() {
            self.scroll_timelines = ScrollTimelines::default();
            return false;
        }
        let Some(samples) = self.measure_scroll_timelines(&requests) else {
            self.scroll_timelines.seen = None;
            self.animations.get_mut().skip_samples();
            return false;
        };
        let seen = Seen {
            layout: self.layout_serial,
            styles: self.styles_serial,
            offsets: SeenOffsets {
                generation: self.dom.generation(),
                viewport: self.view.viewport,
                scroll: self.scroll,
                scrollers: self.scrollers.offsets().clone(),
            },
        };
        let kept = &mut self.scroll_timelines;
        kept.settling = match &kept.seen {
            Some(last) if last.offsets == seen.offsets => {
                kept.settling + u8::from(last.layout != seen.layout && kept.settling < u8::MAX)
            }
            _ => 0,
        };
        kept.seen = Some(seen);
        self.animations.get_mut().set_samples(&samples)
    }

    /// Lays out as a paint needs it: with the animations at the scroll offsets of the frame.
    pub(super) fn update_layout_for_paint(&mut self, fonts: &mut FontContext) {
        self.update_layout(fonts);
        for _ in 0..MAX_PASSES {
            if !self.scroll_samples_outdated() || !self.sample_scroll_timelines() {
                return;
            }
            let animations = self.animations.get_mut();
            let now = animations.time() + animations.origin();
            animations.update(now);
            self.update_layout(fonts);
        }
    }

    /// The samples of `requests`; `None` without a layout.
    fn measure_scroll_timelines(
        &mut self,
        requests: &[TimelineRequest],
    ) -> Option<Vec<(AnimationId, TimelineSample)>> {
        self.fragments.as_ref()?;
        let mut finder = Finder {
            dom: &self.dom,
            styles: self.styles.as_ref()?,
            scrollers: &self.scrollers,
            nearest: NearestScrollers::default(),
            names: HashMap::new(),
            asked: requests
                .iter()
                .filter_map(|r| match &r.timeline {
                    AnimationTimeline::Named(name) => Some(&**name),
                    _ => None,
                })
                .collect(),
            places: HashMap::new(),
            definers: None,
            scopes: HashMap::new(),
        };
        let found: Vec<(AnimationId, Found)> = requests
            .iter()
            .map(|r| {
                let owner = (r.owner.node, r.owner.pseudo);
                (r.id, finder.find(owner, &r.timeline))
            })
            .collect();
        let mut wanted = HashSet::new();
        for (_, found) in &found {
            if let Found::Source(source) = found
                && let Some((subject, _)) = &source.subject
            {
                wanted.insert(*subject);
                wanted.extend(source.scroller.map(|node| (node, None)));
            }
        }
        self.measure_boxes(wanted);
        let samples = found.into_iter().map(|(id, found)| {
            let sample = match found {
                Found::Missing => TimelineSample::Missing,
                Found::Inactive => TimelineSample::Inactive,
                Found::Source(source) => self
                    .sample_source(&source)
                    .unwrap_or(TimelineSample::Inactive),
            };
            (id, sample)
        });
        Some(samples.collect())
    }

    /// Measures the boxes `wanted` in the current layout, if the last measurement has not all.
    fn measure_boxes(&mut self, wanted: HashSet<BoxOwner>) {
        let layout = self.layout_serial;
        let known = self.scroll_timelines.boxes.as_ref();
        if known.is_some_and(|m| m.layout == layout && wanted.is_subset(&m.wanted)) {
            return;
        }
        self.scroll_timelines.boxes = self.fragments.as_ref().map(|tree| MeasuredBoxes {
            layout,
            boxes: tree.unscrolled_boxes(&wanted),
            wanted,
        });
    }

    /// The timeline of `source` at the present scroll offset; `None` if it is inactive.
    fn sample_source(&self, source: &Source) -> Option<TimelineSample> {
        let horizontal = matches!(source.axis, TimelineAxis::Inline | TimelineAxis::X);
        let along = |p: Point| if horizontal { p.x } else { p.y };
        let (max, offset, port) = match source.scroller {
            None => (self.viewport_range()?, self.scroll, self.view.viewport),
            Some(node) => {
                let scroll_box = self.scrollers.get(node)?;
                (scroll_box.max, self.scrollers.offset(node), scroll_box.port)
            }
        };
        let span = match &source.subject {
            None => TimelineSpan::of_scroll(along(max)),
            Some((subject, inset)) => {
                let boxes = &self.scroll_timelines.boxes.as_ref()?.boxes;
                let subject = boxes.get(subject)?;
                let origin = match source.scroller {
                    None => Point::default(),
                    Some(node) => {
                        let scroller = boxes.get(&(node, None))?;
                        scroller.rect.origin()
                            + Point::new(scroller.border.left, scroller.border.top)
                    }
                };
                let element = source.scroller.or(self.dom.document_element())?;
                let style = self.styles.as_ref()?.get(element).map(|s| &**s);
                let [top, right, bottom, left] = scroll_padding(style, port);
                let (size, port, auto) = if horizontal {
                    (subject.rect.width, port.width, [left, right])
                } else {
                    (subject.rect.height, port.height, [top, bottom])
                };
                let used = |i: usize| match &inset[i] {
                    Some(value) => value.resolve(port),
                    None => auto[i],
                };
                let place = SubjectPlace {
                    start: along(subject.rect.origin() - origin),
                    size,
                    sticky: (along(subject.stick.0), along(subject.stick.1)),
                    port,
                    inset: (used(0), used(1)),
                };
                TimelineSpan::of_view(along(max), &place)
            }
        };
        let now = span.progress(along(offset))?;
        Some(TimelineSample::Active { now, span })
    }
}
