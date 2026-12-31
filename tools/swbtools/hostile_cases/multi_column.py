"""Multi-column layout (ADR 0079, M29 step 1): columns in columns, columns that are 1 px high,
long tables with collapsed borders, boxes across the columns and extreme sizes. Each page goes
past a limit of `crates/layout/src/columns/mod.rs` and has a script that reads a size, which
forces the layout, and then logs `columns ... ok`."""

import json
from pathlib import Path

from swbtools.hostile_cases.core import Page, case, doc, nest

JS = ("--js", "--settle-ms", "500")


def page(name: str, body: str, css: str = "") -> Page:
    """`body` with a script that logs `columns NAME ok` after a layout."""
    script = (
        "<script>window.onload = () => { document.body.getBoundingClientRect().height; "
        f"console.warn('columns {name} ok'); }};</script>"
    )
    return Page(doc(body + script, css))


@case(
    "2 columns in 2 columns, 4 and 100 levels deep, around 30,000 words, 10,000 inline boxes "
    "and 5000 blocks: to balance the outer columns, swb balances the inner ones again and "
    "again, so the work multiplies with each level; the steps (STEP_BUDGET, 4,000,000) and the "
    "levels (MAX_NESTING, 4) bound it, and a script logs `columns nested ok` (ADR 0079)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="columns nested ok",
    swb_args=JS,
)
def multi_column_nested() -> Page:
    inner = ("word " * 30_000, "<span>word </span>" * 10_000, "<p>a</p>" * 5000)
    body = "".join(nest("<div class=c>", "</div>", n, i) for n in (4, 100) for i in inner)
    return page("nested", body, ".c{columns:2;column-gap:0}")


@case(
    "Columns that are 1 px high around 30,000 words, around 2000 blocks in 200 nested boxes "
    "with borders, and around an inner container: they need more columns than one container has "
    "(MAX_COLUMNS, 10,000) and more pieces than a layout adds (FRAGMENT_BUDGET, 200,000), and a "
    "script logs `columns 1px ok` (ADR 0079)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="columns 1px ok",
    swb_args=JS,
)
def multi_column_1px_high() -> Page:
    deep = nest("<div style='border:1px solid;padding:1px'>", "</div>", 200, "<p>a</p>" * 2000)
    inner = f"<div style='columns:3'>{'<p>a</p>' * 2000}</div>"
    parts = ("word " * 30_000, deep, inner)
    return page("1px", "".join(f"<div class=c>{part}</div>" for part in parts), CSS_1PX)


CSS_1PX = ".c{columns:3;height:1px}"


@case(
    "A table with collapsed borders and 5000 rows of 8 cells in 10,000 columns that are 1 px "
    "high, a table with 100 `col` elements and 300 cells next to one cell that is 100,000 px "
    "high, and a flex container and nested inline boxes around such a block: the pieces of the "
    "cells, the columns of the table, the items and the inline boxes count for "
    "FRAGMENT_BUDGET, and a script logs `columns table ok` (ADR 0079)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="columns table ok",
    swb_args=JS,
)
def multi_column_collapsed_table() -> Page:
    rows = ("<tr>" + "<td>a" * 8) * 5000
    high = "<div style='height:100000px'></div>"
    wide = f"<table>{'<col>' * 100}<tr><td>{high}{'<td>b' * 300}</table>"
    flex = f"<div style='display:flex'>{high}{'<i>c</i>' * 300}</div>"
    spans = nest("<span>", "</span>", 200, high)
    parts = (f"<table>{rows}</table>", wide, flex, spans)
    css = (
        ".c{column-count:10000;column-gap:0;column-fill:auto;height:1px}"
        "table{border-collapse:collapse}td{border:1px solid}"
    )
    return page("table", "".join(f"<div class=c>{part}</div>" for part in parts), css)


@case(
    "2000 boxes that span the columns (`column-span: all`) in 200 nested boxes, and 2000 in "
    "columns in columns: each one divides all the boxes around it, and the steps "
    "(SPLIT_COST, 100 for a division) bound the copies; a script logs `columns spanners ok` "
    "(ADR 0079)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="columns spanners ok",
    swb_args=JS,
)
def multi_column_spanners() -> Page:
    spanners = "<h1>s</h1><p>a</p>" * 2000
    deep = f"<div class=c>{nest('<div>', '</div>', 200, spanners)}</div>"
    nested = nest("<div class=c>", "</div>", 4, spanners)
    return page("spanners", deep + nested, ".c{columns:3}h1{column-span:all}")


@case(
    "20,000 absolutely positioned boxes, floats, boxes with forced breaks, chains of "
    "`break-after: avoid` and a grid, each in columns that are 5 px high, with relatively "
    "positioned parents in thousands of columns; a script logs `columns boxes ok` (ADR 0079)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="columns boxes ok",
    swb_args=JS,
)
def multi_column_positioned_and_breaks() -> Page:
    boxes = {
        "position:absolute;height:50px;width:1px": 20_000,
        "float:left;width:20px": 5000,
        "break-after:column": 5000,
        "break-after:avoid;break-inside:avoid": 5000,
    }
    parts = [f"<div style='{style}'>x</div>" * n for style, n in boxes.items()]
    parts.append(f"<div style='display:grid'>{'<p>x</p>' * 5000}</div>")
    parent = "<div style='position:relative'><div style='height:50000px'></div>"
    body = "".join(
        f"<div style='columns:3;{size}'>{parent}{part}</div></div>"
        for part in parts
        for size in ("height:5px", "")
    )
    return page("boxes", body)


TALL = "<div style='width:1px;height:3000px'></div>"


def row_case(name: str, style: str, items: str) -> Page:
    """One row in 3 columns with a box of 3000 px beside `items`."""
    return page(name, f"<div style='columns:3'><div style='{style}'>{TALL}{items}</div></div>")


@case(
    "A flex row in 3 columns with one item of 3000 px and 40,000 empty items that stretch to its "
    "height: each item gets a piece in each column in one pass over the pieces, not one pass for "
    "each item (M29 step 1, review); a script logs `columns flex row ok` (ADR 0079)",
    time_limit_s=15,
    expect_log="columns flex row ok",
    swb_args=JS,
)
def multi_column_flex_row_of_40000_items() -> Page:
    return row_case("flex row", "display:flex", "<i></i>" * 40_000)


@case(
    "The same with a grid of 1000 columns: one item of 3000 px, 999 items beside it and 40 rows "
    "without height below; a script logs `columns grid row ok` (ADR 0079)",
    time_limit_s=20,
    expect_log="columns grid row ok",
    swb_args=JS,
)
def multi_column_grid_of_40000_items() -> Page:
    style = "display:grid;grid-template-columns:repeat(1000,1px)"
    return row_case("grid row", style, "<i></i>" * 40_000)


@case(
    "The same with a table: 40,000 empty cells beside a cell with a box of 3000 px (the table "
    "keeps 10,000 columns); a script logs `columns cells ok` (ADR 0079)",
    time_limit_s=15,
    expect_log="columns cells ok",
    swb_args=JS,
)
def multi_column_row_of_40000_cells() -> Page:
    row = f"<table><tr><td>{TALL}{'<td>' * 40_000}</table>"
    return page("cells", f"<div style='columns:3'>{row}</div>")


@case(
    "A grid in 3 columns with 3000 items across 10,000 rows beside 10,000 items of one row each: "
    "the long items stay open at each row, and the search for those that end does not visit "
    "all of them; a script logs `columns open items ok` (ADR 0079)",
    time_limit_s=20,
    expect_log="columns open items ok",
    swb_args=JS,
)
def multi_column_items_across_rows() -> Page:
    long = "<p style='grid-column:1;grid-row:1/10001'></p>" * 3000
    short = "<p style='grid-column:2;grid-row:{};height:5px'></p>"
    rows = "".join(short.format(row) for row in range(1, 10_001))
    grid = f"<div style='display:grid;grid-template-columns:10px 10px'>{long}{rows}</div>"
    return page("open items", f"<div style='columns:3'>{grid}</div>", "p{margin:0}")


@case(
    "Sizes at the limits: 0 and 1e30 px and counts of 1e9 for the columns, the gaps, the "
    "heights, the margins, the rules, `orphans` and `widows`, with a `rowspan` of 65,000 in the "
    "columns: no size becomes an index or a loop count, and a script logs `columns sizes ok` "
    "(ADR 0079)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="columns sizes ok",
    swb_args=JS,
)
def multi_column_extreme_sizes() -> Page:
    styles = (
        "column-width:0;column-gap:0",
        "column-count:1000000000",
        "column-count:1000000000;column-gap:1e30px",
        "column-width:1e30px;width:1e30px",
        "columns:1px;width:1e30px",
        "columns:3;height:0",
        "columns:3;max-height:0",
        "columns:3;column-gap:1e30px;height:1e30px",
        "columns:3;width:0;column-rule:1e30px solid",
        "columns:3;orphans:1000000000;widows:1000000000;height:30px",
        "columns:3;zoom:1e30;height:1e-30px",
        "columns:2;padding:1e30px",
        "columns:2;font-size:1e30px",
        "columns:2;font-size:0",
    )
    inner = (
        "a<br>b<br>c<p style='margin:-1e30px'>d</p>"
        "<p style='margin:1e30px;height:1e30px;break-inside:avoid'>e</p>"
        "<div style='column-span:all;margin:-1e30px'>f</div>"
        "<div style='position:relative;height:1e30px'>"
        "<i style='position:absolute;top:-1e30px;height:1e30px'>g</i></div>"
        "<table style='border-collapse:collapse'><tr><td rowspan=65000 style='border:1px solid'>h"
        "<tr><td>i</table>"
    )
    nested = f"<div style='columns:2;column-gap:1e30px'>{inner}</div>"
    return page("sizes", "".join(f"<div style='{s}'>{inner}{nested}</div>" for s in styles))


COLUMNS_10000 = (
    ".c{columns:10000;column-gap:0;column-fill:auto;height:200px;column-rule:1px dotted}"
)

# A box as high as 10,000 columns of 200 px, and a box of the same pieces.
LONG = "<div class=c style='width:{width}px'><div style='height:2000000px;{style}'></div></div>"


@case(
    "A box with a gradient, a border image, a radius, outer and inner shadows and an outline in "
    "10,000 columns, some 1 px wide and some wider than the viewport: each piece is painted by "
    "itself, its shadows with a clip; a script logs `columns paint ok` (M29 step 2, ADR 0079)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="columns paint ok",
    swb_args=JS,
)
def multi_column_painted_box() -> Page:
    style = (
        "background:linear-gradient(45deg,red,blue) 0 0/50% 50%;border:3px dashed;"
        "border-radius:20px;box-shadow:0 0 30px black,inset 0 0 30px black;outline:2px solid;"
        "border-image:linear-gradient(red,blue) 3 round"
    )
    body = "".join(LONG.format(width=w, style=style) for w in (10_000, 100_000))
    return page("paint", body, COLUMNS_10000)


@case(
    "A transform, an opacity, a filter, a blend mode, a mask, a `clip-path` and an "
    "`overflow: hidden` with a radius, each on a box in 10,000 columns: a group for each piece; "
    "a script logs `columns groups ok` (M29 step 2, ADR 0079)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="columns groups ok",
    swb_args=JS,
)
def multi_column_grouped_pieces() -> Page:
    styles = (
        "transform:rotate(3deg)",
        "transform:perspective(100px) rotateY(30deg)",
        "opacity:.5",
        "filter:blur(20px)",
        "mix-blend-mode:difference",
        "mask-image:linear-gradient(red,transparent)",
        "clip-path:circle(50%)",
        "overflow:hidden;border-radius:30px",
    )
    body = "".join(LONG.format(width=20_000, style=f"background:teal;{style}") for style in styles)
    return page("groups", body, COLUMNS_10000)


@case(
    "100,000 outer and inner shadows, half with a negative spread, on a box in 10,000 columns: "
    "each piece looks only at the shadows that paint (MAX_SHADOWS); a script logs "
    "`columns shadows ok` (M29 step 2, review)",
    time_limit_s=15,
    expect_log="columns shadows ok",
    swb_args=JS,
)
def multi_column_100000_shadows() -> Page:
    shadows = ",".join(["1px 1px 2px -1px red", "inset 1px 1px red"] * 50_000)
    body = LONG.format(width=20_000, style=f"background:teal;box-shadow:{shadows}")
    return page("shadows", body, COLUMNS_10000)


@case(
    "Three small pages of columns in columns with spanners, floats, tables and forced breaks "
    "that hang Chromium 148 (multi_column_hangs.json: do not open them there), 50 times each: "
    "swb lays out the content of a container once and then cuts it, so the work is bounded by "
    "the steps (STEP_BUDGET), and a script logs `columns hangs ok` (ADR 0079)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="columns hangs ok",
    swb_args=JS,
)
def multi_column_pages_that_hang_chromium() -> Page:
    data = json.loads(Path(__file__).with_name("multi_column_hangs.json").read_text())
    bodies = [entry["html"].partition("<body>")[2] for entry in data["pages"]]
    css = "body{margin:0;font:16px/20px sans-serif}"
    return page("hangs", "".join(bodies) * 50, css)


@case(
    "20,000 floats with top margins below each other and beside each other in columns, 5000 of "
    "them in columns that are 5 px high, and 20,000 positioned boxes in nested inline boxes: the "
    "slicer keeps the ends of the floats of a context in one queue and looks at each once, and "
    "it reads each inline box once for its positioned boxes; a script logs `columns floats ok` "
    "(ADR 0079)",
    time_limit_s=20,
    rss_limit_mib=2048,
    expect_log="columns floats ok",
    swb_args=JS,
)
def multi_column_floats_and_inline_positioned() -> Page:
    stack = "<b style='width:60%'></b>" * 20_000
    beside = "<b></b>" * 20_000
    tip = "<i style='position:absolute;top:100%;height:9px'>x</i>"
    tips = nest("<span style='position:relative'>", "</span>", 200, tip * 20_000)
    parts = (
        ("", stack),
        ("", beside),
        ("height:5px", "<b></b>" * 5000),
        ("", tips),
        ("", f"<p>a <a style='position:relative'>b{tip}</a></p>" * 5000),
    )
    body = "".join(f"<div style='columns:3;{size}'>{part}</div>" for size, part in parts)
    return page("floats", body, "b{float:left;width:9px;height:9px;margin:6px 0 2px}")
