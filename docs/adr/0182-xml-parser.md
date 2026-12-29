# ADR 0182: An XML parser for `DOMParser`

- Status: accepted (2026-12-24)
- Since the merge of 2026-12-29 the parts that ADR 0069 covers too follow ADR 0069; this ADR holds for the rest
  (docs/port-differences.md, "Features that began here and that the original has now")
- Applies to: `crates/dom/src/xml/parse.rs`, `crates/dom/src/xml/build.rs`,
  `crates/web/src/dom/implementation.rs`
- Amends: ADR 0173 section 5 ("There is no XML parser") and ADR 0028
  (`DOMParser` refused the XML types)

## Context

`DOMParser.parseFromString` answered `NotSupportedError` for `text/xml`,
`application/xml`, `application/xhtml+xml` and `image/svg+xml`. Pages
need it: three.js reads the XMP metadata of a JPEG with a gain map with
it (`UltraHDRLoader`, which the glTF example page uses for its
environment map), and its Collada and SVG loaders parse their files with
it. ADR 0173 gave swb the XML documents of the arena and their
serialization; only the parser was missing.

The behaviour of Chrome that this ADR names is measured in Chrome 159 on
macOS 26.4 (`tools/probes/dom-xml-parser.json`: 160 `js` rows in the
cases `trees`, `namespaces`, `errors` and `limits`). No source of another
browser or of an XML library was read. The grammar is that of
[XML 1.0 (Fifth Edition)](https://www.w3.org/TR/xml/) and of
[Namespaces in XML 1.0](https://www.w3.org/TR/xml-names/).

## Decision

### 1. Our own parser, in `swb-dom`

The HTML parser and the fragment parser of `innerHTML` are in `swb-dom`
(`parser/`), and so are the XML documents (`xml.rs`). The XML parser is
there too: `xml/parse.rs` reads the text, `xml/build.rs` makes the nodes,
and `Document::parse_xml_document(text, content_type)` is the one public
function. The binding of `parseFromString` calls it for the four XML
types and `swb_dom::parse_document` for `text/html`.

A crate for XML was not taken (ADR 0003): the parser is about 1,000 lines,
the text comes from pages, so its bounds and its error document must be
ours, and the nodes need the names of html5ever that the arena already
uses.

The parser has two steps, so that an arena is never left half built:

1. `parse(input, room)` reads the whole text and gives a list of events
   (document type, start tag with resolved names, end, text, CDATA
   section, comment, processing instruction) and the first
   well-formedness error with its line and column. The events before the
   error stay.
2. The builder checks that all nodes and their bytes fit the limits of the
   arena (`check_room`), and only then makes the XML document and its
   nodes. An error of the limits adds nothing.

Neither step has recursion. The text is read once; a run of plain
characters is copied in one piece.

### 2. What is parsed

- The prolog: a byte order mark, the XML declaration (versions `1.x`,
  an encoding name and `standalone` are checked and then not used: the
  input is a string), comments, processing instructions, one document
  type declaration.
- The document type: its name and its public and system identifiers make
  the `DocumentType` node. The internal subset is passed over with its
  quoted literals, comments and processing instructions. Only its general
  entities are kept, and whether it has a parameter entity reference.
- Elements, attributes (the value normalization of XML 1.0 section
  3.3.3 for `CDATA` attributes: a literal tab, line feed or carriage
  return is a space; a character reference to one stays), character
  data, CDATA sections, comments, processing instructions.
- Line ends: CR LF and CR are LF (section 2.11). Characters outside
  `Char` are errors, also when a character reference names one.
- Namespaces: `xmlns` and `xmlns:p` declarations with their scope, the
  predefined prefix `xml`, attributes without a prefix in no namespace,
  declarations as attributes in `http://www.w3.org/2000/xmlns/`. Errors
  (all fatal in swb): a prefix without a declaration, a name that is not
  a qualified name (`a:`, `:a`, `a:b:c`), `xmlns:p=""`, a declaration
  of `xmlns` or of another namespace for `xml`, a prefix for one of the
  two reserved namespace names, an element with the prefix `xmlns`, two
  attributes with the same expanded name. As in Chrome, the declaration
  `xmlns:xml` with the right name makes no attribute.

### 3. Entities: only plain text is expanded, nothing is loaded

- The five predefined entities and character references work.
- A document type with one of the nine public identifiers of XHTML that
  the HTML Standard lists has the named character references of HTML
  (`&nbsp;`), from the table of html5ever. Chrome does the same.
- An entity that the internal subset declares with **plain text** as its
  value is expanded, in content and in attribute values (2026-12-24;
  Adobe Illustrator writes the namespaces of its SVG files so:
  `xmlns="&ns_svg;"`). Plain text has at most 1,024 bytes and no `<`,
  `&`, `%` or `]]>`, so an expansion holds no other expansion and no
  markup. All expansions of a document give at most 1 MiB of text; past
  that is an error.
- A reference to an entity with any other value is an **error**: the
  nested expansion is the way a short text makes a document of any size
  ("billion laughs"). Chrome expands these too.
- A reference in content to an entity that the internal subset declares
  with `SYSTEM` or `PUBLIC` gives nothing, without an error (section
  4.4.3 lets a parser that does not validate leave it out). In an
  attribute value it is an error (section 3.1), and so is a reference
  to an unparsed entity (`NDATA`).
- A reference to an entity without a declaration is an error, except
  when the document type has an external identifier or a parameter
  entity reference (section 4.1 makes it a validity matter then): it
  gives nothing. Chrome does the same for an external identifier (the
  other case was not measured).
- No external subset, no external entity and no parameter entity is ever
  read: the parser has no access to the network or to files.

### 4. The error document

A text that is not well-formed gives a document, not an exception. As in
Chrome, the nodes before the first error stay, and a `parsererror`
element reports the error:

```
<parsererror xmlns="http://www.w3.org/1999/xhtml" style="display: block; …">
  <h3>This page contains the following errors:</h3>
  <div style="font-family:monospace;font-size:12px">error on line L at column C: MESSAGE
</div>
  <h3>Below is a rendering of the page up to the first error.</h3>
</parsererror>
```

It is the first child of the document element. A document without a
document element gets `html > body > parsererror` in the XHTML namespace.
The HTML Standard wants a document with only a `parsererror` element in
the namespace `http://www.mozilla.org/newlayout/xml/parsererror.xml`;
pages look for the element with `getElementsByTagName('parsererror')` or
`querySelector('parsererror')` and find it in both forms, and Chrome's
form keeps what was read.

The line and the column are those that Chrome reports for the same
error, for the errors of the probe case `errors` (about 70 texts). The
message is swb's own text. As in Chrome, the text that was read last
before the error is not in the document.

### 5. The document

`parseFromString` gives an XML document of the arena (ADR 0173 section
5) with the content type of the call, the URL of the window's document,
and the interface `XMLDocument`. Its elements have the interfaces of
their namespaces, with the names as written. Scripts never run: an HTML
`script` element is "already started", also after it is adopted into the
page's document. The children of an HTML `template` element go to its
template contents, as the HTML Standard says for the XML parser; the
inert document of those contents is now an XML document when the
template's document is one.

A CDATA section makes a text node: the arena has no `CDATASection` nodes
(ADR 0173 section 5).

### 6. Bounds

The text comes from a page, so each of these holds for every text:

| Bound | Value | What happens |
|-------|-------|--------------|
| Nodes and bytes | the limits of the arena (1,048,576 nodes; the bytes of text, names and attributes) | `parseFromString` ends the task, as `innerHTML` does; no node is made |
| Depth of elements | 512 (`MAX_TREE_DEPTH`, the bound of the HTML parser) | a well-formedness error at the tag |
| Namespace declarations in scope | 256 | a well-formedness error |
| Attributes of one tag | no count; each costs bytes of the arena | names are compared with a set from 8 attributes on, so a tag with 200,000 attributes is linear |
| Entities | none is expanded | see section 3 |
| Outside resources | none is read | see section 3 |

A text of n bytes makes events of at most a small multiple of n bytes,
and the builder makes one copy.

## Differences from Chrome

Each is a row of `departures()` in
`crates/engine/tests/dom_xml_parser.rs`:

- A CDATA section is a `Text` node (Chrome: `CDATASection`).
- The internal subset gives nothing: no default attributes of `ATTLIST`
  declarations, and its comments and processing instructions make no
  nodes (Chrome makes them children of the document).
- A reference to an entity of the internal subset is an error (Chrome
  expands it).
- Errors of Namespaces in XML end the document. Chrome reports them and
  goes on with the names as written, so its document has the later
  nodes too.
- A start tag that the end of the text cuts makes no element (Chrome
  makes it when the cut is after the name or after white space).
- Chrome puts an SVG document element with an error into an HTML document
  with a style sheet of its viewer; swb reports in the document element.
- Elements nest 512 deep (Chrome: 5,000).
- A lone surrogate of the string is U+FFFD before the parser sees it and
  is no error (Chrome: an error at line 1, column 1).
- `xmlEncoding` and `xmlStandalone` do not take the XML declaration.

Not measured: documents in XML 1.1 beyond the declaration, and the
content models of a document type (swb does not validate, as Chrome).

## Consequences

- three.js reads XMP metadata, Collada and SVG files through
  `DOMParser`. The glTF example page parses its gain map metadata with
  the same values as in Chrome; its environment map is still missing
  because the loader then computes 2 million pixels in one JavaScript
  task, which ends at the task time limit of 5 s (a loop like the
  loader's takes 4.6 s in swb without the two canvas reads; roadmap).
- `XMLHttpRequest.responseXML` for XML responses still gives `null`:
  the parser is there, the response path does not call it yet
  (roadmap).
- A page that relies on internal entities (some SVG files that Adobe
  Illustrator wrote declare their namespaces as entities) gets a
  `parsererror`. A bounded expansion is on the roadmap.

## Tests

- `crates/dom/src/xml/parse_tests.rs`: the events of documents, line
  ends and attribute values, the document type, namespaces and their
  errors, references, entities, about 60 errors with Chrome's positions,
  the bounds, and a loop that parses every prefix of three sample
  documents and each sample with one character replaced by each of 22
  characters (no panic, a position inside the text).
- `crates/dom/src/xml/build.rs`: the nodes through the serializer, the
  two forms of the error document, scripts, templates, the limits (nothing
  is added), deep and wide documents.
- `crates/engine/tests/dom_xml_parser.rs`: the 160 rows of the probe
  against Chrome 159, with the departures above.
- `crates/engine/tests/dom_cdata.rs` and
  `crates/web/tests/node_iterator.rs`: the rows that expected the
  refusal now expect documents with text nodes for CDATA sections.
- Hostile pages (`tools/swbtools/hostile_cases/dom.py`):
  `dom-parser-xml-huge-js-on`, `dom-parser-xml-node-limit-js-on`,
  `dom-parser-xml-bounds-js-on`.
