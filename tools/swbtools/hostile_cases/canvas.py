"""Canvas 2D (M18, ADR 0051 sections 7, 10 and 13; strokes: M19, ADR 0052): huge canvases,
many canvases, huge `getImageData`, a million `fillRect` calls, deep `save` stacks, NaN and
infinite arguments, `width` set in a loop, and the paths, clips, gradients, text, fonts,
`toDataURL` calls and strokes that a script can make huge. swb keeps a bitmap only up to
32,767 px per side and 64 Mi pixels, and all canvases of a document up to 512 MiB; a canvas
past a limit has no bitmap (it draws nothing, reads back transparent black and paints
transparent). The save stack keeps 262,144 states. The draws of one task do at most 2^28
pixels of work; past it they do nothing. Each page reports with `console.warn` that its
script reached its end."""

import base64

from swbtools.hostile_cases.core import JS, Page, case, doc

DONE = "console.warn('canvas done ' + {what});"


def script(body: str, what: str = "1") -> str:
    """A page that runs `body` with the 2D context `ctx` of a 300 x 150 canvas and
    reports its end."""
    return doc(
        "<canvas id=c></canvas><script>"
        "const cv = document.getElementById('c'), ctx = cv.getContext('2d');"
        f"{body}{DONE.format(what=what)}</script>"
    )


@case(
    "Canvas 2D: canvases of 100,000 x 100,000, 32,768 x 1 and 20,000 x 20,000 px, past the "
    "limits of 32,767 px per side and 64 Mi pixels (ADR 0051): no bitmap, draws do nothing",
    swb_args=JS,
    expect_log=("larger than swb allows", "canvas done"),
)
def canvas_huge() -> Page:
    body = (
        "const r = [];"
        "for (const [w, h] of [[100000, 100000], [32768, 1], [20000, 20000]]) {"
        " const c = document.createElement('canvas'); c.width = w; c.height = h;"
        " const x = c.getContext('2d'); x.fillStyle = '#f00'; x.fillRect(0, 0, w, h);"
        " r.push(x.getImageData(0, 0, 1, 1).data.join(','));"
        " document.body.append(c); }"
    )
    return Page(script(body, "r.join(' ')"))


@case(
    "Canvas 2D: 2,000 canvases of 1,024 x 1,024 px (8 GiB of bitmaps) that the script keeps, past "
    "the document's budget of 512 MiB (ADR 0051): the canvases past it have no bitmap",
    time_limit_s=20,
    swb_args=JS,
    expect_log=("hold too much memory", "canvas done"),
)
def canvas_many() -> Page:
    body = (
        "let n = 0; const kept = [];"
        "for (let i = 0; i < 2000; i++) {"
        " const c = document.createElement('canvas'); c.width = c.height = 1024; kept.push(c);"
        " const x = c.getContext('2d'); x.fillStyle = '#0f0'; x.fillRect(0, 0, 4, 4);"
        " if (x.getImageData(0, 0, 1, 1).data[3]) n++; }"
    )
    return Page(script(body, "n"))


@case(
    "Canvas 2D: getImageData of 50,000 x 50,000, 2^31 - 1 x 2 and -1e9 x 1e9 px (ADR 0051): "
    "a RangeError before any allocation, no hang",
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_huge_get_image_data() -> Page:
    body = (
        "const r = [];"
        "for (const [w, h] of [[50000, 50000], [2147483647, 2], [-1e9, 1e9], [4096, 4096]]) {"
        " try { r.push(ctx.getImageData(0, 0, w, h).data.length); }"
        " catch (e) { r.push(e.name); } }"
        "try { ctx.createImageData(100000, 100000); } catch (e) { r.push(e.name); }"
    )
    return Page(script(body, "r.join(' ')"))


@case(
    "Canvas 2D: a million fillRect calls, each after a fillStyle set (the racing game's "
    "loading makes 3.4 million; ADR 0051 section 8)",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_million_fill_rects() -> Page:
    body = (
        "cv.width = 480; cv.height = 300;"
        "const colors = ['#ff0000', '#00ff00', '#0000ff', 'rgba(1,2,3,0.5)', '#123'];"
        "for (let i = 0; i < 1000000; i++) {"
        " ctx.fillStyle = colors[i % 5]; ctx.fillRect(i % 480, (i / 480 | 0) % 300, 1, 1); }"
    )
    return Page(script(body))


@case(
    "Canvas 2D: 1,000,000 save() calls, past the save stack of 262,144 states (ADR 0051), "
    "then as many restore() calls",
    time_limit_s=20,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_deep_save_stack() -> Page:
    body = (
        "for (let i = 0; i < 1000000; i++) { ctx.save(); ctx.translate(1, 1); }"
        "for (let i = 0; i < 1000001; i++) ctx.restore();"
        "ctx.fillRect(0, 0, 10, 10);"
    )
    return Page(script(body, "ctx.getTransform().e"))


@case(
    "Canvas 2D: NaN, infinite and huge arguments in every call of the 2D context "
    "(ADR 0051): nothing drawn, no exception but the standard's",
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_nan_and_infinite_arguments() -> Page:
    body = (
        "const bad = [NaN, Infinity, -Infinity, 1e308, -1e308, 1e-308, 2 ** 53, -0];"
        "let errors = 0;"
        "for (const a of bad) for (const b of bad) {"
        " ctx.fillRect(a, b, a, b); ctx.clearRect(b, a, b, a);"
        " ctx.translate(a, b); ctx.scale(a, b); ctx.rotate(a);"
        " ctx.transform(a, b, a, b, a, b); ctx.setTransform(a, b, b, a, a, b);"
        " ctx.setTransform({a: a, d: b, e: a}); ctx.globalAlpha = a;"
        " ctx.fillRect(0, 0, 300, 150); ctx.resetTransform();"
        " try { ctx.getImageData(a, b, 2, 2); } catch (e) { errors++; }"
        " try { ctx.putImageData(ctx.createImageData(2, 2), a, b); } catch (e) { errors++; }"
        " try { ctx.createImageData(a, b); } catch (e) { errors++; } }"
        "ctx.setTransform(1e308, 1e308, -1e308, 1e308, 1e308, -1e308);"
        "ctx.fillRect(0, 0, 1e308, 1e308); ctx.clearRect(-1e308, -1e308, 1e308, 1e308);"
    )
    return Page(script(body, "errors"))


@case(
    "Canvas 2D: width and height set 100,000 times in a loop between 1 and 4,096 px, with a "
    "fill after each (each set clears the bitmap and resets the state; ADR 0051)",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_width_in_a_loop() -> Page:
    body = (
        "for (let i = 0; i < 100000; i++) {"
        " cv.width = 1 + (i * 37) % 4096; cv.height = 1 + (i * 11) % 64;"
        " ctx.fillRect(0, 0, 10, 10); cv.setAttribute('height', 'x'); }"
    )
    return Page(script(body, "cv.width + 'x' + cv.height"))


@case(
    "Canvas 2D: 20,000 `copy` and `source-in` fills of one pixel on an 8,192 x 8,192 canvas in one "
    "task (an operation that is not bounded by the source clears the bitmap outside the shape: "
    "0.49 s per call before the work budget of 2^28 pixels per task; ADR 0051 section 7)",
    time_limit_s=30,
    swb_args=JS,
    expect_log=("did more than", "canvas done"),
)
def canvas_copy_loop() -> Page:
    body = (
        "cv.width = 8192; cv.height = 8192; ctx.fillStyle = '#f00';"
        "for (let i = 0; i < 20000; i++) {"
        " ctx.globalCompositeOperation = i % 2 ? 'copy' : 'source-in';"
        " ctx.fillRect(i % 8192, 0, 1, 1); }"
    )
    return Page(script(body))


@case(
    "Canvas 2D: 20,000 rotated fills of a rectangle that covers an 8,192 x 8,192 canvas in one "
    "task (a coverage map of up to 64 MiB and a per-pixel pass for each; work budget of 2^28 "
    "pixels per task, ADR 0051 section 7)",
    time_limit_s=30,
    swb_args=JS,
    expect_log=("did more than", "canvas done"),
)
def canvas_rotated_fill_loop() -> Page:
    body = (
        "cv.width = 8192; cv.height = 8192; ctx.fillStyle = 'rgba(255,0,0,0.5)';"
        "ctx.translate(4096, 4096);"
        "for (let i = 0; i < 20000; i++) {"
        " ctx.rotate(0.001 * i); ctx.fillRect(-6000, -6000, 12000, 12000); }"
    )
    return Page(script(body))


@case(
    "Canvas 2D: a transform that overflows (translate(1e308) twice, scale(-1e150)), then fills "
    "and clears under it (ADR 0051 section 5): nothing drawn",
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_overflowing_transform() -> Page:
    body = (
        "ctx.fillStyle = '#f00'; ctx.translate(1e308, 1e308); ctx.translate(1e308, 1e308);"
        "ctx.scale(-1e150, -1e150); ctx.fillRect(1e160, 1e160, 1, 1);"
        "ctx.fillRect(0, 0, 300, 150); ctx.clearRect(0, 0, 300, 150);"
        "ctx.setTransform(1, 0, 0, 1, 0, 0);"
    )
    return Page(script(body, "ctx.getImageData(0, 0, 1, 1).data.join(',')"))


@case(
    "Canvas 2D: a 4,096 x 4,096 canvas scaled to the window with image-rendering: pixelated, "
    "redrawn 20 times with composite operations and rotations (ADR 0051)",
    time_limit_s=30,
    swb_args=("--js", "--frame-loop-ms", "5000"),
    expect_log="canvas done",
)
def canvas_big_redrawn() -> Page:
    body = (
        "cv.width = 4096; cv.height = 4096;"
        "cv.style.cssText = 'width: 100vw; height: 100vh; image-rendering: pixelated';"
        "const ops = ['source-over', 'lighter', 'multiply', 'copy', 'source-in', 'hue'];"
        "let n = 0;"
        "function frame() { ctx.globalCompositeOperation = ops[n % ops.length];"
        " ctx.save(); ctx.rotate(n / 10); ctx.fillStyle = 'rgba(' + n % 255 + ',90,20,0.5)';"
        " ctx.fillRect(-2048, -2048, 4096, 4096); ctx.restore();"
        " if (++n < 20) requestAnimationFrame(frame); else console.warn('canvas done ' + n); }"
        "requestAnimationFrame(frame);"
    )
    return Page(
        doc(
            "<canvas id=c></canvas><script>"
            "const cv = document.getElementById('c'), ctx = cv.getContext('2d');"
            f"{body}</script>"
        )
    )


@case(
    "Canvas 2D drawImage (M18 step 2b): a 1 x 1 canvas scaled to an 8,192 x 8,192 canvas (the "
    "largest bitmap of 64 Mi pixels) and to a destination of 2e9 x 2e9 px, 60 times in one task "
    "with the three filter qualities (a draw touches the bitmap at most; the work budget of 2^28 "
    "units per task counts a pixel of a filtered draw as 3 to 12, and a draw that costs more than "
    "what is left takes a cheaper filter or is skipped: the first draw is a `high` one of 805 M "
    "units, 3.4 s before the fallback; the later draws are skipped, so the budget is not used up "
    "and the page logs no `did more than`; ADR 0051 sections 7 to 9)",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_draw_image_one_pixel_scaled() -> Page:
    body = (
        "cv.width = 8192; cv.height = 8192;"
        "const one = document.createElement('canvas'); one.width = 1; one.height = 1;"
        "const o = one.getContext('2d'); o.fillStyle = '#f80'; o.fillRect(0, 0, 1, 1);"
        "ctx.imageSmoothingQuality = 'high'; ctx.drawImage(one, 0, 0, 8192, 8192);"
        "for (let i = 0; i < 60; i++) {"
        " ctx.imageSmoothingQuality = ['low', 'medium', 'high'][i % 3];"
        " ctx.imageSmoothingEnabled = i % 7 !== 0;"
        " ctx.drawImage(one, -1e9, -1e9, 2e9, 2e9); ctx.drawImage(one, 0, 0, 8192, 8192); }"
    )
    return Page(script(body))


@case(
    "Canvas 2D drawImage (M18 step 2b): a canvas drawn into itself 100,000 times with a shift, a "
    "scale and a composite operation (each draw copies the source first and counts the copy in "
    "the work budget; ADR 0051 section 9)",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_draw_image_into_itself() -> Page:
    body = (
        "ctx.fillStyle = '#f80'; ctx.fillRect(0, 0, 100, 50);"
        "const ops = ['source-over', 'lighter', 'copy', 'multiply', 'xor'];"
        "for (let i = 0; i < 100000; i++) {"
        " ctx.globalCompositeOperation = ops[i % 5];"
        " ctx.drawImage(cv, i % 3, i % 2);"
        " if (i % 50 === 0) ctx.drawImage(cv, 0, 0, 300, 150, 1, 1, 298, 148); }"
    )
    return Page(script(body))


@case(
    "Canvas 2D drawImage (M18 step 2b): a 4,096 x 4,096 canvas drawn into itself 100,000 times "
    "(a copy of 64 MiB each time before the work budget; ADR 0051 section 9)",
    time_limit_s=30,
    swb_args=JS,
    expect_log=("did more than", "canvas done"),
)
def canvas_draw_image_big_into_itself() -> Page:
    body = (
        "cv.width = 4096; cv.height = 4096; ctx.fillStyle = '#f80'; ctx.fillRect(0, 0, 100, 50);"
        "for (let i = 0; i < 100000; i++) ctx.drawImage(cv, i % 3, 0);"
    )
    return Page(script(body))


@case(
    "Canvas 2D drawImage (M18 step 2b): huge, tiny and non-finite source and destination "
    "rectangles in a loop of 200,000 calls (NaN, infinity, 1e308, 1e-320: nothing drawn or "
    "clipped to the image; no exception but the standard's; ADR 0051 section 9)",
    time_limit_s=20,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_draw_image_bad_rectangles() -> Page:
    body = (
        "ctx.fillStyle = '#f80'; ctx.fillRect(0, 0, 50, 50);"
        "const bad = [NaN, Infinity, -Infinity, 1e308, -1e308, 1e-320, 2 ** 53, 0, -0,"
        " 1e9, -1e9, 3];"
        "let n = 0;"
        "for (let i = 0; i < 200000; i++) {"
        " const a = bad[i % bad.length], b = bad[(i * 7 + 3) % bad.length],"
        " c = bad[(i * 5 + 1) % bad.length];"
        " try { ctx.drawImage(cv, a, b); ctx.drawImage(cv, a, b, c, a);"
        "  ctx.drawImage(cv, a, b, c, a, b, c, a, b);"
        "  ctx.drawImage(cv, 0, 0, 300, 150, a, b, c, c); n++; } catch (e) { n += 1000; } }"
    )
    return Page(script(body, "n"))


@case(
    "Canvas 2D drawImage (M18 step 2b): an image from another origin (a file next to a `file:` "
    "page: an opaque origin) drawn into 1,000 canvases that are then read with getImageData "
    "(the canvas is tainted: SecurityError; a new size makes it readable; ADR 0051 section 9)",
    time_limit_s=20,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_draw_image_tainting_image() -> Page:
    gif = base64.b64decode("R0lGODlhAQABAIAAAP8AAAAAACH5BAAAAAAALAAAAAABAAEAAAICRAEAOw==")
    body = (
        "const img = new Image(); img.onload = () => { let tainted = 0, readable = 0;"
        " for (let i = 0; i < 1000; i++) {"
        "  const c = document.createElement('canvas'); c.width = c.height = 8;"
        "  const x = c.getContext('2d'); x.drawImage(img, 0, 0, 8, 8);"
        "  try { x.getImageData(0, 0, 1, 1); readable++; }"
        "  catch (e) { if (e.name === 'SecurityError') tainted++; }"
        "  c.width = 8; try { x.getImageData(0, 0, 1, 1); readable++; }"
        "  catch (e) { tainted += 1000; } }"
        " console.warn('canvas done ' + tainted + ' ' + readable); };"
        "img.onerror = () => console.warn('canvas done error'); img.src = 'p.gif';"
    )
    return Page(
        doc("<canvas id=c></canvas><script>" + body + "</script>"),
        files={"p.gif": gif},
    )


@case(
    "Canvas 2D paths (M18 step 3): a path of 1,000,000 segments filled and clipped, then "
    "isPointInPath on it in a loop (the path holds up to 2 Mi points; each read of its points "
    "counts as work; ADR 0051 section 10)",
    time_limit_s=30,
    swb_args=JS,
    expect_log=("did more than", "canvas done"),
)
def canvas_path_million_segments() -> Page:
    body = (
        "cv.width = 480; cv.height = 300; ctx.fillStyle = '#f80'; ctx.beginPath();"
        "ctx.moveTo(0, 0);"
        "for (let i = 0; i < 1000000; i++) ctx.lineTo((i * 7) % 480, (i * 13) % 300);"
        "ctx.fill(); ctx.fill('evenodd'); ctx.clip(); ctx.fillRect(0, 0, 480, 300);"
        "let n = 0; for (let i = 0; i < 100000; i++) if (ctx.isPointInPath(i % 480, 5)) n++;"
    )
    return Page(script(body, "n"))


@case(
    "Canvas 2D paths (M18 step 3): arc, ellipse, arcTo and curves with huge, tiny and "
    "non-finite radii, angles and points, 200,000 calls, filled every 100 calls (a curve is "
    "cut into at most 64 segments per piece; ADR 0051 section 10)",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_path_huge_arcs() -> Page:
    body = (
        "const big = [1e30, 1e300, 1e6, 1e-300, 0, 5e-324, 1e15, 3, 2 ** 53, NaN, Infinity];"
        "let errors = 0;"
        "for (let i = 0; i < 200000; i++) {"
        " const r = big[i % big.length], a = big[(i * 3 + 1) % big.length],"
        " b = big[(i * 7) % big.length];"
        " try { ctx.arc(a, b, r, 0, Math.PI * 2 * (i % 5)); ctx.arc(b, a, r, a, b, true);"
        "  ctx.ellipse(a, b, r, b, a, 0, 7, i % 2); ctx.arcTo(a, b, r, a, b);"
        "  ctx.quadraticCurveTo(a, b, r, a); ctx.bezierCurveTo(a, b, r, a, b, r); }"
        " catch (e) { errors++; }"
        " if (i % 100 == 99) { ctx.fill(); ctx.beginPath(); } }"
        "ctx.fill();"
    )
    return Page(script(body, "errors"))


@case(
    "Canvas 2D clip (M18 step 3): 10,000 nested clips, each of a circle that differs a little "
    "(a coverage mask each, charged to the canvases' memory), with a fill at the bottom, "
    "then 10,000 restores (ADR 0051 section 10)",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_clip_nested_deep() -> Page:
    body = (
        "cv.width = 480; cv.height = 300; ctx.fillStyle = '#0af';"
        "for (let i = 0; i < 10000; i++) { ctx.save(); ctx.beginPath();"
        " ctx.arc(240, 150, 140 - (i % 7) * 0.01, 0, Math.PI * 2); ctx.clip(); }"
        "ctx.fillRect(0, 0, 480, 300);"
        "for (let i = 0; i < 10000; i++) ctx.restore();"
        "ctx.fillRect(0, 0, 10, 10);"
    )
    return Page(script(body, "ctx.getImageData(0, 0, 1, 1).data[3]"))


@case(
    "Canvas 2D clip (M18 step 3): save, a circle clip, a fill and restore 200,000 times on a "
    "480 x 300 canvas, also with `copy` and `destination-in` fills (the unbounded operations "
    "act inside the clip only; ADR 0051 section 10)",
    time_limit_s=30,
    swb_args=JS,
    expect_log=("did more than", "canvas done"),
)
def canvas_clip_in_a_loop() -> Page:
    body = (
        "cv.width = 480; cv.height = 300; ctx.fillStyle = '#f80';"
        "for (let i = 0; i < 200000; i++) { ctx.save(); ctx.beginPath();"
        " ctx.arc(i % 480, 150, 20 + (i % 9), 0, Math.PI * 2); ctx.clip();"
        " ctx.globalCompositeOperation = ['source-over', 'copy', 'destination-in'][i % 3];"
        " ctx.fillRect(0, 0, 480, 300); ctx.restore(); }"
    )
    return Page(script(body))


@case(
    "Canvas 2D gradients (M18 step 3): a gradient of 10,000 stops filled 20,000 times, and "
    "a new radial gradient with 3 stops per fill 100,000 times (the stops are borrowed, not "
    "copied; the objects of the fill styles are dropped when the context's table is pruned, and "
    "a gradient that a saved state holds comes back from restore() as the same object; "
    "ADR 0051 section 10)",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas done true true object",
)
def canvas_gradients_many_stops() -> Page:
    body = (
        "cv.width = 480; cv.height = 300;"
        "const g = ctx.createLinearGradient(0, 0, 480, 0);"
        "for (let i = 0; i < 10000; i++) g.addColorStop(i / 10000, 'rgb(' + (i % 256) + ',0,0)');"
        "ctx.fillStyle = g; for (let i = 0; i < 20000; i++) ctx.fillRect(i % 480, i % 300, 40, 4);"
        "for (let i = 0; i < 100000; i++) {"
        " const r = ctx.createRadialGradient(i % 480, 100, 0, i % 480, 100, 30);"
        " r.addColorStop(0, '#fff'); r.addColorStop(0.5, 'rgba(255,0,0,0.5)');"
        " r.addColorStop(1, '#0000');"
        " ctx.fillStyle = r; ctx.fillRect(0, 0, 480, 300); ctx.save(); }"
        "const keep = ctx.createLinearGradient(0, 0, 1, 1); ctx.fillStyle = keep; ctx.save();"
        "for (let i = 0; i < 1000; i++) ctx.fillStyle = ctx.createLinearGradient(0, 0, i + 1, 1);"
        "const mid = ctx.fillStyle; ctx.restore();"
    )
    what = "(ctx.fillStyle === keep) + ' ' + (mid !== keep) + ' ' + typeof ctx.fillStyle"
    return Page(script(body, what))


@case(
    "Canvas 2D gradients (M18 step 3 fix round): 2,000 gradients that each hold 262,144 stops "
    "(6.3 MB each, 12 GB in all) kept in an array: the stops count in the script heap, so the "
    "heap limit ends the script long before the memory grows without bound (ADR 0051 "
    "section 10)",
    time_limit_s=40,
    swb_args=JS,
    expect_log="heap limit",
)
def canvas_gradients_many_large() -> Page:
    body = (
        "const keep = [];"
        "for (let n = 0; n < 2000; n++) {"
        " const g = ctx.createLinearGradient(0, 0, 100, 0); keep.push(g);"
        " for (let i = 0; i < 262144; i++) g.addColorStop(i / 262144, '#fff'); }"
    )
    return Page(script(body))


@case(
    "Canvas 2D gradients (M18 step 3): stops added in a loop of 1,000,000 calls to one "
    "gradient (the first 262,144 are kept), radial gradients with huge, equal and tiny radii "
    "and centers, conic gradients, filled over a 480 x 300 canvas (ADR 0051 section 10)",
    time_limit_s=30,
    swb_args=JS,
    expect_log=("did more than", "canvas done"),
)
def canvas_gradients_bad_numbers() -> Page:
    body = (
        "cv.width = 480; cv.height = 300;"
        "const g = ctx.createLinearGradient(0, 0, 1e300, 1e-300);"
        "for (let i = 0; i < 1000000; i++) g.addColorStop((i % 1000) / 1000, '#fff');"
        "const nums = [0, 1e-300, 1e300, 5, 240, -1e300, 2 ** 53];"
        "let n = 0;"
        "for (let i = 0; i < 20000; i++) {"
        " const a = nums[i % 7], b = nums[(i * 3 + 1) % 7], c = Math.abs(nums[(i * 5) % 7]);"
        " try { const r = i % 2 ? ctx.createRadialGradient(a, b, c, b, a, c) :"
        "  ctx.createConicGradient(a, b, c);"
        "  r.addColorStop(0, '#f00'); r.addColorStop(1, '#00f'); ctx.fillStyle = r;"
        "  ctx.fillRect(0, 0, 480, 300); n++; } catch (e) { n += 1000000; } }"
    )
    return Page(script(body, "n"))


@case(
    "Canvas 2D text (M18 step 4): `fillText` of a text of 1,000,000 characters, left aligned, "
    "centered and under a rotation, on a 480 x 300 canvas (shaping costs 24 pixels of work per "
    "character; the glyphs off the canvas are skipped; ADR 0051 section 13)",
    time_limit_s=30,
    swb_args=JS,
    expect_log=("canvas done",),
)
def canvas_text_megabyte() -> Page:
    body = (
        "cv.width = 480; cv.height = 300; ctx.font = '16px monospace';"
        "const big = 'abcdefghij'.repeat(100000);"
        "ctx.fillText(big, 0, 20);"
        "ctx.textAlign = 'center'; ctx.fillText(big, 240, 60);"
        "ctx.rotate(0.3); ctx.fillText(big, 0, 100);"
        "for (let i = 0; i < 2000; i++) ctx.fillText('x'.repeat(5000), i, 150);"
    )
    return Page(script(body, "ctx.font"))


@case(
    "Canvas 2D text (M18 step 4): fonts of 1e6 px and 1e300 px, text under huge scales and "
    "translations, in a loop of 5,000 calls (glyphs past 2,048 device pixels are drawn from "
    "their outlines clipped to the bitmap; ADR 0051 section 13)",
    time_limit_s=30,
    swb_args=JS,
    expect_log=("canvas done",),
)
def canvas_text_huge_font() -> Page:
    body = (
        "cv.width = 480; cv.height = 300; ctx.fillStyle = '#f00';"
        "const sizes = ['1000000px monospace', '1e300px serif', '100000px sans-serif', "
        "'4000px monospace', '0px serif'];"
        "for (let i = 0; i < 5000; i++) {"
        " ctx.font = sizes[i % 5]; ctx.setTransform(1 + (i % 3), 0, 0, 1 + (i % 3), i % 480, 0);"
        " if (i % 7 == 0) ctx.rotate(i); if (i % 11 == 0) ctx.scale(1e6, 1e-6);"
        " ctx.fillText('Wg', -1e5 + i * 40, i % 300, i % 2 ? 50 : undefined); }"
    )
    return Page(script(body, "ctx.font"))


@case(
    "Canvas 2D text (M18 step 4): 10,000 different fonts, each used once with `fillText` "
    "(a family lookup per font in the system's fonts; sizes, weights, styles and family lists "
    "vary; ADR 0051 section 13)",
    time_limit_s=30,
    swb_args=JS,
    expect_log=("canvas done",),
)
def canvas_text_many_fonts() -> Page:
    body = (
        "cv.width = 480; cv.height = 300;"
        "for (let i = 0; i < 10000; i++) {"
        " ctx.font = (i % 2 ? 'italic ' : '') + (100 + i % 9 * 100) + ' ' + (8 + i % 40) + "
        "'px \"No Such Family ' + i + '\", \"Other ' + i + '\", ' + ['serif', 'monospace', "
        "'sans-serif', 'cursive'][i % 4];"
        " ctx.fillText('Fonts ' + i, (i * 7) % 400, 10 + (i * 13) % 280); }"
    )
    return Page(script(body, "ctx.font"))


@case(
    "Canvas 2D text and `document.fonts` (M18 step 4): 100,000 calls of `document.fonts.load` and "
    "`check` for an unknown family, for a family whose file is missing and with bad strings, "
    "in one task (at most 4,096 loads wait; the others reject; ADR 0051 section 13)",
    time_limit_s=30,
    swb_args=JS,
    expect_log=("canvas done",),
)
def canvas_fonts_load_in_a_loop() -> Page:
    html = (
        "<style>@font-face { font-family: Gone; src: url(gone.woff2); }</style>"
        "<canvas id=c></canvas><script>"
        "const ctx = document.getElementById('c').getContext('2d'); let n = 0;"
        "for (let i = 0; i < 100000; i++) {"
        " const font = ['12px Nope' + i, '12px Gone', 'bad font', '12px Gone, serif'][i % 4];"
        " document.fonts.load(font, 'abc' + i).then(() => n++, () => n++);"
        " try { document.fonts.check(font); } catch (e) {}"
        " ctx.font = font; ctx.fillText('a', 0, 20); }"
        f"{DONE.format(what='document.fonts.size')}</script>"
    )
    return Page(doc(html))


@case(
    "Canvas 2D (M18 step 4): `toDataURL` of 8,192 x 8,192, 20,000 x 3,000 and 32,767 x 1 canvases "
    "in a loop of 50 calls, and of canvases without a context (8,192 x 8,192, 32,767 x 2,000) in "
    "a loop of 100,000 calls (the encoding costs 3 pixels of work per pixel, with or without a "
    "bitmap: the calls past the task's budget give `data:,`; ADR 0051 section 13)",
    time_limit_s=40,
    swb_args=JS,
    expect_log=("canvas done",),
)
def canvas_to_data_url_huge() -> Page:
    body = (
        "let total = 0;"
        "for (const [w, h] of [[8192, 8192], [20000, 3000], [32767, 1]]) {"
        " cv.width = w; cv.height = h; ctx.fillStyle = '#f80'; ctx.fillRect(0, 0, 100, 100);"
        " for (let i = 0; i < 50; i++) total += cv.toDataURL().length; }"
        "for (const [w, h] of [[8192, 8192], [32767, 2000]]) {"
        " const bare = document.createElement('canvas'); bare.width = w; bare.height = h;"
        " for (let i = 0; i < 100000; i++) total += bare.toDataURL().length; }"
    )
    return Page(script(body, "(total > 0)"))


@case(
    "Canvas 2D strokes (M19 step 2, ADR 0052): line widths of 1e3 to 1.7e308, 5e-324 and "
    "1e-30, round and square caps, miter limits of 1e9 to 1.7e308, on a 4,096 x 4,096 "
    "canvas, 20,000 strokes (the outline is clipped to the bitmap; a coordinate past 1e36 or a "
    "miter limit past 1.8e19 draws nothing)",
    time_limit_s=30,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_stroke_huge_widths() -> Page:
    body = (
        "cv.width = 4096; cv.height = 4096;"
        "const ws = [1e3, 1e6, 1e15, 1e30, 1e100, 1.7e308, 5e-324, 1e-30, 0.5, 9];"
        "const ms = [1e9, 1e19, 1e300, 1.7e308, 1, 10];"
        "const caps = ['butt', 'round', 'square'], joins = ['miter', 'round', 'bevel'];"
        "for (let i = 0; i < 20000; i++) {"
        " ctx.lineWidth = ws[i % ws.length]; ctx.miterLimit = ms[i % ms.length];"
        " ctx.lineCap = caps[i % 3]; ctx.lineJoin = joins[(i / 3 | 0) % 3];"
        " ctx.beginPath(); ctx.moveTo(i % 4096, 7); ctx.lineTo(2048, 2048);"
        " ctx.lineTo((i * 37) % 4096, 4000); ctx.arc(2048, 2048, i % 300, 0, 5); ctx.stroke();"
        " if (i % 100 == 0) ctx.strokeRect(-1e9, -1e9, 2e9 + i, 2e9); }"
    )
    return Page(script(body))


@case(
    "Canvas 2D strokes (M19 step 2, ADR 0052): dash lists of 100,000 and 1,000,001 entries, "
    "tiny dashes (1e-3 to 1e-300) on long lines and on a path of 100,000 segments, huge and "
    "non-finite offsets (a pattern shorter than 1e-5 px draws nothing, more than 1,000,000 "
    "visible dashes draw a solid line; segments outside the view advance the pattern without "
    "dashes)",
    time_limit_s=40,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_stroke_dashes() -> Page:
    body = (
        "cv.width = 1024; cv.height = 1024; ctx.lineWidth = 2;"
        "const long = new Array(100000).fill(0).map((_, i) => (i % 7) * 0.5);"
        "ctx.setLineDash(long); ctx.beginPath(); ctx.moveTo(0, 5);"
        "for (let i = 0; i < 100000; i++) ctx.lineTo((i * 7919) % 1024, (i * 104729) % 1024);"
        "ctx.stroke();"
        "ctx.setLineDash(new Array(1000001).fill(1)); ctx.stroke();"
        "for (const d of [1e-3, 1e-5, 1e-7, 1e-300, 5e-324]) {"
        " ctx.setLineDash([d, d]); ctx.beginPath(); ctx.moveTo(-1e7, 512); ctx.lineTo(1e7, 512);"
        " ctx.stroke(); ctx.lineWidth = 0.5; ctx.stroke(); ctx.lineWidth = 2; }"
        "ctx.setLineDash([3, 3]); ctx.beginPath(); ctx.moveTo(0, 5);"
        "for (let i = 0; i < 100000; i++) ctx.lineTo((i * 7919) % 1024, (i * 104729) % 1024);"
        "ctx.stroke();"
        "for (const o of [1e300, -1e300, NaN, Infinity, 1e15 + 1, 3.4e38]) {"
        " ctx.lineDashOffset = o; ctx.strokeRect(10, 10, 1000, 1000); }"
    )
    return Page(script(body))


@case(
    "Canvas 2D strokes (M19 step 2, ADR 0052): a path of 1,000,000 segments stroked with "
    "miter, round and bevel joins, as a hairline and dashed (the outline keeps up to 2 Mi "
    "points; the work counts in the task's budget)",
    time_limit_s=40,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_stroke_million_segments() -> Page:
    body = (
        "cv.width = 480; cv.height = 300; ctx.beginPath(); ctx.moveTo(0, 0);"
        "for (let i = 0; i < 1000000; i++) ctx.lineTo((i * 7) % 480, (i * 13) % 300);"
        "for (const j of ['miter', 'round', 'bevel']) { ctx.lineJoin = j; ctx.lineWidth = 3;"
        " ctx.stroke(); }"
        "ctx.lineWidth = 1; ctx.stroke(); ctx.setLineDash([2, 2]); ctx.stroke();"
        "ctx.lineWidth = 4; ctx.lineCap = 'round'; ctx.stroke();"
    )
    return Page(script(body))


@case(
    "Canvas 2D strokes (M19 step 2b, ADR 0052): 1,000,000 one-segment subpaths stroked "
    "with round caps, dashed, and as hairlines, and a closed dashed path of 1,000,000 "
    "segments of 0.01 px (the outline keeps up to 2 Mi points; the work counts in the task's "
    "budget)",
    time_limit_s=40,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_stroke_million_subpaths() -> Page:
    body = (
        "cv.width = 480; cv.height = 300; ctx.beginPath();"
        "for (let i = 0; i < 1000000; i++) { const x = (i * 7) % 480, y = (i * 13) % 300;"
        " ctx.moveTo(x, y); ctx.lineTo(x + 3, y + 1); }"
        "ctx.lineWidth = 3; ctx.lineCap = 'round'; ctx.stroke();"
        "ctx.setLineDash([1, 1]); ctx.stroke(); ctx.lineWidth = 1; ctx.stroke();"
        "ctx.beginPath(); ctx.moveTo(100, 100);"
        "for (let i = 0; i < 1000000; i++) ctx.lineTo(100 + (i % 2) * 0.01, 100 + i * 1e-4);"
        "ctx.closePath(); ctx.lineWidth = 2; ctx.setLineDash([0.02, 0.01]); ctx.stroke();"
        "ctx.lineCap = 'butt'; ctx.stroke();"
    )
    return Page(script(body))


@case(
    "Canvas 2D strokes (M19 step 2b, ADR 0052): 80 canvases each with a dash list of "
    "1,000,000 entries, and 10 saved states of one canvas each with its own list (720 MB "
    "as float64): the lists count in the document's 512 MiB, a list past it is ignored "
    "(the script's conversion of a list takes about 35 ms, so the case stays under the task "
    "limit of 5 s)",
    time_limit_s=20,
    swb_args=JS,
    expect_log=("hold too much memory", "canvas done"),
)
def canvas_stroke_many_dash_lists() -> Page:
    body = (
        "const big = new Float64Array(1000000).fill(2); const keep = [];"
        "for (let i = 0; i < 80; i++) {"
        " const x = document.createElement('canvas').getContext('2d');"
        " x.setLineDash(big); keep.push(x); }"
        "for (let i = 0; i < 10; i++) { ctx.setLineDash(big); ctx.save(); }"
        "ctx.beginPath(); ctx.moveTo(0, 5); ctx.lineTo(300, 5); ctx.stroke();"
        "const last = keep[keep.length - 1].getLineDash().length;"
    )
    return Page(script(body, "last"))


@case(
    "Canvas 2D strokes (M19 step 2c, ADR 0052): 16 canvases, each with 2,100,000 calls of "
    "`quadraticCurveTo` that make one-step curves: the curve spans count against the 2 Mi "
    "points of a path (6 each), so a path holds about 300,000 of them (32 MiB), not 2 Mi "
    "(185 MB of spans each); one is stroked, dashed",
    time_limit_s=40,
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_stroke_curve_spans() -> Page:
    body = (
        "const keep = [];"
        "for (let k = 0; k < 16; k++) {"
        " const x = document.createElement('canvas').getContext('2d'); x.canvas.width = 64;"
        " x.canvas.height = 64; x.beginPath(); x.moveTo(0, 0);"
        " for (let i = 0; i < 2100000; i++) {"
        "  const v = i % 60; x.quadraticCurveTo(v + 1, 1, v + 2, 2); }"
        " keep.push(x); }"
        "const last = keep[15]; last.lineWidth = 2; last.setLineDash([3, 2]); last.stroke();"
    )
    return Page(script(body))


@case(
    "Canvas 2D strokes (M19 step 2, ADR 0052): NaN and infinite arguments to the line "
    "members, setLineDash, strokeRect, the path calls and the transform before stroke(), a "
    "singular transform, and stroke(null) (a TypeError)",
    swb_args=JS,
    expect_log="canvas done",
)
def canvas_stroke_bad_numbers() -> Page:
    body = (
        "const bad = [NaN, Infinity, -Infinity, -1, 0, 1e308, -1e308, 5e-324];"
        "let errors = 0;"
        "for (let i = 0; i < 20000; i++) {"
        " const a = bad[i % bad.length], b = bad[(i * 3 + 1) % bad.length];"
        " ctx.lineWidth = a; ctx.miterLimit = b; ctx.lineDashOffset = a;"
        " try { ctx.setLineDash([a, b, 1]); } catch (e) { errors++; }"
        " ctx.setTransform(a, 0, 0, b, a, b);"
        " ctx.beginPath(); ctx.moveTo(a, 5); ctx.lineTo(50, b); ctx.arc(a, b, 3, a, b);"
        " ctx.stroke(); ctx.strokeRect(a, b, a, b); ctx.strokeRect(5, 5, a, 50);"
        " ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.scale(0, a); ctx.stroke();"
        " ctx.resetTransform();"
        " try { ctx.stroke(null); } catch (e) { errors++; } }"
    )
    return Page(script(body, "errors"))
