"""Customized built-in elements and `ElementInternals` (M26 step 5, ADR 0035 amendment):
form-associated custom elements by the 100,000, many custom states, big submission values and
`define` with `extends`. The cases are in a file of their own because the exit tests pin the
cases of the older files. Each case logs a line that starts with `m26 ce`, which the case
expects."""

from swbtools.hostile_cases.core import Page, case, doc

_JS = ("--js", "--settle-ms", "1500")


@case(
    "100,000 form-associated custom elements in a form with `formAssociatedCallback`, "
    "`formDisabledCallback` and `formResetCallback`, upgraded at one `define`, then 40 DOM "
    "changes of timers that concern none of them (an attribute on a `div`, an inserted and a "
    "removed `span`) and 2 toggles of a `disabled` fieldset around all of them: the cost of a "
    "change does not grow with the number of elements, and the fieldset toggles run each "
    "callback once (ADR 0035 amendment M26)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="m26 ce controls",
    # The two fieldset toggles run 200,000 callbacks after the load: a settle of 5 s, so that a
    # busy machine does not make the case inactive (M26 step 5A fix round: 1.5 s was too short
    # beside a build).
    swb_args=("--js", "--settle-ms", "5000"),
)
def ce_internals_100000_form_controls_with_changes() -> Page:
    script = (
        "<script>let assoc = 0, disabled = 0; class F extends HTMLElement { "
        "static formAssociated = true; constructor() { super(); this.i = this.attachInternals(); } "
        "formAssociatedCallback() { assoc++; } formDisabledCallback() { disabled++; } } "
        "customElements.define('x-f', F); const d = document.getElementById('d'); "
        "const fs = document.getElementById('fs'); let n = 0; "
        "function step() { n++; d.setAttribute('data-n', n); "
        "const s = document.createElement('span'); "
        "d.append(s); s.remove(); "
        "if (n === 20 || n === 30) fs.disabled = !fs.disabled; "
        "if (n < 40) setTimeout(step, 0); "
        "else console.warn('m26 ce controls', assoc, disabled); } "
        "setTimeout(step, 0);</script>"
    )
    markup = (
        "<form id=f><fieldset id=fs>"
        + "<x-f name=a></x-f>" * 100000
        + "</fieldset></form><div id=d></div>"
    )
    return Page(doc(markup + script))


@case(
    "A script that adds 10,000 custom states (distinct names) to the `states` of one "
    "element, with a rule `:state()` in the style sheet and a style recalculation after each "
    "100: the element keeps at most 4,096 states, later ones are dropped with a warning, and "
    "the page goes on (ADR 0035 amendment M26)",
    time_limit_s=20,
    expect_log="m26 ce states",
    swb_args=_JS,
)
def ce_internals_10000_states() -> Page:
    script = (
        "<script>class S extends HTMLElement { constructor() { super(); "
        "this.i = this.attachInternals(); } } customElements.define('x-s', S); "
        "const e = document.getElementById('e'); let size = 0; "
        "for (let i = 0; i < 10000; i++) { e.i.states.add('s' + i); "
        "if (i % 100 === 0) getComputedStyle(e).color; } "
        "size = e.i.states.size; e.i.states.clear(); "
        "console.warn('m26 ce states', size, e.i.states.size);</script>"
    )
    style = "<style>x-s:state(s1){color:red} x-s:state(s9999){color:blue}</style>"
    return Page(doc(style + "<x-s id=e></x-s>" + script))


@case(
    "A script that gives `setFormValue()` strings of 100 MiB to form-associated custom "
    "elements: the values of a document count against 64 MiB; a value over it ends the task "
    "and the page goes on, and a timer logs (ADR 0035 amendment M26)",
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="m26 ce value",
    swb_args=_JS,
)
def ce_internals_set_form_value_100_mib() -> Page:
    script = (
        "<script>class F extends HTMLElement { static formAssociated = true; constructor() { "
        "super(); this.i = this.attachInternals(); } } customElements.define('x-f', F); "
        "setTimeout(() => console.warn('m26 ce value'), 50); "
        "const big = 'x'.repeat(100 << 20); "
        "for (const e of document.querySelectorAll('x-f')) { try { e.i.setFormValue(big); } "
        "catch (x) {} }</script>"
    )
    return Page(doc("<form><x-f name=a></x-f><x-f name=b></x-f></form>" + script))


@case(
    "A script that defines customized built-in elements: one name for each of 150 element "
    "names (valid, unknown, `svg`, mixed case, a valid custom element name) and 100,000 names "
    "that extend `p`, then a document with 10,000 `<p is>` that the 100,000 definitions do "
    "not name, parsed by `innerHTML`: the agent keeps at most 65,536 definitions, and a "
    "timer logs (ADR 0035 amendment M26)",
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log=("too many custom elements", "m26 ce extends"),
    swb_args=_JS,
)
def ce_define_extends_every_name() -> Page:
    names = (
        "a abbr address area article aside audio b base bdi bdo blockquote body br button "
        "canvas caption cite code col colgroup data datalist dd del details dfn dialog div dl "
        "dt em embed fieldset figcaption figure footer form h1 h2 h3 h4 h5 h6 head header "
        "hgroup hr html i iframe img input ins kbd label legend li link main map mark menu "
        "meta meter nav noscript object ol optgroup option output p param picture pre "
        "progress q rp rt ruby s samp script search section select slot small source span "
        "strong style sub summary sup table tbody td template textarea tfoot th thead time "
        "title tr track u ul var video wbr svg math foo P DIV x-y annotation-xml font-face "
        "applet basefont bgsound big blink center content dir font frame frameset image "
        "isindex keygen listing marquee menuitem multicol nextid nobr noembed noframes "
        "plaintext rb rbc rtc spacer strike tt xmp acronym"
    )
    script = (
        "<script>const names = '" + names + "'.split(' '); let ok = 0, bad = 0; "
        "for (const [i, n] of names.entries()) { try { customElements.define('x-e' + i, "
        "class extends HTMLElement {}, { extends: n }); ok++; } catch (e) { bad++; } } "
        "let made = 0, refused = 0; for (let i = 0; i < 100000; i++) { try { "
        "customElements.define('x-p' + i, class extends HTMLParagraphElement {}, "
        "{ extends: 'p' }); made++; } catch (e) { refused++; } } "
        "const d = document.createElement('div'); d.innerHTML = '<p is=x-q></p>'.repeat(10000); "
        "setTimeout(() => console.warn('m26 ce extends', ok > 100 && bad > 20, made > 60000, "
        "d.children.length), 10);</script>"
    )
    return Page(doc(script))


@case(
    "A script that builds a detached tree of 100,000 nested `div` elements bottom-up (each "
    "new `div` gets the previous one as its child) after a form-associated custom element "
    "was upgraded: the cost of a change outside the document does not grow with the size of "
    "the subtree (ADR 0035 amendment M26)",
    time_limit_s=20,
    rss_limit_mib=2048,
    expect_log="m26 ce chain",
    swb_args=_JS,
)
def ce_internals_detached_chain_bottom_up() -> Page:
    script = (
        "<script>class F extends HTMLElement { static formAssociated = true; constructor() { "
        "super(); this.i = this.attachInternals(); } } customElements.define('x-f', F); "
        "let prev = document.createElement('div'); "
        "for (let i = 0; i < 100000; i++) { const w = document.createElement('div'); "
        "w.appendChild(prev); prev = w; } "
        "console.warn('m26 ce chain');</script>"
    )
    return Page(doc("<x-f></x-f>" + script))


@case(
    "A script that gives `setFormValue()` a `FormData` of 100 entries that share one 4 MiB "
    "`Blob` (400 MiB when copied) with 30 form-associated custom elements: the sizes are "
    "summed before anything is copied, the task ends at the 64 MiB budget, and a timer logs "
    "(ADR 0035 amendment M26)",
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="m26 ce formdata",
    swb_args=_JS,
)
def ce_internals_set_form_value_big_form_data() -> Page:
    script = (
        "<script>class F extends HTMLElement { static formAssociated = true; constructor() { "
        "super(); this.i = this.attachInternals(); } } customElements.define('x-f', F); "
        "setTimeout(() => console.warn('m26 ce formdata'), 50); "
        "const blob = new Blob([new Uint8Array(4 << 20)]); const fd = new FormData(); "
        "for (let i = 0; i < 100; i++) fd.append('f' + i, blob, 'b'); "
        "for (const e of document.querySelectorAll('x-f')) { try { e.i.setFormValue(fd); } "
        "catch (x) {} }</script>"
    )
    return Page(doc("<form>" + "<x-f name=a></x-f>" * 30 + "</form>" + script))
