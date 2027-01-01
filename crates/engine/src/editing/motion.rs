//! The movement of the caret and of the focus of the selection: the arrow
//! keys in editable content, and `Selection.modify`
//! (<https://w3c.github.io/selection-api/#dom-selection-modify>).
//!
//! Chromium's rules (measured): a word step stops at the end of the next word
//! (backward: at its start) and at each mark; at the end of a paragraph the
//! next step goes to the start of the next one. A step by a line keeps the
//! horizontal position; past the last line it goes to the end. A step without
//! `extend` from a selection that is not empty goes from its focus, and a step
//! by a character only collapses it (to its end going forward, to its start
//! going backward). On macOS more steps go from these ends ([`RANGE_EDGES`]).

use swb_dom::{Boundary, NodeId};
use swb_web::SelectionStep;
use unicode_segmentation::UnicodeSegmentation;

use super::flow::{Break, Place, View};
use super::lines::{Lines, caret_mark, move_x};
use crate::document::DocumentState;
use crate::selection::Selection;

/// True on macOS: a step that is not by a character, word or sentence goes from the
/// end of the selection in its direction, not from its focus (Chrome 159 on macOS,
/// measured; Chromium 148 on Linux goes from the focus).
const RANGE_EDGES: bool = cfg!(target_os = "macos");

/// True for the steps that go from the focus on all systems.
fn from_the_focus(step: SelectionStep) -> bool {
    matches!(
        step,
        SelectionStep::Character | SelectionStep::Word | SelectionStep::Sentence
    )
}

impl DocumentState {
    /// The view of the paragraphs around the selection: the editing host or the
    /// page, or the HTML of an SVG in it.
    fn motion_view(&self, at: NodeId) -> Option<View<'_>> {
        let host = self.dom.editing_host(at).map(|h| h.node);
        let root = host
            .or_else(|| self.dom.body())
            .or_else(|| self.dom.document_element())?;
        let root = super::flow::root_of(&self.dom, root, at, at);
        Some(View {
            dom: &self.dom,
            styles: self.styles.as_ref(),
            copies: None,
            root,
            editable: host.is_some(),
        })
    }

    /// The offsets of the ends of the line of `place` in its paragraph. The
    /// layout must be current.
    pub(super) fn line_ends(
        &self,
        root: NodeId,
        editable: bool,
        place: &Place,
    ) -> Option<(usize, usize)> {
        let view = View {
            dom: &self.dom,
            styles: self.styles.as_ref(),
            copies: None,
            root,
            editable,
        };
        let tree = self.fragments.as_ref()?;
        let lines = Lines::of(&view, tree, self.scroll_offsets(), &place.paragraph);
        lines.ends(lines.line_of(place.at)?)
    }

    /// Moves the selection by one step (with `extend`, only its focus).
    /// Returns true if it changed. Brings the layout up to date for the steps
    /// that need lines.
    pub(crate) fn step_selection(
        &mut self,
        extend: bool,
        forward: bool,
        step: SelectionStep,
    ) -> bool {
        let Some(s) = self.selection().filter(|s| s.control.is_none()) else {
            return false;
        };
        self.unnoted_layout_flush();
        let (anchor, focus) = (s.anchor(), s.focus());
        if !extend && !s.range.is_collapsed() && step == SelectionStep::Character {
            let to = if forward { s.range.end } else { s.range.start };
            return self.set_selection(Some(Selection::new(to, to)));
        }
        // From the focus, in whichever direction (measured); only a step by a
        // character collapses the selection first (above).
        let from = if RANGE_EDGES && !extend && !from_the_focus(step) {
            if forward { s.range.end } else { s.range.start }
        } else {
            focus
        };
        let column = self
            .editor
            .column
            .filter(|(at, _)| *at == from)
            .map(|(_, x)| x);
        let Some(view) = self.motion_view(from.node) else {
            return false;
        };
        let Some(place) = view.place(from) else {
            return false;
        };
        let mut kept = None;
        let target = match step {
            SelectionStep::Character => character(&view, place, forward),
            SelectionStep::Word => word(&view, place, forward),
            SelectionStep::Sentence => sentence(&view, place, forward),
            SelectionStep::Line | SelectionStep::Paragraph => {
                let by_line = step == SelectionStep::Line;
                self.vertical(&view, place, forward, by_line, column, &mut kept)
            }
            SelectionStep::LineBoundary => {
                let ends = self.line_ends(view.root, view.editable, &place);
                let (from, to) = ends.unwrap_or((0, place.paragraph.text.len()));
                Place {
                    at: if forward { to } else { from },
                    ..place
                }
            }
            SelectionStep::SentenceBoundary | SelectionStep::ParagraphBoundary => {
                let at = if forward {
                    place.paragraph.text.len()
                } else {
                    0
                };
                Place { at, ..place }
            }
            SelectionStep::DocumentBoundary => match view.edge_paragraph(forward) {
                Some(paragraph) => {
                    let at = if forward { paragraph.text.len() } else { 0 };
                    Place { paragraph, at }
                }
                None => place,
            },
        };
        let to = target.boundary(view.dom);
        let changed =
            self.set_selection(Some(Selection::new(if extend { anchor } else { to }, to)));
        // The selection can have the point in another form.
        self.editor.column = kept.zip(self.selection()).map(|(x, s)| (s.focus(), x));
        self.script_requests.reveal_caret |= changed;
        changed
    }

    /// One line (or paragraph) up or down, at the same horizontal position.
    fn vertical(
        &self,
        view: &View<'_>,
        place: Place,
        forward: bool,
        by_line: bool,
        column: Option<f32>,
        kept: &mut Option<f32>,
    ) -> Place {
        let edge = |place: Place| {
            let at = if forward {
                place.paragraph.text.len()
            } else {
                0
            };
            Place { at, ..place }
        };
        let Some(tree) = self.fragments.as_ref() else {
            return edge(place);
        };
        let offsets = self.scroll_offsets();
        let x = column
            .or_else(|| caret_mark(view, tree, offsets, &place).map(|m| m.rect.x))
            .unwrap_or(0.0);
        *kept = Some(x);
        let lines = Lines::of(view, tree, offsets, &place.paragraph);
        if by_line && let Some(line) = lines.line_of(place.at) {
            let next = if forward {
                (line + 1 < lines.len()).then_some(line + 1)
            } else {
                line.checked_sub(1)
            };
            if let Some(next) = next {
                let x = move_x(x, lines.column_x(line), lines.column_x(next));
                *kept = Some(x);
                let at = lines
                    .offset_at(&place.paragraph, next, x)
                    .unwrap_or(place.at);
                return Place { at, ..place };
            }
        }
        let next = if forward {
            view.next_paragraph(&place.paragraph)
        } else {
            view.previous_paragraph(&place.paragraph)
        };
        let Some(paragraph) = next else {
            return edge(place);
        };
        let same_block = paragraph.block == place.paragraph.block;
        let from = lines.line_of(place.at).map_or(0.0, |l| lines.column_x(l));
        let lines = Lines::of(view, tree, offsets, &paragraph);
        let line = if forward {
            0
        } else {
            lines.len().saturating_sub(1)
        };
        // Also between the lines of one block that a `br` ends, the caret
        // keeps its place in the column.
        let x = if same_block {
            move_x(x, from, lines.column_x(line))
        } else {
            x
        };
        *kept = Some(x);
        let at = lines.offset_at(&paragraph, line, x).unwrap_or(0);
        Place { paragraph, at }
    }

    /// The caret for a press at a point of the editing host that shows no
    /// text there (an empty line, below the content): `found` is the nearest
    /// text position, if there is one.
    pub(crate) fn caret_in_host(
        &self,
        host: NodeId,
        point: swb_layout::Point,
        hit: NodeId,
        found: Option<Boundary>,
    ) -> Option<Boundary> {
        let tree = self.fragments.as_ref()?;
        let view = View {
            dom: &self.dom,
            styles: self.styles.as_ref(),
            copies: None,
            root: host,
            editable: true,
        };
        let offsets = self.scroll_offsets();
        let inside = |b: &Boundary| b.node == host || self.dom.ancestors(b.node).any(|n| n == host);
        // From the nearest text (or the first paragraph) to the line at the
        // height of the point: empty lines have no text to find.
        let mut place = match found.filter(inside) {
            Some(b) => view.place(b)?,
            None => match view.edge_paragraph(false) {
                Some(paragraph) => Place { paragraph, at: 0 },
                None => return Some(Boundary::new(host, 0)),
            },
        };
        let span = |place: &Place| {
            caret_mark(&view, tree, offsets, place).map(|m| (m.rect.y, m.rect.y + m.rect.height))
        };
        let distance = |(top, bottom): (f32, f32)| (top - point.y).max(point.y - bottom).max(0.0);
        let mut best = distance(span(&place)?);
        let forward = span(&place)?.1 <= point.y;
        for _ in 0..MAX_EMPTY_LINES {
            if best <= 0.0 {
                break;
            }
            let next = if forward {
                view.next_paragraph(&place.paragraph)
            } else {
                view.previous_paragraph(&place.paragraph)
            };
            let Some(paragraph) = next else {
                break;
            };
            let lines = Lines::of(&view, tree, offsets, &paragraph);
            let line = if forward {
                0
            } else {
                lines.len().saturating_sub(1)
            };
            let at = lines.offset_at(&paragraph, line, point.x).unwrap_or(0);
            let next = Place { paragraph, at };
            let Some(far) = span(&next).map(distance) else {
                break;
            };
            // Below the content is the last line.
            if far >= best && !(forward && far > 0.0 && next.paragraph.is_empty()) {
                break;
            }
            if far < best {
                best = far;
                place = next;
            } else {
                break;
            }
        }
        let (top, bottom) = span(&place)?;
        if point.y < top {
            // Above a line: at its start (Chromium).
            let lines = Lines::of(&view, tree, offsets, &place.paragraph);
            let line = lines.line_of(place.at).and_then(|line| lines.ends(line));
            place.at = line.map_or(place.at, |(from, _)| from);
        } else if point.y >= bottom {
            // Below the last line: at its end; between two blocks at the start
            // of the second.
            let block = place.paragraph.block;
            let inside =
                block != host && (hit == block || self.dom.ancestors(hit).any(|n| n == block));
            let next = view
                .next_paragraph(&place.paragraph)
                .filter(|_| !inside)
                .map(|paragraph| Place { paragraph, at: 0 })
                .filter(|next| span(next).is_some_and(|(top, _)| top > point.y));
            place = match next {
                Some(next) => next,
                None => Place {
                    at: place.paragraph.text.len(),
                    ..place
                },
            };
        }
        Some(place.boundary(&self.dom))
    }

    /// The selection of the paragraph of `at` in its editing host, which a
    /// triple click makes: from its start to the start of the next one.
    pub(crate) fn editable_paragraph(&self, at: Boundary) -> Option<Selection> {
        let host = self.dom.editing_host(at.node)?.node;
        let view = View {
            dom: &self.dom,
            styles: self.styles.as_ref(),
            copies: None,
            root: super::flow::root_of(&self.dom, host, at.node, at.node),
            editable: true,
        };
        let paragraph = view.place(at)?.paragraph;
        let start = paragraph.boundary(&self.dom, 0);
        let next = (paragraph.end == Break::Edge)
            .then(|| view.next_paragraph(&paragraph))
            .flatten();
        let end = match next {
            // The block after this one, not a paragraph inside it.
            Some(next) if next.block != paragraph.block => Boundary::new(next.block, 0),
            _ => paragraph.boundary(&self.dom, paragraph.text.len()),
        };
        Some(Selection::new(start, end))
    }
}

/// The most empty lines between a press and the nearest text.
const MAX_EMPTY_LINES: usize = 2000;

/// The place after a step past the end of the paragraph of `place`.
fn beyond(view: &View<'_>, place: Place, forward: bool) -> Place {
    let next = if forward {
        view.next_paragraph(&place.paragraph)
    } else {
        view.previous_paragraph(&place.paragraph)
    };
    match next {
        Some(paragraph) => {
            let at = if forward { 0 } else { paragraph.text.len() };
            Place { paragraph, at }
        }
        None => place,
    }
}

fn character(view: &View<'_>, place: Place, forward: bool) -> Place {
    let next = if forward {
        place.paragraph.next_character(place.at)
    } else {
        place.paragraph.previous_character(place.at)
    };
    match next {
        Some(at) => Place { at, ..place },
        None => beyond(view, place, forward),
    }
}

fn word(view: &View<'_>, place: Place, forward: bool) -> Place {
    let end = place.paragraph.text.len();
    let next = if forward {
        place
            .paragraph
            .next_word(place.at)
            .or((place.at < end).then_some(end))
    } else {
        place
            .paragraph
            .previous_word(place.at)
            .or((place.at > 0).then_some(0))
    };
    match next {
        Some(at) => Place { at, ..place },
        None => beyond(view, place, forward),
    }
}

/// A sentence ends at a mark, a line break and the end of a block; forward,
/// the step goes over the line break. Backward it goes to a start only.
fn sentence(view: &View<'_>, place: Place, forward: bool) -> Place {
    let start_before = |place: &Place| {
        let text = place.paragraph.text.as_str();
        text.split_sentence_bound_indices()
            .map(|(i, _)| i)
            .take_while(|&i| i < place.at)
            .last()
    };
    if !forward {
        let place = if place.at == 0 {
            beyond(view, place, false)
        } else {
            place
        };
        let at = start_before(&place).unwrap_or(0);
        return Place { at, ..place };
    }
    let text = place.paragraph.text.as_str();
    let next = text
        .split_sentence_bound_indices()
        .map(|(i, _)| i)
        .find(|&i| i > place.at);
    if let Some(at) = next {
        return Place { at, ..place };
    }
    let end = text.len();
    if place.at < end && place.paragraph.end == Break::Edge {
        return Place { at: end, ..place };
    }
    let next = beyond(view, place.clone(), true);
    if next.paragraph.block == place.paragraph.block || place.at == end {
        return next;
    }
    Place { at: end, ..place }
}
