//! Random selectors, trees and changes: the targeted restyle must equal a
//! full one (ADR 0042, ADR 0197). The selectors nest the logical
//! combinations, `:has()` and `:nth-child(n of S)` in each other: shapes
//! whose reach is easy to get wrong and that no list of cases covers. The
//! numbers come from a fixed seed, so a failure repeats.

use std::fmt::Write;

use swb_css::MediaEnvironment;
use swb_dom::{Document, NodeId, parse_html};

use super::targeted::{Restyle, RestyleInputs, restyle_targeted};
use super::test_util::*;
use super::*;
use crate::DomChanges;

/// A small generator (xorshift64*).
pub(super) struct Numbers(pub(super) u64);

impl Numbers {
    /// A number below `n`.
    pub(super) fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let mixed = self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33;
        mixed as usize % n
    }

    pub(super) fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

/// Few names, so that many selectors match something: the first compound of
/// a selector, and what follows it. The class `long` is a better key than
/// the others, which it stands with.
const FIRST: [&str; 10] = [
    ".a",
    ".b",
    ".c",
    ".a",
    ".b",
    "*",
    "p",
    "[x]",
    ":is(.a, .b)",
    ".b.long",
];
const MORE: [&str; 14] = [
    ".a",
    ".b",
    ".c",
    ".long",
    "#i",
    "[x]",
    ":empty",
    ":first-child",
    ":last-child",
    ":disabled",
    ":read-only",
    ":open",
    ":focus-visible",
    ":focus-within",
];
/// The attributes that a change sets or removes: the states above come from
/// some of them.
const ATTRIBUTES: [&str; 6] = ["x", "id", "disabled", "open", "contenteditable", "type"];
const STEPS: [&str; 4] = [" ", " > ", " + ", " ~ "];

/// Writes a compound selector with arguments nested up to `depth`.
fn compound(n: &mut Numbers, depth: usize, in_has: bool, out: &mut String) {
    out.push_str(n.pick(&FIRST));
    if n.below(4) == 0 {
        out.push_str(n.pick(&MORE));
    }
    if depth == 0 || n.below(2) == 0 {
        return;
    }
    match n.below(if in_has { 4 } else { 6 }) {
        0 => out.push_str(":is("),
        1 => out.push_str(":not("),
        2 => out.push_str(":nth-child(2 of "),
        3 => out.push_str(":nth-last-child(odd of "),
        _ => {
            out.push_str(":has(");
            out.push_str(n.pick(&["", "", "> ", "+ ", "~ "]));
            complex(n, depth - 1, true, out);
            out.push(')');
            return;
        }
    }
    complex(n, depth - 1, in_has, out);
    if n.below(3) == 0 {
        out.push_str(", ");
        complex(n, depth - 1, in_has, out);
    }
    out.push(')');
}

/// Writes a complex selector of one to three compounds.
pub(super) fn complex(n: &mut Numbers, depth: usize, in_has: bool, out: &mut String) {
    compound(n, depth, in_has, out);
    for _ in 0..n.below(4) / 2 {
        out.push_str(n.pick(&STEPS));
        compound(n, depth, in_has, out);
    }
}

/// Writes a selector with a combinator in an argument inside `:has()`, the
/// shape with the most positions to get wrong: `.a:has(~ :is(.b .c)) > .b`.
fn nested_has(n: &mut Numbers, out: &mut String) {
    out.push_str(n.pick(&FIRST));
    out.push_str(":has(");
    out.push_str(n.pick(&["", "> ", "+ ", "~ "]));
    out.push_str(n.pick(&["", "", ".a ", "* > "]));
    out.push_str(n.pick(&[":is(", ":not(", ":nth-child(1 of ", ":nth-last-child(2 of "]));
    for _ in 0..=n.below(2) {
        out.push_str(n.pick(&FIRST));
        out.push_str(n.pick(&STEPS));
    }
    out.push_str(n.pick(&FIRST));
    out.push_str("))");
    if n.below(3) == 0 {
        out.push_str(n.pick(&STEPS));
        out.push_str(n.pick(&FIRST));
    }
}

fn classes(n: &mut Numbers) -> String {
    let mut out = String::new();
    for class in ["a", "b", "c", "long", "A"] {
        if n.below(3) == 0 {
            let _ = write!(out, "{class} ");
        }
    }
    out
}

/// A tree of `count` elements below `body`, each under a random earlier one;
/// one of four documents is in quirks mode.
pub(super) fn tree(n: &mut Numbers, count: usize) -> Document {
    let doctype = n.pick(&["", "<!DOCTYPE html>", "<!DOCTYPE html>", "<!DOCTYPE html>"]);
    let mut doc = parse_html(&format!("{doctype}<body></body>"));
    let mut all = vec![doc.body().expect("body")];
    for _ in 0..count {
        let e = element(n, &mut doc);
        let parent = all[n.below(all.len())];
        doc.append_child(parent, e).expect("append");
        all.push(e);
    }
    doc
}

fn element(n: &mut Numbers, doc: &mut Document) -> NodeId {
    let name = n.pick(&["div", "p", "div", "p", "input", "fieldset", "details"]);
    let name = swb_dom::LocalName::from(name);
    let name = swb_dom::QualName::new(None, swb_dom::ns!(html), name);
    let e = doc.create_element(name, Vec::new()).expect("element");
    let classes = classes(n);
    doc.set_attr(e, "class", &classes).expect("class");
    e
}

/// One change of a random element: its classes, an attribute, a new child, a
/// removal or a move.
pub(super) fn change(n: &mut Numbers, doc: &mut Document) {
    let body = doc.body().expect("body");
    let all: Vec<NodeId> = doc
        .descendants(body)
        .filter(|&e| e != body && doc.element(e).is_some())
        .collect();
    if all.is_empty() {
        return;
    }
    let e = all[n.below(all.len())];
    match n.below(8) {
        0..=3 => {
            let classes = classes(n);
            doc.set_attr(e, "class", &classes).expect("class");
        }
        4 => {
            let name = n.pick(&ATTRIBUTES);
            if doc.element(e).is_some_and(|d| d.has_attr(name)) {
                doc.remove_attr(e, name);
            } else {
                let value = match name {
                    "type" => "checkbox",
                    "id" => "i",
                    _ => "",
                };
                doc.set_attr(e, name, value).expect("attribute");
            }
        }
        5 => {
            let new = element(n, doc);
            let below = element(n, doc);
            doc.append_child(new, below).expect("append");
            let before = doc.children(e).nth(n.below(2));
            doc.insert_before(e, new, before).expect("insert");
        }
        6 => {
            doc.remove(e);
        }
        _ => {
            let to = all[n.below(all.len())];
            if to != e && !doc.ancestors(to).any(|a| a == e) {
                doc.append_child(to, e).expect("move");
            }
        }
    }
}

/// The states after the change of `doc`: often those before it, else with the
/// focus on another element; an element that left the document has no focus.
pub(super) fn next_states(n: &mut Numbers, doc: &Document, old: &ElementStates) -> ElementStates {
    let mut new = old.clone();
    if n.below(4) == 0 {
        let all: Vec<NodeId> = doc
            .descendants(doc.body().expect("body"))
            .filter(|&e| doc.element(e).is_some())
            .collect();
        new.focus = Some(all[n.below(all.len())]);
        new.focus_visible = n.below(2) == 0;
    }
    new.focus = new.focus.filter(|&e| doc.is_connected(e));
    new
}

/// Writes a selector for a rule in a scope, or for its root or end: mostly a short one,
/// which matches something often enough that a change of a root shows.
fn near(n: &mut Numbers, out: &mut String) {
    if n.below(4) == 0 {
        return complex(n, 1, false, out);
    }
    out.push_str(n.pick(&[".a", ".b", ".c", ".a", ".b", ".c", "p", "div", "*"]));
    if n.below(4) == 0 {
        out.push_str(n.pick(&STEPS));
        out.push_str(n.pick(&[".a", ".b", ".c", "p"]));
    }
}

/// Conditions on the scoping root, most of which fail when more elements are roots.
const ON_ROOT: [&str; 6] = [
    ":not(:scope)",
    ":not(:scope > *)",
    ":is(:scope, :scope *)",
    ":not(:scope.a *)",
    ":not(:scope.b > *)",
    ":not(.c:scope *)",
];

/// A rule with the block `block` in one `@scope` rule or in several in each other.
pub(super) fn scoped_rule(n: &mut Numbers, block: &str) -> String {
    let mut out = String::new();
    out.push_str(n.pick(&["", "", "", "", "> ", ":scope ", ":scope > ", ":scope, "]));
    near(n, &mut out);
    if n.below(6) == 0 {
        out.push_str(n.pick(&ON_ROOT));
    }
    // With so many selectors, the rule has the shared reach of its scopes.
    if n.below(8) == 0 {
        for i in 0..70 {
            let _ = write!(out, ", .other{i}");
        }
    }
    let _ = write!(out, " {{ {block} }}");
    for _ in 0..=n.below(5) / 3 {
        let mut around = String::from("@scope");
        if n.below(6) > 0 {
            around.push_str(" (");
            near(n, &mut around);
            if n.below(4) == 0 {
                around.push_str(n.pick(&ON_ROOT));
            }
            // With many starts, the roots are found before a selector is tested.
            if n.below(8) == 0 {
                for i in 0..40 {
                    let _ = write!(around, ", .other{i}");
                }
            }
            around.push(')');
        }
        if n.below(2) == 0 {
            around.push_str(" to (");
            around.push_str(n.pick(&["", "", "> ", ":scope > .a ", ":scope:has(.c), "]));
            near(n, &mut around);
            if n.below(6) == 0 {
                around.push_str(n.pick(&ON_ROOT));
            }
            around.push(')');
        }
        out = format!("{around} {{ {out} }}");
        if n.below(6) == 0 {
            out = format!("{} {{ {out} }}", n.pick(&[".a", "@layer l", "p"]));
        }
    }
    out
}

/// Rules that make some elements query containers and let others read them, by
/// the classes that the changes set and remove.
fn container_rules(n: &mut Numbers, css: &mut String) {
    let _ = writeln!(
        css,
        "{} {{ container-type: {} }} {} {{ container-name: {} }}",
        n.pick(&FIRST),
        n.pick(&["inline-size", "size", "inline-size", "normal"]),
        n.pick(&FIRST),
        n.pick(&["n", "m", "n m"]),
    );
    for i in 0..2 {
        let _ = writeln!(
            css,
            "@container {} {{ {} {{ --q{i}: 1; {} }} }}",
            n.pick(&[
                "(width > 300px)",
                "n (width > 100px)",
                "(height > 9em)",
                "n",
                "m"
            ]),
            n.pick(&FIRST),
            n.pick(&["", "font-size: 20px", "display: none", "margin: 1cqh"]),
        );
    }
    let _ = writeln!(css, "{} {{ width: 10cqw }}", n.pick(&FIRST));
}

/// The sizes that a layout may give: each element has one of a few.
pub(super) fn random_sizes(n: &mut Numbers, doc: &Document) -> ContainerSizes {
    let mut sizes = ContainerSizes::new();
    for e in doc.descendants(doc.body().expect("body")) {
        if doc.element(e).is_some() && n.below(8) > 0 {
            let (width, height) = (200 * n.below(3), 100 * n.below(3));
            sizes.insert(e, width as f32, height as f32);
        }
    }
    sizes
}

#[test]
fn random_changes_equal_a_full_restyle() {
    compare(Numbers(0x9e37_79b9_7f4a_7c15), 1500, |n, case, css| {
        for i in 0..3 {
            if i == 0 {
                nested_has(n, css);
            } else {
                complex(n, 2, false, css);
            }
            let _ = writeln!(css, " {{ --p{i}: {case} }}");
        }
    });
}

/// The rules of scopes, of which two can set the same property: then the nearer root wins.
#[test]
fn random_changes_of_scopes_equal_a_full_restyle() {
    compare(Numbers(0x71c4_0b5e_92d3_a86f), 5000, |n, _, css| {
        for i in 0..3 {
            let block = format!("--p{}: {i}", n.below(2));
            let _ = writeln!(css, "{}", scoped_rule(n, &block));
        }
    });
}

/// Compares the targeted restyles of random changes with full ones in `cases` documents
/// with the rules that `rules` writes.
fn compare(mut n: Numbers, cases: usize, rules: impl Fn(&mut Numbers, usize, &mut String)) {
    let env = MediaEnvironment::default();
    let (mut targeted, mut full_runs) = (0, 0);
    for case in 0..cases {
        let mut doc = tree(&mut n, 14);
        let mut css = String::new();
        rules(&mut n, case, &mut css);
        let containers = n.below(3) == 0;
        if containers {
            container_rules(&mut n, &mut css);
        }
        let mut sizes = ContainerSizes::new();
        let st = stylist(&doc, &css);
        let mut states = ElementStates::default();
        let mut map = compute_styles_with_containers(&doc, &st, &env, &states, &base(), &sizes);
        doc.set_journaling(true);
        let _ = doc.take_journal();
        for step in 0..6 {
            let mut changes = DomChanges::default();
            let html = |d: &Document| swb_dom::outer_html(d, d.body().expect("body"));
            let before = html(&doc);
            for _ in 0..=n.below(3) {
                change(&mut n, &mut doc);
            }
            if containers && n.below(2) == 0 {
                sizes = random_sizes(&mut n, &doc);
            }
            let journal = doc.take_journal();
            for change in journal.iter() {
                let connected = doc.shadow_including_root(change.target()) == NodeId::DOCUMENT;
                changes.record(&doc, &change, connected);
            }
            let inputs = RestyleInputs {
                doc: &doc,
                stylist: &st,
                env: &env,
                base_url: &base(),
                sizes: &sizes,
            };
            let new = next_states(&mut n, &doc, &states);
            let result = restyle_targeted(&inputs, &states, &new, &changes, &mut map);
            states = new;
            let full = compute_styles_with_containers(&doc, &st, &env, &states, &base(), &sizes);
            if matches!(result, Restyle::Done { .. }) {
                targeted += 1;
                if let Some(difference) = map.first_difference(&full) {
                    panic!(
                        "case {case}, step {step}: {difference}\n{css}\n{}\n{}\n{states:?}",
                        before,
                        html(&doc)
                    );
                }
            } else {
                full_runs += 1;
            }
            // The next steps go on with the targeted map in half of the cases:
            // its container log may be wider than the full one.
            if case % 2 == 0 || matches!(result, Restyle::Full(_)) {
                map = full;
            }
        }
    }
    assert!(
        targeted > 10 * full_runs,
        "{targeted} targeted, {full_runs} full"
    );
}
