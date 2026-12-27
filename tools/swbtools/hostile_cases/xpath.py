"""XPath (M26 step 3, ADR 0070): `document.evaluate()`, `createExpression()`, the namespace
resolvers and the result objects with expressions and pages that a script can make. The cases
are in a file of their own because the exit tests pin the cases of the older files. Each case
logs a line that starts with `m26 xpath`, which the case expects: the script ran to its end,
and the limits (depth, work, memory) ended the calls that went over them with an exception."""

from swbtools.hostile_cases.core import JS, Page, case, doc

# `T(label, f)` runs `f` and gives `label: ok` or `label: ErrorName`.
_HELPERS = (
    "const T = (label, f) => { try { f(); return label + ': ok'; } "
    "catch (e) { return label + ': ' + e.name; } }; "
    "const ev = (x, c = document, t = 0) => document.evaluate(x, c, null, t, null); "
)


@case(
    "A script that gives XPath expressions that nest 100,000 levels deep with parentheses, "
    "signs, predicates, `not(` and `concat(`, a chain of 100,000 `+`, `-`, `=`, `<`, `or` and "
    "`|` operators and 100,000 steps, with JavaScript on: the parser has a depth limit and a "
    "limit on the height of the tree, so that neither the parser nor the evaluation nor the "
    "drop of the tree uses a deep native stack, and each call ends with an exception or a "
    "result (ADR 0070)",
    expect_log="m26 xpath deep",
    swb_args=JS,
    time_limit_s=20,
    rss_limit_mib=1024,
)
def xpath_deep_nesting_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const n = 100000; const out = [];"
        "const nest = (open, inner, close) => open.repeat(n) + inner + close.repeat(n); "
        "for (const [l, x] of ["
        "['parens', nest('(', '1', ')')], ['minus', '-'.repeat(n) + '1'], "
        "['predicates', nest('//a[', '1', ']')], ['not', nest('not(', '1', ')')], "
        "['concat', nest('concat(\"\", ', '1', ')')], ['plus', '1' + '+1'.repeat(n)], "
        "['minus chain', '1' + '-1'.repeat(n)], ['equals', '1' + '=1'.repeat(n)], "
        "['less', '1' + '<1'.repeat(n)], ['or', '1' + ' or 1'.repeat(n)], "
        "['union', '//a' + '|//a'.repeat(n)], ['steps', 'a/'.repeat(n) + 'a'], "
        "['filters', '(//a)' + '[1]'.repeat(n)], ['mixed', nest('(1+', '1', ')')]]) { "
        "out.push(T(l, () => ev(x))); "
        "out.push(T(l + ' expr', () => document.createExpression(x))); "
        "} console.warn('m26 xpath deep', out.join(' | '));</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that gives XPath an expression of 4 MB (a name, a string, spaces and 400,000 "
    "calls of a function), and 20 expressions of 150 KB that it compiles and keeps with "
    "createExpression, with JavaScript on: the text has a limit, the compiled expressions "
    "count against the heap (ADR 0070)",
    expect_log="m26 xpath long",
    swb_args=JS,
    time_limit_s=20,
    rss_limit_mib=1536,
)
def xpath_long_expressions_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const m = 4 << 20; const out = [];"
        "out.push(T('name', () => ev('//' + 'a'.repeat(m)))); "
        "out.push(T('string', () => ev('string-length(\"' + 'a'.repeat(m) + '\")'))); "
        "out.push(T('spaces', () => ev(' '.repeat(m) + '1'))); "
        "out.push(T('calls', () => ev('1' + '+true()'.repeat(400000)))); "
        "const kept = []; let thrown = 0; "
        "for (let i = 0; i < 20; i++) { try { kept.push(document.createExpression('//a' + "
        "'[1]'.repeat(50000))); } catch (e) { thrown++; } } "
        "out.push('kept ' + (kept.length + thrown)); "
        "console.warn('m26 xpath long', out.join(' | '));</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that evaluates `//*` and other expressions 100 times on a page of 50,000 "
    "elements, as an unordered iterator, an ordered snapshot and a single node, and `count()` "
    "and `string()` 1,000 times, with JavaScript on: each evaluation is linear in the page, "
    "so the whole run takes seconds (ADR 0070)",
    expect_log="m26 xpath many",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=1536,
)
def xpath_big_page_many_evaluations_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const root = document.body; "
        "for (let i = 0; i < 50000; i++) { const e = document.createElement('i'); "
        "e.id = 'e' + i; e.className = 'c' + (i % 7); e.textContent = i; root.appendChild(e); } "
        "let total = 0; "
        "for (let i = 0; i < 100; i++) { "
        "total += ev('//*', document, 7).snapshotLength; "
        "total += ev('//i[@class=\"c3\"]', document, 5).iterateNext() ? 1 : 0; "
        "total += ev('//i[last()]', document, 9).singleNodeValue ? 1 : 0; "
        "total += ev('//*/@id', document, 7).snapshotLength; } "
        "for (let i = 0; i < 1000; i++) { total += ev('count(//i)', document, 1).numberValue; "
        "total += ev('string(//i[1000])', document, 2).stringValue.length; } "
        "console.warn('m26 xpath many', total);</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that makes unions that grow, and expressions that run a whole-page walk for "
    "each node, on a page of 20,000 elements, with JavaScript on: a union of 500 copies of "
    "`//*`; `//*[count(//* | .) > 1]`; `//*[. = //*]`; `//*[string(..) = 'x']`; and a "
    "predicate that holds a union in a predicate in a predicate. Each of these is "
    "quadratic or worse in the page, and ends with the work limit of one evaluation, as an "
    "exception, in about a second (ADR 0070)",
    expect_log="m26 xpath quadratic",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=1536,
)
def xpath_quadratic_union_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const root = document.body; "
        "for (let i = 0; i < 20000; i++) { const e = document.createElement('b'); "
        "e.textContent = i; root.appendChild(e); } const out = []; "
        "out.push(T('union copies', () => ev('count(//*' + '|//*'.repeat(500) + ')'))); "
        "out.push(T('union per node', () => ev('//*[count(//* | .) > 1]'))); "
        "out.push(T('compare sets', () => ev('//*[. = //*]'))); "
        "out.push(T('string of parent', () => ev('//*[string(..) = \"x\"]'))); "
        "out.push(T('nested', () => ev('//*[count(//*[count(//*[count(//*) > 1]) > 1]) > 1]'))); "
        "out.push(T('following', () => ev('count(//b/following::b)'))); "
        "out.push(T('preceding', () => ev('count(//b/preceding::b)'))); "
        "out.push(T('ancestor', () => ev('count(//b/ancestor::*)'))); "
        "console.warn('m26 xpath quadratic', out.join(' | '));</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that takes `string()` of a document of 10 MB of text, `concat()` of it 100 times, "
    "`normalize-space()`, `translate()`, `substring-before()` and a comparison of two node-sets "
    "whose strings are 10 MB each, with JavaScript on: the bytes that one evaluation holds are "
    "limited, so each call ends with a result or an exception and the memory stays below the "
    "limit of the case (ADR 0070)",
    expect_log="m26 xpath string",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=2048,
)
def xpath_string_of_huge_document_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const big = document.createElement('pre'); "
        "big.textContent = 'ab c '.repeat(2 << 20); document.body.appendChild(big); "
        "const out = []; const arguments100 = Array(100).fill('string(/)').join(','); "
        "out.push(T('string', () => ev('string-length(string(/))'))); "
        "out.push(T('concat', () => ev('string-length(concat(' + arguments100 + '))'))); "
        "out.push(T('normalize', () => ev('string-length(normalize-space(/))'))); "
        "out.push(T('translate', () => ev('string-length(translate(/, \"abc\", \"xyz\"))'))); "
        "out.push(T('before', () => ev('substring-before(/, \"zzz\")'))); "
        "out.push(T('sets', () => ev('//pre = //pre/following::* | //pre'))); "
        "out.push(T('number', () => ev('number(/)'))); "
        "out.push(T('contains', () => ev('contains(/, \"zzz\")'))); "
        "out.push(T('result', () => ev('string(/)', document, 2).stringValue.length)); "
        "console.warn('m26 xpath string', out.join(' | '));</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script with a namespace resolver that calls evaluate() again with a resolver that "
    "does the same, 100,000 levels deep, and one that compiles an expression with 40,000 "
    "prefixes, with JavaScript on: the resolver runs between two passes of the parser, never "
    "inside it, so the nesting is the script's stack, which the engine's limit ends with an "
    "exception (ADR 0070)",
    expect_log="m26 xpath resolver",
    swb_args=JS,
    time_limit_s=20,
    rss_limit_mib=1024,
)
def xpath_resolver_evaluates_again_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const out = []; let depth = 0; "
        "const deep = p => { depth++; ev('a:b', document, 7); return 'urn:x'; }; "
        "const again = (x, r) => document.evaluate(x, document, r, 7, null); "
        "const r = p => { depth++; return again('a:b/c:d', r) && 'urn:x'; }; "
        "out.push(T('recursive', () => again('a:b', r))); out.push('depth>0 ' + (depth > 0)); "
        "let calls = 0; const counter = p => { calls++; return 'urn:' + p; }; "
        "const prefixes = Array.from({length: 40000}, (_, i) => 'p' + i + ':a').join('|'); "
        "out.push(T('prefixes', () => document.createExpression(prefixes, counter))); "
        "out.push('calls ' + (calls > 0)); "
        "const changes = p => { document.body.append(document.createElement('hr')); "
        "return 'urn:' + p; }; "
        "out.push(T('mutating', () => document.createExpression('a:b/c:d', changes))); "
        "console.warn('m26 xpath resolver', out.join(' | '));</script>"
    )
    return Page(doc("<p>text</p>" + script))


@case(
    "A script that keeps an XPath iterator over 100,000 elements while it changes the page "
    "(an attribute, a child list, a cloned subtree, a style), keeps 40 snapshots and "
    "iterators of 100,000 nodes and `Attr` results (`//@*`) alive, and runs the garbage "
    "collector, with JavaScript on: an iterator is invalid after a change of the tree "
    "(`InvalidStateError`), and the results do not keep more than their nodes (ADR 0070)",
    expect_log="m26 xpath iterator",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=2048,
)
def xpath_iterator_over_changing_dom_js_on() -> Page:
    script = (
        "<script>" + _HELPERS + "const root = document.body; "
        "for (let i = 0; i < 100000; i++) { const e = document.createElement('u'); "
        "e.setAttribute('k', i); root.appendChild(e); } const out = []; "
        "const it = ev('//u', document, 4); it.iterateNext(); "
        "it.invalidIteratorState; root.firstChild.style.color = 'red'; "
        "out.push('style ' + it.invalidIteratorState); "
        "root.appendChild(document.createElement('u')); "
        "out.push('child ' + it.invalidIteratorState); "
        "out.push(T('next', () => it.iterateNext())); "
        "const kept = []; for (let i = 0; i < 40; i++) { "
        "kept.push(ev('//u[position() < 100000]', document, i % 2 ? 6 : 4)); } "
        "const attrs = ev('//@k', document, 7); let n = 0; "
        "for (let i = 0; i < attrs.snapshotLength; i += 100) "
        "{ n += attrs.snapshotItem(i).value.length; } "
        "out.push('attrs ' + attrs.snapshotLength + ' ' + n); "
        "for (const e of document.querySelectorAll('u')) e.remove(); "
        "out.push('removed ' + attrs.snapshotLength + ' ' + attrs.snapshotItem(5).ownerElement); "
        "out.push('kept ' + kept.length); "
        "console.warn('m26 xpath iterator', out.join(' | '));</script>"
    )
    return Page(doc("<p>text</p>" + script))
