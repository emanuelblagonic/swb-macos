"""Smooth scrolling in a hostile page (M28 step 8, ADR 0077), on the virtual clock:

- `scrollTo()` to a new target in every frame for 10 s: each call starts the curve again (the
  offsets advance by a few px per frame), and one animation exists at any time;
- 10,000 scroll containers that scroll smoothly at once (one `scrollend` each at the end);
- `scrollend` listeners that start a new smooth scroll, in a chain of 10,000 (a new `scrollend`
  follows each, two frames after the end of the scroll);
- a smooth scroll over 10,000,000 px (the page is shorter: the target is clamped; the duration is
  at most 1.5 s whatever the distance);
- 10,000 smooth scrolls of one container in one task (each replaces the one before).

Limits: a running animation is one record of a node; a call replaces the record, so a page can
hold as many as it has scroll containers, and the step of a frame costs one pass over them.
"""

from swbtools.hostile_cases.core import Page, case, doc, virtual_run

TALL = "body{margin:0;height:200000px}"


@case(
    "scrollTo() to a new target in every frame for 10 s (ADR 0077): each call starts the curve "
    "again, so one animation runs at a time and its offsets advance each frame; the page goes on",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=virtual_run(11_000),
    expect_log="frames 600",
)
def smooth_scroll_retarget_every_frame() -> Page:
    return Page(
        doc(
            "<p>retarget</p><script>let i = 0; (function f() {"
            " scrollTo({top: 1000 + (i % 50) * 37 + i, behavior: 'smooth'});"
            " if (++i < 600) requestAnimationFrame(f);"
            " else console.warn('frames ' + i + ' ' + (scrollY > 0));"
            "})();</script>",
            TALL,
        )
    )


@case(
    "10,000 scroll containers that scroll smoothly at once (ADR 0077): the step of each frame "
    "moves them all, each fires one `scrollend`, and the lookups of the frame cost a constant "
    "for each container",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=virtual_run(3_000),
    expect_log="ended 10000",
)
def smooth_scroll_10000_containers() -> Page:
    boxes = "".join(f"<div class=c id=c{i}><div></div></div>" for i in range(10_000))
    css = ".c{width:40px;height:20px;overflow:auto;float:left}.c div{height:3000px}"
    return Page(
        doc(
            f"{boxes}<script>let ended = 0, started = 0;"
            "for (const c of document.querySelectorAll('.c')) {"
            " c.addEventListener('scrollend', () => ended++);"
            " c.scrollTo({top: 1000 + started++ % 100, behavior: 'smooth'}); }"
            "setTimeout(() => console.warn('ended ' + ended), 2500);</script>",
            css,
        )
    )


@case(
    "A chain of 10,000 smooth scrolls, each started by the `scrollend` of the one before (ADR "
    "0077): `scrollend` comes two frames after each, so the chain takes about 20,000 frames; the "
    "page goes on and each link is one record",
    time_limit_s=40,
    rss_limit_mib=1024,
    swb_args=virtual_run(800_000),
    expect_log="links 10000",
)
def smooth_scroll_scrollend_chain() -> Page:
    return Page(
        doc(
            "<p>chain</p><script>let n = 0;"
            "document.addEventListener('scrollend', () => {"
            " if (++n >= 10000) { console.warn('links ' + n); return; }"
            " scrollTo({top: n % 2 ? 0 : 3, behavior: 'smooth'}); });"
            "scrollTo({top: 3, behavior: 'smooth'});</script>",
            TALL,
        )
    )


@case(
    "A smooth scroll over 10,000,000 px and over infinity (ADR 0077): the target is clamped to "
    "the page; the duration is at most 1.5 s; a later scroll by infinity (0) changes nothing",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=virtual_run(3_000),
    expect_log="arrived true",
)
def smooth_scroll_ten_million_px() -> Page:
    return Page(
        doc(
            "<p>far</p><script>scrollTo({top: 1e7, behavior: 'smooth'});"
            "setTimeout(() => scrollBy({top: Infinity, behavior: 'smooth'}), 1800);"
            "setTimeout(() => console.warn('arrived ' + (scrollY === document.documentElement"
            ".scrollHeight - innerHeight)), 2400);</script>",
            TALL,
        )
    )


@case(
    "10,000 smooth scrolls of one container in one task (ADR 0077): each replaces the one before; "
    "one animation runs and one `scrollend` follows",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=virtual_run(3_000),
    expect_log="ends 1",
)
def smooth_scroll_10000_calls_in_one_task() -> Page:
    return Page(
        doc(
            "<p>calls</p><script>let ends = 0;"
            "document.addEventListener('scrollend', () => ends++);"
            "for (let i = 0; i < 10000; i++) scrollTo({top: 500 + i, behavior: 'smooth'});"
            "setTimeout(() => console.warn('ends ' + ends), 2500);</script>",
            TALL,
        )
    )
