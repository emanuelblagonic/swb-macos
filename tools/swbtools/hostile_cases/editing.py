"""Editable content (ADR 0068, `crates/engine/src/editing/`): commands on everything in a large
editing host, each of which is one native call that the time limit of scripts cannot stop, and
listeners that change the document under an edit."""

from swbtools.hostile_cases.core import Page, case, doc, virtual_run


@case(
    "Commands on the whole selection of an editing host with 20,000 spans, 20,000 lines, 20,000 "
    "paragraphs or 20,000 list items (bold, a list and back, indent, alignment, removeFormat, "
    "undo, delete): the time of each command grows with the size of the content and not with "
    "its square (ADR 0068)",
    swb_args=virtual_run(500),
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="editing commands done 4",
)
def editing_commands_on_20000_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); const n = 20000; let done = 0; "
        "const parts = ['<span>a </span>'.repeat(n), 'a<br>'.repeat(n), '<p>a</p>'.repeat(n), "
        "'<ul>' + '<li>a</li>'.repeat(n) + '</ul>']; "
        "const commands = ['bold', 'insertUnorderedList', 'insertOrderedList', "
        "'insertOrderedList', 'indent', 'justifyCenter', 'removeFormat', 'undo', 'redo', "
        "'delete', 'undo']; "
        "function next() { h.innerHTML = parts[done]; h.focus(); "
        "for (const c of commands) { document.execCommand('selectAll'); "
        "document.execCommand(c); } "
        "if (++done < parts.length) setTimeout(next); "
        "else console.warn('editing commands done ' + done); } next();</script>"
    )
    return Page(doc("<div id=h contenteditable></div>" + script))


@case(
    "Every command on odd content (tables, islands, shadow trees, SVG, nested lists, 400 nested "
    "inline elements) while an `input` listener empties the editing host, moves it, runs a "
    "command itself or collapses the selection into a node that it removed (ADR 0068): an edit "
    "takes no script in, so each listener sees a whole document, and nothing panics",
    swb_args=virtual_run(500),
    time_limit_s=30,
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
        "['insertLineBreak'], ['delete'], ['forwardDelete'], ['bold'], ['createLink', 'u'], "
        "['insertHTML', '<p>a</p>b<ul><li>c</ul>'], ['formatBlock', 'h1'], "
        "['insertOrderedList'], ['indent'], ['outdent'], ['justifyRight'], ['removeFormat'], "
        "['undo'], ['redo']]; "
        "let act = null; let busy = false; "
        "h.addEventListener('input', () => { if (busy || !act) return; busy = true; "
        "act(); busy = false; }); "
        "const gone = document.createElement('p'); gone.textContent = 'gone'; "
        "const acts = [() => {}, () => { h.textContent = ''; }, "
        "() => document.body.prepend(h), () => document.execCommand('undo'), "
        "() => document.execCommand('insertHTML', false, '<ol><li>z</ol>'), "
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
        "document.execCommand('insertText', false, 'z'); document.execCommand('undo'); "
        "document.queryCommandState('bold'); document.queryCommandValue('formatBlock'); n++; } } "
        "const runs = acts.flatMap((a) => contents.map((c) => [a, c])); "
        "function next() { const r = runs.pop(); if (r) { run(...r); setTimeout(next); } "
        "else console.warn('editing listeners done ' + n); } next();</script>"
    )
    return Page(doc("<div id=h contenteditable></div>" + script))
