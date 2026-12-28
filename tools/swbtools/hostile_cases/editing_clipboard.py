"""Motion, the clipboard and compositions in editable content (ADR 0073 sections 10 to 12,
M27 step 6): `Selection.modify` 100,000 times in a host of 100,000 elements, a paste of 10 MB of
markup and of 50,000 nested elements, `copy` listeners that put 100 MB in a `DataTransfer`, 100,000
types in a `DataTransfer`, 20,000 steps of each granularity in a paragraph of 1 MB, and
a composition with 100,000 updates. The input comes from `--steps` (a click is the user's
action that `execCommand('copy')` needs; `Control+v` pastes what the page's clipboard has; `ime`
steps drive the composition, with `repeat` for the updates)."""

import json

from swbtools.hostile_cases.core import Page, case, doc, steps_args, virtual_run

COPY_SCRIPT = (
    "<button id=b>b</button><script>const h = document.getElementById('h'); "
    "document.addEventListener('copy', (e) => { e.clipboardData.setData('text/plain', 'plain'); "
    "e.clipboardData.setData('text/html', MARKUP()); e.preventDefault(); "
    "console.warn('editing copied ' + e.clipboardData.getData('text/html').length); }); "
    "document.getElementById('b').onclick = () => document.execCommand('copy'); "
    "h.addEventListener('input', () => "
    "console.warn('editing pasted ' + h.querySelectorAll('*').length));</script>"
)


def paste_page(markup: str) -> Page:
    script = COPY_SCRIPT.replace("MARKUP()", markup)
    return Page(doc("<div id=h contenteditable><p>start</p></div>" + script))


PASTE_STEPS = [{"click": "#b"}, {"focus": "#h"}, {"key": "Control+v"}, {"wait": 100}]


@case(
    "100,000 calls of `Selection.modify` (the five granularities in turn) in an editing host "
    "with 100,000 paragraphs in 100 groups (ADR 0073 section 10): a step reads the paragraph "
    "of the selection and the line of the caret, and the layout finds the paragraph among the "
    "siblings of its ancestors (a host with all 100,000 in one parent takes 0.3 ms a step)",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing modified 100000",
)
def editing_modify_100000_times_in_100000_elements_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); "
        "h.innerHTML = ('<div>' + '<p>ab cd <b>ef</b></p>'.repeat(1000) + '</div>').repeat(100); "
        "h.focus(); const s = getSelection(); s.collapse(h.firstChild.firstChild.firstChild, 0); "
        "const g = ['character', 'word', 'line', 'paragraph', 'lineboundary']; let n = 0; "
        "function next() { for (let j = 0; j < 1000; j++, n++) { const i = n; "
        "s.modify(i % 7 === 0 ? 'extend' : 'move', i % 11 === 0 ? 'backward' : 'forward', "
        "g[i % 5]); } "
        "if (n < 100000) setTimeout(next); else console.warn('editing modified ' + n); } "
        "next();</script>"
    )
    return Page(doc("<div id=h contenteditable></div>" + script))


@case(
    "20,000 calls of `Selection.modify` of each granularity (character, word, line, paragraph, "
    "lineboundary) in one paragraph of 1 MB in an editing host (ADR 0073 section 10): a step "
    "costs time in proportion to the text of its paragraph, so the loop ends at the time limit "
    "of the task (5 s), and the page stays alive (the log line after the loop is no longer "
    "reached; the limit is the expected end)",
    swb_args=("--js",),
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="the time limit was exceeded",
)
def editing_modify_20000_times_in_one_paragraph_of_1_mb_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); "
        "h.firstChild.firstChild.textContent = 'ab cd '.repeat(170000); "
        "h.focus(); const s = getSelection(); s.collapse(h.firstChild.firstChild, 0); "
        "for (const g of ['character', 'word', 'line', 'paragraph', 'lineboundary']) "
        "for (let i = 0; i < 20000; i++) s.modify('move', 'forward', g); "
        "console.warn('editing modified in one paragraph');</script>"
    )
    return Page(doc("<div id=h contenteditable><p>x</p></div>" + script))


@case(
    "100,000 distinct types set on the `DataTransfer` of a `copy` event (ADR 0073 section 11): "
    "each `setData` looked at all the types before (quadratic; Chromium 148 takes 175 s for "
    "100,000), so a `DataTransfer` takes 1,024 types at most and the loop is short",
    swb_args=steps_args([{"click": "#b"}, {"wait": 100}]),
    time_limit_s=20,
    rss_limit_mib=1024,
    expect_log="editing types 1024",
)
def editing_data_transfer_100000_types_js_on() -> Page:
    script = (
        "<button id=b>b</button><script>document.addEventListener('copy', (e) => { "
        "for (let i = 0; i < 100000; i++) e.clipboardData.setData('t/' + i, 'v'); "
        "e.preventDefault(); console.warn('editing types ' + e.clipboardData.types.length); }); "
        "document.getElementById('b').onclick = () => document.execCommand('copy');</script>"
    )
    return Page(doc("<div id=h contenteditable>text</div>" + script))


@case(
    "A paste of 10 MB of markup into an editing host (ADR 0073 section 11): the cleaning reads "
    "it once, and the page does not take it twice or more",
    swb_args=steps_args(PASTE_STEPS),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing pasted",
)
def editing_paste_10_mb_of_markup_js_on() -> Page:
    return paste_page("('<p>' + 'x'.repeat(100) + '</p>').repeat(95000)")


@case(
    "A paste of 50,000 nested elements (ADR 0073 section 11): the cleaning and the edit do not "
    "recurse to the depth of the markup",
    swb_args=steps_args(PASTE_STEPS),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing pasted",
)
def editing_paste_50000_nested_elements_js_on() -> Page:
    return paste_page("'<b>'.repeat(50000) + 'x'")


@case(
    "`copy` listeners that put 100 MB in a `DataTransfer`, as text and as markup (ADR 0073 "
    "section 11): the object takes 32 MiB and no more, and the clipboard of the window gets "
    "no more than that",
    swb_args=steps_args([{"click": "#b"}, {"wait": 100}]),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing copied",
)
def editing_copy_listeners_set_100_mb_js_on() -> Page:
    script = (
        "<button id=b>b</button><script>const big = 'x'.repeat(100 << 20); "
        "document.addEventListener('copy', (e) => { "
        "for (let i = 0; i < 4; i++) { e.clipboardData.setData('text/plain', big); "
        "e.clipboardData.setData('text/html', big); e.clipboardData.setData('x/' + i, big); } "
        "e.preventDefault(); console.warn('editing copied ' + e.clipboardData.types.length); }); "
        "document.getElementById('b').onclick = () => document.execCommand('copy');</script>"
    )
    return Page(doc("<div id=h contenteditable>text</div>" + script))


@case(
    "A composition with 100,000 updates in an editing host and its commit (ADR 0073 section "
    "12): each update replaces the text of the one before, with its events",
    swb_args=(
        "--js",
        "--steps="
        + json.dumps(
            [
                {"focus": "#h"},
                {"ime": "set:abcdefghij{n}", "repeat": 100000},
                {"ime": "commit:xyz"},
                {"wait": 100},
            ]
        ),
    ),
    time_limit_s=40,
    rss_limit_mib=1024,
    expect_log="editing composed",
)
def editing_composition_with_100000_updates_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); let n = 0; "
        "h.addEventListener('compositionupdate', () => n++); "
        "h.addEventListener('compositionend', () => "
        "console.warn('editing composed ' + n + ' ' + h.textContent));</script>"
    )
    return Page(doc("<div id=h contenteditable><p>start</p></div>" + script))
