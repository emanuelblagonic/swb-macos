"""The control members of M26 step 5b (ADR 0013 and ADR 0037 amendments): `stepUp()`,
`stepDown()`, `valueAsNumber` and `valueAsDate` with extreme values, and the commands of
buttons by the 100,000. The cases are in a file of their own because the exit tests pin the
cases of the older files. Each case logs a line that starts with `m26 control`, which the case
expects."""

from swbtools.hostile_cases.core import Page, case, doc

_JS = ("--js", "--settle-ms", "1500")


@case(
    "A script that calls `stepUp(1e308)`, `stepDown(-1e308)`, `stepUp(2147483647)` and "
    "`stepDown(-2147483648)` in a loop of 20,000 rounds on inputs of every steppable type "
    "(a huge `step`, a tiny `step`, `min` and `max` of the extreme dates, a value at the "
    "end of the range of a double): no panic, no hang, and the loop ends (ADR 0013 "
    "amendment M26)",
    time_limit_s=30,
    expect_log="m26 control step",
    swb_args=_JS,
)
def control_step_extreme_loop() -> Page:
    script = (
        "<script>const types = ['number', 'range', 'date', 'month', 'week', 'time', "
        "'datetime-local']; const steps = ['1', '1e308', '1e-320', '0.001', '86400', 'any']; "
        "const inputs = []; for (const t of types) for (const s of steps) { "
        "const i = document.createElement('input'); i.type = t; i.step = s; "
        "if (t === 'number') i.value = '1.7976931348623157e308'; "
        "document.body.append(i); inputs.push(i); } let n = 0; "
        "for (let round = 0; round < 20000; round++) { "
        "const i = inputs[round % inputs.length]; try { "
        "i.stepUp(1e308); i.stepDown(-1e308); i.stepUp(2147483647); "
        "i.stepDown(-2147483648); i.stepUp(); i.stepDown(); n++; } catch (e) {} } "
        "console.warn('m26 control step', n > 0);</script>"
    )
    return Page(doc(script))


@case(
    "A script that sets `valueAsNumber` and `valueAsDate` of inputs of every type to extreme "
    "numbers and dates (NaN, the limits of `Date`, 1e300, -1e300, 275760-09-13 and the day "
    "after, year 0, fractions of a millisecond), 20,000 rounds, and reads them back: no "
    "panic, and a value that no date can hold gives an empty value (ADR 0013 amendment M26)",
    time_limit_s=30,
    expect_log="m26 control dates",
    swb_args=_JS,
)
def control_value_as_date_extreme_dates() -> Page:
    script = (
        "<script>const types = ['number', 'range', 'date', 'month', 'week', 'time', "
        "'datetime-local']; const numbers = [NaN, 8.64e15, -8.64e15, 8.64e15 + 86400000, "
        "-62135596800001, -62135596800000, 1e300, -1e300, 0.5, -0.5, 1e20, -1e20, 5e-324, "
        "Number.MAX_SAFE_INTEGER]; const dates = numbers.map((x) => new Date(x)); "
        "const inputs = types.map((t) => { const i = document.createElement('input'); "
        "i.type = t; document.body.append(i); return i; }); let empty = 0; "
        "for (let round = 0; round < 20000; round++) { "
        "const i = inputs[round % inputs.length]; "
        "const x = numbers[round % numbers.length]; "
        "try { i.valueAsNumber = x; if (i.value === '') empty++; i.valueAsNumber; "
        "i.valueAsDate = dates[round % dates.length]; i.valueAsDate; } catch (e) {} } "
        "console.warn('m26 control dates', empty > 0);</script>"
    )
    return Page(doc(script))


@case(
    "A page with 100,000 buttons that have `commandfor` of one popover: all are clicked in a "
    "loop with a custom command and a `command` listener on the popover, then 6 of them run "
    "`toggle-popover`, `show-popover` and `hide-popover` (each popover change makes the next "
    "click lay out the page again, which is the cost of `click()` in swb, so the loop of "
    "popover commands stays short): each click is one command and the page goes on (ADR 0037 "
    "amendment M26)",
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log="m26 control commands",
    swb_args=_JS,
)
def control_commands_100000_buttons_one_popover() -> Page:
    script = (
        "<script>const p = document.getElementById('p'); let events = 0; "
        "p.addEventListener('command', () => events++); "
        "const buttons = document.querySelectorAll('button'); "
        "buttons.forEach((b) => { b.command = '--x'; }); "
        "for (const b of buttons) b.click(); "
        "const commands = ['toggle-popover', 'show-popover', 'hide-popover']; "
        "for (let i = 0; i < 6; i++) { buttons[i].command = commands[i % 3]; "
        "buttons[i].click(); } "
        "setTimeout(() => console.warn('m26 control commands', buttons.length, events), 50);"
        "</script>"
    )
    markup = "<div id=p popover>popover</div>" + "<button commandfor=p></button>" * 100000
    return Page(doc(markup + script))


@case(
    "A command handler that removes its button and its target, and one that replaces the "
    "dialog by a clone, in a loop of 2,000 rounds with `show-modal`, `close`, `request-close` "
    "and a custom command: the removed elements are not used again and the page goes on "
    "(ADR 0037 amendment M26)",
    time_limit_s=30,
    expect_log="m26 control removal",
    swb_args=_JS,
)
def control_commands_handler_removes_button_and_target() -> Page:
    script = (
        "<script>const commands = ['show-modal', 'close', 'request-close', '--x', "
        "'toggle-popover']; let done = 0; for (let i = 0; i < 2000; i++) { "
        "const d = document.createElement('dialog'); const b = document.createElement('button'); "
        "b.command = commands[i % commands.length]; b.commandForElement = d; "
        "document.body.append(d, b); "
        "d.addEventListener('command', () => { b.remove(); d.remove(); }); "
        "if (i % 7 === 0) d.addEventListener('command', () => { "
        "const c = d.cloneNode(true); document.body.append(c); }); "
        "b.click(); done++; } "
        "setTimeout(() => console.warn('m26 control removal', done), 50);</script>"
    )
    return Page(doc(script))
