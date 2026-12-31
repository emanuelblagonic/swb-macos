"""`@scope` (ADR 0201): scopes in each other whose roots are all ancestors of deep elements,
many scopes and rules on a wide document, and 10,000 `@scope` rules in each other."""

from swbtools.hostile_cases.core import Page, case, doc

JS = ("--js", "--settle-ms", "500")


@case(
    "four `@scope` rules in each other whose roots and ends select every element, on a chain of "
    "400 elements with 20 leaves each: the roots of an element are kept and bounded, and a "
    "script logs `scopes deep ok` (ADR 0201)",
    time_limit_s=30,
    expect_log="scopes deep ok",
    swb_args=JS,
)
def css_scope_all_ancestors() -> Page:
    leaves = "<p class=b></p>" * 20
    body = f"<div class=a>{leaves}" * 400
    css = (
        "@scope (*) to (.x) { @scope (div) to (.y *) { @scope (.a:not(.x)) to (> .z) {"
        "@scope (:scope, *) { :scope .b { top: 1px } p { left: 1px } * { right: 1px }"
        " .b:has(+ .b) { bottom: 1px } } } } }"
    )
    script = (
        "<script>window.onload = () => { const p = document.querySelectorAll('p');"
        "document.querySelector('.a').classList.add('y');"
        "console.warn('scopes deep ok ' + getComputedStyle(p[p.length - 1]).left); };</script>"
    )
    return Page(doc(body + script, css))


@case(
    "5,000 `@scope` rules with a root and an end of their own, each with four rules, on 20,000 "
    "elements, and a class that is a root of all of them: the page is styled in bounded time, "
    "and a script logs `scopes many ok` (ADR 0201)",
    time_limit_s=30,
    expect_log="scopes many ok",
    swb_args=JS,
)
def css_scope_many_scopes() -> Page:
    css = "".join(
        f"@scope (.a, .r{i}) to (.e{i}) {{ :scope {{ --a: 1 }} .b{i} {{ top: 0 }}"
        f" > .c{i} {{ left: 0 }} .b{i} .c{i} {{ top: 1px }} }}"
        for i in range(5000)
    )
    body = "".join(
        f"<div class=r{i % 5000}><p class='b{i % 5000} c{i % 5000}'><i class=e{i % 5000}></i></p>"
        "<b></b></div>"
        for i in range(5000)
    )
    script = (
        "<script>window.onload = () => { document.body.className = 'a';"
        "console.warn('scopes many ok ' + getComputedStyle(document.querySelector('p')).left);"
        "};</script>"
    )
    return Page(doc(body + script, css))


@case(
    "10,000 `@scope` rules in each other, with and without a style rule between them: the parser "
    "and the selectors of the roots stop at their limits, and a script logs `scopes nested ok` "
    "(ADR 0201)",
    time_limit_s=20,
    expect_log="scopes nested ok",
    swb_args=JS,
)
def css_scope_10000_deep() -> Page:
    depth = 10000
    css = "p { color: rgb(1, 1, 1) } "
    css += "@scope(.a){" * depth + "p{top:0}" + "}" * depth
    css += "@scope(.a, .b){& &{" * depth + "top:0" + "}}" * depth
    script = (
        "<script>window.onload = () => console.warn('scopes nested ok ' + "
        "getComputedStyle(document.getElementById('p')).color + ' ' + "
        "document.styleSheets[0].cssRules.length);</script>"
    )
    return Page(doc("<div class=a><p id=p class=a>x</p></div>" + script, css))


@case(
    "ten `@scope` rules with 3,000 ends, each with a rule of 3,000 selectors, and 40,000 rules "
    "in a scope with 8,000 starts: the selectors for the changes of the scopes do not multiply, "
    "and a script logs `scopes lists ok` with the styles after changes (ADR 0201)",
    time_limit_s=20,
    expect_log="scopes lists ok 9px,auto,9px,8px,9px",
    swb_args=JS,
)
def css_scope_long_lists() -> Page:
    def names(prefix: str, count: int) -> str:
        return ", ".join(f".{prefix}{i}" for i in range(count))

    css = "".join(
        f"@scope (.a) to ({names(f'e{i}x', 3000)}) {{ {names('p', 3000)} {{ top: {i}px }} }}"
        for i in range(10)
    )
    css += f"@scope ({names('s', 8000)}) {{ {'p { left: 1px } ' * 40000} }}"
    body = "<div id=a class=a>" + "<p class=p7><i></i></p>" * 2000 + "</div>"
    script = (
        "<script>window.onload = () => { const a = document.getElementById('a');"
        "const p = a.lastChild; const top = () => getComputedStyle(p).top; const seen = [top()];"
        "for (const c of ['', 'a']) { a.className = c; seen.push(top()); }"
        "for (const c of ['p7 e9x5', 'p7']) { p.className = c; seen.push(top()); }"
        "console.warn('scopes lists ok ' + seen); };</script>"
    )
    return Page(doc(body + script, css))


@case(
    "two `@scope (*)` in each other, and two of which the outer one ends at each second element, "
    "on a chain of 4,000 elements that a script makes: the ancestors of each element are its "
    "roots, and the styles take bounded time; a script logs `scopes chain ok` (ADR 0201)",
    time_limit_s=20,
    expect_log="scopes chain ok",
    swb_args=JS,
)
def css_scope_deep_chain() -> Page:
    css = (
        "@scope (*) { @scope (*) { p { left: 1px } } }"
        "@scope (*) to (:scope.k > .e) { @scope (*) { p { top: 1px } } }"
    )
    script = (
        "<script>window.onload = () => { let e = document.body;"
        "for (let i = 0; i < 4000; i++) { e = e.appendChild(document.createElement('div'));"
        "e.className = i % 2 ? 'e' : 'k'; }"
        "e.innerHTML = '<p>x</p>'.repeat(100);"
        "console.warn('scopes chain ok ' + getComputedStyle(e.lastChild).left); };</script>"
    )
    return Page(doc(script, css))
