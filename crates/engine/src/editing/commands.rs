//! The edits of a document: where an edit acts, what it would delete, its
//! run, and the answers to the queries (the `execCommand` standard,
//! <https://w3c.github.io/editing/docs/execCommand/>).

use swb_dom::{Boundary, EditingHost, LiveRange, NodeId};
use swb_web::{EditKind, EditOutcome, EditSettings, EditState, EditTarget, EditUnit};

use super::cx::{Cx, Spot, Typing};
use super::delete::{Target, Unit as Amount};
use super::edits::Edits;
use super::flow::around;
use super::lines;
use super::style::{self, Prop, StyleChange};
use super::undo::{Ends, Unit, UnitKind, valid};
use super::{CaretPoint, Editor, block, clean};
use crate::document::DocumentState;
use crate::selection::Selection;

/// The longest text or markup that an edit inserts, in bytes.
const MAX_TEXT: usize = 16 << 20;

impl DocumentState {
    /// The editing host that contains the selection.
    pub(crate) fn selected_host(&self) -> Option<EditingHost> {
        let s = self.dom.selection().filter(|s| s.control.is_none())?;
        let host = self.dom.editing_host(s.range.start.node)?;
        if !s.range.is_collapsed() {
            let end = s.range.end.node;
            // The end can be in content of the host that is not editable: the
            // edit stops before that.
            let inside = match self.dom.editing_host(end) {
                Some(other) => other.node == host.node,
                None => self.dom.ancestors(end).any(|a| a == host.node),
            };
            if !inside {
                return None;
            }
        }
        self.dom.is_connected(host.node).then_some(host)
    }

    /// What an edit would change now: the focused text control, or the
    /// editing host of the selection.
    pub(crate) fn editing_target(&mut self) -> Option<EditTarget> {
        if let Some(node) = self.edited_control() {
            return Some(EditTarget {
                node,
                control: true,
                plain: true,
            });
        }
        let host = self.selected_host()?;
        Some(EditTarget {
            node: host.node,
            control: false,
            plain: host.plain,
        })
    }

    /// The caret to show: the selection is collapsed in the editing host that
    /// has the focus (or contains the focused element).
    pub(crate) fn caret_point(&self) -> Option<CaretPoint> {
        let s = self
            .dom
            .selection()
            .filter(|s| s.control.is_none() && s.range.is_collapsed())?;
        let at = s.range.start;
        let host = self.dom.editing_host(at.node)?.node;
        let focused = match self.states.focus {
            Some(focus) => {
                focus == host
                    || self.dom.editing_host(focus).is_some_and(|h| h.node == host)
                        && !self.is_text_control(focus)
            }
            None => self.dom.design_mode() && self.dom.body() == Some(host),
        };
        focused.then_some(CaretPoint { host, at })
    }

    /// The caret that `focus()` puts into the editing host `host`: at its
    /// start, unless the selection is there already. False if the host starts
    /// with content that is not editable (measured).
    pub(crate) fn enter_host(&mut self, host: NodeId) -> bool {
        let inside = self
            .dom
            .selection()
            .filter(|s| s.control.is_none())
            .is_some_and(|s| {
                let at = s.range.start.node;
                at == host || self.dom.ancestors(at).any(|n| n == host)
            });
        if inside {
            return false;
        }
        let view = super::flow::View {
            dom: &self.dom,
            styles: self.styles.as_ref(),
            copies: None,
            root: host,
            editable: true,
        };
        let first = self.dom.node(host).first_child();
        if first.is_some_and(|n| view.kind(n) == super::flow::Kind::Island) {
            return false;
        }
        let at = match view.edge_paragraph(false) {
            Some(paragraph) => super::flow::Place { paragraph, at: 0 }.boundary(&self.dom),
            None => Boundary::new(host, 0),
        };
        self.editor.typing = None;
        self.set_selection(Some(Selection::new(at, at)))
    }

    /// The selection of the whole content of the editing host that has the
    /// selection.
    pub(crate) fn select_all_edited(&self) -> Option<Selection> {
        let host = self.selected_host()?.node;
        let view = super::flow::View {
            dom: &self.dom,
            styles: self.styles.as_ref(),
            copies: None,
            root: host,
            editable: true,
        };
        let (first, last) = (view.edge_paragraph(false)?, view.edge_paragraph(true)?);
        Some(Selection::new(
            first.boundary_after(&self.dom, 0),
            last.boundary(&self.dom, last.text.len()),
        ))
    }

    /// Brings the styles up to date without a frame.
    fn flush_styles(&mut self) {
        let outer = std::mem::replace(&mut self.in_query, true);
        self.update_style();
        self.in_query = outer;
    }

    /// The context of an edit in `host` with the current selection.
    fn edit_cx(&mut self, host: EditingHost) -> Option<Cx<'_>> {
        let s = self.dom.selection()?;
        let (start, end) = (s.range.start.node, s.range.end.node);
        let root = super::flow::root_of(&self.dom, host.node, start, end);
        let typing = match &self.editor.typing {
            Some((at, typing))
                if s.range.is_collapsed()
                    && *at == s.range.start
                    && self.editor.typing_at == self.dom.generation() =>
            {
                typing.clone()
            }
            _ => Typing::default(),
        };
        let selection = (
            Spot::of(&self.dom, s.range.start),
            if s.range.is_collapsed() {
                Spot::of(&self.dom, s.range.start)
            } else {
                Spot::of(&self.dom, s.range.end)
            },
        );
        Some(Cx {
            edits: Edits::new(&mut self.dom),
            styles: self.styles.as_ref(),
            root,
            plain: host.plain,
            separator: separator(&self.editor),
            css: self.editor.css,
            replacing: false,
            typing,
            selection,
            typed_from: None,
        })
    }

    /// `styleWithCSS` and `defaultParagraphSeparator`.
    pub(crate) fn editing_settings(&self) -> EditSettings {
        EditSettings {
            css: self.editor.css,
            separator: separator(&self.editor),
        }
    }

    pub(crate) fn set_editing_settings(&mut self, settings: EditSettings) {
        self.editor.css = settings.css;
        self.editor.separate_with_p = settings.separator == "p";
    }

    /// How much a deletion of `unit` takes. The end of the line needs the
    /// layout.
    fn amount(&mut self, host: EditingHost, unit: EditUnit, forward: bool) -> Amount {
        match unit {
            EditUnit::Character => Amount::Character,
            EditUnit::Word => Amount::Word,
            EditUnit::Line => {
                self.unnoted_layout_flush();
                let end = self
                    .edit_cx(host)
                    .and_then(|cx| Some((cx.root, cx.caret()?)));
                let end = end.and_then(|(root, place)| self.line_ends(root, true, &place));
                Amount::Line(end.map(|(from, to)| if forward { to } else { from }))
            }
        }
    }

    /// The ranges that `beforeinput` tells for an edit (Input Events
    /// "getTargetRanges").
    pub(crate) fn target_ranges(&mut self, kind: EditKind) -> Vec<LiveRange> {
        let Some(host) = self.selected_host().filter(|h| !h.plain) else {
            return Vec::new();
        };
        let Some(s) = self.dom.selection() else {
            return Vec::new();
        };
        let mut range = s.range;
        if let EditKind::Delete { unit, forward } = kind
            && range.is_collapsed()
        {
            self.flush_styles();
            let amount = self.amount(host, unit, forward);
            if let Some(cx) = self.edit_cx(host) {
                let dom = cx.dom();
                match cx.delete_target(amount, forward) {
                    Some(Target::Range(places)) => {
                        range.start = places.0.boundary(dom);
                        // The start of a block is the point in the block
                        // (measured).
                        range.end = if places.1.at_start() && places.1.paragraph.block != host.node
                        {
                            Boundary::new(places.1.paragraph.block, 0)
                        } else {
                            places.1.boundary(dom)
                        };
                    }
                    Some(Target::Object(node)) => {
                        range.start = around(dom, node, false);
                        range.end = around(dom, node, true);
                    }
                    Some(Target::Block(_)) | None => {}
                }
            }
        }
        vec![range]
    }

    /// Runs an edit on the selection. No script runs in it.
    pub(crate) fn edit(&mut self, kind: EditKind, value: &str) -> EditOutcome {
        if let Some(control) = self.edited_control() {
            return self.edit_control(control, kind, value);
        }
        let Some(host) = self.selected_host() else {
            return EditOutcome::default();
        };
        if value.len() > MAX_TEXT {
            log::warn!("an edit with {} bytes of text is not made", value.len());
            return EditOutcome::default();
        }
        if matches!(kind, EditKind::Undo | EditKind::Redo) {
            let changed = self.step_history(host.node, kind == EditKind::Redo);
            return EditOutcome {
                // Nothing to undo: false (measured).
                handled: changed,
                changed,
                text: None,
            };
        }
        self.editor.typed = None;
        self.flush_styles();
        let amount = match kind {
            EditKind::Delete { unit, forward } => self.amount(host, unit, forward),
            _ => Amount::Character,
        };
        let fragment = match self.fragment_for(host, kind, value) {
            Ok(fragment) => fragment,
            Err(outcome) => return outcome,
        };
        let Some(before) = self.dom.selection() else {
            self.recycle_parsed(fragment);
            return EditOutcome::default();
        };
        let ends: Ends = (before.anchor(), before.focus());
        if kind == EditKind::Compose && self.is_composed(before.range, value) {
            // The text is there already: the document does not change
            // (measured).
            self.editor.typed = Some((before.range.start, before.range.end));
            self.put_selection((before.range.end, before.range.end), false);
            return EditOutcome {
                handled: true,
                changed: true,
                text: None,
            };
        }
        let Some(mut cx) = self.edit_cx(host) else {
            self.recycle_parsed(fragment);
            return EditOutcome::default();
        };
        let parked = cx.edits.park_selection();
        let had = cx.typing.clone();
        let handled = perform(&mut cx, kind, value, amount, fragment);
        let typing = std::mem::take(&mut cx.typing);
        let (start, end) = cx.range();
        let typed_from = cx.typed_from.map(|spot| spot.boundary(cx.dom()));
        let ops = cx.edits.into_ops();
        let ops = Self::without_fragment(ops, fragment);
        self.recycle_parsed(fragment);
        let changed = !ops.is_empty();
        // Most commands fire `input` when they changed nothing (measured).
        let fires = changed || (handled && runs_unchanged(kind, before.range.is_collapsed()));
        if parked {
            // If the DOM changed, `finish_edit` replaces it.
            self.dom.unpark_selection(before.range);
        }
        if fires {
            // A command that found nothing to change is a step of the
            // history too (measured).
            self.finish_edit(kind, host.node, ends, (start, end), ops);
        } else if handled && typing == had && (start, end) != (before.range.start, before.range.end)
        {
            self.put_selection((start, end), false);
        }
        self.editor.typed = typed_from.map(|from| (from, end));
        let caret = (start == end).then_some(start);
        self.editor.typing = caret
            .filter(|_| !typing.is_empty())
            .map(|caret| (caret, typing));
        self.editor.typing_at = self.dom.generation();
        EditOutcome {
            handled,
            changed: fires,
            text: None,
        }
    }

    /// The ops without the moves in and out of `fragment`. The history must
    /// not keep the fragment: an undo would put nodes back into it, and the
    /// next parse reuses it (a node that left a fragment that nobody sees
    /// has no place to go back to).
    fn without_fragment(
        mut ops: Vec<super::edits::Op>,
        fragment: Option<NodeId>,
    ) -> Vec<super::edits::Op> {
        use super::edits::Op;
        if let Some(fragment) = fragment {
            ops.retain(|op| {
                !matches!(op, Op::Insert { parent, .. } | Op::Remove { parent, .. } if *parent == fragment)
            });
        }
        ops
    }

    /// Gives back the fragment of `fragment_for` after the command: the
    /// children that it did not move into the document leave the fragment
    /// (they stay in the arena, which has no collection), so that the next
    /// parse reuses the fragment node instead of making a new one.
    pub(super) fn recycle_parsed(&mut self, fragment: Option<NodeId>) {
        let Some(fragment) = fragment else {
            return;
        };
        let rest: Vec<NodeId> = self.dom.children(fragment).collect();
        for node in rest {
            self.dom.remove(node);
        }
        self.dom.recycle_fragment(fragment);
    }

    /// The nodes that a command inserts, from its value: markup, a rule, an
    /// image. The outcome instead if the command does not act.
    fn fragment_for(
        &mut self,
        host: EditingHost,
        kind: EditKind,
        value: &str,
    ) -> Result<Option<NodeId>, EditOutcome> {
        let quoted = || value.replace('&', "&amp;").replace('"', "&quot;");
        let markup = match kind {
            EditKind::InsertHtml | EditKind::PasteHtml => value.to_owned(),
            EditKind::HorizontalRule if value.is_empty() => "<hr>".to_owned(),
            EditKind::HorizontalRule => format!("<hr id=\"{}\">", quoted()),
            EditKind::Image if value.is_empty() => "<img>".to_owned(),
            EditKind::Image => format!("<img src=\"{}\">", quoted()),
            _ => return Ok(None),
        };
        if host.plain && matches!(kind, EditKind::HorizontalRule | EditKind::Image) {
            return Err(EditOutcome::default());
        }
        let context = self
            .dom
            .selection()
            .map(|s| s.range.start.node)
            .and_then(|n| {
                std::iter::once(n)
                    .chain(self.dom.ancestors(n))
                    .find(|&n| self.dom.element(n).is_some())
            })
            .unwrap_or(host.node);
        match swb_dom::parse_fragment(&mut self.dom, context, &markup) {
            Ok(fragment) => {
                // Chromium keeps no `style`, `link`, `meta`, `title` or `base`
                // of inserted markup (measured). Scripts stay, as inert
                // elements.
                let head: Vec<NodeId> = self
                    .dom
                    .descendants(fragment)
                    .filter(|&n| {
                        self.dom.element(n).is_some_and(|e| {
                            e.is_html()
                                && matches!(
                                    &**e.local_name(),
                                    "style" | "link" | "meta" | "title" | "base"
                                )
                        })
                    })
                    .collect();
                for node in head {
                    self.dom.remove(node);
                }
                if kind == EditKind::PasteHtml {
                    clean::clean(&mut self.dom, fragment);
                }
                Ok(Some(fragment))
            }
            Err(error) => {
                log::warn!("the markup of an edit is not inserted: {error}");
                Err(EditOutcome::default())
            }
        }
    }

    /// After the changes `ops`: the selection, the history, the scroll to the
    /// caret.
    fn finish_edit(
        &mut self,
        kind: EditKind,
        host: NodeId,
        began: Ends,
        (start, end): (Boundary, Boundary),
        ops: Vec<super::edits::Op>,
    ) {
        let formats = !kind.is_plain_edit();
        let backward = formats && self.dom.compare_boundaries(began.1, began.0).is_lt();
        self.put_selection((start, end), backward);
        let after = if backward { (end, start) } else { (start, end) };
        let unit_kind = match kind {
            EditKind::InsertText => UnitKind::Typing,
            EditKind::Compose => UnitKind::Composition,
            EditKind::Delete { forward, .. } if began.0 == began.1 => {
                if forward {
                    UnitKind::ForwardDelete
                } else {
                    UnitKind::Backspace
                }
            }
            _ => UnitKind::Command,
        };
        let before = began;
        let unit = Unit {
            host,
            kind: unit_kind,
            ops,
            before,
            after,
        };
        self.editor.history.push(unit, began);
        self.editor.column = None;
        self.script_requests.reveal_caret = true;
    }

    /// True if `range` has just the text `text`, in one node.
    fn is_composed(&self, range: LiveRange, text: &str) -> bool {
        let LiveRange { start, end } = range;
        start.node == end.node
            && !range.is_collapsed()
            && self
                .dom
                .char_data(start.node)
                .and_then(|t| t.get(start.offset as usize..end.offset as usize))
                == Some(text)
    }

    /// Selects the text that the last step of the composition inserted, so
    /// that the next one replaces it.
    pub(crate) fn select_composed_text(&mut self) {
        if let Some((start, end)) = self.editor.composition
            && let Some(host) = self.selected_host()
            && let Some(start) = valid(&self.dom, host.node, start)
            && let Some(end) = valid(&self.dom, host.node, end)
        {
            self.put_selection((start, end), false);
        }
    }

    /// Notes that the last edit was a step of the composition (`running`), or
    /// that the composition starts or ends.
    pub(crate) fn note_composed_text(&mut self, running: bool) {
        let typed = self.editor.typed.take();
        self.editor.composition = typed.filter(|_| running);
        if !running {
            self.editor.history.close();
        }
    }

    fn put_selection(&mut self, (start, end): (Boundary, Boundary), backward: bool) {
        self.dom
            .set_selection(Some(LiveRange { start, end }), backward, true);
    }

    /// Undo and redo in `host`.
    fn step_history(&mut self, host: NodeId, redo: bool) -> bool {
        let Some(unit) = self.editor.history.take(host, redo) else {
            return false;
        };
        let parked = self.dom.selection().filter(|_| self.dom.park_selection());
        let ends = if redo {
            unit.replay(&mut self.dom);
            unit.after
        } else {
            unit.revert(&mut self.dom);
            unit.before
        };
        let ends = valid(&self.dom, host, ends.0).zip(valid(&self.dom, host, ends.1));
        if let Some(before) = parked {
            // `set_selection` replaces it, and reports the change.
            self.dom.unpark_selection(before.range);
        }
        // A step of nodes that a script replaced leaves the selection where
        // it is (measured), unless it is not in the host any more.
        let start = Boundary::new(host, 0);
        let ends = ends.or_else(|| {
            let lost = parked.is_some() && self.selected_host().is_none_or(|h| h.node != host);
            lost.then_some((start, start))
        });
        if let Some((anchor, focus)) = ends {
            self.set_selection(Some(Selection::new(anchor, focus)));
        }
        self.editor.history.put(unit, !redo);
        self.editor.history.close();
        self.editor.typing = None;
        self.editor.composition = None;
        self.script_requests.reveal_caret = true;
        true
    }

    /// `queryCommandEnabled` for an edit.
    pub(crate) fn edit_is_enabled(&mut self, kind: EditKind) -> bool {
        if let Some(control) = self.edited_control() {
            return self.control_edit_enabled(control, kind);
        }
        let Some(host) = self.selected_host() else {
            return false;
        };
        let range = self.visible_selection().is_some();
        match kind {
            EditKind::Undo => self.editor.history.has(host.node, false),
            EditKind::Redo => self.editor.history.has(host.node, true),
            // A cut works in plain text too (measured).
            EditKind::Cut => range,
            EditKind::Unlink | EditKind::RemoveFormat => range && !host.plain,
            EditKind::InsertText
            | EditKind::InsertHtml
            | EditKind::InsertParagraph
            | EditKind::InsertLineBreak
            | EditKind::Paste
            | EditKind::PasteHtml
            | EditKind::Compose
            | EditKind::Delete { .. } => true,
            _ => !host.plain,
        }
    }

    /// `queryCommandState`, `queryCommandValue` and `queryCommandIndeterm`
    /// for an edit: in an editing host, from the text of the selection; in a
    /// text control and where nothing is editable, from the style of the
    /// element at the selection.
    pub(crate) fn state_of_edit(&mut self, kind: EditKind) -> EditState {
        self.flush_styles();
        let control = self.edited_control();
        let Some(host) = self.selected_host().filter(|_| control.is_none()) else {
            return self.state_outside(kind, control);
        };
        let Some(cx) = self.edit_cx(host) else {
            return EditState::default();
        };
        let flag = |(on, mixed): (bool, bool)| EditState {
            on,
            mixed,
            value: on.to_string(),
        };
        if let Some((prop, on)) = toggled(kind) {
            return flag(cx.has_value(prop, on));
        }
        let text = |value: String| EditState {
            value,
            ..EditState::default()
        };
        match kind {
            EditKind::OrderedList => flag((cx.in_list("ol"), false)),
            EditKind::UnorderedList => flag((cx.in_list("ul"), false)),
            EditKind::FormatBlock => text(cx.block_name()),
            EditKind::ForeColor => text(css_color(&cx.current_value(Prop::Color))),
            EditKind::BackColor => {
                let color = css_color(&cx.current_value(Prop::Background));
                let none = color == Prop::Background.off();
                text(if none {
                    "rgba(0, 0, 0, 0)".to_owned()
                } else {
                    color
                })
            }
            EditKind::FontName => text(cx.current_value(Prop::Family)),
            EditKind::FontSize => text(font_size_number(&cx.current_value(Prop::Size))),
            EditKind::JustifyLeft
            | EditKind::JustifyCenter
            | EditKind::JustifyRight
            | EditKind::JustifyFull
            | EditKind::JustifyNone => {
                let block = cx.caret().map_or(cx.root, |p| p.paragraph.block);
                let own = cx.alignment_of(block);
                let wanted = alignment(kind).filter(|_| kind != EditKind::JustifyNone);
                let aligned = cx.paragraphs();
                let same = aligned
                    .iter()
                    .filter(|p| Some(cx.alignment_of(p.block)) == wanted)
                    .count();
                let all = wanted.is_some() && (same == aligned.len() || aligned.is_empty());
                EditState {
                    on: if aligned.is_empty() {
                        Some(own) == wanted
                    } else {
                        all
                    },
                    mixed: same > 0 && same < aligned.len(),
                    value: own.to_owned(),
                }
            }
            _ => EditState::default(),
        }
    }

    /// [`DocumentState::state_of_edit`] where nothing is editable: the style
    /// of the focused text control, or of the element at the start of the
    /// selection. Without a selection, only the toggles and the lists answer
    /// (false).
    fn state_outside(&self, kind: EditKind, control: Option<NodeId>) -> EditState {
        let off = EditState {
            value: "false".to_owned(),
            ..EditState::default()
        };
        let element = control.or_else(|| {
            let s = self.dom.selection()?;
            let node = s.range.start.node;
            self.dom
                .element(node)
                .map(|_| node)
                .or_else(|| self.dom.parent_element(node))
        });
        let toggles = toggled(kind).is_some()
            || matches!(kind, EditKind::OrderedList | EditKind::UnorderedList);
        let Some(style) = element.and_then(|e| self.styles.as_ref()?.get(e)) else {
            return if toggles { off } else { EditState::default() };
        };
        let flag = |on: bool| EditState {
            on,
            value: on.to_string(),
            ..EditState::default()
        };
        let text = |value: String| EditState {
            value,
            ..EditState::default()
        };
        if let Some((prop, on)) = toggled(kind) {
            return flag(style::computed_value(prop, style) == on);
        }
        match kind {
            EditKind::OrderedList | EditKind::UnorderedList => off,
            EditKind::ForeColor => text(css_color(&style::computed_value(Prop::Color, style))),
            EditKind::BackColor => text(css_color(&style::computed_value(Prop::Background, style))),
            EditKind::FontName => text(style::computed_value(Prop::Family, style)),
            EditKind::FontSize => text(font_size_number(&style::computed_value(Prop::Size, style))),
            EditKind::JustifyLeft
            | EditKind::JustifyCenter
            | EditKind::JustifyRight
            | EditKind::JustifyFull
            | EditKind::JustifyNone => {
                let own = block::alignment_name(style);
                EditState {
                    on: Some(own) == alignment(kind).filter(|_| kind != EditKind::JustifyNone),
                    value: own.to_owned(),
                    ..EditState::default()
                }
            }
            _ => EditState::default(),
        }
    }

    /// The caret in the layout: relative to its fragment, and in the
    /// document. The layout must be current.
    pub(crate) fn caret_mark(
        &self,
        tree: &swb_layout::FragmentTree,
        point: CaretPoint,
    ) -> Option<lines::CaretMark> {
        let view = super::flow::View {
            dom: &self.dom,
            styles: self.styles.as_ref(),
            copies: None,
            root: super::flow::root_of(&self.dom, point.host, point.at.node, point.at.node),
            editable: true,
        };
        let offsets = self.scroll_offsets();
        let raw = view.raw_paragraph_at(point.at);
        if !raw.exists() && view.is_bare(&raw) {
            let place = super::flow::Place {
                paragraph: raw,
                at: 0,
            };
            if let Some(mark) = lines::caret_mark(&view, tree, offsets, &place) {
                return Some(mark);
            }
        }
        match view.place(point.at) {
            Some(place) => lines::caret_mark(&view, tree, offsets, &place),
            None => lines::host_mark(&view, tree, offsets),
        }
    }

    /// The markup of the selection for the clipboard: the serialization of a
    /// copy of its contents. `None` for a selection in a text control, an
    /// empty one, one that is too long or one that the DOM does not copy.
    pub(crate) fn selection_markup(&mut self) -> Option<String> {
        let s = self.dom.selection().filter(|s| s.control.is_none())?;
        if s.range.is_collapsed() {
            return None;
        }
        let contents = self.dom.clone_contents(s.range).ok()?;
        let markup = swb_dom::inner_html(&self.dom, contents.fragment);
        self.dom.recycle_fragment(contents.fragment);
        (markup.len() <= MAX_TEXT).then_some(markup)
    }

    /// The caret of editing host `host` in viewport coordinates. The layout
    /// must be current.
    pub(crate) fn host_caret(&self, host: NodeId) -> Option<swb_layout::Rect> {
        let at = self.dom.selection()?.focus();
        let mark = self.caret_mark(self.fragments.as_ref()?, CaretPoint { host, at })?;
        Some(
            mark.rect
                .translate(swb_layout::Point::new(-self.scroll.x, -self.scroll.y)),
        )
    }

    /// Scrolls so that the caret of the editable content (or the focus of its
    /// selection) is visible.
    pub(crate) fn reveal_caret(&mut self, fonts: &mut swb_text::FontContext) -> bool {
        self.update_layout(fonts);
        let Some(host) = self.selected_host() else {
            return false;
        };
        let Some(at) = self.dom.selection().map(|s| s.focus()) else {
            return false;
        };
        let point = CaretPoint {
            host: host.node,
            at,
        };
        let Some(mark) = self
            .fragments
            .as_ref()
            .and_then(|tree| self.caret_mark(tree, point))
        else {
            return false;
        };
        let node = std::iter::once(mark.node)
            .chain(self.dom.ancestors(mark.node))
            .find(|&n| self.dom.element(n).is_some())
            .unwrap_or(host.node);
        let nearest = crate::scrollers::Align::Nearest;
        self.reveal(
            node,
            mark.rect,
            nearest,
            nearest,
            swb_web::ScrollMotion::Instant,
        )
    }
}

/// True for the commands that fire `input` when they changed nothing: all
/// but the plain edits, and the changes of the style of the next text at a
/// caret (measured).
fn runs_unchanged(kind: EditKind, caret: bool) -> bool {
    match kind {
        EditKind::InsertText
        | EditKind::InsertHtml
        | EditKind::Paste
        | EditKind::PasteHtml
        | EditKind::Compose
        | EditKind::Cut
        | EditKind::InsertParagraph
        | EditKind::InsertLineBreak
        | EditKind::Delete { .. }
        | EditKind::Undo
        | EditKind::Redo
        | EditKind::HorizontalRule
        | EditKind::Image => false,
        EditKind::FormatBlock
        | EditKind::OrderedList
        | EditKind::UnorderedList
        | EditKind::Indent
        | EditKind::Outdent
        | EditKind::JustifyLeft
        | EditKind::JustifyCenter
        | EditKind::JustifyRight
        | EditKind::JustifyFull
        | EditKind::JustifyNone => true,
        _ => !caret,
    }
}

fn separator(editor: &Editor) -> &'static str {
    if editor.separate_with_p { "p" } else { "div" }
}

/// The property and the value of a command that toggles.
fn toggled(kind: EditKind) -> Option<(Prop, &'static str)> {
    Some(match kind {
        EditKind::Bold => (Prop::Bold, "bold"),
        EditKind::Italic => (Prop::Italic, "italic"),
        EditKind::Underline => (Prop::Underline, "underline"),
        EditKind::StrikeThrough => (Prop::Strike, "line-through"),
        EditKind::Subscript => (Prop::Script, "sub"),
        EditKind::Superscript => (Prop::Script, "super"),
        _ => return None,
    })
}

fn alignment(kind: EditKind) -> Option<&'static str> {
    Some(match kind {
        EditKind::JustifyLeft | EditKind::JustifyNone => "left",
        EditKind::JustifyCenter => "center",
        EditKind::JustifyRight => "right",
        EditKind::JustifyFull => "justify",
        _ => return None,
    })
}

/// The style of a command with a value. `None`: the value is invalid.
fn valued(kind: EditKind, value: &str) -> Option<StyleChange> {
    let color = || {
        let text = value.trim();
        let bare = text.len() == 6 || text.len() == 3;
        match swb_style::parse_canvas_color(text) {
            Some(color) => Some(color),
            None if bare => swb_style::parse_canvas_color(&format!("#{text}")),
            None => None,
        }
        .map(|c| match c {
            // The style attribute keeps the name of a color.
            swb_style::Color::Rgba(c) if !text.chars().all(char::is_alphabetic) => {
                swb_style::canvas_color_text(c)
            }
            _ => text.to_ascii_lowercase(),
        })
    };
    let (prop, value) = match kind {
        EditKind::ForeColor => (Prop::Color, color()?),
        EditKind::BackColor => (Prop::Background, color()?),
        EditKind::FontName if value.is_empty() => return None,
        EditKind::FontName => (Prop::Family, value.to_owned()),
        EditKind::FontSize => (Prop::Size, font_size(value)?.to_string()),
        EditKind::CreateLink => (Prop::Link, value.to_owned()),
        EditKind::Unlink => (Prop::Link, String::new()),
        _ => return None,
    };
    Some(StyleChange { prop, value })
}

/// The legacy font size of `text`
/// (<https://html.spec.whatwg.org/multipage/rendering.html#rules-for-parsing-a-legacy-font-size>).
fn font_size(text: &str) -> Option<i32> {
    let text = text.trim_start();
    let (sign, digits) = match text.chars().next()? {
        '+' => (1, &text[1..]),
        '-' => (-1, &text[1..]),
        _ => (0, text),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let number: i32 = if end > 3 {
        999
    } else {
        digits[..end].parse().ok()?
    };
    let size = if sign == 0 { number } else { 3 + sign * number };
    Some(size.clamp(1, 7))
}

/// The legacy font size nearest to a computed one.
fn font_size_number(value: &str) -> String {
    let Some(px) = value.strip_suffix("px").and_then(|v| v.parse::<f32>().ok()) else {
        return value.to_owned();
    };
    let sizes = [10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0];
    let nearest = (1..)
        .zip(sizes)
        .min_by(|a, b| (a.1 - px).abs().total_cmp(&(b.1 - px).abs()));
    nearest.map_or(3, |(i, _)| i).to_string()
}

/// A color as computed styles write it.
fn css_color(text: &str) -> String {
    match swb_style::parse_canvas_color(text) {
        Some(swb_style::Color::Rgba(c)) => {
            let [r, g, b] = [c.r, c.g, c.b];
            if c.a == 255 {
                format!("rgb({r}, {g}, {b})")
            } else {
                let alpha = (f32::from(c.a) / 255.0 * 1000.0).round() / 1000.0;
                format!("rgba({r}, {g}, {b}, {alpha})")
            }
        }
        _ => text.to_owned(),
    }
}

/// Makes the edit. Returns whether it applies here.
fn perform(
    cx: &mut Cx<'_>,
    kind: EditKind,
    value: &str,
    amount: Amount,
    fragment: Option<NodeId>,
) -> bool {
    if let Some(fragment) = fragment {
        cx.insert_fragment(fragment);
        return true;
    }
    match kind {
        EditKind::InsertText | EditKind::Paste | EditKind::Compose => cx.insert_text(value),
        EditKind::InsertParagraph => cx.insert_paragraph(),
        EditKind::InsertLineBreak => cx.insert_line_break(),
        EditKind::Cut => {
            cx.delete_selection();
        }
        EditKind::Delete { forward, .. } => delete(cx, amount, forward),
        _ if cx.plain => return false,
        EditKind::FormatBlock => match block::format_block_name(value) {
            Some(name) => cx.format_block(name),
            None => return false,
        },
        EditKind::OrderedList => cx.toggle_list("ol"),
        EditKind::UnorderedList => cx.toggle_list("ul"),
        EditKind::Indent => cx.indent(),
        EditKind::Outdent => cx.outdent(),
        EditKind::RemoveFormat => {
            if cx.is_collapsed() {
                return false;
            }
            cx.remove_format();
        }
        _ => {
            if let Some(align) = alignment(kind) {
                cx.justify(align);
                return true;
            }
            return style_command(cx, kind, value);
        }
    }
    true
}

fn delete(cx: &mut Cx<'_>, amount: Amount, forward: bool) {
    if cx.delete_selection() {
        return;
    }
    let Some(target) = cx.delete_target(amount, forward) else {
        return;
    };
    cx.delete_found(target);
}

/// The commands that change the style of the text.
fn style_command(cx: &mut Cx<'_>, kind: EditKind, value: &str) -> bool {
    let change = match toggled(kind) {
        Some((prop, on)) => {
            // Style all of the selection unless all of it has the style.
            let (all, _) = cx.has_value(prop, on);
            let value = if all { prop.off() } else { on };
            StyleChange {
                prop,
                value: value.to_owned(),
            }
        }
        None => match valued(kind, value) {
            Some(change) => change,
            // An invalid color changes nothing (Chromium returns true).
            None => return kind != EditKind::FontSize,
        },
    };
    if change.prop == Prop::Link {
        if kind == EditKind::CreateLink && change.value.is_empty() {
            return false;
        }
        if cx.is_collapsed() {
            if kind == EditKind::Unlink {
                return false;
            }
            // The URL becomes the text, without the style of the next text
            // (measured).
            let url = change.value.clone();
            cx.typing = Typing::default();
            cx.insert_text(&url);
            let (Spot::Text(node, end), _) = cx.selection else {
                return true;
            };
            let from = end.saturating_sub(url.len());
            cx.selection = (Spot::Text(node, from), Spot::Text(node, end));
        }
    } else if cx.is_collapsed() {
        cx.typing.changes.retain(|c| c.prop != change.prop);
        cx.typing.changes.push(change);
        return true;
    }
    cx.apply_style(&change);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_font_sizes() {
        assert_eq!(font_size("5"), Some(5));
        assert_eq!(font_size("20px"), Some(7));
        assert_eq!(font_size("+1"), Some(4));
        assert_eq!(font_size("-9"), Some(1));
        assert_eq!(font_size("99999999999"), Some(7));
        assert_eq!(font_size("x"), None);
        assert_eq!(font_size_number("16px"), "3");
        assert_eq!(font_size_number("20px"), "4");
        assert_eq!(font_size_number("32px"), "6");
        assert_eq!(font_size_number("5"), "5");
    }
}
