//! Upgrades (HTML §4.13.5,
//! <https://html.spec.whatwg.org/multipage/custom-elements.html#upgrades>;
//! ADR 0035 section 4): "upgrade an element", "try to upgrade an element",
//! the upgrade candidates of a new definition, and "enqueue a custom
//! element callback reaction".

use swb_dom::{CustomElementState, LocalName, NodeId, ns};
use swb_js::{ScriptError, ThrowKind, Value, VmError, VmResult};

use super::reactions::{self, Args, Origin, Reaction};
use super::{Callback, StackEntry, definition, definition_mut};
use crate::state::{Place, dom, dom_mut};
use swb_js::Runtime;

/// The nodes that a walk visits between two checks of the time limit.
const NODES_PER_CHECK: usize = 4096;

/// HTML "enqueue a custom element callback reaction" for the element at
/// `place` (a node of the current document) with the definition `number`:
/// nothing if the definition has no such callback, or for
/// `attributeChangedCallback` if the attribute's local name is not observed.
pub(crate) fn enqueue_callback(
    rt: &mut Runtime,
    place: Place,
    number: u32,
    callback: Callback,
    args: Args,
) -> VmResult<()> {
    let definition = definition(rt, number)?;
    if definition.callback(callback).is_none() {
        return Ok(());
    }
    if let Args::Attribute { local, .. } = &args
        && !definition.observed.contains(local)
    {
        return Ok(());
    }
    reactions::enqueue(
        rt,
        place,
        Reaction::Callback(callback, args, Origin::Upgrade),
    )
}

/// HTML "enqueue a custom element upgrade reaction".
pub(crate) fn enqueue_upgrade(rt: &mut Runtime, place: Place, number: u32) -> VmResult<()> {
    reactions::enqueue(rt, place, Reaction::Upgrade(number))
}

/// Upgrade reactions for the elements of the subtree of `root` (of the
/// current document) whose names the registry of their node document
/// defines, in tree order: the copies of a clone or an import, the nodes of
/// a parsed fragment (ADR 0035 section 7).
pub(crate) fn enqueue_copies(rt: &mut Runtime, root: NodeId) -> VmResult<()> {
    if !super::any_definitions(rt) {
        return Ok(());
    }
    let key = crate::state::document_key(rt)?;
    let web = crate::state::state(rt)?;
    let attention = web
        .custom
        .reactions
        .borrow_mut()
        .on_copies(key, dom(rt)?, root);
    reactions::after_sink(rt, attention)
}

/// HTML "try to upgrade an element" for an element of the current
/// document: an upgrade reaction if its node document's registry has a
/// definition of its name.
pub(crate) fn try_upgrade(rt: &mut Runtime, element: NodeId) -> VmResult<()> {
    let dom = dom(rt)?;
    let Some(data) = dom.element(element).filter(|e| e.name.ns == ns!(html)) else {
        return Ok(());
    };
    let Some(number) = super::look_up(
        rt,
        dom.node_document(element),
        &data.name.local,
        dom.is_value(element),
    ) else {
        return Ok(());
    };
    let key = crate::state::document_key(rt)?;
    enqueue_upgrade(rt, Place { key, node: element }, number)
}

/// The upgrade candidates of a new definition: an upgrade reaction for each
/// element of the window's document, in shadow-including tree order, in the
/// HTML namespace with the definition's local name, and its name as the `is`
/// value for a customized built-in element (HTML `define` step "upgrade
/// candidates"; measured order, case `custom-elements-in-shadow`).
/// The arena's set of created custom element names skips the walk for a
/// name that no element has.
/// Returns the number of candidates.
pub(crate) fn upgrade_candidates(
    rt: &mut Runtime,
    number: u32,
    name: &LocalName,
    extends: Option<&LocalName>,
) -> VmResult<usize> {
    let dom = dom(rt)?;
    if !dom.created_custom_name(name) {
        return Ok(0);
    }
    let mut visited = 0;
    let candidates: Vec<NodeId> = dom
        .shadow_including_descendants(NodeId::DOCUMENT)
        .inspect(|_| visited += 1)
        .filter(|&node| {
            dom.element(node).is_some_and(|e| {
                e.is_html_named(extends.unwrap_or(name))
                    && (extends.is_none() || dom.is_value(node) == Some(name))
            })
        })
        .collect();
    charge_walk(rt, visited)?;
    let key = crate::state::document_key(rt)?;
    let count = candidates.len();
    for node in candidates {
        enqueue_upgrade(rt, Place { key, node }, number)?;
    }
    Ok(count)
}

/// `customElements.upgrade(root)`: tries to upgrade each shadow-including
/// inclusive descendant of `root` in shadow-including tree order.
pub(crate) fn upgrade_subtree(rt: &mut Runtime, root: NodeId) -> VmResult<()> {
    if !super::any_definitions(rt) {
        return Ok(());
    }
    let dom = dom(rt)?;
    let mut visited = 0;
    let elements: Vec<NodeId> = dom
        .shadow_including_descendants(root)
        .inspect(|_| visited += 1)
        .filter(|&node| dom.element(node).is_some())
        .collect();
    charge_walk(rt, visited)?;
    for element in elements {
        try_upgrade(rt, element)?;
    }
    Ok(())
}

/// The time check after a walk of `visited` nodes (native work that the
/// countdown of the VM does not see).
fn charge_walk(rt: &mut Runtime, visited: usize) -> VmResult<()> {
    if visited >= NODES_PER_CHECK {
        rt.check_time()?;
    }
    Ok(())
}

/// Runs an upgrade reaction: upgrades the element and reports an error.
/// Returns the place where the element is afterwards: the reactions that
/// the upgrade queued are in its queue, and run in the same loop (as the
/// element queue of the element in HTML).
pub(crate) fn upgrade_reaction(rt: &mut Runtime, place: Place, number: u32) -> VmResult<Place> {
    if super::window_gone(rt, number)? {
        return Ok(place);
    }
    let entered = crate::state::switch_if_other(rt, place.key)?;
    let result = upgrade(rt, place.node, number);
    crate::state::leave(rt, entered);
    Ok(result?.unwrap_or(place))
}

/// Why an upgrade failed.
enum Failure {
    /// The constructor threw.
    Thrown(ScriptError),
    /// The constructor returned another object.
    NotTheElement,
}

/// "Create an element" step 5.3 of a customized built-in element with the
/// synchronous custom elements flag: the new element of the current document
/// is upgraded at once, a failure is reported. At the nesting limit the
/// element fails without a report.
pub(super) fn upgrade_now(rt: &mut Runtime, element: NodeId, number: u32) -> VmResult<()> {
    let reactions = reactions::shared(rt)?;
    if !reactions.borrow_mut().enter() {
        dom_mut(rt)?.set_custom_element_state(element, CustomElementState::Failed, Some(0));
        return Ok(());
    }
    let result = upgrade(rt, element, number);
    reactions.borrow_mut().leave();
    result.map(drop)
}

/// HTML "upgrade an element" of an element of the current document.
/// <https://html.spec.whatwg.org/multipage/custom-elements.html#concept-upgrade-an-element>
///
/// Returns the element's place after the constructor (the constructor can
/// move it to another arena), or `None` if no constructor ran.
fn upgrade(rt: &mut Runtime, element: NodeId, number: u32) -> VmResult<Option<Place>> {
    let dom = dom(rt)?;
    let Some(data) = dom.element(element) else {
        return Ok(None);
    };
    // Step 1.
    if !matches!(
        data.custom_element_state(),
        CustomElementState::Undefined | CustomElementState::Uncustomized
    ) {
        return Ok(None);
    }
    let wanted = definition(rt, number)?;
    let disable_shadow = wanted.disable_shadow;
    let form_associated = wanted.form_associated;
    let attributes = observed_attributes(
        data,
        wanted.callback(Callback::AttributeChanged).is_some(),
        &wanted.observed,
    );
    let connected = dom.is_connected(element);
    let key = crate::state::document_key(rt)?;
    let place = Place { key, node: element };
    // Steps 2 to 5.
    dom_mut(rt)?.set_custom_element_state(element, CustomElementState::Failed, Some(number));
    if form_associated {
        dom_mut(rt)?.set_form_associated(element, true);
    }
    for args in attributes {
        enqueue_callback(rt, place, number, Callback::AttributeChanged, args)?;
    }
    if connected {
        enqueue_callback(rt, place, number, Callback::Connected, Args::None)?;
    }
    // Steps 6 to 9.
    definition_mut(rt, number)?
        .construction_stack
        .push(StackEntry::Element(key, element));
    if disable_shadow && crate::state::dom(rt)?.shadow_root(element).is_some() {
        shadow_disabled_failure(rt, place, number)?;
        return Ok(Some(place));
    }
    dom_mut(rt)?.set_custom_element_state(element, CustomElementState::Precustomized, None);
    let constructor = definition(rt, number)?.constructor;
    let result = rt.construct_function(Value::Object(constructor), &[]);
    // A constructor can move its element to another arena: the stack entry
    // followed it (`Definition::rekey_stack`).
    let end = definition_mut(rt, number)?.construction_stack.pop();
    let place = end.map_or(place, StackEntry::place);
    let entered = crate::state::switch_if_other(rt, place.key)?;
    let failure = finish(rt, place, number, result);
    crate::state::leave(rt, entered);
    let Some(failure) = failure? else {
        return Ok(Some(place));
    };
    let reported = match failure {
        Failure::Thrown(ScriptError::Terminated(termination)) => {
            Err(VmError::Terminated(termination))
        }
        Failure::Thrown(ScriptError::Internal(error)) => Err(VmError::Internal(error)),
        Failure::Thrown(error) => {
            let site = crate::errors::Site::named("a custom element constructor");
            crate::errors::report_callback(rt, constructor, &site, &error)
        }
        Failure::NotTheElement => {
            let error = rt.new_error(
                ThrowKind::TypeError,
                "custom element constructors must call super() first and must not return a different object",
            )?;
            crate::errors::report_host_error(rt, Value::Object(error), false)
        }
    };
    reported.map(|()| Some(place))
}

/// The steps after the constructor of an upgrade (10 and 11, or the failure
/// steps) for the element at `place`, which is in the current document:
/// `None` if it succeeded.
fn finish(
    rt: &mut Runtime,
    place: Place,
    number: u32,
    result: Result<Value, ScriptError>,
) -> VmResult<Option<Failure>> {
    let element = place.node;
    let failure = match result {
        Ok(value) => {
            let wrapper = crate::state::existing_wrapper(rt, element)?;
            (wrapper.map(Value::Object) != Some(value)).then_some(Failure::NotTheElement)
        }
        Err(error) => Some(Failure::Thrown(error)),
    };
    let Some(failure) = failure else {
        // Step 11.
        dom_mut(rt)?.set_custom_element_state(element, CustomElementState::Custom, None);
        super::forms::upgraded(rt, place)?;
        log::debug!(
            "upgraded a custom element: {}",
            definition(rt, number)?.name
        );
        return Ok(None);
    };
    fail(rt, place, number)?;
    Ok(Some(failure))
}

/// The failure steps of an upgrade of the element at `place` (in the current
/// document): no definition, no reactions; the state stays `failed` or
/// `precustomized` (measured: not `:defined`, never upgraded again).
fn fail(rt: &mut Runtime, place: Place, number: u32) -> VmResult<()> {
    log::debug!(
        "the upgrade of a custom element failed: {}",
        definition(rt, number)?.name
    );
    let element = place.node;
    let (state, _) = dom(rt)?.custom_element_state(element);
    let dom = dom_mut(rt)?;
    dom.set_custom_element_state(element, state, Some(0));
    dom.set_form_associated(element, false);
    reactions::shared(rt)?.borrow_mut().clear(place);
    Ok(())
}

/// HTML "upgrade an element" step 9.1: a definition with the disable-shadow
/// flag and an element that has a shadow root. The upgrade fails before
/// the constructor, with a report without a prefix (measured, case
/// `attach-errors`).
fn shadow_disabled_failure(rt: &mut Runtime, place: Place, number: u32) -> VmResult<()> {
    definition_mut(rt, number)?.construction_stack.pop();
    fail(rt, place, number)?;
    let realm = crate::state::doc_realm(rt)?;
    let error = crate::bindings::dom_exception::create(
        rt,
        realm,
        crate::generated::DOM_EXCEPTION,
        "NotSupportedError",
        "The element already has a ShadowRoot though it is disabled by disabledFeatures static field.",
    )?;
    crate::errors::report_host_error(rt, Value::Object(error), true)
}

/// The `attributeChangedCallback` arguments of the upgrade for the attributes
/// of `data`: only the observed ones, and none if the definition has no
/// callback. `enqueue_callback` would drop the others, but only after their
/// values were copied.
fn observed_attributes(
    data: &swb_dom::ElementData,
    has_callback: bool,
    observed: &std::collections::HashSet<LocalName>,
) -> Vec<Args> {
    if !has_callback {
        return Vec::new();
    }
    data.attributes()
        .iter()
        .filter(|a| observed.contains(&a.name.local))
        .map(|a| Args::Attribute {
            local: a.name.local.clone(),
            old: None,
            new: Some(a.value.clone()),
            namespace: (a.name.ns != ns!()).then(|| a.name.ns.to_string()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use swb_dom::{Attribute, ElementData, QualName};

    use super::*;

    fn element() -> ElementData {
        let attribute = |name: &str, value: &str| Attribute {
            name: QualName::new(None, ns!(), LocalName::from(name)),
            value: value.to_owned(),
        };
        ElementData::new(
            QualName::new(None, ns!(html), LocalName::from("x-a")),
            vec![
                attribute("a", "1"),
                attribute("b", "2"),
                attribute("c", "3"),
            ],
        )
    }

    /// An upgrade copies the values of the observed attributes only.
    #[test]
    fn the_upgrade_copies_only_the_observed_attributes() {
        let observed: HashSet<LocalName> = [LocalName::from("b")].into_iter().collect();
        let args = observed_attributes(&element(), true, &observed);
        assert_eq!(
            args,
            vec![Args::Attribute {
                local: LocalName::from("b"),
                old: None,
                new: Some("2".to_owned()),
                namespace: None,
            }]
        );
        assert_eq!(observed_attributes(&element(), false, &observed), vec![]);
    }
}
