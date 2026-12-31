//! Controls outside the window's document: in the forms, fragments and templates that scripts
//! build. The document's [`Forms`] do not have them: their state is in the DOM and in the
//! [`Seeds`].
//!
//! The groups of their radio buttons
//! (<https://html.spec.whatwg.org/multipage/input.html#radio-button-group>) follow
//! Chromium 159 (`radio-groups.txt` of the tests): if a script checks a button, the others of
//! its tree with its name and form owner are unchecked at once. Buttons that are inserted or
//! have a `checked` attribute meet their group only in a form.

use std::collections::HashMap;
use std::rc::Rc;

use swb_dom::{Document, NodeId};
use swb_web::ChosenFiles;

use super::script::{Seeds, options_of_detached};
use super::{
    ControlState, ControlType, DisabledElements, Forms, InputType, current_owner, default_state,
    is_barred, sanitize_value,
};

const RADIO: ControlType = ControlType::Input(InputType::Radio);

impl Forms {
    /// A set of states with one control, for a control that is not in the
    /// document.
    pub(crate) fn single(node: NodeId, state: ControlState) -> Forms {
        let mut forms = Forms::default();
        forms.controls.insert(node, state);
        forms
    }

    /// The controls in the tree of `root`, which is not in the window's document, with the
    /// states that the DOM and the writes of scripts (`seeds`) give them; the files and
    /// the values of custom elements are those of `old`.
    pub(crate) fn of_tree(doc: &Document, root: NodeId, seeds: &Seeds, old: &Forms) -> Forms {
        let mut forms = Forms::default();
        forms.take_custom_values(old);
        let mut radios = Vec::new();
        for node in doc.shadow_including_descendants(root) {
            let Some(e) = doc.element(node) else {
                continue;
            };
            let Some(ty) = ControlType::of(e) else {
                if e.is_form_associated() {
                    forms.add_custom(doc, node);
                }
                continue;
            };
            let mut state = detached_state(doc, node, ty, seeds, old.files(node));
            state.owner = current_owner(doc, node);
            // Only the radio buttons of forms are in groups here (see `is_checked`).
            let is_radio = ty == ControlType::Input(InputType::Radio);
            if is_radio && state.checked && state.owner.is_some() {
                // One that moved to this form is the newest.
                state.checked_at = u64::from(moved(seeds, node, state.owner));
                radios.push(node);
            }
            forms.controls.insert(node, state);
        }
        forms.keep_last_checked(doc, &radios);
        forms
    }

    /// The radio button `node`, which is not in the window's document, with its group.
    pub(crate) fn of_group(doc: &Document, node: NodeId, seeds: &Seeds) -> Forms {
        let mut forms = Forms::default();
        for button in group(doc, node, current_owner(doc, node), &mut 0) {
            let mut state = detached_state(doc, button, RADIO, seeds, Rc::default());
            state.checked = is_checked(doc, seeds, button);
            forms.controls.insert(button, state);
        }
        forms
    }
}

/// A control that is not in the document, with the state that the DOM and
/// the writes of scripts (`seeds`, `files`) give it: for the constraint validation
/// API. It has no form owner.
pub(crate) fn detached_state(
    doc: &Document,
    node: NodeId,
    ty: ControlType,
    seeds: &Seeds,
    files: ChosenFiles,
) -> ControlState {
    let disabled = swb_style::is_actually_disabled(doc, node);
    let mut state = ControlState {
        disabled,
        files,
        ..default_state(doc, node, ty, &DisabledElements::default())
    };
    if let Some(e) = doc.element(node) {
        state.barred = is_barred(doc, node, e, ty, disabled);
        if ty.is_text()
            && let Some(value) = seeds.value(node)
        {
            state.edit.replace_text(&sanitize_value(e, ty, value));
        }
        if ty.is_checkable() {
            state.checked = seeds.checked(node).unwrap_or(state.checked);
        }
    }
    if ty == ControlType::Select {
        state.options = options_of_detached(doc, node, seeds);
    }
    state
}

/// The `name` of a control, if it is not empty.
fn control_name(doc: &Document, node: NodeId) -> Option<&str> {
    doc.element(node)?.attr("name").filter(|n| !n.is_empty())
}

fn is_radio(doc: &Document, node: NodeId) -> bool {
    doc.element(node).and_then(ControlType::of) == Some(RADIO)
}

/// The radio buttons with the name of `node` and the form owner `owner` in the tree of
/// `node`, in tree order, with `node`. Only `node` if it has no name. Adds the nodes that it
/// looks at to `visited`.
pub(crate) fn group(
    doc: &Document,
    node: NodeId,
    owner: Option<NodeId>,
    visited: &mut usize,
) -> Vec<NodeId> {
    let Some(own) = control_name(doc, node) else {
        return vec![node];
    };
    doc.descendants(doc.root(node))
        .inspect(|_| *visited += 1)
        .filter(|&n| {
            n == node
                || (control_name(doc, n) == Some(own)
                    && is_radio(doc, n)
                    && current_owner(doc, n) == owner)
        })
        .collect()
}

/// The checked radio buttons of the forms in a tree outside the document, by form owner and
/// name: made once for the reads between two changes of the DOM or the [`Seeds`].
#[derive(Debug)]
pub(super) struct Winners {
    generation: u64,
    root: NodeId,
    buttons: HashMap<(NodeId, String), NodeId>,
}

impl Winners {
    /// The button of each group that came last: one that moved to its form, or else the last
    /// one in the tree.
    fn of_tree(doc: &Document, seeds: &Seeds, root: NodeId) -> Winners {
        let mut buttons = HashMap::new();
        for node in doc.descendants(root) {
            if !is_radio(doc, node) || !own_checkedness(doc, seeds, node) {
                continue;
            }
            let (Some(name), Some(owner)) = (control_name(doc, node), current_owner(doc, node))
            else {
                continue;
            };
            let winner = buttons.entry((owner, name.to_owned())).or_insert(node);
            if moved(seeds, node, Some(owner)) >= moved(seeds, *winner, Some(owner)) {
                *winner = node;
            }
        }
        Winners {
            generation: doc.generation(),
            root,
            buttons,
        }
    }
}

/// The checkedness that the DOM and the writes of scripts give the `input` element `node`,
/// without its group.
fn own_checkedness(doc: &Document, seeds: &Seeds, node: NodeId) -> bool {
    let attribute = || doc.element(node).is_some_and(|e| e.has_attr("checked"));
    seeds.checked(node).unwrap_or_else(attribute)
}

/// True if a script checked the radio button `node` when it had another form owner than
/// `owner`, its owner now.
fn moved(seeds: &Seeds, node: NodeId, owner: Option<NodeId>) -> bool {
    seeds.checked(node) == Some(true) && seeds.checked_owner(node) != owner
}

/// The checkedness of the radio button `node`, which is not in the window's document. In a
/// form, the button of the group that came last is the checked one: one that moved to the
/// form, or else the last one in the tree.
pub(crate) fn is_checked(doc: &Document, seeds: &Seeds, node: NodeId) -> bool {
    if !own_checkedness(doc, seeds, node) {
        return false;
    }
    let (Some(owner), Some(name)) = (current_owner(doc, node), control_name(doc, node)) else {
        return true;
    };
    let root = doc.root(node);
    let mut winners = seeds.winners.borrow_mut();
    let known = winners
        .take()
        .filter(|w| w.generation == doc.generation() && w.root == root)
        .unwrap_or_else(|| Winners::of_tree(doc, seeds, root));
    let winner = known.buttons.get(&(owner, name.to_owned())).copied();
    *winners = Some(known);
    winner == Some(node)
}

/// True if no other button of the group of `node` came after it, if `node` is checked.
pub(crate) fn is_newest(
    doc: &Document,
    seeds: &Seeds,
    node: NodeId,
    owner: Option<NodeId>,
) -> bool {
    let checked = group(doc, node, owner, &mut 0)
        .into_iter()
        .filter(|&n| n == node || own_checkedness(doc, seeds, n));
    checked.max_by_key(|&n| moved(seeds, n, owner)) == Some(node)
}
