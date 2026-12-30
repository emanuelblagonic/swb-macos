"""CSS nesting (ADR 0074, M28 step 1): rules nested 10,000 levels deep, selectors that grow
with each level, 100,000 nested rules in one rule and `insertRule` on nested rules in a loop."""

from swbtools.hostile_cases.core import Page, case, doc

JS = ("--js", "--settle-ms", "500")


@case(
    "10,000 style rules nested in each other (`.a{.a{.a{...}}}`) with a declaration at the "
    "innermost level: the parser and the stylist stop at their depth limits without a stack "
    "overflow, the page keeps its other rules, and a script logs `nesting deep ok` (ADR 0074)",
    time_limit_s=20,
    expect_log="nesting deep ok",
    swb_args=JS,
)
def css_nesting_10000_deep() -> Page:
    depth = 10000
    css = "p { color: rgb(1, 1, 1) } " + ".a{" * depth + "top:0;" + "}" * depth
    script = (
        "<script>window.onload = () => console.warn('nesting deep ok ' + "
        "getComputedStyle(document.getElementById('p')).color + ' ' + "
        "document.styleSheets[0].cssRules.length);</script>"
    )
    return Page(doc("<p id=p class=a>x</p>" + script, css))


@case(
    "`& &, :is(&) &` nested 30 levels deep in a rule with four selectors: each level multiplies "
    "the selectors, the sizes of the resolved lists have a bound, the stylist logs `CSS nesting` "
    "once and drops the rules past it, and a script logs `nesting growth ok` (ADR 0074)",
    time_limit_s=20,
    expect_log="CSS nesting",
    swb_args=JS,
)
def css_nesting_growing_selectors_30_levels() -> Page:
    levels = 30
    css = "p { color: rgb(1, 1, 1) } .a, .b, .c, .d {" + "& &, :is(&) & {" * levels
    css += "top: 0;" + "}" * (levels + 1)
    script = (
        "<script>window.onload = () => console.warn('nesting growth ok ' + "
        "getComputedStyle(document.getElementById('p')).color);</script>"
    )
    return Page(doc("<p id=p class=a>x</p>" + script, css))


@case(
    "100,000 style rules nested in one rule, and in a rule with 2,000 selectors: the resolved "
    "selectors of all nested rules have a bound (2^18 components), the stylist logs `CSS "
    "nesting: too many selectors` once, and a script logs `nesting many ok` (ADR 0074)",
    time_limit_s=30,
    expect_log="CSS nesting: too many selectors",
    swb_args=JS,
)
def css_nesting_100000_rules_in_one_rule() -> Page:
    inner = "".join(f".b{i}{{top:{i % 9}px}}" for i in range(100000))
    many = ",".join(f".m{i}" for i in range(2000))
    css = f"p {{ color: rgb(1, 1, 1) }} .a{{{inner}}} {many}{{.x{{top:0}} & .y{{top:1px}}}}"
    script = (
        "<script>window.onload = () => console.warn('nesting many ok ' + "
        "getComputedStyle(document.getElementById('p')).color + ' ' + "
        "document.styleSheets[0].cssRules[1].cssRules.length);</script>"
    )
    return Page(doc("<p id=p class=a>x</p>" + script, css))


@case(
    "`insertRule` and `deleteRule` on a nested rule in a loop of 20,000 rounds, each with a style "
    "update: the rule list and the stylist rebuild stay within the CSSOM limits, and a script "
    "logs `nesting insert ok` (ADR 0074)",
    time_limit_s=20,
    expect_log="nesting insert ok",
    swb_args=JS,
)
def css_nesting_insert_rule_loop() -> Page:
    script = (
        "<script>window.onload = () => {"
        "const r = document.styleSheets[0].cssRules[0]; let ok = 0;"
        "for (let i = 0; i < 20000; i++) {"
        "try { r.insertRule('.c' + i + ' { top: ' + (i % 9) + 'px }', 0); ok++; } catch (e) {}"
        "if (r.cssRules.length > 50) r.deleteRule(r.cssRules.length - 1);"
        "if (i % 1000 === 0) getComputedStyle(document.getElementById('p')).color;"
        "}"
        "console.warn('nesting insert ok ' + ok + ' ' + r.cssRules.length + ' ' + "
        "getComputedStyle(document.getElementById('p')).color);"
        "};</script>"
    )
    css = ".a { .b { top: 0 } } p { color: rgb(1, 1, 1) }"
    return Page(doc("<p id=p class=a>x</p>" + script, css))
