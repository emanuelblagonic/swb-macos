# ADR 0168: Editable content

- Status: accepted (2026-12-23)
- Since the merge of 2026-12-29 the parts that ADR 0073 covers too follow ADR 0073; this ADR holds for the rest
  (docs/port-differences.md, "Features that began here and that the original has now")
- Applies to: `crates/engine/src/editing/`, `crates/engine/src/page/editing.rs`,
  `crates/web/src/editing/`, `swb_dom::Document::editing_host`,
  `swb_web::EngineHost` (the methods of edits)

## Context

`contenteditable` reflected its attribute, but nothing could be edited in it.
Mail, comment fields, chats and the editors of web sites (ProseMirror,
Lexical, Slate, Quill) need it: a caret in the content, typing with
`beforeinput` and `input`, `document.execCommand`, undo, the clipboard and
compositions.

No standard says exactly what an edit does to the document. The
[execCommand draft](https://w3c.github.io/editing/docs/execCommand/) is a
description that no browser follows; [Input Events
2](https://w3c.github.io/input-events/) gives the events, not the changes.
Editors are tested in Chrome and correct what Chrome does. So swb follows
Chrome 159, measured from outside: markup with a selection, keys and
commands, the markup afterwards, the events with their ranges. 921 measured
cases are the tests (`crates/engine/tests/editing/cases.json`).

## Decision

### 1. The editor is a part of the engine

`crates/engine/src/editing/` works on the state of one document
(`DocumentState`): the DOM, the computed styles and, for lines, the layout.
It does not know scripts, keys or windows.

| Module | Content |
|--------|---------|
| `flow` | The *view* of editable content: paragraphs, their visible text, the place of the caret in it. |
| `lines` | The lines of a paragraph in the layout, the mark of the caret. |
| `motion` | Steps of the selection, `Selection.modify`, the caret of a press. |
| `cx`, `edits` | The context of one edit; the only place that changes the DOM. |
| `insert`, `delete`, `html`, `style`, `block` | The edits. |
| `undo` | The history. |
| `commands`, `controls` | The entry points: `DocumentState::edit` for hosts and for text controls. |

A *paragraph* is a run of inline content between the edges of blocks, `<br>`
and preserved line breaks. The edits work on the visible text of
paragraphs (collapsed white space is not in it), and turn an offset in it
into a boundary point as Chrome does. A paragraph is read from the place of
the selection outwards, so a key does not walk the document: its time
depends on the paragraph and on the depth of the tree.

### 2. One mutation path

`edits::Edits` calls only the public change functions of
`swb_dom::Document`, as scripts do. Live ranges, the mutation records, style
invalidation and the layout see an edit as they see a script. `Edits`
records the inverse of each change for undo. There is no second way to
change the DOM.

An edit is one call without scripts in it. Reactions of custom elements run
after it (`ce::scope`), then the microtasks. So no listener sees or changes
a half-made edit, and the editor needs no check after each step.

### 3. The editing host

`Document::editing_host(node)` gives the topmost ancestor of the unbroken
run of editable ancestors (HTML "editing host"), and whether it is plain
text. In design mode it is the body. The selection must have both ends in
the same host. A host is focusable. The caret goes into it when it gets the
focus, unless the selection is in it already; a script that puts the
selection into a host gives it the focus (Chrome).

### 4. The events

An edit of the user is one task of the script runtime
(`ScriptRuntime::user_edit`): `beforeinput` at the host with
`getTargetRanges()`, `textInput` for inserted text, the edit, `input`; then
the microtasks (`MutationObserver`); `selectionchange` in its own task. A
canceled event ends it. The edit works on the selection that is there after
the listeners. If they removed the host or moved the selection out of it,
nothing happens. Without scripts the page calls the engine directly.

`execCommand` fires only `input`, synchronously (Chrome). A command from a
listener of another command returns false.

### 5. Undo

The history of a document has *units*: the changes of one edit, the host, the
selection before and after. Typing joins into one unit, so do deletions with
one key and the steps of a composition; Enter is its own unit. Undo takes
back the last unit of the host with the selection. A script can change the
document between two edits: an inverse change that no longer fits is left
out, the others are made. The history keeps at most 1000 units and 8 MiB, the
oldest go first. Text controls have their own history (200 units, 1 MiB).

### 6. The clipboard

`copy`, `cut` and `paste` are `ClipboardEvent`s with a `DataTransfer`. The
markup of a paste is parsed into a fragment without a window, and only what
is on the lists of `editing::clean` goes into the document. A copy puts only
text on the clipboard.

The lists name what stays, not what goes. A list of forbidden names had a
hole at once: the parser writes `attributeName` of SVG with a capital, so
`<svg><a><animate attributeName="href" values="javascript:...">` came
through.

- **Elements.** HTML: text, lists, tables, pictures, sound, video, and a
  checkbox or a radio button. SVG: shapes, text and gradients, without
  animations, `use`, `image`, filters, `style` and `foreignObject`. MathML:
  the presentation elements. Scripts, style sheets, embedded documents,
  templates and the like go with their content; any other element (a form, a
  button, a custom element) leaves its content, a block as a `<div>`.
- **Attributes.** A list for each of the three, and `data-*` and `aria-*`. No
  handler, `ping`, `name`, `form*`, `srcdoc`, `is` or `slot`, and no name in a
  namespace (`xlink:href`). `id` and `class` stay, as in Chrome.
- **URLs.** Relative ones, and in a link `http`, `https`, `mailto`, `tel`,
  `sms` and `ftp`; in a picture, a sound or a video `http`, `https`, `blob` and
  `data:` of these types. White space and controls do not count in a scheme.
  A reference in SVG (`mask`, `fill`) is one `url(#id)` and nothing else.
- **`style`.** The properties of text, boxes and tables, without values that
  load (`url()`), without what moves a box or a text out of its place
  (`position`, `transform`, negative margins and indents), without `opacity`,
  and without custom properties.

Pages that take the `paste` event and read the markup themselves get it as it
is on the clipboard, and clean it themselves, as in Chrome.

`execCommand("copy")` and `("cut")` write the clipboard only after an action of
the user; there is no command to read it (`paste` is not supported, as in
Chrome). `navigator.clipboard` stays closed (ADR 0028).

### 7. Compositions

`Page::compose` takes the steps of an input method or a dead key:
`compositionstart`, `compositionupdate`, `beforeinput`
(`insertCompositionText`, not cancelable) and `input` for each text,
`compositionend`. The engine remembers which text is composed and replaces
it. Text controls get only the result; they show the composed text with an
underline until then (`TextEdit::set_composed`).

A composition ends when its host or control loses the focus or can no longer be
edited, when the window loses the focus, and at a press of the mouse. The composed
text stays (measured in Chrome 159; there a press ends it through the window of
macOS). A text control gets the text as typed text then; without `beforeinput` and
`input` if a script moved the focus or made it read-only.

## Departures from Chrome

`crates/engine/tests/editing/departures.json` has the cases with the reasons.
In short:

- swb does not make trees that HTML does not allow: an item that leaves a
  nested list goes into the outer list (Chrome: an item in an item); a
  heading or a paragraph goes into the list item, not around the list.
- Several paragraphs keep their own blocks in `formatBlock`, and `<p>`
  stays in `outdent`. The caret stays at its character when a paragraph
  becomes a list item.
- Typing in an empty block without a line (`<p></p>`) puts the text in
  it; Chrome types nothing or in the next block.
- A deletion that starts after a line break leaves the line above alone, also if
  the rest comes from another block (Chrome joins it to that line).
- A deletion takes exactly what is selected. Chrome deletes nothing, or more than the
  selection, if an end is between two blocks with `contenteditable="false"`.
- End goes before the space where a line wraps: a place in the text has one
  caret, not two.
- `DataTransfer.items` and `files` have only what scripts add, not the images of a paste.
- `isComposing` and the inner structure of the mutation records are not
  compared.

## Consequences

- The size of a paragraph is the cost of a key in the editor, not the size of
  the document. The layout after the edit costs what it costs after the same
  change by a script; in a document of 100 000 elements that is most of the
  time of a key (roadmap, "Editable content").
- A command on the whole document is one call that the time limit of scripts
  cannot stop, so its cost may grow only with the size of the selection.
  The index of a node costs a walk over its siblings: a loop over nodes must
  not ask for it. For the same reason the selection is out of the live ranges
  while an edit runs (`Document::park_selection`), except if a script holds
  its `Range`. The hostile case `editing-commands-on-20000-js-on` watches it.
- Editors that work on `beforeinput`, and those that repair the document
  in a mutation observer, find the order of Chrome.
- Each new rule of Chrome needs a measured case first.
- Drag and drop of text, spell checking, the table and image handles, and a
  blinking caret are not there (roadmap, backlog).
