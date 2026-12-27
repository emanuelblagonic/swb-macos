//! A parser of XML 1.0 documents with namespaces, for `DOMParser` (ADR
//! 0069). [`parse`] reads a string and gives the events of the document
//! in order, and the first well-formedness error if there is one; the
//! events before the error stay. `xml/build.rs` makes the nodes.
//!
//! The grammar is that of XML 1.0 (Fifth Edition) and of Namespaces in
//! XML 1.0: <https://www.w3.org/TR/xml/>, <https://www.w3.org/TR/xml-names/>.
//! Each function names its production.
//!
//! Bounds, because the text comes from a page:
//!
//! - Nothing is read from outside the string: no external subset, no
//!   external entity.
//! - Of the entities that the internal subset declares only those of plain
//!   text are expanded (drawing programs write the namespaces of an SVG
//!   file so): a value of at most [`MAX_ENTITY_TEXT`] bytes without markup
//!   and without references, and at most [`MAX_EXPANSION`] bytes in one
//!   document, so a short document cannot grow. A reference to another
//!   one is an error. The predefined entities and character references
//!   work, and the entities of HTML in a document whose type has a public
//!   identifier of XHTML (the HTML Standard gives that list).
//! - Elements nest at most [`MAX_DEPTH`] deep; a deeper start tag is an
//!   error.
//! - The events and their bytes are at most the [`Room`] of the caller.
//! - The parser has no recursion.
//!
//! The positions of errors are those where Chromium 148 reports the same
//! error, as far as the probe cases of `tools/probes/dom-xml-parser.json`
//! measure them. The messages are swb's own.

use std::collections::{HashMap, HashSet};

use html5ever::{LocalName, Namespace, Prefix, QualName};

use crate::mutation::{attribute_bytes, name_bytes};
use crate::parser::MAX_TREE_DEPTH;
use crate::tree::Attribute;

/// The namespace of the prefix `xml`.
pub(crate) const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";
/// The namespace of the attributes that declare namespaces.
pub(crate) const XMLNS_NAMESPACE: &str = "http://www.w3.org/2000/xmlns/";

/// The deepest nesting of elements: that of the HTML parser. Chromium takes
/// 5,000 or more.
pub(crate) const MAX_DEPTH: usize = MAX_TREE_DEPTH;

/// The namespace declarations that can be in scope at once. A document
/// of a page could otherwise make every lookup of a prefix long.
const MAX_BINDINGS: usize = 256;

/// Up to this count the attributes of a tag are compared one with
/// another; a tag with more uses a set.
const SCANNED_ATTRIBUTES: usize = 8;

/// The longest `encoding` of an XML declaration that a document keeps (a
/// longer one reads as no encoding).
const MAX_ENCODING_BYTES: usize = 256;

/// The longest value of an entity of the internal subset that is expanded.
const MAX_ENTITY_TEXT: usize = 1024;

/// The bytes that the entities of the internal subset can give a document.
const MAX_EXPANSION: usize = 1 << 20;

/// The public identifiers whose documents may use the entities of HTML.
/// <https://html.spec.whatwg.org/multipage/xhtml.html#parsing-xhtml-documents>
const XHTML_PUBLIC_IDS: [&str; 9] = [
    "-//W3C//DTD XHTML 1.0 Transitional//EN",
    "-//W3C//DTD XHTML 1.1//EN",
    "-//W3C//DTD XHTML 1.0 Strict//EN",
    "-//W3C//DTD XHTML 1.0 Frameset//EN",
    "-//W3C//DTD XHTML Basic 1.0//EN",
    "-//W3C//DTD XHTML 1.1 plus MathML 2.0//EN",
    "-//W3C//DTD XHTML 1.1 plus MathML 2.0 plus SVG 1.1//EN",
    "-//W3C//DTD MathML 2.0//EN",
    "-//WAPFORUM//DTD XHTML Mobile 1.0//EN",
];

/// One step of a document, in document order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// The document type declaration (before its internal subset).
    Doctype {
        name: String,
        public_id: String,
        system_id: String,
    },
    /// A start tag, with the namespaces resolved.
    Start {
        name: QualName,
        attrs: Vec<Attribute>,
    },
    /// The end of the last open element.
    End,
    /// Character data, with the references resolved.
    Text(String),
    /// A CDATA section.
    Cdata(String),
    /// A comment.
    Comment(String),
    /// A processing instruction.
    Instruction { target: String, data: String },
}

/// The first well-formedness error of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    /// The line, from 1.
    pub(crate) line: usize,
    /// The column in characters, from 1.
    pub(crate) column: usize,
    /// What is wrong.
    pub(crate) message: String,
}

/// What the XML declaration says (`xmlEncoding`, `xmlStandalone`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Declaration {
    /// The `encoding`, as written.
    pub(crate) encoding: Option<String>,
    /// True for `standalone="yes"`.
    pub(crate) standalone: bool,
}

/// What [`parse`] gives.
#[derive(Debug)]
pub(crate) struct Parsed {
    /// The XML declaration, if the text has a well-formed one.
    pub(crate) declaration: Declaration,
    /// The events before the error, or all of them.
    pub(crate) events: Vec<Event>,
    /// The error, if the document is not well-formed.
    pub(crate) failure: Option<Failure>,
}

/// The nodes and bytes that a document may have.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Room {
    pub(crate) nodes: usize,
    pub(crate) bytes: usize,
}

/// The document does not fit the [`Room`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverLimit {
    Nodes,
    Bytes,
}

/// Why the parser stops before the end.
enum Stop {
    /// A well-formedness error at a byte offset.
    Malformed(usize, String),
    Over(OverLimit),
}

type Step<T> = Result<T, Stop>;

/// The error `message` at the byte `offset` of the text.
fn fail<T>(offset: usize, message: impl Into<String>) -> Step<T> {
    Err(Stop::Malformed(offset, message.into()))
}

/// What the document type says about entity references.
#[derive(Default)]
struct Doctype {
    /// The entities of HTML are defined.
    html_entities: bool,
    /// The type has an external identifier or its subset has a parameter
    /// entity reference: a reference to an entity without a declaration is
    /// then no well-formedness error (XML 1.0 §4.1), and gives nothing.
    open: bool,
    /// The general entities that the internal subset declares. The first
    /// declaration of a name binds (XML 1.0 §4.2).
    declared: HashMap<String, Declared>,
}

/// A general entity of the internal subset.
enum Declared {
    /// Its value is this text, with the line breaks of XML 1.0 §2.11.
    Text(String),
    /// Its value is in the declaration and has markup or references, or is
    /// long. swb does not expand it.
    Internal,
    /// A parsed entity of another resource. swb does not read it.
    External,
    /// An unparsed entity (`NDATA`): no reference may name it.
    Unparsed,
}

/// The value of an entity declaration, whose rest after the name and the
/// white space is `rest`, if it is plain text that can stand in content and
/// in an attribute value and nothing follows it in the declaration.
fn plain_value(rest: &str) -> Option<String> {
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let (value, after) = rest.get(1..)?.split_once(quote)?;
    let ends = after
        .trim_start_matches([' ', '\t', '\r', '\n'])
        .starts_with('>');
    let plain = ends
        && value.len() <= MAX_ENTITY_TEXT
        && !value.contains(['<', '&', '%'])
        && !value.contains("]]>")
        && value.chars().all(is_char);
    plain.then(|| value.replace("\r\n", "\n").replace('\r', "\n"))
}

struct Parser<'a> {
    input: &'a str,
    pos: usize,
    events: Vec<Event>,
    room: Room,
    /// The nodes and the bytes of the events so far.
    nodes: usize,
    bytes: usize,
    /// The names of the open elements, as written.
    open: Vec<&'a str>,
    /// The namespace declarations in scope: the prefix (empty for the
    /// default namespace) and the name.
    bindings: Vec<(Box<str>, String)>,
    /// For each open element, the count of the declarations outside it.
    scopes: Vec<usize>,
    doctype: Option<Doctype>,
    /// The bytes that entities of the document type gave so far.
    expanded: usize,
    declaration: Declaration,
}

/// A parser at the start of `input`, with `scope` in scope.
fn parser_of<'a>(input: &'a str, room: Room, scope: &[(String, String)]) -> Parser<'a> {
    let bindings = scope
        .iter()
        .take(MAX_BINDINGS)
        .map(|(prefix, namespace)| (prefix.as_str().into(), namespace.clone()))
        .collect();
    Parser {
        input,
        pos: 0,
        events: Vec::new(),
        room,
        nodes: 0,
        bytes: 0,
        open: Vec::new(),
        bindings,
        scopes: Vec::new(),
        doctype: None,
        expanded: 0,
        declaration: Declaration::default(),
    }
}

/// Parses `input` as an XML document.
///
/// # Errors
///
/// [`OverLimit`] if the document has more nodes or bytes than `room`.
pub(crate) fn parse(input: &str, room: Room) -> Result<Parsed, OverLimit> {
    let mut parser = parser_of(input, room, &[]);
    let result = parser.document();
    finish(parser, result)
}

/// Parses `input` as the content of an element in whose scope the namespace
/// declarations `scope` are (the prefix, empty for the default namespace,
/// and the namespace name): "the XML fragment parsing algorithm".
/// <https://w3c.github.io/DOM-Parsing/#dfn-fragment-parsing-algorithm>
///
/// # Errors
///
/// [`OverLimit`] if the content has more nodes or bytes than `room`.
pub(crate) fn parse_fragment(
    input: &str,
    room: Room,
    scope: &[(String, String)],
) -> Result<Parsed, OverLimit> {
    let mut parser = parser_of(input, room, scope);
    let result = parser.fragment();
    finish(parser, result)
}

/// The result of a parser that has stopped.
fn finish(mut parser: Parser<'_>, result: Step<()>) -> Result<Parsed, OverLimit> {
    let input = parser.input;
    let failure = match result {
        Ok(()) => None,
        Err(Stop::Over(limit)) => return Err(limit),
        Err(Stop::Malformed(offset, message)) => {
            // Chrome loses the text that it read last before an error.
            if let Some(Event::Text(_)) = parser.events.last() {
                parser.events.pop();
            }
            let (line, column) = position(input, offset);
            Some(Failure {
                line,
                column,
                message,
            })
        }
    };
    Ok(Parsed {
        declaration: parser.declaration,
        events: parser.events,
        failure,
    })
}

/// The line and the column of the byte `offset` of `input`, each from 1. A
/// line ends with LF, CR LF or CR (XML 1.0 §2.11).
fn position(input: &str, offset: usize) -> (usize, usize) {
    let before = input.get(..offset).unwrap_or(input);
    let bytes = before.as_bytes();
    let (mut line, mut start) = (1, 0);
    for (i, &byte) in bytes.iter().enumerate() {
        let ends = byte == b'\n' || (byte == b'\r' && bytes.get(i + 1) != Some(&b'\n'));
        if ends {
            line += 1;
            start = i + 1;
        }
    }
    let column = before.get(start..).map_or(0, |s| s.chars().count()) + 1;
    (line, column)
}

/// `Char` (XML 1.0 §2.2).
fn is_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// `NameStartChar` (XML 1.0 §2.3).
pub(super) fn is_name_start(c: char) -> bool {
    matches!(c,
        ':' | 'A'..='Z' | '_' | 'a'..='z'
        | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}'
        | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}' | '\u{200C}'..='\u{200D}'
        | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}'
        | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}' | '\u{10000}'..='\u{EFFFF}')
}

/// `NameChar` (XML 1.0 §2.3).
pub(super) fn is_name_char(c: char) -> bool {
    is_name_start(c)
        || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}

/// The prefix and the local part of a qualified name (Namespaces in XML
/// §4); `None` for a name that is not one (`a:`, `:a`, `a:b:c`, `a:1`).
fn split_name(name: &str) -> Option<(Option<&str>, &str)> {
    let Some((prefix, local)) = name.split_once(':') else {
        return Some((None, name));
    };
    let starts = local.chars().next().is_some_and(is_name_start);
    (!prefix.is_empty() && starts && !local.contains(':')).then_some((Some(prefix), local))
}

/// The text of the HTML entity `name`.
fn html_entity(name: &str) -> Option<String> {
    let key = format!("{name};");
    let &(first, second) = html5ever::data::NAMED_ENTITIES.get(key.as_str())?;
    let mut text = String::new();
    for code in [first, second] {
        if code != 0 {
            text.push(char::from_u32(code)?);
        }
    }
    (!text.is_empty()).then_some(text)
}

/// The bytes that an event adds to its document: those that the arena
/// counts for the node (`mutation::data_bytes`).
fn event_bytes(event: &Event) -> usize {
    match event {
        Event::Doctype {
            name,
            public_id,
            system_id,
        } => name.len() + public_id.len() + system_id.len(),
        Event::Start { name, attrs } => {
            name_bytes(name) + attrs.iter().map(attribute_bytes).sum::<usize>()
        }
        Event::End => 0,
        Event::Text(text) | Event::Cdata(text) | Event::Comment(text) => text.len(),
        Event::Instruction { target, data } => target.len() + data.len(),
    }
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        self.input.get(self.pos..).unwrap_or("")
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// Passes `text` if the input continues with it.
    fn eat(&mut self, text: &str) -> bool {
        let found = self.rest().starts_with(text);
        if found {
            self.pos += text.len();
        }
        found
    }

    /// Adds `event`, within the room of the document.
    fn push(&mut self, event: Event) -> Step<()> {
        self.bytes += event_bytes(&event);
        self.nodes += usize::from(!matches!(event, Event::End));
        if self.nodes > self.room.nodes {
            return Err(Stop::Over(OverLimit::Nodes));
        }
        if self.bytes > self.room.bytes {
            return Err(Stop::Over(OverLimit::Bytes));
        }
        self.events.push(event);
        Ok(())
    }

    /// `S` (XML 1.0 §2.3): true if there was white space.
    fn skip_space(&mut self) -> bool {
        let rest = self.rest();
        let space = rest.len() - rest.trim_start_matches([' ', '\t', '\r', '\n']).len();
        self.pos += space;
        space > 0
    }

    /// `Name` (XML 1.0 §2.3).
    fn name(&mut self, what: &str) -> Step<&'a str> {
        let rest = self.rest();
        let mut end = 0;
        for (i, c) in rest.char_indices() {
            let fits = if i == 0 {
                is_name_start(c)
            } else {
                is_name_char(c)
            };
            if !fits {
                break;
            }
            end = i + c.len_utf8();
        }
        if end == 0 {
            return fail(self.pos, format!("{what} is expected"));
        }
        self.pos += end;
        Ok(rest.get(..end).unwrap_or(""))
    }

    /// Passes the characters of a run up to one of `stops`, a CR, or a
    /// character that XML does not allow, and adds them to `out`.
    fn run(&mut self, out: &mut String, stops: &[u8]) {
        let bytes = self.rest().as_bytes();
        // 0xEF starts U+FFFE and U+FFFF; the slow path checks it.
        let plain = |b: u8| (b >= 0x20 || b == b'\t' || b == b'\n') && b != 0xEF;
        let len = bytes
            .iter()
            .position(|&b| !plain(b) || stops.contains(&b))
            .unwrap_or(bytes.len());
        out.push_str(self.rest().get(..len).unwrap_or(""));
        self.pos += len;
    }

    /// One character of character data: a CR or CR LF is one LF (XML 1.0
    /// §2.11), a character outside `Char` is an error.
    fn character(&mut self, out: &mut String) -> Step<()> {
        let at = self.pos;
        let Some(c) = self.peek() else {
            return Ok(());
        };
        self.pos += c.len_utf8();
        if c == '\r' {
            if self.peek() != Some('\n') {
                out.push('\n');
            }
        } else if is_char(c) {
            out.push(c);
        } else {
            let code = u32::from(c);
            return fail(
                at,
                format!("the character U+{code:04X} is not allowed in XML"),
            );
        }
        Ok(())
    }

    /// `document` (XML 1.0 §2.1): the prolog, one element, and comments
    /// and processing instructions after it.
    fn document(&mut self) -> Step<()> {
        self.eat("\u{feff}");
        let rest = self.rest();
        if rest.starts_with("<?xml") && !rest.get(5..).is_some_and(|r| r.starts_with(is_name_char))
        {
            self.declaration()?;
        }
        let (mut root, mut doctype) = (false, false);
        loop {
            self.skip_space();
            let at = self.pos;
            if self.peek().is_none() {
                break;
            }
            if self.eat("<!--") {
                self.comment(true)?;
            } else if self.eat("<?") {
                self.instruction(true)?;
            } else if root {
                return fail(at, "there is content after the document element");
            } else if self.rest().starts_with("<!") {
                if doctype || !self.eat("<!DOCTYPE") {
                    return fail(at + 1, "a declaration is not allowed here");
                }
                self.doctype()?;
                doctype = true;
            } else if self.peek() == Some('<') {
                self.start_tag()?;
                while !self.open.is_empty() {
                    self.content()?;
                }
                root = true;
            } else {
                return fail(at, "a start tag is expected");
            }
        }
        if root {
            return Ok(());
        }
        let blank = self.input.trim_start_matches('\u{feff}').trim().is_empty();
        let message = if blank {
            "the document is empty"
        } else {
            "the document has no element"
        };
        fail(self.pos, message)
    }

    /// The content of an element that is not in the text: every item up to
    /// the end of the input, with no end tag left over.
    fn fragment(&mut self) -> Step<()> {
        while self.peek().is_some() || !self.open.is_empty() {
            self.content()?;
        }
        Ok(())
    }

    /// `XMLDecl` (XML 1.0 §2.8). The text is a string, so the encoding
    /// changes nothing; scripts read it as `xmlEncoding`.
    fn declaration(&mut self) -> Step<()> {
        self.pos += "<?xml".len();
        let mut spaced = self.skip_space();
        if !spaced || !self.eat("version") {
            return fail(self.pos, "the XML declaration has no version");
        }
        let version = self.pseudo_value()?;
        let minor = version.strip_prefix("1.").unwrap_or("");
        if minor.is_empty() || !minor.bytes().all(|b| b.is_ascii_digit()) {
            return fail(
                self.pos,
                format!("the XML version {version} is not supported"),
            );
        }
        spaced = self.skip_space();
        let mut declared = Declaration::default();
        if spaced && self.eat("encoding") {
            let name = self.pseudo_value()?;
            let fits = name.starts_with(|c: char| c.is_ascii_alphabetic())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
            if !fits {
                return fail(self.pos, "the name of the encoding is not valid");
            }
            declared.encoding = (name.len() <= MAX_ENCODING_BYTES).then(|| name.to_owned());
            spaced = self.skip_space();
        }
        if spaced && self.eat("standalone") {
            let value = self.pseudo_value()?;
            if value != "yes" && value != "no" {
                return fail(self.pos, "the standalone declaration is 'yes' or 'no'");
            }
            declared.standalone = value == "yes";
            self.skip_space();
        }
        if !self.eat("?>") {
            return fail(self.pos, "the XML declaration is not closed");
        }
        self.declaration = declared;
        Ok(())
    }

    /// `Eq` and a quoted value of the XML declaration.
    fn pseudo_value(&mut self) -> Step<&'a str> {
        self.skip_space();
        if !self.eat("=") {
            return fail(self.pos, "'=' is expected");
        }
        self.skip_space();
        self.literal()
    }

    /// A quoted literal without references (`SystemLiteral`, `PubidLiteral`
    /// and the values of the XML declaration).
    fn literal(&mut self) -> Step<&'a str> {
        let Some(quote @ ('"' | '\'')) = self.peek() else {
            return fail(self.pos, "a value in quotes is expected");
        };
        self.pos += 1;
        let rest = self.rest();
        let Some(len) = rest.find(quote) else {
            return fail(self.input.len(), "a value in quotes is not closed");
        };
        self.pos += len + 1;
        let value = rest.get(..len).unwrap_or("");
        if let Some((i, _)) = value.char_indices().find(|&(_, c)| !is_char(c)) {
            return fail(self.pos - 1 - len + i, "a character is not allowed in XML");
        }
        Ok(value)
    }

    /// `doctypedecl` (XML 1.0 §2.8), after `<!DOCTYPE`.
    fn doctype(&mut self) -> Step<()> {
        if !self.skip_space() {
            return fail(self.pos, "the document type has no name");
        }
        let name = self.name("the name of the document type")?;
        let spaced = self.skip_space();
        let (mut public_id, mut system_id) = ("", "");
        let mut facts = Doctype::default();
        if spaced && (self.rest().starts_with("SYSTEM") || self.rest().starts_with("PUBLIC")) {
            let public = self.eat("PUBLIC");
            if !public {
                self.pos += "SYSTEM".len();
            }
            if !self.skip_space() {
                return fail(self.pos, "an identifier is expected");
            }
            if public {
                public_id = self.literal()?;
                if !self.skip_space() {
                    return fail(self.pos, "a system identifier is expected");
                }
            }
            system_id = self.literal()?;
            facts.open = true;
            facts.html_entities = XHTML_PUBLIC_IDS.contains(&public_id);
        }
        self.push(Event::Doctype {
            name: name.to_owned(),
            public_id: public_id.to_owned(),
            system_id: system_id.to_owned(),
        })?;
        self.skip_space();
        if self.eat("[") {
            self.internal_subset(&mut facts)?;
            self.skip_space();
        }
        if !self.eat(">") {
            return fail(self.pos, "the document type is not closed");
        }
        self.doctype = Some(facts);
        Ok(())
    }

    /// `intSubset` (XML 1.0 §2.8), after `[`: the declarations are passed
    /// over. Only the general entities are kept, and whether there is a
    /// parameter entity reference.
    fn internal_subset(&mut self, facts: &mut Doctype) -> Step<()> {
        loop {
            self.skip_space();
            let at = self.pos;
            if self.eat("]") {
                return Ok(());
            } else if self.eat("%") {
                self.name("the name of a parameter entity")?;
                if !self.eat(";") {
                    return fail(self.pos, "';' is expected");
                }
                facts.open = true;
            } else if self.eat("<!--") {
                self.comment(false)?;
            } else if self.eat("<?") {
                self.instruction(false)?;
            } else if self.eat("<!ENTITY") {
                if !self.skip_space() {
                    return fail(self.pos, "the entity has no name");
                }
                let parameter = self.eat("%");
                self.skip_space();
                let name = self.name("the name of an entity")?;
                let spaced = self.skip_space();
                let rest = self.rest();
                let external = rest.starts_with("SYSTEM") || rest.starts_with("PUBLIC");
                let text = plain_value(rest).filter(|_| spaced);
                let unparsed = self.declaration_end("NDATA")?;
                let kind = match (external, unparsed) {
                    (false, _) => text.map_or(Declared::Internal, Declared::Text),
                    (true, false) => Declared::External,
                    (true, true) => Declared::Unparsed,
                };
                if !parameter {
                    facts.declared.entry(name.to_owned()).or_insert(kind);
                }
            } else if self.eat("<!") {
                self.declaration_end("")?;
            } else {
                return fail(at, "the document type is not closed");
            }
        }
    }

    /// Passes the rest of a markup declaration: up to its `>`, which is
    /// not inside a quoted literal. True if `keyword` (not empty) is in
    /// it, outside the literals.
    fn declaration_end(&mut self, keyword: &str) -> Step<bool> {
        let mut found = false;
        loop {
            let rest = self.rest();
            let Some(len) = rest.find(['>', '"', '\'']) else {
                return fail(self.input.len(), "a declaration is not closed");
            };
            let plain = rest.get(..len).unwrap_or("");
            found |= !keyword.is_empty() && plain.contains(keyword);
            self.pos += len;
            if self.eat(">") {
                return Ok(found);
            }
            self.literal()?;
        }
    }

    /// `Comment` (XML 1.0 §2.5), after `<!--`. `keep` makes its event.
    fn comment(&mut self, keep: bool) -> Step<()> {
        let mut text = String::new();
        loop {
            self.run(&mut text, b"-");
            if self.eat("-->") {
                break;
            } else if self.rest().starts_with("--") {
                return fail(self.pos, "'--' is not allowed in a comment");
            } else if self.peek().is_none() {
                return fail(self.pos, "the comment is not closed");
            }
            self.character(&mut text)?;
        }
        if keep {
            self.push(Event::Comment(text))?;
        }
        Ok(())
    }

    /// `PI` (XML 1.0 §2.6), after `<?`. `keep` makes its event.
    fn instruction(&mut self, keep: bool) -> Step<()> {
        let target = self.name("the target of a processing instruction")?;
        if target.eq_ignore_ascii_case("xml") {
            let message = "an XML declaration is allowed only at the start of the document";
            return fail(self.pos, message);
        }
        let mut data = String::new();
        if !self.eat("?>") {
            if !self.skip_space() {
                return fail(self.pos, "white space is expected after the target");
            }
            loop {
                self.run(&mut data, b"?");
                if self.eat("?>") {
                    break;
                } else if self.peek().is_none() {
                    return fail(self.pos, "the processing instruction is not closed");
                }
                self.character(&mut data)?;
            }
        }
        if keep {
            self.push(Event::Instruction {
                target: target.to_owned(),
                data,
            })?;
        }
        Ok(())
    }

    /// One item of `content` (XML 1.0 §3.1) of the last open element.
    fn content(&mut self) -> Step<()> {
        let at = self.pos;
        if self.peek().is_none() {
            let name = self.open.last().copied().unwrap_or("");
            return fail(at, format!("the element {name} is not closed"));
        }
        if self.eat("<!--") {
            self.comment(true)
        } else if self.eat("<![CDATA[") {
            self.cdata()
        } else if self.eat("<?") {
            self.instruction(true)
        } else if self.eat("</") {
            self.end_tag()
        } else if self.rest().starts_with("<!") {
            fail(at + 1, "a declaration is not allowed here")
        } else if self.peek() == Some('<') {
            self.start_tag()
        } else {
            self.text()
        }
    }

    /// `CharData` and `Reference` (XML 1.0 §2.4, §4.1) up to the next `<`.
    fn text(&mut self) -> Step<()> {
        let mut text = String::new();
        loop {
            self.run(&mut text, b"<&]");
            match self.peek() {
                None | Some('<') => break,
                Some('&') => self.reference(&mut text, false)?,
                Some(']') if self.rest().starts_with("]]>") => {
                    return fail(self.pos, "']]>' is not allowed in text");
                }
                Some(_) => self.character(&mut text)?,
            }
        }
        if text.is_empty() {
            // A reference that gives nothing.
            return Ok(());
        }
        self.push(Event::Text(text))
    }

    /// `CDSect` (XML 1.0 §2.7), after `<![CDATA[`.
    fn cdata(&mut self) -> Step<()> {
        let mut text = String::new();
        loop {
            self.run(&mut text, b"]");
            if self.eat("]]>") {
                break;
            } else if self.peek().is_none() {
                return fail(self.pos, "the CDATA section is not closed");
            }
            self.character(&mut text)?;
        }
        self.push(Event::Cdata(text))
    }

    /// `Reference` (XML 1.0 §4.1) at `&`, in content or in the value of an
    /// attribute: its text goes to `out`.
    fn reference(&mut self, out: &mut String, attribute: bool) -> Step<()> {
        self.pos += 1;
        if self.eat("#") {
            let radix = if self.eat("x") { 16 } else { 10 };
            let rest = self.rest();
            let len = rest
                .find(|c: char| !c.is_digit(radix))
                .unwrap_or(rest.len());
            self.pos += len;
            if len == 0 || !self.eat(";") {
                return fail(self.pos, "a character reference is not complete");
            }
            let digits = rest.get(..len).unwrap_or("");
            let character = u32::from_str_radix(digits, radix)
                .ok()
                .and_then(char::from_u32)
                .filter(|&c| is_char(c));
            let Some(character) = character else {
                return fail(self.pos, "a character reference names no character of XML");
            };
            out.push(character);
            return Ok(());
        }
        let name = self.name("the name of an entity")?;
        if !self.eat(";") {
            return fail(self.pos, format!("the reference to {name} has no ';'"));
        }
        match name {
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "amp" => out.push('&'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => self.entity(name, out, attribute)?,
        }
        Ok(())
    }

    /// A reference to an entity that XML does not predefine.
    fn entity(&mut self, name: &str, out: &mut String, attribute: bool) -> Step<()> {
        let Some(doctype) = &self.doctype else {
            return fail(self.pos, format!("the entity {name} is not defined"));
        };
        let message = match doctype.declared.get(name) {
            Some(Declared::Text(text)) => {
                self.expanded = self.expanded.saturating_add(text.len());
                if self.expanded > MAX_EXPANSION {
                    return fail(
                        self.pos,
                        "the entities of the document type give too much text",
                    );
                }
                if attribute {
                    // XML 1.0 §3.3.3: literal white space becomes a space.
                    out.extend(text.chars().map(|c| if c < ' ' { ' ' } else { c }));
                } else {
                    out.push_str(text);
                }
                return Ok(());
            }
            Some(Declared::Internal) => format!(
                "the entity {name} is declared in the document type; swb does not expand such entities"
            ),
            // XML 1.0 §4.1, "Parsed Entity".
            Some(Declared::Unparsed) => format!("the entity {name} is not parsed"),
            // §3.1, "No External Entity References".
            Some(Declared::External) if attribute => {
                format!("the value of an attribute refers to the external entity {name}")
            }
            // §4.4.3: a parser that does not validate need not include
            // an external entity. swb reads nothing from outside.
            Some(Declared::External) => return Ok(()),
            None => {
                let text = doctype.html_entities.then(|| html_entity(name)).flatten();
                match text {
                    Some(text) => out.push_str(&text),
                    None if doctype.open => {}
                    None => {
                        return fail(self.pos, format!("the entity {name} is not defined"));
                    }
                }
                return Ok(());
            }
        };
        fail(self.pos, message)
    }

    /// `AttValue` (XML 1.0 §2.3) with the normalization of §3.3.3 for a
    /// `CDATA` attribute: literal white space becomes a space.
    fn attribute_value(&mut self) -> Step<String> {
        let Some(quote @ ('"' | '\'')) = self.peek() else {
            return fail(self.pos, "an attribute value in quotes is expected");
        };
        self.pos += 1;
        let mut value = String::new();
        loop {
            self.run(&mut value, b"<&\"'\t\n");
            let at = self.pos;
            match self.peek() {
                None => return fail(at, "the attribute value is not closed"),
                Some(c) if c == quote => {
                    self.pos += 1;
                    return Ok(value);
                }
                Some('<') => return fail(at, "'<' is not allowed in an attribute value"),
                Some('&') => self.reference(&mut value, true)?,
                Some(space @ ('\t' | '\n' | '\r')) => {
                    self.pos += 1;
                    // CR LF is one line break (XML 1.0 §2.11), so one space.
                    let before = at.checked_sub(1).and_then(|i| self.input.as_bytes().get(i));
                    if !(space == '\n' && before == Some(&b'\r')) {
                        value.push(' ');
                    }
                }
                Some(_) => self.character(&mut value)?,
            }
        }
    }

    /// `STag` and `EmptyElemTag` (XML 1.0 §3.1) at `<`.
    fn start_tag(&mut self) -> Step<()> {
        self.pos += 1;
        let name = self.name("the name of an element")?;
        let mut raw: Vec<(&'a str, String)> = Vec::new();
        // The names of a tag with many attributes, for the check of a
        // name that is there twice.
        let mut names: Option<HashSet<&'a str>> = None;
        let empty = loop {
            let spaced = self.skip_space();
            let here = self.pos;
            match self.peek() {
                None => return fail(here, format!("the start tag of {name} is not closed")),
                Some('>') => break false,
                Some('/') if self.rest().starts_with("/>") => break true,
                Some('/') => return fail(here, "'>' is expected"),
                Some(_) if !spaced => {
                    return fail(here, "white space is expected between attributes");
                }
                Some(_) => {}
            }
            let attribute = self.name("the name of an attribute")?;
            self.skip_space();
            if !self.eat("=") {
                return fail(self.pos, format!("the attribute {attribute} has no value"));
            }
            self.skip_space();
            let value = self.attribute_value()?;
            let twice = if raw.len() < SCANNED_ATTRIBUTES {
                raw.iter().any(|(other, _)| *other == attribute)
            } else {
                let names = names.get_or_insert_with(|| raw.iter().map(|(n, _)| *n).collect());
                !names.insert(attribute)
            };
            if twice {
                return fail(
                    self.pos,
                    format!("the attribute {attribute} is there twice"),
                );
            }
            raw.push((attribute, value));
        };
        if self.open.len() >= MAX_DEPTH {
            return fail(self.pos, "the elements are nested too deeply");
        }
        let mark = self.bindings.len();
        let (qualified, attrs) = self.resolve(name, raw)?;
        self.pos += if empty { 2 } else { 1 };
        self.push(Event::Start {
            name: qualified,
            attrs,
        })?;
        if empty {
            self.bindings.truncate(mark);
            self.push(Event::End)
        } else {
            self.open.push(name);
            self.scopes.push(mark);
            Ok(())
        }
    }

    /// `ETag` (XML 1.0 §3.1), after `</`.
    fn end_tag(&mut self) -> Step<()> {
        if !self.rest().starts_with(is_name_start) {
            // Chrome reports a missing name after the white space and
            // the `>` that follow.
            self.skip_space();
            self.eat(">");
            return fail(self.pos, "the name of an element is expected");
        }
        let name = self.name("the name of an element")?;
        self.skip_space();
        if !self.eat(">") {
            return fail(self.pos, format!("the end tag of {name} is not closed"));
        }
        let open = self.open.pop().unwrap_or("");
        if open != name {
            let message = format!("the end tag of {name} does not match the start tag of {open}");
            return fail(self.pos, message);
        }
        let mark = self.scopes.pop().unwrap_or(0);
        self.bindings.truncate(mark);
        self.push(Event::End)
    }

    /// The namespace name that `prefix` has in scope (the empty prefix is
    /// the default namespace).
    fn namespace(&self, prefix: &str) -> Option<&str> {
        let bound = self.bindings.iter().rev().find(|(p, _)| &**p == prefix);
        bound.map(|(_, name)| name.as_str())
    }

    /// The declarations of a start tag (Namespaces in XML §3): they join
    /// the scope. The reserved prefixes and names are errors (§3,
    /// "Reserved Prefixes and Namespace Names").
    fn declare(&mut self, raw: &[(&'a str, String)]) -> Step<()> {
        for (name, value) in raw {
            let reserved = value == XML_NAMESPACE || value == XMLNS_NAMESPACE;
            let prefix = match name.strip_prefix("xmlns") {
                Some("") => "",
                Some(rest) => match rest.strip_prefix(':') {
                    Some(prefix) => prefix,
                    None => continue,
                },
                None => continue,
            };
            let ok = match prefix {
                "xml" => value == XML_NAMESPACE,
                "xmlns" => false,
                "" => !reserved,
                _ => !reserved && !value.is_empty() && !prefix.contains(':'),
            };
            if !ok {
                let message = format!("the namespace declaration {name} is not allowed");
                return fail(self.pos, message);
            }
            if self.bindings.len() >= MAX_BINDINGS {
                return fail(self.pos, "too many namespace declarations are in scope");
            }
            self.bindings.push((prefix.into(), value.clone()));
        }
        Ok(())
    }

    /// The qualified name of an element and of its attributes, with the
    /// declarations of the tag itself in scope (Namespaces in XML §5, §6).
    fn resolve(
        &mut self,
        name: &'a str,
        raw: Vec<(&'a str, String)>,
    ) -> Step<(QualName, Vec<Attribute>)> {
        self.declare(&raw)?;
        let element = match split_name(name) {
            Some((None, local)) => (None, self.namespace("").unwrap_or(""), local),
            Some((Some("xml"), local)) => (Some("xml"), XML_NAMESPACE, local),
            Some((Some(prefix), local)) if prefix != "xmlns" => match self.namespace(prefix) {
                Some(namespace) => (Some(prefix), namespace, local),
                None => return self.unbound(prefix, name),
            },
            _ => return fail(self.pos, format!("{name} is not a qualified name")),
        };
        let element = qualified(element);
        let mut attrs: Vec<Attribute> = Vec::with_capacity(raw.len());
        for (name, value) in raw {
            let parts = match split_name(name) {
                Some((None, "xmlns")) => (None, XMLNS_NAMESPACE, "xmlns"),
                // Chrome drops the declaration of the prefix `xml`.
                Some((Some("xmlns"), "xml")) => continue,
                Some((Some("xmlns"), local)) => (Some("xmlns"), XMLNS_NAMESPACE, local),
                Some((None, local)) => (None, "", local),
                Some((Some("xml"), local)) => (Some("xml"), XML_NAMESPACE, local),
                Some((Some(prefix), local)) => match self.namespace(prefix) {
                    Some(namespace) => (Some(prefix), namespace, local),
                    None => return self.unbound(prefix, name),
                },
                None => return fail(self.pos, format!("{name} is not a qualified name")),
            };
            attrs.push(Attribute {
                name: qualified(parts),
                value,
            });
        }
        if let Some(twice) = expanded_twice(&attrs) {
            let message = format!("the attribute {} is there twice", twice.local);
            return fail(self.pos, message);
        }
        Ok((element, attrs))
    }

    fn unbound<T>(&self, prefix: &str, name: &str) -> Step<T> {
        let message = format!("the namespace prefix {prefix} of {name} is not declared");
        fail(self.pos, message)
    }
}

/// The name of an attribute whose namespace name and local name another
/// attribute of the tag has too (Namespaces in XML §6.3).
fn expanded_twice(attrs: &[Attribute]) -> Option<&QualName> {
    if attrs.len() < SCANNED_ATTRIBUTES {
        let same =
            |a: &Attribute, b: &Attribute| a.name.ns == b.name.ns && a.name.local == b.name.local;
        let twice = |(i, a): (usize, &Attribute)| attrs.iter().take(i).any(|b| same(a, b));
        return attrs
            .iter()
            .enumerate()
            .find(|&pair| twice(pair))
            .map(|(_, a)| &a.name);
    }
    let mut seen = HashSet::with_capacity(attrs.len());
    let twice = attrs
        .iter()
        .find(|a| !seen.insert((&a.name.ns, &a.name.local)));
    twice.map(|a| &a.name)
}

/// The qualified name of a prefix, a namespace name and a local name.
fn qualified((prefix, namespace, local): (Option<&str>, &str, &str)) -> QualName {
    QualName::new(
        prefix.map(Prefix::from),
        Namespace::from(namespace),
        LocalName::from(local),
    )
}

#[cfg(test)]
#[path = "parse_tests.rs"]
mod tests;
