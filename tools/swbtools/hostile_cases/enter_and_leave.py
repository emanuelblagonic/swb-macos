"""Elements that enter and leave with transitions, and inert elements (ADR 0211): starting styles of
many elements, thousands of dialogs that leave, elements that move in each step. Each page has a
script that logs `... ok` at its end."""

from swbtools.hostile_cases.core import Page, case, doc

JS = ("--js", "--settle-ms", "500")
MOVES = (
    "transition:opacity 9s,translate 9s,display 9s allow-discrete,overlay 9s allow-discrete"
)


@case(
    "20,000 elements with 200 rules of `@starting-style` that appear together, hide and appear "
    "again: logs `starting styles ok` (ADR 0211)",
    time_limit_s=60,
    expect_log="starting styles ok",
    swb_args=JS,
)
def enter_20000_elements_with_starting_styles() -> Page:
    rules = "".join(f"@starting-style{{.a{i % 7}{{opacity:{i / 200}}}}}" for i in range(200))
    css = f"p{{{MOVES};margin:0}}{rules}.h p{{display:none}}"
    script = """
const root = document.getElementById('r');
root.innerHTML = Array.from({length: 20000}, (_, i) => `<p class=a${i % 7}>x</p>`).join('');
for (const name of ['h', '', 'h', '']) { root.className = name; root.offsetWidth; }
console.warn('starting styles ok', document.getAnimations().length);
"""
    return Page(doc(f"<div id=r></div><script>{script}</script>", css))


@case(
    "2,000 modal dialogs and 2,000 popovers that open and leave with a transition of `overlay`, "
    "and the removal of all of them while they leave: logs `leaving ok` (ADR 0211 section 2)",
    time_limit_s=60,
    expect_log="leaving ok",
    swb_args=JS,
)
def leave_with_4000_top_layer_elements() -> Page:
    css = f"dialog,[popover]{{{MOVES}}}"
    script = """
const root = document.getElementById('r');
root.innerHTML = '<dialog>d</dialog><div popover=manual>p</div>'.repeat(2000);
const dialogs = [...root.querySelectorAll('dialog')];
const popovers = [...root.querySelectorAll('[popover]')];
for (const d of dialogs) d.showModal();
for (const p of popovers) p.showPopover();
root.offsetWidth;
for (const d of dialogs) d.close();
for (const p of popovers) p.hidePopover();
root.offsetWidth;
for (const d of dialogs.slice(0, 1000)) d.remove();
root.offsetWidth;
root.textContent = '';
document.elementFromPoint(5, 5);
console.warn('leaving ok');
"""
    return Page(doc(f"<div id=r></div><script>{script}</script>", css))


@case(
    "An element with 20,000 animated descendants that moves 50 times, 100,000 inert elements whose "
    "`inert` changes 50 times, and 5,000 calls of `focus()` in them: logs `moves ok` (ADR 0211)",
    time_limit_s=60,
    expect_log="moves ok",
    swb_args=JS,
)
def move_animated_and_inert_elements() -> Page:
    css = "@keyframes k{from{opacity:0}}.k i{animation:k 9s}"
    script = """
const make = (tag, n) => {
  const e = document.createElement('div');
  e.innerHTML = tag.repeat(n);
  return e;
};
const animated = make('<i>x</i>', 20000);
const many = make('<b></b>', 100000);
const buttons = make('<button></button>', 5000);
animated.className = 'k';
document.body.append(animated, many, buttons);
for (let i = 0; i < 50; i++) {
  document.body.append(animated);
  if (i % 10 == 0) document.body.offsetWidth;
}
for (let i = 0; i < 50; i++) {
  many.inert = i % 2 == 0;
  if (i % 10 == 0) document.elementFromPoint(5, 5);
}
buttons.inert = true;
for (const b of buttons.children) b.focus();
console.warn('moves ok');
"""
    return Page(doc(f"<script>{script}</script>", css))
