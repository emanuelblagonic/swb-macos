//! Editing (ADR 0073): what the bindings and the engine say to each other
//! about it, and the script's side: `document.execCommand` and its queries
//! ([`commands`]), the events of the user's edits ([`user`]), `DataTransfer`
//! ([`data_transfer`]).
//!
//! - <https://w3c.github.io/editing/docs/execCommand/>
//! - <https://w3c.github.io/input-events/>
//!
//! The engine changes the document ([`crate::EngineHost::run_edit`]): it has
//! the styles and the layout that an edit reads. An edit is one call; no
//! script runs in it (the reactions of custom elements run after it).

pub(crate) mod commands;
pub(crate) mod data_transfer;
mod transfer_items;
pub(crate) mod user;

use swb_dom::NodeId;

/// How much a deletion takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditUnit {
    /// A character (a grapheme cluster).
    Character,
    /// To the end of a word.
    Word,
    /// To the end of the line (Command on macOS).
    Line,
}

/// An edit. Its value is a string beside it: the text, the markup, the color,
/// the URL, the element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs, reason = "the names are those of the commands")]
pub enum EditKind {
    InsertText,
    InsertHtml,
    /// Pasted text.
    Paste,
    /// Pasted markup: it loses scripts and event handlers.
    PasteHtml,
    InsertParagraph,
    InsertLineBreak,
    Delete {
        /// How much.
        unit: EditUnit,
        /// Delete, not Backspace.
        forward: bool,
    },
    /// The deletion of a cut.
    Cut,
    Bold,
    Italic,
    Underline,
    StrikeThrough,
    Subscript,
    Superscript,
    ForeColor,
    BackColor,
    FontName,
    FontSize,
    CreateLink,
    Unlink,
    RemoveFormat,
    FormatBlock,
    OrderedList,
    UnorderedList,
    Indent,
    Outdent,
    JustifyLeft,
    JustifyCenter,
    JustifyRight,
    JustifyFull,
    /// `justifyNone`: the same as `justifyLeft`, but never the state.
    JustifyNone,
    HorizontalRule,
    Image,
    Undo,
    Redo,
    /// The text of a composition: it replaces the text of the step before.
    Compose,
}

impl EditKind {
    /// True for the edits of typed, pasted, composed or deleted text: not a
    /// command that changes the format or the structure.
    pub fn is_plain_edit(self) -> bool {
        matches!(
            self,
            EditKind::InsertText
                | EditKind::Paste
                | EditKind::PasteHtml
                | EditKind::Compose
                | EditKind::Delete { .. }
                | EditKind::Cut
        )
    }

    /// `inputType` of the events (Input Events Level 2, "Interface
    /// `InputEvent`"); empty for the commands that have none (as in Chromium).
    pub fn input_type(self) -> &'static str {
        match self {
            EditKind::InsertText => "insertText",
            EditKind::Paste | EditKind::PasteHtml => "insertFromPaste",
            EditKind::InsertParagraph => "insertParagraph",
            EditKind::InsertLineBreak => "insertLineBreak",
            EditKind::Delete { unit, forward } => match (unit, forward) {
                (EditUnit::Character, false) => "deleteContentBackward",
                (EditUnit::Character, true) => "deleteContentForward",
                (EditUnit::Word, false) => "deleteWordBackward",
                (EditUnit::Word, true) => "deleteWordForward",
                (EditUnit::Line, false) => "deleteSoftLineBackward",
                (EditUnit::Line, true) => "deleteSoftLineForward",
            },
            EditKind::Cut => "deleteByCut",
            EditKind::Bold => "formatBold",
            EditKind::Italic => "formatItalic",
            EditKind::Underline => "formatUnderline",
            EditKind::StrikeThrough => "formatStrikeThrough",
            EditKind::Subscript => "formatSubscript",
            EditKind::Superscript => "formatSuperscript",
            EditKind::RemoveFormat => "formatRemove",
            EditKind::CreateLink => "insertLink",
            EditKind::OrderedList => "insertOrderedList",
            EditKind::UnorderedList => "insertUnorderedList",
            EditKind::Indent => "formatIndent",
            EditKind::Outdent => "formatOutdent",
            EditKind::JustifyLeft | EditKind::JustifyNone => "formatJustifyLeft",
            EditKind::JustifyCenter => "formatJustifyCenter",
            EditKind::JustifyRight => "formatJustifyRight",
            EditKind::JustifyFull => "formatJustifyFull",
            EditKind::Undo => "historyUndo",
            EditKind::Redo => "historyRedo",
            EditKind::Compose => "insertCompositionText",
            EditKind::InsertHtml
            | EditKind::ForeColor
            | EditKind::BackColor
            | EditKind::FontName
            | EditKind::FontSize
            | EditKind::Unlink
            | EditKind::FormatBlock
            | EditKind::HorizontalRule
            | EditKind::Image => "",
        }
    }

    /// True if `data` of the events is the value of the edit.
    pub(crate) fn has_data(self) -> bool {
        matches!(
            self,
            EditKind::InsertText | EditKind::Compose | EditKind::CreateLink
        )
    }
}

/// What an edit would change now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditTarget {
    /// The editing host, or the text control.
    pub node: NodeId,
    /// True for a text control.
    pub control: bool,
    /// `contenteditable="plaintext-only"`.
    pub plain: bool,
}

/// What an edit did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditOutcome {
    /// The edit applies here: `execCommand` returns true.
    pub handled: bool,
    /// The document or the value changed: `input` follows.
    pub changed: bool,
    /// The text that a text control took from markup: the data of `input`.
    pub text: Option<String>,
}

/// The answer to `queryCommandState` and `queryCommandValue`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditState {
    /// The state: all of the selection has the style.
    pub on: bool,
    /// Some of the selection has the style, not all of it
    /// (`queryCommandIndeterm`).
    pub mixed: bool,
    /// The value.
    pub value: String,
}

/// The settings that `styleWithCSS` and `defaultParagraphSeparator` change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditSettings {
    /// `styleWithCSS`: style attributes instead of elements.
    pub css: bool,
    /// The element of a new paragraph: `div` or `p`.
    pub separator: &'static str,
}

/// How far `Selection.modify` and the caret keys go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs, reason = "the names are those of the granularities")]
pub enum SelectionStep {
    Character,
    Word,
    Sentence,
    Line,
    Paragraph,
    LineBoundary,
    SentenceBoundary,
    ParagraphBoundary,
    DocumentBoundary,
}

/// A step of a composition (dead keys, the accent menu, input methods).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompositionStep {
    /// The text is now this.
    Update(String),
    /// The composition ends with this text.
    Commit(String),
    /// The composition ends without a new text.
    Cancel,
    /// The composition ends and the text that it shows stays: the focus left.
    /// The text is the one of the last update.
    Finish(String),
}
