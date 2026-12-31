"""The declarative shadow roots and the view members of M26 step 6 (ADR 0036 section 10):
`setHTMLUnsafe()`, `getHTML()`, `Document.parseHTMLUnsafe()`, `caretPositionFromPoint()`,
`checkVisibility()` and the `x` and `y` of images. The cases are in a file of their own because
the exit tests pin the cases of the older files. Each case logs a line that starts with
`m26 roots`, which the case expects."""

from swbtools.hostile_cases.core import Page, case, doc

_JS = ("--js", "--settle-ms", "1500")


@case(
    "A script that sets 100,000 nested `<div><template shadowrootmode=open>` with "
    "`setHTMLUnsafe()` (and again with `Document.parseHTMLUnsafe()`) and counts the roots: the "
    "pass over the parsed tree is iterative and each node is visited once, so the page ends "
    "in seconds (ADR 0036 section 10)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="m26 roots nested",
    swb_args=_JS,
)
def roots_100000_nested_templates() -> Page:
    script = (
        "<script>const n = 100000; "
        "const markup = '<div><template shadowrootmode=open>'.repeat(n) + 'x'; "
        "const host = document.createElement('div'); document.body.append(host); "
        "host.setHTMLUnsafe(markup); "
        "let roots = 0, at = host.firstElementChild; "
        "while (at && at.shadowRoot) { roots++; at = at.shadowRoot.firstElementChild; } "
        "const d = Document.parseHTMLUnsafe(markup); "
        "let parsed = 0, p = d.body.firstElementChild; "
        "while (p && p.shadowRoot) { parsed++; p = p.shadowRoot.firstElementChild; } "
        "console.warn('m26 roots nested', roots > 0, parsed > 0);</script>"
    )
    return Page(doc(script))


@case(
    "A page with 100,000 nested `<div><template shadowrootmode=open>` and 100,000 hosts beside "
    "each other: the parser stops to make roots at a depth of 1,024 through the hosts, and the "
    "page ends in seconds; a script counts the roots (ADR 0205)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="page roots nested",
    swb_args=_JS,
)
def roots_of_the_parser_nested_and_many() -> Page:
    many = "<div><template shadowrootmode=open><i>a</i></template></div>" * 100000
    nested = "<div id=n><template shadowrootmode=open>" * 100000
    script = (
        "<script>addEventListener('load', () => { "
        "let roots = 0, at = document.querySelector('#n'); "
        "while (at && at.shadowRoot) { roots++; at = at.shadowRoot.firstElementChild; } "
        "console.warn('page roots nested', roots > 0); });</script>"
    )
    return Page(doc(many + script + nested + "x"))


@case(
    "A script that calls `setHTMLUnsafe()` 2,000 times on a tree of 20,000 elements (each call "
    "replaces the children of one element with markup that has declarative roots) and "
    "`getHTML({serializableShadowRoots: true})` of the whole tree 20 times: each call costs "
    "what its markup costs, not what the tree costs (ADR 0036 section 10)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="m26 roots loop",
    swb_args=_JS,
)
def roots_set_html_unsafe_loop_on_large_tree() -> Page:
    script = (
        "<script>const root = document.createElement('div'); document.body.append(root); "
        "for (let i = 0; i < 20000; i++) { const e = document.createElement('section'); "
        "e.id = 's' + i; e.textContent = 't' + i; root.append(e); } "
        "let roots = 0; "
        "for (let i = 0; i < 2000; i++) { const e = root.children[(i * 7) % 20000]; "
        "e.setHTMLUnsafe('<p>a</p><div><template shadowrootmode=open shadowrootserializable>"
        "<slot></slot><i>b</i></template>c</div>'); "
        "if (e.lastElementChild.shadowRoot) roots++; } "
        "let length = 0; "
        "for (let i = 0; i < 20; i++) "
        "length += root.getHTML({serializableShadowRoots: true}).length; "
        "console.warn('m26 roots loop', roots, length > 0);</script>"
    )
    return Page(doc(script))


@case(
    "A script that makes 20,000 nested serializable shadow roots (each host in the root of the "
    "one above) and takes `getHTML()` with `serializableShadowRoots` and with all of the "
    "roots in `shadowRoots`, 5 times each: the serializer walks without recursion and the "
    "string has a size that is linear in the tree (ADR 0036 section 10)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="m26 roots serialize",
    swb_args=_JS,
)
def roots_get_html_deep_tree_with_roots() -> Page:
    script = (
        "<script>const outer = document.createElement('div'); const roots = []; let host = outer; "
        "for (let i = 0; i < 20000; i++) { "
        "const s = host.attachShadow({mode: 'open', serializable: true}); roots.push(s); "
        "const next = document.createElement('div'); s.append(next); host = next; } "
        "let length = 0; "
        "for (let i = 0; i < 5; i++) { "
        "length += outer.getHTML({serializableShadowRoots: true}).length; "
        "length += outer.getHTML({shadowRoots: roots}).length; "
        "length += outer.getHTML().length; } "
        "console.warn('m26 roots serialize', length > 0);</script>"
    )
    return Page(doc(script))


@case(
    "A page of 30,000 paragraphs and spans and 20 images: a script that calls "
    "`document.caretPositionFromPoint()` and `caretRangeFromPoint()` 400 times at points all "
    "over the viewport (each call is a hit test, which costs what `elementFromPoint()` costs: "
    "1.4 ms on this page), reads `getClientRect()` of the positions, and `checkVisibility()` "
    "and the `x` of images 8,000 times: each call is one query and the page goes on (ADR "
    "0036 section 10)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="m26 roots view",
    swb_args=_JS,
)
def roots_view_members_loop_on_large_page() -> Page:
    script = (
        "<script>const root = document.getElementById('big'); "
        "for (let i = 0; i < 20000; i++) { const p = document.createElement('p'); "
        "p.textContent = 'line ' + i + ' of the page with some words in it'; root.append(p); } "
        "for (let i = 0; i < 10000; i++) { const s = document.createElement('span'); "
        "s.style.opacity = i % 5 ? '1' : '0'; root.append(s); } "
        "for (let i = 0; i < 20; i++) { const m = document.createElement('img'); "
        "m.width = 4; m.height = 4; m.id = 'i' + i; root.append(m); } "
        "let seen = 0, rects = 0, visible = 0, places = 0; "
        # The script runs in one task: 400 caret rounds and 8,000 visibility checks keep it
        # well below the task limit of 5 s also on a busy machine (M26 step 6 review).
        "for (let i = 0; i < 400; i++) { const x = (i * 37) % 800, y = (i * 11) % 600; "
        "if (document.caretPositionFromPoint(x, y)) seen++; "
        "if (document.caretRangeFromPoint(x, y)) seen++; "
        "if (i % 50 === 0) { const q = document.caretPositionFromPoint(x, y); "
        "if (q && q.getClientRect()) rects++; } } "
        "for (let i = 0; i < 8000; i++) { "
        "const e = root.children[(i * 13) % root.children.length]; "
        "if (e.checkVisibility({checkOpacity: true})) visible++; "
        "places += document.getElementById('i' + (i % 20)).x; } "
        "console.warn('m26 roots view', seen > 0, visible > 0, rects >= 0, places >= 0);</script>"
    )
    return Page(doc("<div id=big></div>" + script))
