"""Synchronous `XMLHttpRequest` in a window, Blob URLs of subresources and blob images (M25 step 2,
ADR 0065)."""

from swbtools.hostile_cases.core import (
    Page,
    case,
    doc,
)

# JavaScript on, and the event loop runs for a while after the load: the cases look at a timer
# that fires after the script that waited.
JS_SETTLE = ("--js", "--settle-ms", "500")


@case(
    "A loop of 1,000 synchronous XMLHttpRequest calls to a server that never answers, with "
    "JavaScript on: the first send() waits for the time that its task has (5 s), the script "
    "ends there and cannot catch it, and the next script of the page runs (ADR 0065 section 1)",
    server="never",
    swb_args=JS_SETTLE,
    time_limit_s=25,
    expect_log=("has no answer", "alive ok"),
)
def sync_xhr_hung_loop_js_on() -> Page:
    loop = (
        "<script>for (let i = 0; i < 1000; i++) { try { const x = new XMLHttpRequest(); "
        "x.open('GET', 'http://127.0.0.1:__PORT__/x' + i, false); x.send(); } catch (e) {} } "
        "console.warn('loop ended');</script>"
    )
    alive = "<script>setTimeout(() => console.warn('alive ok'), 10);</script>"
    return Page(doc("<p>sync</p>" + loop + alive))


@case(
    "400 synchronous XMLHttpRequest calls to a server that answers after 2 s, with JavaScript "
    "on: the loop ends with the time of its task (5 s) after two answers, and the page stays "
    "usable (ADR 0065 section 1)",
    server="slow",
    swb_args=JS_SETTLE,
    time_limit_s=25,
    expect_log="alive ok",
)
def sync_xhr_slow_server_js_on() -> Page:
    loop = (
        "<script>let n = 0; for (let i = 0; i < 400; i++) { const x = new XMLHttpRequest(); "
        "x.open('GET', 'http://127.0.0.1:__PORT__/s' + i, false); x.send(); n++; }</script>"
    )
    alive = "<script>setTimeout(() => console.warn('alive ok'), 10);</script>"
    return Page(doc("<p>sync</p>" + loop + alive))


@case(
    "2,000 Blob URLs of one blob of 32 MiB, each used by an image and a style sheet and "
    "revoked in a timer, with JavaScript on: the bytes of the requests that wait at the same "
    "time are bounded (256 MiB), the others fail, and the memory stays bounded (ADR 0065 "
    "section 2)",
    swb_args=JS_SETTLE,
    time_limit_s=20,
    rss_limit_mib=1500,
    expect_log=("loads too many bytes of blobs at once", "revoked ok"),
)
def blob_urls_revoked_during_loads_js_on() -> Page:
    script = (
        "<script>const big = new Blob([new Uint8Array(32 << 20)]); const urls = []; "
        "try { for (let i = 0; i < 2000; i++) { const u = URL.createObjectURL(new Blob([big])); "
        "urls.push(u); const img = new Image(); img.src = u; "
        "const l = document.createElement('link'); l.rel = 'stylesheet'; l.href = u; "
        "document.head.append(l); } } catch (e) {} "
        "setTimeout(() => { for (const u of urls) URL.revokeObjectURL(u); "
        "console.warn('revoked ok ' + urls.length); }, 0);</script>"
    )
    return Page(doc("<p>blobs</p>" + script))


@case(
    "A page that shows 300 frames of a camera as images of Blob URLs of 1 MiB of pixels, a "
    "new URL for each frame and the old one revoked, with JavaScript on: an image that "
    "nothing names goes with its pixels, so the memory stays bounded (ADR 0065 section 3)",
    swb_args=("--js", "--settle-ms", "5000"),
    time_limit_s=40,
    rss_limit_mib=700,
    expect_log="churn ok",
)
def blob_images_churn_js_on() -> Page:
    script = (
        "<script>const c = document.createElement('canvas'); c.width = 512; c.height = 512; "
        "const x = c.getContext('2d'); let n = 0; const holder = document.getElementById('h'); "
        "function frame() { x.fillStyle = 'rgb(' + (n * 7 % 256) + ',' + (n * 13 % 256) + ',9)'; "
        "x.fillRect(0, 0, 512, 512); const d = atob(c.toDataURL('image/png').split(',')[1]); "
        "const bytes = Uint8Array.from(d, ch => ch.charCodeAt(0)); "
        "const u = URL.createObjectURL(new Blob([bytes], {type: 'image/png'})); "
        "const i = new Image(); i.onload = () => { holder.replaceChildren(i); "
        "URL.revokeObjectURL(u); if (++n < 300) setTimeout(frame, 0); "
        "else console.warn('churn ok'); }; "
        "i.onerror = () => console.warn('churn error'); i.src = u; } frame();</script>"
    )
    return Page(doc("<div id=h></div>" + script))


@case(
    "A loop of 4 s that makes and revokes the Blob URLs of tiny blobs, with JavaScript on: "
    "the entries that the task revoked are bounded by count as well as by bytes (4,096), so "
    "the memory stays bounded (ADR 0065 section 2)",
    swb_args=JS_SETTLE,
    time_limit_s=25,
    rss_limit_mib=500,
    expect_log=("revoke loop ok", "alive ok"),
)
def blob_urls_tiny_revoke_loop_js_on() -> Page:
    loop = (
        "<script>let n = 0; const end = performance.now() + 4000; "
        "while (performance.now() < end) { "
        "URL.revokeObjectURL(URL.createObjectURL(new Blob(['x']))); n++; } "
        "console.warn('revoke loop ok ' + n);</script>"
    )
    alive = "<script>setTimeout(() => console.warn('alive ok'), 10);</script>"
    return Page(doc("<p>tiny blobs</p>" + loop + alive))
