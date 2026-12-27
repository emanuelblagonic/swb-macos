"""The fonts of scripts (M26 step 4, ADR 0051 section 13): `new FontFace()`, `document.fonts`
with the faces that scripts add, buffers as sources, `load()` in loops and a set that changes
while text lays out. The cases are in a file of their own because the exit tests pin the cases
of the older files. Each case logs a line that starts with `m26 fonts`, which the case expects:
the script ran to its end, and the limits (faces, bytes) ended the calls that went over them
with a failed face or an exception."""

import base64

from swbtools.hostile_cases.core import JS, Page, case, doc, web_font


def _font_script() -> str:
    """A script that makes `font`, the bytes of the test font, from base64 (a page of a file
    cannot fetch)."""
    data = base64.b64encode(web_font()).decode()
    return f"const font = Uint8Array.from(atob('{data}'), c => c.charCodeAt(0)).buffer; "


_HELPERS = (
    "const T = (label, f) => { try { f(); return label + ': ok'; } "
    "catch (e) { return label + ': ' + e.name; } }; "
)


@case(
    "A script that makes 10,000 faces with URL sources, adds all of them to `document.fonts` "
    "and uses each family in text, with JavaScript on: the engine takes at most 4,096 faces "
    "per document; the others have the status `error` (ADR 0051 section 13)",
    expect_log="m26 fonts many",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=1536,
)
def font_faces_10000_faces_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const S = document.fonts; const faces = []; "
        "for (let i = 0; i < 10000; i++) { "
        "const f = new FontFace('F' + i, 'url(f.ttf?' + i + ')'); "
        "f.loaded.catch(() => {}); faces.push(f); S.add(f); } "
        "let html = ''; for (let i = 0; i < 10000; i += 7) "
        "html += '<span style=\"font-family:F' + i + '\">ab</span>'; "
        "document.getElementById('t').innerHTML = html; document.body.offsetWidth; "
        "const failed = faces.filter(f => f.status === 'error').length; "
        "console.warn('m26 fonts many', S.size, failed);</script>"
    )
    return Page(doc("<p id=t></p>" + script), {"f.ttf": web_font()})


@case(
    "A script that makes valid fonts of 30 MB each from buffers that it builds in pieces of "
    "1 MB (the font file and padding), 12 faces and 360 MB in all, and adds them to "
    "`document.fonts`, with JavaScript on: the buffers of faces count against a limit of 256 "
    "MiB per document; faces over it fail, and the page goes on (ADR 0051 section 13)",
    expect_log="m26 fonts buffers",
    swb_args=JS,
    time_limit_s=40,
    rss_limit_mib=2048,
)
def font_faces_300_mib_in_pieces_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const S = document.fonts; " + _font_script() + "{ const out = []; "
        "for (let n = 0; n < 12; n++) { const big = new Uint8Array(30 << 20); "
        "big.set(new Uint8Array(font)); "
        "for (let off = font.byteLength; off < big.length; off += 1 << 20) big.fill(n, off, "
        "Math.min(big.length, off + (1 << 20))); "
        "try { const f = new FontFace('B' + n, big); f.loaded.catch(() => {}); S.add(f); "
        "out.push(f.status); } catch (e) { out.push(e.name); } } "
        "console.warn('m26 fonts buffers', out.join(','), S.size); }</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that gives `new FontFace()` buffers that are no font (1 MB of zeros, 1 MB of "
    "text, a buffer of 1 byte, a detached buffer, a view with an offset past the end of the "
    "data) 2,000 times each and adds the failed faces to the set, with JavaScript on: each "
    "gives a face with the status `error`, and the set holds them without a crash "
    "(ADR 0051 section 13)",
    expect_log="m26 fonts bad",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=1536,
)
def font_faces_buffers_that_are_no_font_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const S = document.fonts; const out = []; "
        "const zeros = new Uint8Array(1 << 20); "
        "const text = new TextEncoder().encode('not a font '.repeat(100000)); "
        "let errors = 0, other = 0; "
        "for (let i = 0; i < 2000; i++) { for (const data of [zeros, text, new Uint8Array(1), "
        "new Uint8Array(zeros.buffer, 100, 10)]) { "
        "const f = new FontFace('X' + i, data); f.loaded.catch(() => {}); "
        "if (f.status === 'error') errors++; else other++; if (i % 100 === 0) S.add(f); } } "
        "const detached = new ArrayBuffer(16); structuredClone(detached, {transfer: [detached]}); "
        "out.push(T('detached', () => { const f = new FontFace('D', detached); "
        "f.loaded.catch(() => {}); })); "
        "console.warn('m26 fonts bad', errors, other, S.size, out.join(' '));</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that calls `load()` of the faces and of the set 100,000 times each (a face of a "
    "URL, a missing file, a face of a buffer and a font string that matches nothing), without "
    "waiting for the promises, with JavaScript on: the calls that wait have a limit and "
    "the others settle (ADR 0051 section 13)",
    expect_log="m26 fonts loads",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=1536,
)
def font_faces_load_in_a_loop_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const S = document.fonts; "
        "const a = new FontFace('A', 'url(f.ttf)'), b = new FontFace('B', 'url(gone.ttf)'); "
        "S.add(a); S.add(b); let n = 0, rejected = 0; "
        "const count = p => p.then(() => n++, () => rejected++); "
        "for (let i = 0; i < 100000; i++) { count(a.load()); count(b.load()); "
        "count(S.load('16px A')); count(S.load('16px B')); count(S.load('16px Nope')); "
        "S.check('16px A'); } "
        "console.warn('m26 fonts loads', S.size); "
        "setTimeout(() => console.warn('m26 fonts loads settled', n > 0, rejected > 0), 500);"
        "</script>"
    )
    return Page(doc("<p style='font-family:A'>text</p>" + script), {"f.ttf": web_font()})


@case(
    "A script that adds, deletes and changes the family, the range and the weight of 500 faces "
    "in a loop of 5,000 rounds while it reads the width of text that uses them, and iterates "
    "the set while it changes it, with JavaScript on: the set and the matching stay "
    "consistent and the work is bounded (ADR 0051 section 13)",
    expect_log="m26 fonts churn",
    swb_args=JS,
    time_limit_s=40,
    rss_limit_mib=1536,
)
def font_faces_churn_while_text_lays_out_js_on() -> Page:
    script = (
        "<script>"
        + _HELPERS
        + "const S = document.fonts; const p = document.getElementById('p'); "
        + _font_script()
        + "{ const faces = []; for (let i = 0; i < 500; i++) "
        "faces.push(new FontFace('C' + (i % 20), font, {weight: String(100 + (i % 9) * 100)})); "
        "let sum = 0; for (let r = 0; r < 5000; r++) { const f = faces[r % 500]; "
        "if (r % 3 === 0) S.add(f); else if (r % 3 === 1) S.delete(f); "
        "else { f.family = 'C' + (r % 20); T('range', () => { f.unicodeRange = "
        "r % 2 ? 'U+61-7A' : 'U+0-10FFFF'; }); } "
        "p.style.fontFamily = 'C' + (r % 20) + ', serif'; "
        "p.style.fontWeight = 100 + (r % 9) * 100; "
        "sum += p.offsetWidth; if (r % 500 === 0) { let k = 0; "
        "for (const x of S) { S.delete(x); S.add(x); if (++k > 600) break; } } } "
        "S.clear(); console.warn('m26 fonts churn', sum > 0, S.size); }</script>"
    )
    return Page(doc("<p id=p style='font-size:20px'>abc xyz</p>" + script))


@case(
    "A script that adds 1,000 faces of 4 families with URLs on a server that never answers to "
    "`document.fonts` and calls `load('16px F0,F1,F2,F3')` 4,000 times (some with other text), "
    "without waiting for the promises, with JavaScript on: the calls with the same faces share "
    "their list, a call settles when the engine reports a font and not at each new call, and "
    "the calls over the limit of waiting faces reject (review fix of ADR 0051 section 13). The "
    "script runs after the load event, which pending fonts would hold back",
    expect_log="m26 fonts pending",
    swb_args=(*JS, "--settle-ms", "1500"),
    server="never",
    time_limit_s=20,
    rss_limit_mib=1536,
)
def font_faces_many_pending_loads_on_a_stalled_server_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "addEventListener('load', () => setTimeout(() => { "
        "const S = document.fonts; const started = Date.now(); "
        "for (let i = 0; i < 1000; i++) { "
        "const f = new FontFace('F' + (i % 4), 'url(http://127.0.0.1:__PORT__/s.ttf?' + i + ')'); "
        "f.loaded.catch(() => {}); S.add(f); } "
        "let rejected = 0, other = 0; "
        "for (let i = 0; i < 4000; i++) { "
        "S.load('16px F0,F1,F2,F3', i % 10 ? 'a' : 'b' + (i % 7)).then(() => other++, "
        "e => { if (e.name === 'QuotaExceededError') rejected++; else other++; }); } "
        "console.warn('m26 fonts pending', S.size, S.status, Date.now() - started < 10000); "
        "setTimeout(() => console.warn('m26 fonts pending rejected', rejected > 0, other), 100); "
        "}, 0));</script>"
    )
    return Page(doc("<p style='font-family:F0'>text</p>" + script))
