"""The memory of removed nodes (ADR 0196): pages that make the search for them large or frequent."""

from swbtools.hostile_cases.core import Page, case, doc, real_run

RUN = real_run(8000)


def rounds(count: int, setup: str, step: str) -> Page:
    """A page that runs `setup`, then `step` in `count` tasks, and says when it is done."""
    return Page(
        doc(
            f"<div id=home></div><script>{setup}; let i = 0; const next = () => {{ {step}; "
            "if (++i < " + str(count) + ") setTimeout(next); "
            "else console.warn('rounds done ' + i); }; next();</script>"
        )
    )


DROP = "for (let k = 0; k < 20000; k++) document.createElement('i')"


@case(
    "Three million nodes, of which nothing keeps one: more than an arena has slots (ADR 0196)",
    swb_args=RUN,
    time_limit_s=20,
    rss_limit_mib=400,
    expect_log="rounds done 150",
)
def removed_nodes_three_million() -> Page:
    return rounds(150, "", DROP)


@case(
    "300,000 detached trees that an array keeps, and searches that find each of them again "
    "(ADR 0196)",
    swb_args=RUN,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="rounds done 40",
)
def removed_nodes_among_kept_trees() -> Page:
    setup = (
        "const kept = []; "
        "for (let k = 0; k < 300000; k++) kept.push(document.createElement('b'))"
    )
    return rounds(40, setup, DROP)


@case(
    "20,000 observers, each of the same two detached nodes and one of its own, in a cycle with "
    "their callbacks (ADR 0196)",
    swb_args=RUN,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="rounds done 10",
)
def removed_nodes_with_observers() -> Page:
    step = (
        "const a = document.createElement('p'), b = document.createElement('p'); "
        "for (let k = 0; k < 2000; k++) { const own = document.createElement('i'); "
        "const o = new MutationObserver(() => own); "
        "for (const n of [a, b, own]) o.observe(n, { attributes: true }); own.o = o; }" + DROP
    )
    return rounds(10, "", step)


@case(
    "Detached chains of 100,000 elements, and 2,000 documents whose elements went to one another "
    "(ADR 0196)",
    swb_args=RUN,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="rounds done 5",
)
def removed_nodes_deep_and_documents() -> Page:
    step = (
        "let top = document.createElement('b'); for (let k = 0; k < 100000; k++) { "
        "const up = document.createElement('b'); up.append(top); top = up; } "
        "let last = document; for (let k = 0; k < 400; k++) { "
        "const d = document.implementation.createHTMLDocument('x'); "
        "d.body.append(last.createElement('p')); last = d; }"
    )
    return rounds(5, "", step)


@case(
    "A page that keeps 1,040,000 nodes, almost all that an arena holds, and replaces 1,000 in each "
    "of 300 tasks (ADR 0196): the searches leave it time to run",
    swb_args=RUN,
    time_limit_s=40,
    rss_limit_mib=1024,
    expect_log="rounds done 300",
)
def removed_nodes_in_a_full_arena() -> Page:
    setup = (
        "const kept = []; for (let k = 0; k < 104; k++) { const d = document.createElement('div'); "
        "d.innerHTML = '<br>'.repeat(9999); kept.push(d); }"
    )
    return rounds(300, setup, "home.innerHTML = '<br>'.repeat(1000)")


@case(
    "5,000 editors that a script keeps after it removed them, each with an undo (ADR 0196)",
    swb_args=RUN,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="rounds done 20",
)
def removed_nodes_with_undo() -> Page:
    step = (
        "for (let k = 0; k < 250; k++) { const e = document.createElement('div'); "
        "e.contentEditable = true; e.innerHTML = '<b>one</b> two'; home.append(e); "
        "getSelection().selectAllChildren(e); document.execCommand('delete'); "
        "if (k % 2) kept.push(e); e.remove(); }" + DROP
    )
    return rounds(20, "const kept = []", step)
