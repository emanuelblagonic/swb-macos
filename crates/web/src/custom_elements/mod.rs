//! Custom elements (HTML §4.13,
//! <https://html.spec.whatwg.org/multipage/custom-elements.html>; ADR 0035).
//!
//! - The definitions belong to the agent ([`Agent`], in `WebState`): an
//!   element keeps its definition when it moves to another document of the
//!   runtime. The number in the element's data (`swb_dom::ElementData`, 0 for
//!   none) is the index in [`Agent::definitions`] plus one. Definitions are
//!   never removed.
//! - A window has one registry ([`Registry`], in `DocState`): its names and
//!   constructors, the "element definition is running" flag and the
//!   when-defined promises. `registry.rs` has the `CustomElementRegistry`
//!   interface (`define`, `get`, `getName`, `whenDefined`, `upgrade`).
//! - `constructor.rs`: the HTML element constructors (`[HTMLConstructor]`)
//!   with the construction stack of each definition; `create.rs`: "create an
//!   element" with the synchronous custom elements flag (`createElement`,
//!   `createElementNS`, and the parser's synchronous construction,
//!   `parser_custom_element`); `upgrade.rs`: the upgrade, "try to upgrade"
//!   and the upgrade candidates of a new definition; `reactions.rs`: the
//!   custom element reactions (the element queues, the reactions stack, the
//!   backup element queue, the invocation with its nesting limit);
//!   `sink.rs`: the reactions of DOM changes, which the document's mutation
//!   sink enqueues.
//!
//! Only the window's document has a registry: a document of
//! `createHTMLDocument`, `DOMParser` or template contents has none (measured,
//! cases `create-element-sync` and `upgrade-at-define`). In an arena, the
//! window's document is [`NodeId::DOCUMENT`].
//!
//! `forms.rs`: form-associated custom elements and their callbacks;
//! `internals.rs`: `ElementInternals` (the ADR 0035 amendment).
//!
//! Out of scope: scoped registries, `connectedMoveCallback` and
//! `formStateRestoreCallback` (read, never called).

pub(crate) mod constructor;
pub(crate) mod create;
pub(crate) mod forms;
pub(crate) mod internals;
pub(crate) mod reactions;
mod registry;
pub(crate) mod sink;
pub(crate) mod upgrade;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use swb_dom::{LocalName, NodeId};
use swb_js::{Gc, Object, Runtime, Tracer, VmError, VmResult};

use crate::state::{DocKey, Place, state, state_mut};

pub(crate) use reactions::Reactions;
pub(crate) use registry::registry_object;

/// The most definitions of an agent (ADR 0035 section 10; Chromium has no
/// limit).
pub(crate) const MAX_DEFINITIONS: usize = 65_536;

/// The most observed attribute names of all definitions of an agent, and
/// the most bytes of their text.
pub(crate) const MAX_OBSERVED_NAMES: usize = 1 << 20;
pub(crate) const MAX_OBSERVED_BYTES: usize = 16 << 20;

/// The most pending when-defined promises of a registry.
pub(crate) const MAX_WHEN_DEFINED: usize = 65_536;

/// The most bytes of the names of the definitions of an agent, and of the
/// names that wait in `whenDefined` in a registry (the engine's heap limit
/// does not count these Rust copies; ADR 0035 section 10).
pub(crate) const MAX_NAME_BYTES: usize = 16 << 20;

/// The lifecycle callbacks of a definition, in the order in which `define`
/// reads them (measured, case `define-read-order`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Callback {
    Connected,
    Disconnected,
    ConnectedMove,
    Adopted,
    AttributeChanged,
    /// The callbacks of a form-associated custom element.
    FormAssociated,
    FormReset,
    FormDisabled,
    /// Read, never called: swb restores no form state.
    FormStateRestore,
}

/// The number of callbacks.
pub(crate) const CALLBACKS: usize = 9;

impl Callback {
    /// All callbacks, in the order of `define`'s reads.
    pub(crate) const ALL: [Callback; CALLBACKS] = [
        Callback::Connected,
        Callback::Disconnected,
        Callback::ConnectedMove,
        Callback::Adopted,
        Callback::AttributeChanged,
        Callback::FormAssociated,
        Callback::FormReset,
        Callback::FormDisabled,
        Callback::FormStateRestore,
    ];

    /// True for the callbacks that `define` reads only of a form-associated
    /// custom element.
    pub(crate) fn is_of_forms(self) -> bool {
        matches!(
            self,
            Callback::FormAssociated
                | Callback::FormReset
                | Callback::FormDisabled
                | Callback::FormStateRestore
        )
    }

    /// The property name of the callback on the prototype.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Callback::Connected => "connectedCallback",
            Callback::Disconnected => "disconnectedCallback",
            Callback::ConnectedMove => "connectedMoveCallback",
            Callback::Adopted => "adoptedCallback",
            Callback::AttributeChanged => "attributeChangedCallback",
            Callback::FormAssociated => "formAssociatedCallback",
            Callback::FormReset => "formResetCallback",
            Callback::FormDisabled => "formDisabledCallback",
            Callback::FormStateRestore => "formStateRestoreCallback",
        }
    }
}

/// An entry of a construction stack: an element that waits for its
/// constructor, or the "already constructed" marker (which keeps the place
/// of the element). The place follows the element when a constructor moves
/// it to another arena ([`Definition::rekey_stack`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StackEntry {
    Element(DocKey, NodeId),
    AlreadyConstructed(DocKey, NodeId),
}

impl StackEntry {
    /// The element of the entry.
    pub(crate) fn place(self) -> Place {
        match self {
            StackEntry::Element(key, node) | StackEntry::AlreadyConstructed(key, node) => {
                Place { key, node }
            }
        }
    }

    fn with_place(self, Place { key, node }: Place) -> StackEntry {
        match self {
            StackEntry::Element(..) => StackEntry::Element(key, node),
            StackEntry::AlreadyConstructed(..) => StackEntry::AlreadyConstructed(key, node),
        }
    }
}

/// HTML "custom element definition".
pub(crate) struct Definition {
    /// The name, which is also the local name of an autonomous custom
    /// element.
    pub(crate) name: LocalName,
    /// The local name of a customized built-in element (the ADR 0035 amendment).
    pub(crate) extends: Option<LocalName>,
    pub(crate) constructor: Gc<Object>,
    /// The lifecycle callbacks in the order of [`Callback::ALL`].
    pub(crate) callbacks: [Option<Gc<Object>>; CALLBACKS],
    pub(crate) observed: Rc<HashSet<LocalName>>,
    /// The elements take part in forms (`forms.rs`).
    pub(crate) form_associated: bool,
    /// `disabledFeatures` has `internals`: `attachInternals()` throws.
    pub(crate) disable_internals: bool,
    /// The disable-shadow flag (`disabledFeatures` has `shadow`): checked by
    /// `attachShadow` and at an upgrade (ADR 0036 section 3).
    pub(crate) disable_shadow: bool,
    pub(crate) construction_stack: Vec<StackEntry>,
    /// The document of the window whose registry holds the definition.
    pub(crate) window: DocKey,
}

impl Definition {
    /// The elements of `pairs` (old id, new id) went from the document
    /// `from` to the document `to` (ADR 0031 transplant): the entries of the
    /// construction stack follow them.
    pub(crate) fn rekey_stack(&mut self, from: DocKey, to: DocKey, pairs: &[(NodeId, NodeId)]) {
        for entry in &mut self.construction_stack {
            let Place { key, node } = entry.place();
            if key == from
                && let Some(&(_, new)) = pairs.iter().find(|(old, _)| *old == node)
            {
                *entry = entry.with_place(Place { key: to, node: new });
            }
        }
    }

    /// The local name of the elements.
    pub(crate) fn local_name(&self) -> &LocalName {
        self.extends.as_ref().unwrap_or(&self.name)
    }

    /// The function of a lifecycle callback, if the prototype had one.
    pub(crate) fn callback(&self, callback: Callback) -> Option<Gc<Object>> {
        let index = Callback::ALL.iter().position(|&c| c == callback)?;
        self.callbacks.get(index).copied().flatten()
    }
}

/// The custom element state of the agent.
#[derive(Default)]
pub(crate) struct Agent {
    /// The definitions; the number of a definition is its index plus one.
    pub(crate) definitions: Vec<Definition>,
    /// The reactions, Rust data only (shared with the documents' mutation
    /// sinks with ADR 0035 sub-feature 4b).
    pub(crate) reactions: Rc<RefCell<Reactions>>,
    /// The observed attribute names of all definitions and their bytes.
    pub(crate) observed_names: usize,
    pub(crate) observed_bytes: usize,
    /// The bytes of the names of the definitions.
    pub(crate) name_bytes: usize,
    /// True after the warning about the definition budget.
    pub(crate) budget_warned: bool,
    /// The function of the backup element queue's microtask, made at its
    /// first use.
    pub(crate) backup_fn: Option<Gc<Object>>,
}

impl Drop for Agent {
    /// The sinks of the documents outlive the runtime: they must queue no
    /// more reactions that nobody invokes.
    fn drop(&mut self) {
        self.close();
    }
}

impl Agent {
    /// The runtime is gone or stopped: the sinks of the documents queue
    /// nothing more. Does nothing while the state is in use (as
    /// `MutationState::close`).
    pub(crate) fn close(&self) {
        if let Ok(mut reactions) = self.reactions.try_borrow_mut() {
            reactions.close();
        }
    }

    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        for definition in &self.definitions {
            tracer.object(definition.constructor);
            for callback in definition.callbacks.iter().flatten() {
                tracer.object(*callback);
            }
        }
        if let Some(function) = self.backup_fn {
            tracer.object(function);
        }
    }
}

/// The `CustomElementRegistry` of a window.
#[derive(Default)]
pub(crate) struct Registry {
    /// The object, made at the first read of `window.customElements`.
    pub(crate) object: Option<Gc<Object>>,
    /// The definitions by name and by constructor.
    pub(crate) by_name: HashMap<LocalName, u32>,
    pub(crate) by_constructor: HashMap<Gc<Object>, u32>,
    /// HTML "element definition is running".
    pub(crate) running: bool,
    /// HTML "when-defined promise map".
    pub(crate) when_defined: HashMap<String, Gc<Object>>,
    /// The bytes of the keys of `when_defined`.
    pub(crate) when_defined_bytes: usize,
    /// True after the warning about the when-defined budget.
    pub(crate) when_defined_warned: bool,
    /// HTML "throw-on-dynamic-markup-insertion counter" of the window's
    /// document: above 0 while the parser runs a custom element constructor
    /// (`create.rs`, `create_for_token`); `document.write`, `writeln`,
    /// `open` and `close` throw then (`document_write.rs`).
    pub(crate) throw_on_dynamic_markup: u32,
}

impl Registry {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(object) = self.object {
            tracer.object(object);
        }
        for promise in self.when_defined.values() {
            tracer.object(*promise);
        }
    }
}

/// The definition with this number.
pub(crate) fn definition(rt: &Runtime, number: u32) -> VmResult<&Definition> {
    let index = (number as usize).wrapping_sub(1);
    state(rt)?
        .custom
        .definitions
        .get(index)
        .ok_or(VmError::invariant(
            "a custom element definition number without a definition",
        ))
}

/// True if the window that defined the definition `number` has no active
/// document any more (its frame navigated or went): the reactions of the
/// definition do nothing. HTML: the callback would run script in a realm
/// whose settings object has scripting disabled, because its responsible
/// document is not fully active
/// (<https://html.spec.whatwg.org/multipage/webappapis.html#concept-environment-scripting-disabled>,
/// "check if we can run script").
pub(crate) fn window_gone(rt: &Runtime, number: u32) -> VmResult<bool> {
    let window = definition(rt, number)?.window;
    Ok(crate::state::task_document(state(rt)?, window).is_none())
}

/// The definition with this number, for changes.
pub(crate) fn definition_mut(rt: &mut Runtime, number: u32) -> VmResult<&mut Definition> {
    let index = (number as usize).wrapping_sub(1);
    state_mut(rt)?
        .custom
        .definitions
        .get_mut(index)
        .ok_or(VmError::invariant(
            "a custom element definition number without a definition",
        ))
}

/// HTML "look up a custom element definition" for an HTML element named
/// `local` with the `is` value `is` whose node document is `document` (a
/// node of the current document's arena): the number of the definition in
/// the window's registry, if `document` is the window's document.
/// <https://html.spec.whatwg.org/multipage/custom-elements.html#look-up-a-custom-element-definition>
pub(crate) fn look_up(
    rt: &Runtime,
    document: NodeId,
    local: &LocalName,
    is: Option<&LocalName>,
) -> Option<u32> {
    if document != NodeId::DOCUMENT {
        return None;
    }
    let state = state(rt).ok()?;
    if state.custom.definitions.is_empty() {
        return None;
    }
    let named = |name: &LocalName| {
        let number = *state.doc.custom.by_name.get(name)?;
        let index = (number as usize).checked_sub(1)?;
        let definition = state.custom.definitions.get(index)?;
        (definition.local_name() == local).then_some(number)
    };
    named(local).or_else(|| named(is?))
}

/// DOM "adopt" for a subtree that came from the document node `old` (of
/// another arena): `adoptedCallback` reactions for its custom elements.
pub(crate) fn adopted_from(rt: &mut Runtime, root: NodeId, old: Place) -> VmResult<()> {
    if !any_definitions(rt) {
        return Ok(());
    }
    let key = crate::state::document_key(rt)?;
    let web = state(rt)?;
    let attention =
        web.custom
            .reactions
            .borrow_mut()
            .on_adopted_from(key, crate::state::dom(rt)?, root, old);
    reactions::after_sink(rt, attention)
}

/// DOM "attach a shadow root" step 3: the disable-shadow flag of the
/// definition that the registry of `element`'s node document has for the
/// element's name and `is` value. Measured: also for an element that the definition did
/// not construct (case `attach-errors`, `createElement` of a defined name).
pub(crate) fn shadow_disabled(rt: &Runtime, element: NodeId) -> VmResult<bool> {
    if !any_definitions(rt) {
        return Ok(false);
    }
    let dom = crate::state::dom(rt)?;
    let Some(data) = dom.element(element) else {
        return Ok(false);
    };
    let is = dom.is_value(element);
    if is.is_none() && !swb_dom::is_valid_custom_element_name(&data.name.local) {
        return Ok(false);
    }
    let Some(number) = look_up(rt, dom.node_document(element), &data.name.local, is) else {
        return Ok(false);
    };
    Ok(definition(rt, number)?.disable_shadow)
}

/// True if the agent has a custom element definition.
#[inline]
pub(crate) fn any_definitions(rt: &Runtime) -> bool {
    rt.host_flags() & (1 << crate::bindings::ce::DEFINITIONS_BIT) != 0
}
