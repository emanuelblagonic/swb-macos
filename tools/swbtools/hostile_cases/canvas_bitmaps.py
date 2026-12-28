"""ImageBitmap, OffscreenCanvas and SVG images on canvases (M26 step 8b, ADR 0071 sections 8 to
10): `createImageBitmap` 100,000 times without `close()`, a bitmap and a canvas of 65,535 x
65,535, an `OffscreenCanvas` of the largest size in a worker, 12 workers that fill canvases of
8,192 x 8,192, `convertToBlob` in a loop, an SVG image of a million elements drawn 1,000 times,
and SVG images nested in each other. The bytes of bitmaps, patterns and canvases count in the
canvas budget of the document (or of the workers of a page together), and the script heap sees a
share of them, so that the dead ones are collected. Each page reports with `console.warn` that
its script reached its end."""

from swbtools.hostile_cases.core import JS, Page, case, doc, virtual_run

DONE = "console.warn('canvas bitmaps done ' + ({what}));"


def script(body: str, what: str = "1") -> str:
    """A page that runs `body` in an async function (after the load) and reports its end."""
    return doc(
        "<canvas id=c width=64 height=64></canvas><script>"
        "const cv = document.getElementById('c'), ctx = cv.getContext('2d');"
        "ctx.fillStyle = '#f80'; ctx.fillRect(0, 0, 32, 32);"
        "const loaded = (src) => new Promise((ok, no) => {"
        " const i = new Image(); i.onload = () => ok(i); i.onerror = () => no(new Error('x'));"
        " i.src = src; });"
        f"(async () => {{ {body}{DONE.format(what=what)} }})();</script>"
    )


@case(
    "createImageBitmap 100,000 times in a loop without close(), first with the bitmaps held "
    "by their promises, then one at a time with the old ones dropped (ADR 0071 section 8): "
    "the bytes are in the canvas budget, a full budget runs a collection, and a call that "
    "finds no room rejects with an InvalidStateError",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=JS,
    expect_log="canvas bitmaps done",
)
def canvas_bitmaps_create_loop() -> Page:
    body = (
        "let ok = 0, failed = 0;"
        "const held = [];"
        "for (let i = 0; i < 100000; i++)"
        " held.push(createImageBitmap(cv, 0, 0, 64, 64).then(() => ok++, () => failed++));"
        "await Promise.all(held);"
        "const big = ctx.getImageData(0, 0, 64, 64);"
        "for (let i = 0; i < 100000; i++) {"
        " try { await createImageBitmap(big, {resizeWidth: 128, resizeHeight: 128}); ok++; }"
        " catch (e) { failed++; } }"
    )
    return Page(script(body, "[ok, failed].join()"))


@case(
    "A bitmap, a canvas and an ImageData of 65,535 x 65,535 and of 2^32 - 1 by 1 (ADR 0071 "
    "section 8): the sizes are checked against the limits of a bitmap before any allocation, "
    "so createImageBitmap rejects, a context draws nothing and reads transparent black",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=JS,
    expect_log="canvas bitmaps done",
)
def canvas_bitmaps_huge_sizes() -> Page:
    body = (
        "const log = [];"
        "const T = async (f) => { try { await f(); log.push('ok'); }"
        " catch (e) { log.push(e.name); } };"
        "await T(() => createImageBitmap(cv, {resizeWidth: 65535, resizeHeight: 65535}));"
        "await T(() => createImageBitmap(cv, 0, 0, 2147483647, 2147483647));"
        "await T(() => createImageBitmap(cv, {resizeWidth: 4294967295, resizeHeight: 1}));"
        "await T(() => createImageBitmap(cv, -2147483648, -2147483648, 2147483647, 2147483647));"
        "const o = new OffscreenCanvas(65535, 65535); const k = o.getContext('2d');"
        "k.fillRect(0, 0, 100, 100); log.push(k.getImageData(0, 0, 1, 1).data[3]);"
        "await T(() => o.convertToBlob()); await T(() => createImageBitmap(o));"
        "log.push(TT(() => o.transferToImageBitmap()));"
        "const p = new OffscreenCanvas(4294967295, 1); p.getContext('2d').fillRect(0, 0, 1, 1);"
        "for (const c of [o, p]) { c.width = 0; c.width = 65535; c.height = 65535; }"
        "function TT(f) { try { f(); return 'ok'; } catch (e) { return e.name; } }"
        "ctx.createPattern(o, 'repeat');"
    )
    return Page(script(body, "log.join()"))


@case(
    "OffscreenCanvas of the largest size (32,767 x 2,048) in a worker: drawn on, transferred "
    "to an ImageBitmap, converted to a blob, and made again 200 times with the old ones "
    "dropped (ADR 0071 section 8): the worker has a canvas budget of its own, and a full "
    "budget runs a collection",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=virtual_run(8000),
    expect_log="canvas bitmaps done",
)
def canvas_bitmaps_offscreen_in_worker() -> Page:
    worker = (
        "onmessage = async () => {"
        " let ok = 0, failed = 0;"
        " for (let i = 0; i < 200; i++) {"
        "  try { const o = new OffscreenCanvas(32767, 2048); const k = o.getContext('2d');"
        "   k.fillStyle = '#08f'; k.fillRect(0, 0, 5000, 5000);"
        "   if (i % 50 === 0) { const b = o.transferToImageBitmap(); b.close();"
        "    await o.convertToBlob({type: 'image/jpeg'}).catch(() => 0); } ok++; }"
        "  catch (e) { failed++; } }"
        " postMessage(ok + ',' + failed); };"
    )
    body = (
        f"const w = new Worker(URL.createObjectURL(new Blob([{worker!r}])));"
        "w.onmessage = (e) => console.warn('canvas bitmaps done ' + e.data);"
        "w.postMessage(1);"
    )
    return Page(doc(f"<script>{body}</script>"))


@case(
    "12 dedicated workers that each make two filled OffscreenCanvases of 8,192 x 8,192 and keep "
    "them (ADR 0071 section 8): the workers of a page share one canvas budget of 512 MiB, so "
    "that two canvases exist in all and the other calls fail (a worker that the share of the "
    "heaps ends sends an error event); without the shared cap this took 6 GiB for 12 workers",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=virtual_run(8000),
    expect_log="canvas bitmaps done",
)
def canvas_bitmaps_many_workers() -> Page:
    worker = (
        "const held = [];"
        "onmessage = () => {"
        " for (let i = 0; i < 2; i++) {"
        "  try { const o = new OffscreenCanvas(8192, 8192); const k = o.getContext('2d');"
        "   k.fillStyle = '#123'; k.fillRect(0, 0, 8192, 8192);"
        "   if (k.getImageData(0, 0, 1, 1).data[3] === 255) held.push(o); } catch (e) {} }"
        " postMessage(held.length); };"
    )
    body = (
        f"const u = URL.createObjectURL(new Blob([{worker!r}])); let n = 0, made = 0;"
        "const end = () => { if (++n === 12) console.warn('canvas bitmaps done ' + made); };"
        "for (let i = 0; i < 12; i++) { const w = new Worker(u);"
        " w.onmessage = (e) => { made += e.data; end(); }; w.onerror = end;"
        " w.postMessage(1); }"
    )
    return Page(doc(f"<script>{body}</script>"))


@case(
    "convertToBlob 10,000 times in a loop on an OffscreenCanvas of 300 x 150, then 200 awaited "
    "in a row on one of 2,000 x 2,000 (ADR 0071 section 8): each call encodes at once, is "
    "charged to the work of the task, and settles in a later task; past the budget it rejects",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=virtual_run(5000),
    expect_log="canvas bitmaps done",
)
def canvas_bitmaps_convert_to_blob_loop() -> Page:
    body = (
        "const o = new OffscreenCanvas(300, 150); o.getContext('2d').fillRect(0, 0, 100, 100);"
        "let ok = 0, failed = 0; const all = [];"
        "for (let i = 0; i < 10000; i++)"
        " all.push(o.convertToBlob({type: ['image/png', 'image/jpeg', 'image/webp'][i % 3]})"
        ".then(() => ok++, () => failed++));"
        "const p = new OffscreenCanvas(2000, 2000); p.getContext('2d').fillRect(0, 0, 900, 900);"
        "for (let i = 0; i < 200; i++) await p.convertToBlob().then(() => ok++, () => failed++);"
        "await Promise.all(all);"
    )
    return Page(script(body, "[ok, failed].join()"))


SVG_BIG = (
    '\'<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">\''
    ' + \'<rect x="1" y="1" width="2" height="2" fill="red"/>\'.repeat({count})'
    " + '</svg>'"
)


@case(
    "An SVG image of 1,000,000 elements (a file past the limit of 8 MiB of an SVG image: it "
    "does not load, and 1,000 drawImage calls of it throw), and one of 20,000 elements drawn "
    "300 times at different sizes, with a pause every 20 draws, then made a pattern and a "
    "bitmap (ADR 0071 section 9, ADR 0011): the renderings that a canvas asks for are bounded "
    "by the size (8 Mpx), and the script by the time of its task",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=virtual_run(60000),
    expect_log=("canvas bitmaps done", "cannot decode SVG image: larger than"),
)
def canvas_bitmaps_svg_many_elements() -> Page:
    body = (
        "let drawn = 0, broken = 0;"
        "const pause = () => new Promise((r) => setTimeout(r, 0));"
        f"for (const [text, count] of [[{SVG_BIG.format(count=1_000_000)}, 1000],"
        f" [{SVG_BIG.format(count=20_000)}, 150]]) {{"
        " const url = URL.createObjectURL(new Blob([text], {type: 'image/svg+xml'}));"
        " let img; try { img = await loaded(url); } catch (e) { img = new Image(); img.src = url; }"
        " for (let i = 0; i < count; i++) {"
        "  try { ctx.drawImage(img, 0, 0, 20 + i % 500, 20 + (i * 7) % 500); drawn++; }"
        "  catch (e) { broken++; }"
        "  if (i % 20 === 19) await pause(); }"
        " try { ctx.createPattern(img, 'repeat'); await createImageBitmap(img); } catch (e) {}"
        "}"
    )
    return Page(script(body, "[drawn, broken].join()"))


@case(
    "SVG images nested in each other as data: URLs, 30 deep, drawn on a canvas 20 times and "
    "made a bitmap (ADR 0071 section 9): the number of elements that the images of one file "
    "expand to is bounded (ADR 0011), the inner images are left out",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=virtual_run(10000),
    expect_log=("canvas bitmaps done", "too many elements or path segments"),
)
def canvas_bitmaps_svg_nested() -> Page:
    body = (
        'let svg = \'<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50">'
        '<rect width="50" height="50" fill="red"/></svg>\';'
        'for (let i = 0; i < 30; i++) svg = \'<svg xmlns="http://www.w3.org/2000/svg" '
        'width="50" height="50"><image width="50" height="50" href="data:image/svg+xml;'
        "base64,' + btoa(svg) + '\"/></svg>';"
        "let drawn = 0;"
        "try { const img = await loaded('data:image/svg+xml;base64,' + btoa(svg));"
        " for (let i = 0; i < 20; i++) { ctx.drawImage(img, 0, 0, 10 + i, 10 + i); drawn++; }"
        " await createImageBitmap(img); } catch (e) {}"
    )
    return Page(script(body, "drawn"))
