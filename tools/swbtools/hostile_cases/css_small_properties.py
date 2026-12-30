"""The small CSS properties of the second set (ADR 0077, M28 step 5): quotation marks nested
100,000 deep, a `quotes` list of 10,000 pairs, 10,000 backgrounds with blend modes, and the
properties of the rare records set and unset on 100,000 elements in one style change. Each page
has a script that logs `... ok` after the work (it reads a computed value, which forces the
style and layout), so that a pass that does not end or breaks a style fails the case."""

from swbtools.hostile_cases.core import Page, case, doc

JS = ("--js", "--settle-ms", "500")

MODES = (
    "multiply",
    "screen",
    "overlay",
    "darken",
    "lighten",
    "color-dodge",
    "hard-light",
    "difference",
)

#: Every property of the rare records, with a value that is not the initial one.
RARE_DECLARATIONS = (
    "caret-color:red;scrollbar-color:red blue;text-align-last:center;quotes:'a' 'b';"
    "paint-order:stroke;print-color-adjust:exact;text-rendering:optimizespeed;"
    "font-optical-sizing:none;orphans:5;widows:6;forced-color-adjust:none;"
    "background-blend-mode:multiply;scrollbar-gutter:stable;break-before:page;"
    "break-after:avoid;break-inside:avoid"
)


@case(
    "100,000 `q` elements nested in each other, each with the marks of `open-quote` and "
    "`close-quote`: the counter pass sets the level of each mark in one walk (no pass per "
    "level), the style and the layout end, and a script logs `quotes nested ok` (ADR 0077)",
    time_limit_s=40,
    expect_log="quotes nested ok",
    swb_args=JS,
)
def css_small_100000_nested_q() -> Page:
    depth = 100000
    script = (
        "<script>window.onload = () => console.warn('quotes nested ok ' + "
        "document.querySelectorAll('q').length);</script>"
    )
    return Page(doc(script + "<q>" * depth + "x", "q { display: inline }"))


@case(
    "A `quotes` value of 10,000 pairs on the body and 2,000 nested `q` elements below it: the "
    "list is shared by all the styles (equal lists compare by address), the deep levels take "
    "the pairs by index, and a script logs `quotes pairs ok` (ADR 0077)",
    time_limit_s=30,
    expect_log="quotes pairs ok",
    swb_args=JS,
)
def css_small_quotes_with_10000_pairs() -> Page:
    pairs = " ".join(f"'<{i}' '{i}>'" for i in range(10000))
    script = (
        "<script>window.onload = () => console.warn('quotes pairs ok ' + "
        "getComputedStyle(document.body).quotes.length);</script>"
    )
    return Page(doc(script + "<q>" * 2000 + "x", f"body {{ quotes: {pairs} }}"))


@case(
    "10,000 boxes with a background of 8 gradient layers and a `background-blend-mode` of 8 "
    "modes each: each blended layer is a group inside the group of its background, the groups "
    "are bounded by the box, the page is drawn once, and a script logs `blend many ok` (ADR "
    "0077)",
    time_limit_s=40,
    expect_log="blend many ok",
    swb_args=JS,
)
def css_small_10000_backgrounds_with_blend_modes() -> Page:
    layers = ",".join(
        f"linear-gradient(rgb({20 * i},{200 - 20 * i},90),rgb(90,{20 * i},{255 - 20 * i}))"
        for i in range(8)
    )
    css = (
        f"b {{ display: inline-block; width: 12px; height: 12px; background: {layers};"
        f" background-blend-mode: {','.join(MODES)} }}"
    )
    script = (
        "<script>window.onload = () => console.warn('blend many ok ' + "
        "document.querySelectorAll('b').length);</script>"
    )
    return Page(doc("<b></b>" * 10000 + script, css))


@case(
    "`background-blend-mode` lists of 100,000 modes on 2,000 boxes with 300 gradient layers "
    "each: the list is shared by the styles, the layers beyond the limit of the background "
    "paint nothing, and a script logs `blend long ok` (ADR 0077)",
    time_limit_s=40,
    expect_log="blend long ok",
    swb_args=JS,
)
def css_small_blend_mode_lists_of_100000() -> Page:
    modes = ",".join(MODES[i % len(MODES)] for i in range(100000))
    layers = ",".join(["linear-gradient(red,blue)"] * 300)
    css = (
        f"b {{ display: inline-block; width: 16px; height: 16px; background: {layers};"
        f" background-blend-mode: {modes} }}"
    )
    script = (
        "<script>window.onload = () => console.warn('blend long ok ' + "
        "getComputedStyle(document.querySelector('b')).backgroundBlendMode.length);</script>"
    )
    return Page(doc("<b></b>" * 2000 + script, css))


@case(
    "All 16 properties of the rare records set on 100,000 elements by one class and unset again "
    "by removing it, in one style change each (the record is shared while it equals the "
    "parent's and dropped when it is initial again, so 100,000 styles hold one record), and "
    "the same by `style` attributes that differ in one value per element: a script logs `rare "
    "properties ok` (ADR 0077)",
    time_limit_s=40,
    expect_log="rare properties ok",
    swb_args=JS,
)
def css_small_rare_properties_set_and_unset_on_100000_elements() -> Page:
    count = 100000
    css = f".on {{ {RARE_DECLARATIONS} }}"
    script = (
        "<script>window.onload = () => { const all = document.querySelectorAll('i');"
        " const read = () => getComputedStyle(all[all.length - 1]).caretColor;"
        " const seen = [read()];"
        " for (const e of all) e.className = 'on';"
        " seen.push(read());"
        " for (const e of all) e.className = '';"
        " seen.push(read());"
        " let n = 0; for (const e of all) e.style.orphans = String(2 + (n++ % 7));"
        " seen.push(getComputedStyle(all[all.length - 1]).orphans);"
        " console.warn('rare properties ok ' + seen.join('|')); };</script>"
    )
    return Page(doc("<i></i>" * count + script, css))
