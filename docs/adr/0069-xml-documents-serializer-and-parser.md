# ADR 0069: XML documents, `CDATASection`, `XMLSerializer` and an XML parser

- Status: accepted (M26 step 2)
- Date: 2026-12-27
- Applies to: `crates/dom/src/xml.rs`, `crates/dom/src/xml/` (`parse.rs`, `build.rs`,
  `serialize.rs`), `crates/web/src/dom/xml.rs`, `crates/web/src/dom/markup.rs`,
  `crates/web/src/dom/implementation.rs`, `crates/web/src/xhr.rs`
- Amends: ADR 0028 section 3 ("more documents in one arena": all were HTML documents) and the
  rule of M20 step 2 that `createCDATASection` always throws.
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commits `0d6be9d4`, `39d14ac7`,
  `cf68aa15` and `e68bcf2e` (its ADRs 0173 and 0182 in one). The code is adapted; every value
  of the tests is measured again in Chromium 148.

## Context

swb threw `NotSupportedError` for `DOMParser` with an XML type, had no `new Document()`, no
`createDocument()`, no `XMLSerializer`, no `createProcessingInstruction()`, and its
`createCDATASection()` always threw. `XMLHttpRequest.responseXML` was `null` for XML
responses. Pages need these: the XML of the OSM API, SVG and Collada files that three.js
reads with `DOMParser`, XMP metadata, RSS and sitemaps, and the scripts of YouTube, which
patch `CDATASection.prototype`. The probe `tools/probes/web-xml.json` (M12) listed the
differences for ten cases.

The behaviour that this ADR names is measured in Chromium 148 on Linux
(`tools/probes/dom-xml.json`, `dom-xml-documents.json`, `dom-xml-parser.json`,
`web-xml.json`, `web-xhr-xml.json`, `web-xhr-send-document.json`; three equal runs each). No
source of another browser or of an XML library was read. The grammar is that of
[XML 1.0 (Fifth Edition)](https://www.w3.org/TR/xml/) and of
[Namespaces in XML 1.0](https://www.w3.org/TR/xml-names/).

## Decision

### 1. XML documents of the arena

An XML document is a `NodeData::Document` node of the arena with an entry in the map
`Document::xml_documents`: its content type and a flag `plain` (the document of `new
Document()` has the interface `Document`, the others `XMLDocument`). The main document of an
arena is always an HTML document. `createDocument(namespace, name, doctype)` gives
`application/xhtml+xml` for the XHTML namespace, `image/svg+xml` for the SVG namespace and
`application/xml` otherwise. `DOMParser` gives the type of its call; `XMLHttpRequest` the
MIME type of the response, as the server wrote it without its parameters (Chromium keeps the
case: `TEXT/XML`).

What changes in an XML document:

- Names keep their case: `createElement()` makes an element without a namespace (in the HTML
  namespace for `application/xhtml+xml`), `createAttribute()`, `setAttribute()`,
  `getElementsByTagName()` and selectors compare names as they are, and `tagName` is not in
  upper case, also for an HTML element.
- The inert document of the contents of a `template` element of an XML document is an XML
  document (its interface is `Document`, its type `application/xml`; measured).
- `xmlVersion` (`"1.0"`; `null` for an HTML document until a script sets `"1.0"`; another
  value is a `NotSupportedError`), `xmlEncoding` (the `encoding` of the XML declaration of a
  parsed document, else `null`) and `xmlStandalone` (the `standalone` of the declaration; a
  script can set it on every document) are members of every `Document`
  (`Document::xml_declarations`, only for the documents that differ from the default).
- `rootElement` of SVG (`svg.idl`): the document element if it is an `svg` element.
- `createProcessingInstruction(target, data)` makes a node in every document; the target must
  be an XML `Name`, the data cannot hold `?>`. `ProcessingInstruction.sheet` is `null`.

### 2. `CDATASection` nodes

A `CDATASection` is a text node (`NodeData::Text`) whose id is in the set
`Document::cdata_sections`. Every algorithm of text nodes applies to it without a change
(`splitText`, `wholeText`, `replaceData`, ranges); the places that tell the two apart ask
`Document::is_cdata_section`: the node type (4) and name (`#cdata-section`), the interface,
the XML serialization (`<![CDATA[…]]>`), `isEqualNode`, `cloneNode` and the transplant between
arenas (the flag moves with the node), `NodeFilter.SHOW_CDATA_SECTION` (a `SHOW_TEXT`
filter does not accept it), `normalize()` (it neither merges nor removes a section; measured)
and `splitText()` (the new node is a section too; measured). The HTML serialization writes its
text escaped. `createCDATASection(data)` throws `NotSupportedError` in an HTML document and
`InvalidCharacterError` for data with `]]>`. The set keeps a set of ids instead of a new
variant of `NodeData`, so that a place that does not know the flag treats the node as text.

### 3. `XMLSerializer`

`XMLSerializer.serializeToString(root)` and the getters `innerHTML` and `outerHTML` in an XML
document write the XML serialization (DOM Parsing and Serialization, "XML serialization"),
`swb_dom::to_xml`, without the check for well-formed (`require well-formed` is false). It is
iterative: a stack of steps with the namespace prefix map of each element, so that a tree of
any depth serializes. It follows Chromium 148 where the standard leaves a choice:

- An element that has its own default namespace declaration for its namespace and no prefix
  keeps it before the prefixes in scope.
- A void HTML element writes ` />`; another HTML element without children writes an end tag;
  an element of another namespace without children writes `/>`.
- An attribute value escapes `&`, `<`, `>`, `"`, line feed, tab and carriage return; text
  escapes `&`, `<`, `>` and carriage return.
- A prefix that the serializer makes is `ns1`, `ns2`, … (the counter is per element).
- A document type writes `PUBLIC` and `SYSTEM` as in the HTML serialization; a processing
  instruction ends with `?>`.
- An `Attr` gives its value, escaped as text (measured).
- A lookup of a prefix tries at most 64 candidates of a namespace.

The HTML serialization of a processing instruction now ends with `?>` too (Chromium 148;
the standard has `>`). That closes the departure of `tools/probes/vtt-tracks.json`.

### 4. The XML parser

`xml/parse.rs` reads the text once, without recursion, and gives events (document type, start
tag with resolved names, end, text, CDATA section, comment, processing instruction), the
first well-formedness error with its line and column, and what the XML declaration says.
`xml/build.rs` has two steps so that an arena is never half built: the parse of the whole
text, then a check that all nodes and bytes fit the limits of the arena (`check_room`), then
the nodes. A document over the limits adds nothing and ends the task, as `innerHTML` does.

Parsed:

- The prolog: a byte order mark, the XML declaration (the version, the encoding and
  `standalone` are checked and kept for `xmlEncoding` and `xmlStandalone`; an encoding name
  over 256 bytes reads as none), comments, processing instructions, one document type.
- The document type with its identifiers; its internal subset is passed over with its quoted
  literals, comments and processing instructions. Only the general entities are kept.
- Elements, attributes (the normalization of XML 1.0 section 3.3.3 for `CDATA` attributes),
  character data, CDATA sections, comments, processing instructions. A CR LF or CR is a LF; a
  character outside `Char` is an error, also as a character reference.
- Namespaces: declarations with their scope, the prefix `xml`, attributes without a prefix in
  no namespace, declarations as attributes in `http://www.w3.org/2000/xmlns/`. Errors (all
  fatal in swb): a prefix without a declaration, a name that is not a qualified name, `xmlns:p=""`,
  a wrong declaration of `xml` or `xmlns`, a prefix for a reserved namespace name, two
  attributes with the same expanded name. As in Chromium, `xmlns:xml` with the right name makes
  no attribute.

The parser makes events of at most a small multiple of the text, and the builder makes one
copy. The children of an HTML `template` element (XHTML namespace) go to its contents. The
scripts of a parsed document never run (every HTML `script` element is "already started").

### 5. Entities and what is read from outside

- The five predefined entities and character references work. With one of the nine public
  identifiers of XHTML that the HTML Standard lists, the named references of HTML work
  (`&nbsp;`), from the table of html5ever; Chromium does the same.
- An entity of the internal subset with **plain text** as its value (at most 1,024 bytes, no
  `<`, `&`, `%` or `]]>`) is expanded in content and in attribute values. All expansions of a
  document give at most 1 MiB; past that is an error.
- A reference to an entity with another value is an **error**: nested expansion makes a
  document of any size from a short text ("billion laughs"). Chromium expands these.
- A reference in content to an entity that is declared `SYSTEM` or `PUBLIC` gives nothing; in
  an attribute value it is an error. A reference without a declaration is an error unless the
  document type has an external identifier.
- No external subset, no external entity and no parameter entity is ever read: the parser has
  no access to the network or to files.

### 6. The error document

A text that is not well-formed gives a document, not an exception. As in Chromium, the nodes
before the first error stay and a `parsererror` element in the XHTML namespace reports it, in
Chromium's form (a `style`, an `h3`, a `div` with `error on line L at column C: MESSAGE`, an
`h3`). It is the first child of the document element; a document without a document element
gets `html > body > parsererror`. The line and the column are Chromium's for the errors of
the probe (about 70 texts); the message is swb's own (Chromium's are those of libxml2). The
text that was read last before the error is not in the document, as in Chromium.
`XMLHttpRequest` makes no document of such a text (`responseXML` is `null`).

### 7. The XML fragment parser: `innerHTML` and its relatives in an XML document

In an XML document `innerHTML`, `outerHTML`, `insertAdjacentHTML`, `createContextualFragment`
and the setter of `ShadowRoot.innerHTML` parse **XML**, not HTML (DOM Parsing, "fragment
parsing algorithm"; Chromium does the same; the fork parsed HTML there). The text is the
content of the context element with the namespace declarations in its scope (the `xmlns`
attributes of the element and its ancestors, and the namespace and prefix of each element on
the way). `Document::parse_xml_fragment` returns a document fragment or
`XmlFragmentError::Malformed`, which the binding turns into Chromium's `SyntaxError` ("The
provided markup is invalid XML, and therefore cannot be inserted into an XML document.").
A fragment has no document type, no HTML entity and no end tag that the context does not
have. The scripts of the fragment never run. In an XML document `insertAdjacentHTML` does
not use the stand-in `body` for an `html` element (that rule is for HTML documents).

### 8. `XMLHttpRequest`

- A response is a document by its final MIME type (XHR "document response"): `text/html`
  (only for `responseType` `"document"`), `text/xml`, `application/xml` or a subtype that ends
  in `+xml` after a name (`image/svg+xml`, `application/rss+xml`; not `application/+xml`). An
  empty type is `text/xml`. The parameters and the case of the type do not matter, but the
  content type of the document is the type as written. Any other type, and an XML text that
  is not well-formed, gives `null`. `overrideMimeType` takes part.
- The text of an XML response is decoded with the `charset` of its MIME type, else with the
  `encoding` of its XML declaration, else as UTF-8 (measured: a declared `ISO-8859-1` is
  Latin-1); `characterSet` says `UTF-8` in every case, as in Chromium.
- `send(document)` sends the serialization of the document in UTF-8: the HTML serialization
  with `text/html;charset=UTF-8` for an HTML document, the XML serialization with
  `application/xml;charset=UTF-8` for an XML document; an empty serialization is no body. A
  `Content-Type` that the page set wins.

### 9. Bounds

The text comes from a page, so each of these holds for every text:

| Bound | Value | What happens |
|-------|-------|--------------|
| Nodes and bytes | the limits of the arena | the task ends as for `innerHTML`; no node is made |
| Depth of elements | 512 (`MAX_TREE_DEPTH`) | a well-formedness error at the tag |
| Namespace declarations in scope | 256 (the scope of a fragment is cut at 256) | an error |
| Attributes of one tag | no count; each costs bytes | linear: a set from 8 attributes on |
| Entities | plain text only, 1 KiB each, 1 MiB per document | see section 5 |
| Outside resources | none is read | see section 5 |
| Encoding name of the declaration | 256 bytes | reads as none |
| Content type of a response document | 256 bytes | the response is no document |

## Differences from Chromium

Each is a row of `departures()` in `crates/engine/tests/dom_xml_parser.rs` or
`dom_xml_documents.rs`:

- The internal subset gives nothing: no default attributes of `ATTLIST` declarations, and its
  comments and processing instructions make no nodes (Chromium makes them children of the
  document).
- A reference to an entity of the internal subset whose value has markup or a reference is an
  error (Chromium expands it).
- Errors of Namespaces in XML end the document. Chromium reports them and goes on with the
  names as written.
- A start tag that the end of the text cuts makes no element (Chromium makes it when the cut is
  after the name).
- Chromium puts an SVG document element with an error into an HTML document with a style
  sheet of its viewer; swb reports in the document element.
- Elements nest 512 deep in `DOMParser`, `innerHTML` and the like (Chromium: 5,000 and more).
- A lone surrogate of the string is U+FFFD before the parser sees it and is no error.
- The messages of the report are swb's (Chromium's are those of libxml2).
- The document of `XMLHttpRequest` has the URL of the window's document (Chromium: the URL of
  the response), as the HTML documents of `responseType` `"document"` had.
- `document.evaluate()` was missing until step 3 of M26 (XPath, ADR 0070).
- `XMLSerializer` refuses a node of another document (an iframe's) with a `TypeError`.

## Consequences

- The XML of the OSM API, SVG files, RSS and Collada parse and serialize as in Chromium.
- `createCDATASection`, the interface `XMLDocument` and `new Document()` exist, so the
  scripts that probe for them find them.
- Tests: the unit tests of `swb-dom` (`xml/parse_tests.rs`: about 60 errors with Chromium's
  positions, the bounds, a loop that parses every prefix of three sample documents and each
  sample with one character replaced; `xml/build.rs`; `xml.rs`: `CDATASection`, the
  declarations, the fragment parser), `crates/engine/tests/dom_xml_parser.rs` (the 160 rows of
  `dom-xml-parser.json`, the 10 cases of `web-xml.json`, `web-xhr-xml.json`),
  `dom_xml_documents.rs` (`dom-xml.json` and `dom-xml-documents.json`), `dom_cdata.rs`,
  `xhr_documents.rs` (`send(document)`), and the hostile cases of
  `tools/swbtools/hostile_cases/xml_documents.py`.
