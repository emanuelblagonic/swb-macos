//! Random sheets that come, go and change while the document changes too
//! (ADR 0198): the stylist that takes the changes must give the styles of a new
//! one, and the targeted restyle those of a full one. The rules have what
//! depends on their order and on each other: cascade layers, `@media`,
//! `@container`, `@scope`, nesting, `@keyframes`, `@property` and `@font-face`; some
//! select parts of the shadow trees that some elements have.

use std::fmt::Write;
use std::time::Duration;

use swb_css::MediaEnvironment;
use swb_dom::{NodeId, ShadowRootInit, ShadowRootMode, SlotAssignment};

use super::random_tests::*;
use super::targeted::{FullReason, Restyle, RestyleInputs, restyle_targeted};
use super::test_util::*;
use super::*;
use crate::cssom::sheet::{SheetRef, StyleMemory, StyleSheet};
use crate::stylist::SheetPart;
use crate::{DomChanges, ImplicitScope, LastRegistry};

/// A rule of a sheet.
fn rule(n: &mut Numbers) -> String {
    let mut out = String::new();
    match n.below(24) {
        0 => {
            return n
                .pick(&["@layer m, l;", "@layer l;", "@layer m.x, m.y;"])
                .into();
        }
        1 => {
            let (name, left) = (n.pick(&["k", "j"]), n.below(3));
            return format!("@keyframes {name} {{ from {{ left: {left}px }} }}");
        }
        2 => {
            let weight = 100 * (1 + n.below(3));
            return format!("@font-face {{ font-family: F; src: url(f); font-weight: {weight} }}");
        }
        3 if n.below(4) == 0 => {
            let value = n.below(2);
            return format!(
                "@property --p0 {{ syntax: '*'; inherits: false; initial-value: r{value} }}"
            );
        }
        _ => {}
    }
    let value = n.below(100);
    let block = format!(
        "--p{}: {value}{}; {}",
        n.below(3),
        n.pick(&["", "", " !important"]),
        n.pick(&[
            "",
            "",
            "",
            "color: var(--p1)",
            "font-size: 20px",
            "display: none",
            "animation-name: k",
            "width: 10cqw",
        ])
    );
    if n.below(4) == 0 {
        return scoped_rule(n, &block);
    }
    complex(n, 1, false, &mut out);
    if n.below(5) == 0 {
        out.push_str(n.pick(&[
            "::part(p)",
            "::part(p q)",
            "::part(q):hover",
            "::part(p)::before",
        ]));
    }
    let _ = write!(out, " {{ {block} }}");
    if n.below(3) > 0 {
        return out;
    }
    let around = n.pick(&[
        "@media (min-width: 1px)",
        "@media (min-width: 9999px)",
        "@media (max-width: 9999px)",
        "@layer l",
        "@layer m",
        "@layer m.x",
        "@layer",
        "@container (width > 300px)",
        ".a",
        ".b &",
    ]);
    format!("{around} {{ {out} }}")
}

/// The root of the scopes without a selector: mostly an element.
fn implicit(n: &mut Numbers, doc: &Document) -> ImplicitScope {
    let body = doc.body().expect("body");
    let all: Vec<NodeId> = doc
        .descendants(body)
        .filter(|&e| doc.element(e).is_some())
        .collect();
    match n.below(4) {
        0 => ImplicitScope::None,
        1 => ImplicitScope::Element(body),
        _ if all.is_empty() => ImplicitScope::Host,
        _ => ImplicitScope::Element(all[n.below(all.len())]),
    }
}

/// Gives up to three elements a shadow tree with parts, one of them in a
/// nested shadow tree, which the rules of the document do not reach.
fn add_shadow_trees(n: &mut Numbers, doc: &mut Document) {
    let body = doc.body().expect("body");
    let all: Vec<NodeId> = doc.descendants(body).collect();
    for _ in 0..n.below(4) {
        let host = all[n.below(all.len())];
        if doc.shadow_root(host).is_none() && doc.attach_shadow(host, INIT, false).is_ok() {
            fill_shadow_tree(doc, host);
            let root = doc.shadow_root(host).expect("a root");
            let inner = doc
                .descendants(root)
                .find(|&e| doc.element(e).is_some_and(|d| d.has_attr("host")));
            let inner = inner.expect("a host");
            doc.attach_shadow(inner, INIT, false).expect("a host");
            fill_shadow_tree(doc, inner);
        }
    }
}

const INIT: ShadowRootInit = ShadowRootInit {
    mode: ShadowRootMode::Open,
    slot_assignment: SlotAssignment::Named,
    delegates_focus: false,
    clonable: false,
    serializable: false,
};

fn fill_shadow_tree(doc: &mut Document, host: NodeId) {
    let markup =
        "<p part=p><b part='q p'>b</b><i class=a>i</i></p><div host part=q></div><slot></slot>";
    let root = doc.shadow_root(host).expect("a root");
    let content = swb_dom::parse_fragment(doc, host, markup).expect("markup fits");
    doc.append_child(root, content).expect("append");
}

/// Changes the parts of an element of a shadow tree of the document's elements.
fn change_part(n: &mut Numbers, doc: &mut Document) {
    let elements = doc.descendants(NodeId::DOCUMENT);
    let roots: Vec<NodeId> = elements.filter_map(|e| doc.shadow_root(e)).collect();
    if roots.is_empty() {
        return;
    }
    let all = doc.descendants(roots[n.below(roots.len())]);
    let all: Vec<NodeId> = all.filter(|&e| doc.element(e).is_some()).collect();
    let part = n.pick(&["", "p", "q", "p q"]);
    doc.set_attr(all[n.below(all.len())], "part", part)
        .expect("part");
}

struct Sheet {
    rules: Vec<String>,
    object: SheetRef,
    implicit: ImplicitScope,
    part: SheetPart,
}

fn parse(rules: &[String]) -> SheetRef {
    StyleSheet::parse_in(&rules.join("\n"), false, &StyleMemory::default(), false)
}

/// A stylist of `sheets`, whose parts are then those in it.
fn new_stylist(doc: &Document, sheets: &mut [Sheet], last: &LastRegistry) -> Stylist {
    let mut stylist = Stylist::new(doc.quirks_mode);
    stylist.share_registry(last);
    for sheet in sheets {
        sheet.part = stylist.add_cssom_sheet(&sheet.object.borrow(), &base(), sheet.implicit);
    }
    stylist
}

/// Gives `stylist` a random sheet, before its first use.
fn first_sheet(n: &mut Numbers, doc: &Document, stylist: &mut Stylist) -> Sheet {
    let rules: Vec<String> = (0..=n.below(4)).map(|_| rule(n)).collect();
    let object = parse(&rules);
    let implicit = implicit(n, doc);
    let part = stylist.add_cssom_sheet(&object.borrow(), &base(), implicit);
    Sheet {
        rules,
        object,
        implicit,
        part,
    }
}

/// Gives `stylist` the sheets that `change` makes of `sheets`: some new, some
/// gone, some with other rules, the others where they were.
fn change_sheets(
    n: &mut Numbers,
    doc: &Document,
    stylist: &mut Stylist,
    sheets: &mut Vec<Sheet>,
    env: &MediaEnvironment,
) -> Option<crate::stylist::RuleChanges> {
    let old = std::mem::take(sheets);
    let mut update = stylist.update_sheets(env);
    for mut sheet in old {
        if n.below(6) == 0 {
            let rules: Vec<String> = (0..=n.below(4)).map(|_| rule(n)).collect();
            let object = parse(&rules);
            let implicit = implicit(n, doc);
            let part = update.add(&object.borrow(), &base(), implicit);
            sheets.push(Sheet {
                rules,
                object,
                implicit,
                part,
            });
        }
        match n.below(8) {
            0 => continue,
            1 | 2 => {
                for _ in 0..=n.below(2) {
                    let at = n.below(sheet.rules.len() + 1);
                    match n.below(3) {
                        0 if at < sheet.rules.len() => {
                            sheet.rules.remove(at);
                        }
                        1 if at < sheet.rules.len() => sheet.rules[at] = rule(n),
                        _ => sheet.rules.insert(at, rule(n)),
                    }
                }
                sheet.object = parse(&sheet.rules);
                if n.below(3) == 0 {
                    sheet.implicit = implicit(n, doc);
                }
                let object = sheet.object.borrow();
                sheet.part = update.replace(sheet.part, &object, &base(), sheet.implicit);
                drop(object);
            }
            _ => update.keep(sheet.part),
        }
        sheets.push(sheet);
    }
    if n.below(3) == 0 {
        let rules = vec![rule(n)];
        let object = parse(&rules);
        let implicit = implicit(n, doc);
        let part = update.add(&object.borrow(), &base(), implicit);
        sheets.push(Sheet {
            rules,
            object,
            implicit,
            part,
        });
    }
    update.finish()
}

/// The rules outside the styles are those of a new stylist too.
fn same_other_rules(a: &Stylist, b: &Stylist, env: &MediaEnvironment) {
    assert_eq!(a.font_faces(env), b.font_faces(env));
    for name in ["k", "j"] {
        assert_eq!(a.keyframes_in(name, env), b.keyframes_in(name, env));
    }
}

#[test]
fn random_sheet_changes_equal_a_new_stylist() {
    let env = MediaEnvironment::default();
    let mut n = Numbers(0x51ab_90d1_e3c7_7a2f);
    let (mut targeted, mut full_runs, mut restyled, mut all) = (0, 0, 0, 0);
    for case in 0..1200 {
        let mut doc = tree(&mut n, 14);
        add_shadow_trees(&mut n, &mut doc);
        let last = LastRegistry::default();
        let mut st = new_stylist(&doc, &mut [], &last);
        let mut sheets: Vec<Sheet> = (0..n.below(4))
            .map(|_| first_sheet(&mut n, &doc, &mut st))
            .collect();
        let mut sizes = random_sizes(&mut n, &doc);
        let mut states = ElementStates::default();
        let mut map = compute_styles_with_containers(&doc, &st, &env, &states, &base(), &sizes);
        doc.set_journaling(true);
        let _ = doc.take_journal();
        for step in 0..5 {
            let mut changes = DomChanges::default();
            // The sheets can change more than once, before and after the DOM.
            for _ in 0..n.below(3) {
                if n.below(3) > 0 {
                    if let Some(rules) = change_sheets(&mut n, &doc, &mut st, &mut sheets, &env) {
                        changes.record_rules(rules);
                    } else {
                        st = new_stylist(&doc, &mut sheets, &last);
                        changes.record_new_stylist();
                    }
                }
                if n.below(3) == 0 {
                    if n.below(4) == 0 {
                        change_part(&mut n, &mut doc);
                    } else {
                        change(&mut n, &mut doc);
                    }
                    let journal = doc.take_journal();
                    for change in journal.iter() {
                        let connected =
                            doc.shadow_including_root(change.target()) == NodeId::DOCUMENT;
                        changes.record(&doc, &change, connected);
                    }
                }
            }
            if n.below(5) == 0 {
                sizes = random_sizes(&mut n, &doc);
            }
            let new = next_states(&mut n, &doc, &states);
            let inputs = RestyleInputs {
                doc: &doc,
                stylist: &st,
                env: &env,
                base_url: &base(),
                sizes: &sizes,
            };
            let result = restyle_targeted(&inputs, &states, &new, &changes, &mut map);
            states = new;
            let parts: Vec<SheetPart> = sheets.iter().map(|s| s.part).collect();
            let fresh = new_stylist(&doc, &mut sheets, &last);
            for (sheet, part) in sheets.iter_mut().zip(parts) {
                sheet.part = part;
            }
            let full = compute_styles_with_containers(&doc, &fresh, &env, &states, &base(), &sizes);
            let text = || {
                let one = |s: &Sheet| format!("{:?}\n{}", s.implicit, s.rules.join("\n"));
                let sheets: Vec<String> = sheets.iter().map(one).collect();
                let html = swb_dom::outer_html(&doc, doc.body().expect("body"));
                format!("{}\n{html}\n{states:?}", sheets.join("\n---\n"))
            };
            same_other_rules(&st, &fresh, &env);
            let same = compute_styles_with_containers(&doc, &st, &env, &states, &base(), &sizes);
            if let Some(difference) = same.first_difference(&full) {
                panic!(
                    "case {case}, step {step}, stylist: {difference}\n{}",
                    text()
                );
            }
            match result {
                Restyle::Done { restyled: some, .. } => {
                    targeted += 1;
                    restyled += some;
                    all += full.styled_count();
                    if let Some(difference) = map.first_difference(&full) {
                        panic!("case {case}, step {step}: {difference}\n{}", text());
                    }
                }
                Restyle::Full(_) => {
                    full_runs += 1;
                    map = full;
                }
            }
        }
    }
    assert!(
        targeted > 5 * full_runs,
        "{targeted} targeted, {full_runs} full"
    );
    assert!(restyled * 2 < all, "{restyled} of {all} elements restyled");
}

/// The restyle of a document with `content` in the shadow tree of `#h` after
/// the sheet `css` came, with the document and its styles.
fn with_new_sheet(content: &str, css: &str) -> (Document, StyleMap, Restyle) {
    let env = MediaEnvironment::default();
    let mut doc = swb_dom::parse_html("<!DOCTYPE html><div id=h><i>slotted</i></div><p>");
    let host = node(&doc, "h");
    doc.attach_shadow(host, INIT, false).expect("a host");
    let root = doc.shadow_root(host).expect("a root");
    let content = swb_dom::parse_fragment(&mut doc, host, content).expect("markup fits");
    doc.append_child(root, content).expect("append");
    let mut st = new_stylist(&doc, &mut [], &LastRegistry::default());
    let (states, sizes) = (ElementStates::default(), ContainerSizes::default());
    let mut map = compute_styles_with_containers(&doc, &st, &env, &states, &base(), &sizes);
    let mut update = st.update_sheets(&env);
    let sheet = parse(&[css.to_owned()]);
    update.add(&sheet.borrow(), &base(), ImplicitScope::None);
    let mut changes = DomChanges::default();
    changes.record_rules(update.finish().expect("an update"));
    let inputs = RestyleInputs {
        doc: &doc,
        stylist: &st,
        env: &env,
        base_url: &base(),
        sizes: &sizes,
    };
    let result = restyle_targeted(&inputs, &states, &states, &changes, &mut map);
    (doc, map, result)
}

#[test]
fn a_part_rule_restyles_the_parts() {
    let content = "<b part='q p'>b</b><b part=q>b</b><b>b</b><slot></slot>";
    let css = "#h::part(p) { font-size: 40px } #x::part(q) { font-size: 50px }";
    let (doc, map, result) = with_new_sheet(content, css);
    assert_eq!(restyled(&result), 1);
    let root = doc.shadow_root(node(&doc, "h")).expect("a root");
    let sizes: Vec<f32> = doc
        .children(root)
        .map(|e| map.get(e).expect("a style").font_size)
        .collect();
    assert_eq!(sizes, [40.0, 16.0, 16.0, 16.0]);
}

/// Many parts of one host and many rules, or a very long `part` attribute, are
/// more work than a restyle of the document.
#[test]
fn many_rules_for_many_parts() {
    let rules = |count: usize| {
        (0..count).fold(String::new(), |mut css, i| {
            let _ = write!(css, ".c{i}::part(p) {{ left: 1px }}");
            css
        })
    };
    let parts = "<b part=p></b>".repeat(20_000);
    let long = format!("<b part='{}'></b>", "q ".repeat(1 << 20));
    for (content, css) in [(parts, rules(20_000)), (long, rules(1000))] {
        within(Duration::from_secs(5), "many parts", || {
            let (_, _, result) = with_new_sheet(&content, &css);
            assert!(matches!(result, Restyle::Full(FullReason::TooLarge)));
        });
    }
}
