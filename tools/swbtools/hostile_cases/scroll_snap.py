"""Scroll snapping in a hostile page (M28 step 9, ADR 0077 section 13):

- 100,000 snap areas in one container: the walk for the areas is one pass, a choice of a snap
  position is one pass over the areas of its container;
- snap containers nested 1,000 deep, each an area of the one above;
- a layout change in each frame of a snapping container: each layout moves the container to the
  element that it is snapped to, and the areas are found again;
- a wheel storm on a mandatory container with 10,000 areas: 3,000 notches, each followed by a
  move to a snap position.

Limits: a document pays for snapping only when a scroll container has `scroll-snap-type`; a
choice costs one pass over the areas of the container (`engine/src/snap.rs`), once for each input
event, script call and layout.
"""

from swbtools.hostile_cases.core import Page, case, doc, steps_args, virtual_run


@case(
    "100,000 snap areas in one container (ADR 0077 section 13): the layout finds them in one "
    "walk and each `scrollTo` and `scrollBy` of 300 calls chooses a position in one pass over "
    "them; the container ends on a multiple of 20 px",
    time_limit_s=40,
    rss_limit_mib=1536,
    swb_args=virtual_run(1_000),
    expect_log="areas ok",
)
def snap_100000_areas() -> Page:
    areas = "<div class=a></div>" * 100_000
    css = (
        "#c{width:300px;height:200px;overflow:auto;scroll-snap-type:y mandatory}"
        ".a{height:20px;scroll-snap-align:start}"
    )
    script = (
        "<script>const c = document.getElementById('c'); let ok = true;"
        "for (let i = 0; i < 300; i++) {"
        " if (i % 2) c.scrollBy(0, 37 + i); else c.scrollTo(0, (i * 7919) % 1900000);"
        " ok = ok && (c.scrollTop % 20 === 0 || c.scrollTop === c.scrollHeight - c.clientHeight); }"
        "setTimeout(() => console.warn('areas ' + (ok ? 'ok' : 'wrong ' + c.scrollTop)), 500);"
        "</script>"
    )
    return Page(doc(f"<div id=c>{areas}</div>{script}", css))


@case(
    "Snap containers nested 1,000 deep, each a snap area of the one above (ADR 0077 section "
    "13): the walk for the areas keeps one entry for each level, and scrolls of the innermost "
    "and the outermost container choose a position in their own areas",
    time_limit_s=40,
    rss_limit_mib=1536,
    swb_args=virtual_run(1_000),
    expect_log="nested ok",
)
def snap_containers_nested_1000_deep() -> Page:
    depth = 1000
    opening = "<div class=n><div class=s></div>" * depth
    closing = "</div>" * depth
    css = (
        ".n{overflow:auto;height:60px;scroll-snap-type:y mandatory;scroll-snap-align:start}"
        ".s{height:100px;scroll-snap-align:start}"
    )
    script = (
        "<script>const all = document.querySelectorAll('.n'); const inner = all[all.length - 1];"
        "const outer = all[0]; inner.scrollTo(0, 30); outer.scrollTo(0, 77); outer.scrollBy(0, 5);"
        "setTimeout(() => console.warn('nested ok ' + all.length + ' ' + inner.scrollTop"
        " + ' ' + outer.scrollTop), 500);</script>"
    )
    return Page(doc(f"{opening}{closing}{script}", css))


@case(
    "A layout change in each frame of a snapping container for 600 frames (ADR 0077 section 13): "
    "each layout finds the areas again and puts the container on the element that it is "
    "snapped to; the page goes on and the container stays on its element",
    time_limit_s=40,
    rss_limit_mib=1024,
    swb_args=virtual_run(11_000),
    expect_log="frames 600",
)
def snap_layout_change_every_frame() -> Page:
    items = "".join(f"<div class=i id=i{k}></div>" for k in range(2000))
    css = (
        "#c{width:300px;height:100px;overflow:auto;display:flex;scroll-snap-type:x mandatory}"
        ".i{flex:none;width:200px;height:100px;scroll-snap-align:start}"
    )
    script = (
        "<script>const c = document.getElementById('c'); c.scrollTo(2100, 0);"
        "const target = document.getElementById('i10'); let n = 0, kept = 0;"
        "(function f() {"
        " document.getElementById('i3').style.width = (200 + (n % 7)) + 'px';"
        " if (c.scrollLeft === target.offsetLeft) kept++;"
        " if (++n < 600) requestAnimationFrame(f);"
        " else console.warn('frames ' + n + ' ' + (kept > 500));"
        "})();</script>"
    )
    return Page(doc(f"<div id=c>{items}</div>{script}", css))


def storm_steps() -> list[dict[str, object]]:
    steps: list[dict[str, object]] = [{"hover": [50, 50]}]
    for i in range(3_000):
        steps.append({"wheel": [0, 120 if i % 3 else -240]})
    steps.append(
        {"eval": "console.warn('storm ok ' + (document.getElementById('c').scrollTop % 20)), 1"}
    )
    return steps


@case(
    "A wheel storm on a mandatory snap container with 10,000 areas (ADR 0077 section 13): 3,000 "
    "notches, each moves the container and chooses a snap position in one pass over the areas; "
    "the container ends on a snap position",
    time_limit_s=40,
    rss_limit_mib=1024,
    expect_log="storm ok 0",
    swb_args=steps_args(storm_steps()),
)
def snap_wheel_storm() -> Page:
    areas = "<div class=a></div>" * 10_000
    css = (
        "body{margin:0}#c{width:300px;height:200px;overflow:auto;scroll-snap-type:y mandatory}"
        ".a{height:20px;scroll-snap-align:start}"
    )
    return Page(doc(f"<div id=c>{areas}</div>", css))
