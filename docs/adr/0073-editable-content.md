# ADR 0073: Editable content

- Status: accepted (M27 step 4: sections 1 to 6, the core; step 5: sections 7 to 9, the commands and
  the queries; step 6 adds sections)
- Date: 2026-12-28
- Applies to: `crates/engine/src/editing/`, `crates/engine/src/page/editing.rs`,
  `crates/engine/src/edit.rs` (the history of text controls), `crates/web/src/editing/`,
  `swb_dom::Document::editing_host`, `swb_web::EngineHost` (the methods of edits),
  `swb_paint::CaretRect`
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commits `7fc3005c` and `e03fbc72`
  (its ADR 0168, sections 1 to 5), as at `71049cec`. The values are those of Chromium 148 on
  Linux.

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
`editing-hosts.json`, `editing-events.json` and `editing-focus.json` (step 4) and
`editing-commands.json`, `editing-queries.json`, `editing-format-events.json` and
`editing-html.json` (step 5) hold the cases; the values of Chromium 148 are in
`crates/engine/tests/editing/`.

## Decision

### 1. The editor is a part of the engine

`crates/engine/src/editing/` works on the state of one document (`DocumentState`): the DOM, the
computed styles and, for lines, the layout. It does not know scripts, keys or windows.

| Module | Content |
|--------|---------|
| `flow` | The *view* of editable content: paragraphs, their visible text, the place of the caret in it. |
| `lines` | The lines of a paragraph in the layout, the mark of the caret. |
| `cx`, `edits` | The context of one edit; the only place that changes the DOM. |
| `insert`, `delete`, `block`, `style`, `html` | The edits (`style`: the formatting commands and the formatting that typing carries; `block`: paragraphs, lists, quotes, alignment; `html`: markup that a command inserts). |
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
are section 7.

The keys are those of Linux: characters, Enter, Shift+Enter, Backspace, Delete, Ctrl+Backspace
and Ctrl+Delete (by words), Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y, and Ctrl+B, Ctrl+I and Ctrl+U
(section 7). Chromium sends `keydown` for the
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

### 7. The commands

`document.execCommand` runs them on the selection of the editing host. They are the commands of
Chromium 148 that a standard names; the table of the names is in `crates/web/src/editing/
commands.rs`, the IDL comment of `crates/web/idl/editing.idl` lists them.

- *Formatting*: `bold`, `italic`, `underline`, `strikeThrough`, `subscript`, `superscript`,
  `foreColor`, `backColor`, `hiliteColor`, `fontName`, `fontSize`, `removeFormat`, `createLink`,
  `unlink`. A command that toggles styles all the selected text unless all of it has the style
  (then it removes the style); Chromium 148 does the same, the fork's Chrome 159 looked at the
  first text. The elements are `<b>`, `<i>`, `<u>`, `<strike>`, `<sub>`, `<sup>`, and `<font
  color face size>` for the colors and the font; `backColor` and `hiliteColor` make a `<span>`
  with `background-color`. With `styleWithCSS` they make `style` instead, on the inline element
  that has only the selected text in it, else on a new `<span>`. A caret changes only the style
  of the next text (`Typing`): a change of the document, `insertText` without text and `createLink`
  end it. `unlink` also removes an anchor without `href`.
- *Blocks*: `formatBlock` (`p`, `h1` to `h6`, `blockquote`, `pre`, `address`, `div`, in any case,
  with or without `<>`), `insertOrderedList`, `insertUnorderedList`, `indent` (a `blockquote`
  with a margin of 40 px), `outdent`, `justifyLeft`, `justifyCenter`, `justifyRight`,
  `justifyFull`, `justifyNone` (the same as `justifyLeft`), `defaultParagraphSeparator`
  (`div` or `p`, for new paragraphs and for text with no block), `styleWithCSS` and `useCSS`.
- *Inserts*: `insertHTML` parses the markup in the context of the selection (`parse_fragment`, as
  `innerHTML`), takes out `style`, `link`, `meta`, `title` and `base`, and inserts it like a
  paste of one fragment: the first text joins the text at the caret, a block ends the paragraph.
  A script that it inserts stays in the document and does not run (Chromium 148: the same; a
  handler of an event, such as `onerror`, works as in other markup). `insertImage` and
  `insertHorizontalRule` make an element from the value (`src` or `id`; an empty value makes
  none). In a text control `insertHTML` inserts the text of the markup; the other formatting
  commands answer false there and in `plaintext-only` hosts, which also take no Ctrl+B.
  `selectAll` selects the content of the host or the text of the control that has the focus, else
  the page; `unselect` removes the selection (in a text control it puts the caret at the start of
  the value). `copy` and `cut` are step 6; until then they answer false.
- *Events*: the type of `input` is `formatBold`, `formatItalic`, `formatUnderline`,
  `formatStrikeThrough`, `formatSubscript`, `formatSuperscript`, `formatRemove`, `insertLink`
  (with the URL as `data`), `insertOrderedList`, `insertUnorderedList`, `formatIndent`,
  `formatOutdent`, `formatJustifyLeft` (also `justifyNone`), `formatJustifyCenter`,
  `formatJustifyRight`, `formatJustifyFull`; the other commands (`foreColor`, `backColor`,
  `hiliteColor`, `fontName`, `fontSize`, `unlink`, `formatBlock`, `insertHTML`,
  `insertImage`, `insertHorizontalRule`) have an empty type. (In an `<input>` `insertHTML` has
  the type `insertText`.) `input` fires when the command ran, also when it changed nothing: the
  command is a step of the history then (`undo` takes it), as in Chromium 148. A command at a
  caret that only changes the style of the next text fires nothing. There is no `beforeinput`
  for `execCommand`. Ctrl+B, Ctrl+I and Ctrl+U are user edits (section 5): `beforeinput`
  (cancelable, with the ranges), then `input` if something changed; at a caret only
  `beforeinput` fires.
- `undo` and `redo` answer false where the host has no step (and in a text control); where
  nothing is editable they answer true.

### 8. The queries

`queryCommandState`, `queryCommandValue`, `queryCommandIndeterm`, `queryCommandEnabled` and
`queryCommandSupported`. In a host: the *state* of a style is true if all selected text has it;
if some of it has it, the state is false and `queryCommandIndeterm` is true (alignments the
same, with the paragraphs). The value is that of the first selected text (or the text before the
caret, with the style that the next text gets): colors as `rgb()`, the font as the computed
family, the size as 1 to 7, the block as its name, the alignment as `left`, `center`, `right` or
`justify`. Where nothing is editable and in text controls the queries answer from the computed
style of the element at the start of the selection (or of the control), also for a selection of
a text that is not editable; with no selection the toggles and the lists answer `false`.
`queryCommandSupported` is true for the commands of section 7 and false for others, and for a
document without a window. `queryCommandEnabled` follows the measured table (a formatting
command is not enabled in `plaintext-only` hosts and in controls; `selectAll` is not enabled in
an empty host; `unselect` needs a selection that is a range or in editable content).

### 9. The cost of a command

A command on a whole document is one call of a native function. The countdown of the time
limit sees each call but not the work inside it, so a loop of calls ends at the limit of the task
between two calls (measured: an endless loop of `indent` in a tree 20,000 levels deep ends after
5.0 s, the limit of a task; the hostile case `editing-endless-indent-loop-in-a-deep-tree-js-on`),
but one call must not take long in itself. So no step may look up a node index or move siblings
for each selected paragraph. Only `outdent` works from the last selected paragraph to the first:
a split of a quote or a list from the first paragraph moved all the later siblings each time
(20,000 paragraphs took more than 24 GB). The list commands, `unlink` and `removeFormat` work
from the first paragraph to the last and move no later sibling; the tests below measure them.
The tests `commands_on_large_selections` (20,000 parts, every command, a limit of 4 s each on a
loaded machine) and the hostile cases `editing-every-command-on-20000-elements-js-on`,
`editing-insert-html-of-10-mb-and-50000-nested-js-on`, `editing-indent-10000-times-js-on`,
`editing-endless-indent-loop-in-a-deep-tree-js-on`, `editing-rule-and-image-100000-times-js-on`,
`editing-format-block-in-a-deep-tree-js-on`, `editing-command-from-an-input-listener-js-on` and
`editing-query-command-state-in-a-loop-js-on` check it. The markup of `insertHTML` and the text
of an edit are limited to 16 MiB.

The exception is the depth of the tree. A command finds the block of the caret by walking
outwards, so one `indent` costs time in proportion to the depth of the caret (measured in
release: 1.6 ms at depth 1,000, 7 ms at 10,000, 24 ms at 30,000: linear, 0.8 us for each
level; nothing is cached between two commands). A loop of `indent` calls nests the paragraph
one level deeper with each call, so n calls cost time in proportion to n squared: 10,000
calls take 14 s, 30,000 would take about 130 s. The time limit of the task ends such a loop;
swb sets no cap on the nesting, as Chromium sets none (the arena limit of the document, 1,048,576
nodes, is the last bound). The arena has no collection: each call of `insertHTML`,
`insertImage` and `insertHorizontalRule` leaves the nodes that it inserted in the arena
when they are deleted again, but not its parsed fragment (`recycle_parsed`): the arena grows by the
inserted nodes of a call and by no node more (test `commands_give_back_their_fragments`).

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
- `findString`, `print`, `transpose` and `pasteAndMatchStyle` are not supported (Chromium has
  them; no standard names them). The other departures of the commands are in
  `departures.json`, `query_departures.json` and `html_departures.json`: where an inserted block
  joins the text around it, where the caret stands after a list command or an inserted object,
  and the elements of formatting that Chromium leaves around a removed style.

## Consequences

- The size of a paragraph is the cost of a key in the editor, not the size of the document. The
  layout after the edit costs what it costs after the same change by a script.
- A command on a whole selection is one call that the time limit of scripts cannot stop, so its
  cost may grow only with the size of the selection. The selection is out of the live ranges
  while an edit runs (`Document::park_selection`), except if a script holds its `Range`.
- Each new rule of Chromium needs a measured case first.
