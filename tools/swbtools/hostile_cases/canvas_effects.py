"""Canvas 2D shadows, `filter` and the exports (M26 step 8a, ADR 0071): `shadowBlur` 1e9 on a
16k canvas, a chain of 1,000 `blur()` filters, a filter string of 10 MB, `toBlob` 10,000 times
in a loop, a JPEG and a WebP export of the largest canvas, and 100,000 small fills with a
shadow in one task. The work of the draws of one task is bounded (ADR 0051 section 7); a
layer, a blur and an encoder count against it and against the document's canvas memory. Each
page reports with `console.warn` that its script reached its end."""

from swbtools.hostile_cases.core import JS, Page, case, doc, virtual_run

DONE = "console.warn('canvas effects done ' + ({what}));"


def script(body: str, what: str = "1", size: str = "") -> str:
    """A page that runs `body` with the 2D context `ctx` of a canvas (`size` is the attributes
    of the element, 300 x 150 without) and reports its end."""
    return doc(
        f"<canvas id=c {size}></canvas><script>"
        "const cv = document.getElementById('c'), ctx = cv.getContext('2d');"
        f"{body}{DONE.format(what=what)}</script>"
    )


@case(
    "Canvas 2D: shadowBlur 1e9 with offsets of 1e300 on a canvas of 16,384 x 4,096, filled "
    "and stroked 20 times (ADR 0071): the deviation is capped, the layers hold only the "
    "window of the shape, and the draws end within the budget",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas effects done",
)
def canvas_effects_huge_blur_on_large_canvas() -> Page:
    body = (
        "ctx.shadowColor = '#000'; ctx.shadowBlur = 1e9; ctx.shadowOffsetX = 1e300;"
        "ctx.shadowOffsetY = -1e300;"
        "for (let i = 0; i < 20; i++) { ctx.fillRect(0, 0, 16384, 4096);"
        "ctx.strokeRect(10, 10, 16000, 4000); ctx.fillText('x', 5, 5); }"
        "ctx.shadowOffsetX = 100; ctx.shadowBlur = 1e9; ctx.fillRect(0, 0, 16384, 4096);"
    )
    return Page(script(body, "ctx.shadowBlur", "width=16384 height=4096"))


@case(
    "Canvas 2D: a filter of 1,000 blur() functions, set and used for a fill, and a filter "
    "string of 10 MB (ADR 0071): the work of the passes is charged to the task, and a string "
    "that is no filter list is ignored",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas effects done",
)
def canvas_effects_filter_chains() -> Page:
    body = (
        "ctx.filter = 'blur(2px) '.repeat(1000); const a = ctx.filter.length;"
        "for (let i = 0; i < 5; i++) ctx.fillRect(10, 10, 100, 100);"
        "ctx.filter = 'blur(1px) invert(1) '.repeat(500000); const b = ctx.filter.length;"
        "ctx.fillRect(10, 10, 100, 100);"
        "ctx.filter = 'x'.repeat(10 * 1024 * 1024); const c = ctx.filter.length;"
        "ctx.filter = 'blur(' + '9'.repeat(10 * 1024 * 1024) + 'px)'; const d = ctx.filter.length;"
        "ctx.fillRect(10, 10, 100, 100);"
    )
    return Page(script(body, "[a, b, c, d].join()", "width=2000 height=2000"))


@case(
    "Canvas 2D: toBlob 10,000 times in a loop on a 300 x 150 canvas, with the callbacks that "
    "run later (ADR 0071): each call encodes at once and is charged to the task; past the "
    "budget the callback gets null",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas effects done",
)
def canvas_effects_to_blob_loop() -> Page:
    body = (
        "let blobs = 0, nulls = 0; ctx.fillRect(0, 0, 100, 100);"
        "for (let i = 0; i < 10000; i++) cv.toBlob(b => { if (b) blobs++; else nulls++; },"
        "['image/png', 'image/jpeg', 'image/webp'][i % 3]);"
    )
    return Page(script(body, "'queued'"))


@case(
    "Canvas 2D: a JPEG and a WebP export of the largest canvas (8,192 x 8,192, ADR 0071), as "
    "a data URL and as a blob, then of one of 4,096 x 4,096 in the next task: the encoder is "
    "charged to the task and its copy to the document's canvas memory; past either the result "
    "is data:, or null",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=virtual_run(3000),
    expect_log=("canvas effects blob null", "an export of a bitmap"),
)
def canvas_effects_export_largest_canvas() -> Page:
    body = (
        "ctx.fillStyle = '#f80'; ctx.fillRect(0, 0, 8192, 8192);"
        "ctx.fillStyle = '#08f';"
        "for (let i = 0; i < 64; i++) ctx.fillRect(i * 100, i * 90, 80, 80);"
        "setTimeout(() => {"
        "const a = [cv.toDataURL('image/jpeg').length, cv.toDataURL('image/webp').length];"
        "cv.toBlob(x => console.warn('canvas effects blob ' + (x && x.size)), 'image/jpeg');"
        "cv.width = cv.height = 4096; ctx.fillStyle = '#f80'; ctx.fillRect(0, 0, 4096, 4096);"
        "ctx.fillStyle = '#08f';"
        "for (let i = 0; i < 40; i++) ctx.fillRect(i * 100, i * 90, 80, 80);"
        "setTimeout(() => {"
        "a.push(cv.toDataURL('image/jpeg').length, cv.toDataURL('image/webp').length);"
        "console.warn('canvas effects done ' + a.join()); }, 0); }, 0);"
    )
    return Page(script(body, "1", "width=8192 height=8192"))


@case(
    "Canvas 2D: 100,000 fills of 8 x 8 px with a shadow (blur 4, offset 3) in one task "
    "(ADR 0071): a layer holds the window of the shape, so each fill costs its own area, and "
    "the work of the task ends the rest",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas effects done",
)
def canvas_effects_many_small_shadows() -> Page:
    body = (
        "ctx.shadowColor = 'rgba(0,0,0,0.5)'; ctx.shadowBlur = 4; ctx.shadowOffsetX = 3;"
        "ctx.shadowOffsetY = 3;"
        "for (let i = 0; i < 100000; i++) ctx.fillRect((i * 7) % 290, (i * 11) % 140, 8, 8);"
    )
    return Page(script(body, "1"))
