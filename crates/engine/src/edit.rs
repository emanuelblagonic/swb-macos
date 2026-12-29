//! An editable text with a caret and a selection: the model of text
//! fields and text areas in pages, and of the browser's address bar.
//!
//! Positions are byte offsets at character boundaries; the caret moves
//! and deletes by grapheme clusters (user-perceived characters, UAX #29).
//! The selection is the range between `anchor` and `cursor`; the caret is
//! at `cursor`. Inserted text keeps tabs and drops other control
//! characters; a single-line text turns line breaks into spaces (as
//! Chromium does when text is pasted into a text field), a multi-line
//! text keeps them as `\n`. The maximum length counts UTF-16 code units,
//! as the HTML `maxlength` attribute does.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// An editable text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextEdit {
    text: String,
    cursor: usize,
    anchor: usize,
    multiline: bool,
    max_len: Option<usize>,
    /// True if a collapsed selection has the direction "backward"
    /// (`setSelectionRange(3, 3, 'backward')`); the direction of a range
    /// follows `anchor` and `cursor`.
    backward_caret: bool,
    history: TextHistory,
    /// The text that an input method composes: shown in the place of the
    /// selection, not part of the text.
    composed: String,
}

/// What a field shows while an input method composes text in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownText {
    /// The text with the composed text in the place of the selection.
    pub text: String,
    /// The place of the composed text (empty if there is none).
    pub composed: Range<usize>,
    /// The caret: after the composed text.
    pub caret: usize,
}

/// The most edits that the history of one text keeps.
const MAX_UNDO: usize = 200;

/// The most bytes of text that the history of one text keeps.
const MAX_UNDO_BYTES: usize = 1 << 20;

/// One edit of the user, for undo and redo.
#[derive(Clone, Debug)]
struct TextChange {
    /// The place, and the text there before and after the edit.
    at: usize,
    old: String,
    new: String,
    /// The anchor and the cursor before the edit.
    before: (usize, usize),
}

/// The edits that undo and redo take back and make again. It is no part of
/// the value: two texts that differ in it only are equal. The copies that
/// scripts read share it.
#[derive(Clone, Debug, Default)]
struct TextHistory(std::rc::Rc<TextChanges>);

#[derive(Clone, Debug, Default)]
struct TextChanges {
    undo: Vec<TextChange>,
    redo: Vec<TextChange>,
}

impl PartialEq for TextHistory {
    fn eq(&self, _: &TextHistory) -> bool {
        true
    }
}

impl Eq for TextHistory {}

impl TextHistory {
    /// Notes an edit: typed text and deletions that continue the edit before
    /// them join it.
    fn push(&mut self, change: TextChange) {
        let changes = std::rc::Rc::make_mut(&mut self.0);
        changes.redo.clear();
        if let Some(last) = changes.undo.last_mut()
            && last.takes(&change)
        {
            return;
        }
        changes.undo.push(change);
        let bytes = |c: &TextChange| c.old.len() + c.new.len();
        // Keep the last edits that fit.
        let mut total = 0;
        let kept = changes.undo.iter().rev().take(MAX_UNDO).take_while(|c| {
            total += bytes(c);
            total <= MAX_UNDO_BYTES
        });
        let old = changes.undo.len() - kept.count();
        changes.undo.drain(..old);
    }
}

impl TextChange {
    /// Joins `next` if it continues this edit.
    fn takes(&mut self, next: &TextChange) -> bool {
        let bytes = self.old.len() + self.new.len() + next.old.len() + next.new.len();
        if next.before.0 != next.before.1 || bytes > MAX_UNDO_BYTES / 4 {
            return false;
        }
        let end = self.at + self.new.len();
        if !self.new.is_empty() && next.old.is_empty() && next.at == end {
            // Typed text after typed text.
            self.new.push_str(&next.new);
            return true;
        }
        if self.new.is_empty() && next.new.is_empty() && !self.old.is_empty() {
            if next.at + next.old.len() == self.at {
                self.old.insert_str(0, &next.old);
                self.at = next.at;
                return true;
            }
            if next.at == self.at {
                self.old.push_str(&next.old);
                return true;
            }
        }
        false
    }
}

impl TextEdit {
    /// An empty single-line text.
    pub fn new() -> Self {
        TextEdit::default()
    }

    /// An empty text that keeps line breaks.
    pub fn multiline() -> Self {
        TextEdit {
            multiline: true,
            ..TextEdit::default()
        }
    }

    /// Sets the text that an input method composes; empty at the end of the
    /// composition. An insertion or a new text ends it too. Returns true if it
    /// changed.
    pub fn set_composed(&mut self, text: &str) -> bool {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        let changed = self.composed != text;
        self.composed = text;
        changed
    }

    /// Ends the composition and returns its text.
    pub(crate) fn take_composed(&mut self) -> String {
        std::mem::take(&mut self.composed)
    }

    /// Ends the composition and inserts its text. Returns true if there was one.
    pub fn keep_composed(&mut self) -> bool {
        let text = self.take_composed();
        !text.is_empty() && self.insert(&text)
    }

    /// The offset in the text of offset `shown` in what the field shows: a
    /// place in the composed text is the start of the selection.
    pub(crate) fn offset_of_shown(&self, shown: usize) -> usize {
        let range = self.selection();
        let end = range.start + self.composed.len();
        if self.composed.is_empty() || shown <= range.start {
            shown
        } else if shown < end {
            range.start
        } else {
            range.end + (shown - end)
        }
    }

    /// The text as a field shows it: `None` if nothing is composed.
    pub fn shown_composition(&self) -> Option<ShownText> {
        if self.composed.is_empty() {
            return None;
        }
        let range = self.selection();
        let mut text = self.text.clone();
        text.replace_range(range.clone(), &self.composed);
        let end = range.start + self.composed.len();
        Some(ShownText {
            text,
            composed: range.start..end,
            caret: end,
        })
    }

    /// Limits the length of typed and pasted text to `max` UTF-16 code
    /// units. Text that is already longer stays.
    pub fn set_max_len(&mut self, max: Option<usize>) {
        self.max_len = max;
    }

    /// The limit of typed and pasted text in UTF-16 code units.
    pub fn max_len(&self) -> Option<usize> {
        self.max_len
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the text and selects all of it.
    pub fn set_text(&mut self, text: &str) {
        self.replace_text(text);
        self.select_all();
    }

    /// Replaces the text without the length limit (a value set by the
    /// page, not typed) and puts the caret at the end.
    pub fn replace_text(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        self.composed.clear();
        self.cursor = self.text.len();
        self.anchor = self.cursor;
        self.backward_caret = false;
        self.history = TextHistory::default();
    }

    /// Replaces the range between two UTF-16 offsets (clamped, `start`
    /// above `end` collapses to `end`) with `text`, which the caller has
    /// cleaned; the selection is then at `end` of the new text. For
    /// `setRangeText`, which does not apply the maximum length.
    pub fn replace_range_utf16(&mut self, start: usize, end: usize, text: &str) {
        let end = end.min(self.len_utf16());
        let start = start.min(end);
        let (start, end) = (self.byte_offset(start), self.byte_offset(end));
        self.text.replace_range(start..end, text);
        self.cursor = start + text.len();
        self.anchor = self.cursor;
        self.backward_caret = false;
        self.history = TextHistory::default();
    }

    /// The length of the text in UTF-16 code units.
    pub fn len_utf16(&self) -> usize {
        utf16_len(&self.text)
    }

    /// The selection as offsets in UTF-16 code units.
    pub fn selection_utf16(&self) -> (usize, usize) {
        let range = self.selection();
        (
            utf16_len(&self.text[..range.start]),
            utf16_len(&self.text[..range.end]),
        )
    }

    /// True if the selection runs backward: the caret is before the other
    /// end, or the selection is empty and was set backward.
    pub fn is_backward(&self) -> bool {
        self.cursor < self.anchor || (self.cursor == self.anchor && self.backward_caret)
    }

    /// Selects the range between two offsets in UTF-16 code units, which
    /// are clamped to the text (an offset inside a surrogate pair moves
    /// back to its start, a departure from the HTML API); `start` above
    /// `end` collapses to `end`. With `backward` the caret is at `start`.
    /// <https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#set-the-selection-range>
    pub fn select_range_utf16(&mut self, start: usize, end: usize, backward: bool) {
        let end = end.min(self.len_utf16());
        let start = start.min(end);
        let (start, end) = (self.byte_offset(start), self.byte_offset(end));
        let (anchor, cursor) = if backward { (end, start) } else { (start, end) };
        self.anchor = anchor;
        self.cursor = cursor;
        self.backward_caret = backward && start == end;
    }

    /// The byte offset of the UTF-16 offset `units` (at most the length):
    /// the start of the character that contains it.
    fn byte_offset(&self, units: usize) -> usize {
        let mut seen = 0;
        for (i, c) in self.text.char_indices() {
            let next = seen + c.len_utf16();
            if next > units {
                return i;
            }
            seen = next;
        }
        self.text.len()
    }

    /// The caret position.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The selected range (may be empty).
    pub fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    /// The selected text.
    pub fn selected_text(&self) -> &str {
        self.text.get(self.selection()).unwrap_or("")
    }

    /// Selects the whole text.
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
    }

    /// Inserts text at the caret, replacing the selection. Line breaks
    /// become `\n` in a multi-line text and spaces in a single-line text;
    /// other control characters except tabs are dropped. The text is cut to
    /// the maximum length. Returns true if the text changed.
    pub fn insert(&mut self, s: &str) -> bool {
        self.composed.clear();
        let mut clean = self.cleaned(s);
        let range = self.selection();
        if let Some(max) = self.max_len {
            let kept = utf16_len(&self.text) - utf16_len(self.selected_text());
            truncate_utf16(&mut clean, max.saturating_sub(kept));
        }
        if clean.is_empty() && range.is_empty() {
            return false;
        }
        self.note(range.clone(), clean.clone(), (self.anchor, self.cursor));
        self.text.replace_range(range.clone(), &clean);
        self.cursor = range.start + clean.len();
        self.anchor = self.cursor;
        self.backward_caret = false;
        true
    }

    /// `s` as [`TextEdit::insert`] takes it, before the maximum length: line
    /// breaks become `\n` in a multi-line text and spaces in a single-line
    /// text; other control characters except tabs are dropped.
    pub(crate) fn cleaned(&self, s: &str) -> String {
        let line_break = if self.multiline { '\n' } else { ' ' };
        s.replace("\r\n", "\n")
            .chars()
            .map(|c| {
                if c == '\r' || c == '\n' {
                    line_break
                } else {
                    c
                }
            })
            .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
            .collect()
    }

    /// Deletes the selection, or the grapheme cluster before the caret.
    /// Returns true if the text changed.
    pub fn backspace(&mut self) -> bool {
        let before = (self.anchor, self.cursor);
        if self.selection().is_empty()
            && let Some(prev) = self.prev_boundary(self.cursor)
        {
            self.anchor = prev;
        }
        self.delete_selected(before)
    }

    /// Deletes the selection, or the grapheme cluster after the caret.
    /// Returns true if the text changed.
    pub fn delete(&mut self) -> bool {
        let before = (self.anchor, self.cursor);
        if self.selection().is_empty()
            && let Some(next) = self.next_boundary(self.cursor)
        {
            self.anchor = next;
        }
        self.delete_selected(before)
    }

    /// Deletes the selected text. Returns true if there was any.
    pub fn delete_selection(&mut self) -> bool {
        self.delete_selected((self.anchor, self.cursor))
    }

    /// [`TextEdit::delete_selection`] for an edit that began with the anchor
    /// and the cursor `before`.
    fn delete_selected(&mut self, before: (usize, usize)) -> bool {
        let range = self.selection();
        if range.is_empty() {
            return false;
        }
        self.note(range.clone(), String::new(), before);
        self.text.replace_range(range.clone(), "");
        self.cursor = range.start;
        self.anchor = range.start;
        true
    }

    /// Notes for undo that `range` becomes `new`.
    fn note(&mut self, range: Range<usize>, new: String, before: (usize, usize)) {
        self.history.push(TextChange {
            at: range.start,
            old: self.text.get(range).unwrap_or_default().to_owned(),
            new,
            before,
        });
    }

    /// True if there is an edit to take back.
    pub fn can_undo(&self) -> bool {
        !self.history.0.undo.is_empty()
    }

    /// True if there is an edit to make again.
    pub fn can_redo(&self) -> bool {
        !self.history.0.redo.is_empty()
    }

    /// Takes the last edit of the user back. Returns true if the text
    /// changed.
    pub fn undo(&mut self) -> bool {
        let Some(change) = std::rc::Rc::make_mut(&mut self.history.0).undo.pop() else {
            return false;
        };
        let done = self.exchange(change.at, &change.new, &change.old);
        if done {
            // The selection comes back as it was before the edit (measured in
            // Chromium 148 on Linux: also after a deletion). On macOS the
            // text that a caret deleted comes back selected (Chrome 159).
            let deleted = change.new.is_empty() && change.before.0 == change.before.1;
            let (anchor, cursor) = if cfg!(target_os = "macos") && deleted {
                (change.at, change.at + change.old.len())
            } else {
                change.before
            };
            (self.anchor, self.cursor) = (self.boundary(anchor), self.boundary(cursor));
            std::rc::Rc::make_mut(&mut self.history.0).redo.push(change);
        }
        done
    }

    /// Makes the last edit that undo took back again. Returns true if the
    /// text changed.
    pub fn redo(&mut self) -> bool {
        let Some(change) = std::rc::Rc::make_mut(&mut self.history.0).redo.pop() else {
            return false;
        };
        let done = self.exchange(change.at, &change.old, &change.new);
        if done {
            self.move_to(change.at + change.new.len(), false);
            std::rc::Rc::make_mut(&mut self.history.0).undo.push(change);
        }
        done
    }

    /// Replaces `old` at `at` with `new`, if it is there.
    fn exchange(&mut self, at: usize, old: &str, new: &str) -> bool {
        let range = at..at + old.len();
        if self.text.get(range.clone()) != Some(old) {
            self.history = TextHistory::default();
            return false;
        }
        self.text.replace_range(range, new);
        self.backward_caret = false;
        true
    }

    /// Moves the caret one grapheme cluster left; extends the selection if
    /// `select`. Without `select`, a selection collapses to its start.
    pub fn left(&mut self, select: bool) {
        let target = if !select && !self.selection().is_empty() {
            self.selection().start
        } else {
            self.prev_boundary(self.cursor).unwrap_or(self.cursor)
        };
        self.move_to(target, select);
    }

    /// Moves the caret one grapheme cluster right.
    pub fn right(&mut self, select: bool) {
        let target = if !select && !self.selection().is_empty() {
            self.selection().end
        } else {
            self.next_boundary(self.cursor).unwrap_or(self.cursor)
        };
        self.move_to(target, select);
    }

    /// Moves the caret to the start of the previous word.
    pub fn word_left(&mut self, select: bool) {
        let target = self
            .text
            .get(..self.cursor)
            .and_then(|before| {
                before
                    .split_word_bound_indices()
                    .rev()
                    .find(|(_, w)| w.chars().any(char::is_alphanumeric))
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);
        self.move_to(target, select);
    }

    /// Moves the caret to the end of the next word.
    pub fn word_right(&mut self, select: bool) {
        let target = self
            .text
            .get(self.cursor..)
            .and_then(|after| {
                after
                    .split_word_bound_indices()
                    .find(|(_, w)| w.chars().any(char::is_alphanumeric))
                    .map(|(i, w)| self.cursor + i + w.len())
            })
            .unwrap_or(self.text.len());
        self.move_to(target, select);
    }

    /// Moves the caret to the start of the line (the text for a
    /// single-line text).
    pub fn home(&mut self, select: bool) {
        let start = self.line_start(self.cursor);
        self.move_to(start, select);
    }

    /// Moves the caret to the end of the line.
    pub fn end(&mut self, select: bool) {
        let end = self.line_end(self.cursor);
        self.move_to(end, select);
    }

    /// Moves the caret to the start of the text.
    pub fn text_start(&mut self, select: bool) {
        self.move_to(0, select);
    }

    /// Moves the caret to the end of the text.
    pub fn text_end(&mut self, select: bool) {
        self.move_to(self.text.len(), select);
    }

    /// Moves the caret to the same column (in characters) of the previous
    /// line, or to the start of the text on the first line. Lines are
    /// separated by `\n` (wrapped lines count as one).
    pub fn line_up(&mut self, select: bool) {
        let start = self.line_start(self.cursor);
        if start == 0 {
            self.move_to(0, select);
            return;
        }
        let column = self.text[start..self.cursor].chars().count();
        let prev_start = self.line_start(start - 1);
        let target = self.column_in_line(prev_start, column);
        self.move_to(target, select);
    }

    /// Moves the caret to the same column of the next line, or to the end
    /// of the text on the last line.
    pub fn line_down(&mut self, select: bool) {
        let end = self.line_end(self.cursor);
        if end >= self.text.len() {
            self.move_to(self.text.len(), select);
            return;
        }
        let column = self.text[self.line_start(self.cursor)..self.cursor]
            .chars()
            .count();
        let target = self.column_in_line(end + 1, column);
        self.move_to(target, select);
    }

    /// Selects the word (or run of spaces or punctuation) at `pos`.
    pub fn select_word_at(&mut self, pos: usize) {
        if let Some(word) = word_at(&self.text, pos) {
            self.anchor = word.start;
            self.cursor = word.end;
        }
    }

    /// Moves the caret to `pos` (clamped to a character boundary);
    /// extends the selection if `select`.
    pub fn move_to(&mut self, pos: usize, select: bool) {
        let pos = self.boundary(pos);
        self.cursor = pos;
        self.backward_caret = false;
        if !select {
            self.anchor = pos;
        }
    }

    /// `pos` clamped to the text and moved back to a character boundary.
    fn boundary(&self, pos: usize) -> usize {
        self.text.floor_char_boundary(pos.min(self.text.len()))
    }

    /// The start of the grapheme cluster before `pos`.
    fn prev_boundary(&self, pos: usize) -> Option<usize> {
        previous_grapheme(&self.text, pos)
    }

    /// The end of the grapheme cluster after `pos`.
    fn next_boundary(&self, pos: usize) -> Option<usize> {
        next_grapheme(&self.text, pos)
    }

    fn line_start(&self, pos: usize) -> usize {
        if !self.multiline {
            return 0;
        }
        self.text
            .get(..pos)
            .and_then(|before| before.rfind('\n'))
            .map_or(0, |i| i + 1)
    }

    fn line_end(&self, pos: usize) -> usize {
        if !self.multiline {
            return self.text.len();
        }
        self.text
            .get(pos..)
            .and_then(|after| after.find('\n'))
            .map_or(self.text.len(), |i| pos + i)
    }

    /// The position `column` characters into the line that starts at
    /// `start`, or its end.
    fn column_in_line(&self, start: usize, column: usize) -> usize {
        let end = self.line_end(start);
        self.text[start..end]
            .char_indices()
            .nth(column)
            .map_or(end, |(i, _)| start + i)
    }
}

/// The byte range of the word (or run of spaces or punctuation) at byte
/// offset `pos` of `text`, by the word boundaries of UAX #29; the last
/// word if `pos` is at or after the end. `None` for an empty text.
pub(crate) fn word_at(text: &str, pos: usize) -> Option<Range<usize>> {
    let (start, word) = text
        .split_word_bound_indices()
        .find(|(start, word)| pos < start + word.len())
        .or_else(|| text.split_word_bound_indices().next_back())?;
    Some(start..start + word.len())
}

/// The length of `s` in UTF-16 code units.
fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Cuts `s` to at most `max` UTF-16 code units, at a character boundary.
fn truncate_utf16(s: &mut String, max: usize) {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        units += c.len_utf16();
        if units > max {
            s.truncate(i);
            return;
        }
    }
}

/// The start of the grapheme cluster of `text` before the byte `at` (also used by the
/// editor of editable content).
pub(crate) fn previous_grapheme(text: &str, at: usize) -> Option<usize> {
    let cluster = text.get(..at)?.graphemes(true).next_back()?;
    Some(at - cluster.len())
}

/// The end of the grapheme cluster of `text` after the byte `at`.
pub(crate) fn next_grapheme(text: &str, at: usize) -> Option<usize> {
    let cluster = text.get(at..)?.graphemes(true).next()?;
    Some(at + cluster.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_text_is_not_part_of_the_text() {
        let mut edit = TextEdit::new();
        edit.replace_text("aščb");
        edit.select_range_utf16(1, 3, false);
        assert_eq!(edit.shown_composition(), None);
        assert!(edit.set_composed("ni\u{0}h"));
        assert!(!edit.set_composed("nih"));
        let shown = ShownText {
            text: "anihb".to_owned(),
            composed: 1..4,
            caret: 4,
        };
        assert_eq!(edit.shown_composition(), Some(shown));
        assert_eq!(edit.text(), "aščb");
        edit.insert("你");
        assert_eq!(edit.text(), "a你b");
        assert_eq!(edit.shown_composition(), None);
        edit.set_composed("x");
        edit.replace_text("new");
        assert_eq!(edit.shown_composition(), None);
        assert!(!edit.keep_composed());
        edit.select_range_utf16(1, 2, false);
        edit.set_composed("xyz");
        // Shown: "nxyzw".
        let offsets: Vec<usize> = (0..6).map(|shown| edit.offset_of_shown(shown)).collect();
        assert_eq!(offsets, [0, 1, 1, 1, 2, 3]);
        assert!(edit.keep_composed());
        assert_eq!(edit.text(), "nxyzw");
    }

    #[test]
    fn undo_and_redo_join_typing_and_deletions() {
        let mut edit = TextEdit::new();
        for c in ["a", "b", "c"] {
            edit.insert(c);
        }
        edit.backspace();
        edit.backspace();
        assert_eq!(edit.text(), "a");
        assert!(edit.undo());
        // The caret is where it was before the deletions (Chromium 148 on
        // Linux); on macOS the deleted text is selected (Chrome 159).
        let selection = if cfg!(target_os = "macos") {
            1..3
        } else {
            3..3
        };
        assert_eq!((edit.text(), edit.selection()), ("abc", selection));
        assert!(edit.undo());
        assert_eq!((edit.text(), edit.can_undo()), ("", false));
        assert!(edit.redo() && edit.redo());
        assert_eq!((edit.text(), edit.cursor()), ("a", 1));
        assert!(!edit.redo());
        // A selection that was replaced comes back selected.
        edit.select_all();
        edit.insert("xy");
        assert!(edit.undo());
        assert_eq!((edit.text(), edit.selection()), ("a", 0..1));
        // A value that a script sets ends the history.
        edit.replace_text("new");
        assert!(!edit.undo() && !edit.can_redo());
    }

    #[test]
    fn the_history_of_a_text_is_bounded() {
        let mut edit = TextEdit::new();
        for i in 0..2 * MAX_UNDO {
            edit.insert("x");
            edit.move_to(0, false);
            assert!(edit.history.0.undo.len() <= MAX_UNDO, "{i}");
        }
        let big = "y".repeat(MAX_UNDO_BYTES / 2 + 1);
        for _ in 0..3 {
            edit.select_all();
            edit.insert(&big);
        }
        assert!(edit.history.0.undo.len() <= 1);
    }

    #[test]
    fn selections_in_utf16_units() {
        let mut f = TextEdit::new();
        f.replace_text("a\u{1F600}b");
        assert_eq!(f.len_utf16(), 4);
        f.select_range_utf16(1, 3, false);
        assert_eq!(f.selected_text(), "\u{1F600}");
        assert_eq!(f.selection_utf16(), (1, 3));
        // Start above end collapses to end; offsets are clamped.
        f.select_range_utf16(3, 1, false);
        assert_eq!(f.selection_utf16(), (1, 1));
        f.select_range_utf16(0, 99, true);
        assert_eq!(f.selection_utf16(), (0, 4));
        assert!(f.is_backward());
        // A collapsed backward selection stays backward until the caret moves.
        f.select_range_utf16(3, 3, true);
        assert!(f.is_backward());
        f.right(false);
        assert!(!f.is_backward());
        // An offset inside a surrogate pair moves back to its start.
        f.select_range_utf16(2, 2, false);
        assert_eq!(f.cursor(), 1);
        f.replace_range_utf16(1, 3, "xy");
        assert_eq!(f.text(), "axyb");
        assert_eq!(f.selection_utf16(), (3, 3));
    }

    #[test]
    fn typing_replaces_selection() {
        let mut f = TextEdit::new();
        f.set_text("https://old/");
        f.insert("new.example");
        assert_eq!(f.text(), "new.example");
        assert_eq!(f.cursor(), 11);
    }

    #[test]
    fn editing_and_movement() {
        let mut f = TextEdit::new();
        f.insert("abč");
        f.left(false);
        f.backspace();
        assert_eq!(f.text(), "ač");
        f.end(false);
        f.left(true);
        assert_eq!(f.selection(), 1..3);
        f.delete();
        assert_eq!(f.text(), "a");
        f.home(false);
        f.delete();
        assert_eq!(f.text(), "");
        assert!(!f.backspace());
        assert_eq!(f.text(), "");
    }

    #[test]
    fn line_breaks_and_control_characters() {
        let mut f = TextEdit::new();
        f.insert("a\nb\r\nc\td\u{7}");
        assert_eq!(f.text(), "a b c\td");
        let mut m = TextEdit::multiline();
        m.insert("a\r\nb\rc\u{0}");
        assert_eq!(m.text(), "a\nb\nc");
    }

    #[test]
    fn the_caret_moves_by_grapheme_clusters() {
        let mut f = TextEdit::new();
        f.insert("a\u{1F44D}\u{1F3FD}e\u{301}b");
        f.left(false);
        f.left(false);
        assert_eq!(&f.text()[f.cursor()..], "e\u{301}b");
        f.left(false);
        assert_eq!(f.cursor(), 1);
        f.delete();
        assert_eq!(f.text(), "ae\u{301}b");
        f.right(false);
        f.backspace();
        assert_eq!(f.text(), "ab");
    }

    #[test]
    fn maximum_length_counts_utf16_units() {
        let mut f = TextEdit::new();
        f.set_max_len(Some(3));
        f.insert("ab😀c");
        // The emoji is two UTF-16 units: it does not fit after "ab".
        assert_eq!(f.text(), "ab");
        f.select_all();
        f.insert("😀xyz");
        assert_eq!(f.text(), "😀x");
        assert!(!f.insert("q"));
    }

    #[test]
    fn words_and_lines() {
        let mut f = TextEdit::multiline();
        f.insert("one two\nthree four");
        f.word_left(false);
        assert_eq!(&f.text()[f.cursor()..], "four");
        f.word_left(true);
        assert_eq!(f.selected_text(), "three ");
        f.move_to(11, false);
        f.line_up(false);
        assert_eq!(f.cursor(), 3);
        f.line_down(false);
        assert_eq!(f.cursor(), 11);
        f.home(false);
        assert_eq!(f.cursor(), 8);
        f.word_right(false);
        assert_eq!(f.cursor(), 13);
        f.select_word_at(1);
        assert_eq!(f.selected_text(), "one");
        f.text_start(false);
        f.line_up(false);
        assert_eq!(f.cursor(), 0);
        f.text_end(false);
        f.line_down(false);
        assert_eq!(f.cursor(), f.text().len());
    }
}
