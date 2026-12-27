"""XML documents (M26 step 2, ADR 0069): the XML parser of `DOMParser`, the XML fragment parser of
`innerHTML` in XML documents, `XMLSerializer` and the nodes of an XML document, at and beyond
their limits. The cases are in a file of their own because the exit tests pin the cases of the
older files (the first three come from the fork's `dom.py`)."""

from swbtools.hostile_cases.core import JS, Page, case, doc


@case(
    "A script that parses XML with DOMParser, with JavaScript on: 100,000 elements with "
    "300-byte attributes (30 MB), a text of 50 MB, a CDATA section of 20 MB of `]` and a "
    "comment of 20 MB of `- `: the XML parser reads each character once and makes one copy "
    "of the text (ADR 0069)",
    swb_args=JS,
    time_limit_s=10,
    rss_limit_mib=1024,
)
def dom_parser_xml_huge_js_on() -> Page:
    script = (
        "<script>const p = new DOMParser(); "
        "const piece = '<i title=\"' + 'y'.repeat(290) + '\">t</i>'; "
        "const a = p.parseFromString('<r>' + piece.repeat(100000) + '</r>', 'text/xml'); "
        "const b = p.parseFromString('<r>' + 'x'.repeat(50 * 1024 * 1024) + '</r>', "
        "'application/xml'); "
        "const c = p.parseFromString('<r><![CDATA[' + ']'.repeat(20 * 1024 * 1024) + ']]><!--' + "
        "'- '.repeat(10 * 1024 * 1024) + '--></r>', 'text/xml'); "
        "console.warn('m26 xml huge', a.documentElement.childNodes.length, "
        "b.documentElement.firstChild.length, c.documentElement.childNodes.length);"
        "</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that parses an XML text of 2,000,000 empty elements with DOMParser, with "
    "JavaScript on: the parser stops at the node limit before it makes a node and the task "
    "ends (ADR 0069, ADR 0028 section 16)",
    expect_log="the DOM node limit",
    swb_args=JS,
    time_limit_s=10,
)
def dom_parser_xml_node_limit_js_on() -> Page:
    script = (
        "<script>new DOMParser().parseFromString('<r>' + '<i/>'.repeat(2000000) + '</r>', "
        "'text/xml'); console.warn('not reached');</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that gives DOMParser XML texts at the bounds of the XML parser, with JavaScript "
    "on (ADR 0069): 1,000,000 nested elements with and without end tags (the depth limit of "
    "512), a tag with 200,000 attributes and one of them twice, 100,000 namespace declarations "
    "in scope (the limit is 256), 40 entities that each hold the one before twice (no entity "
    "of a document type with markup or references is expanded), 1,000,000 entity declarations, "
    "3,000,000 character references, a name of 20 MB, and an attribute value, a comment, a "
    "CDATA section and a processing instruction of 20 MB that the end of the text cuts: each "
    "ends with one error or one document, in a time that is linear in the text",
    swb_args=JS,
    time_limit_s=10,
    rss_limit_mib=1024,
)
def dom_parser_xml_bounds_js_on() -> Page:
    script = (
        "<script>const p = new DOMParser(); "
        "const E = s => { const d = p.parseFromString(s, 'text/xml'); "
        "return d.getElementsByTagName('parsererror').length; }; const n = 1000000; "
        "let attrs = ''; for (let i = 0; i < 200000; i++) attrs += ' a' + i + '=\"1\"'; "
        "let spaces = ''; "
        "for (let i = 0; i < 100000; i++) spaces += ' xmlns:p' + i + '=\"urn:' + i + '\"'; "
        "let laughs = '<!DOCTYPE r [<!ENTITY a0 \"ha\">'; "
        "for (let i = 1; i < 40; i++) "
        "laughs += '<!ENTITY a' + i + ' \"&a' + (i - 1) + ';&a' + (i - 1) + ';\">'; "
        "laughs += ']><r>&a39;</r>'; "
        "console.warn('m26 xml bounds', [E('<a>'.repeat(n)), "
        "E('<a>'.repeat(n) + '</a>'.repeat(n)), "
        "E('<r' + attrs + '/>'), E('<r' + attrs + ' a7=\"2\"/>'), E('<r' + spaces + '/>'), "
        "E(laughs), E('<!DOCTYPE r [' + '<!ENTITY e \"v\">'.repeat(n)), "
        "E('<r>' + '&#x41;'.repeat(3 * n) + '</r>'), E('<' + 'a'.repeat(20 * n) + '/>'), "
        "E('<r a=\"' + 'x'.repeat(20 * n)), E('<r><!--' + 'x'.repeat(20 * n)), "
        "E('<r><![CDATA[' + ']]'.repeat(10 * n)), E('<r><?p ' + '?'.repeat(20 * n)), "
        "E('<r>' + '\\r'.repeat(20 * n) + '</r>'), E('</a>'.repeat(n))].join(' '));"
        "</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that gives DOMParser an entity of plain text of 1,000 bytes that the text uses "
    "1,000,000 times (1 GB if it were expanded), and an entity bomb of 40 levels: the parser "
    "expands the plain text up to 1 MiB for the document and then reports an error, and expands "
    "no entity that holds a reference (ADR 0069)",
    swb_args=JS,
    time_limit_s=10,
    rss_limit_mib=1024,
)
def dom_parser_xml_entity_bombs_js_on() -> Page:
    script = (
        "<script>const p = new DOMParser(); "
        "const E = s => p.parseFromString(s, 'application/xml')"
        ".getElementsByTagName('parsererror').length; "
        "const plain = '<!DOCTYPE r [<!ENTITY e \"' + 'x'.repeat(1000) + '\">]>'; "
        "const inAttribute = plain + '<r a=\"' + '&e;'.repeat(1000000) + '\"/>'; "
        "const inText = plain + '<r>' + '&e;'.repeat(1000000) + '</r>'; "
        "const many = plain + '<r>' + '<i a=\"&e;\">&e;</i>'.repeat(100000) + '</r>'; "
        "console.warn('m26 xml entities', [E(inAttribute), E(inText), E(many), "
        "E(plain + '<r>' + '&e;'.repeat(1000) + '</r>')].join(' '));"
        "</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that makes an XML document with a chain of 200,000 nested elements (appendChild) "
    "and serializes it with XMLSerializer, outerHTML and cloneNode, with JavaScript on: the "
    "serializer and the clone walk the tree without recursion (ADR 0069)",
    swb_args=JS,
    time_limit_s=20,
    rss_limit_mib=2048,
)
def xml_serializer_deep_tree_js_on() -> Page:
    script = (
        "<script>const d = document.implementation.createDocument('urn:x', 'r'); "
        "let p = d.documentElement; "
        "for (let i = 0; i < 200000; i++) { const e = d.createElementNS('urn:x', 'e'); "
        "p.appendChild(e); p = e; } p.appendChild(d.createCDATASection('deep')); "
        "const s = new XMLSerializer().serializeToString(d); "
        "const o = d.documentElement.outerHTML; const c = d.cloneNode(true); "
        "console.warn('m26 xml deep', s.length, o.length, "
        "new XMLSerializer().serializeToString(c).length === s.length);</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that serializes XML with 20,000 attributes in 20,000 different namespaces on one "
    "element, 5,000 nested elements that each declare a prefix and use the one of the level "
    "above, and 20,000 sibling elements in 20,000 namespaces with XMLSerializer, with "
    "JavaScript on: the prefixes that the serializer makes are looked up in linear time "
    "(ADR 0069)",
    swb_args=JS,
    time_limit_s=20,
    rss_limit_mib=2048,
)
def xml_serializer_namespaces_js_on() -> Page:
    script = (
        "<script>const d = document.implementation.createDocument(null, 'r'); "
        "const r = d.documentElement; "
        "for (let i = 0; i < 20000; i++) r.setAttributeNS('urn:a' + i, 'p:a', '1'); "
        "const a = new XMLSerializer().serializeToString(d).length; "
        "const e = d.createElementNS(null, 'q'); let p = e; "
        "for (let i = 0; i < 5000; i++) { "
        "const c = d.createElementNS('urn:n' + i, 'p' + i + ':c'); "
        "c.setAttributeNS('http://www.w3.org/2000/xmlns/', 'xmlns:p' + i, 'urn:n' + i); "
        "p.appendChild(c); p = c; } "
        "const b = new XMLSerializer().serializeToString(e).length; "
        "const f = d.createElementNS(null, 'f'); "
        "for (let i = 0; i < 20000; i++) f.appendChild(d.createElementNS('urn:s' + i, 'x')); "
        "const g = new XMLSerializer().serializeToString(f).length; "
        "console.warn('m26 xml ns', a > 0, b > 0, g > 0);</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that sets innerHTML of an element of an XML document with 1,000,000 nested "
    "elements, with 2,000,000 empty elements (the node limit), with markup that is not "
    "well-formed at its end, and in a context whose 5,000 ancestors each declare a prefix "
    "(the fragment parser takes at most 256 declarations in scope), with JavaScript on: "
    "each ends with a SyntaxError or the node limit, in linear time (ADR 0069)",
    expect_log="the DOM node limit",
    swb_args=JS,
    time_limit_s=20,
    rss_limit_mib=2048,
)
def xml_inner_html_setter_js_on() -> Page:
    script = (
        "<script>const d = new DOMParser().parseFromString('<r/>', 'text/xml'); "
        "const r = d.documentElement; const n = 1000000; const out = []; "
        "const T = s => { try { r.innerHTML = s; out.push('ok'); } "
        "catch (e) { out.push(e.name); } }; "
        "T('<a>'.repeat(n)); T('<a>'.repeat(n) + '</a>'.repeat(n)); "
        "T('<a/>'.repeat(100000) + '<b>'); T('x'.repeat(30 * 1024 * 1024) + '<'); "
        "let c = r; for (let i = 0; i < 5000; i++) { const e = d.createElementNS(null, 'e'); "
        "e.setAttributeNS('http://www.w3.org/2000/xmlns/', 'xmlns:p' + i, 'urn:' + i); "
        "c.appendChild(e); c = e; } "
        "T('<p0:x/>'); c.innerHTML = '<p4999:x/><p4800:y/>'; "
        "out.push(c.firstChild.namespaceURI, c.children.length); "
        "console.warn('m26 xml innerHTML', out.join(' ')); "
        "r.innerHTML = '<i/>'.repeat(2000000); console.warn('not reached');</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that parses an XML document of 300,000 elements with an error at its end "
    "(a mismatched end tag), with JavaScript on: the nodes before the error stay, with one "
    "report element, in linear time (ADR 0069)",
    swb_args=JS,
    time_limit_s=10,
    rss_limit_mib=1024,
)
def dom_parser_xml_error_at_the_end_js_on() -> Page:
    script = (
        "<script>const text = '<r>' + '<i a=\"1\">t</i>'.repeat(300000) + '</x>'; "
        "const d = new DOMParser().parseFromString(text, 'text/xml'); "
        "console.warn('m26 xml error', d.documentElement.children.length, "
        "d.getElementsByTagName('parsererror').length);</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that splits a CDATASection of 2 MB 200 times, normalizes the element and then "
    "makes CDATASection nodes with createCDATASection in an XML document until the node limit, "
    "with JavaScript on: the task ends at the node limit (ADR 0069)",
    expect_log="the DOM node limit",
    swb_args=JS,
    time_limit_s=20,
    rss_limit_mib=2048,
)
def xml_cdata_sections_js_on() -> Page:
    script = (
        "<script>const d = document.implementation.createDocument(null, 'r'); "
        "const r = d.documentElement; "
        "const big = d.createCDATASection('y'.repeat(2 * 1024 * 1024)); "
        "r.appendChild(big); let t = big; "
        "for (let i = 0; i < 200; i++) t = t.splitText(10); r.normalize(); "
        "console.warn('m26 cdata', r.childNodes.length); "
        "for (;;) r.appendChild(d.createCDATASection('c'));</script>"
    )
    return Page(doc("<p>text</p>" + script))
