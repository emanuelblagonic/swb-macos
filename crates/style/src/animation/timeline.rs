//! Scroll-driven animations (ADR 0210): the timelines that follow a scroll offset instead of the
//! clock. This module holds their values (`scroll()`, `view()`, names, axes, insets, ranges) and
//! the arithmetic from a scroll offset to a progress; the engine finds the scroll container and
//! the subject of each timeline in the layout and gives the numbers ([`TimelineSpan`]).
//!
//! A time of such a timeline is a percentage: 0 at its start and 100 at its end. The records keep
//! it in the field that has milliseconds for the document's timeline ([`Timing::for_progress`]).
//!
//! <https://drafts.csswg.org/scroll-animations-1/>,
//! <https://drafts.csswg.org/web-animations-2/#time-value-section>. The numbers were measured in
//! Chrome 159.

use std::sync::Arc;

use super::timing::Timing;
use crate::values::LengthPercentage;

pub(crate) mod values;

/// The axis of a timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimelineAxis {
    /// `block`.
    #[default]
    Block,
    /// `inline`.
    Inline,
    /// `x`.
    X,
    /// `y`.
    Y,
}

impl TimelineAxis {
    /// The keyword.
    pub fn as_str(self) -> &'static str {
        match self {
            TimelineAxis::Block => "block",
            TimelineAxis::Inline => "inline",
            TimelineAxis::X => "x",
            TimelineAxis::Y => "y",
        }
    }

    /// True for the horizontal axis, in a horizontal writing mode or a vertical one.
    pub fn is_horizontal(self, vertical_writing: bool) -> bool {
        match self {
            TimelineAxis::Block => vertical_writing,
            TimelineAxis::Inline => !vertical_writing,
            TimelineAxis::X => true,
            TimelineAxis::Y => false,
        }
    }
}

/// The scroll container of `scroll()`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimelineScroller {
    /// `nearest`: the nearest ancestor that scrolls.
    #[default]
    Nearest,
    /// `root`: the viewport.
    Root,
    /// `self`: the element itself.
    Own,
}

impl TimelineScroller {
    /// The keyword.
    pub fn as_str(self) -> &'static str {
        match self {
            TimelineScroller::Nearest => "nearest",
            TimelineScroller::Root => "root",
            TimelineScroller::Own => "self",
        }
    }
}

/// The insets of a view timeline (`view-timeline-inset`): the start and the end; `None` is
/// `auto`, the scroll padding of the container.
pub type TimelineInset = [Option<LengthPercentage>; 2];

/// One item of `animation-timeline`: the computed one, or with `L` the specified one.
#[derive(Clone, Debug, PartialEq)]
pub enum AnimationTimeline<L = LengthPercentage> {
    /// `auto`: the timeline of the document.
    Auto,
    /// `none`: no timeline, so no progress.
    None,
    /// A name of `scroll-timeline-name` or `view-timeline-name`.
    Named(Arc<str>),
    /// `scroll()`.
    Scroll(TimelineScroller, TimelineAxis),
    /// `view()`: the element itself is the subject.
    View(TimelineAxis, [Option<L>; 2]),
}

impl<L> AnimationTimeline<L> {
    /// This item with `f` applied to the lengths.
    pub(crate) fn map<M>(&self, f: impl Fn(&L) -> M) -> AnimationTimeline<M> {
        match self {
            AnimationTimeline::Auto => AnimationTimeline::Auto,
            AnimationTimeline::None => AnimationTimeline::None,
            AnimationTimeline::Named(name) => AnimationTimeline::Named(Arc::clone(name)),
            AnimationTimeline::Scroll(scroller, axis) => {
                AnimationTimeline::Scroll(*scroller, *axis)
            }
            AnimationTimeline::View(axis, inset) => {
                AnimationTimeline::View(*axis, inset.each_ref().map(|v| v.as_ref().map(&f)))
            }
        }
    }
}

pub use swb_css::TimelineRange as RangeName;

/// One end of an `animation-range`, computed or with `L` specified: `normal` has neither a name
/// nor an offset, and a name without an offset stands for the start or the end of its range.
#[derive(Clone, Debug, PartialEq)]
pub struct RangeBound<L = LengthPercentage> {
    /// The range that the offset counts in; `None`: the whole timeline.
    pub name: Option<RangeName>,
    /// The offset from the start of the range.
    pub offset: Option<L>,
}

impl<L> RangeBound<L> {
    /// `normal`.
    pub const fn normal() -> Self {
        RangeBound {
            name: None,
            offset: None,
        }
    }

    /// This bound with `f` applied to the offset.
    pub(crate) fn map<M>(&self, f: impl Fn(&L) -> M) -> RangeBound<M> {
        RangeBound {
            name: self.name,
            offset: self.offset.as_ref().map(f),
        }
    }
}

/// The scroll positions of a view timeline's subject.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ViewPositions {
    /// Where the subject's start and end edges cross the end edge of the scrollport.
    entry: (f64, f64),
    /// Where they cross its start edge.
    exit: (f64, f64),
}

/// What a timeline measures, as scroll positions in px: the engine makes it from the layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimelineSpan {
    /// The largest scroll offset.
    max: f64,
    view: Option<ViewPositions>,
}

/// The place of a view timeline's subject on the axis of the timeline, in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SubjectPlace {
    /// The start edge of its border box in the scrolled content, where layout put it.
    pub start: f32,
    /// The size of its border box.
    pub size: f32,
    /// How far sticky positioning can move it, backwards (not positive) and forwards.
    pub sticky: (f32, f32),
    /// The size of the scrollport.
    pub port: f32,
    /// The used insets of the scrollport at its start and its end.
    pub inset: (f32, f32),
}

impl TimelineSpan {
    /// The span of a scroll timeline.
    pub fn of_scroll(max: f32) -> Self {
        TimelineSpan {
            max: f64::from(max),
            view: None,
        }
    }

    /// The span of a view timeline.
    pub fn of_view(max: f32, place: &SubjectPlace) -> Self {
        let start = f64::from(place.start);
        let end = start + f64::from(place.size);
        let (back, forth) = (f64::from(place.sticky.0), f64::from(place.sticky.1));
        let near = f64::from(place.inset.0);
        let far = f64::from(place.port) - f64::from(place.inset.1);
        TimelineSpan {
            max: f64::from(max),
            view: Some(ViewPositions {
                entry: (start + back - far, end + back - far),
                exit: (start + forth - near, end + forth - near),
            }),
        }
    }

    /// The scroll positions of the timeline's 0% and 100%.
    pub fn ends(&self) -> (f64, f64) {
        match &self.view {
            Some(view) => (view.entry.0, view.exit.1),
            None => (0.0, self.max),
        }
    }

    /// The time of the timeline in percent at the scroll offset `offset`; `None` for an inactive
    /// timeline: a scroll timeline when nothing scrolls (a view timeline is active then too).
    pub fn progress(&self, offset: f32) -> Option<f64> {
        let (start, end) = self.ends();
        (end > start).then(|| (f64::from(offset) - start) / (end - start) * 100.0)
    }

    /// The scroll positions of the range `name`. A scroll timeline has only the whole range.
    fn range(&self, name: Option<RangeName>) -> (f64, f64) {
        let Some(view) = &self.view else {
            return (0.0, self.max);
        };
        // The subject is contained between these two; when it is larger than the scrollport it
        // fills it between them.
        let (a, b) = (view.entry.1, view.exit.0);
        let contain = (a.min(b), a.max(b));
        match name {
            None | Some(RangeName::Cover) => (view.entry.0, view.exit.1),
            Some(RangeName::Contain) => contain,
            Some(RangeName::Entry) => (view.entry.0, contain.0),
            Some(RangeName::Exit) => (contain.1, view.exit.1),
            Some(RangeName::EntryCrossing) => view.entry,
            Some(RangeName::ExitCrossing) => view.exit,
            Some(RangeName::Scroll) => (0.0, self.max),
        }
    }

    /// The scroll position of a bound; `side` is its default offset as a fraction (0 for a
    /// start, 1 for an end).
    #[allow(clippy::cast_possible_truncation)] // Lengths are f32 px.
    fn position(&self, bound: &RangeBound, side: f64) -> f64 {
        let (start, end) = self.range(bound.name);
        match &bound.offset {
            None => start + (end - start) * side,
            // The parts of percentages without the noise of `f32`.
            Some(LengthPercentage::Percent(part)) => {
                let part = (f64::from(*part) * 1e7).round() / 1e7;
                start + (end - start) * part
            }
            Some(offset) => start + f64::from(offset.resolve((end - start) as f32)),
        }
    }

    /// `position` in percent of the timeline.
    fn percent(&self, position: f64) -> f64 {
        let (start, end) = self.ends();
        if end > start {
            (position - start) / (end - start) * 100.0
        } else {
            0.0
        }
    }

    /// The attachment range of an animation in percent of the timeline; its end is not before
    /// its start.
    pub fn attachment(&self, start: &RangeBound, end: &RangeBound) -> (f64, f64) {
        let first = self.percent(self.position(start, 0.0));
        let last = self.percent(self.position(end, 1.0));
        (first, last.max(first))
    }

    /// The offset of a keyframe at `fraction` of the range `name`, as a fraction of the
    /// attachment range `attachment` ([`TimelineSpan::attachment`]). On a scroll timeline each
    /// name stands for the whole range (Chrome 159).
    pub fn keyframe_offset(
        &self,
        name: RangeName,
        fraction: f64,
        attachment: (f64, f64),
    ) -> Option<f64> {
        let (start, end) = self.range(Some(name));
        let at = self.percent(start + (end - start) * fraction);
        let (first, last) = attachment;
        (last > first).then(|| {
            let offset = (at - first) / (last - first);
            // Exactly 0 and 1 where the range starts or ends with the animation. The others stay
            // as they are: the interval between two offsets can be short.
            let end = offset.round().clamp(0.0, 1.0);
            if (offset - end).abs() < 1e-9 {
                end
            } else {
                offset
            }
        })
    }
}

impl Timing {
    /// This timing (in ms) for a timeline of scroll positions, as percentages of it: the effect
    /// fills the attachment range of `length` percent. An `auto` duration (`auto`) divides it by
    /// the iterations, without delays; other times keep their proportions. An effect with an
    /// `auto` duration that has no length ends with the timeline (Chrome 159).
    /// <https://drafts.csswg.org/web-animations-2/#normalize-specified-timing>
    #[must_use]
    pub fn for_progress(&self, auto: bool, length: f64) -> Timing {
        let mut timing = self.clone();
        if auto {
            timing.delay = 0.0;
            timing.end_delay = 0.0;
            timing.duration = if self.iterations > 0.0 && self.iterations.is_finite() {
                length / self.iterations
            } else {
                0.0
            };
            if timing.duration == 0.0 {
                timing.end_delay = 100.0;
            }
            return timing;
        }
        let total = self.delay + self.active_duration() + self.end_delay;
        let scale = if total > 0.0 && total.is_finite() {
            length / total
        } else {
            0.0
        };
        timing.delay = self.delay * scale;
        timing.end_delay = self.end_delay * scale;
        timing.duration = self.duration * scale;
        timing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The place of the probe page: a subject of `size` px after 150 px, in a port of 100 px
    /// with 500 px of content.
    fn view(size: f32) -> TimelineSpan {
        TimelineSpan::of_view(
            400.0,
            &SubjectPlace {
                start: 150.0,
                size,
                sticky: (0.0, 0.0),
                port: 100.0,
                inset: (0.0, 0.0),
            },
        )
    }

    fn named(name: RangeName, offset: Option<LengthPercentage>) -> RangeBound {
        RangeBound {
            name: Some(name),
            offset,
        }
    }

    fn close(a: (f64, f64), b: (f64, f64)) {
        assert!(
            (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3,
            "{a:?} is not {b:?}"
        );
    }

    /// Chrome 159: `startOffset..endOffset` of the timelines, and the start time and duration of
    /// the animations in percent.
    #[test]
    fn ranges_of_a_view_timeline() {
        let span = view(20.0);
        close(span.ends(), (50.0, 170.0));
        let of = |name| span.attachment(&named(name, None), &named(name, None));
        close(of(RangeName::Entry), (0.0, 16.667));
        close(of(RangeName::Exit), (83.333, 100.0));
        close(of(RangeName::Contain), (16.667, 83.333));
        close(of(RangeName::EntryCrossing), (0.0, 16.667));
        close(of(RangeName::Scroll), (-41.667, 291.667));
        let tall = view(220.0);
        close(tall.ends(), (50.0, 370.0));
        let of = |name| tall.attachment(&named(name, None), &named(name, None));
        close(of(RangeName::Contain), (31.25, 68.75));
        close(of(RangeName::Entry), (0.0, 31.25));
        close(of(RangeName::Exit), (68.75, 100.0));
        close(of(RangeName::EntryCrossing), (0.0, 68.75));
    }

    #[test]
    fn offsets_count_in_their_range() {
        let span = view(20.0);
        let half = Some(LengthPercentage::Percent(0.5));
        close(
            span.attachment(
                &named(RangeName::Entry, half.clone()),
                &named(RangeName::Exit, half),
            ),
            (8.333, 91.667),
        );
        let scroll = TimelineSpan::of_scroll(400.0);
        let px = |v| RangeBound {
            name: None,
            offset: Some(LengthPercentage::Px(v)),
        };
        close(scroll.attachment(&px(0.0), &px(100.0)), (0.0, 25.0));
        // An end before the start gives an empty range.
        close(scroll.attachment(&px(200.0), &px(100.0)), (50.0, 50.0));
        // A scroll timeline has no named ranges: each stands for the whole.
        close(
            scroll.attachment(&named(RangeName::Entry, None), &RangeBound::normal()),
            (0.0, 100.0),
        );
    }

    #[test]
    fn progress_of_an_offset() {
        assert_eq!(TimelineSpan::of_scroll(400.0).progress(100.0), Some(25.0));
        assert_eq!(TimelineSpan::of_scroll(0.0).progress(0.0), None);
        assert_eq!(view(20.0).progress(110.0), Some(50.0));
    }

    #[test]
    fn times_become_parts_of_the_range() {
        let timing = Timing {
            delay: 1000.0,
            duration: 1000.0,
            ..Timing::default()
        };
        let t = timing.for_progress(false, 100.0);
        assert_eq!((t.delay, t.duration), (50.0, 50.0));
        let auto = Timing {
            iterations: 2.0,
            ..Timing::default()
        };
        assert_eq!(auto.for_progress(true, 100.0).duration, 50.0);
        let endless = Timing {
            iterations: f64::INFINITY,
            duration: 10.0,
            ..Timing::default()
        };
        assert_eq!(endless.for_progress(false, 100.0).duration, 0.0);
    }
}
