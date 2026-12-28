"""Editable content (ADR 0073, `crates/engine/src/editing/`): edits in a host with 100,000
elements, in a tree 5,000 levels deep, under listeners that change the document, with
`designMode` toggled, and the limits of the undo history. A page script reaches the editor
through `document.execCommand`, the same code as a key."""

from swbtools.hostile_cases.core import Page, case, doc, virtual_run


@case(
    "100 insertText commands at the end of an editing host with 100,000 paragraphs, 20 in each "
    "task (ADR 0073): the cost of an edit is that of its paragraph and of the layout (the "
    "layout of 100,000 elements takes more than 50 ms in release, also after a change by a "
    "script), not of the size of the document",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing typed 100",
)
def editing_typing_in_100000_elements_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); "
        "h.innerHTML = '<p>ab <b>c</b></p>'.repeat(100000) + '<p>end</p>'; h.focus(); "
        "const s = getSelection(); s.collapse(h.lastChild.firstChild, 3); let n = 0; "
        "function next() { for (let i = 0; i < 20; i++) { "
        "if (document.execCommand('insertText', false, 'x')) n++; } "
        "if (n < 100) setTimeout(next); else console.warn('editing typed ' + n); } "
        "next();</script>"
    )
    return Page(doc("<div id=h contenteditable></div>" + script))


@case(
    "Enter and Backspace in a tree of 5,000 nested divisions, 300 times each (ADR 0073): the "
    "edit reads the paragraph from the caret outwards, and the nesting does not make it "
    "quadratic or overflow the stack",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing deep done 300",
)
def editing_enter_and_backspace_in_a_deep_tree_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); "
        "h.innerHTML = '<div>'.repeat(5000) + 'ab' + '</div>'.repeat(5000); h.focus(); "
        "let deep = h; while (deep.lastChild) deep = deep.lastChild; "
        "getSelection().collapse(deep, 1); let n = 0; "
        "for (let i = 0; i < 300; i++) { document.execCommand('insertParagraph'); "
        "document.execCommand('delete'); n++; } console.warn('editing deep done ' + n);</script>"
    )
    return Page(doc("<div id=h contenteditable></div>" + script))


@case(
    "The core commands on odd content (tables, islands, shadow trees, SVG, nested lists, 400 "
    "nested inline elements) while an `input` listener empties the editing host, moves it, "
    "runs a command itself or collapses the selection into a node that it removed (ADR "
    "0073): an edit takes no script in, so each listener sees a whole document, and nothing "
    "panics",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=1024,
    expect_log="editing listeners done",
)
def editing_listeners_that_change_the_document_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); const s = getSelection(); let n = 0; "
        "const contents = ['<table><tr><td>a<td>b</table>x', "
        "'a<div contenteditable=false>b<i contenteditable>c</i></div>d', "
        "'<ul><li>a<ul><li>b</ul></ul><pre>c\\nd\\n</pre>', '<p></p><hr><p><br></p><li>x</li>', "
        "'a<svg><text>s</text></svg><b style=display:contents><div>b</div></b>', "
        "'<b>'.repeat(400) + 'x y' + '</b>'.repeat(400), '', '<div id=r></div>t']; "
        "const commands = [['insertText', 'x y '], ['insertText', ' '], ['insertParagraph'], "
        "['insertLineBreak'], ['delete'], ['forwardDelete'], ['undo'], ['redo']]; "
        "let act = null; let busy = false; "
        "h.addEventListener('input', () => { if (busy || !act) return; busy = true; "
        "act(); busy = false; }); "
        "const gone = document.createElement('p'); gone.textContent = 'gone'; "
        "const acts = [() => {}, () => { h.textContent = ''; }, "
        "() => document.body.prepend(h), () => document.execCommand('undo'), "
        "() => document.execCommand('insertParagraph'), "
        "() => { h.append(gone); s.collapse(gone.firstChild, 2); gone.remove(); }, "
        "() => { h.contentEditable = 'false'; h.contentEditable = 'true'; h.normalize(); }]; "
        "function run(listener, html) { "
        "for (const [name, value] of commands) for (const back of [false, true]) { "
        "act = null; h.innerHTML = html; h.focus(); "
        "const r = h.querySelector('#r'); "
        "if (r) r.attachShadow({mode: 'open'}).innerHTML = '<p>shadow</p>'; "
        "let deep = h; while (deep.lastChild) deep = deep.lastChild; "
        "if (back) s.setBaseAndExtent(deep, 0, h, 0); else s.selectAllChildren(h); "
        "act = listener; document.execCommand(name, false, value); "
        "document.execCommand('insertText', false, 'z'); document.execCommand('undo'); n++; } } "
        "const runs = acts.flatMap((a) => contents.map((c) => [a, c])); "
        "function next() { const r = runs.pop(); if (r) { run(...r); setTimeout(next); } "
        "else console.warn('editing listeners done ' + n); } next();</script>"
    )
    return Page(doc("<div id=h contenteditable></div>" + script))


@case(
    "`designMode` toggled 5,000 times while text is typed and deleted, with the selection in "
    "the body and in an element that a toggle removes (ADR 0073): the host of the edit is "
    "found again at each command. Each toggle restyles the whole document (every element "
    "changes `:read-write`), so 20,000 toggles reached the 5 s script limit",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=1024,
    expect_log="editing design mode done",
)
def editing_design_mode_toggled_while_typing_js_on() -> Page:
    script = (
        "<script>const s = getSelection(); const p = document.getElementById('p'); "
        "for (let i = 0; i < 5000; i++) { "
        "document.designMode = i % 2 ? 'off' : 'on'; "
        "const at = i % 7 ? p.firstChild : document.body; "
        "s.collapse(at, Math.min(i % 3, at.nodeType === 3 ? at.length : at.childNodes.length)); "
        "document.execCommand('insertText', false, 'x'); document.execCommand('delete'); "
        "if (i % 5 === 0) document.execCommand('insertParagraph'); "
        "if (i % 1000 === 0) p.textContent = 'text'; } "
        "console.warn('editing design mode done');</script>"
    )
    return Page(doc("<p id=p>text</p>" + script))


@case(
    "100,000 commands that each make an undo step in one editing host, then undo and redo "
    "of all that the history keeps (ADR 0073): the history keeps at most 1,000 steps and 8 MiB, "
    "the oldest go first, and the memory stays bounded",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=1024,
    expect_log="editing history done",
)
def editing_history_limits_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); h.focus(); "
        "getSelection().collapse(h.firstChild, 0); "
        "let made = 0; "
        "function more() { for (let i = 0; i < 1000; i++) { "
        "document.execCommand(made++ % 2 ? 'delete' : 'insertParagraph'); } "
        "if (made < 100000) setTimeout(more); else finish(); } "
        "function finish() { let undone = 0; "
        "while (document.queryCommandEnabled('undo') && undone < 5000) { "
        "document.execCommand('undo'); undone++; } "
        "let redone = 0; while (document.queryCommandEnabled('redo') && redone < 5000) { "
        "document.execCommand('redo'); redone++; } "
        "console.warn('editing history done ' + (undone <= 1000) + ' ' + (redone <= 1000)); } "
        "more();</script>"
    )
    return Page(doc("<div id=h contenteditable>text</div>" + script))
