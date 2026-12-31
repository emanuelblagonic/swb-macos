//! `@scope` (ADR 0201): the elements that scoped rules match and which of them wins.
//! The table has the values of Chromium 159. The random test compares the matched
//! rules with the definition of CSS Cascade 6, written down without the shortcuts of
//! [`crate::at_scope`].

use std::fmt::Write;
use std::time::Duration;

use swb_css::{MatchingContext, MediaEnvironment, QuirksMode, SelectorList, matches_with_scope};
use swb_dom::{Document, ShadowRootInit, ShadowRootMode, SlotAssignment, local_name, parse_html};

use super::random_tests::{Numbers, tree};
use super::targeted::{RestyleInputs, restyle_targeted};
use super::test_util::{base, restyled, within};
use super::*;
use crate::cssom::sheet::{StyleMemory, StyleSheet};
use crate::element::StateSet;
use crate::values::ZIndex;
use crate::{DomChanges, ImplicitScope};

/// The document of the table.
const HTML: &str = "<!DOCTYPE html><div class=a id=a1><p id=p1></p><div class='a b' id=a2>\
    <p id=p2></p><div class=e id=e1><p id=p3></p><div class=a id=a3><p id=p4></p></div>\
    </div></div></div><p id=p5></p>";

/// A sheet, and the `z-index` of the elements where it is not `auto`.
const MEASURED: &[(&str, &str)] = &[
    (
        "@scope (.b) to (#a1 .e){*{z-index:1}}",
        "p2=1 e1=1 p3=1 a3=1 p4=1",
    ),
    (
        "@scope (.b) to (#a2 .e){*{z-index:1}}",
        "p2=1 e1=1 p3=1 a3=1 p4=1",
    ),
    ("@scope (.b) to (#a1 :scope .e){*{z-index:1}}", "p2=1"),
    ("@scope (.b) to (#a1 & .e){*{z-index:1}}", "p2=1"),
    (
        "@scope (.b) to (.b .e){*{z-index:1}}",
        "p2=1 e1=1 p3=1 a3=1 p4=1",
    ),
    ("@scope (.a) to (:scope, .e){&{z-index:1}}", ""),
    ("@scope (.a) to (:is(.e,:scope)){&{z-index:1}}", ""),
    ("@scope (.b) to (:has(#a3)){*{z-index:1}}", "p2=1"),
    (
        "@scope (.b) to (+ p){*{z-index:1}}",
        "p2=1 e1=1 p3=1 a3=1 p4=1",
    ),
    (".a{@scope (.e){&>p{z-index:1}}}", "p3=1"),
    (".b{@scope (.e) to (& > .a){*{z-index:1}}}", "p3=1"),
    (
        ".b{@scope (.e) to (& > .e > .a){*{z-index:1}}}",
        "p3=1 a3=1 p4=1",
    ),
    (".a{@scope (.e){&{z-index:1}}}", "e1=1"),
    (".b{z-index:1;@scope (:scope .e){p{z-index:2}}}", "a2=1"),
    (".b{@scope (:scope){p{z-index:2}}}", ""),
    (".b{@scope (.e, :is(&)){p{z-index:2}}}", "p2=2 p3=2 p4=2"),
    (".b{@scope (.e){.a{z-index:2;&{z-index:3}}}}", "a3=3"),
    (".b{@media all{@scope (.e){.a{z-index:2}}}}", "a3=2"),
    (".b{@scope (.e){@media all{z-index:2}}}", ""),
    (
        ".b{@scope (.e){@media all{p{z-index:1} z-index:2}}}",
        "p3=1 p4=1",
    ),
    ("@scope (.b){@media all{z-index:4}}", ""),
    ("@scope (.b){@layer x{z-index:4}}", ""),
    ("@scope (.b){@supports (z-index:1){z-index:4}}", ""),
    ("@scope (.b){@container (width>0px){z-index:4}}", ""),
    ("@scope (.b){@media all{&{z-index:4}}}", "a2=4"),
    ("@scope (.b){@media all{>p{z-index:4}}}", "p2=4"),
    ("@scope (.b){@scope (.e){z-index:4}}", "e1=4"),
    ("@scope (.b){@layer a,b; p{z-index:4}}", "p2=4 p3=4 p4=4"),
    ("@media all{@scope (.b){z-index:4}}", "a2=4"),
    ("@scope (.b){p::before{content:\"\";z-index:7}}", ""),
    ("@scope (.b){:scope::before{content:\"\";z-index:7}}", ""),
    ("@scope (.b){::before{content:\"\";z-index:7}}", ""),
    ("@scope (.b){&::before{content:\"\";z-index:7}}", ""),
    (
        "@scope (.a){:scope p{z-index:1}} .a p{z-index:2}",
        "p1=1 p2=1 p3=1 p4=1",
    ),
    (
        "@scope (.a){& p{z-index:1}} .a p{z-index:2}",
        "p1=2 p2=2 p3=2 p4=2",
    ),
    (
        "@scope (.a){& p{z-index:1}} p{z-index:2}",
        "p1=1 p2=1 p3=1 p4=1 p5=2",
    ),
    (
        "@scope (.a){.b{z-index:1;&{z-index:1}}} .b{z-index:2} ",
        "a2=1",
    ),
    (
        ".b{@scope (.e){p{z-index:1}}} html p{z-index:2} ",
        "p1=2 p2=2 p3=2 p4=2 p5=2",
    ),
    (
        ".b{@scope (.e){& p{z-index:1}}} html p{z-index:2} ",
        "p1=2 p2=2 p3=2 p4=2 p5=2",
    ),
    (
        "@scope (#a1){.b{p{z-index:1}}} html .b p{z-index:2} ",
        "p2=2 p3=2 p4=2",
    ),
    ("@scope (:host){p{z-index:1}}", ""),
    ("@scope (.a) to (.e) and (.f){p{z-index:1}}", ""),
    ("@scope ((.a)){p{z-index:1}}", ""),
    ("@scope (:is(.b,.zz:foo)){p{z-index:1}}", "p2=1 p3=1 p4=1"),
    (
        "@scope (.a){p, .b, :scope{z-index:1}} ",
        "a1=1 p1=1 a2=1 p2=1 p3=1 a3=1 p4=1",
    ),
    (
        "@scope (.a){p{z-index:1}} @scope (.a){p{z-index:2}}",
        "p1=2 p2=2 p3=2 p4=2",
    ),
    (
        "@scope (.b){p{z-index:1}} @scope (.b){:scope p{z-index:2}} @scope (.b){p{z-index:3}}",
        "p2=2 p3=2 p4=2",
    ),
    (
        "@scope (.b){p{z-index:1}} @scope (.b){:where(:scope) p{z-index:2}}",
        "p2=2 p3=2 p4=2",
    ),
    (
        "@scope (.a){:scope p{z-index:1}} @scope (.b){p{z-index:2}}",
        "p1=1 p2=1 p3=1 p4=1",
    ),
    ("@scope (#p1){:scope + div{z-index:1}}", ""),
    ("@scope (#p2, .a){:scope > p + div{z-index:1}}", "a2=1 e1=1"),
    ("@scope (.b){#p1 + :scope{z-index:1}}", "a2=1"),
    (
        "@scope (.a){@scope (.a){@scope (.a){:scope{z-index:1}}}}",
        "a3=1",
    ),
    (
        "@scope (.a){@scope (.e){@scope (.a){:scope{z-index:1}}}}",
        "a3=1",
    ),
    (
        "@scope (.a) to (.e){@scope (.a){:scope{z-index:1}}}",
        "a2=1",
    ),
    ("@scope (.b) to (.e){@scope (.a){:scope{z-index:1}}}", ""),
    ("@scope (.a) to (.e){@scope (.b){p{z-index:1}}}", "p2=1"),
    ("@scope (> .e){p{z-index:1}}", ""),
    ("@scope (&){p{z-index:1}}", "p1=1 p2=1 p3=1 p4=1 p5=1"),
    ("@scope (& .b){p{z-index:1}}", "p2=1 p3=1 p4=1"),
    ("@scope (:scope .b){p{z-index:1}}", "p2=1 p3=1 p4=1"),
    ("@scope (+ .b){p{z-index:1}}", ""),
    ("@media all{@scope (> .e){p{z-index:1}}}", ""),
    (
        "@scope (.a){@scope (.b){@scope (.e) to (:scope p){:scope,p{z-index:1}}}}",
        "e1=1",
    ),
    (
        "@scope (.a){:scope, .b, p{z-index:1} } @scope (.a){.b{z-index:2}} .b.b{z-index:3}",
        "a1=1 p1=1 a2=3 p2=1 p3=1 a3=1 p4=1",
    ),
    ("@scope (.a){:has(> #p2){z-index:1}}", "a2=1"),
    ("@scope (.a){.b:has(> #p2){z-index:1}}", "a2=1"),
    ("@scope (.a){:scope:not(.b){z-index:1}}", "a1=1 a3=1"),
    ("@scope (.b){:is(#a1 p){z-index:1}}", "p2=1 p3=1 p4=1"),
    (
        "@scope (.b){:is(#a1 :scope p){z-index:1}}",
        "p2=1 p3=1 p4=1",
    ),
    ("@scope (.b){:is(#a1 & p){z-index:1}}", "p2=1 p3=1 p4=1"),
    ("@scope (.b){p:not(.b p){z-index:1}}", ""),
    (
        "@scope (.a) to (.b, .e){:scope{z-index:1} p{z-index:2}}",
        "a1=1 p1=2 a2=1 p2=2 a3=1 p4=2",
    ),
    ("@scope (.b){html :scope p{z-index:1}}", "p2=1 p3=1 p4=1"),
    (
        "@scope (.a){@media all{:scope{z-index:1}} @layer q{:scope{z-index:2}}}",
        "a1=1 a2=1 a3=1",
    ),
    ("@scope (.a) {& > & {z-index:1} & .b{z-index:2}}", "a2=2"),
    ("@scope (.a){.b{@media all{z-index:3}}}", "a2=3"),
    ("@scope (.a){.b{@scope (.e){p{z-index:3}}}}", "p3=3 p4=3"),
    ("@scope (.a){.b{@scope (& .e){p{z-index:3}}}}", "p3=3 p4=3"),
    ("@scope (.a){.b{@scope (:scope .e){p{z-index:3}}}}", ""),
    ("@scope (.a){.b{@scope (:scope){p{z-index:3}}}}", ""),
    (
        "@scope (#a1){.b{@scope (.e){p{z-index:3} &{z-index:4} :scope{z-index:5}}}}",
        "e1=5 p3=3 p4=3",
    ),
    (".a{@scope (.e){p{&{z-index:3}}}}", "p3=3 p4=3"),
    (
        "@scope (.a) to (> p){*{z-index:1}}",
        "a2=1 p2=1 e1=1 p3=1 a3=1 p4=1",
    ),
    ("@scope (.a) to (:scope){:scope{z-index:1}}", ""),
    (
        "@scope (.a) to (.zz){:nth-child(2){z-index:1}}",
        "a2=1 e1=1 a3=1",
    ),
    ("@scope (.a,){p{z-index:1}}", ""),
    ("@scope (,.a){p{z-index:1}}", ""),
    ("@scope (.a > ){p{z-index:1}}", ""),
    ("@scope (.a){p,%{z-index:1}}", ""),
    (
        "@scope (.a){> p, > div{z-index:1}}",
        "p1=1 a2=1 p2=1 e1=1 p4=1",
    ),
    ("@scope (.a){> > p{z-index:1}}", ""),
    ("@scope (.a){> {z-index:1}}", ""),
    ("@scope (.a){color:red;> p{z-index:1}}", "p1=1 p2=1 p4=1"),
    (
        "@scope (.a){--x:1;--y:{a:b};p{z-index:1}}",
        "p1=1 p2=1 p3=1 p4=1",
    ),
    (
        "@scope (.a){a:hover{z-index:1} p:x{z-index:2} p{z-index:3}}",
        "p1=3 p2=3 p3=3 p4=3",
    ),
    (
        "@scope (.a) to (.e){@scope (.zz){p{z-index:1}} p{z-index:2}}",
        "p1=2 p2=2 p4=2",
    ),
    ("@scope (.a:hover, .b){p{z-index:1}}", "p2=1 p3=1 p4=1"),
    ("@scope (:is(.a)){p{z-index:1}}", "p1=1 p2=1 p3=1 p4=1"),
    ("@scope (::slotted(p)){p{z-index:1}}", ""),
    ("@scope (.a){& p, p &{z-index:1}}", "p1=1 p2=1 p3=1 p4=1"),
    ("@scope (.a){.a &{z-index:1}}", "a2=1 a3=1"),
    ("@scope (.b){& + *, & ~ *{z-index:1}}", ""),
];

fn sheet(css: &str) -> crate::cssom::sheet::SheetRef {
    StyleSheet::parse_in(css, false, &StyleMemory::default(), false)
}

/// The styles of `doc` with the sheet `css`, whose implicit scoping root is `implicit`.
fn styles(doc: &Document, css: &str, implicit: ImplicitScope) -> StyleMap {
    let mut stylist = Stylist::new(doc.quirks_mode);
    stylist.add_cssom_sheet(&sheet(css).borrow(), &base(), implicit);
    let env = MediaEnvironment::default();
    compute_styles(doc, &stylist, &env, &ElementStates::default(), &base())
}

/// The `z-index` of the elements with an id where it is not `auto`.
fn indexes(doc: &Document, map: &StyleMap) -> String {
    let mut out = Vec::new();
    let mut roots = vec![NodeId::DOCUMENT];
    while let Some(root) = roots.pop() {
        for node in doc.descendants(root) {
            roots.extend(doc.shadow_root(node));
            let id = doc.element(node).and_then(ElementData::id);
            let style = map.get(node).filter(|_| id.is_some());
            if let Some(ZIndex::Integer(z)) = style.map(|style| style.z_index) {
                out.push(format!("{}={z}", id.unwrap_or_default()));
            }
        }
    }
    out.join(" ")
}

#[test]
fn scoped_rules_match_what_chromium_matches() {
    let doc = parse_html(HTML);
    for (css, want) in MEASURED {
        let map = styles(&doc, css, ImplicitScope::Element(doc.head().expect("head")));
        assert_eq!(indexes(&doc, &map), *want, "{css}");
    }
}

#[test]
fn a_scope_without_selectors_starts_at_the_implicit_root() {
    let doc = parse_html(HTML);
    let css = "@scope to (.e) { p { z-index: 1 } :scope { z-index: 2 } }";
    let at = |id| ImplicitScope::Element(doc.element_by_id(id).expect("an element"));
    let result = |implicit| indexes(&doc, &styles(&doc, css, implicit));
    assert_eq!(result(at("a1")), "a1=2 p1=1 p2=1");
    assert_eq!(result(at("a2")), "a2=2 p2=1");
    // The end selector is relative to the root, which it cannot match.
    assert_eq!(result(at("e1")), "e1=2 p3=1 p4=1");
    assert_eq!(result(ImplicitScope::None), "");
    assert_eq!(result(ImplicitScope::Host), "");
    // In another scope the root must be in it.
    let css = "@scope (.a) to (.e) { @scope { p { z-index: 1 } } }";
    let result = |implicit| indexes(&doc, &styles(&doc, css, implicit));
    assert_eq!(result(at("a2")), "p2=1");
    assert_eq!(result(at("a3")), "p4=1");
    assert_eq!(result(at("e1")), "");
}

/// The rules of a shadow tree: `host`, with `i1` (a) > `i2` and `i3` in its tree, and the
/// slotted `l1`.
#[test]
fn scopes_in_a_shadow_tree() {
    let init = ShadowRootInit {
        mode: ShadowRootMode::Open,
        slot_assignment: SlotAssignment::Named,
        delegates_focus: false,
        clonable: false,
        serializable: false,
    };
    let mut doc = parse_html("<!DOCTYPE html><div id=host><p id=l1></p></div><p id=o></p>");
    let host = doc.element_by_id("host").expect("a host");
    let root = doc.attach_shadow(host, init, false).expect("a host");
    let markup = "<div class=a id=i1><p id=i2></p><slot></slot></div><p id=i3></p>";
    let content = swb_dom::parse_fragment(&mut doc, host, markup).expect("markup fits");
    doc.append_child(root, content).expect("append");
    let rules = "{ p { z-index: 1 } :scope { z-index: 2 } }";
    // Chromium 159 but the last: it does not match `& > p` with the host as `&`, and
    // matches the same rule as `> p`.
    let cases = [
        (format!("@scope (:host) {rules}"), "host=2 i2=1 i3=1"),
        (format!("@scope (.a) {rules}"), "i1=2 i2=1"),
        (format!("@scope {rules}"), "host=2 i2=1 i3=1"),
        (format!("@scope (:scope) {rules}"), ""),
        (format!("@scope (:root) {rules}"), ""),
        (format!("@scope (:host > .a) {rules}"), "i1=2 i2=1"),
        (format!(":host {{ @scope (.a) {rules} }}"), "i1=2 i2=1"),
        (format!("@scope (:host) to (.a) {rules}"), "host=2 i3=1"),
        ("@scope (.a) { ::slotted(p) { z-index: 1 } }".into(), "l1=1"),
        (
            "@scope (:host) { :host { z-index: 1 } > p { z-index: 3 } }".into(),
            "i3=3",
        ),
        ("@scope { & > p { z-index: 6 } }".into(), "i3=6"),
    ];
    for (css, want) in cases {
        let mut scoped = Stylist::new_scoped(doc.quirks_mode);
        scoped.add_cssom_sheet(&sheet(&css).borrow(), &base(), ImplicitScope::Host);
        let mut stylist = Stylist::new(doc.quirks_mode);
        let hold = StyleMemory::default().reserve(1, "test").expect("fits");
        let index = stylist.add_scope(scoped, hold);
        stylist.set_root_scopes(&[(root, index)]);
        let env = MediaEnvironment::default();
        let map = compute_styles(&doc, &stylist, &env, &ElementStates::default(), &base());
        let mut found: Vec<String> = indexes(&doc, &map).split(' ').map(Into::into).collect();
        found.sort_by_key(|f| (!f.starts_with("host"), f.clone()));
        assert_eq!(found.join(" "), want, "{css}");
    }
}

/// An `@scope` rule of the definition: the selectors of its root and end, with the implied
/// `:scope` ancestor.
#[derive(Clone)]
struct Around {
    start: SelectorList,
    end: Option<SelectorList>,
}

struct Definition<'a> {
    doc: &'a Document,
    states: &'a StateSet<'a>,
}

impl Definition<'_> {
    fn matches(&self, list: &SelectorList, node: NodeId, scope: Option<NodeId>) -> bool {
        let handle = |node| DomElement::new(self.doc, node, self.states).expect("an element");
        let scope = scope.map(handle);
        // A new context: nothing is kept from other answers.
        let mut context = MatchingContext::new(match self.doc.quirks_mode {
            swb_dom::QuirksMode::Quirks => QuirksMode::Quirks,
            _ => QuirksMode::NoQuirks,
        });
        let element = handle(node);
        list.iter()
            .any(|s| matches_with_scope(s, &element, scope.as_ref(), &mut context))
    }

    /// `node` and its ancestors.
    fn chain(&self, node: NodeId) -> Vec<NodeId> {
        std::iter::successors(Some(node), |&n| self.doc.parent_element(n)).collect()
    }

    /// The scoping roots of the innermost of `scopes` that `node` is in the scope of.
    fn roots(&self, scopes: &[Around], node: NodeId) -> Vec<Option<NodeId>> {
        let Some((scope, outer)) = scopes.split_last() else {
            return vec![None];
        };
        let mut found = Vec::new();
        for outer in self.roots(outer, node) {
            let chain = self.chain(node);
            let last = outer.and_then(|o| chain.iter().position(|&n| n == o));
            let below = &chain[..last.map_or(chain.len(), |at| at + 1)];
            for (at, &root) in below.iter().enumerate() {
                let end = scope.end.as_ref();
                let ends = |&n: &NodeId| end.is_some_and(|end| self.matches(end, n, Some(root)));
                if self.matches(&scope.start, root, outer) && !chain[..=at].iter().any(ends) {
                    found.push(Some(root));
                }
            }
        }
        found
    }
}

const COMPOUNDS: [&str; 10] = [
    ".a",
    ".b",
    ".c",
    "div",
    "p",
    "*",
    ":not(.a)",
    ".a.b",
    ":has(> .a)",
    ".b:nth-child(odd)",
];

fn plain(n: &mut Numbers) -> String {
    let mut out = n.pick(&COMPOUNDS).to_owned();
    for _ in 0..n.below(4) / 2 {
        out += n.pick(&[" ", " > ", " + ", " ~ "]);
        out += n.pick(&COMPOUNDS);
    }
    out
}

/// A selector in a scope, as written and with the implied ancestor.
fn in_scope(n: &mut Numbers) -> (String, String) {
    let own = plain(n);
    match n.below(8) {
        0 => (":scope".into(), ":scope".into()),
        1 => {
            let step = n.pick(&[" ", " > ", " + ", ":not(.b) "]);
            let own = format!(":scope{step}{own}");
            (own.clone(), own)
        }
        2 => (format!("> {own}"), format!(":scope > {own}")),
        3 => (format!("& {own}"), format!(":scope {own}")),
        4 => {
            let own = format!(":is(:scope, .c) > {own}");
            (own.clone(), own)
        }
        _ => (own.clone(), format!(":scope {own}")),
    }
}

fn list(css: &str) -> SelectorList {
    SelectorList::parse_str(css).expect("a selector")
}

/// Writes the rules of a random `@scope` rule in `scopes` to `css`; the ones that set
/// `--r0`, `--r1` and so on go to `rules`.
fn random_scope(
    n: &mut Numbers,
    scopes: &mut Vec<Around>,
    css: &mut String,
    rules: &mut Vec<(Vec<Around>, SelectorList)>,
) {
    let (start, full) = if scopes.is_empty() {
        let start = plain(n);
        (start.clone(), start)
    } else {
        in_scope(n)
    };
    let end = (n.below(2) == 0).then(|| in_scope(n));
    let _ = write!(css, "@scope ({start}");
    // With many starts, the roots are found before a selector is tested.
    if n.below(4) == 0 {
        (0..40).for_each(|i| {
            let _ = write!(css, ", .none{i}");
        });
    }
    css.push(')');
    if let Some((end, _)) = &end {
        let _ = write!(css, " to ({end})");
    }
    scopes.push(Around {
        start: list(&full),
        end: end.map(|(_, full)| list(&full)),
    });
    css.push_str(" { ");
    for _ in 0..=n.below(2) {
        if scopes.len() < 4 && n.below(3) == 0 {
            random_scope(n, scopes, css, rules);
        } else {
            let (own, full) = in_scope(n);
            let _ = write!(css, "{own} {{ --r{}: 1 }} ", rules.len());
            rules.push((scopes.clone(), list(&full)));
        }
    }
    css.push_str("} ");
    scopes.pop();
}

#[test]
fn random_scopes_match_what_the_definition_says() {
    let mut n = Numbers(0x3a91_77c2_05be_e14d);
    let mut matched = 0;
    for case in 0..1500 {
        let doc = tree(&mut n, 24);
        let (mut css, mut rules) = (String::new(), Vec::new());
        for _ in 0..=n.below(2) {
            random_scope(&mut n, &mut Vec::new(), &mut css, &mut rules);
        }
        for i in 0..rules.len() {
            let _ = write!(css, "@property --r{i} {{ syntax: '*'; inherits: false }}");
        }
        let map = styles(&doc, &css, ImplicitScope::None);
        let states = ElementStates::default();
        let states = StateSet::new(&doc, &states);
        let definition = Definition {
            doc: &doc,
            states: &states,
        };
        for node in doc.descendants(NodeId::DOCUMENT) {
            let Some(style) = map.get(node) else { continue };
            for (i, (scopes, selectors)) in rules.iter().enumerate() {
                let custom = style.custom_properties.as_ref();
                let set = custom.is_some_and(|c| c.get(&format!("--r{i}")).is_some());
                let roots = definition.roots(scopes, node);
                let want = roots
                    .iter()
                    .any(|&root| definition.matches(selectors, node, root));
                matched += usize::from(want);
                let html = || swb_dom::outer_html(&doc, doc.body().expect("body"));
                assert_eq!(
                    set,
                    want,
                    "case {case}, rule {i}, {node:?}\n{css}\n{}",
                    html()
                );
            }
        }
    }
    assert!(matched > 5000, "{matched} matches");
}

#[test]
fn many_scopes_take_bounded_time() {
    let doc = chain(3000, &["a"]);
    let css = "@scope (*) to (.b) { @scope (div) { @scope (.a:not(.b)) to (> .b) {
        :scope .b div { z-index: 1 } div { z-index: 2 } } } }";
    within(Duration::from_secs(20), "scopes in each other", || {
        let map = styles(&doc, css, ImplicitScope::None);
        let want = (0..3000).map(|i| if i < 2 { "auto" } else { "2" });
        assert!(chain_indexes(&doc, &map).iter().eq(want));
    });
    // Outer scopes end at each second element, and the inner ones look for another root.
    let doc = chain(3000, &["a", "b"]);
    let css = "@scope (*) to (:scope.a > .b) { @scope (*) { div { z-index: 1 } } }
        @scope (*) { @scope (*) { div { z-index: 1 } } }";
    within(Duration::from_secs(20), "scopes that end", || {
        let map = styles(&doc, css, ImplicitScope::None);
        assert!(chain_indexes(&doc, &map).iter().all(|i| i == "1"));
    });
    // Each outer scope has two elements, and only the second one is an inner root.
    let css = "@scope (.a) to (:scope > .b > .a) {
        @scope (*) to (:scope > *) { :scope { z-index: 3 } } }";
    within(Duration::from_secs(20), "scopes of one element", || {
        let map = styles(&doc, css, ImplicitScope::None);
        assert_eq!(chain_indexes(&doc, &map), ["auto", "3"].repeat(1500));
    });
}

/// The `z-index` of each `<div>` of a [`chain`], from the outermost on.
fn chain_indexes(doc: &Document, map: &StyleMap) -> Vec<String> {
    let body = doc.body().expect("a body");
    let elements = doc
        .descendants(body)
        .filter(|&n| n != body && doc.element(n).is_some());
    let index = |n| map.get(n).map_or(ZIndex::Auto, |s| s.z_index);
    elements
        .map(|n| match index(n) {
            ZIndex::Integer(i) => i.to_string(),
            ZIndex::Auto => "auto".to_owned(),
        })
        .collect()
}

/// A document with `depth` `<div>` elements in each other, with the classes of `classes` in
/// turn. (The parser does not nest as deep as a script can.)
fn chain(depth: usize, classes: &[&str]) -> Document {
    let mut doc = parse_html("<!DOCTYPE html><body>");
    let mut parent = doc.body().expect("a body");
    for class in classes.iter().cycle().take(depth) {
        let name = swb_dom::QualName::new(None, swb_dom::ns!(html), local_name!("div"));
        let e = doc.create_element(name, Vec::new()).expect("an element");
        doc.set_attr(e, "class", class).expect("a class");
        doc.append_child(parent, e).expect("a child");
        parent = e;
    }
    doc
}

/// A page with one sheet, whose classes change with targeted restyles.
struct ChangingPage {
    doc: Document,
    stylist: Stylist,
    map: StyleMap,
}

impl ChangingPage {
    fn new(html: &str, css: &str) -> ChangingPage {
        let mut doc = parse_html(html);
        let mut stylist = Stylist::new(doc.quirks_mode);
        stylist.add_cssom_sheet(&sheet(css).borrow(), &base(), ImplicitScope::None);
        let map = compute_styles_with_containers(
            &doc,
            &stylist,
            &MediaEnvironment::default(),
            &ElementStates::default(),
            &base(),
            &ContainerSizes::default(),
        );
        doc.set_journaling(true);
        let _ = doc.take_journal();
        ChangingPage { doc, stylist, map }
    }

    fn indexes(&self) -> String {
        indexes(&self.doc, &self.map)
    }

    /// Gives the element `id` the classes `class`. Returns the number of restyled elements.
    fn set_class(&mut self, id: &str, class: &str) -> usize {
        let element = self.doc.element_by_id(id).expect("an element");
        self.doc.set_attr(element, "class", class).expect("class");
        let mut changes = DomChanges::default();
        for change in self.doc.take_journal().iter() {
            changes.record(&self.doc, &change, true);
        }
        let states = ElementStates::default();
        let inputs = RestyleInputs {
            doc: &self.doc,
            stylist: &self.stylist,
            env: &MediaEnvironment::default(),
            base_url: &base(),
            sizes: &ContainerSizes::default(),
        };
        restyled(&restyle_targeted(
            &inputs,
            &states,
            &states,
            &changes,
            &mut self.map,
        ))
    }
}

/// `css` with so many selectors in its style rules that they have the shared reach of
/// their scopes.
fn with_long_lists(css: &str) -> String {
    let mut others = String::new();
    for i in 0..300 {
        let _ = write!(others, ", .other{i}");
    }
    css.replace(" { z-index", &format!("{others} {{ z-index"))
}

/// A class that makes or ends a root changes the styles of the subjects below it, and no
/// others.
#[test]
fn a_change_of_a_root_or_an_end_restyles_the_subjects() {
    let html = "<!DOCTYPE html><div id=out><div id=mid><div id=low><p id=p></p><b id=b></b>\
        </div></div></div><p id=q></p>";
    let css = "@scope (.a) to (.b) { p { z-index: 1 } @scope (.c) { b { z-index: 2 } } }";
    let steps = [
        ("out", "a", "p=1"),
        ("mid", "b", ""),
        ("mid", "", "p=1"),
        ("low", "c", "p=1 b=2"),
        ("mid", "b", ""),
        ("mid", "a", "p=1 b=2"),
        ("out", "", "p=1 b=2"),
        ("mid", "", ""),
    ];
    let mut page = ChangingPage::new(html, css);
    for (id, class, want) in steps {
        let count = page.set_class(id, class);
        assert_eq!(page.indexes(), want, "#{id} gets .{class}");
        // The element itself, `#p` and `#b`; never the others.
        assert!(count <= 3, "#{id} gets .{class}: {count} restyled");
    }
}

/// A condition on the outer root in the start of an inner scope: the rules below have the
/// inner roots in their selectors already, but not that condition.
#[test]
fn a_change_of_a_condition_on_the_outer_root_restyles_the_subjects() {
    let html = "<!DOCTYPE html><div id=a class=a><div id=b class=b><div class=c><p id=p></p>\
        </div></div></div><p id=q></p>";
    for (css, changed) in [
        (
            "@scope (.a) { @scope (.b:not(:scope.x *)) { p { z-index: 1 } } }",
            "a",
        ),
        (
            "@scope (.a) { @scope (& .b:not(:scope.x *)) { :scope p { z-index: 1 } } }",
            "a",
        ),
        (
            "@scope (.a) { @scope (.b:not(:scope.x > *)) { @scope (& .c) { & p { z-index: 1 } } } }",
            "a",
        ),
        (
            "@scope (.a) { @scope (.b) { @scope (.c:not(:scope.x *)) { p { z-index: 1 } } } }",
            "b",
        ),
        // An end with such a condition.
        (
            "@scope (.a) to (.c:not(:scope:not(.x) *)) { p { z-index: 1 } }",
            "a",
        ),
        // The scope around the inner one starts and ends.
        (
            "@scope (.a:not(.x)) { @scope (.b) { p { z-index: 1 } } }",
            "a",
        ),
        (
            "@scope (.a) to (.b.x) { @scope (.c, .b) { p { z-index: 1 } } }",
            "b",
        ),
    ] {
        for css in [css.to_owned(), with_long_lists(css)] {
            let mut page = ChangingPage::new(html, &css);
            assert_eq!(page.indexes(), "p=1", "{css}");
            for (class, want) in [(" x", ""), ("", "p=1")] {
                let class = format!("{changed}{class}");
                let _ = page.set_class(changed, &class);
                assert_eq!(page.indexes(), want, "{css}, .{class}");
            }
        }
    }
}

/// An element beside the changed one becomes a root or an end: it is a subject itself, and
/// not below the change.
#[test]
fn a_change_beside_a_root_restyles_the_root() {
    let html = "<!DOCTYPE html><div id=out class=a><b id=b></b><p id=p></p></div>";
    for (css, before, after) in [
        (
            "@scope (.x + p) { :is(:scope, i) { z-index: 1 } }",
            "",
            "p=1",
        ),
        ("@scope (.a) to (.x ~ p) { p { z-index: 1 } }", "p=1", ""),
    ] {
        for css in [css.to_owned(), with_long_lists(css)] {
            let mut page = ChangingPage::new(html, &css);
            assert_eq!(page.indexes(), before, "{css}");
            let _ = page.set_class("b", "x");
            assert_eq!(page.indexes(), after, "{css}");
            let _ = page.set_class("b", "");
            assert_eq!(page.indexes(), before, "{css}");
        }
    }
}

/// The selectors for the changes of the scopes grow with the text, not with its square.
#[test]
fn many_starts_ends_and_selectors_take_little_memory() {
    let names = |prefix: &str, count: usize| -> String {
        let names: Vec<String> = (0..count).map(|i| format!(".{prefix}{i}")).collect();
        names.join(", ")
    };
    let components = |css: &str| {
        let mut stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
        stylist.add_cssom_sheet(&sheet(css).borrow(), &base(), ImplicitScope::None);
        let _ = stylist.invalidation_index();
        (stylist.scoped_components(), stylist.len())
    };
    let lists = |count: usize| {
        let (ends, own) = (names("e", count), names("p", count));
        format!("@scope (.a) to ({ends}) {{ {own} {{ color: red }} }}")
    };
    let (small, _) = components(&lists(500));
    let (large, rules) = components(&lists(3000));
    assert!(large < 7 * small && large < 100_000, "{small}, {large}");
    let plain = components("").1;
    assert_eq!(rules - plain, 3000);
    // One rule after the other in a scope with many starts: beyond the limit, no more, and
    // no work for them.
    let css = |rules: usize| {
        let rules = "p { color: red } ".repeat(rules);
        format!(
            "@scope ({}) {{ {rules} }} i {{ color: red }}",
            names("s", 4000)
        )
    };
    let (_, few) = components(&css(20));
    assert_eq!(few - plain, 21);
    within(
        Duration::from_secs(20),
        "many rules with many starts",
        || {
            let (_, many) = components(&css(40_000));
            assert!((20..1000).contains(&(many - plain)), "{}", many - plain);
        },
    );
}
