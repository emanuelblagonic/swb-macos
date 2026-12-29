"""The animations of scripts (ADR 0076, M28 steps 3a and 3b): 100,000 calls of
`Element.animate()` on one element and on 10,000 elements (the record limit of ADR 0044
section 11 counts them with the CSS animations), keyframes with 1,000 offsets and 200
properties, infinite iterations of tiny durations, a call of `animate()` in each animation
frame for 10 s, and (step 3b) `commitStyles()` in a loop, chains of `finish` listeners,
filling animations that replace each other, `reverse()` and `updatePlaybackRate()` in a
loop, and elements with animations that a script removes in a loop."""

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


@case(
    "100,000 calls of `commitStyles()` of a filling animation on one element, each after a "
    "new `currentTime` (ADR 0076, M28 step 3b): each call computes the style of the target "
    "and writes the `style` attribute, and a script logs `commit done` with the last value",
    time_limit_s=15,
    rss_limit_mib=512,
    swb_args=RUNNING,
    expect_log="commit done 100000",
)
def web_animations_commit_styles_loop() -> Page:
    script = (
        "<script>const a = document.getElementById('a');"
        "const x = a.animate({opacity: [0, 1], width: ['1px', '100px']},"
        " {duration: 1000, fill: 'forwards'}); x.pause(); let n = 0;"
        "for (let i = 0; i < 100000; i++) { x.currentTime = i % 1000; x.commitStyles(); n++ }"
        "console.warn('commit done ' + n + ' ' + a.style.opacity);</script>"
    )
    return Page(doc("<div id=a>x</div>" + script, "#a{height:5px}"))


@case(
    "A chain of 100,000 animations in which each `finish` listener starts the next animation "
    "and finishes it (ADR 0076, M28 step 3b): one event per animation frame in virtual time, "
    "no growth of the records, and a script logs `chain done` with the length",
    time_limit_s=15,
    rss_limit_mib=512,
    swb_args=virtual_run(1_800_000),
    expect_log="chain done 100000",
)
def web_animations_finish_chain() -> Page:
    script = (
        "<script>const a = document.getElementById('a'); let n = 0;"
        "function next() { if (++n >= 100000) {"
        " console.warn('chain done ' + n + ' ' + document.getAnimations().length); return }"
        " const x = a.animate({opacity: [0, 1]}, 1); x.addEventListener('finish', next);"
        " x.finish() }"
        "next();</script>"
    )
    return Page(doc("<div id=a>x</div>" + script, "#a{height:5px}"))


@case(
    "10,000 filling animations of `opacity` on one element in each of 30 animation frames "
    "(ADR 0076, M28 step 3b): the animations of the earlier frames are replaced and removed "
    "(`remove` events for those with a handler), and a script logs `replace done` with the "
    "number of animations that are left",
    time_limit_s=15,
    rss_limit_mib=1024,
    swb_args=virtual_run(2000),
    expect_log="replace done",
)
def web_animations_replaced_each_frame() -> Page:
    script = (
        "<script>const a = document.getElementById('a'); let frames = 0, removed = 0;"
        "function step() { for (let i = 0; i < 10000; i++) {"
        " const x = a.animate({opacity: [0, 1]}, {duration: 1, fill: 'forwards'});"
        " if (i % 100 == 0) x.onremove = () => removed++ }"
        " if (++frames < 30) requestAnimationFrame(step);"
        " else setTimeout(() => console.warn('replace done ' + a.getAnimations().length + ' '"
        " + (removed > 0)), 500) }"
        "requestAnimationFrame(step);</script>"
    )
    return Page(doc("<div id=a>x</div>" + script, "#a{height:5px}"))


@case(
    "`reverse()`, `updatePlaybackRate()` and `play()` in a loop of 100,000 calls on one "
    "animation, and 10,000 each on 1,000 animations, with extreme rates (ADR 0076, M28 step 3b): "
    "no state goes wrong, and a script logs `rate loop done` with the play state",
    time_limit_s=15,
    rss_limit_mib=512,
    swb_args=RUNNING,
    expect_log="rate loop done",
)
def web_animations_rate_loop() -> Page:
    script = (
        "<script>const a = document.getElementById('a'); const rates = [1, -1, 1e-300, -1e300,"
        " 0, 2.5, 1e308, -1e-308];"
        "const x = a.animate({opacity: [0, 1]}, {duration: 1000, iterations: 3});"
        "for (let i = 0; i < 100000; i++) { try { x.updatePlaybackRate(rates[i % 8]);"
        " if (i % 3 == 0) x.reverse(); if (i % 5 == 0) x.play(); if (i % 7 == 0) x.pause() }"
        " catch (e) { if (!(e instanceof DOMException)) throw e } }"
        "const many = Array.from({length: 1000}, () => a.animate({opacity: [0, 1]}, 5000));"
        "for (let k = 0; k < 10; k++) for (const y of many) { y.updatePlaybackRate(rates[k % 8]);"
        " y.reverse() }"
        "console.warn('rate loop done ' + x.playState + ' ' + many.length);</script>"
    )
    return Page(doc("<div id=a>x</div>" + script, "#a{height:5px}"))


@case(
    "200,000 elements with an animation without an end or with a fill, each removed by a "
    "script, 5,000 in each of 40 tasks (ADR 0076, M28 step 3b, the late phase of the garbage "
    "collector): the memory stays bounded and a script logs `lost done` with the number of "
    "tasks. That the animations are freed is checked by the engine test "
    "`animations_of_lost_elements_go` (the record limit bounds the memory here too)",
    time_limit_s=15,
    rss_limit_mib=512,
    swb_args=virtual_run(10_000),
    expect_log="lost done 40",
)
def web_animations_lost_elements() -> Page:
    script = (
        "<script>let n = 0;"
        "function f() { for (let i = 0; i < 5000; i++) {"
        " const d = document.createElement('div'); document.body.append(d);"
        " const x = d.animate({opacity: [.25, .25]}, i % 2 ? {duration: 100, iterations: Infinity}"
        " : {duration: 1, fill: 'forwards'}); if (i % 2 == 0) x.finish(); d.remove() }"
        " if (++n < 40) setTimeout(f, 50);"
        " else setTimeout(() => console.warn('lost done ' + n), 300) } f();</script>"
    )
    return Page(doc(script, "div{height:1px}"))
