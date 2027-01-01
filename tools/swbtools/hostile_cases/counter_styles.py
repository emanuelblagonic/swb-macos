"""Counter styles and the markers of list items (ADR 0220)."""

from swbtools.hostile_cases.core import Page, case, doc


def _page(css: str, body: str) -> Page:
    return Page(doc(f"<style>{css}</style>{body}"))


@case(
    "@counter-style: 20,000 list items whose symbols, prefix, suffix, sign and padding have "
    "4,000 letters each, and whose prefix has 1,000,000 (ADR 0220)"
)
def counter_style_long_texts() -> Page:
    text = "x" * 4000
    css = (
        f"@counter-style a{{system:numeric;symbols:'{text}' '{text}';prefix:'{text}';"
        f"suffix:'{text}';negative:'{text}' '{text}';pad:120 '{text}'}}"
        f"@counter-style b{{system:cyclic;symbols:x;prefix:'{'y' * 1_000_000}'}}"
    )
    items = "<li>item" * 10_000
    return _page(
        css,
        f"<ol style='list-style:a inside' start=-5000>{items}</ol>"
        f"<ol style='list-style:b'>{items}</ol>",
    )


@case(
    "@counter-style: 20,000 rules, each of which extends the next one, in a circle and in a "
    "line, and falls back to it, with 20,000 list items (ADR 0220)"
)
def counter_style_chains() -> Page:
    count = 10_000
    circle = "".join(
        f"@counter-style c{i}{{system:extends c{(i + 1) % count};fallback:c{(i + 1) % count}}}"
        for i in range(count)
    )
    line = "".join(
        f"@counter-style l{i}{{system:extends l{i + 1};range:5 6;prefix:'{i}';fallback:l{i + 1}}}"
        for i in range(count)
    )
    items = "".join(f"<li style='list-style:{'cl'[i % 2]}{i // 2}'>item" for i in range(20_000))
    return _page(circle + line, f"<ol>{items}</ol>")


@case(
    "@counter-style: 100,000 symbols, weights and ranges in one rule, and `symbols()` with "
    "20,000 texts, for 20,000 counters (ADR 0220)"
)
def counter_style_long_lists() -> Page:
    count = 100_000
    symbols = " ".join(f"'{i}'" for i in range(count))
    weights = ",".join(f"{i} '{i}'" for i in range(count, 0, -1))
    ranges = ",".join(f"{i * 3} {i * 3 + 1}" for i in range(count))
    function = " ".join(f"'{i}'" for i in range(20_000))
    css = (
        f"@counter-style s{{system:alphabetic;symbols:{symbols};range:{ranges}}}"
        f"@counter-style w{{system:additive;additive-symbols:{weights};range:{ranges};"
        "fallback:s}"
        "p{counter-increment:c;margin:0}"
        f"p::before{{content:counter(c,w) counter(c,s) counter(c,symbols({function}))}}"
    )
    return _page(css, "<p>x</p>" * 20_000)


@case(
    "@counter-style: a script changes, adds and removes rules 300 times and asks for a size "
    "each time, with 5,000 list items (ADR 0220)"
)
def counter_style_changes() -> Page:
    script = (
        "const s=document.getElementById('s').sheet,l=document.getElementById('l');"
        "for(let i=0;i<100;i++){s.cssRules[0].symbols='\"'+i+'\"';"
        "if(i%3)s.insertRule('@counter-style a{symbols:x'+i+'}',s.cssRules.length);"
        "else if(s.cssRules.length>1)s.deleteRule(1);l.offsetWidth}"
    )
    return Page(
        doc(
            "<style id=s>@counter-style a{symbols:a}</style>"
            f"<ol id=l style='list-style:a inside'>{'<li>item' * 5000}</ol>"
            f"<script>{script}</script>"
        )
    )
