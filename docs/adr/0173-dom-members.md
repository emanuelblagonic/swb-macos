# ADR 0173: Members of the DOM that pages expect

- Status: accepted (2026-12-23)
- Since the merge of 2026-12-29 the parts that the original has too follow its ADRs: 0069 and 0070 (XML, XPath), 0051
  section 13 (fonts), 0035 and 0036 (custom elements, declarative shadow roots); this ADR holds for the rest
  (docs/port-differences.md, "Features that began here and that the original has now")
- Applies to: `crates/dom/src/{xml,xpath,internals}`, `crates/dom/src/shadow/declarative.rs`,
  `crates/text/src/web/script.rs`, `crates/style/src/font_face/script.rs`,
  `crates/web/src/{font_loading,xpath,caret}*`, `crates/web/src/custom_elements/`,
  `crates/web/src/html/{numbers,command}.rs`, `crates/web/src/dom/{xml,unsafe_html,document_members}.rs`,
  `crates/engine/src/forms/{numbers,custom}.rs`, `crates/engine/src/document/{script_fonts,script_view}.rs`
- Amends: ADR 0051 section 13 (`document.fonts`), ADR 0035 section 9 (customized built-in
  elements, `ElementInternals`), ADR 0036 section 10 (declarative shadow roots), ADR 0028
  section 3 (XML documents)

## Context

A page often calls a member without a test and stops when it is missing. imdb.com and
duolingo.com stopped at `new FontFace()`, adobe.com at `define(..., { extends })`. A comparison
of the global objects of swb and Chrome 159 gave the list of the missing members. This record
covers fonts, custom elements, forms and the DOM. All parts exist on all systems.

## Decision

### 1. Fonts of scripts

- `FontFace` has its constructor, its setters and `loaded`. `FontFaceSet` is an `EventTarget`
  with `add`, `delete`, `clear`, `has`, `forEach` and the events `loading`, `loadingdone` and
  `loadingerror`. `length`, `item` and `fonts[0]` are gone, as in Chrome.
- A face of a script is a face of the document's font set with an id. The set of CSS faces is
  made again at each change of the sheets; the faces of scripts stay and match after them.
- A face loads when text needs it or `load()` asks. Buffers decode through the sanitizer of
  the web fonts. Limits: 4,096 faces and 256 MiB of buffers per document.
- The IDL generator knows `setlike<V>`. It writes the iteration only; the IDL file declares
  `size`, `has` and the other members.

### 2. Customized built-in elements

`define()` takes `extends`; `is` works in the parser, in `createElement()` and in clones. The
`is` value is beside the node in the arena (`Document::is_value`), because few elements have
one. The steps are those of ADR 0035.

### 3. Forms

- `valueAsNumber`, `valueAsDate`, `stepUp()` and `stepDown()`, with one parser of the date
  types for all of them and for the validity (`swb_dom::microsyntax`).
- `CommandEvent`, `command` and `commandfor` on buttons.
- `ElementInternals` with form-associated custom elements, validity, labels, `states` with
  `:state()`, and the ARIA members as plain values.
- The mutation sink tells the form callbacks. It looks at the nodes that came or went, at the
  elements whose `form` attribute names one of their ids (an index), and at the controls below a
  fieldset whose `disabled` changed. So the cost of a change does not grow with the number of
  the custom elements.
- What belongs to an element follows it into another document: internals, states, validity, the
  submission value (as in Chrome).
- Limits: 64 MiB of submission values per document, with a running total. At the limit the
  elements outside the document lose theirs; if that is not enough, the task ends. The texts of
  the internals (states, message, ARIA values): 1 MiB and 4,096 states per element, 64 MiB per
  document. Above it a change is dropped with a warning, and an element that comes from another
  document loses its texts.

### 4. Declarative shadow roots

`setHTMLUnsafe()` and `Document.parseHTMLUnsafe()` parse as `innerHTML` does and then turn the
templates into roots, the innermost first, so that deep nesting costs linear time. The parser of
the page makes no such roots yet: that needs the sink of html5ever and stays in the backlog.
`getHTML()` writes the roots.

### 5. XML documents

`createDocument()` and `new Document()` make a document node with a kind
(`swb_dom::XmlDocument`). In it names keep their case, `createElement()` uses no namespace (or
the HTML one for XHTML), and `innerHTML` reads as XML. `XMLSerializer` follows the measured
output of Chrome, which differs from the standard in small points: an own default namespace goes
before a prefix in scope, and void HTML elements end with ` />`. The walk is iterative.

There is no XML parser. `DOMParser` still refuses the XML types with `NotSupportedError`.
(Since ADR 0182 `DOMParser` parses the XML types with a parser of `swb-dom`.)

### 6. XPath

`swb_dom::xpath` has a parser and an evaluator of XPath 1.0, written from the standard, without
JavaScript. The bindings hold node ids, so a result with every node of a page costs no wrappers.
The ids belong to the arena of the evaluation; when a node moves to another document, the result
finds it there, and an arena lives as long as the runtime.

- Limits of an expression: 1 MiB of text, 200,000 tokens, a nesting of 128, and a tree of 256
  levels and 100,000 nodes. The levels are those of the finished tree: a chain of 100 `+` has 100
  levels too, because the evaluation, `Drop` and `Clone` recurse into it.
- The page's namespace resolver does not run inside the parser: a first pass finds the
  prefixes, then the resolver is asked, then a second pass takes the answers. A resolver that
  evaluates again thus has no frames of the parser on the native stack.
- Limits of an evaluation: 50 million steps of work (about a second) and 64 MiB of texts and
  node-sets held at a time. Each node visited is a step, also those of a string-value, of the
  search for the first node of an unsorted set and of the climb to the root; hashing and sorting
  a node count as several steps, and texts count by their bytes.
- Above a limit the call throws `NotSupportedError`.
- An iterator is invalid when the generation of the DOM changed, as in Chrome.

### 7. The view

`checkVisibility()`, `scrollIntoViewIfNeeded()`, `caretRangeFromPoint()`,
`caretPositionFromPoint()` and `x`/`y` of images ask the engine after a layout flush.

## Departures from Chrome 159

- Fonts: `featureSettings` is sorted by tag; an unclosed `url(` is an error; setters on the
  faces of rules have no effect; `add()` refuses a face of another document; a face whose rule
  was deleted has the status `error`.
- `ElementInternals`: no members with element references (`ariaControlsElements`),
  `formStateRestoreCallback` is never called, `reportValidity()` shows no bubble, and the
  accessibility of swb does not read the values.
- Buttons with `command` do nothing in documents without scripts.
- XML: no parser, no `CDATASection` nodes, `xmlVersion` and `xmlStandalone` are read-only, the
  setter of `innerHTML` parses HTML, and selectors ignore the case of HTML names in XHTML too.
- `innerHTML` writes a processing instruction as `<?t d>`, as the standard and Chromium 148 do;
  Chrome 159 writes `<?t d?>`. Chrome 159 also parses `<?t d>` in HTML into a processing
  instruction; swb makes a comment (backlog).
- `lastModified` is the time now: swb does not read the header.
- `checkVisibility({ contentVisibilityAuto })` sees no skipped content: swb lays it out.
- `CaretPosition.getClientRect()` is `null` in a text control, and
  `caretPositionFromPoint()` has no option `shadowRoots`.

## Consequences

- `crates/engine/tests/dom_members.rs` runs pages whose output in Chrome 159 is stored next to
  them. A new member needs a line in a page and Chrome's output, not a new test.
- `swb-dom` has two new parts that only scripts use.
- Left for later: the look of the file input with `::file-selector-button`, and the members of
  `window`, `navigator`, CSSOM and touch events of the same list (roadmap, "DOM members").
