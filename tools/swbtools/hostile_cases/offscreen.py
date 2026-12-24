"""Canvases in messages and in workers (ADR 0183 section 3): `transferControlToOffscreen()`,
an `OffscreenCanvas` in a transfer list, the frames of a canvas in a worker for its placeholder
element, and `requestAnimationFrame` in a worker. The cases run in real time: the page counts
its own timers while the workers draw, and reports `offscreen done alive` when its timers went
on. The cases of WebGL in a worker are in `webgl.py`."""

import json

from swbtools.hostile_cases.core import Page, case, doc, real_run

SETUP = (
    "const mk = (source) => new Worker(URL.createObjectURL(new Blob([source])));"
    "let ticks = 0; setInterval(() => ticks++, 10);"
    "const report = (ms, what) => setTimeout(() => console.warn('offscreen done '"
    " + (ticks > 20 ? 'alive ' : 'late ') + what()), ms);"
    "const placeholder = (w, h) => { const c = document.createElement('canvas');"
    " c.width = w; c.height = h; document.body.append(c); return c; };"
    "const busy = (ms) => { const end = performance.now() + ms;"
    " while (performance.now() < end); };"
)


def page(script: str) -> Page:
    """A page with `SETUP` and `script`."""
    return Page(doc(f"<p>canvases</p><script>{SETUP}{script}</script>"))


DRAW_AND_RESIZE = (
    "const all = []; let n = 0;"
    "onmessage = (e) => { all.push([e.data, e.data.getContext('2d')]); };"
    "const frame = () => { for (const [c, x] of all) {"
    " c.width = 1 + (n * 977) % 2048; c.height = 1 + (n * 613) % 2048; n++;"
    " x.fillStyle = 'rgb(' + (n % 255) + ', 0, 0)'; x.fillRect(0, 0, c.width, c.height); }"
    " requestAnimationFrame(frame); };"
    "requestAnimationFrame(frame);"
)


@case(
    "8 workers, each with 4 canvases of placeholder elements, that give each canvas a new size "
    "of up to 2048 by 2048 and new pixels in every animation frame, while the page's thread "
    "is busy for 0.4 s at a time (ADR 0183 section 3): a link holds one frame, the page takes "
    "the newest when it can, and its timers go on",
    time_limit_s=15,
    swb_args=real_run(3000),
    expect_log="offscreen done alive",
)
def offscreen_frame_floods() -> Page:
    return page(
        f"const source = {json.dumps(DRAW_AND_RESIZE)};"
        "for (let i = 0; i < 8; i++) { const w = mk(source);"
        " for (let j = 0; j < 4; j++) { const o = placeholder(40, 40).transferControlToOffscreen();"
        " w.postMessage(o, [o]); } }"
        "let rounds = 0; const hold = () => { busy(400); if (++rounds < 4) setTimeout(hold, 50); };"
        "setTimeout(hold, 300);"
        "report(2600, () => document.querySelectorAll('canvas').length);"
    )


FILL_AND_CLOSE = (
    "const all = [];"
    "onmessage = (e) => { if (e.data !== 'go') { all.push(e.data); return; }"
    " for (const c of all) { c.width = 2048; c.height = 2048;"
    " const x = c.getContext('2d'); x.fillStyle = 'rgb(0, 0, 255)'; x.fillRect(0, 0, 1, 1); }"
    # The frames go at the end of the next rendering update; the worker ends after it.
    " requestAnimationFrame(() => requestAnimationFrame(() => close())); };"
)


@case(
    "8 workers that each make 30 canvases 2048 by 2048 (16 MiB each, 480 MiB for a worker), "
    "draw on them and end after their frames went, while the page's thread is busy and takes "
    "no frame: the frames that wait for their elements have a limit of 512 MiB for a document "
    "(ADR 0183 section 3), and the frames past it come without pixels",
    time_limit_s=20,
    swb_args=real_run(4000),
    expect_log=("frames that wait for their elements", "offscreen done alive"),
)
def offscreen_frames_past_the_limit() -> Page:
    return page(
        f"const source = {json.dumps(FILL_AND_CLOSE)};"
        "for (let i = 0; i < 8; i++) { const w = mk(source);"
        " for (let j = 0; j < 30; j++) {"
        " const o = placeholder(1, 1).transferControlToOffscreen(); w.postMessage(o, [o]); }"
        " w.postMessage('go'); }"
        # The page takes no frame while the workers fill the links.
        "setTimeout(() => { busy(900); setTimeout(() => busy(900), 0); }, 100);"
        "report(3200, () => document.querySelectorAll('canvas[width=\"2048\"]').length);"
    )


@case(
    "Transfers without end (ADR 0183 section 3): one canvas moved 100,000 times with "
    "`structuredClone()`, 20,000 canvases in one transfer list, 5,000 elements that give "
    "their control away and whose canvases are dropped or detached, a canvas that goes to a "
    "worker and back 2,000 times, and every member of detached canvases: no canvas keeps "
    "memory after its transfer, and the page's timers go on",
    time_limit_s=20,
    swb_args=real_run(4000),
    expect_log="offscreen done alive",
)
def offscreen_transfer_loops() -> Page:
    return page(
        "const quiet = (f) => { try { return f(); } catch (e) { return e.name; } };"
        "let o = new OffscreenCanvas(4096, 4096); const dead = [];"
        "for (let i = 0; i < 100000; i++) { const next = structuredClone(o, {transfer: [o]});"
        " if (i % 1000 === 0) dead.push(o); o = next; }"
        "const many = []; for (let i = 0; i < 20000; i++) many.push(new OffscreenCanvas(64, 64));"
        "const moved = structuredClone(many, {transfer: many});"
        "quiet(() => structuredClone(many, {transfer: many}));"
        "quiet(() => structuredClone(moved, {transfer: moved.concat(moved)}));"
        "for (let i = 0; i < 5000; i++) { const c = document.createElement('canvas');"
        " c.width = 2048; c.height = 2048; const t = c.transferControlToOffscreen();"
        " quiet(() => c.transferControlToOffscreen()); quiet(() => c.getContext('2d'));"
        " quiet(() => { c.width = 1e9; }); c.setAttribute('width', '99999999');"
        " if (i % 2) structuredClone(1, {transfer: [t]}); }"
        "for (const d of dead) { quiet(() => d.getContext('2d'));"
        " quiet(() => d.getContext('webgl'));"
        " quiet(() => d.transferToImageBitmap()); d.convertToBlob().catch(() => {});"
        " d.width = 4e9; d.height = 1e15; quiet(() => createImageBitmap(d).catch(() => {}));"
        " quiet(() => new OffscreenCanvas(1, 1).getContext('2d').drawImage(d, 0, 0)); }"
        "const w = mk('onmessage = (e) => postMessage(e.data, [e.data]);'); let trips = 0;"
        "const p = placeholder(64, 64).transferControlToOffscreen();"
        "w.onmessage = (e) => { if (++trips < 2000) w.postMessage(e.data, [e.data]); };"
        "w.postMessage(p, [p]);"
        "report(3200, () => trips);"
    )


CALLBACK_FLOOD = (
    "let n = 0; const more = () => { n++; requestAnimationFrame(more); };"
    "for (let i = 0; i < 100000; i++) requestAnimationFrame(more);"
    "for (let i = 0; i < 100000; i++) cancelAnimationFrame(requestAnimationFrame(more));"
    "onmessage = () => postMessage(n);"
)

ENDLESS_CALLBACK = (
    "onmessage = (e) => { const x = e.data.getContext('2d');"
    " requestAnimationFrame(() => { for (;;) x.fillRect(0, 0, 8, 8); }); };"
)

FRAMES_AND_TASKS = (
    "onmessage = (e) => { const x = e.data.getContext('2d'); let frames = 0;"
    " const frame = () => { frames++; x.fillRect(0, 0, 8, 8); requestAnimationFrame(frame); };"
    " requestAnimationFrame(frame);"
    " const again = () => setTimeout(again, 0);"
    " setTimeout(() => postMessage(frames), 1500); for (let i = 0; i < 100; i++) again(); };"
)


@case(
    "`requestAnimationFrame` in workers (ADR 0183 section 3): a worker with 100,000 callbacks "
    "that each ask for the next frame, a callback that never returns (`terminate()` ends its "
    "worker), and a worker that always has 100 timers due: its frames still come, and the "
    "page's timers go on",
    time_limit_s=20,
    swb_args=real_run(4000),
    expect_log="offscreen done alive",
    forbid_log="offscreen done alive 0 ",
)
def offscreen_worker_frame_callbacks() -> Page:
    return page(
        f"const flood = mk({json.dumps(CALLBACK_FLOOD)}); let calls = 0, frames = 0;"
        "flood.onmessage = (e) => { calls = e.data; };"
        f"const endless = mk({json.dumps(ENDLESS_CALLBACK)});"
        "const a = placeholder(8, 8).transferControlToOffscreen(); endless.postMessage(a, [a]);"
        f"const tasks = mk({json.dumps(FRAMES_AND_TASKS)});"
        "tasks.onmessage = (e) => { frames = e.data; tasks.terminate(); };"
        "const b = placeholder(8, 8).transferControlToOffscreen(); tasks.postMessage(b, [b]);"
        "setTimeout(() => flood.postMessage(0), 1500);"
        "setTimeout(() => { endless.terminate(); flood.terminate(); }, 2500);"
        "report(3200, () => frames + ' ' + (calls > 100000));"
    )
