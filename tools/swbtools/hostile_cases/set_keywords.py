"""The set values of the properties that swb does not support (M26 step 1): a style sheet whose
rules set many properties of the initial-value table to different keyword combinations, on
thousands of elements, with `all`, `!important`, layers and `revert-layer`, and a deep chain of
elements that inherits the keywords. The cases are in a file of their own because the exit tests
pin the cases of the older files."""

from swbtools.hostile_cases.core import Page, case, doc, real_run

# Properties of the table with some of their keywords (inherited ones first).
PROPS: list[tuple[str, list[str]]] = [
    ("text-justify", ["auto", "inter-word", "inter-character", "none"]),
    ("font-kerning", ["auto", "none", "normal"]),
    ("writing-mode", ["horizontal-tb", "vertical-rl", "vertical-lr", "sideways-rl", "tb"]),
    ("text-rendering", ["auto", "optimizespeed", "optimizelegibility", "geometricprecision"]),
    ("scroll-behavior", ["auto", "smooth"]),
    ("break-after", ["auto", "avoid", "column", "page", "left", "right", "recto", "verso"]),
    ("transform-style", ["flat", "preserve-3d"]),
    ("column-rule-style", ["none", "solid", "dashed", "dotted", "double"]),
    ("text-emphasis-style", ["none", "circle", "dot", "sesame", "triangle", "filled", "open"]),
    ("-webkit-box-pack", ["start", "center", "end", "justify"]),
]


def combination(i: int) -> list[tuple[str, str]]:
    """The keywords of rule `i`: a mixed-radix digit of `i` for each property."""
    out = []
    for name, words in PROPS:
        out.append((name, words[i % len(words)]))
        i //= len(words)
    return out


@case(
    "A style sheet of 6,000 rules that set ten properties of the initial-value table to different "
    "keyword combinations, 6,000 elements with one class each, 40 `all: unset` rules, "
    "`!important` and layers: the cascade keeps one keyword per property and element (M26 step 1)",
    swb_args=real_run(500),
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="m26 keywords vertical-rl,smooth",
)
def set_keywords_6000_rules() -> Page:
    rules = []
    for i in range(6000):
        rules.append(f".c{i}{{" + ";".join(f"{n}:{w}" for n, w in combination(i)) + "}")
    for i in range(40):
        rules.append(f".u{i}{{all:unset}}")
    rules.append("@layer a{.c5999{scroll-behavior:smooth!important}}")
    rules.append("@layer b{.c5999{scroll-behavior:revert-layer}}")
    body = "".join(f"<i class='c{i}'></i>" for i in range(6000))
    last = 5999
    script = (
        f"const c = getComputedStyle(document.body.children[{last}]);"
        "console.warn('m26 keywords ' + [c.writingMode, c.scrollBehavior].join())"
    )
    return Page(doc(body + f"<script>{script}</script>", "".join(rules)))


@case(
    "A chain of 3,000 nested elements, every other one with a rule that sets a keyword: the "
    "keywords of inherited properties pass down the chain and a non-inherited keyword does not "
    "(M26 step 1)",
    swb_args=real_run(500),
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="m26 chain none|smooth|auto",
)
def set_keywords_deep_chain() -> Page:
    depth = 3000
    css = ".l{font-kerning:none;scroll-behavior:smooth}.m{text-justify:inter-word}"
    css += ".l>.m{font-kerning:inherit}"
    body = (
        "<div class=l>"
        + "".join("<div class=m>" if i % 2 == 0 else "<div>" for i in range(depth))
        + "<b id=leaf></b>"
        + "</div>" * depth
        + "</div>"
    )
    script = (
        "const l = getComputedStyle(document.getElementById('leaf'));"
        "console.warn('m26 chain ' + [l.fontKerning, document.querySelector('.l').firstChild"
        " && getComputedStyle(document.querySelector('.l')).scrollBehavior,"
        " l.scrollBehavior].join('|'))"
    )
    return Page(doc(body + f"<script>{script}</script>", css))
