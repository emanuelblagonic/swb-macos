//! The DOM tree: an arena of nodes addressed by [`NodeId`].
//!
//! Nodes are stored in a `Vec` owned by [`Document`]. Each node links to its
//! parent, its first and last child, and its previous and next sibling. A
//! removed node stays in the arena (detached) until nothing reaches it
//! (`reclaim.rs`). Its slot then takes another node, but its `NodeId` never
//! comes back, so an ID names one node for the lifetime of the document.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};

use html5ever::{LocalName, QualName, local_name, ns};

use crate::custom::CustomElementState;
use crate::id_index::IdIndex;
use crate::journal::{Journal, MutationSink};

/// The bits of a [`NodeId`] for the slot: twice [`MAX_NODES`], because the parser
/// can make a few nodes past the limit and a slot can be used up.
const SLOT_BITS: u32 = 21;

/// The most slots of an arena.
pub(crate) const MAX_SLOTS: usize = 1 << SLOT_BITS;

/// The last generation of a slot: a node that has it does not give its slot back.
const LAST_GENERATION: u32 = (1 << (32 - SLOT_BITS)) - 2;

/// A node of a [`Document`]: its slot in the arena and the generation of the slot
/// (how many nodes were there before it).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
///
/// It holds the generation above the slot, plus one, so that `Option<NodeId>`
/// takes four bytes: each node has five such links.
pub struct NodeId(NonZeroU32);

impl NodeId {
    /// The document node. It is always the first node in the arena.
    pub const DOCUMENT: NodeId = NodeId(NonZeroU32::MIN);

    /// The index of the node's slot in the arena, for a table with a place for each
    /// slot. Two nodes can have the same one, after each other: what identifies a
    /// node is the ID, or [`NodeId::bits`].
    #[inline]
    pub fn index(self) -> usize {
        (self.bits() as usize) & (MAX_SLOTS - 1)
    }

    /// The generation of the node's slot.
    #[inline]
    fn generation(self) -> u32 {
        self.bits() >> SLOT_BITS
    }

    /// The ID as a number, for data that holds numbers.
    #[inline]
    pub fn bits(self) -> u32 {
        self.0.get() - 1
    }

    /// The ID of a number from [`NodeId::bits`], or for example from the automation
    /// API. Use [`Document::get`] to check that it is valid.
    #[inline]
    pub fn from_bits(bits: u32) -> Option<NodeId> {
        NonZeroU32::new(bits.checked_add(1)?).map(NodeId)
    }

    /// The first node of the slot `index`.
    pub fn from_index(index: usize) -> Option<NodeId> {
        (index < MAX_SLOTS)
            .then(|| u32::try_from(index).ok().and_then(NodeId::from_bits))
            .flatten()
    }

    /// The next node of this slot, unless its generations are used up.
    fn successor(self) -> Option<NodeId> {
        (self.generation() < LAST_GENERATION)
            .then(|| NodeId::from_bits(self.bits() + (1 << SLOT_BITS)))
            .flatten()
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.generation() {
            0 => write!(f, "#{}", self.index()),
            generation => write!(f, "#{}.{generation}", self.index()),
        }
    }
}

/// The HTML document's quirks mode, set by the parser from the doctype.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum QuirksMode {
    /// Standards mode.
    #[default]
    NoQuirks,
    /// Limited-quirks ("almost standards") mode.
    LimitedQuirks,
    /// Quirks mode.
    Quirks,
}

/// One attribute of an element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    /// The qualified name. For HTML attributes the namespace is empty.
    pub name: QualName,
    /// The value.
    pub value: String,
}

/// The keywords of the `type` attribute of a `button`.
/// <https://html.spec.whatwg.org/multipage/form-elements.html#attr-button-type>
pub(crate) const BUTTON_TYPES: [&str; 3] = ["submit", "reset", "button"];

/// Data of an element node.
#[derive(Clone, Debug)]
pub struct ElementData {
    /// The element's qualified name.
    pub name: QualName,
    pub(crate) attrs: Vec<Attribute>,
    /// For `<template>` elements: the document fragment with the contents.
    pub template_contents: Option<NodeId>,
    /// For form-associated elements: the form that the parser associated
    /// with the element (the form element pointer), also when the element
    /// is not a descendant of the form (`<table><form><tr><td><input>`).
    /// <https://html.spec.whatwg.org/multipage/parsing.html#create-an-element-for-the-token>
    pub parser_form: Option<NodeId>,
    /// For `script` elements: the parser set the HTML "already started"
    /// flag (a script of a fragment, or one that the end of the input cut
    /// off), so the script never runs. The bindings keep the rest of the
    /// state of a script element (feature 5c of M8).
    pub script_already_started: bool,
    /// DOM "custom element state" (ADR 0035 section 1; `custom.rs`).
    pub(crate) custom_state: CustomElementState,
    /// The number of the element's custom element definition in the
    /// script runtime's table; 0 for none.
    pub(crate) definition: u32,
    /// The flags of the element ([`flags`]; ADR 0036 section 1, ADR 0037
    /// section 1): it hosts a shadow root, it is a slot with assigned nodes,
    /// it is a showing popover, a modal dialog, in the top layer. They fit
    /// in the padding: the size of `ElementData` stays 64 bytes.
    pub(crate) flags: u8,
}

/// The bits of [`ElementData`]'s flags.
pub(crate) mod flags {
    /// The element is a shadow host.
    pub(crate) const HOST: u8 = 1;
    /// The element is a slot with a non-empty list of assigned nodes.
    pub(crate) const SLOT: u8 = 2;
    /// HTML "popover visibility state" is "showing" (`top_layer.rs`).
    pub(crate) const POPOVER_SHOWING: u8 = 4;
    /// HTML "is modal" of a `dialog` (`top_layer/dialog.rs`).
    pub(crate) const MODAL: u8 = 8;
    /// The element is in the top layer of its document.
    pub(crate) const TOP_LAYER: u8 = 16;
    /// The `dialog` is in its document's "open dialogs list" and has a close
    /// watcher: `show()` or `showModal()` opened it (`top_layer/dialog.rs`).
    pub(crate) const DIALOG_OPEN: u8 = 32;
    /// The element is in its document's fullscreen stack (Fullscreen
    /// "fullscreen flag"; `:fullscreen`; `top_layer/fullscreen.rs`).
    pub(crate) const FULLSCREEN: u8 = 64;
    /// The element is a form-associated custom element (`internals.rs`).
    pub(crate) const FORM_ASSOCIATED: u8 = 128;
}

/// True for an element in the SVG namespace that is a SMIL animation
/// element: `animate`, `set`, `animateTransform` or `animateMotion` (ADR 0049).
#[inline]
pub fn is_svg_animation_element(e: &ElementData) -> bool {
    e.name.ns == ns!(svg)
        && matches!(
            &**e.local_name(),
            "animate" | "set" | "animateTransform" | "animateMotion"
        )
}

impl ElementData {
    /// Creates element data. An HTML element with a valid custom element
    /// name starts in the custom element state `undefined`, any other in
    /// `uncustomized`.
    #[inline]
    pub fn new(name: QualName, attrs: Vec<Attribute>) -> Self {
        let custom_state = CustomElementState::initial(name.ns == ns!(html), &name.local);
        ElementData {
            name,
            attrs,
            template_contents: None,
            parser_form: None,
            script_already_started: false,
            custom_state,
            definition: 0,
            flags: 0,
        }
    }

    /// [`ElementData::new`] for a caller that knows whether the local name
    /// has a hyphen (it validated the name): without one, the element is
    /// `uncustomized` and the name needs no scan. A wrong `hyphen` is the
    /// caller's bug (checked in debug builds).
    #[inline]
    pub fn new_with_hyphen(name: QualName, attrs: Vec<Attribute>, hyphen: bool) -> Self {
        debug_assert_eq!(hyphen, name.local.contains('-'));
        let custom_state = if hyphen {
            CustomElementState::initial(name.ns == ns!(html), &name.local)
        } else {
            CustomElementState::Uncustomized
        };
        ElementData {
            name,
            attrs,
            template_contents: None,
            parser_form: None,
            script_already_started: false,
            custom_state,
            definition: 0,
            flags: 0,
        }
    }

    /// DOM "custom element state".
    pub fn custom_element_state(&self) -> CustomElementState {
        self.custom_state
    }

    /// True if the element is a shadow host (it has a shadow root).
    #[inline]
    pub fn is_shadow_host(&self) -> bool {
        self.flags & flags::HOST != 0
    }

    /// True if the element is a slot in a shadow tree whose list of assigned
    /// nodes is not empty.
    #[inline]
    pub fn has_assigned_nodes(&self) -> bool {
        self.flags & flags::SLOT != 0
    }

    /// True if the element is a showing popover (HTML "popover visibility
    /// state" is "showing"; `:popover-open`).
    #[inline]
    pub fn is_popover_showing(&self) -> bool {
        self.flags & flags::POPOVER_SHOWING != 0
    }

    /// True if the element is a modal dialog (HTML "is modal"; `:modal`).
    #[inline]
    pub fn is_modal(&self) -> bool {
        self.flags & flags::MODAL != 0
    }

    /// True if the element is in the top layer of its document.
    #[inline]
    pub fn in_top_layer(&self) -> bool {
        self.flags & flags::TOP_LAYER != 0
    }

    /// True if the element is in its document's fullscreen stack
    /// (`:fullscreen`).
    #[inline]
    pub fn is_fullscreen(&self) -> bool {
        self.flags & flags::FULLSCREEN != 0
    }

    /// True if the element is a `dialog` that `show()` or `showModal()`
    /// opened and that is not closed yet (HTML "open dialogs list").
    #[inline]
    pub fn is_dialog_open(&self) -> bool {
        self.flags & flags::DIALOG_OPEN != 0
    }

    /// HTML "defined" (`:defined`): the custom element state is
    /// `uncustomized` or `custom`.
    pub fn is_defined(&self) -> bool {
        self.custom_state.is_defined()
    }

    /// The state of a copy of the element (DOM "clone a single node" creates
    /// the copy as a new element): its initial state, without a definition.
    pub(crate) fn reset_custom_element_state(&mut self) {
        self.custom_state = CustomElementState::initial(self.is_html(), &self.name.local);
        self.definition = 0;
    }

    /// The local name, for example `div`.
    pub fn local_name(&self) -> &LocalName {
        &self.name.local
    }

    /// True if this is an element in the HTML namespace.
    pub fn is_html(&self) -> bool {
        self.name.ns == ns!(html)
    }

    /// True if this is an HTML element with the given local name.
    pub fn is_html_named(&self, local: &LocalName) -> bool {
        self.is_html() && self.name.local == *local
    }

    /// True for an `input` of the type `image`: a submit button that shows a picture.
    pub fn is_image_button(&self) -> bool {
        self.is_html_named(&local_name!("input"))
            && self
                .attr("type")
                .is_some_and(|ty| ty.eq_ignore_ascii_case("image"))
    }

    /// All attributes, in source order.
    pub fn attributes(&self) -> &[Attribute] {
        &self.attrs
    }

    /// The value of the attribute with this local name and no namespace.
    pub fn attr(&self, local: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.name.ns == ns!() && &*a.name.local == local)
            .map(|a| a.value.as_str())
    }

    /// The attribute whose qualified name (`prefix:local`, or `local`
    /// without a prefix) is `name`, case-sensitive.
    /// <https://dom.spec.whatwg.org/#concept-element-attributes-get-by-name>
    pub fn attr_by_qualified_name(&self, name: &str) -> Option<&Attribute> {
        self.attrs.iter().find(|a| match &a.name.prefix {
            None => &*a.name.local == name,
            Some(prefix) => name
                .strip_prefix(&**prefix)
                .and_then(|rest| rest.strip_prefix(':'))
                .is_some_and(|local| local == &*a.name.local),
        })
    }

    /// The attribute with this namespace (empty for none) and local name.
    /// <https://dom.spec.whatwg.org/#concept-element-attributes-get-by-namespace>
    pub fn attr_by_namespace(&self, namespace: &str, local: &str) -> Option<&Attribute> {
        self.attrs
            .iter()
            .find(|a| &*a.name.ns == namespace && &*a.name.local == local)
    }

    /// The `href` of an SVG element: the attribute `href`, or else
    /// `xlink:href` (SVG 2 §6.1: `href` wins).
    pub fn svg_href(&self) -> Option<&str> {
        self.attr("href").or_else(|| {
            self.attrs
                .iter()
                .find(|a| a.name.ns == ns!(xlink) && &*a.name.local == "href")
                .map(|a| a.value.as_str())
        })
    }

    /// True if the attribute exists (with no namespace).
    pub fn has_attr(&self, local: &str) -> bool {
        self.attr(local).is_some()
    }

    /// The keyword of the `type` attribute of a `button` if it is one of
    /// [`BUTTON_TYPES`] (ASCII case-insensitive).
    pub fn button_type_keyword(&self) -> Option<&'static str> {
        let value = self.attr("type")?;
        BUTTON_TYPES
            .into_iter()
            .find(|k| value.eq_ignore_ascii_case(k))
    }

    /// True for a `button` with `command` or `commandfor` and without a
    /// valid `type`: its type is `button`, not `submit` (HTML `command`,
    /// measured in Chromium 148).
    pub fn is_command_button(&self) -> bool {
        (self.has_attr("command") || self.has_attr("commandfor"))
            && self.button_type_keyword().is_none()
    }

    /// The index of the attribute with this namespace and local name.
    pub(crate) fn attr_index(&self, name: &QualName) -> Option<usize> {
        self.attrs
            .iter()
            .position(|a| a.name.ns == name.ns && a.name.local == name.local)
    }

    /// The `id` attribute, if present and not empty.
    pub fn id(&self) -> Option<&str> {
        // Atom comparison: cheaper than `attr("id")`, and the change
        // functions ask for it at each insertion.
        self.attrs
            .iter()
            .find(|a| a.name.ns == ns!() && a.name.local == local_name!("id"))
            .map(|a| a.value.as_str())
            .filter(|id| !id.is_empty())
    }

    /// The tokens of the `class` attribute.
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attr("class").unwrap_or("").split_ascii_whitespace()
    }

    /// True if the `class` attribute contains `name` (case-sensitive).
    pub fn has_class(&self, name: &str) -> bool {
        self.classes().any(|c| c == name)
    }
}

/// ASCII whitespace as defined by the HTML standard.
pub fn is_html_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0C' | '\r')
}

/// The mode of a shadow root.
/// <https://dom.spec.whatwg.org/#shadowroot-mode>
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowRootMode {
    /// `open`: `host.shadowRoot` gives the root.
    Open,
    /// `closed`.
    Closed,
}

/// The slot assignment of a shadow root.
/// <https://dom.spec.whatwg.org/#shadowroot-slot-assignment>
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotAssignment {
    /// Slots take the host's children by their `slot` attribute.
    Named,
    /// Slots take the nodes of their `assign()` calls.
    Manual,
}

/// The data of a shadow root (ADR 0036 section 1).
/// <https://dom.spec.whatwg.org/#concept-shadow-root>
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadowRootData {
    /// The host element.
    pub host: NodeId,
    /// The mode.
    pub mode: ShadowRootMode,
    /// The slot assignment.
    pub slot_assignment: SlotAssignment,
    /// The delegates-focus flag.
    pub delegates_focus: bool,
    /// The clonable flag.
    pub clonable: bool,
    /// The serializable flag.
    pub serializable: bool,
    /// The declarative flag: the root came from a `template` of
    /// `setHTMLUnsafe()` and no `attachShadow()` has used it yet.
    pub declarative: bool,
    /// How many times the root moved to another document (wrapping), but
    /// for moves between a document and its template contents owner. The
    /// root's `adoptedStyleSheets` are cleared at such a move (measured in
    /// Chromium 148, ADR 0036 "5c-2 implementation notes"); the bindings and
    /// the engine compare this number with the one of their last write.
    pub adoptions: u32,
}

/// The kind-specific data of a node.
#[derive(Clone, Debug)]
pub enum NodeData {
    /// The document node (the root of the tree).
    Document,
    /// A document fragment, used for `<template>` contents.
    DocumentFragment,
    /// A shadow root: a document fragment with a host (DOM §4.8).
    ShadowRoot(ShadowRootData),
    /// A doctype.
    Doctype {
        /// The doctype name, for example `html`.
        name: String,
        /// The public identifier.
        public_id: String,
        /// The system identifier.
        system_id: String,
    },
    /// An element.
    Element(ElementData),
    /// A text node.
    Text(String),
    /// A comment.
    Comment(String),
    /// A processing instruction.
    ProcessingInstruction {
        /// The target.
        target: String,
        /// The data.
        data: String,
    },
}

impl NodeData {
    /// True for a document fragment, also a shadow root (the DOM's rules of
    /// fragments apply to both).
    #[inline]
    pub fn is_fragment(&self) -> bool {
        matches!(self, NodeData::DocumentFragment | NodeData::ShadowRoot(_))
    }

    /// The data of a shadow root.
    #[inline]
    pub fn as_shadow_root(&self) -> Option<&ShadowRootData> {
        match self {
            NodeData::ShadowRoot(data) => Some(data),
            _ => None,
        }
    }
}

/// The number of element children, with the generation of the node's slot above it: a
/// field of its own would make each node 8 bytes larger.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Elements(u32);

impl Elements {
    /// No children of the node `id`.
    const fn new(id: NodeId) -> Elements {
        Elements((id.0.get() - 1) & !(MAX_SLOTS as u32 - 1))
    }

    pub(crate) fn count(self) -> usize {
        (self.0 as usize) & (MAX_SLOTS - 1)
    }

    #[inline]
    fn generation(self) -> u32 {
        self.0 >> SLOT_BITS
    }

    pub(crate) fn add(&mut self, count: u32) {
        self.0 += count;
    }

    pub(crate) fn remove(&mut self, count: u32) {
        self.0 -= count;
    }
}

/// What the ID of a node that left the arena reads.
static GONE: Node = Node::new(
    NodeData::Comment(String::new()),
    NodeId::DOCUMENT,
    NodeId::DOCUMENT,
);

/// A node: its tree links, its node document and its data.
#[derive(Clone, Debug)]
pub struct Node {
    pub(crate) parent: Option<NodeId>,
    pub(crate) first_child: Option<NodeId>,
    pub(crate) last_child: Option<NodeId>,
    pub(crate) prev_sibling: Option<NodeId>,
    pub(crate) next_sibling: Option<NodeId>,
    /// The number of children, and of element children. The link and
    /// unlink primitives keep them, so that a script can read the length
    /// of `childNodes` and `children` without a walk.
    pub(crate) child_count: u32,
    pub(crate) elements: Elements,
    /// The node document: a document node of the arena. A document node is
    /// its own node document.
    pub(crate) owner: NodeId,
    /// The node's data.
    pub data: NodeData,
}

impl Node {
    /// The node `id`.
    pub(crate) const fn new(data: NodeData, owner: NodeId, id: NodeId) -> Self {
        Node {
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            child_count: 0,
            elements: Elements::new(id),
            owner,
            data,
        }
    }

    /// The parent node.
    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    /// The first child.
    pub fn first_child(&self) -> Option<NodeId> {
        self.first_child
    }

    /// The last child.
    pub fn last_child(&self) -> Option<NodeId> {
        self.last_child
    }

    /// The previous sibling.
    pub fn prev_sibling(&self) -> Option<NodeId> {
        self.prev_sibling
    }

    /// The next sibling.
    pub fn next_sibling(&self) -> Option<NodeId> {
        self.next_sibling
    }

    /// The element data, if this is an element.
    pub fn as_element(&self) -> Option<&ElementData> {
        match &self.data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    /// The text, if this is a text node.
    pub fn as_text(&self) -> Option<&str> {
        match &self.data {
            NodeData::Text(t) => Some(t),
            _ => None,
        }
    }

    /// True if this is an element.
    pub fn is_element(&self) -> bool {
        matches!(self.data, NodeData::Element(_))
    }
}

/// The limits of an arena (ADR 0028 section 16). The change functions
/// return [`DomError::NodeLimit`](crate::DomError::NodeLimit) or
/// [`DomError::ByteLimit`](crate::DomError::ByteLimit) instead of going
/// past them; the parser stops at them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most nodes that the arena may hold, with the removed ones that
    /// something can reach (or that no search has found yet, `reclaim.rs`).
    pub max_nodes: usize,
    /// The most bytes of character data (text, comments, processing
    /// instructions, doctypes), names and attributes that the arena may
    /// hold. An attribute counts its name, its value and the size of its
    /// record; an element counts its name.
    pub max_text_bytes: usize,
}

/// The default node limit: 1,048,576 nodes per arena.
pub const MAX_NODES: usize = 1 << 20;

/// The default limit of text and attribute bytes: 256 MiB per arena.
pub const MAX_TEXT_BYTES: usize = 256 << 20;

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_nodes: MAX_NODES,
            max_text_bytes: MAX_TEXT_BYTES,
        }
    }
}

/// The source of arena identities ([`Document::arena_id`]).
static NEXT_ARENA_ID: AtomicU64 = AtomicU64::new(1);

/// An editing host ([`Document::editing_host`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditingHost {
    /// The element.
    pub node: NodeId,
    /// `contenteditable="plaintext-only"`: no elements come into the text.
    pub plain: bool,
}

/// An arena of nodes: the HTML document of [`NodeId::DOCUMENT`] and the
/// other documents and fragments that scripts create (ADR 0028 section 3).
///
/// All changes go through the change functions (`mutation.rs`), which keep
/// the journal, the generation, the id index and the limits.
pub struct Document {
    pub(crate) nodes: Vec<Node>,
    /// The IDs of the next nodes of the slots that are free, the smallest last: it is the
    /// next one, so that the nodes of one generation have their ids in the order of creation.
    free: Vec<NodeId>,
    /// The number of slots whose generations are used up: they stay empty.
    used_up: usize,
    /// Takes the changes of nodes that left the arena.
    scrap: Node,
    /// The quirks mode of the document of [`NodeId::DOCUMENT`], set by the
    /// parser.
    pub quirks_mode: QuirksMode,
    /// True for the document of an SVG image: an `a` element with `href` is no link in it, for
    /// selectors (measured in Chrome 159).
    pub without_links: bool,
    /// The scripting flag of the document: true if the document was
    /// created with JavaScript on (ADR 0028 section 15). The parser reads it
    /// as its scripting flag; media queries, the serializer, media
    /// controls and `<canvas>` follow it. Set by the parser; it does not
    /// change during the life of the document.
    scripting: bool,
    /// `document.designMode` is `on`: the whole document is editable.
    design_mode: bool,
    /// The changes since the last drain.
    pub(crate) journal: Journal,
    /// False while changes are not recorded (the journal then becomes
    /// incomplete).
    pub(crate) journaling: bool,
    /// Grows with every change.
    pub(crate) generation: u64,
    /// Like `generation`, but only changes of the child lists bump it.
    pub(crate) structure_generation: u64,
    /// `id` values of connected elements; built at the first lookup, which
    /// takes `&self`.
    pub(crate) ids: RefCell<IdIndex>,
    /// The bytes of character data, names and attributes in the arena
    /// (see [`Limits::max_text_bytes`]).
    pub(crate) text_bytes: usize,
    pub(crate) limits: Limits,
    /// How often a limit refused a node or a text.
    pub(crate) refusals: Cell<u64>,
    /// True once the parser gave an element a form element pointer
    /// ([`ElementData::parser_form`]); the change functions then clear the
    /// pointers of moved subtrees (HTML "reset the form owner").
    pub(crate) parser_forms: bool,
    /// True once a subtree left the arena ([`Document::take_subtree`]): its
    /// ids are detached comments, and the parser tests for them.
    pub(crate) subtrees_taken: bool,
    pub(crate) mutation_sink: Option<Box<dyn MutationSink>>,
    /// The template contents owner document of each document node that
    /// has one (created when the document gets its first template). An
    /// inert owner document maps to itself.
    pub(crate) template_owners: HashMap<NodeId, NodeId>,
    /// Pairs of a template contents fragment and its template element
    /// (the fragment's host, for the host-including ancestor check).
    pub(crate) template_hosts: HashMap<NodeId, NodeId>,
    /// The quirks mode of the other documents that are not no-quirks
    /// (`DOMParser` documents without a doctype).
    other_quirks: HashMap<NodeId, QuirksMode>,
    /// The XML documents of the arena (`xml.rs`).
    pub(crate) xml_documents: HashMap<NodeId, crate::xml::XmlDocument>,
    /// The text nodes that are `CDATASection` nodes (`xml.rs`).
    pub(crate) cdata_sections: std::collections::HashSet<NodeId>,
    /// The XML declarations that differ from the default (`xml.rs`).
    pub(crate) xml_declarations: HashMap<NodeId, crate::xml::XmlDeclaration>,
    /// An empty detached fragment that the markup setters give back for the
    /// next fragment parse, and the stand-in `body` context of
    /// `insertAdjacentHTML`: a loop of `innerHTML` writes reuses them.
    pub(crate) scratch_fragment: Option<NodeId>,
    pub(crate) scratch_body: Option<NodeId>,
    /// The `NodeIterator` positions of the arena (`iterator.rs`).
    pub(crate) iterators: crate::iterator::NodeIterators,
    /// The live ranges of the arena (`ranges.rs`); `None` until the first.
    pub(crate) ranges: Option<Box<crate::ranges::LiveRanges>>,
    /// The local names of the elements that the arena created in the custom
    /// element state `undefined` (`custom.rs`).
    /// `None` until the first one: a fragment parse makes a new arena, and
    /// an empty set costs at its creation and drop.
    pub(crate) custom_names: Option<std::collections::HashSet<LocalName>>,
    /// The connected elements that became defined or undefined since the last
    /// [`Document::take_defined_changed`] (`:defined` may match differently;
    /// ADR 0035 "4a implementation notes").
    pub(crate) defined_changed: crate::NotedNodes,
    /// True once the arena created an SVG animation element (`animate`,
    /// `set`, `animateTransform`, `animateMotion`): the engine then looks
    /// for SMIL timelines after the DOM changes of a task (ADR 0049).
    pub(crate) smil_created: bool,
    /// The local names that the registry of the window of
    /// [`NodeId::DOCUMENT`] defines (`custom.rs`; ADR 0035 section 3): the
    /// parser constructs the elements with these names synchronously
    /// (section 8). `None` until the first definition.
    /// The value is the local name that a customized built-in element
    /// extends.
    pub(crate) defined_names: Option<HashMap<LocalName, Option<LocalName>>>,
    /// Those of [`Document::defined_names`] whose definition has `disabledFeatures` with
    /// "shadow".
    pub(crate) no_shadow_names: Vec<LocalName>,
    /// The `is` values of the elements that have one (`custom.rs`,
    /// ADR 0035); `None` until the first.
    pub(crate) is_values: Option<HashMap<NodeId, LocalName>>,
    /// What `ElementInternals` keeps of custom elements (`internals.rs`,
    /// ADR 0035); `None` until the first.
    pub(crate) internals: Option<crate::internals::Internals>,
    /// The pause cell of the parser of [`NodeId::DOCUMENT`] while it parses
    /// (`parser/token_sink.rs`): the mutation sink asks the parser through
    /// it to pause after the current token ([`Document::request_parser_pause`]).
    pub(crate) parser_pause: Option<std::rc::Rc<Cell<u8>>>,
    /// The shadow roots and slots of the arena (`shadow.rs`, `slots.rs`;
    /// ADR 0036 section 1). `None` until the first shadow root: a page
    /// without one pays one test per change.
    pub(crate) shadow: Option<Box<crate::shadow::ShadowState>>,
    /// The top layer, the popover lists and the popover and dialog state of
    /// the arena (`top_layer.rs`; ADR 0037 section 1). `None` until the first
    /// element is shown as a popover or a dialog.
    pub(crate) top_layer: Option<Box<crate::top_layer::TopLayerState>>,
    /// True if the user activated the document's window before the first
    /// element showed as a popover or a dialog: the close watcher manager
    /// that [`Document::top_layer`] then makes starts after that activation
    /// (`top_layer/watchers.rs`).
    pub(crate) early_activation: bool,
    /// The names of the attributes that begin with `on` that an element of
    /// the arena ever had (`handler_attrs.rs`); `None` until the first.
    pub(crate) on_attrs: Option<std::collections::HashSet<Box<str>>>,
    /// The versions of the documents for the iterators of `XPath` results
    /// (`xpath/version.rs`).
    pub(crate) tree_versions: crate::xpath::TreeVersions,
    arena_id: u64,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("nodes", &self.nodes.len())
            .field("quirks_mode", &self.quirks_mode)
            .field("scripting", &self.scripting)
            .field("generation", &self.generation)
            .field("structure_generation", &self.structure_generation)
            .finish_non_exhaustive()
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

/// What the ID `id` of a node that left the arena reads.
#[cold]
#[inline(never)]
fn gone(id: NodeId) -> &'static Node {
    log::trace!("the node {id:?} is read after it left the arena");
    &GONE
}

impl Document {
    /// Creates an empty document that contains only the document node,
    /// with the default limits.
    pub fn new() -> Self {
        Self::with_limits(Limits::default())
    }

    /// Creates an empty document with these limits.
    pub fn with_limits(limits: Limits) -> Self {
        Document {
            nodes: vec![Node::new(
                NodeData::Document,
                NodeId::DOCUMENT,
                NodeId::DOCUMENT,
            )],
            free: Vec::new(),
            used_up: 0,
            scrap: GONE.clone(),
            quirks_mode: QuirksMode::NoQuirks,
            without_links: false,
            scripting: false,
            design_mode: false,
            journal: Journal::default(),
            journaling: true,
            generation: 0,
            structure_generation: 0,
            ids: RefCell::default(),
            text_bytes: 0,
            limits,
            refusals: Cell::new(0),
            parser_forms: false,
            subtrees_taken: false,
            mutation_sink: None,
            template_owners: HashMap::new(),
            template_hosts: HashMap::new(),
            other_quirks: HashMap::new(),
            xml_documents: HashMap::new(),
            cdata_sections: std::collections::HashSet::new(),
            xml_declarations: HashMap::new(),
            scratch_fragment: None,
            scratch_body: None,
            iterators: crate::iterator::NodeIterators::default(),
            ranges: None,
            custom_names: None,
            defined_changed: crate::NotedNodes::default(),
            smil_created: false,
            defined_names: None,
            no_shadow_names: Vec::new(),
            is_values: None,
            internals: None,
            parser_pause: None,
            shadow: None,
            top_layer: None,
            early_activation: false,
            on_attrs: None,
            tree_versions: crate::xpath::TreeVersions::default(),
            arena_id: NEXT_ARENA_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// A number that identifies this arena among all arenas of the process.
    /// The parser checks that it resumes with the arena that it started
    /// with.
    pub fn arena_id(&self) -> u64 {
        self.arena_id
    }

    /// The limits of the arena.
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Sets the most nodes that the arena may hold: the host of a document
    /// that shares a budget with other documents (the frames of a page) moves
    /// it before each step of the parser.
    pub fn set_max_nodes(&mut self, max_nodes: usize) {
        self.limits.max_nodes = max_nodes;
    }

    /// The bytes of character data, names and attributes in the arena
    /// (see [`Limits::max_text_bytes`]).
    pub fn text_bytes(&self) -> usize {
        self.text_bytes
    }

    /// How often a limit refused a node or a text: a host sees that a script needs room.
    pub fn refusals(&self) -> u64 {
        self.refusals.get()
    }

    /// True if the arena has reached one of its limits.
    pub fn at_limit(&self) -> bool {
        self.node_count() >= self.limits.max_nodes || self.text_bytes >= self.limits.max_text_bytes
    }

    /// The generation: a counter that grows with every change. Derived
    /// data records the generation it was built for.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// True once the arena created an SVG animation element (see
    /// `smil_created`).
    pub fn created_smil_elements(&self) -> bool {
        self.smil_created
    }

    /// The structure generation: a counter that grows with every change
    /// of a child list (insertion, removal, replacement), and not with
    /// changes of attributes or text. Data that depends only on the
    /// sibling links, such as `children`, records this one.
    pub fn structure_generation(&self) -> u64 {
        self.structure_generation
    }

    /// The changes since the last [`take_journal`](Self::take_journal).
    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    /// Drains the journal: returns the changes so far and starts an empty
    /// journal.
    pub fn take_journal(&mut self) -> Journal {
        std::mem::take(&mut self.journal)
    }

    /// Turns the recording of changes on or off (on for a new document).
    /// While it is off, the journal only notes that changes are missing
    /// ([`Journal::incomplete`]); the mutation sink still gets every change.
    pub fn set_journaling(&mut self, on: bool) {
        self.journaling = on;
    }

    /// Installs the sink that receives each change as it happens, and
    /// returns the previous one. `None` removes it.
    pub fn set_mutation_sink(
        &mut self,
        sink: Option<Box<dyn MutationSink>>,
    ) -> Option<Box<dyn MutationSink>> {
        std::mem::replace(&mut self.mutation_sink, sink)
    }

    /// The installed mutation sink.
    pub fn mutation_sink_mut(&mut self) -> Option<&mut (dyn MutationSink + 'static)> {
        self.mutation_sink.as_deref_mut()
    }

    /// True if scripting is enabled for the document (the document was
    /// created with JavaScript on).
    /// <https://html.spec.whatwg.org/multipage/webappapis.html#concept-n-script>
    pub fn scripting(&self) -> bool {
        self.scripting
    }

    /// True if scripting is enabled for `node` (HTML: its node document
    /// has a browsing context and scripting is on). Only the document of
    /// [`NodeId::DOCUMENT`] has one; the documents that scripts make
    /// (`DOMParser`, `createHTMLDocument`, the inert documents of template
    /// contents) do not. The fragment parser reads it for a `noscript`
    /// element and the serializer for the text of one.
    pub fn scripting_for(&self, node: NodeId) -> bool {
        self.scripting && self.node_document(node) == NodeId::DOCUMENT
    }

    /// The quirks mode of the document node `document`.
    pub fn quirks_mode_of(&self, document: NodeId) -> QuirksMode {
        if document == NodeId::DOCUMENT {
            self.quirks_mode
        } else {
            self.other_quirks
                .get(&document)
                .copied()
                .unwrap_or(QuirksMode::NoQuirks)
        }
    }

    /// Sets the quirks mode of a document other than the one of
    /// [`NodeId::DOCUMENT`] (the parser sets that one).
    pub(crate) fn set_other_quirks_mode(&mut self, document: NodeId, mode: QuirksMode) {
        if mode == QuirksMode::NoQuirks {
            self.other_quirks.remove(&document);
        } else {
            self.other_quirks.insert(document, mode);
        }
    }

    /// Sets the scripting flag. Only the parser (and tests that build a
    /// document by hand) call it, before the document is used.
    pub fn set_scripting(&mut self, enabled: bool) {
        self.scripting = enabled;
    }

    /// The number of slots of the arena: the size of a table with a place for each
    /// [`NodeId::index`].
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// The number of nodes in the arena, including detached nodes.
    pub fn node_count(&self) -> usize {
        self.nodes.len() - self.free.len() - self.used_up
    }

    /// The nodes of the arena, by slot.
    pub fn node_ids(&self) -> impl Iterator<Item = NodeId> + '_ {
        (0..self.nodes.len()).filter_map(|index| self.node_in_slot(index))
    }

    /// The node in the slot `index`, if one is there.
    pub fn node_in_slot(&self, index: usize) -> Option<NodeId> {
        let node = self.nodes.get(index)?;
        let slot = u32::try_from(index).ok()?;
        let id = NodeId::from_bits((node.elements.generation() << SLOT_BITS) | slot)?;
        // Only a document is its own node document.
        let free = node.owner == id && !matches!(node.data, NodeData::Document);
        (!free).then_some(id)
    }

    /// True if the node is in the arena (it did not leave it: `reclaim.rs`).
    pub fn has(&self, id: NodeId) -> bool {
        self.node_in_slot(id.index()) == Some(id)
    }

    /// Always false: a document contains at least the document node.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The node with this ID.
    ///
    /// # Panics
    ///
    /// Panics if the ID does not belong to this document. IDs come from this
    /// document's own methods, so this is an internal invariant. The ID of a
    /// node that left the arena reads an empty detached comment.
    #[inline]
    pub fn node(&self, id: NodeId) -> &Node {
        let node = &self.nodes[id.index()];
        if node.elements.generation() == id.generation() {
            node
        } else {
            gone(id)
        }
    }

    /// The node with this ID, or `None` if the ID is out of range.
    pub fn get(&self, id: NodeId) -> Option<&Node> {
        (id.index() < self.nodes.len()).then(|| self.node(id))
    }

    #[inline]
    pub(crate) fn node_mut(&mut self, id: NodeId) -> &mut Node {
        let index = id.index();
        if self.nodes[index].elements.generation() != id.generation() {
            self.scrap = gone(id).clone();
            return &mut self.scrap;
        }
        &mut self.nodes[index]
    }

    /// Puts a node into a free slot or a new one.
    ///
    /// # Panics
    ///
    /// Without a slot: `check_room` leaves enough for what the parser makes past it.
    pub(crate) fn add_node(&mut self, data: NodeData, owner: NodeId) -> NodeId {
        let is_document = matches!(data, NodeData::Document);
        let own = |id: NodeId| if is_document { id } else { owner };
        if let Some(id) = self.free.pop() {
            self.nodes[id.index()] = Node::new(data, own(id), id);
            return id;
        }
        let id = NodeId::from_index(self.nodes.len())
            .expect("the node limits keep the arena below its slots");
        self.nodes.push(Node::new(data, own(id), id));
        id
    }

    /// The slots that can still take a node.
    pub(crate) fn free_slots(&self) -> usize {
        MAX_SLOTS - self.nodes.len() + self.free.len()
    }

    /// The node `id`, which has no links any more, leaves its slot.
    pub(crate) fn free_slot(&mut self, id: NodeId) {
        if id == NodeId::DOCUMENT || !self.has(id) {
            return;
        }
        let empty = |id| Node::new(NodeData::Comment(String::new()), id, id);
        if let Some(next) = id.successor() {
            self.nodes[id.index()] = empty(next);
            self.free.push(next);
        } else {
            self.nodes[id.index()] = empty(id);
            self.used_up += 1;
        }
    }

    /// The free slots are taken in the order of their ids.
    pub(crate) fn sort_free_slots(&mut self) {
        self.free.sort_unstable_by(|a, b| b.cmp(a));
    }

    /// The element data of a node, if it is an element.
    pub fn element(&self, id: NodeId) -> Option<&ElementData> {
        self.node(id).as_element()
    }

    /// Mutable element data of a node, if it is an element. Not public:
    /// changes of attributes go through the change functions.
    pub(crate) fn element_mut(&mut self, id: NodeId) -> Option<&mut ElementData> {
        match &mut self.node_mut(id).data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    /// The parent of a node.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).parent
    }

    /// The parent of a node if the parent is an element.
    pub fn parent_element(&self, id: NodeId) -> Option<NodeId> {
        self.parent(id).filter(|&p| self.node(p).is_element())
    }

    /// Iterates over the children of a node.
    pub fn children(&self, id: NodeId) -> Children<'_> {
        Children {
            doc: self,
            next: self.node(id).first_child,
        }
    }

    /// The number of children of a node (kept, no walk).
    pub fn child_count(&self, id: NodeId) -> usize {
        self.node(id).child_count as usize
    }

    /// The number of element children of a node (kept, no walk).
    pub fn element_child_count(&self, id: NodeId) -> usize {
        self.node(id).elements.count()
    }

    /// The node that follows `current` in tree order inside the subtree of
    /// `root` (`None` after the last descendant of `root`).
    pub fn next_in_tree_order(&self, current: NodeId, root: NodeId) -> Option<NodeId> {
        self.successor(current, root)
    }

    /// Iterates over the element children of a node.
    pub fn element_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.children(id).filter(|&c| self.node(c).is_element())
    }

    /// Iterates over the ancestors of a node, nearest first. Does not include
    /// the node itself.
    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.parent(id), |&n| self.parent(n))
    }

    /// `isContentEditable`: whether the nearest HTML element, from `id` up,
    /// whose `contenteditable` attribute is in the "true", "plaintext-only"
    /// or "false" state is in a "true" or "plaintext-only" state. The empty
    /// string is "true"; a missing, "inherit" or unknown value continues at
    /// the parent (ASCII case-insensitive). A node that is not an HTML
    /// element is not editable.
    /// <https://html.spec.whatwg.org/multipage/interaction.html#contenteditable>
    pub fn is_content_editable(&self, id: NodeId) -> bool {
        if !self.element(id).is_some_and(ElementData::is_html) {
            return false;
        }
        // In design mode every element is editable, also under
        // `contenteditable=false` (Chromium 148, measured in
        // `tools/probes/editing-design.json`; the spec says the nearest
        // attribute wins).
        self.design_mode
            || std::iter::once(id)
                .chain(self.ancestors(id))
                .find_map(|node| self.own_content_editable(node))
                .unwrap_or(false)
    }

    /// `document.designMode`: true if the whole document is editable.
    pub fn design_mode(&self) -> bool {
        self.design_mode
    }

    /// Sets [`Document::design_mode`].
    pub fn set_design_mode(&mut self, on: bool) {
        if self.design_mode == on {
            return;
        }
        self.design_mode = on;
        // The states `:read-write` and `:read-only` of every element
        // change: the journal has no entry for that, so it counts as
        // incomplete and the engine restyles the whole document.
        self.generation += 1;
        self.journal.skip();
    }

    /// The editing host of `id` (an element, or a node in one): the highest
    /// element above it, or itself, with only editable elements between; the
    /// body in design mode. `None` if `id` is not editable.
    /// <https://html.spec.whatwg.org/multipage/interaction.html#editing-host>
    pub fn editing_host(&self, id: NodeId) -> Option<EditingHost> {
        let mut host: Option<EditingHost> = None;
        for node in std::iter::once(id).chain(self.ancestors(id)) {
            match self.own_content_editable(node) {
                Some(true) => {
                    let plain = match &host {
                        Some(inner) => inner.plain,
                        None => self
                            .element(node)
                            .and_then(|e| e.attr("contenteditable"))
                            .is_some_and(|v| v.eq_ignore_ascii_case("plaintext-only")),
                    };
                    host = Some(EditingHost { node, plain });
                }
                Some(false) => return host,
                None => {}
            }
        }
        if self.design_mode
            && let Some(body) = self.body()
            && (id == body || self.ancestors(id).any(|n| n == body))
        {
            let plain = host.is_some_and(|h| h.plain);
            return Some(EditingHost { node: body, plain });
        }
        host
    }

    /// True if the element `id` is an editing host by its own
    /// `contenteditable` attribute: it takes the focus.
    pub fn is_editing_host(&self, id: NodeId) -> bool {
        self.own_content_editable(id) == Some(true)
            && self.editing_host(id).is_some_and(|h| h.node == id)
    }

    /// The state of the `contenteditable` attribute of an HTML element:
    /// `Some(true)` for the empty string, `true` and `plaintext-only`,
    /// `Some(false)` for `false`, `None` for no attribute, `inherit` and
    /// unknown values (ASCII case-insensitive).
    pub fn own_content_editable(&self, id: NodeId) -> Option<bool> {
        let value = self
            .element(id)
            .filter(|e| e.is_html())?
            .attr("contenteditable")?;
        if value.is_empty()
            || value.eq_ignore_ascii_case("true")
            || value.eq_ignore_ascii_case("plaintext-only")
        {
            Some(true)
        } else if value.eq_ignore_ascii_case("false") {
            Some(false)
        } else {
            None
        }
    }

    /// Iterates over a node and all its descendants in tree order.
    pub fn descendants(&self, id: NodeId) -> Descendants<'_> {
        Descendants {
            doc: self,
            root: id,
            next: Some(id),
        }
    }

    /// The previous sibling that is an element.
    pub fn prev_sibling_element(&self, id: NodeId) -> Option<NodeId> {
        std::iter::successors(self.node(id).prev_sibling, |&n| self.node(n).prev_sibling)
            .find(|&n| self.node(n).is_element())
    }

    /// The next sibling that is an element.
    pub fn next_sibling_element(&self, id: NodeId) -> Option<NodeId> {
        std::iter::successors(self.node(id).next_sibling, |&n| self.node(n).next_sibling)
            .find(|&n| self.node(n).is_element())
    }

    /// The first child that is an element.
    pub fn first_element_child(&self, id: NodeId) -> Option<NodeId> {
        self.element_children(id).next()
    }

    /// The root element (`<html>`), if any.
    pub fn document_element(&self) -> Option<NodeId> {
        self.first_element_child(NodeId::DOCUMENT)
    }

    /// The `<head>` element: the first `head` child of the root element.
    pub fn head(&self) -> Option<NodeId> {
        let html = self.document_element()?;
        self.element_children(html)
            .find(|&c| self.is_html_element(c, &local_name!("head")))
    }

    /// The `<body>` element: the first `body` (or `frameset`) child of the
    /// root element.
    pub fn body(&self) -> Option<NodeId> {
        let html = self.document_element()?;
        self.element_children(html).find(|&c| {
            self.is_html_element(c, &local_name!("body"))
                || self.is_html_element(c, &local_name!("frameset"))
        })
    }

    /// True if the node is an HTML element with this local name.
    pub fn is_html_element(&self, id: NodeId, local: &LocalName) -> bool {
        self.element(id).is_some_and(|e| e.is_html_named(local))
    }

    /// The summary of `details`: its first `summary` child element. `None`
    /// if `details` is not an HTML `details` element or has no summary
    /// (it then shows a default one).
    /// <https://html.spec.whatwg.org/multipage/interactive-elements.html#the-details-element>
    pub fn details_summary(&self, details: NodeId) -> Option<NodeId> {
        if !self.is_html_element(details, &local_name!("details")) {
            return None;
        }
        self.element_children(details)
            .find(|&c| self.is_html_element(c, &local_name!("summary")))
    }

    /// The `details` element of which `summary` is the summary: its
    /// parent, if `summary` is the first `summary` child of an HTML
    /// `details` element.
    pub fn details_of_summary(&self, summary: NodeId) -> Option<NodeId> {
        let parent = self.parent(summary)?;
        (self.details_summary(parent) == Some(summary)).then_some(parent)
    }

    /// True if `node` is in the content of a closed `details` element: a
    /// descendant of a `details` without the `open` attribute that is
    /// not (in) its summary. The content of a closed `details` is laid
    /// out but not rendered.
    pub fn in_closed_details_content(&self, node: NodeId) -> bool {
        let mut child = node;
        while let Some(parent) = self.parent(child) {
            if let Some(details) = self.element(parent)
                && details.is_html_named(&local_name!("details"))
                && !details.has_attr("open")
                // Only a `summary` can be the summary (the check avoids
                // a search among the children of `details` otherwise).
                && !(self.is_html_element(child, &local_name!("summary"))
                    && self.details_summary(parent) == Some(child))
            {
                return true;
            }
            child = parent;
        }
        false
    }

    /// The concatenated text of all descendant text nodes.
    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        for n in self.descendants(id) {
            if let Some(t) = self.node(n).as_text() {
                out.push_str(t);
            }
        }
        out
    }

    /// The concatenated data of the text node descendants of `id`, except
    /// those inside a descendant `script` element of the HTML or SVG
    /// namespace (the "child text content" of an `option`).
    /// <https://html.spec.whatwg.org/multipage/form-elements.html#concept-option-label>
    pub fn text_content_without_scripts(&self, id: NodeId) -> String {
        let mut out = String::new();
        let mut stack: Vec<NodeId> = self.children(id).collect();
        stack.reverse();
        while let Some(n) = stack.pop() {
            if let Some(t) = self.node(n).as_text() {
                out.push_str(t);
                continue;
            }
            let script = self.element(n).is_some_and(|e| {
                &**e.local_name() == "script" && (e.is_html() || e.name.ns == ns!(svg))
            });
            if !script {
                let start = stack.len();
                stack.extend(self.children(n));
                stack[start..].reverse();
            }
        }
        out
    }

    /// The first element in tree order (under `root`) that satisfies `pred`.
    pub fn find_element(
        &self,
        root: NodeId,
        mut pred: impl FnMut(&ElementData) -> bool,
    ) -> Option<NodeId> {
        self.descendants(root)
            .find(|&n| self.element(n).is_some_and(&mut pred))
    }

    /// The first element in tree order with this `id` in the document of
    /// [`NodeId::DOCUMENT`] (from the id index).
    pub fn element_by_id(&self, id: &str) -> Option<NodeId> {
        self.get_element_by_id(NodeId::DOCUMENT, id)
    }

    /// The first element with each `id` attribute value, in one pass: the
    /// index for many lookups (`element_by_id` scans the tree).
    pub fn element_ids(&self) -> HashMap<&str, NodeId> {
        self.element_ids_in(NodeId::DOCUMENT)
    }

    /// [`Document::element_ids`] of the tree of `root`, for example a shadow root.
    pub fn element_ids_in(&self, root: NodeId) -> HashMap<&str, NodeId> {
        let mut ids = HashMap::new();
        for node in self.descendants(root) {
            if let Some(id) = self.element(node).and_then(ElementData::id) {
                ids.entry(id).or_insert(node);
            }
        }
        ids
    }

    /// The node document of a node: the document node that the node
    /// belongs to (a document node is its own node document).
    /// <https://dom.spec.whatwg.org/#concept-node-document>
    pub fn node_document(&self, id: NodeId) -> NodeId {
        self.node(id).owner
    }

    /// The root of the tree that contains `id`: its last ancestor, or the
    /// node itself. The root of a node in a shadow tree is its shadow root.
    pub fn root(&self, id: NodeId) -> NodeId {
        self.ancestors(id).last().unwrap_or(id)
    }

    /// True if `id` is the fragment with the contents of a template: its
    /// nodes are reachable through the template element.
    pub fn is_template_contents(&self, id: NodeId) -> bool {
        self.template_hosts.contains_key(&id)
    }

    /// True if the root of the tree that contains `id` is a document node
    /// (DOM "in a document tree": not in a shadow tree). The id index and
    /// the document's queries see these nodes only.
    pub fn in_document_tree(&self, id: NodeId) -> bool {
        matches!(self.node(self.root(id)).data, NodeData::Document)
    }

    /// DOM "connected": the shadow-including root of `id` is a document
    /// node. A node in a shadow tree is connected when its host is.
    /// <https://dom.spec.whatwg.org/#connected>
    pub fn is_connected(&self, id: NodeId) -> bool {
        let mut root = self.root(id);
        loop {
            match &self.node(root).data {
                NodeData::Document => return true,
                NodeData::ShadowRoot(data) => root = self.root(data.host),
                _ => return false,
            }
        }
    }

    /// True if `a` comes before `b` in tree order. Both must be in the same
    /// tree; otherwise the result is false.
    /// <https://dom.spec.whatwg.org/#concept-tree-preceding>
    pub fn precedes(&self, a: NodeId, b: NodeId) -> bool {
        self.precedes_within(a, b, usize::MAX, &mut 0)
            .unwrap_or(false)
    }

    /// [`Document::precedes`] with a bound: `None` if comparing two
    /// siblings takes more than `limit` steps. Two siblings are compared by
    /// a scan that goes both ways, so that the cost is the distance between
    /// them. `steps` gets the nodes that the comparison visited.
    pub fn precedes_within(
        &self,
        a: NodeId,
        b: NodeId,
        limit: usize,
        steps: &mut usize,
    ) -> Option<bool> {
        if a == b {
            return Some(false);
        }
        // The inclusive ancestors of each, root first.
        let path = |n: NodeId| {
            let mut path: Vec<NodeId> = std::iter::once(n).chain(self.ancestors(n)).collect();
            path.reverse();
            path
        };
        let (pa, pb) = (path(a), path(b));
        *steps += pa.len() + pb.len();
        if pa.first() != pb.first() {
            return Some(false);
        }
        let common = pa.iter().zip(&pb).take_while(|(x, y)| x == y).count();
        match (pa.get(common), pb.get(common)) {
            // `a` is an ancestor of `b`.
            (None, Some(_)) => Some(true),
            // Siblings under the last common ancestor: is `ca` before `cb`?
            (Some(&ca), Some(&cb)) => {
                let mut next = self.node(ca).next_sibling;
                let mut prev = self.node(ca).prev_sibling;
                let mut scanned = 0;
                while next.is_some() || prev.is_some() {
                    if scanned >= limit {
                        return None;
                    }
                    scanned += 1;
                    *steps += 1;
                    if next == Some(cb) {
                        return Some(true);
                    }
                    if prev == Some(cb) {
                        return Some(false);
                    }
                    next = next.and_then(|n| self.node(n).next_sibling);
                    prev = prev.and_then(|n| self.node(n).prev_sibling);
                }
                Some(false)
            }
            // `b` is an ancestor of `a`, or `a == b`.
            (_, None) => Some(false),
        }
    }
}

/// Iterator over the children of a node. See [`Document::children`].
pub struct Children<'a> {
    doc: &'a Document,
    next: Option<NodeId>,
}

impl Iterator for Children<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        let current = self.next?;
        self.next = self.doc.node(current).next_sibling;
        Some(current)
    }
}

/// Pre-order iterator over a subtree. See [`Document::descendants`].
pub struct Descendants<'a> {
    doc: &'a Document,
    root: NodeId,
    next: Option<NodeId>,
}

impl Document {
    /// The tree-order successor of `current` that is not above `root`.
    fn successor(&self, current: NodeId, root: NodeId) -> Option<NodeId> {
        if let Some(child) = self.node(current).first_child {
            return Some(child);
        }
        // Go up until a node with a next sibling is found, but never
        // above the root.
        let mut n = current;
        loop {
            if n == root {
                return None;
            }
            let node = self.node(n);
            if let Some(sibling) = node.next_sibling {
                return Some(sibling);
            }
            n = node.parent?;
        }
    }
}

impl Iterator for Descendants<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        let current = self.next?;
        self.next = self.doc.successor(current, self.root);
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(local: &str) -> QualName {
        QualName::new(None, ns!(html), LocalName::from(local))
    }

    #[test]
    fn child_counts_follow_the_tree_changes() {
        let mut doc = crate::parse_html("<div id=d>a<p id=p1></p>b<p id=p2></p></div>");
        let d = doc.element_by_id("d").expect("d");
        let p1 = doc.element_by_id("p1").expect("p1");
        assert_eq!((doc.child_count(d), doc.element_child_count(d)), (4, 2));
        doc.remove(p1);
        assert_eq!((doc.child_count(d), doc.element_child_count(d)), (3, 1));
        let text = doc.create_text("x").expect("text");
        doc.append_child(d, text).expect("append");
        doc.append_child(d, p1).expect("append");
        assert_eq!((doc.child_count(d), doc.element_child_count(d)), (5, 2));
        assert_eq!(doc.children(d).count(), doc.child_count(d));
        let root = doc.document_element().expect("root");
        let expected: Vec<NodeId> = doc.descendants(root).collect();
        let mut walked = vec![root];
        while let Some(n) = doc.next_in_tree_order(*walked.last().expect("one"), root) {
            walked.push(n);
        }
        assert_eq!(walked, expected);
    }

    #[test]
    fn details_summaries() {
        let doc = crate::parse_html(
            "<details id=a><p id=p>x</p><summary id=s1>1</summary><summary id=s2>2</summary>\
             <div id=d><span id=inner></span></div></details>\
             <details id=b open><summary id=s3>3</summary><i id=i>x</i></details>\
             <summary id=lone>x</summary>",
        );
        let id = |name: &str| doc.element_by_id(name).expect("element");
        assert_eq!(doc.details_summary(id("a")), Some(id("s1")));
        assert_eq!(doc.details_summary(id("p")), None);
        assert_eq!(doc.details_of_summary(id("s1")), Some(id("a")));
        assert_eq!(doc.details_of_summary(id("s2")), None);
        assert_eq!(doc.details_of_summary(id("lone")), None);
        let hidden = |name: &str| doc.in_closed_details_content(id(name));
        // The summaries other than the first and all other children are in
        // the content; the first summary is not.
        assert!(hidden("p") && hidden("s2") && hidden("inner") && hidden("d"));
        assert!(!hidden("s1") && !hidden("a") && !hidden("lone"));
        assert!(!hidden("s3") && !hidden("i"));
    }

    #[test]
    fn traversal() {
        let doc = crate::parse_html("<html><body><a id=a><c id=c></c>xy</a><b id=b></b>");
        let id = |name: &str| doc.element_by_id(name).expect("element");
        let (a, b, c) = (id("a"), id("b"), id("c"));
        let body = doc.body().expect("body");
        assert_eq!(doc.children(body).collect::<Vec<_>>(), vec![a, b]);
        assert_eq!(doc.text_content(body), "xy");
        assert_eq!(doc.descendants(a).count(), 3, "a, c and the text");
        assert_eq!(doc.ancestors(a).last(), Some(NodeId::DOCUMENT));
        assert_eq!(doc.next_sibling_element(a), Some(b));
        assert_eq!(doc.prev_sibling_element(b), Some(a));
        assert!(doc.precedes(a, c) && doc.precedes(c, b) && doc.precedes(a, b));
        assert!(!doc.precedes(b, a) && !doc.precedes(c, a) && !doc.precedes(a, a));
        assert!(doc.is_connected(c));
        assert_eq!(doc.root(c), NodeId::DOCUMENT);
    }

    #[test]
    fn attributes_and_classes() {
        let attr = |name: &str, value: &str| Attribute {
            name: QualName::new(None, ns!(), LocalName::from(name)),
            value: value.to_owned(),
        };
        let e = ElementData::new(
            html("div"),
            vec![attr("class", " a\tb  c "), attr("id", "main")],
        );
        assert!(e.has_class("b"));
        assert!(!e.has_class("d"));
        assert_eq!(e.classes().collect::<Vec<_>>(), vec!["a", "b", "c"]);
        assert_eq!(e.id(), Some("main"));
        let e = ElementData::new(html("div"), vec![attr("id", "")]);
        assert_eq!(e.id(), None);
        assert!(e.has_attr("id"));
    }
}
