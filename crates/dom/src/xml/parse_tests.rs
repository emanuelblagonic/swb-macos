//! Tests of the XML parser: the events of well-formed documents, the
//! namespaces, the references, the first error with its position (the
//! positions are Chrome's, probe case `errors` of
//! `tools/probes/dom-xml-parser.json`), the bounds, and that no text
//! makes the parser panic.

use std::fmt::Write as _;

use super::{Event, MAX_BINDINGS, MAX_DEPTH, OverLimit, Room, parse};

const ROOM: Room = Room {
    nodes: 1 << 20,
    bytes: 1 << 26,
};

/// The events of `text` as one line, and ` !line:column` for an error.
fn dump(text: &str) -> String {
    let parsed = parse(text, ROOM).expect("the document fits");
    let mut out = String::new();
    for event in &parsed.events {
        match event {
            Event::Doctype {
                name,
                public_id,
                system_id,
            } => write!(out, "<!{name}|{public_id}|{system_id}>"),
            Event::Start { name, attrs } => {
                let prefix = name
                    .prefix
                    .as_ref()
                    .map_or(String::new(), |p| format!("{p}:"));
                let _ = write!(out, "<{{{}}}{prefix}{}", name.ns, name.local);
                for a in attrs {
                    let prefix = a
                        .name
                        .prefix
                        .as_ref()
                        .map_or(String::new(), |p| format!("{p}:"));
                    let _ = write!(
                        out,
                        " {{{}}}{prefix}{}={:?}",
                        a.name.ns, a.name.local, a.value
                    );
                }
                write!(out, ">")
            }
            Event::End => write!(out, "</>"),
            Event::Text(text) => write!(out, "T{text:?}"),
            Event::Cdata(text) => write!(out, "C{text:?}"),
            Event::Comment(text) => write!(out, "#{text:?}"),
            Event::Instruction { target, data } => write!(out, "<?{target} {data:?}>"),
        }
        .expect("a write to a string");
    }
    if let Some(failure) = &parsed.failure {
        write!(out, " !{}:{}", failure.line, failure.column).expect("a write to a string");
    }
    out
}

/// The texts of `part` for the numbers below `count`, one after another.
fn repeated(count: usize, part: impl Fn(usize) -> String) -> String {
    (0..count).fold(String::new(), |all, i| all + &part(i))
}

/// The position of the error of `text`.
fn error(text: &str) -> Option<(usize, usize)> {
    let failure = parse(text, ROOM).expect("the document fits").failure?;
    assert_ne!(failure.message, "");
    Some((failure.line, failure.column))
}

#[test]
fn the_events_of_documents() {
    for (text, want) in [
        ("<a/>", "<{}a></>"),
        ("<a></a>", "<{}a></>"),
        ("  \n<a/>\n  ", "<{}a></>"),
        ("\u{feff}<a/>", "<{}a></>"),
        (
            "<a> <b/> <c>x</c>\n</a>",
            "<{}a>T\" \"<{}b></>T\" \"<{}c>T\"x\"</>T\"\\n\"</>",
        ),
        (
            "<a b=\"1\" c='2' d=\"\"/>",
            "<{}a {}b=\"1\" {}c=\"2\" {}d=\"\"></>",
        ),
        ("<a   b = \"1\"   />", "<{}a {}b=\"1\"></>"),
        ("<a></a >", "<{}a></>"),
        (
            "<a>one<![CDATA[x<y&amp;]]>two<![CDATA[]]><![CDATA[a]]b]]]]></a>",
            "<{}a>T\"one\"C\"x<y&amp;\"T\"two\"C\"\"C\"a]]b]]\"</>",
        ),
        (
            "<a><!-- c --><b/><!----></a>",
            "<{}a>#\" c \"<{}b></>#\"\"</>",
        ),
        (
            "<!-- before --><a/><!-- after -->",
            "#\" before \"<{}a></>#\" after \"",
        ),
        (
            "<?pi data?><a><?p2?><?p3   some data ?></a><?p4 x?>",
            "<?pi \"data\"><{}a><?p2 \"\"><?p3 \"some data \"></><?p4 \"x\">",
        ),
        ("<?xml version=\"1.0\"?><a/>", "<{}a></>"),
        (
            "<?xml version='1.1' encoding=\"UTF-8\" standalone=\"no\"?>\n<a/>",
            "<{}a></>",
        ),
        (
            "<?xml-stylesheet href=\"a\"?><a/>",
            "<?xml-stylesheet \"href=\\\"a\\\"\"><{}a></>",
        ),
        ("<a>]]</a>", "<{}a>T\"]]\"</>"),
        ("<a>]>&gt;</a>", "<{}a>T\"]>>\"</>"),
        (
            "<a b=\"x>y\" c='\"' d=\"'\"/>",
            "<{}a {}b=\"x>y\" {}c=\"\\\"\" {}d=\"'\"></>",
        ),
        (
            "<\u{e9}l\u{e9}ment _a.b-c1=\"1\"/>",
            "<{}\u{e9}l\u{e9}ment {}_a.b-c1=\"1\"></>",
        ),
        (
            "<A><a/><B b=\"1\" B=\"2\"/></A>",
            "<{}A><{}a></><{}B {}b=\"1\" {}B=\"2\"></></>",
        ),
    ] {
        assert_eq!(dump(text), want, "{text}");
    }
}

#[test]
fn line_ends_and_attribute_values_are_normalized() {
    // XML 1.0 §2.11: CR LF and CR are LF.
    assert_eq!(dump("<a>x\r\ny\rz</a>"), "<{}a>T\"x\\ny\\nz\"</>");
    assert_eq!(
        dump("<a><!--x\r\ny--><?p a\rb?><![CDATA[\r\n]]></a>"),
        "<{}a>#\"x\\ny\"<?p \"a\\nb\">C\"\\n\"</>"
    );
    // §3.3.3: literal white space of a value is a space; a character
    // reference to it stays.
    assert_eq!(
        dump("<a b=\" x\ty\nz\r\nw\r\"/>"),
        "<{}a {}b=\" x y z w \"></>"
    );
    assert_eq!(
        dump("<a b=\"&#9;&#10;&#13; &#x20;\"/>"),
        "<{}a {}b=\"\\t\\n\\r  \"></>"
    );
}

#[test]
fn the_document_type() {
    for (text, want) in [
        ("<!DOCTYPE a><a/>", "<!a||><{}a></>"),
        ("<!DOCTYPE a SYSTEM \"a.dtd\"><a/>", "<!a||a.dtd><{}a></>"),
        (
            "<!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.0 Strict//EN' 'x.dtd' ><html/>",
            "<!html|-//W3C//DTD XHTML 1.0 Strict//EN|x.dtd><{}html></>",
        ),
        // The internal subset is passed over: no default attribute, no
        // comment, no processing instruction of it.
        (
            "<!DOCTYPE a [ <!ELEMENT a (#PCDATA)> <!ATTLIST a b CDATA \"d>\"> <!-- c --> <?p d?> %pe; ]><a/>",
            "<!a||><{}a></>",
        ),
        (
            "<?xml version=\"1.0\"?><!-- c --><!DOCTYPE a><!-- d --><a/>",
            "#\" c \"<!a||>#\" d \"<{}a></>",
        ),
        // The event of the type comes before the errors of its end.
        ("<!DOCTYPE a", "<!a||> !1:12"),
        ("<!DOCTYPE a [<!ELEMENT a", "<!a||> !1:25"),
        ("<!DOCTYPE a [<!ENTITY e 'x>", "<!a||> !1:28"),
        ("<!DOCTYPE a><!DOCTYPE a><a/>", "<!a||> !1:14"),
        ("<!DOCTYPE><a/>", " !1:10"),
        ("<a/><!DOCTYPE a>", "<{}a></> !1:5"),
        ("<a><!DOCTYPE a></a>", "<{}a> !1:5"),
    ] {
        assert_eq!(dump(text), want, "{text}");
    }
}

#[test]
fn namespaces_are_resolved_in_their_scope() {
    const NS: &str = "http://www.w3.org/2000/xmlns/";
    const XML: &str = "http://www.w3.org/XML/1998/namespace";
    for (text, want) in [
        (
            "<a xmlns=\"urn:x\"><b/></a>".to_owned(),
            format!("<{{urn:x}}a {{{NS}}}xmlns=\"urn:x\"><{{urn:x}}b></></>"),
        ),
        (
            "<p:a xmlns:p=\"urn:p\"><p:b/><c/></p:a>".to_owned(),
            format!("<{{urn:p}}p:a {{{NS}}}xmlns:p=\"urn:p\"><{{urn:p}}p:b></><{{}}c></></>"),
        ),
        (
            "<a xmlns=\"urn:x\" b=\"1\"><b xmlns=\"\"><c/></b><d/></a>".to_owned(),
            format!(
                "<{{urn:x}}a {{{NS}}}xmlns=\"urn:x\" {{}}b=\"1\"><{{}}b {{{NS}}}xmlns=\"\"><{{}}c></></>\
                 <{{urn:x}}d></></>"
            ),
        ),
        (
            "<a xmlns:p=\"urn:1\"><b xmlns:p=\"urn:2\"><p:c p:d=\"1\"/></b><p:e/></a>".to_owned(),
            format!(
                "<{{}}a {{{NS}}}xmlns:p=\"urn:1\"><{{}}b {{{NS}}}xmlns:p=\"urn:2\">\
                 <{{urn:2}}p:c {{urn:2}}p:d=\"1\"></></><{{urn:1}}p:e></></>"
            ),
        ),
        // The declaration is in scope for its own tag.
        (
            "<p:a p:b=\"1\" xmlns:p=\"urn:p\"/>".to_owned(),
            format!("<{{urn:p}}p:a {{urn:p}}p:b=\"1\" {{{NS}}}xmlns:p=\"urn:p\"></>"),
        ),
        (
            "<xml:a xml:lang=\"en\"/>".to_owned(),
            format!("<{{{XML}}}xml:a {{{XML}}}xml:lang=\"en\"></>"),
        ),
        // Chrome drops the declaration of the prefix `xml`.
        (format!("<a xmlns:xml=\"{XML}\"/>"), "<{}a></>".to_owned()),
        (
            "<a xmlns:p=\"urn:p\" p:xmlns=\"1\" xmlnsx=\"2\"/>".to_owned(),
            format!("<{{}}a {{{NS}}}xmlns:p=\"urn:p\" {{urn:p}}p:xmlns=\"1\" {{}}xmlnsx=\"2\"></>"),
        ),
    ] {
        assert_eq!(dump(&text), want, "{text}");
    }
}

/// Errors of Namespaces in XML: all at the end of the start tag.
#[test]
fn namespace_errors() {
    for (text, column) in [
        ("<p:a/>", 5),
        ("<a p:b=\"1\"/>", 11),
        ("<a xmlns:p=\"urn:p\"><p:b></p:c></a>", 31),
        (
            "<a xmlns:p=\"urn:p\" xmlns:q=\"urn:p\" p:b=\"1\" q:b=\"2\"/>",
            51,
        ),
        ("<a xmlns:p=\"\"/>", 14),
        ("<a:b:c xmlns:a=\"urn:a\"/>", 23),
        ("<:a/>", 4),
        ("<a:/>", 4),
        ("<a:1/>", 5),
        ("<a xmlns:xmlns=\"urn:x\"/>", 23),
        ("<a xmlns:xml=\"urn:x\"/>", 21),
        ("<a xmlns:p=\"http://www.w3.org/XML/1998/namespace\"/>", 50),
        ("<a xmlns=\"http://www.w3.org/2000/xmlns/\"/>", 41),
        ("<xmlns:a/>", 9),
        ("<a xmlns:p:q=\"urn:x\"/>", 21),
    ] {
        assert_eq!(error(text), Some((1, column)), "{text}");
    }
}

#[test]
fn references() {
    assert_eq!(
        dump("<a b=\"&lt;&gt;&amp;&quot;&apos;\">&lt;&gt;&amp;&quot;&apos;</a>"),
        "<{}a {}b=\"<>&\\\"'\">T\"<>&\\\"'\"</>"
    );
    assert_eq!(
        dump("<a>&#65;&#x42;&#x1F600;&#xfffd;</a>"),
        "<{}a>T\"AB\u{1F600}\u{fffd}\"</>"
    );
    let last = parse("<a>&#x10FFFF;</a>", ROOM).unwrap();
    assert_eq!(last.events[1], Event::Text("\u{10FFFF}".to_owned()));
    for (text, column) in [
        ("<a>x&bad;y</a>", 10),
        ("<a>x&#0;y</a>", 9),
        ("<a>x&#xD800;y</a>", 13),
        ("<a>x&#x110000;y</a>", 15),
        ("<a>x&#xFFFE;y</a>", 13),
        ("<a>x&#99999999999;y</a>", 19),
        ("<a>x&lt y</a>", 8),
        ("<a>x & y</a>", 7),
        ("<a>x&#;y</a>", 7),
        ("<a>x&#x;y</a>", 8),
        ("<a>x&#12</a>", 9),
        ("<a b=\"&bad;\"/>", 12),
        ("<a b=\"&#1;\"/>", 11),
    ] {
        assert_eq!(error(text), Some((1, column)), "{text}");
    }
}

/// Entities of plain text are expanded in content and in attribute values
/// (the answers are Chrome's), up to a limit for the document.
#[test]
fn entities_of_plain_text() {
    let with = |value: &str, rest: &str| dump(&format!("<!DOCTYPE a [<!ENTITY e {value}>]>{rest}"));
    assert_eq!(
        with("'http://www.w3.org/2000/svg'", "<svg xmlns=\"&e;\"/>"),
        dump("<!DOCTYPE a><svg xmlns=\"http://www.w3.org/2000/svg\"/>")
    );
    assert_eq!(
        with("\"hi\r\n\tthere\"", "<a b=\"1&e;2\">x&e;y</a>"),
        dump("<!DOCTYPE a><a b=\"1hi  there2\">xhi\n\tthere\u{79}</a>")
    );
    assert_eq!(
        with("\"a'b>\"", "<a b='&e;'/>"),
        dump("<!DOCTYPE a><a b=\"a'b>\"/>")
    );
    assert_eq!(with("''", "<a>x&e;y</a>"), dump("<!DOCTYPE a><a>xy</a>"));
    // Two declarations: the first binds.
    assert_eq!(
        with("'one'><!ENTITY e 'two'", "<a>&e;</a>"),
        dump("<!DOCTYPE a><a>one</a>")
    );
    // Not in a comment or a CDATA section.
    assert_eq!(
        with("'x'", "<a><![CDATA[&e;]]><!--&e;--></a>"),
        dump("<!DOCTYPE a><a><![CDATA[&e;]]><!--&e;--></a>")
    );
    // Values that are no plain text (some of them Chrome expands).
    let long = format!("'{}'", "x".repeat(super::MAX_ENTITY_TEXT + 1));
    for value in ["'a]]>b'", "'50%'", "'&#65;'", "'&f;'", "'a\u{1}'", &long] {
        let text = format!("<!DOCTYPE a [<!ENTITY e {value}>]><a>&e;</a>");
        assert!(error(&text).is_some(), "{value:.20}");
    }
    // No declaration of a value: Chrome refuses them too.
    for rest in ["'x' zz", "'x' 'y'", "'x' NDATA g", "'x'y"] {
        let text = format!("<!DOCTYPE a [<!ENTITY e {rest}>]><a>&e;</a>");
        assert!(error(&text).is_some(), "{rest}");
    }
    assert!(error("<!DOCTYPE a [<!ENTITY e'x'>]><a>&e;</a>").is_some());
    assert_eq!(with("'x' \n", "<a>&e;</a>"), dump("<!DOCTYPE a><a>x</a>"));
    // The limit of a document.
    let value = "x".repeat(super::MAX_ENTITY_TEXT);
    let many = |count: usize| {
        let references = "&e;".repeat(count);
        error(&format!(
            "<!DOCTYPE a [<!ENTITY e '{value}'>]><a>{references}</a>"
        ))
    };
    let fits = super::MAX_EXPANSION / super::MAX_ENTITY_TEXT;
    assert_eq!(many(fits), None);
    assert!(many(fits + 1).is_some());
}

/// No entity with markup is expanded and nothing is loaded.
#[test]
fn entities_of_a_document_type() {
    // Declared in the internal subset: an error, not an expansion.
    assert_eq!(
        dump("<!DOCTYPE a [<!ENTITY e \"x<b/>y\">]><a>&e;</a>"),
        "<!a||><{}a> !1:42"
    );
    assert_eq!(
        dump(
            "<!DOCTYPE a SYSTEM \"a.dtd\" [<!ENTITY e SYSTEM \"http://x.invalid/\">]><a b=\"&e;\"/>"
        ),
        "<!a||a.dtd> !1:78"
    );
    // An entity of another resource: nothing is read. In content the
    // reference gives nothing (XML 1.0 §4.4.3); in a value it is an error.
    let external =
        "<!DOCTYPE a [<!ENTITY e SYSTEM \"http://x.invalid/\"><!ENTITY f PUBLIC 'p' 's'>]>";
    assert_eq!(
        dump(&format!("{external}<a>x&e;&f;y</a>")),
        "<!a||><{}a>T\"xy\"</>"
    );
    assert!(error(&format!("{external}<a b=\"&f;\"/>")).is_some());
    // An unparsed entity, and the first declaration of a name binds.
    let unparsed = "<!DOCTYPE a [<!NOTATION n SYSTEM 'n'><!ENTITY e SYSTEM 'NDATA' NDATA n>]>";
    assert!(error(&format!("{unparsed}<a>&e;</a>")).is_some());
    let first = "<!DOCTYPE a [<!ENTITY e SYSTEM 's'><!ENTITY e 'x'><!ENTITY f 'NDATA'><!ENTITY f SYSTEM 's'>]>";
    assert_eq!(error(&format!("{first}<a>&e;</a>")), None);
    assert_eq!(
        dump(&format!("{first}<a>&f;</a>")),
        "<!a||><{}a>T\"NDATA\"</>"
    );
    // A parameter entity is not one that content names.
    assert_eq!(
        dump("<!DOCTYPE a [<!ENTITY % e \"x\">]><a>&e;</a>"),
        "<!a||><{}a> !1:39"
    );
    // Not declared, and nothing says that a declaration can be elsewhere.
    assert_eq!(dump("<!DOCTYPE a><a>&e;</a>"), "<!a||><{}a> !1:19");
    // An external subset or a parameter entity reference can declare it:
    // no error (XML 1.0 §4.1), and nothing is read, so the text is empty.
    assert_eq!(
        dump("<!DOCTYPE a SYSTEM \"a.dtd\"><a>x&e;y</a>"),
        "<!a||a.dtd><{}a>T\"xy\"</>"
    );
    assert_eq!(
        dump("<!DOCTYPE a SYSTEM \"a.dtd\"><a>&e;</a>"),
        "<!a||a.dtd><{}a></>"
    );
    assert_eq!(dump("<!DOCTYPE a [%p;]><a>&e;</a>"), "<!a||><{}a></>");
    // The entities of HTML, for the public identifiers of XHTML only.
    let xhtml = "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \"x.dtd\">";
    let text = format!("{xhtml}<html>a&nbsp;b&eacute;&NotEqualTilde;&nope;</html>");
    let parsed = parse(&text, ROOM).unwrap();
    assert!(parsed.failure.is_none());
    let text = Event::Text("a\u{a0}b\u{e9}\u{2242}\u{338}".to_owned());
    assert_eq!(parsed.events[2], text);
    assert_eq!(dump("<html>a&nbsp;b</html>"), "<{}html> !1:14");
    assert_eq!(
        dump("<!DOCTYPE html PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x.dtd\"><html>&nbsp;</html>"),
        "<!html|-//W3C//DTD SVG 1.1//EN|x.dtd><{}html></>"
    );
}

/// The first error of a document and where Chrome reports it.
#[test]
fn errors_and_their_positions() {
    for (text, want) in [
        ("", " !1:1"),
        ("   ", " !1:4"),
        ("text", " !1:1"),
        ("text<a/>", " !1:1"),
        ("<a>", "<{}a> !1:4"),
        ("<a><b></a>", "<{}a><{}b> !1:11"),
        ("<a></b>", "<{}a> !1:8"),
        ("<A></a>", "<{}A> !1:8"),
        ("<a/><b/>", "<{}a></> !1:5"),
        ("<a/>text", "<{}a></> !1:5"),
        // Text is kept when a tag follows it, and lost before an error.
        (
            "<a>one<b>two</b>three<c></a>",
            "<{}a>T\"one\"<{}b>T\"two\"</>T\"three\"<{}c> !1:29",
        ),
        ("<a>x<![CDATA[y</a>", "<{}a> !1:19"),
        ("<a>x<!-- y</a>", "<{}a> !1:15"),
        ("<a>x<?p y</a>", "<{}a> !1:14"),
        ("<a>x<!-- a -- b -->y</a>", "<{}a> !1:12"),
        ("<a><!-- a ---></a>", "<{}a> !1:11"),
        ("<a>x]]>y</a>", "<{}a> !1:5"),
        ("<a b=c/>", " !1:6"),
        ("<a b/>", " !1:5"),
        ("<a b=\"1\" b=\"2\"/>", " !1:15"),
        ("<a b=\"x<y\"/>", " !1:8"),
        ("<a b=\"1\"c=\"2\"/>", " !1:9"),
        ("<a b=\"1/>", " !1:10"),
        ("<1a/>", " !1:2"),
        ("<a><1b/></a>", "<{}a> !1:5"),
        ("< a/>", " !1:2"),
        ("<a/", " !1:3"),
        ("<a", " !1:3"),
        ("<a></a", "<{}a> !1:7"),
        ("<a></ a>", "<{}a> !1:7"),
        ("<a></1>", "<{}a> !1:6"),
        ("<a></>", "<{}a> !1:7"),
        ("<a></ >", "<{}a> !1:8"),
        ("<a></", "<{}a> !1:6"),
        ("<a>\u{1}</a>", "<{}a> !1:4"),
        ("<a>\u{fffe}</a>", "<{}a> !1:4"),
        ("<a>\u{ffff}</a>", "<{}a> !1:4"),
        ("<a b=\"\u{1}\"/>", " !1:7"),
        ("<a><!--\u{b}--></a>", "<{}a> !1:8"),
        (" <?xml version=\"1.0\"?><a/>", " !1:7"),
        ("<?xml version=\"1.0\"?>", " !1:22"),
        ("<!-- c -->", "#\" c \" !1:11"),
        ("<a><?xml version=\"1.0\"?></a>", "<{}a> !1:9"),
        ("<a><?XML x?></a>", "<{}a> !1:9"),
        ("<?xml?><a/>", " !1:6"),
        ("<?xml version=\"2.0\"?><a/>", " !1:20"),
        ("<?xml encoding=\"UTF-8\"?><a/>", " !1:7"),
        ("<?xml version=\"1.0\" standalone=\"maybe\"?><a/>", " !1:39"),
        ("<?xml version=\"1.0\"", " !1:20"),
        ("<a><?p</a>", "<{}a> !1:7"),
        // Lines end with LF, CR LF or CR; the column counts characters.
        (
            "<a>\n <b>\n  <c>\n </b>\n</a>",
            "<{}a>T\"\\n \"<{}b>T\"\\n  \"<{}c> !4:6",
        ),
        ("<a>\r\n<b>\r\n</a>", "<{}a>T\"\\n\"<{}b> !3:5"),
        ("<a>\r\r\r   &x;</a>", "<{}a> !4:7"),
        ("<a>\u{e9}\u{4e2d}\u{1F600}&x;</a>", "<{}a> !1:10"),
    ] {
        assert_eq!(dump(text), want, "{text:?}");
    }
}

#[test]
fn a_tag_with_many_attributes_is_checked_with_a_set() {
    let many = repeated(300, |i| format!(" a{i}=\"{i}\""));
    let parsed = parse(&format!("<a{many}/>"), ROOM).unwrap();
    assert!(parsed.failure.is_none());
    assert!(matches!(&parsed.events[0], Event::Start { attrs, .. } if attrs.len() == 300));
    assert!(error(&format!("<a{many} a150=\"x\"/>")).is_some());
    assert!(error(&format!("<a{many} a299=\"x\"/>")).is_some());
    let prefixed = repeated(300, |i| format!(" p:a{i}=\"{i}\""));
    let text = format!("<a xmlns:p=\"urn:p\" xmlns:q=\"urn:p\"{prefixed}");
    assert!(error(&format!("{text}/>")).is_none());
    assert!(error(&format!("{text} q:a7=\"x\"/>")).is_some());
}

#[test]
fn the_bounds_of_a_document() {
    // The depth of the elements.
    let nested = |depth: usize| format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth));
    assert_eq!(error(&nested(MAX_DEPTH)), None);
    let deep = parse(&nested(MAX_DEPTH + 1), ROOM).unwrap();
    assert_eq!(
        deep.failure.map(|f| (f.line, f.column)),
        Some((1, 3 * MAX_DEPTH + 3))
    );
    assert_eq!(deep.events.len(), MAX_DEPTH);
    // The namespace declarations in scope.
    let declarations = |count: usize| -> String {
        let all = repeated(count, |i| format!(" xmlns:p{i}=\"urn:{i}\""));
        format!("<a{all}><p0:b/></a>")
    };
    assert_eq!(error(&declarations(MAX_BINDINGS)), None);
    assert!(error(&declarations(MAX_BINDINGS + 1)).is_some());
    // Declarations that went out of scope do not count.
    let siblings = repeated(2 * MAX_BINDINGS, |i| format!("<b xmlns:p{i}=\"urn:{i}\"/>"));
    assert_eq!(error(&format!("<a>{siblings}</a>")), None);
    // The room of the caller: nodes, then bytes.
    let room = |nodes, bytes| Room { nodes, bytes };
    assert!(parse("<a><b/>x<!--c--></a>", room(4, 100)).is_ok());
    assert_eq!(
        parse("<a><b/>x<!--c--></a>", room(3, 100)).unwrap_err(),
        OverLimit::Nodes
    );
    assert_eq!(
        parse("<a>0123456789</a>", room(4, 10)).unwrap_err(),
        OverLimit::Bytes
    );
    assert!(parse("<a>012345678</a>", room(4, 10)).is_ok());
    assert_eq!(
        parse("<a b=\"0123456789\"/>", room(4, 10)).unwrap_err(),
        OverLimit::Bytes
    );
}

/// Every prefix of each sample, and each sample with one character
/// replaced: the parser ends without a panic, and a failure has a position
/// inside the text.
#[test]
fn no_text_makes_the_parser_panic() {
    let samples = [
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<!DOCTYPE a PUBLIC \"p\" 's' [<!ENTITY e \"v\"> <!ENTITY % q 'r'> %q; <!--c--> <?p d?>]>\n<p:a xmlns:p=\"urn:p\" xmlns=\"urn:d\" p:b=\"1&amp;&#x41;\">t&lt;<![CDATA[c]]]>]]><!-- c --><?pi d?><b xml:lang='en'/>\u{e9}\u{4e2d}\u{1F600}&e;</p:a><!--e-->",
        "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.1//EN\" \"x\"><html xmlns=\"http://www.w3.org/1999/xhtml\"><body a = 'b' >&nbsp;&#160;]]&gt;</body ></html>",
        "\u{feff}<a>\r\n<b>\r</b>\t<c d=\"\r\n\"/></a>\n",
    ];
    let replacements = [
        '<', '>', '&', ';', '"', '\'', '/', '?', '!', '[', ']', '-', ':', '=', '#', '%', ' ', '\r',
        '\u{0}', '\u{fffe}', '\u{e9}', 'x',
    ];
    let check = |text: &str| {
        let parsed = parse(text, ROOM).expect("the document fits");
        if let Some(failure) = parsed.failure {
            let lines = text.split(['\n', '\r']).count();
            assert!(failure.line >= 1 && failure.line <= lines, "{text:?}");
            assert!(
                failure.column >= 1 && failure.column <= text.chars().count() + 1,
                "{text:?}"
            );
        }
    };
    for sample in samples {
        let ends = sample.char_indices().map(|(i, _)| i).chain([sample.len()]);
        for end in ends {
            check(&sample[..end]);
        }
        for (i, c) in sample.char_indices() {
            for replacement in replacements {
                let mut text = String::with_capacity(sample.len() + 4);
                text.push_str(&sample[..i]);
                text.push(replacement);
                text.push_str(&sample[i + c.len_utf8()..]);
                check(&text);
            }
        }
    }
}
