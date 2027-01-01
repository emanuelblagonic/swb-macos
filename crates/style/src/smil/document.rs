//! The SMIL animations of one document (ADR 0049): the time containers
//! (one timeline per `<svg>` element), the animation elements, and the
//! animated values that the cascade and layout read.
//!
//! The engine tells [`SmilDocument::note`] about the `svg` and animation
//! elements that the DOM changes inserted or changed; the next
//! [`SmilDocument::refresh`] reads the animation elements of the `svg`
//! subtrees again, starts the timelines of new `svg` elements, and
//! computes the value of every animated attribute at the current time of
//! its timeline. What changed comes back as the elements to restyle (CSS
//! properties and the `transform` attribute) and whether layout must run
//! (geometry attributes such as `r` and `width`).
//!
//! Timelines (SVG 2 §19.1 and SVG Animations 2 §2.2, "the document
//! begin"; measured in Chromium 148, cases `origin-*` and `api-*` of
//! `tools/probes/smil.json`): each `svg` element has one, nested ones too;
//! an animation follows the timeline of its nearest `svg` ancestor. A
//! timeline starts at 0 at the first frame refresh (a rendering update or
//! a paint) after its `svg` element was connected and then runs with the
//! page clock; it goes on when the element is removed.
//! `pauseAnimations()`, `unpauseAnimations()` and `setCurrentTime()` act on
//! it ([`SmilDocument::pause`] and the others).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use swb_dom::{Document, ElementData, NodeId, is_svg_animation_element, local_name, ns};

use super::timing::{Next, Sample, Timing, TimingAttributes};
use super::values::{Function, Num, Sampled, Shape, TransformType, ValueAttributes, ValueKind};
use crate::parse::ParserContext;
use crate::properties::PropertyDeclaration;

/// The most animation elements of one document that run; the rest have no
/// effect (a warning says so once).
pub(crate) const MAX_ANIMATIONS: usize = 100_000;

/// The most timelines of `svg` elements that left the document that are
/// kept; past it the oldest go (their time reads 0 again).
const MAX_DETACHED_TIMELINES: usize = 10_000;

/// The geometry attributes of SVG shapes (SVG 2 §9 and §10); `width` and `height` of an `svg` element map to properties
/// instead.
const GEOMETRY: &[&str] = &[
    "x",
    "y",
    "width",
    "height",
    "r",
    "rx",
    "ry",
    "cx",
    "cy",
    "x1",
    "y1",
    "x2",
    "y2",
    "d",
    "points",
    "fx",
    "fy",
    "fr",
    "offset",
    "gradientTransform",
    "patternTransform",
];

/// The attributes of filter primitives and their functions and lights that take numbers
/// (Filter Effects 1 §9), besides those of [`GEOMETRY`].
const PRIMITIVE: &[&str] = &[
    "amplitude",
    "azimuth",
    "baseFrequency",
    "bias",
    "diffuseConstant",
    "divisor",
    "dx",
    "dy",
    "elevation",
    "exponent",
    "intercept",
    "k1",
    "k2",
    "k3",
    "k4",
    "kernelMatrix",
    "limitingConeAngle",
    "numOctaves",
    "pointsAtX",
    "pointsAtY",
    "pointsAtZ",
    "radius",
    "scale",
    "seed",
    "slope",
    "specularConstant",
    "specularExponent",
    "stdDeviation",
    "surfaceScale",
    "tableValues",
    "values",
    "z",
];

/// The kind of an animation element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Animate,
    Set,
    AnimateTransform,
}

impl Kind {
    /// The kind of an element in the SVG namespace with this local name.
    fn of(e: &ElementData) -> Option<Kind> {
        if e.name.ns != ns!(svg) {
            return None;
        }
        match &**e.local_name() {
            "animate" => Some(Kind::Animate),
            "set" => Some(Kind::Set),
            "animateTransform" => Some(Kind::AnimateTransform),
            _ => None,
        }
    }
}

/// True for an element whose insertion or change the engine reports to
/// [`SmilDocument::note`]: an `svg` element or an animation element
/// (`animateMotion` included, which swb does not run yet).
pub fn is_smil_element(e: &ElementData) -> bool {
    is_svg_animation_element(e) || (e.name.ns == ns!(svg) && *e.local_name() == local_name!("svg"))
}

/// Where the value of an animated attribute goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Channel {
    /// A CSS property (a presentation attribute): the animation level of
    /// the cascade, above author rules and the `style` attribute.
    Property,
    /// The attribute itself, where the presentational hints read it
    /// (`transform`; `width` and `height` of an `svg` element).
    Hint,
    /// A geometry attribute: a declaration as for [`Channel::Property`] if a
    /// property has it (ADR 0213), and the value for layout, which reads the
    /// others (`d`, `points`, `x1`, ...).
    Geometry,
}

/// One animation element, as read.
#[derive(Clone, Debug)]
struct Animation {
    /// The animation element.
    element: NodeId,
    /// The element whose attribute it animates.
    target: NodeId,
    /// The `svg` element whose timeline it follows.
    timeline: NodeId,
    attribute: Box<str>,
    channel: Channel,
    timing: Timing,
    function: Function,
    /// False for an animation element that has no effect now (an invalid
    /// value, no target): it keeps its place, so that a change of its
    /// attributes reads this element alone.
    live: bool,
}

impl Animation {
    /// The placeholder of the animation element `element` that has no
    /// effect.
    fn inert(element: NodeId) -> Animation {
        Animation {
            element,
            target: element,
            timeline: element,
            attribute: Box::from(""),
            channel: Channel::Property,
            timing: Timing::never(),
            function: Function::inert(),
            live: false,
        }
    }
}

/// An animation that has an effect at the time of a computation.
#[derive(Clone, Copy, Debug)]
struct Effect {
    /// The begin of its current interval in µs (its priority).
    begin: f64,
    /// Its index in `SmilDocument::animations` (the tree order).
    index: usize,
    progress: f64,
    /// The number of the repeat, for `accumulate`.
    iteration: f64,
}

/// The time of one `svg` element's timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Timeline {
    /// True once it runs (see the module documentation).
    started: bool,
    /// The time in seconds at the page time `anchor`.
    base: f64,
    /// A page time in ms.
    anchor: f64,
    paused: bool,
}

impl Timeline {
    /// The time in seconds at the page time `now` (ms).
    fn time(&self, now: f64) -> f64 {
        let t = if self.started && !self.paused {
            self.base + (now - self.anchor) / 1000.0
        } else {
            self.base
        };
        if t.is_finite() { t.max(0.0) } else { 0.0 }
    }
}

/// The animated values of one element.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ElementValues {
    /// The animated CSS properties: name and value text, by name.
    properties: Vec<(Box<str>, String)>,
    /// The animated attributes that are not properties: name and value
    /// text, by name.
    attributes: Vec<(Box<str>, String)>,
    /// The declarations of `properties` (the parse of the texts).
    declarations: Vec<PropertyDeclaration>,
}

impl ElementValues {
    /// The declarations of the animated properties, for the animation
    /// level of the cascade.
    pub(crate) fn declarations(&self) -> &[PropertyDeclaration] {
        &self.declarations
    }

    /// The animated value of the attribute `name`, if it is animated and
    /// not a presentation attribute.
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(n, _)| &**n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// What a refresh changed.
#[derive(Debug, Default, PartialEq)]
pub struct SmilChanges {
    /// The elements whose animated properties or hint attributes changed:
    /// they need a restyle.
    pub restyle: Vec<NodeId>,
    /// True if an animated geometry attribute changed: layout must run.
    pub relayout: bool,
}

/// The SMIL animations of one document.
#[derive(Debug, Default)]
pub struct SmilDocument {
    /// The outermost `svg` elements whose subtrees can hold animation
    /// elements.
    roots: BTreeSet<NodeId>,
    /// True if the animation elements must be read again.
    rebuild: bool,
    timelines: HashMap<NodeId, Timeline>,
    /// The timelines that wait for their `svg` element to be connected.
    pending: Vec<NodeId>,
    /// The animation elements, in tree order (those with an effect have
    /// `live` set).
    animations: Vec<Animation>,
    /// The place of each animation element in `animations`.
    index: HashMap<NodeId, usize>,
    /// The number of live animations.
    live: usize,
    /// The animation elements whose attributes changed since the last
    /// reading: they are read alone unless `structural`.
    changed: HashSet<NodeId>,
    /// True if elements came or went since the last reading: all animation
    /// elements are read again.
    structural: bool,
    /// True if the values must be computed again although the time did not
    /// move (a rebuild, a seek, a pause).
    dirty: bool,
    /// The page time of the last computation of the values.
    computed_at: Option<f64>,
    values: HashMap<NodeId, Arc<ElementValues>>,
    /// True if a running animation changes its value all the time, and the
    /// timeline time of the next change otherwise, as of the last refresh.
    next: Option<NextRefresh>,
    /// True once the animation limit was reported.
    warned: bool,
    /// True after `setCurrentTime()`: the next refresh reads the animation
    /// elements also when it is not at a frame.
    seeked: bool,
    /// True if a connected `svg` element waits for the start of its
    /// timeline at the next frame.
    starts_due: bool,
    /// True if SVG content went since the last reading of the animation
    /// elements: a script's read drops the animations that left.
    removed: bool,
}

/// When the values change next, as of the last refresh.
#[derive(Clone, Copy, Debug, PartialEq)]
enum NextRefresh {
    /// At every frame.
    Frames,
    /// At this page time (ms).
    At(f64),
}

impl SmilDocument {
    /// Notes an inserted or changed element `node` of `dom` that
    /// [`is_smil_element`] accepts, or an animation element whose
    /// attributes changed: the next refresh reads the animation elements of
    /// its outermost `svg` ancestor again, and a new `svg` element gets a
    /// timeline.
    pub fn note(&mut self, dom: &Document, node: NodeId) {
        let mut outermost = None;
        for n in std::iter::once(node).chain(dom.ancestors(node)) {
            if is_svg(dom, n) {
                outermost = Some(n);
            }
        }
        if is_svg(dom, node) {
            // A timeline that ran keeps its time when its `svg` element
            // comes back (measured: `mutation-remove-svg-and-reinsert`); one
            // that never ran waits in `pending`.
            let started = self.timeline_of(node).started;
            self.starts_due |= !started && dom.is_connected(node);
            self.structural = true;
        } else if !self.structural {
            // An animation element: a change of its attributes reads it
            // alone (a new element is not in `index`: all are read).
            self.changed.insert(node);
        }
        if let Some(root) = outermost {
            self.roots.insert(root);
            self.rebuild = true;
        }
    }

    /// Forgets the nodes that left the arena `dom`.
    pub fn drop_gone(&mut self, dom: &Document) {
        self.roots.retain(|node| dom.has(*node));
        self.timelines.retain(|node, _| dom.has(*node));
        self.pending.retain(|node| dom.has(*node));
        self.changed.retain(|node| dom.has(*node));
        self.values.retain(|node, _| dom.has(*node));
    }

    /// Notes that SVG content was removed or that an `id` changed: the next
    /// refresh reads the animation elements again.
    pub fn note_removed(&mut self) {
        if !self.animations.is_empty() || !self.roots.is_empty() {
            self.rebuild = true;
            self.structural = true;
            self.removed = true;
        }
    }

    /// The timeline of the `svg` element `svg`, made (not started) if it has
    /// none.
    fn timeline_of(&mut self, svg: NodeId) -> &mut Timeline {
        self.timelines.entry(svg).or_insert_with(|| {
            self.pending.push(svg);
            Timeline::default()
        })
    }

    /// True if a refresh has work besides the time: a rebuild, a new
    /// timeline or new values. The engine asks for a rendering update then,
    /// so that the timelines start at it.
    pub fn needs_refresh(&self) -> bool {
        self.rebuild || self.dirty || self.starts_due
    }

    /// True if the document has animation elements that run.
    #[cfg(test)]
    pub fn has_animations(&self) -> bool {
        self.live > 0
    }

    /// True if the document has no SMIL work at all: no animation
    /// elements, no values, nothing to read.
    pub fn is_idle(&self) -> bool {
        self.animations.is_empty()
            && self.values.is_empty()
            && self.roots.is_empty()
            && !self.needs_refresh()
    }

    /// Brings the values up to the page time `now` (ms): reads the
    /// animation elements again after changes, starts the timelines of
    /// connected `svg` elements, computes the values. `shown` tells if an
    /// `svg` element is rendered (for [`SmilDocument::next_time`]).
    ///
    /// `frame` is true at a rendering update and for a paint, false for the
    /// read of a script: then new animation elements and new timelines wait
    /// for the next frame (or a `setCurrentTime()`), and removed ones lose
    /// their effect at once (measured in Chromium 148: right after an
    /// `innerHTML` the computed style has the base value, cases
    /// `origin-negative-begin-at-creation` and
    /// `mutation-remove-and-reinsert-animate`).
    pub fn refresh(
        &mut self,
        dom: &Document,
        now: f64,
        shown: &dyn Fn(NodeId) -> bool,
        frame: bool,
    ) -> SmilChanges {
        if self.rebuild && (frame || self.seeked) {
            self.rebuild = false;
            self.removed = false;
            if self.structural || !self.read_changed(dom) {
                self.read_animations(dom);
            }
            self.structural = false;
            self.changed.clear();
            self.dirty = true;
        } else if self.removed {
            self.removed = false;
            let before = self.live;
            let connected = |n: NodeId| dom.get(n).is_some() && dom.is_connected(n);
            self.animations
                .retain(|a| connected(a.element) && (!a.live || connected(a.target)));
            self.reindex();
            self.dirty |= self.live != before;
        }
        self.seeked = false;
        if frame && self.starts_due {
            self.starts_due = false;
            self.dirty |= self.start_timelines(dom, now);
        }
        if self.live == 0 && self.values.is_empty() {
            self.computed_at = Some(now);
            self.next = None;
            self.dirty = false;
            return SmilChanges::default();
        }
        if !self.dirty && self.computed_at == Some(now) {
            return SmilChanges::default();
        }
        self.dirty = false;
        self.computed_at = Some(now);
        let values = self.compute(dom, now);
        self.next = self.next_refresh(now, shown);
        self.replace_values(dom, values)
    }

    /// The page time (ms) of the next rendering update that the animations
    /// need: with painted frames (`frames`) the frame after the last
    /// refresh while an animation of a rendered `svg` runs, else the next
    /// begin or end; without, only work that a refresh must do (values are
    /// computed when styles are read). The page puts the time on its frame
    /// grid, at least one frame after the last update.
    pub fn next_time(&self, frames: bool) -> Option<f64> {
        let last = self.computed_at.unwrap_or(0.0);
        if self.needs_refresh() {
            return Some(last);
        }
        if !frames {
            return None;
        }
        match self.next? {
            NextRefresh::Frames => Some(last),
            NextRefresh::At(t) => Some(t),
        }
    }

    /// The animated values of `node`, if it has any.
    pub fn values(&self, node: NodeId) -> Option<&Arc<ElementValues>> {
        self.values.get(&node)
    }

    /// The animated value of the attribute `name` of `node` that is not a
    /// CSS property (`transform`, the geometry attributes).
    pub fn attribute(&self, node: NodeId, name: &str) -> Option<&str> {
        self.values.get(&node)?.attribute(name)
    }

    // ----- The time control of `SVGSVGElement` -----

    /// `getCurrentTime()` of `svg` at the page time `now`: in seconds, as a
    /// 32-bit float (measured: `setCurrentTime(0.001)` reads
    /// 0.0010000000474974513).
    pub fn current_time(&mut self, svg: NodeId, now: f64) -> f32 {
        // `as` rounds to the nearest float and saturates.
        self.timeline_of(svg).time(now) as f32
    }

    /// `animationsPaused()` of `svg`.
    pub fn paused(&mut self, svg: NodeId) -> bool {
        self.timeline_of(svg).paused
    }

    /// `pauseAnimations()` of `svg` at the page time `now`.
    pub fn pause(&mut self, svg: NodeId, now: f64) {
        let timeline = self.timeline_of(svg);
        if !timeline.paused {
            timeline.base = timeline.time(now);
            timeline.anchor = now;
            timeline.paused = true;
        }
        self.dirty = true;
    }

    /// `unpauseAnimations()` of `svg` at the page time `now`.
    pub fn unpause(&mut self, svg: NodeId, now: f64) {
        let timeline = self.timeline_of(svg);
        if timeline.paused {
            timeline.anchor = now;
            timeline.paused = false;
        }
        self.dirty = true;
    }

    /// `setCurrentTime(seconds)` of `svg` at the page time `now`: a
    /// negative time is 0 (measured); the bindings reject values that are
    /// not finite.
    pub fn set_current_time(&mut self, svg: NodeId, seconds: f32, now: f64) {
        let timeline = self.timeline_of(svg);
        let seconds = f64::from(seconds);
        timeline.base = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        timeline.anchor = now;
        self.dirty = true;
        self.seeked = true;
    }

    // ----- Reading the animation elements -----

    /// Reads the animation elements of the connected roots in tree order;
    /// roots without any are forgotten (a later insertion notes them
    /// again).
    fn read_animations(&mut self, dom: &Document) {
        let mut animations = Vec::new();
        let roots = std::mem::take(&mut self.roots);
        let context = ParserContext::author(None, false);
        for root in roots {
            if dom.get(root).is_none() || !dom.is_connected(root) {
                continue;
            }
            let before = animations.len();
            for node in dom.descendants(root) {
                let Some(e) = dom.element(node) else {
                    continue;
                };
                if e.name.ns != ns!(svg) {
                    continue;
                }
                if *e.local_name() == local_name!("svg") {
                    self.starts_due |= !self.timeline_of(node).started;
                } else if let Some(kind) = Kind::of(e) {
                    if animations.len() >= MAX_ANIMATIONS {
                        self.warn_limit();
                        continue;
                    }
                    animations.push(read_slot(dom, node, e, kind, &context));
                }
            }
            if animations.len() > before {
                self.roots.insert(root);
            }
        }
        self.animations = animations;
        self.reindex();
        self.forget_detached_timelines(dom);
    }

    /// Reads the animation elements that changed, each alone, into their
    /// places. False if one is not in `animations` (it is new, or of a kind
    /// that swb does not run): then all are read.
    fn read_changed(&mut self, dom: &Document) -> bool {
        let nodes: Vec<NodeId> = self.changed.iter().copied().collect();
        if nodes.iter().any(|n| !self.index.contains_key(n)) {
            return false;
        }
        let context = ParserContext::author(None, false);
        for node in nodes {
            let Some(&place) = self.index.get(&node) else {
                continue;
            };
            let Some(e) = dom.element(node) else { continue };
            let Some(kind) = Kind::of(e) else { continue };
            if let Some(slot) = self.animations.get_mut(place) {
                *slot = read_slot(dom, node, e, kind, &context);
            }
        }
        self.live = self.animations.iter().filter(|a| a.live).count();
        true
    }

    /// Rebuilds `index` and `live` from `animations`.
    fn reindex(&mut self) {
        self.index = self
            .animations
            .iter()
            .enumerate()
            .map(|(i, a)| (a.element, i))
            .collect();
        self.live = self.animations.iter().filter(|a| a.live).count();
    }

    fn warn_limit(&mut self) {
        if !self.warned {
            self.warned = true;
            log::warn!(
                "SMIL: more than {MAX_ANIMATIONS} animation elements in the document; the rest \
                 have no effect"
            );
        }
    }

    /// Starts the waiting timelines whose `svg` element is connected.
    /// True if one started.
    fn start_timelines(&mut self, dom: &Document, now: f64) -> bool {
        let timelines = &mut self.timelines;
        let mut started = false;
        self.pending.retain(|&svg| {
            let connected = dom.get(svg).is_some() && dom.is_connected(svg);
            if connected && let Some(t) = timelines.get_mut(&svg) {
                t.started = true;
                t.anchor = now;
                started = true;
            }
            !connected
        });
        started
    }

    /// Keeps about [`MAX_DETACHED_TIMELINES`] timelines of `svg` elements
    /// that are not connected (a script that replaces its SVG in every
    /// frame leaves one behind each time), dropping the lowest node ids
    /// (the oldest elements) first.
    fn forget_detached_timelines(&mut self, dom: &Document) {
        // The scan runs only when the timelines have doubled past the limit,
        // so its cost spreads over the timelines that it drops.
        if self.timelines.len() <= 2 * MAX_DETACHED_TIMELINES {
            return;
        }
        let mut detached: Vec<NodeId> = self
            .timelines
            .keys()
            .copied()
            .filter(|&n| dom.get(n).is_none() || !dom.is_connected(n))
            .collect();
        if detached.len() <= MAX_DETACHED_TIMELINES {
            return;
        }
        detached.sort_unstable();
        let excess = detached.len() - MAX_DETACHED_TIMELINES;
        let gone: HashSet<NodeId> = detached.into_iter().take(excess).collect();
        self.timelines.retain(|n, _| !gone.contains(n));
        self.pending.retain(|n| !gone.contains(n));
    }

    // ----- Values -----

    /// The values of all animations at the page time `now`, by element.
    /// Among the animations of one attribute the one whose current
    /// interval began last wins, then the later one in tree order (SMIL
    /// 3.0 §3.3.6, the animation sandwich; measured:
    /// `fill-freeze-two-animations`).
    fn compute(
        &self,
        dom: &Document,
        now: f64,
    ) -> HashMap<NodeId, Vec<(Box<str>, Channel, String)>> {
        let mut effects: HashMap<(NodeId, &str), Vec<Effect>> = HashMap::new();
        for (index, a) in self.animations.iter().enumerate().filter(|(_, a)| a.live) {
            let Some(timeline) = self.timelines.get(&a.timeline) else {
                continue;
            };
            let Sample::Effect {
                progress,
                iteration,
                begin,
                ..
            } = a.timing.sample(timeline.time(now))
            else {
                continue;
            };
            effects
                .entry((a.target, &*a.attribute))
                .or_default()
                .push(Effect {
                    begin,
                    index,
                    progress,
                    iteration,
                });
        }
        let mut out: HashMap<NodeId, Vec<(Box<str>, Channel, String)>> = HashMap::new();
        for ((node, name), mut list) in effects {
            list.sort_by(|a, b| a.begin.total_cmp(&b.begin).then(a.index.cmp(&b.index)));
            let Some(value) = self.sandwich(dom, &list) else {
                continue;
            };
            let Some(first) = list.first().and_then(|e| self.animations.get(e.index)) else {
                continue;
            };
            out.entry(node)
                .or_default()
                .push((Box::from(name), first.channel, value));
        }
        out
    }

    /// The value of the animation sandwich of one attribute (SMIL 3.0
    /// §3.3.6): the effects in priority order, lowest first. The value
    /// starts at the last animation that replaces (the ones under it do not
    /// matter); each additive animation after it adds to the value under
    /// it, and one with nothing under it adds to the attribute's own value.
    fn sandwich(&self, dom: &Document, list: &[Effect]) -> Option<String> {
        let replaces = |e: &Effect| {
            self.animations
                .get(e.index)
                .is_some_and(|a| !a.function.is_additive())
        };
        let start = list.iter().rposition(replaces).unwrap_or(0);
        let mut value: Option<Sampled> = None;
        for (k, e) in list.iter().enumerate().skip(start) {
            let a = self.animations.get(e.index)?;
            let sampled = a.function.sample(e.progress, e.iteration);
            value = Some(if a.function.is_additive() {
                let under = match value.take() {
                    Some(under) => Some(under),
                    None if k == start => underlying_value(dom, a),
                    None => None,
                };
                under
                    .and_then(|under| under.sum(&sampled))
                    .unwrap_or(sampled)
            } else {
                sampled
            });
        }
        value.map(|v| v.text())
    }

    /// When the values change next after a computation at `now`.
    fn next_refresh(&self, now: f64, shown: &dyn Fn(NodeId) -> bool) -> Option<NextRefresh> {
        let mut at: Option<f64> = None;
        for a in self.animations.iter().filter(|a| a.live) {
            let Some(timeline) = self.timelines.get(&a.timeline) else {
                continue;
            };
            if !timeline.started || timeline.paused || !shown(a.timeline) {
                continue;
            }
            let t = timeline.time(now);
            match a.timing.next(t) {
                Next::Never => {}
                Next::Continuous => return Some(NextRefresh::Frames),
                Next::At(time) => {
                    let page = now + (time - t) * 1000.0;
                    if page.is_finite() {
                        at = Some(at.map_or(page, |m| m.min(page)));
                    }
                }
            }
        }
        at.map(NextRefresh::At)
    }

    /// Stores `computed` as the values and returns what changed.
    fn replace_values(
        &mut self,
        dom: &Document,
        computed: HashMap<NodeId, Vec<(Box<str>, Channel, String)>>,
    ) -> SmilChanges {
        let mut changes = SmilChanges::default();
        let mut restyle = BTreeSet::new();
        let mut next: HashMap<NodeId, Arc<ElementValues>> = HashMap::new();
        for (node, mut entries) in computed {
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let old = self.values.get(&node);
            let name = dom.element(node).map_or("", |e| &**e.local_name());
            let values = element_values(name, &entries, old.map(Arc::as_ref));
            note_change(
                node,
                old.map(Arc::as_ref),
                Some(&values),
                &mut changes,
                &mut restyle,
            );
            next.insert(node, Arc::new(values));
        }
        for (node, old) in &self.values {
            if !next.contains_key(node) {
                note_change(*node, Some(old), None, &mut changes, &mut restyle);
            }
        }
        self.values = next;
        changes.restyle = restyle
            .into_iter()
            .filter(|&n| dom.get(n).is_some() && dom.is_connected(n))
            .collect();
        changes
    }
}

/// The values of the element `element` from its sorted entries; the
/// declarations are taken from `old` if nothing changed.
fn element_values(
    element: &str,
    entries: &[(Box<str>, Channel, String)],
    old: Option<&ElementValues>,
) -> ElementValues {
    let properties: Vec<(Box<str>, String)> = entries
        .iter()
        .filter(|e| e.1 == Channel::Property)
        .map(|e| (e.0.clone(), e.2.clone()))
        .collect();
    let attributes: Vec<(Box<str>, String)> = entries
        .iter()
        .filter(|e| e.1 != Channel::Property)
        .map(|e| (e.0.clone(), e.2.clone()))
        .collect();
    let declarations = match old {
        Some(old) if old.properties == properties && old.attributes == attributes => {
            old.declarations.clone()
        }
        _ => {
            let context = ParserContext::author(None, false);
            let mut out = Vec::new();
            for (name, value) in &properties {
                if let Some(decls) =
                    crate::svg_attributes::presentation_declarations(name, value, &context)
                {
                    out.extend(decls);
                }
            }
            // The size of an `svg` element is a hint (`Channel::Hint`).
            if element != "svg" {
                out.extend(attributes.iter().filter_map(|(name, value)| {
                    crate::svg_attributes::animated_geometry(element, name, value)
                }));
            }
            out
        }
    };
    ElementValues {
        properties,
        attributes,
        declarations,
    }
}

/// Adds the change of `node` from `old` to `new` to `changes`.
fn note_change(
    node: NodeId,
    old: Option<&ElementValues>,
    new: Option<&ElementValues>,
    changes: &mut SmilChanges,
    restyle: &mut BTreeSet<NodeId>,
) {
    let empty = ElementValues::default();
    let (old, new) = (old.unwrap_or(&empty), new.unwrap_or(&empty));
    let hints = |v: &ElementValues| -> Vec<(Box<str>, String)> {
        v.attributes
            .iter()
            .filter(|(n, _)| !is_geometry_name(n) || is_svg_size(n))
            .cloned()
            .collect()
    };
    let geometry = |v: &ElementValues| -> Vec<(Box<str>, String)> {
        v.attributes
            .iter()
            .filter(|(n, _)| is_geometry_name(n))
            .cloned()
            .collect()
    };
    if old.properties != new.properties || hints(old) != hints(new) {
        restyle.insert(node);
    }
    if geometry(old) != geometry(new) {
        changes.relayout = true;
        // The hints of an `svg` element's size are geometry for layout
        // and properties for the cascade.
        restyle.insert(node);
    }
}

fn is_geometry_name(name: &str) -> bool {
    GEOMETRY.contains(&name) || PRIMITIVE.contains(&name)
}

fn is_svg_size(name: &str) -> bool {
    name == "width" || name == "height"
}

/// True if `node` is an `svg` element.
fn is_svg(dom: &Document, node: NodeId) -> bool {
    dom.element(node)
        .is_some_and(|e| e.name.ns == ns!(svg) && *e.local_name() == local_name!("svg"))
}

/// The animation `node` (`e`) as [`read_animation`] reads it, or the
/// placeholder of an animation element that has no effect.
fn read_slot(
    dom: &Document,
    node: NodeId,
    e: &ElementData,
    kind: Kind,
    context: &ParserContext,
) -> Animation {
    read_animation(dom, node, e, kind, context).unwrap_or_else(|| Animation::inert(node))
}

/// Reads the animation element `node` (`e`) of kind `kind`; `None` if it
/// has no effect (no target, no timeline, an attribute that swb does not
/// animate, no values, no interval).
fn read_animation(
    dom: &Document,
    node: NodeId,
    e: &ElementData,
    kind: Kind,
    context: &ParserContext,
) -> Option<Animation> {
    // Conditional processing attributes make an animation element have no
    // effect, whatever their value (measured: `systemlanguage-*`,
    // `requiredextensions-*`; `requiredFeatures` does not).
    if e.attr("systemLanguage").is_some() || e.attr("requiredExtensions").is_some() {
        return None;
    }
    let target = target_of(dom, node, e)?;
    let target_data = dom.element(target)?;
    // A target that fails `requiredExtensions` is not animated (measured:
    // `requiredextensions-on-target`).
    if target_data.attr("requiredExtensions").is_some() {
        return None;
    }
    let timeline = dom.ancestors(node).find(|&n| is_svg(dom, n))?;
    let attribute = e
        .attr("attributeName")?
        .trim_matches(swb_dom::is_html_whitespace);
    let channel = channel_of(target_data, attribute, kind)?;
    let timing = Timing::new(&TimingAttributes {
        begin: e.attr("begin"),
        end: e.attr("end"),
        dur: e.attr("dur"),
        repeat_count: e.attr("repeatCount"),
        repeat_dur: e.attr("repeatDur"),
        fill: e.attr("fill"),
        restart: e.attr("restart"),
    });
    if timing.is_never() {
        return None;
    }
    let function = function_of(dom, e, kind, target, attribute, channel, context)?;
    Some(Animation {
        element: node,
        target,
        timeline,
        attribute: Box::from(attribute),
        channel,
        timing,
        function,
        live: true,
    })
}

/// The properties that inherit (SVG 2 §6.4 and CSS), among those that
/// SMIL animates.
const INHERITED: &[&str] = &[
    "baseline-shift",
    "color",
    "cursor",
    "fill",
    "fill-opacity",
    "fill-rule",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "visibility",
];

/// The initial value of the properties that SMIL animates with numbers or
/// colors, for the value under an animation when nothing sets it.
fn initial_value(attribute: &str) -> Option<&'static str> {
    Some(match attribute {
        "opacity" | "fill-opacity" | "stroke-opacity" | "stroke-width" | "stop-opacity"
        | "flood-opacity" => "1",
        "stroke-miterlimit" => "4",
        "stroke-dashoffset" | "baseline-shift" => "0",
        "fill" | "stop-color" | "flood-color" => "black",
        "lighting-color" => "white",
        _ => return None,
    })
}

/// The value of the property `name` in the `style` attribute of `e`.
fn inline_style_value(e: &ElementData, name: &str) -> Option<String> {
    let style = e.attr("style")?;
    style.split(';').find_map(|declaration| {
        let (n, v) = declaration.split_once(':')?;
        n.trim().eq_ignore_ascii_case(name).then(|| {
            let v = v.trim();
            v.strip_suffix("!important").unwrap_or(v).trim().to_owned()
        })
    })
}

/// The value of the attribute that the additive animation `a` animates, as
/// the type of its values.
fn underlying_value(dom: &Document, a: &Animation) -> Option<Sampled> {
    let text = underlying_text(dom, a.target, &a.attribute, a.channel);
    a.function
        .base_of(text.as_deref(), &crate::svg_attributes::transform_matrix)
}

/// The value under an animation of `attribute` of `node`, as text: for a
/// property the `style` attribute, the attribute, the same of the
/// ancestors if the property inherits, then the initial value; for another
/// attribute the attribute. It is an approximation of the cascaded value
/// that Chromium uses (author style rules are not read: the backlog of
/// M17); measured in `to-underlying-*` of `tools/probes/smil-3b.json`.
fn underlying_text(
    dom: &Document,
    node: NodeId,
    attribute: &str,
    channel: Channel,
) -> Option<String> {
    let own = |n: NodeId| -> Option<String> {
        let e = dom.element(n)?;
        if channel == Channel::Property
            && let Some(v) = inline_style_value(e, attribute)
        {
            return Some(v);
        }
        e.attr(attribute).map(str::to_owned)
    };
    if let Some(v) = own(node) {
        return Some(v);
    }
    if channel != Channel::Property {
        return None;
    }
    if INHERITED.contains(&attribute) {
        for ancestor in dom.ancestors(node) {
            if let Some(v) = own(ancestor) {
                return Some(v);
            }
        }
    }
    initial_value(attribute).map(str::to_owned)
}

/// The kind of value that the animated `attribute` takes.
fn shape_of(attribute: &str) -> Shape {
    match attribute {
        "fill" | "stroke" | "color" | "stop-color" | "flood-color" | "lighting-color" => {
            Shape::Color
        }
        "stroke-dasharray" | "points" | "baseFrequency" | "kernelMatrix" | "radius"
        | "stdDeviation" | "tableValues" | "values" => Shape::NumberList,
        "d" => Shape::Path,
        _ => Shape::Scalar,
    }
}

/// The animation function of the animation element `e`; `None` if it has
/// no effect. A target whose paint is `none` is black while a color
/// animation with a `none` value runs (measured:
/// `type-color-fill-none-to-color`, `color-stroke-none-to-color`).
fn function_of(
    dom: &Document,
    e: &ElementData,
    kind: Kind,
    target: NodeId,
    attribute: &str,
    channel: Channel,
    context: &ParserContext,
) -> Option<Function> {
    let attrs = ValueAttributes {
        from: e.attr("from"),
        to: e.attr("to"),
        by: e.attr("by"),
        values: e.attr("values"),
        key_times: e.attr("keyTimes"),
        calc_mode: e.attr("calcMode"),
        additive: e.attr("additive"),
        accumulate: e.attr("accumulate"),
    };
    // A number property takes plain numbers only (measured: `opacity`
    // from `100%` to `20%` has no effect, `type-number-opacity-percent`).
    let number_property = matches!(
        attribute,
        "opacity"
            | "fill-opacity"
            | "stroke-opacity"
            | "stroke-miterlimit"
            | "stop-opacity"
            | "flood-opacity"
    );
    let property_valid = |v: &str| {
        crate::svg_attributes::presentation_declarations(attribute, v, context).is_some()
            && !(number_property && Num::parse(v).is_none_or(|n| !n.unit.is_empty()))
    };
    // Lists and paths have their own parse in the function.
    let any_text = |_: &str| true;
    let length_valid = |v: &str| Num::parse(v).is_some();
    let valid: &dyn Fn(&str) -> bool = match (channel, shape_of(attribute)) {
        (Channel::Property, _) => &property_valid,
        (_, Shape::NumberList | Shape::Path) => &any_text,
        _ => &length_valid,
    };
    let shape = shape_of(attribute);
    let underlying = underlying_text(dom, target, attribute, channel);
    let value_kind = match kind {
        Kind::Set => ValueKind::Set { valid, shape },
        Kind::AnimateTransform => ValueKind::Transform(TransformType::parse(e.attr("type"))?),
        Kind::Animate => ValueKind::Animate {
            valid,
            underlying: underlying.as_deref(),
            shape,
        },
    };
    let function = Function::new(&attrs, value_kind);
    if function.is_none()
        && kind == Kind::Animate
        && shape == Shape::Color
        && underlying.as_deref().map(str::trim) == Some("none")
        && [attrs.from, attrs.to, attrs.values]
            .iter()
            .flatten()
            .any(|v| v.split(';').any(|s| s.trim() == "none"))
    {
        let black = ValueAttributes {
            to: Some("black"),
            ..ValueAttributes::default()
        };
        return Function::new(
            &black,
            ValueKind::Set {
                valid: &property_valid,
                shape,
            },
        );
    }
    function
}

/// The target of the animation element `node`: the element that `href`
/// (or `xlink:href`) names with `#id` in the same tree, else the parent
/// element. Only SVG elements are targets.
fn target_of(dom: &Document, node: NodeId, e: &ElementData) -> Option<NodeId> {
    let target = match e.svg_href() {
        Some(href) => {
            let id = href
                .trim_matches(swb_dom::is_html_whitespace)
                .strip_prefix('#')?;
            dom.get_element_by_id(dom.root(node), id)?
        }
        None => dom.parent_element(node)?,
    };
    dom.element(target)
        .is_some_and(|t| t.name.ns == ns!(svg))
        .then_some(target)
}

/// Where the animated `attribute` of `target` goes; `None` for an
/// attribute that swb does not animate (ADR 0049 section 4).
fn channel_of(target: &ElementData, attribute: &str, kind: Kind) -> Option<Channel> {
    let is_svg_element = *target.local_name() == local_name!("svg");
    match kind {
        Kind::AnimateTransform => match (attribute, &**target.local_name()) {
            ("transform", _) => Some(Channel::Hint),
            ("gradientTransform", "linearGradient" | "radialGradient")
            | ("patternTransform", "pattern") => Some(Channel::Geometry),
            _ => None,
        },
        Kind::Animate | Kind::Set => {
            if crate::svg_attributes::is_presentation_attribute(attribute) {
                Some(Channel::Property)
            } else if is_svg_element && is_svg_size(attribute) {
                Some(Channel::Hint)
            } else if is_geometry_name(attribute) && !is_svg_element {
                let name = &**target.local_name();
                let applies = match attribute {
                    "d" => name == "path",
                    "points" => matches!(name, "polygon" | "polyline"),
                    "fx" | "fy" | "fr" => name == "radialGradient",
                    "offset" => name == "stop" || name.starts_with("feFunc"),
                    _ if PRIMITIVE.contains(&attribute) => name.starts_with("fe"),
                    "gradientTransform" | "patternTransform" => false,
                    _ => true,
                };
                applies.then_some(Channel::Geometry)
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests;
