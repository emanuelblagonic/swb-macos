"""The animations of scripts (ADR 0076, M28 step 3a): 100,000 calls of `Element.animate()` on
one element and on 10,000 elements (the record limit of ADR 0044 section 11 counts them with the
CSS animations), keyframes with 1,000 offsets and 200 properties, infinite iterations of tiny
durations, and a call of `animate()` in each animation frame for 10 s."""

from swbtools.hostile_cases.core import RUNNING, Page, case, doc, virtual_run

LIMIT_LOG = "animations: the page has 100000 animations"
"""The warning of the record limit (ADR 0044 section 11)."""


@case(
    "100,010 calls of `animate()` on one element (ADR 0076, the record limit of ADR 0044 "
    "section 11): 100,000 records, the animations past the limit stay idle (one warning), the "
    "finished ones rest, and a script logs `animate one done` with the counts",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=RUNNING,
    expect_log=(LIMIT_LOG, "animate one done 100010 100000 idle"),
)
def web_animations_100000_on_one_element() -> Page:
    script = (
        "<script>const a = document.getElementById('a'); const all = [];"
        "for (let i = 0; i < 100010; i++) all.push(a.animate({opacity: [0, 1]}, 1000 + i % 7));"
        "const last = all[all.length - 1]; last.play();"
        "console.warn('animate one done ' + all.length + ' ' + a.getAnimations().length + ' '"
        " + last.playState);"
        "setTimeout(() => console.warn('animate one end ' + a.getAnimations().length), 2500);"
        "</script>"
    )
    return Page(doc("<div id=a>x</div>" + script, "#a{width:50px;height:50px}"))


@case(
    "10 calls of `animate()` on each of 10,000 elements, of `opacity`, `transform` and "
    "`width` (ADR 0076): the effect stacks of 10,000 targets run for 2.5 s of virtual time, "
    "and a script logs `animate many done` with the number of animations",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=RUNNING,
    expect_log="animate many done 100000",
)
def web_animations_10000_elements() -> Page:
    script = (
        "<script>const all = document.querySelectorAll('i');"
        "const frames = [{opacity: [0, 1]}, {transform: ['none', 'translateX(10px)']},"
        " {width: ['1px', '9px']}];"
        "for (const e of all) for (let k = 0; k < 10; k++)"
        " e.animate(frames[k % 3], {duration: 500 + k, iterations: Infinity,"
        " composite: k % 2 ? 'add' : 'replace'});"
        "console.warn('animate many done ' + document.getAnimations().length);</script>"
    )
    body = "<i></i>" * 10_000 + script
    return Page(doc(body, "i{display:inline-block;height:2px}"))


@case(
    "Keyframes with 1,000 offsets and 200 properties (190 custom properties and 10 longhands) "
    "in both forms of `animate()` (ADR 0076): the keyframes are parsed once, each frame "
    "interpolates 200 properties, and a script logs `keyframes done` with the number of "
    "keyframes that `getKeyframes()` gives",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=RUNNING,
    expect_log="keyframes done 1000 1000",
)
def web_animations_1000_offsets_200_properties() -> Page:
    script = (
        "<script>const a = document.getElementById('a');"
        "const names = Array.from({length: 190}, (_, i) => '--p' + i).concat(['opacity',"
        " 'width', 'height', 'left', 'top', 'marginLeft', 'paddingTop', 'color',"
        " 'backgroundColor', 'borderTopWidth']);"
        "const value = (n, i) => n.startsWith('--') ? String(i)"
        " : n === 'opacity' ? String(i / 1000)"
        " : /olor/.test(n) ? 'rgb(' + i % 256 + ', 0, 0)' : (i % 50) + 'px';"
        "const list = Array.from({length: 1000}, (_, i) =>"
        " Object.fromEntries(names.map(n => [n, value(n, i)])));"
        "const lists = Object.fromEntries(names.map(n =>"
        " [n, Array.from({length: 1000}, (_, i) => value(n, i))]));"
        "const x = a.animate(list, {duration: 2000, iterations: Infinity});"
        "const y = a.animate(lists, {duration: 1500, iterations: Infinity, composite: 'add'});"
        "console.warn('keyframes done ' + x.effect.getKeyframes().length + ' '"
        " + y.effect.getKeyframes().length);</script>"
    )
    return Page(doc("<div id=a>x</div>" + script, "#a{position:relative}"))


@case(
    "`iterations: Infinity` with durations of 1e-300 ms, 1e-9 ms, 0.001 ms and 1 ms on 1,000 "
    "elements, with `steps()` and `alternate` (ADR 0076, ADR 0044 section 11): the current "
    "iteration is computed, not counted, the frames need no more updates than a CSS animation, "
    "and a script logs `tiny done` with a value of the timing",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=RUNNING,
    expect_log="tiny done",
)
def web_animations_infinite_tiny_durations() -> Page:
    script = (
        "<script>const all = document.querySelectorAll('i'); const durations = [1e-300, 1e-9,"
        " 1e-3, 1]; let k = 0;"
        "for (const e of all) { const d = durations[k++ % 4];"
        " e.animate({opacity: [0, 1], transform: ['none', 'rotate(1turn)']}, {duration: d,"
        " iterations: Infinity, direction: 'alternate', easing: k % 2 ? 'steps(3)' : 'ease'}); }"
        "setTimeout(() => console.warn('tiny done ' + all[0].getAnimations()[0].effect"
        ".getComputedTiming().currentIteration + ' ' + getComputedStyle(all[2]).opacity), 2000);"
        "</script>"
    )
    return Page(doc("<i></i>" * 1000 + script, "i{display:inline-block;width:2px;height:2px}"))


@case(
    "A call of `animate()` in each animation frame for 10 s of virtual time, each of 300 ms "
    "on a new element that a later frame removes (ADR 0076): the finished animations rest "
    "and their records go with their objects, and a script logs `each frame done` with the "
    "number of frames",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=virtual_run(11_000),
    expect_log="each frame done",
)
def web_animations_animate_each_frame() -> Page:
    script = (
        "<script>const start = performance.now(); let frames = 0; const kept = [];"
        "function step(now) { frames++; const e = document.body.appendChild("
        "document.createElement('i')); e.animate({opacity: [0, 1], transform: ['none',"
        " 'scale(2)']}, 300); kept.push(e); if (kept.length > 20) kept.shift().remove();"
        " if (now - start < 10000) requestAnimationFrame(step);"
        " else console.warn('each frame done ' + frames + ' ' + document.getAnimations().length); }"
        "requestAnimationFrame(step);</script>"
    )
    return Page(doc(script, "i{display:block;width:5px;height:5px}"))
