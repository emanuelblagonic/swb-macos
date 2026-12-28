# ADR 0073: Editable content

- Status: accepted (M27 step 4: sections 1 to 6, the core; step 5: sections 7 to 9, the commands and
  the queries; step 6: sections 10 to 13, motion, the clipboard, compositions and the window)
- Date: 2026-12-28
- Applies to: `crates/engine/src/editing/`, `crates/engine/src/page/editing.rs`,
  `crates/engine/src/edit.rs` (the history of text controls), `crates/web/src/editing/`,
  `swb_dom::Document::editing_host`, `swb_web::EngineHost` (the methods of edits),
  `swb_paint::CaretRect`
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commits `7fc3005c`, `e03fbc72`, `0d6be9d4`
  and `c830ee81` (its ADR 0168, sections 1 to 7), as at `71049cec`. The values are those of Chromium 148 on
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
`editing-html.json` (step 5) and `editing-motion.json`, `editing-clipboard.json` and
`editing-compose.json` (step 6) hold the cases; the values of Chromium 148 are in
`crates/engine/tests/editing/` and, for step 6, `crates/automation/tests/data/editing-*.json`.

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

### 10. Motion

`Selection.modify(alter, direction, granularity)` and the caret keys use one function
(`DocumentState::step_selection`, `editing/motion.rs`). `alter` is `move` or `extend`, `direction` is
`forward`, `backward`, `left` or `right`, `granularity` is `character`, `word`, `sentence`, `line`,
`paragraph`, `lineboundary`, `sentenceboundary`, `paragraphboundary` or `documentboundary`; the words
are not case-sensitive, and a word that Chromium does not know (also a missing argument) does nothing.
It works in editable content and in other content (the paragraphs of the page); in a text control it
does nothing. The rules are those that Chromium 148 gave (`editing-motion.json`, 138 cases):

- The step goes from the focus of the selection. Only a step by a character without `extend` first
  collapses a range, to its end going forward and to its start going backward.
- A word step stops at the end of the next word (backward: at its start) and at each mark, as the
  words of the typing rules; at the end of a paragraph the next step goes to the start of the next.
- A step by a line (the arrow keys) keeps the horizontal position (`Editor::column`) while the
  selection does not change; past the last line it goes to the end, past the first to the start.
  A step by a paragraph goes to the start of the next (the previous) paragraph, as Ctrl+Down and
  Ctrl+Up do on Linux.
- `modify` puts the focus into the editing host that gets the selection, as the other methods do.

The keys of Linux in editable content (the host has the focus, and `keydown` was not canceled):
ArrowLeft and ArrowRight by characters, with Ctrl by words, ArrowUp and ArrowDown by lines, with Ctrl
by paragraphs, Home and End to the ends of the line, with Ctrl to the ends of the document; Shift
extends. A press of the mouse puts the caret at the nearest line of the host (also on an empty line
and below the content), Shift extends it, a double click selects the word and a triple click the
paragraph; a drag that starts in a host stays in it.

The cost of a step. A step reads the text of the paragraph of the selection and lays out its lines, so
it costs time in proportion to the text of that paragraph, and not to the document. Measured in the
dev build with one paragraph of 700 KB: a step by a character or a word takes 3.3 ms (about 5 µs per
KB) and a step by a line, a paragraph, a line boundary or a sentence about 21 ms (about 30 µs per KB).
20,000 steps of each granularity in one paragraph of 1 MB therefore end on the time limit of the
task (hostile case `editing-modify-20000-times-in-one-paragraph-of-1-mb-js-on`: the task ends with
"the time limit was exceeded" and the page stays alive). A line step also costs time with the
siblings of the ancestors of the paragraph, because the layout finds the paragraph by scanning them
(0.3 ms a step with 100,000 paragraphs in one parent; the hostile case of 100,000 steps uses 100
groups of 1,000). Backlog: an index from node to fragment, and a cache of the lines of the last
paragraph.

### 11. The clipboard

`copy`, `cut` and `paste` are `ClipboardEvent`s with a `DataTransfer`. The page has a clipboard
(`Page::set_clipboard`; a window gives it the system's, through `arboard`, `gui/clipboard.rs`; a
page has one in memory until then, so tests and headless runs never touch the system's). A key
that asks for a gesture (Ctrl+C or Ctrl+Insert, Ctrl+X or Shift+Delete, Ctrl+V or Shift+Insert) runs
it after `keydown`, if no listener canceled that; `execCommand("copy")` and `("cut")` do the same
after an action of the user (they return false before), and `execCommand("paste")` returns false.
The measured rules (`editing-clipboard.json`, 118 cases):

- The events go to the focused text control, else to the element of the start of the selection
  (the body without a selection), `beforecopy` and `beforecut` first. `cut` fires also where nothing
  can be cut (a selection that is not editable, a read-only control); `beforecut` only with a
  selection. `queryCommandEnabled("copy")` fires `beforecopy`, and a listener that cancels it
  enables the command.
- A canceled `copy` or `cut` puts the data that the listeners set on the clipboard (nothing if they
  set none, and the clipboard stays); otherwise the clipboard gets the text of the selection and its
  markup (`DocumentState::selection_markup`: the serialization of a copy of its contents; Chromium
  adds the computed style of the text as inline style, a listed departure).
- A `paste` event has the types that the clipboard has (`text/plain`, `text/html`); a canceled
  one stops the paste. Then `beforeinput` (`insertFromPaste`, cancelable), `textInput` (not for an
  empty paste in rich content), the change and `input`. In rich content `dataTransfer` of the
  input events has the types; in plain text and in text controls `data` has the text.
- The `DataTransfer` of `copy` and `cut` can be changed while the event runs; that of `paste` and
  of the input events can only be read (`setData` and `clearData` do nothing); every one is empty
  after its event. `dropEffect` and `effectAllowed` are `none` and `uninitialized` (`none` for a
  constructed object, where only a drag could change it). One object holds at most 32 MiB of
  strings (`setData` past it does nothing), so a listener cannot make the page or the clipboard of
  the window take 100 MB. `items` is an empty array and `files` the empty `FileList` (departures).
- The paste into a text control inserts the text; into a `plaintext-only` host the text; into rich
  content the markup, cleaned (below), else the text with a paragraph for each line.

The markup of a paste comes from another page and goes into this one, so nothing in it may run,
load a document or lie over the page. `editing/clean.rs` keeps what its lists name: elements,
attributes, URL schemes and `style` properties (an allow-list; a list of forbidden names had a hole
at once, for the parser writes `attributeName` of SVG with a capital):

- **Elements.** HTML: text, lists, tables, pictures, sound, video, and a checkbox or a radio
  button. SVG: shapes, text and gradients, without animations, `use`, `image`, filters, `style`
  and `foreignObject`. MathML: the presentation elements. Scripts, style sheets, embedded
  documents, templates and the like go with their content; any other element (a form, a button, a
  custom element) leaves its content, a block as a `div`.
- **Attributes.** A list for each of the three, and `data-*` and `aria-*`. No handler, `ping`,
  `name`, `form*`, `srcdoc`, `is` or `slot`, and no name in a namespace (`xlink:href`). `id` and
  `class` stay, as in Chromium. The `is` value that the parser took is cleared (`Document::
  clear_is_value`), so no definition of the page upgrades the element.
- **URLs.** Relative ones, and in a link `http`, `https`, `mailto`, `tel`, `sms` and `ftp`; in a
  picture, a sound or a video `http`, `https`, `blob` and `data:` of these types. White space and
  controls do not count in a scheme. A reference in SVG (`mask`, `fill`) is one `url(#id)` and
  nothing else.
- **`style`.** The properties of text, boxes and tables, without values that load (`url()`),
  without what moves a box or a text out of its place (`position`, `transform`, negative margins and
  indents), without `opacity`, and without custom properties.

Pages that take the `paste` event and read the markup themselves get it as it is on the clipboard,
and clean it themselves, as in Chromium. `insertHTML` keeps what Chromium keeps (section 7), not
this list. `navigator.clipboard` stays closed (ADR 0028). The paste of 10 MB of markup and of 50,000
nested elements, and a `copy` listener that sets 100 MB, are hostile cases
(`editing_clipboard.py`); the markup and the text of an edit are limited to 16 MiB, and a
`DataTransfer` holds 1,024 types at most (Chromium 148 has no limit and takes 175 s for 100,000
types; 100,000 types are a hostile case). The `input` event of a paste in plain text has `\n` for the
line breaks, as in Chromium.

### 12. Compositions

`Page::compose` takes the steps of an input method or a dead key: `Update` (the text now),
`Commit` (the end, with the text), `Cancel` (the end, without), `Finish` (the end, the text stays).
In editable content the events are those of Chromium 148 (`editing-compose.json`, measured through
`Input.imeSetComposition` and `Input.insertText`): `compositionstart` (its data is the text that the
composition replaces), then for each text `compositionupdate`, `beforeinput`
(`insertCompositionText`, not cancelable, `isComposing`) and `input`; the commit adds `textInput`
before `input`, a cancel has `textInput` with no text and an `input` without data; then
`compositionend`. The engine remembers the composed text (`Editor::composition`, as the range of
what the last step typed) and selects it before the next step, so the step replaces it, also when a
space in it became a no-break space or a character has more bytes than UTF-16 units. The steps are
one unit of the history.

A composition ends when its host loses the focus or cannot be edited any more, when the window loses
the focus, and at a press of the mouse; the composed text stays, and `compositionend` has it. A
`Commit` without a composition is typed text.

Text controls get only the result (a departure: Chromium puts the text in the value and fires the
events of the composition): the control shows the composed text in the place of the selection with
an underline (`TextEdit::set_composed`, `swb_paint::Highlights::composed`) and its value changes at
the end, as typed text, with `beforeinput`, `textInput` and `input`. A control that is read-only
or has lost the focus gets the text without those events. `Page::caret_area` gives the place of
the caret in the viewport (editable content or a control) for the window of the input method.

### 13. The window

The window allows input methods (`Window::set_ime_allowed`) only while the focus is in editable
content, in a text control of the page or in the address field, and not in a password field. Its
`Ime` events become steps: `Preedit` with a text is an `Update`, an empty `Preedit` after one is a
`Cancel` unless a `Commit` follows, `Commit` is a `Commit`, `Disabled` and a press of the mouse
end the composition with its text. The caret goes to the input method (`set_ime_cursor_area`) after
each event, in device pixels. The address field gets the result only. Typing without an input
method gives each key its text, as before: a keyboard without an input method sends no `Ime`
events. The shortcuts of the clipboard go to the page as keys (section 11); the address field has its
own.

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

Step 6 (`crates/automation/tests/data/editing-input-departures.json`, 55 rows with reasons):

- End of a line that wraps, places around a rule, an input, a button and after a table at the end,
  and the stop before a broken image in content that is not editable: other places than Chromium's.
- `documentboundary` from outside an editing host does not enter the host in Chromium.
- A double click selects a word only inside one inline element; a press beside the content gives a
  caret (Chromium: none).
- A copy writes the markup of the selection as it is; Chromium adds computed styles. A paste is
  cleaned by the lists (section 11): forms, buttons, unknown elements and styles go where Chromium
  keeps them; the markup of the `style` attribute is written again.
- A pasted tab becomes a space in a host; a pasted line is not a text node of its own.
- `DataTransfer.items` is an empty array (Chromium: a `DataTransferItemList`) and there is no
  `setDragImage`.
- Text controls get only the result of a composition; some events at the end and at a loss of
  focus of a composition come in another order.
- A press on a button removes the selection in swb (Chromium keeps it): `execCommand("cut")` from a
  click on a button finds nothing selected (backlog).

## Consequences

- The size of a paragraph is the cost of a key in the editor, not the size of the document. The
  layout after the edit costs what it costs after the same change by a script.
- A command on a whole selection is one call that the time limit of scripts cannot stop, so its
  cost may grow only with the size of the selection. The selection is out of the live ranges
  while an edit runs (`Document::park_selection`), except if a script holds its `Range`.
- Each new rule of Chromium needs a measured case first.
