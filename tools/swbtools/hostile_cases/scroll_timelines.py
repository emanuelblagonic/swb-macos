"""Animations that follow a scroll offset (ADR 0210): many of them, many names, keyframes in ranges,
animations that change the size that they measure, and a script that changes the timelines of all in
each frame. The pages with a script log `... ok` at its end."""

from swbtools.hostile_cases.core import Page, case, doc, nest

JS = ("--js", "--settle-ms", "500")
KEYFRAMES = (
    "@keyframes w{from{width:0px}to{width:200px}}"
    "@keyframes h{from{height:0px}to{height:900px}}"
)
READ = (
    "<script>scrollTo(0,200);document.body.offsetWidth;"
    "console.warn('scroll timelines ok')</script>"
)


@case(
    "10,000 boxes with a view timeline each, and 5,000 animations of 5,000 named timelines in one "
    "`timeline-scope`: a frame measures the layout once (ADR 0210)",
    time_limit_s=60,
    expect_log="scroll timelines ok",
    swb_args=JS,
)
def scroll_timelines_many() -> Page:
    names = range(5000)
    scope = ",".join(f"--n{i}" for i in names)
    subjects = "".join(f'<p style="view-timeline:--n{i}"></p>' for i in names)
    users = "".join(f'<p class=n style="animation-timeline:--n{i}"></p>' for i in names)
    css = (
        KEYFRAMES
        + "p{height:9px;margin:0}.v,.n{animation:w linear both}.v{animation-timeline:view()}"
    )
    body = f'<div style="timeline-scope:{scope}">{subjects}{users}</div>'
    return Page(doc("<p class=v></p>" * 10000 + body + READ, css))


@case(
    "4,000 boxes that each define the same 1,000 timelines, all in the `timeline-scope` of 100 "
    "nested boxes, and 500 animations of these: only names that an animation asks for cost work "
    "(ADR 0210)",
    time_limit_s=60,
    expect_log="scroll timelines ok",
    swb_args=JS,
)
def scroll_timelines_of_one_thousand_names() -> Page:
    names = ",".join(f"--n{i}" for i in range(1000))
    users = "".join(f'<p class=n style="animation-timeline:--n{i}"></p>' for i in range(500))
    css = (
        KEYFRAMES
        + "p{height:9px;margin:0}.n{animation:w linear both}"
        + f".s{{timeline-scope:{names}}}.d{{view-timeline-name:{names}}}"
    )
    scopes = nest("<div class=s>", "</div>", 100, users + "<p class=d></p>" * 4000)
    return Page(doc(scopes + READ, css))


@case(
    "1,000 boxes whose animation follows their own view and changes their height, in the page and "
    "in scroll containers: the page comes to rest (ADR 0210 section 4)",
    time_limit_s=60,
    expect_log="scroll timelines ok",
    swb_args=JS,
)
def scroll_timelines_that_change_themselves() -> Page:
    css = (
        KEYFRAMES
        + ".v{animation:h linear both;animation-timeline:view()}.s{overflow:auto;height:100px}"
    )
    boxes = "<div class=v>x</div>" * 500
    inner = '<div class="s"><div class=v>x</div><div class=v>y</div></div>' * 250
    return Page(doc(boxes + inner + READ, css))


@case(
    "20,000 keyframes in a named range of two properties on 100 boxes, and `timeline-scope` on 400 "
    "nested boxes: a sample copies only the keyframes around the progress (ADR 0210)",
    time_limit_s=60,
    expect_log="scroll timelines ok",
    swb_args=JS,
)
def scroll_timelines_with_many_keyframes() -> Page:
    frames = "".join(
        f"entry {i * 0.005:.3f}%{{width:{i}px;height:{i % 50}px}}" for i in range(20000)
    )
    css = (
        f"@keyframes k{{{frames}}}.s{{timeline-scope:--a,--b}}"
        ".v{animation:k linear both;animation-timeline:view()}"
    )
    scopes = nest("<div class=s>", "</div>", 400, "<p class=v></p>")
    return Page(doc("<div class=v>x</div>" * 100 + scopes + READ, css))


@case(
    "A script that moves the scroll offset and changes the timeline of 2,000 boxes in each of 60 "
    "frames, with ranges and offsets of 1e30 (ADR 0210)",
    time_limit_s=60,
    expect_log="scroll timelines ok",
    swb_args=("--js", "--settle-ms", "3000"),
)
def scroll_timelines_changed_in_each_frame() -> Page:
    css = (
        KEYFRAMES
        + "#s{overflow:auto;height:100px}"
        + ".v{height:2px;animation:w linear both;animation-timeline:view()}"
        + ".b{height:9px;animation:w 1e30s linear 1e30 both;animation-range:-1e30% 1e30%;"
        + "animation-timeline:view(1e30px -1e30px)}"
    )
    script = """
const boxes = document.querySelectorAll('.v');
let n = 0;
(function frame() {
  n++;
  s.scrollTop = n;
  for (const e of boxes) e.style.animationTimeline = n % 2 ? 'view()' : 'scroll()';
  if (n < 60) requestAnimationFrame(frame); else console.warn('scroll timelines ok');
})();
"""
    boxes = "<div class=v></div>" * 2000 + "<div class=b></div>" * 100
    return Page(doc(f"<div id=s>{boxes}</div><script>{script}</script>", css))
