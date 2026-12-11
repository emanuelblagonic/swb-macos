"""`-webkit-line-clamp`, the ellipsis and white space in flex containers (M20 step 5). The clamp
counts the lines of its block formatting context; these cases check that the count, the
ellipsis and the scan for the last line stay linear in the lines, the nesting depth and the
items."""

from swbtools.hostile_cases.core import Page, case, doc

CLAMP = "display:-webkit-box;-webkit-box-orient:vertical;overflow:hidden;width:100px"


@case(
    "`-webkit-line-clamp: 100000` on a text of 100,000 lines (a word on each line, `<br>` "
    "between them): all lines are laid out, the clamp ends at the last one and nothing "
    "follows it (M20 step 5)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def line_clamp_100000_lines() -> Page:
    text = "<br>".join(f"w{i}" for i in range(100000))
    return Page(doc(f"<div style='{CLAMP};-webkit-line-clamp:100000'>{text}</div>"))


@case(
    "`-webkit-line-clamp: 3` on a text of 100,000 lines: the box ends at line 3, the ellipsis "
    "goes on it, and the other lines are laid out below (M20 step 5)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def line_clamp_3_of_100000_lines() -> Page:
    text = "<br>".join(f"w{i}" for i in range(100000))
    return Page(doc(f"<div style='{CLAMP};-webkit-line-clamp:3'>{text}</div>"))


@case(
    "10,000 nested clamped boxes: each is a block formatting context of its own, so each scans "
    "only its own children. The box depth limit of 256 stops the nesting, so this case reaches "
    "the clamp code only in the outer 256 boxes (M20 step 5)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def line_clamp_nested_10000() -> Page:
    inner = "one two three four five six seven eight nine ten"
    for _ in range(10000):
        inner = f"<div style='{CLAMP};-webkit-line-clamp:2'>{inner}</div>"
    return Page(doc(inner))


@case(
    "One clamp box (`-webkit-line-clamp: 2`) with 250 nested blocks, each with a few lines of "
    "its own before the next block: the clamp scan and the stack of the holder and the blocks "
    "after line 2 go through the whole depth (M20 step 5, fix round)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def line_clamp_deep_blocks_250() -> Page:
    inner = "tail"
    for _ in range(250):
        inner = f"one two three four five six seven eight<div>{inner}</div>"
    return Page(doc(f"<div style='{CLAMP};-webkit-line-clamp:2'>{inner}</div>"))


@case(
    "10,000 sibling clamp boxes of 5 lines each (`-webkit-line-clamp: 3`): each one scans, "
    "cuts and ends its own lines (M20 step 5, fix round)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def line_clamp_siblings_10000() -> Page:
    box = f"<div style='{CLAMP};-webkit-line-clamp:3'>one<br>two<br>three<br>four<br>five</div>"
    return Page(doc(box * 10000))


@case(
    "A `text-overflow: ellipsis` line (no wrapping) of 20,000 text pieces, inline blocks and "
    "absolute boxes after the cut: they keep their boxes and paint nothing (M20 step 5, fix "
    "round)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def ellipsis_many_boxes_after_the_cut_20000() -> Page:
    css = (
        "div{width:100px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;"
        "position:relative} i{display:inline-block;width:3px;height:3px} "
        "u{position:absolute;width:1px;height:1px}"
    )
    parts = "".join("word <i></i><u></u><b>bold</b>" for _ in range(20000))
    return Page(doc(f"<div>{parts}</div>", css))


@case(
    "`-webkit-line-clamp: 1` on 1,000 lines of one long word each (nothing breaks them, so each "
    "line overflows the box; with `text-overflow: ellipsis` the line is cut) and 1,000 clamped "
    "boxes of one such word (M20 step 5)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def line_clamp_long_words_1000() -> Page:
    word = "x" * 300
    one = f"<div style='{CLAMP};-webkit-line-clamp:1;text-overflow:ellipsis'>"
    lines = "<br>".join(word for _ in range(1000))
    boxes = "".join(f"{one}{word}</div>" for _ in range(1000))
    return Page(doc(f"{one}{lines}</div>{boxes}"))


@case(
    "A clamp box with 20,000 paragraphs after the clamped line: they stack in normal flow "
    "below it and add no height (M20 step 5)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def line_clamp_blocks_after_20000() -> Page:
    blocks = "".join(f"<p style='margin:0'>paragraph {i}</p>" for i in range(20000))
    return Page(doc(f"<div style='{CLAMP};-webkit-line-clamp:2'>{blocks}</div>"))


@case(
    "A flex container and a grid container with 100,000 white-space-only text nodes between "
    "their items, under `white-space: pre`: none is rendered (M20 step 5)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def flex_white_space_runs_100000() -> Page:
    items = "<b>a</b> \n\t " * 100000
    css = "div{white-space:pre;display:flex;width:300px} b{width:1px;height:10px}"
    flex = f"<div>{items}</div>"
    grid = f"<div style='display:grid'>{items}</div>"
    return Page(doc(flex + grid, css))
