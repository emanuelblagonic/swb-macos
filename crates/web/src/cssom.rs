//! `element.style` (CSSOM §6.7 `CSSStyleDeclaration` and §7.1
//! `ElementCSSInlineStyle`, <https://drafts.csswg.org/cssom/>, ADR 0028
//! section 10) and the `CSS` namespace (`CSS.supports`, `CSS.escape`).
//!
//! The declaration block of an element is `swb_style::cssom::
//! StyleDeclarations`, built from the `style` attribute and kept in the
//! binding state with the attribute text and the DOM generation it was
//! built for: reads in a loop parse the attribute once, and a block is
//! parsed again only when the attribute text changed
//! (`setAttribute('style', ...)` is seen by the next read). A change by a
//! script (`setProperty`, `removeProperty`, `cssText`, a property write)
//! writes the block's serialization to the attribute, through the
//! attribute funnel (journaled like any attribute change, so the next
//! style flush sees it), and keeps the block.
//!
//! The camel-cased, webkit-cased and dashed property names
//! (`style.backgroundColor`, `style.webkitTransform`,
//! `style['background-color']`) are named properties of each object
//! (`[SwbPropertyNames]` in `idl/cssom.idl`), as in Chromium: a name exists
//! exactly when swb parses the property, so feature tests such as
//! `'transform' in el.style` see what swb supports.
//!
//! `CSSStyleRule.style` is a declaration of the same interface over the
//! rule's block (`swb_style::cssom::sheet`, M9 feature 6): a change makes
//! the block's declarations the rule's and marks the stylist dirty.
//!
//! `getComputedStyle(element, pseudoElt)` (CSSOM §9,
//! <https://drafts.csswg.org/cssom/#dom-window-getcomputedstyle>) returns a
//! new, live, read-only declaration of the same interface at each call (as
//! Chromium): each read asks the engine for the resolved value
//! ([`crate::EngineHost::resolved_value`]), which flushes the style, or the
//! layout for the values that layout resolves. Writes throw
//! `NoModificationAllowedError` with Chromium's messages. An element that
//! is not in the document has no values (empty strings, `length` 0), as in
//! Chromium.

use std::collections::HashMap;

use swb_dom::{Document, LocalName, NodeId, QualName, QuirksMode, ns};
use swb_js::{
    Attributes, Gc, GenericData, HostData, NativeCall, NativeReturn, Object, Runtime, Tracer,
    Value, VmError, VmResult,
};
use swb_style::PseudoKind;
use swb_style::cssom::resolved::PseudoElement;
use swb_style::cssom::sheet::RuleRef;
use swb_style::cssom::{self, StyleDeclarations, WriteBudget, resolved};

use crate::bindings::{self as b, Context, Cx, Platform};
use crate::dom::set_attribute;
use crate::generated as g;
use crate::state::{Slot, WebState, dom, dom_mut, same_object, state, state_mut};

/// The block of an element's `style` attribute, with what it was built
/// from.
pub(crate) struct StyleCache {
    /// The DOM generation when the attribute was last compared.
    generation: u64,
    /// The attribute text the block stands for (`None`: no attribute).
    source: Option<String>,
    /// The block.
    block: StyleDeclarations,
}

/// The blocks by element.
///
/// Nodes live as long as their document (ADR 0028 section 3), so the
/// blocks of elements that scripts styled and threw away would stay too.
/// When the map reaches its limit, the blocks of elements that are not
/// connected go; a later read builds such a block again from the
/// attribute. (Departure: the parse moves `!important` declarations to
/// the end, so `cssText` of such an element can change order.)
#[derive(Default)]
pub(crate) struct StyleBlocks {
    map: HashMap<NodeId, StyleCache>,
    /// The size at which the next new block drops the blocks of elements
    /// that are not connected (at least [`MIN_BLOCKS`]).
    limit: usize,
}

impl StyleBlocks {
    /// The element `node` left the arena; the block comes back from the
    /// attribute at the next read in its new document.
    pub(crate) fn forget(&mut self, node: NodeId) {
        self.map.remove(&node);
    }

    /// Drops the blocks of the nodes that left the arena.
    pub(crate) fn drop_gone(&mut self, dom: &Document) {
        self.map.retain(|node, _| dom.has(*node));
    }
}

/// The number of blocks kept before those of elements that are not
/// connected go.
const MIN_BLOCKS: usize = 4096;

/// Drops the blocks of elements that are not connected, and sets the next
/// limit to twice the blocks that stay, so the drops cost O(1) per block.
fn drop_detached_blocks(rt: &mut Runtime) -> b::Result<()> {
    let mut map = std::mem::take(&mut state_mut(rt)?.doc.style_blocks.map);
    let doc = dom(rt)?;
    map.retain(|&node, _| doc.is_connected(node));
    let blocks = &mut state_mut(rt)?.doc.style_blocks;
    blocks.limit = map.len().saturating_mul(2).max(MIN_BLOCKS);
    blocks.map = map;
    Ok(())
}

/// What a `CSSStyleDeclaration` stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// The `style` attribute of the element.
    Inline,
    /// The computed style of the element or of its pseudo-element
    /// (`getComputedStyle`).
    Computed(Option<PseudoElement>),
    /// The computed style of a pseudo-element that does not exist: no
    /// values (Chromium's answer for `::foo`).
    Empty,
    /// The declarations of a style rule (`CSSStyleRule.style`; the rule's
    /// wrapper is in [`StyleData::rule`]).
    Rule,
}

impl Target {
    /// True for a declaration block that scripts read and change (the
    /// `style` attribute or a rule), false for a computed style.
    fn is_block(self) -> bool {
        matches!(self, Target::Inline | Target::Rule)
    }
}

/// The data of a `CSSStyleDeclaration`: its element and what it shows, or
/// the wrapper of its style rule.
struct StyleData {
    /// The key of the document of the element.
    document: u32,
    element: NodeId,
    target: Target,
    rule: Option<Gc<Object>>,
}

impl GenericData for StyleData {
    fn host_word(&self) -> Option<u64> {
        (self.target != Target::Rule).then(|| b::word_of(self.document, self.element))
    }

    fn set_host_word(&mut self, word: u64) {
        if let Some((document, element)) = b::word_parts(word) {
            self.document = document;
            self.element = element;
        }
    }

    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(rule) = self.rule {
            tracer.object(rule);
        }
    }

    fn heap_size(&self) -> usize {
        0
    }
}

/// `style` of an HTML or SVG element: its one `CSSStyleDeclaration`.
pub(crate) fn style(cx: &mut Cx<'_>, element: NodeId) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    Ok(same_object(cx.rt, element, Slot::Style, |rt| {
        let document = crate::state::document_key(rt)?;
        let data = rt.alloc_host_data(StyleData {
            document,
            element,
            target: Target::Inline,
            rule: None,
        })?;
        rt.new_host_object(realm, g::CSS_STYLE_DECLARATION, data)
    })?)
}

/// A new `CSSStyleDeclaration` of the declarations of the style rule whose
/// wrapper is `rule` (`CSSStyleRule.style`; the rule keeps it).
pub(crate) fn rule_style(cx: &mut Cx<'_>, rule: Gc<Object>) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(StyleData {
        document: 0,
        element: NodeId::DOCUMENT,
        target: Target::Rule,
        rule: Some(rule),
    })?;
    Ok(cx
        .rt
        .new_host_object(realm, g::CSS_STYLE_DECLARATION, data)?)
}

/// `getComputedStyle(elt, pseudoElt)`: a new declaration of the computed
/// style of `element` or of the pseudo-element that `pseudo` names.
pub(crate) fn computed_style(
    cx: &mut Cx<'_>,
    realm: u32,
    element: NodeId,
    pseudo: Option<&str>,
) -> b::Result<Gc<Object>> {
    let target = pseudo.map_or(Target::Computed(None), pseudo_target);
    let document = crate::state::document_key(cx.rt)?;
    let data = cx.rt.alloc_host_data(StyleData {
        document,
        element,
        target,
        rule: None,
    })?;
    Ok(cx
        .rt
        .new_host_object(realm, g::CSS_STYLE_DECLARATION, data)?)
}

/// The `pseudoElement` of a `KeyframeEffect` as it reads back, with the
/// pseudo-element if swb styles it; `None` for a text that is not a
/// pseudo-element selector.
pub(crate) fn effect_pseudo(text: &str) -> Option<(String, Option<PseudoKind>)> {
    if !text.starts_with(':') {
        return None;
    }
    let Target::Computed(Some(pseudo)) = pseudo_target(text) else {
        return None;
    };
    let name = text.trim_start_matches(':').to_ascii_lowercase();
    Some((format!("::{name}"), pseudo.kind()))
}

/// What `getComputedStyle` shows for the `pseudoElt` argument, as Chromium
/// reads it (measured): the empty string and a text without a leading colon
/// mean the element (except `before` and `after`, which Chromium takes as
/// the pseudo-elements); `::name` (any case) and the legacy `:before`,
/// `:after`, `:first-line` and `:first-letter` name a pseudo-element; an
/// unknown or malformed one gives an empty declaration. Of the
/// pseudo-elements, swb styles `::before`, `::after`, `::marker` and
/// `::placeholder`; the others that Chromium knows inherit from the
/// element (departure: their rules do not apply).
fn pseudo_target(text: &str) -> Target {
    let lower = text.to_ascii_lowercase();
    let name = if let Some(name) = lower.strip_prefix("::") {
        name
    } else if let Some(name) = lower.strip_prefix(':') {
        match name {
            "before" | "after" | "first-line" | "first-letter" => name,
            _ => return Target::Empty,
        }
    } else {
        match lower.as_str() {
            "before" | "after" => lower.as_str(),
            _ => return Target::Computed(None),
        }
    };
    match name {
        "before" => styled(PseudoKind::Before),
        "after" => styled(PseudoKind::After),
        "marker" => styled(PseudoKind::Marker),
        "placeholder" => styled(PseudoKind::Placeholder),
        "backdrop" => styled(PseudoKind::Backdrop),
        "file-selector-button" if swb_style::FIELD_PARTS => styled(PseudoKind::FileButton),
        "first-line"
        | "first-letter"
        | "selection"
        | "file-selector-button"
        | "grammar-error"
        | "spelling-error"
        | "target-text"
        | "details-content"
        | "search-text"
        | "checkmark"
        | "picker-icon"
        | "scroll-marker"
        | "scroll-marker-group"
        | "column" => Target::Computed(Some(PseudoElement::Unstyled)),
        _ if name.starts_with("-webkit-") && !name.contains(['(', ')', ':', ' ']) => {
            Target::Computed(Some(PseudoElement::Unstyled))
        }
        _ if is_functional_pseudo(name) => Target::Computed(Some(PseudoElement::Unstyled)),
        _ => Target::Empty,
    }
}

fn styled(kind: PseudoKind) -> Target {
    Target::Computed(Some(PseudoElement::Styled(kind)))
}

/// `part(x)`, `slotted(x)`, `highlight(x)`, `picker(x)` and the
/// `view-transition-*(x)` pseudo-elements, with one argument.
fn is_functional_pseudo(name: &str) -> bool {
    let Some((function, rest)) = name.split_once('(') else {
        return false;
    };
    let Some(argument) = rest.strip_suffix(')') else {
        return false;
    };
    matches!(
        function,
        "part"
            | "slotted"
            | "highlight"
            | "picker"
            | "view-transition-group"
            | "view-transition-image-pair"
            | "view-transition-old"
            | "view-transition-new"
    ) && !argument.trim().is_empty()
        && !argument.contains(['(', ')'])
}

fn data_of(rt: &Runtime, this: Platform) -> b::Result<(NodeId, Target)> {
    match this.data {
        HostData::Generic(handle) => {
            let data = rt
                .heap()
                .generic::<StyleData>(handle)
                .map_err(VmError::from)?;
            Ok((data.element, data.target))
        }
        HostData::Word(_) => Err(VmError::type_error("Illegal invocation").into()),
    }
}

/// The wrapper of the style rule of a rule's declaration block.
fn rule_object_of(rt: &Runtime, this: Platform) -> b::Result<Option<Gc<Object>>> {
    match this.data {
        HostData::Generic(handle) => Ok(rt
            .heap()
            .generic::<StyleData>(handle)
            .map_err(VmError::from)?
            .rule),
        HostData::Word(_) => Err(VmError::type_error("Illegal invocation").into()),
    }
}

/// The error of a write to a computed style declaration (Chromium's
/// message; `property` is `None` for `cssText`).
fn read_only(property: Option<&str>) -> b::Exception {
    let message = match property {
        Some(p) => {
            format!("These styles are computed, and therefore the '{p}' property is read-only.")
        }
        None => "These styles are computed, and therefore read-only.".to_owned(),
    };
    b::Exception::dom("NoModificationAllowedError", message)
}

/// Fails with [`read_only`] if `this` is a computed style declaration.
fn writable(rt: &Runtime, this: Platform, property: Option<&str>) -> b::Result<()> {
    match data_of(rt, this)?.1 {
        Target::Inline | Target::Rule => Ok(()),
        Target::Computed(_) | Target::Empty => Err(read_only(property)),
    }
}

/// The value of `property` of a computed style declaration.
fn resolved_value(
    rt: &mut Runtime,
    element: NodeId,
    target: Target,
    property: &str,
) -> b::Result<String> {
    let value = match target {
        Target::Computed(pseudo) => {
            crate::state::engine_laid_out(rt)?.resolved_value(element, pseudo, property)
        }
        Target::Inline | Target::Empty | Target::Rule => return Ok(String::new()),
    };
    // A flush can take long; the countdown of the time limit does not see
    // it (a loop of style writes and layout reads would run far past the
    // deadline).
    rt.check_time()?;
    Ok(value)
}

/// The custom properties of a computed style declaration, which it lists
/// after swb's longhands; `None` for an element without a style (it lists
/// nothing).
fn custom_names(
    rt: &mut Runtime,
    element: NodeId,
    target: Target,
) -> b::Result<Option<Vec<String>>> {
    let Target::Computed(pseudo) = target else {
        return Ok(None);
    };
    Ok(crate::state::engine_laid_out(rt)?
        .computed_style(element, pseudo)
        .map(|style| resolved::custom_property_names(&style)))
}

/// Runs `f` on the block of `element`, built or brought up to date from
/// the attribute.
fn with_block<R>(
    rt: &mut Runtime,
    element: NodeId,
    f: impl FnOnce(&mut StyleDeclarations) -> R,
) -> b::Result<R> {
    let doc = dom(rt)?;
    let generation = doc.generation();
    let quirks = doc.quirks_mode == QuirksMode::Quirks;
    let current = doc.element(element).and_then(|e| e.attr("style"));
    let blocks = &state(rt)?.doc.style_blocks;
    let cached = blocks.map.get(&element);
    let fresh =
        cached.is_some_and(|c| c.generation == generation || c.source.as_deref() == current);
    let full = cached.is_none() && blocks.map.len() >= blocks.limit.max(MIN_BLOCKS);
    let rebuilt = (!fresh).then(|| StyleCache {
        generation,
        source: current.map(str::to_owned),
        block: StyleDeclarations::parse(current.unwrap_or(""), quirks),
    });
    if full {
        drop_detached_blocks(rt)?;
    }
    let blocks = &mut state_mut(rt)?.doc.style_blocks.map;
    let cache = match rebuilt {
        Some(cache) => {
            blocks.insert(element, cache);
            blocks.get_mut(&element)
        }
        None => blocks.get_mut(&element),
    }
    .ok_or(VmError::type_error("the style block is missing"))?;
    cache.generation = generation;
    Ok(f(&mut cache.block))
}

/// Writes the block of `element` to its `style` attribute (CSSOM "update
/// style attribute for") and keeps the block as the attribute's.
fn write_attribute(rt: &mut Runtime, element: NodeId) -> b::Result<()> {
    let text = state(rt)?
        .doc
        .style_blocks
        .map
        .get(&element)
        .map(|c| c.block.css_text())
        .unwrap_or_default();
    let name = QualName::new(None, ns!(), LocalName::from("style"));
    // The write is no change of the tree for the iterators of XPath results
    // (measured in Chromium).
    dom_mut(rt)?.quiet_tree_versions(true);
    let written = set_attribute(rt, element, &name, &text);
    dom_mut(rt)?.quiet_tree_versions(false);
    written?;
    let generation = dom(rt)?.generation();
    if let Some(cache) = state_mut(rt)?.doc.style_blocks.map.get_mut(&element) {
        cache.generation = generation;
        cache.source = Some(text);
    }
    Ok(())
}

/// Sets the properties `values` (name, value) in the `style` attribute of
/// `element` (`Animation.commitStyles()`).
pub(crate) fn set_inline_properties(
    rt: &mut Runtime,
    element: NodeId,
    values: &[(String, String)],
) -> b::Result<()> {
    let changed = with_block(rt, element, |block| {
        let mut changed = false;
        for (property, value) in values {
            changed |= block.set_property(property, value, "");
        }
        changed
    })?;
    if changed {
        write_attribute(rt, element)?;
    }
    Ok(())
}

/// The block of the declarations of the style rule that `this` stands for,
/// with the rule.
fn rule_of_declarations(cx: &mut Cx<'_>, this: Platform) -> b::Result<RuleRef> {
    let object = rule_object_of(cx.rt, this)?.ok_or(VmError::type_error(
        "the rule of the declarations is missing",
    ))?;
    crate::cssom_sheets::rule_of_object(cx.rt, object)
}

/// Runs `f` on the block of `this` (the `style` attribute's or a style
/// rule's); `f` returns its result and whether it changed the block. A
/// change writes the attribute, or makes the rule's declarations those of
/// the block (the stylist is dirty then) and the rule's charge that of the
/// block. The block of a rule gets a budget for the growth of its entries
/// (ADR 0028 section 16): a write that exceeds it changes nothing.
fn block_op<R>(
    cx: &mut Cx<'_>,
    this: Platform,
    f: impl FnOnce(&mut StyleDeclarations, &WriteBudget) -> (R, bool),
) -> b::Result<R> {
    let (element, target) = data_of(cx.rt, this)?;
    if target == Target::Rule {
        let rule = rule_of_declarations(cx, this)?;
        let quirks = cssom::sheet::rule_quirks(&rule);
        let mut guard = rule.borrow_mut();
        let budget = guard.write_budget(quirks);
        let (result, changed) = match guard.styled() {
            Some(style) => f(style.declarations_block(quirks), &budget),
            None => f(&mut StyleDeclarations::default(), &budget),
        };
        if changed {
            guard.declarations_written();
        }
        drop(guard);
        if changed {
            crate::cssom_sheets::rule_changed(cx.rt, &rule)?;
        }
        return Ok(result);
    }
    let (result, changed) = with_block(cx.rt, element, |b| f(b, &WriteBudget::unlimited()))?;
    if changed {
        write_attribute(cx.rt, element)?;
    }
    Ok(result)
}

/// Changes the block of `this` with `f` (which returns whether it changed)
/// and writes the attribute if it did.
fn change(
    cx: &mut Cx<'_>,
    this: Platform,
    f: impl FnOnce(&mut StyleDeclarations, &WriteBudget) -> bool,
) -> b::Result<()> {
    block_op(cx, this, |b, budget| ((), f(b, budget)))
}

/// Reads from the block of `this`.
fn read<R>(
    cx: &mut Cx<'_>,
    this: Platform,
    f: impl FnOnce(&mut StyleDeclarations) -> R,
) -> b::Result<R> {
    block_op(cx, this, |b, _| (f(b), false))
}

/// The value of `property` of `this`: from the block of the `style`
/// attribute or of a rule, or the resolved value of a computed style.
fn property_value(cx: &mut Cx<'_>, this: Platform, property: &str) -> b::Result<String> {
    match data_of(cx.rt, this)? {
        (_, target) if target.is_block() => read(cx, this, |b| b.property_value(property)),
        (element, target) => resolved_value(cx.rt, element, target, property),
    }
}

/// The property that the attribute `name` of a declaration stands for. A
/// computed style has more of them than a block: the properties that swb does
/// not support, with their initial values.
fn named_property(cx: &mut Cx<'_>, this: Platform, name: &str) -> b::Result<Option<String>> {
    Ok(if data_of(cx.rt, this)?.1.is_block() {
        cssom::property_of_attribute(name)
    } else {
        cssom::computed_property_of_attribute(name)
    })
}

/// The number of properties of a computed style declaration and its
/// property at `index`, for `length` and `item()`: swb's longhands, then
/// the custom properties of the element. `None` for the `style` attribute
/// (its block answers).
fn listed(cx: &mut Cx<'_>, this: Platform, index: usize) -> b::Result<Option<(usize, String)>> {
    let (element, target) = data_of(cx.rt, this)?;
    if target.is_block() {
        return Ok(None);
    }
    let Some(custom) = custom_names(cx.rt, element, target)? else {
        return Ok(Some((0, String::new())));
    };
    let names = resolved::property_names();
    let item = match names.get(index) {
        Some(&name) => name.to_owned(),
        None => custom.get(index - names.len()).cloned().unwrap_or_default(),
    };
    Ok(Some((names.len() + custom.len(), item)))
}

impl g::css_style_declaration::CSSStyleDeclarationImpl for WebState {
    /// The empty string for a computed style (Chromium).
    fn css_text(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        if !data_of(cx.rt, this)?.1.is_block() {
            return Ok(String::new());
        }
        read(cx, this, |b| b.css_text())
    }

    /// The `cssText` setter always writes the attribute (also `""`).
    fn set_css_text(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        writable(cx.rt, this, None)?;
        if data_of(cx.rt, this)?.1 == Target::Rule {
            // The declarations of a rule count against the style data that
            // scripts may make (ADR 0028 section 16): a text that does not
            // fit changes nothing.
            let rule = rule_of_declarations(cx, this)?;
            let quirks = cssom::sheet::rule_quirks(&rule);
            if cssom::sheet::set_declarations_text(&rule, &value, quirks) {
                crate::cssom_sheets::rule_changed(cx.rt, &rule)?;
            }
            return Ok(());
        }
        change(cx, this, |b, _| {
            b.set_css_text(&value);
            true
        })
    }

    fn length(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        if let Some((count, _)) = listed(cx, this, 0)? {
            return Ok(u32::try_from(count).unwrap_or(u32::MAX));
        }
        read(cx, this, |b| u32::try_from(b.len()).unwrap_or(u32::MAX))
    }

    /// The style rule of a rule's declarations; null for those of a `style`
    /// attribute and of a computed style.
    fn parent_rule(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        rule_object_of(cx.rt, this)
    }

    fn css_float(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        property_value(cx, this, "float")
    }

    fn set_css_float(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        writable(cx.rt, this, Some("float"))?;
        change(cx, this, |b, budget| {
            b.set_property_within("float", &value, "", budget)
        })
    }

    fn item(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<String> {
        if let Some((_, item)) = listed(cx, this, index as usize)? {
            return Ok(item);
        }
        read(cx, this, |b| b.item(index as usize).unwrap_or_default())
    }

    fn get_property_value(cx: &mut Cx<'_>, this: Platform, property: String) -> b::Result<String> {
        property_value(cx, this, &property)
    }

    /// Always empty for a computed style.
    fn get_property_priority(
        cx: &mut Cx<'_>,
        this: Platform,
        property: String,
    ) -> b::Result<String> {
        if !data_of(cx.rt, this)?.1.is_block() {
            return Ok(String::new());
        }
        read(cx, this, |b| b.property_priority(&property).to_owned())
    }

    fn set_property(
        cx: &mut Cx<'_>,
        this: Platform,
        property: String,
        value: String,
        priority: String,
    ) -> b::Result<()> {
        writable(cx.rt, this, Some(&property))?;
        change(cx, this, |b, budget| {
            b.set_property_within(&property, &value, &priority, budget)
        })
    }

    fn remove_property(cx: &mut Cx<'_>, this: Platform, property: String) -> b::Result<String> {
        writable(cx.rt, this, Some(&property))?;
        block_op(cx, this, |b, _| b.remove_property(&property))
    }

    fn index_count(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Self::length(cx, this)
    }

    /// The camel-cased and webkit-cased names of the supported properties
    /// (Chromium lists these; the dashed names are not listed).
    fn supported_names(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Vec<String>> {
        Ok(cssom::attribute_names().to_vec())
    }

    fn is_supported_name(cx: &mut Cx<'_>, this: Platform, name: &str) -> b::Result<bool> {
        Ok(named_property(cx, this, name)?.is_some())
    }

    fn named_getter(cx: &mut Cx<'_>, this: Platform, name: String) -> b::Result<String> {
        let property = named_property(cx, this, &name)?.unwrap_or_default();
        property_value(cx, this, &property)
    }

    /// A property write is `setProperty(name, value)` without a priority;
    /// a computed style throws.
    fn named_setter(cx: &mut Cx<'_>, this: Platform, name: String, value: String) -> b::Result<()> {
        let Some(property) = named_property(cx, this, &name)? else {
            return Ok(());
        };
        writable(cx.rt, this, Some(&property))?;
        change(cx, this, |b, budget| {
            b.set_property_within(&property, &value, "", budget)
        })
    }
}

// ----- The CSS namespace -----

/// Defines the `CSS` namespace object on the global object of `realm`
/// (CSS Conditional 3 §8.1, CSSOM §2.1): an ordinary object whose
/// `@@toStringTag` is `"CSS"`, with `supports` and `escape` (Web IDL §3.13
/// "Namespaces"; written by hand, the generator has no namespaces). The
/// property of the global object is writable, configurable and not
/// enumerable, as an interface object (measured in Chromium).
pub(crate) fn install_css_namespace(rt: &mut Runtime, realm: u32) -> VmResult<()> {
    let scope = rt.heap_mut().open_scope();
    let result = (|| {
        let object = rt.new_plain_object(realm)?;
        rt.heap_mut().record(object);
        rt.define_method(realm, object, "escape", 1, css_escape, Attributes::MEMBER)?;
        rt.define_method(
            realm,
            object,
            "supports",
            1,
            css_supports,
            Attributes::MEMBER,
        )?;
        let tag = rt.string_value("CSS")?;
        let key = rt.to_string_tag_key();
        rt.define_value_with_key(
            object,
            key,
            tag,
            Attributes {
                writable: false,
                enumerable: false,
                configurable: true,
            },
        )?;
        let global = rt.global(realm)?;
        rt.define_value(global, "CSS", Value::Object(object), Attributes::HIDDEN)
    })();
    rt.heap_mut().close_scope(scope).map_err(VmError::from)?;
    result
}

/// The string argument `index` of a call.
fn string_argument(rt: &mut Runtime, call: &NativeCall, index: usize) -> b::Result<String> {
    let value = rt.arg(call, index);
    b::convert::dom_string(rt, value).map_err(|e| e.argument(index + 1))
}

/// `CSS.supports(property, value)` and `CSS.supports(conditionText)`.
fn css_supports(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let context = Context::Operation("CSS", "supports");
    b::glue::run(rt, call, context, g::DOM_EXCEPTION, |rt| {
        let supported = match call.argc() {
            0 => return Err(b::exception::not_enough_arguments(1, 0)),
            1 => cssom::supports_condition(&string_argument(rt, call, 0)?),
            _ => {
                let property = string_argument(rt, call, 0)?;
                let value = string_argument(rt, call, 1)?;
                cssom::supports_property(&property, &value)
            }
        };
        Ok(Value::Bool(supported))
    })
}

/// `CSS.escape(ident)`: the identifier serialized (CSSOM §2.1).
fn css_escape(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let context = Context::Operation("CSS", "escape");
    b::glue::run(rt, call, context, g::DOM_EXCEPTION, |rt| {
        if call.argc() == 0 {
            return Err(b::exception::not_enough_arguments(1, 0));
        }
        let ident = string_argument(rt, call, 0)?;
        Ok(b::to_js::string(rt, &cssom::escape_identifier(&ident))?)
    })
}
