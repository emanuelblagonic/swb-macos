//! The edits of a document: where an edit acts, what it would delete, its
//! run, and the answers to the queries.

use swb_dom::{Boundary, EditingHost, LiveRange, NodeId};
use swb_web::{EditKind, EditOutcome, EditSettings, EditState, EditTarget, EditUnit};

use super::cx::{Cx, Spot, Typing};
use super::delete::{Target, Unit as Amount};
use super::edits::Edits;
use super::flow::around;
use super::lines;
use super::style::{Prop, StyleChange};
use super::undo::{Ends, Unit, UnitKind, valid};
use super::{CaretPoint, Editor, block, clean};
use crate::document::DocumentState;

/// The longest markup that a command or a paste inserts, in bytes.
const MAX_MARKUP: usize = 16 << 20;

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

    /// Brings the styles up to date without a frame.
    fn flush_styles(&mut self) {
        let outer = std::mem::replace(&mut self.in_query, true);
        self.update_style();
        self.in_query = outer;
    }

    /// The context of an edit in `host` with the current selection.
    fn edit_cx(&mut self, host: EditingHost) -> Option<Cx<'_>> {
        let s = self.dom.selection()?;
        let typing = match &self.editor.typing {
            Some((at, typing)) if s.range.is_collapsed() && *at == s.range.start => typing.clone(),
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
            root: host.node,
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

    /// The part of the deletion `unit` that needs the layout: the end of the
    /// line.
    fn amount(&mut self, host: EditingHost, unit: EditUnit, forward: bool) -> Amount {
        match unit {
            EditUnit::Character => Amount::Character,
            EditUnit::Word => Amount::Word,
            EditUnit::Line => {
                self.unnoted_layout_flush();
                let end = self.edit_cx(host).and_then(|cx| cx.caret());
                let end = end.and_then(|place| self.line_ends(host.node, true, &place));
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
                        range.end = places.1.boundary(dom);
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
        if value.len() > MAX_MARKUP {
            log::warn!("an edit with {} bytes of text is not made", value.len());
            return EditOutcome::default();
        }
        if matches!(kind, EditKind::Undo | EditKind::Redo) {
            let changed = self.step_history(host.node, kind == EditKind::Redo);
            return EditOutcome {
                handled: true,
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
            return EditOutcome::default();
        };
        let ends: Ends = (before.anchor(), before.focus());
        if kind == EditKind::Compose && self.is_composed(before.range, value) {
            // The text is there already: the document does not change (Chrome).
            self.editor.typed = Some((before.range.start, before.range.end));
            self.put_selection((before.range.end, before.range.end), false);
            return EditOutcome {
                handled: true,
                changed: true,
                text: None,
            };
        }
        let Some(mut cx) = self.edit_cx(host) else {
            return EditOutcome::default();
        };
        let parked = cx.edits.park_selection();
        let had = cx.typing.clone();
        let mut undo_ends = ends;
        let handled = perform(&mut cx, kind, value, amount, fragment, &mut undo_ends);
        let typing = std::mem::take(&mut cx.typing);
        let (start, end) = cx.range();
        let typed_from = cx.typed_from.map(|spot| spot.boundary(cx.dom()));
        let ops = cx.edits.into_ops();
        let changed = !ops.is_empty();
        if parked {
            // If the DOM changed, `finish_edit` replaces it.
            self.dom.unpark_selection(before.range);
        }
        if changed {
            self.finish_edit(kind, host.node, (ends, undo_ends), (start, end), ops);
        } else if handled && typing == had && (start, end) != (before.range.start, before.range.end)
        {
            self.put_selection((start, end), false);
        }
        self.editor.typed = typed_from.map(|from| (from, end));
        let caret = (start == end).then_some(start);
        self.editor.typing = caret
            .filter(|_| !typing.is_empty())
            .map(|caret| (caret, typing));
        EditOutcome {
            handled,
            changed,
            text: None,
        }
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

    /// After the changes `ops`: the selection, the history, the scroll to the
    /// caret.
    fn finish_edit(
        &mut self,
        kind: EditKind,
        host: NodeId,
        (began, before): (Ends, Ends),
        (start, end): (Boundary, Boundary),
        ops: Vec<super::edits::Op>,
    ) {
        let formats = !matches!(
            kind,
            EditKind::InsertText
                | EditKind::Paste
                | EditKind::PasteHtml
                | EditKind::Delete { .. }
                | EditKind::Cut
        );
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

    fn put_selection(&mut self, (start, end): (Boundary, Boundary), backward: bool) {
        self.dom
            .set_selection(Some(LiveRange { start, end }), backward, true);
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
        let start = Boundary::new(host, 0);
        let ends = ends.or(parked.map(|_| (start, start)));
        if let Some(before) = parked {
            // `set_selection` replaces it, and reports the change.
            self.dom.unpark_selection(before.range);
        }
        if let Some((anchor, focus)) = ends {
            self.set_selection(Some(crate::selection::Selection::new(anchor, focus)));
        }
        self.editor.history.put(unit, !redo);
        self.editor.history.close();
        self.editor.typing = None;
        self.editor.composition = None;
        self.script_requests.reveal_caret = true;
        true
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
            EditKind::Cut | EditKind::Unlink | EditKind::RemoveFormat => range && !host.plain,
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

    /// `queryCommandState` and `queryCommandValue` for an edit.
    pub(crate) fn state_of_edit(&mut self, kind: EditKind) -> EditState {
        let Some(host) = self
            .selected_host()
            .filter(|_| self.edited_control().is_none())
        else {
            return EditState::default();
        };
        self.flush_styles();
        let Some(cx) = self.edit_cx(host) else {
            return EditState::default();
        };
        let flag = |on: bool| EditState {
            on,
            value: on.to_string(),
        };
        if let Some((prop, on)) = toggled(kind) {
            return flag(cx.current_value(prop) == on);
        }
        let text = |value: String| EditState { on: false, value };
        match kind {
            EditKind::OrderedList => flag(cx.in_list("ol")),
            EditKind::UnorderedList => flag(cx.in_list("ul")),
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
            | EditKind::JustifyFull => {
                let block = cx.caret().map_or(cx.root, |p| p.paragraph.block);
                let own = cx.alignment_of(block);
                EditState {
                    on: Some(own) == alignment(kind),
                    value: own.to_owned(),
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
            root: point.host,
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
        // The caret must not lag behind the typing.
        let motion = swb_web::ScrollMotion::Instant;
        self.reveal(node, mark.rect, nearest, nearest, motion)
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
        EditKind::JustifyLeft => "left",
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

/// Makes the edit. Returns whether it applies here; `ends` becomes the
/// selection that undo sets.
fn perform(
    cx: &mut Cx<'_>,
    kind: EditKind,
    value: &str,
    amount: Amount,
    fragment: Option<NodeId>,
    ends: &mut Ends,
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
        EditKind::Delete { forward, .. } => delete(cx, amount, forward, ends),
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

fn delete(cx: &mut Cx<'_>, amount: Amount, forward: bool, ends: &mut Ends) {
    if cx.delete_selection() {
        return;
    }
    let Some(target) = cx.delete_target(amount, forward) else {
        return;
    };
    // Undo selects what comes back.
    if let Target::Range(places) = &target {
        let end = if forward { &places.1 } else { &places.0 };
        ends.1 = end.boundary(cx.dom());
    }
    cx.delete_found(target);
}

/// The commands that change the style of the text.
fn style_command(cx: &mut Cx<'_>, kind: EditKind, value: &str) -> bool {
    let change = match toggled(kind) {
        Some((prop, on)) => {
            let old = cx.current_value(prop);
            let value = if old == on { prop.off() } else { on };
            StyleChange {
                prop,
                value: value.to_owned(),
            }
        }
        None => match valued(kind, value) {
            Some(change) => change,
            // An invalid color changes nothing (Chrome returns true).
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
            // The URL becomes the text (Chrome).
            let url = change.value.clone();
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
