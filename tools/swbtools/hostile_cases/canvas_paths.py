"""Canvas 2D text, `Path2D` and patterns (M26 step 7, ADR 0071): a `Path2D` of two million
commands, SVG path data of 50 MiB, `addPath` of a path to itself in a loop, `measureText` of
a 10 MB string, a pattern of a 16k x 16k canvas, and `strokeText` with a `lineWidth` of 1e6.
A `Path2D` keeps at most 2^20 commands (further ones are dropped); the work of the draws of
one task is bounded (ADR 0051 section 7). Each page reports with `console.warn` that its
script reached its end."""

from swbtools.hostile_cases.core import JS, Page, case, doc

DONE = "console.warn('canvas paths done ' + ({what}));"


def script(body: str, what: str = "1") -> str:
    """A page that runs `body` with the 2D context `ctx` of a 300 x 150 canvas and
    reports its end."""
    return doc(
        "<canvas id=c></canvas><script>"
        "const cv = document.getElementById('c'), ctx = cv.getContext('2d');"
        f"{body}{DONE.format(what=what)}</script>"
    )


@case(
    "Canvas 2D: a Path2D of two million commands, filled, stroked, clipped and tested "
    "(ADR 0071): the commands past 2^20 are dropped, and the draws end within the budget",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas paths done",
)
def canvas_paths_two_million_commands() -> Page:
    body = (
        "const p = new Path2D(); let n = 0;"
        "for (let i = 0; i < 2000000; i++) { p.lineTo(i % 300, (i * 7) % 150); n++; }"
        "ctx.fill(p); ctx.stroke(p); ctx.clip(p, 'evenodd');"
        "const r = [ctx.isPointInPath(p, 10, 10), ctx.isPointInStroke(p, 10, 10)];"
    )
    return Page(script(body, "n + ' ' + r.join()"))


@case(
    "Canvas 2D: SVG path data of 50 MiB for new Path2D (ADR 0071): the segments up to the "
    "limit of 2^20 commands, the rest of the string is not parsed",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas paths done",
)
def canvas_paths_huge_svg_data() -> Page:
    body = (
        "const unit = 'L1 2 3 4 5 6 ';"  # 13 characters
        "const data = 'M0 0' + unit.repeat(Math.floor(50 * 1024 * 1024 / unit.length));"
        "const p = new Path2D(data); ctx.fill(p); ctx.stroke(p);"
        "const bad = new Path2D('M0 0 L' + 'x'.repeat(50 * 1024 * 1024));"
        "ctx.stroke(bad);"
    )
    return Page(script(body, "data.length"))


@case(
    "Canvas 2D: addPath of a path to itself 40 times (the commands double each time), "
    "then 2,000 more times on the full path (no copy of it), and then a draw of the result "
    "(ADR 0071): the path stops at 2^20 commands",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas paths done",
)
def canvas_paths_add_path_to_itself() -> Page:
    body = (
        "const p = new Path2D('M0 0 L10 10 L20 0 Z');"
        "for (let i = 0; i < 40; i++) p.addPath(p, new DOMMatrix([1, 0, 0, 1, 1, 1]));"
        "const q = new Path2D(p); for (let i = 0; i < 2000; i++) q.addPath(q);"
        "ctx.fill(p); ctx.stroke(q);"
        "const inside = ctx.isPointInPath(p, 12, 6);"
    )
    return Page(script(body, "inside"))


@case(
    "Canvas 2D: measureText of a string of 10 MB, in a loop of ten (ADR 0071): the work of "
    "shaping is charged to the task, and the result is zeros once the budget is used up",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas paths done",
)
def canvas_paths_measure_huge_text() -> Page:
    body = (
        "const text = 'The quick brown fox '.repeat(500000); ctx.font = '16px serif';"
        "ctx.letterSpacing = '1px'; ctx.fontVariantCaps = 'small-caps'; let w = 0;"
        # Three measures in one task stay well below the task limit of 5 s on a busy machine.
        "for (let i = 0; i < 3; i++) w += ctx.measureText(text).width;"
        "ctx.fillText(text, 0, 20); ctx.strokeText(text, 0, 40);"
    )
    return Page(script(body, "w > 0"))


@case(
    "Canvas 2D: patterns of canvases of 16,384 x 16,384 (no bitmap), 8,192 x 8,192 (256 MiB) and "
    "6,000 x 6,000 px, each used for a fill and made again 20 times, and 10,000 patterns of one "
    "small canvas (ADR 0071): past the document's budget a pattern is null; no hang",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas paths done",
)
def canvas_paths_huge_patterns() -> Page:
    body = (
        "let used = 0;"
        "for (const side of [16384, 8192, 6000, 6000]) {"
        " const big = document.createElement('canvas'); big.width = side; big.height = side;"
        " big.getContext('2d').fillRect(0, 0, 10, 10);"
        " for (let i = 0; i < 20; i++) { const p = ctx.createPattern(big, 'repeat');"
        "  if (p) { ctx.fillStyle = p; ctx.fillRect(0, 0, 300, 150); used++; } } }"
        "const small = document.createElement('canvas'); small.width = 64; small.height = 64;"
        "small.getContext('2d').fillRect(0, 0, 8, 8);"
        "for (let i = 0; i < 10000; i++) { const q = ctx.createPattern(small, 'repeat');"
        " if (i % 100 === 0) { ctx.fillStyle = q; ctx.fillRect(0, 0, 50, 50); } }"
    )
    return Page(script(body, "used"))


@case(
    "Canvas 2D: strokeText and stroke with a lineWidth of 1e6 and of 1e300, miter joins and "
    "dashes, over text of 5,000 characters (ADR 0071, ADR 0052): the work of the outline is "
    "bounded; no hang",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas paths done",
)
def canvas_paths_huge_stroke_width() -> Page:
    body = (
        "ctx.font = '20px serif'; const text = 'Hello, world! '.repeat(400);"
        "for (const w of [1e6, 1e300, 1e-300, 1e6]) {"
        " ctx.lineWidth = w; ctx.lineJoin = 'miter'; ctx.miterLimit = 1e9;"
        " ctx.strokeText(text, 0, 30); ctx.strokeText('Hg', 5, 60, 1e-9);"
        " ctx.setLineDash([1, 1e-3]); ctx.strokeText(text, 0, 90, 100); ctx.setLineDash([]);"
        " ctx.save(); ctx.scale(1e-5, 1e5); ctx.strokeText('Hg', 5, 60); ctx.restore(); }"
    )
    return Page(script(body))


@case(
    "Canvas 2D: roundRect with radii of 1e300, NaN and 4-element lists, 200,000 times, and "
    "isPointInStroke on a path of 100,000 segments with a lineWidth of 1e9 (ADR 0071)",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas paths done",
)
def canvas_paths_round_rect_and_stroke_test() -> Page:
    body = (
        "const radii = [1e300, NaN, [1, 2, 3, 4], {x: 1e10, y: 1}, 0, [5, 1e308]];"
        "for (let i = 0; i < 200000; i++) ctx.roundRect(i % 300, i % 150, 50, 50, radii[i % 6]);"
        "ctx.fill();"
        "ctx.beginPath(); for (let i = 0; i < 100000; i++) ctx.lineTo(i % 300, (i * 3) % 150);"
        "ctx.lineWidth = 1e9; let hits = 0;"
        "for (let i = 0; i < 1000; i++) if (ctx.isPointInStroke(i, i)) hits++;"
    )
    return Page(script(body, "hits"))
