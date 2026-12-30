"""`aspect-ratio` on form controls and on flex and grid containers (ADR 0077, M28 step 4):
extreme ratios, many buttons with ratios in a wrapping flex row, and nested grids with ratios.
Each page has a script that logs `aspect ... ok` after layout (it reads a size, which forces the
layout), so that a layout that does not end or breaks a box fails the case."""

from swbtools.hostile_cases.core import Page, case, doc

JS = ("--js", "--settle-ms", "500")


@case(
    "Buttons, flex containers and grid containers with ratios of 1e-9 and 1e9, with widths and "
    "heights from 1 px to 100,000 px, in normal flow, in a flex row and in a grid: the sizes "
    "from the ratios stay inside the length limit (33,554,432 px), the layout ends, and a "
    "script logs `aspect extreme ok` (ADR 0077)",
    time_limit_s=20,
    expect_log="aspect extreme ok",
    swb_args=JS,
)
def aspect_ratio_extreme_values() -> Page:
    items = []
    for ratio in ("0.000000001", "1000000000", "0.001", "1000"):
        for size in ("width:1px", "width:100000px", "height:1px", "height:100000px", ""):
            style = f"aspect-ratio:{ratio};{size}"
            items.append(f"<button style='{style}'>x</button>")
            items.append(f"<input style='{style}'>")
            items.append(f"<select style='{style}'><option>a</select>")
            items.append(f"<div style='display:flex;{style}'><div style='height:30px'></div></div>")
            items.append(f"<div style='display:grid;{style}'><div style='height:30px'></div></div>")
    body = "".join(items)
    rows = (
        f"<div style='display:flex;flex-wrap:wrap'>{body}</div>"
        f"<div style='display:grid;grid-template-columns:repeat(3,200px)'>{body}</div>{body}"
    )
    script = (
        "<script>window.onload = () => console.warn('aspect extreme ok ' + "
        "document.body.getBoundingClientRect().height.toString().length);</script>"
    )
    return Page(doc(rows + script))


@case(
    "10,000 buttons with `aspect-ratio` and different widths and heights in a flex row with "
    "`flex-wrap: wrap` (each button is laid out for its base size, its stretch and its line), "
    "and the same in a flex column: the layout takes a few passes per button, and a script logs "
    "`aspect many buttons ok` (ADR 0077)",
    time_limit_s=30,
    expect_log="aspect many buttons ok",
    swb_args=JS,
)
def aspect_ratio_10000_buttons_in_wrapping_flex() -> Page:
    count = 10000
    buttons = "".join(
        f"<button style='aspect-ratio:{1 + i % 4}/{1 + i % 3};"
        f"{'width' if i % 2 else 'height'}:{20 + i % 30}px'>b{i}</button>"
        for i in range(count)
    )
    rows = (
        f"<div style='display:flex;flex-wrap:wrap;width:800px'>{buttons}</div>"
        f"<div style='display:flex;flex-flow:column wrap;height:600px'>{buttons}</div>"
    )
    script = (
        "<script>window.onload = () => console.warn('aspect many buttons ok ' + "
        "document.querySelectorAll('button').length);</script>"
    )
    return Page(doc(rows + script))


@case(
    "Grid containers with `aspect-ratio` nested 50 levels deep, each with a ratio item that "
    "stretches in its row, and nested flex containers 50 levels deep with the same ratios: the "
    "items are laid out for each of the passes of the grid, so the cache of items bounds the "
    "layout, and a script logs `aspect nested ok` (ADR 0077)",
    time_limit_s=30,
    expect_log="aspect nested ok",
    swb_args=JS,
)
def aspect_ratio_nested_grids_50_deep() -> Page:
    depth = 50
    inner = "<div style='height:20px'>x</div><button style='aspect-ratio:2/1'>b</button>"
    grids = inner
    flexes = inner
    for _ in range(depth):
        grids = f"<div style='display:grid;aspect-ratio:2/1;width:100%'>{grids}</div>"
        flexes = f"<div style='display:flex;aspect-ratio:2/1;width:100%'>{flexes}</div>"
    script = (
        "<script>window.onload = () => console.warn('aspect nested ok ' + "
        "document.body.getBoundingClientRect().height.toString().length);</script>"
    )
    boxes = f"<div style='width:600px'>{grids}</div><div style='width:600px'>{flexes}</div>"
    return Page(doc(boxes + script))
