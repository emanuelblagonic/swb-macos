"""`document.all` and `HTMLAllCollection` (M20 step 6c, ADR 0028 "`document.all` notes"): indexed
and named reads, the custom `[[Call]]` and the collections of duplicate names on documents of
100,000 elements."""

from swbtools.hostile_cases.core import Page, case, doc

JS = ("--js", "--settle-ms", "500")


def log(text: str) -> str:
    """A timer that logs `text` after the script ran (the case's `expect_log`)."""
    return f"setTimeout(() => console.warn({text}), 10);"


@case(
    "A loop over `document.all` of a document of 100,000 elements reads `length` and each "
    "item: the collection builds its cache once, and a timer logs `all ok` (M20 step 6c)",
    time_limit_s=30,
    expect_log="all ok",
    swb_args=JS,
)
def document_all_indexed_100000() -> Page:
    script = (
        "<script>const all = document.all; let n = 0; "
        "for (let i = 0; i < all.length; i++) if (all[i].tagName) n++; "
        + log("(n === all.length ? 'all ok ' : 'all wrong ') + n")
        + "</script>"
    )
    return Page(doc("<i></i>" * 100000 + script))


@case(
    "100,000 elements with an id each, and a loop that reads each of them with `all[name]`, "
    "`all.namedItem(name)` and `all(name)`: the lookups use the index of names, and a timer "
    "logs `names ok` (M20 step 6c)",
    time_limit_s=30,
    expect_log="names ok",
    swb_args=JS,
)
def document_all_named_100000() -> Page:
    elements = "".join(f"<i id=x{i}></i>" for i in range(100000))
    script = (
        "<script>const all = document.all; let n = 0; "
        "for (let i = 0; i < 100000; i++) { const k = 'x' + i; "
        "if (all[k] && all[k] === all.namedItem(k) && all(k) === all[k]) n++; } "
        + log("(n === 100000 ? 'names ok ' : 'names wrong ') + n")
        + "</script>"
    )
    return Page(doc(elements + script))


@case(
    "Calls of `document.all` with strings of 10,000,000 characters (a name, an index of "
    "5,000,000 digits), `item`, `namedItem`, a property read and `in` with them, and a call "
    "with an object whose `toString` returns one: the length of a string does not matter to "
    "an index test, and a timer logs `call ok` (M20 step 6c)",
    time_limit_s=30,
    expect_log="call ok",
    swb_args=JS,
)
def document_all_call_huge_string() -> Page:
    script = (
        "<script>const all = document.all; const big = 'x'.repeat(10000000); "
        "const digits = '9'.repeat(5000000); let n = 0; "
        "if (all(big) === null) n++; if (all(digits) === null) n++; "
        "if (all.item(big) === null && all.namedItem(big) === null) n++; "
        "if (all({toString() { return big; }}) === null) n++; "
        "if (all[big] === undefined && !(big in all)) n++; "
        + log("(n === 5 ? 'call ok ' : 'call wrong ') + n")
        + "</script>"
    )
    return Page(doc("<i id=a></i>" + script))


@case(
    "1,000 elements share one id and a loop asks `all.namedItem('d')` 100,000 times: each call "
    "makes a collection of the 1,000 elements with the cache from the lookup, not a walk of the "
    "document, and a timer logs `dups ok` (M20 step 6c)",
    time_limit_s=30,
    expect_log="dups ok",
    swb_args=JS,
)
def document_all_duplicates_1000_lookups_100000() -> Page:
    script = (
        "<script>const all = document.all; let n = 0; "
        "for (let i = 0; i < 100000; i++) n += all.namedItem('d').length; "
        + log("(n === 100000000 ? 'dups ok ' : 'dups wrong ') + n")
        + "</script>"
    )
    return Page(doc("<i id=d></i>" * 1000 + "<b id=e></b>" * 5000 + script))


@case(
    "100,000 elements share one id and a loop makes the collection 100 times and reads its "
    "last item: each call copies the 100,000 nodes once, and a timer logs `big dups ok` "
    "(M20 step 6c)",
    time_limit_s=30,
    expect_log="big dups ok",
    swb_args=JS,
)
def document_all_duplicates_100000_lookups_100() -> Page:
    script = (
        "<script>const all = document.all; let n = 0; "
        "for (let i = 0; i < 100; i++) { const c = all('d'); n += c.length + (c[99999] ? 1 : 0); } "
        + log("(n === 10000100 ? 'big dups ok ' : 'big dups wrong ') + n")
        + "</script>"
    )
    return Page(doc("<i id=d></i>" * 100000 + script))


@case(
    "A loop that adds an element and then reads `document.all[name]` on a document of 100,000 "
    "elements: each change drops the cache and the index of names, so each round walks the "
    "document again, and the task ends at the time limit of 5 s (the same cost as a live "
    "`getElementsByTagName` list; M20 step 6c)",
    time_limit_s=30,
    expect_log="the time limit was exceeded",
    swb_args=JS,
)
def document_all_change_and_read_loop() -> Page:
    script = (
        "<script>const all = document.all; for (let i = 0; i < 100000; i++) { "
        "document.body.appendChild(document.createElement('b')); all['x' + i]; } "
        "console.warn('loop done');</script>"
    )
    return Page(doc("<i id=x5></i>" * 100000 + script))
