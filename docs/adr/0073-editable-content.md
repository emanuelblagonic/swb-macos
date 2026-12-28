# ADR 0073: Editable content

- Status: accepted (M27 step 4: sections 1 to 6, the core; steps 5 and 6 add sections)
- Date: 2026-12-28
- Applies to: `crates/engine/src/editing/`, `crates/engine/src/page/editing.rs`,
  `crates/engine/src/edit.rs` (the history of text controls), `crates/web/src/editing/`,
  `swb_dom::Document::editing_host`, `swb_web::EngineHost` (the methods of edits),
  `swb_paint::CaretRect`
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commit `7fc3005c` (its ADR 0168,
  sections 1 to 5), as at `71049cec`. The values are those of Chromium 148 on Linux.

## Context

`contenteditable` reflected its attribute, but nothing could be edited in it. Mail, comment
fields, chats and the editors of web sites (ProseMirror, Lexical, Slate, Quill) need a caret in
the content, typing with `beforeinput` and `input`, `document.execCommand` and undo.

No standard says exactly what an edit does to the document. The
[execCommand draft](https://w3c.github.io/editing/docs/execCommand/) is a description that no
browser follows; [Input Events 2](https://w3c.github.io/input-events/) gives the events, not the
changes. Editors are tested in Chromium and correct what it does. So swb follows Chromium,
measured from outside: markup with a selection, keys and commands, the markup afterwards, the
events with their ranges. The probe files `tools/probes/editing-typing.json`,
`editing-hosts.json`, `editing-events.json` and `editing-focus.json` hold the cases; the values
of Chromium 148 are in `crates/engine/tests/editing/`.

## Decision

### 1. The editor is a part of the engine

`crates/engine/src/editing/` works on the state of one document (`DocumentState`): the DOM, the
computed styles and, for lines, the layout. It does not know scripts, keys or windows.

| Module | Content |
|--------|---------|
| `flow` | The *view* of editable content: paragraphs, their visible text, the place of the caret in it. |
| `lines` | The lines of a paragraph in the layout, the mark of the caret. |
| `cx`, `edits` | The context of one edit; the only place that changes the DOM. |
| `insert`, `delete`, `block`, `style` | The edits (`style`: the formatting that typing carries; the formatting commands are M27 step 5). |
| `undo` | The history of hosts. |
| `commands`, `controls` | The entry points: `DocumentState::edit` for hosts and for text controls. |

The formatting variants of `EditKind`, `style.rs`, `EditSettings` and `StyleDeclarations::retain`
are code of step 5 (the `execCommand` formatting commands): no script reaches them yet, and
their tests come with that step.

A *paragraph* is a run of inline content between the edges of blocks, `<br>` and preserved line
breaks. The edits work on the visible text of paragraphs (collapsed white space is not in it),
and turn an offset in it into a boundary point as Chromium does. A paragraph is read from the
place of the selection outwards, so a key does not walk the document: its time depends on the
paragraph and on the depth of the tree.

### 2. One mutation path

`edits::Edits` calls only the public change functions of `swb_dom::Document`, as scripts do.
Live ranges, the mutation records, style invalidation and the layout see an edit as they see a
script. `Edits` records the inverse of each change for undo. There is no second way to change the
DOM.

An edit is one call without scripts in it. Reactions of custom elements run after it
(`ce::scope`), then the microtasks. So no listener sees or changes a half-made edit, and the
editor needs no check after each step.

### 3. The editing host

`Document::editing_host(node)` gives the topmost ancestor of the unbroken run of editable
ancestors (HTML "editing host"), and whether it is plain text (`plaintext-only`). In design mode
it is the body. The selection must have both ends in the same host. A host is focusable. The
caret goes into it when it gets the focus, unless the selection is in it already; a script that
puts the selection into a host gives it the focus (measured in Chromium 148,
`tools/probes/editing-focus.json`).

The style sheet of the browser gives `overflow-wrap: break-word` to hosts and `white-space:
pre-wrap` to `plaintext-only`.

### 4. The caret

The caret is a display list item (`swb_paint::CaretRect`, a rectangle relative to the fragment
that shows it): a collapsed selection in the host that has the focus (or that contains the
focused element), 1 CSS px wide, as high as the line, in the text color, without blinking.
Chromium's screenshots hide the caret, so the test checks the rectangle (the colors of the
caret in a rendering). `caret-color` has no computed value in swb yet (backlog); the caret has
the color of the text. The caret scrolls into view after an edit (`reveal_caret`).

### 5. The events

An edit of the user is one task of the script runtime (`ScriptRuntime::user_edit`):
`beforeinput` at the host (cancelable, `inputType`, `data`, `getTargetRanges()` as `StaticRange`
objects), `textInput` for inserted text, the edit, `input`; then the microtasks
(`MutationObserver`); `selectionchange` in its own task. A canceled event ends it. The edit works
on the selection that is there after the listeners. If they removed the host or moved the
selection out of it, nothing happens. Without scripts the page calls the engine directly.

`execCommand` fires only `input`, synchronously. A command from a listener of another command
returns false. It returns false where nothing is editable. The core commands are `insertText`,
`delete`, `forwardDelete`, `insertParagraph`, `insertLineBreak`, `undo` and `redo`; the others
are not supported yet (M27 step 5), and the `queryCommand*` methods answer for the core only.

The keys are those of Linux: characters, Enter, Shift+Enter, Backspace, Delete, Ctrl+Backspace
and Ctrl+Delete (by words), Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y. Chromium sends `keydown` for the
modifier before the key; a page of swb gets the key only. The arrows and Home and End keep the
behavior of the page (M27 step 6).

### 6. Undo

The history of a document has *units*: the changes of one edit, the host, the selection before
and after. Typing joins into one unit, so do deletions with one key; Enter is its own unit. Undo
takes back the last unit of the host and restores the selection from before the edit (measured:
Chromium 148 does not select the text that comes back). A script can change the document between
two edits: an inverse change that no longer fits is left out, the others are made. The history
keeps at most 1000 units and 8 MiB, the oldest go first. Text controls have their own history
(`TextEdit`: 200 units, 1 MiB), with Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y and the input types
`historyUndo` and `historyRedo`.

## Departures from Chromium

`crates/engine/tests/editing/departures.json` has the cases with the reasons. In short:

- swb does not make trees that HTML does not allow: an item that leaves a nested list goes into
  the outer list; a heading or a paragraph goes into the list item.
- Typing in an empty block without a line (`<p></p>`) puts the text in it; Chromium types
  nothing or in the next block.
- A deletion that starts after a line break leaves the line above alone.
- A deletion takes exactly what is selected. Chromium deletes nothing, or more than the
  selection, if an end is between two blocks with `contenteditable="false"`.
- Backspace at the start of a paragraph after a table joins it to the last cell (Chromium 148
  leaves it after the table).
- In plain text hosts Chromium makes a text node for each typed line break; swb keeps one node,
  so the paths of the selection differ.
- The empty `<span>` and some `font-family` values differ as listed.
- `execCommand` supports the core commands only; `queryCommandSupported` is false for the others.

## Consequences

- The size of a paragraph is the cost of a key in the editor, not the size of the document. The
  layout after the edit costs what it costs after the same change by a script.
- A command on a whole selection is one call that the time limit of scripts cannot stop, so its
  cost may grow only with the size of the selection. The selection is out of the live ranges
  while an edit runs (`Document::park_selection`), except if a script holds its `Range`.
- Each new rule of Chromium needs a measured case first.
