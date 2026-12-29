"""The commands of `document.execCommand` that format and insert (ADR 0073, M27 step 5): every
formatting command on a selection of 20,000 elements, `insertHTML` of 10 MB and of 50,000
nested elements, `indent` 10,000 times, `formatBlock` in a deep tree, a command from the `input`
listener of a command, and `queryCommandState` in a loop. A page script reaches the editor
through `document.execCommand`, the same code as a key. The cost of a command grows with the
selection, not with its square (ADR 0073 section 9)."""

from swbtools.hostile_cases.core import Page, case, doc, virtual_run


@case(
    "Every formatting, block and link command in turn on a selection of 20,000 paragraphs "
    "with an inline element each (ADR 0073): the cost of each command grows with the size of "
    "the selection, not with its square, and the commands that split elements (outdent, "
    "unlink, removeFormat) do not move the rest of the selection for each paragraph",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing commands done 28",
)
def editing_every_command_on_20000_elements_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); "
        "h.innerHTML = '<p>a <b>b</b> <i>c</i></p>'.repeat(20000); h.focus(); "
        "getSelection().selectAllChildren(h); "
        "const commands = [['bold'], ['italic'], ['underline'], ['strikeThrough'], "
        "['subscript'], ['superscript'], ['foreColor', 'red'], ['backColor', '#00ff00'], "
        "['hiliteColor', 'blue'], ['fontName', 'serif'], ['fontSize', '5'], "
        "['createLink', 'http://x/'], ['unlink'], ['removeFormat'], ['justifyCenter'], "
        "['justifyNone'], ['indent'], ['outdent'], ['insertOrderedList'], "
        "['insertUnorderedList'], ['formatBlock', 'blockquote'], ['formatBlock', 'p'], "
        "['styleWithCSS', 'true'], ['bold'], ['foreColor', 'blue'], ['removeFormat'], "
        "['styleWithCSS', 'false'], ['selectAll']]; "
        "let n = 0; function next() { const c = commands[n]; "
        "document.execCommand(c[0], false, c[1] || ''); n++; "
        "if (n < commands.length) setTimeout(next); "
        "else console.warn('editing commands done ' + n); } next();</script>"
    )
    return Page(doc("<div id=h contenteditable></div>" + script))


@case(
    "`insertHTML` of 10 MB of markup (more than a million elements) and of 50,000 nested "
    "elements into a paragraph (ADR 0073): the markup goes through the parser with the "
    "limits of the document, the command inserts what fits or nothing, and returns",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing insertHTML done",
)
def editing_insert_html_of_10_mb_and_50000_nested_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); h.focus(); "
        "getSelection().collapse(h.firstChild.firstChild, 1); "
        "const big = 'a<b>c</b>'.repeat(1100000); "
        "const first = document.execCommand('insertHTML', false, big); "
        "getSelection().collapse(h, 0); "
        "const deep = document.execCommand('insertHTML', false, '<div>'.repeat(50000) + 'x'); "
        "const huge = document.execCommand('insertHTML', false, 'y'.repeat(20 << 20)); "
        "console.warn('editing insertHTML done ' + typeof first + typeof deep + huge);</script>"
    )
    return Page(doc("<div id=h contenteditable><p>text</p></div>" + script))


@case(
    "`indent` 10,000 times in one paragraph, then `outdent` 300 times (ADR 0073 section 9): each "
    "indent nests the paragraph in one more `blockquote`, and a tree 10,000 levels deep does "
    "not overflow the stack. One command costs time in proportion to the depth (the caret "
    "walks outwards once: 1.6 ms at depth 1,000, 7 ms at 10,000, 24 ms at 30,000), so the "
    "10,000 commands, each one level deeper, take about 14 s in release",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing indent done 10000 300",
)
def editing_indent_10000_times_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); h.focus(); "
        "getSelection().collapse(h.firstChild.firstChild, 1); let n = 0; let m = 0; "
        "function more() { for (let i = 0; i < 500; i++) { "
        "if (n < 10000) { document.execCommand('indent'); n++; } "
        "else if (m < 300) { document.execCommand('outdent'); m++; } } "
        "if (m < 300) setTimeout(more); "
        "else console.warn('editing indent done ' + n + ' ' + m); } more();</script>"
    )
    return Page(doc("<div id=h contenteditable><p>text</p></div>" + script))


@case(
    "`formatBlock` and the justify and list commands in a tree of 5,000 nested divisions with "
    "text at the bottom (ADR 0073): the block of the paragraph is found from the caret "
    "outwards, and the nesting does not make the commands quadratic or overflow the stack",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing deep commands done",
)
def editing_format_block_in_a_deep_tree_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); "
        "h.innerHTML = '<div>'.repeat(5000) + 'ab' + '</div>'.repeat(5000); h.focus(); "
        "let deep = h; while (deep.lastChild) deep = deep.lastChild; "
        "getSelection().collapse(deep, 1); "
        "for (const [c, v] of [['formatBlock', 'h1'], ['formatBlock', 'blockquote'], "
        "['justifyRight'], ['insertOrderedList'], ['indent'], ['outdent'], ['bold'], "
        "['removeFormat'], ['insertHTML', '<p>x</p>'], ['undo']]) "
        "document.execCommand(c, false, v || ''); "
        "console.warn('editing deep commands done');</script>"
    )
    return Page(doc("<div id=h contenteditable></div>" + script))


@case(
    "A command from the `input` listener of a command, and from the listener of the "
    "`selectionchange` that it causes, 2,000 times (ADR 0073): the command inside answers "
    "false and changes nothing, as in Chromium, and the outer command finishes",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=1024,
    expect_log="editing nested commands false 2000",
)
def editing_command_from_an_input_listener_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); h.focus(); "
        "getSelection().selectAllChildren(h); let nested = 0; "
        "h.addEventListener('input', () => { "
        "if (document.execCommand('bold') === false) nested++; "
        "if (document.execCommand('insertHTML', false, '<b>z</b>') === false) nested++; }); "
        "for (let i = 0; i < 1000; i++) { "
        "document.execCommand('italic'); getSelection().selectAllChildren(h); } "
        "console.warn('editing nested commands false ' + nested);</script>"
    )
    return Page(doc("<div id=h contenteditable><p>a <b>b</b> c</p></div>" + script))


@case(
    "`queryCommandState`, `queryCommandValue`, `queryCommandIndeterm` and "
    "`queryCommandEnabled` 5,000 times each on a selection of 2,000 elements (ADR 0073): "
    "each call reads the selected text once (about 0.3 ms), and the styles are not recomputed "
    "for a query",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=1024,
    expect_log="editing queries done",
)
def editing_query_command_state_in_a_loop_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); "
        "h.innerHTML = '<p>a <b>b</b> <i>c</i></p>'.repeat(2000); h.focus(); "
        "getSelection().selectAllChildren(h); let n = 0; "
        "function more() { for (let i = 0; i < 2000; i++) { "
        "const c = ['bold', 'italic', 'foreColor', 'fontSize', 'formatBlock', 'justifyLeft', "
        "'insertOrderedList', 'nope'][i % 8]; "
        "document.queryCommandState(c); document.queryCommandValue(c); "
        "document.queryCommandIndeterm(c); document.queryCommandEnabled(c); n++; } "
        "if (n < 5000) setTimeout(more); else "
        "console.warn('editing queries done ' + n); } more();</script>"
    )
    return Page(doc("<div id=h contenteditable></div>" + script))


@case(
    "`insertHorizontalRule` and `insertImage` 50,000 times each (100,000 commands), with a "
    "deletion after each (ADR 0073 section 9): the document stays small, the parsed fragment of "
    "each command goes back to the DOM (the arena has no collection, so a leaked node for each "
    "call would add to the growth), and every call succeeds up to the end",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="editing fragments done 50000 100000 ",
)
def editing_rule_and_image_100000_times_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); h.focus(); "
        "getSelection().collapse(h.firstChild.firstChild, 1); let n = 0; let ok = 0; "
        "function more() { for (let i = 0; i < 1000; i++) { "
        "ok += document.execCommand('insertHorizontalRule'); document.execCommand('delete'); "
        "ok += document.execCommand('insertImage', false, ''); document.execCommand('delete'); "
        "n++; } if (n < 50000) setTimeout(more); else "
        "console.warn('editing fragments done ' + n + ' ' + ok + ' ' "
        "+ h.querySelectorAll('*').length); } more();</script>"
    )
    return Page(doc("<div id=h contenteditable><p>text</p></div>" + script))


@case(
    "An endless loop of `indent` in a paragraph that is 20,000 `blockquote` levels deep "
    "(ADR 0073 section 9): one command takes about 15 ms, and the time limit of the task ends "
    "the loop between two calls (the countdown of the limit sees each call of a native "
    "function), without running a `finally` block",
    swb_args=virtual_run(500),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="the time limit was exceeded",
)
def editing_endless_indent_loop_in_a_deep_tree_js_on() -> Page:
    script = (
        "<script>const h = document.getElementById('h'); "
        "h.innerHTML = '<blockquote>'.repeat(20000) + '<p>text</p>' + "
        "'</blockquote>'.repeat(20000); h.focus(); "
        "let t = h; while (t.lastChild) t = t.lastChild; getSelection().collapse(t, 1); "
        "try { for (;;) document.execCommand('indent'); } "
        "finally { console.warn('editing indent loop ended by itself'); }</script>"
    )
    return Page(doc("<div id=h contenteditable></div>" + script))
