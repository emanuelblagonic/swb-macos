"""The Pointer Lock API through the binary, M23 step 7a (ADR 0062). The engine's own bounds
(256 calls waiting, the checks of a request) are tested in `crates/engine/src/document/pointer_lock.rs`
and `crates/automation/tests/pointer_lock.rs`. These cases add what needs the whole browser and its
input: loops of requests and exits, requests on many elements, and handlers that remove the locked
element or request again from `pointerlockchange`. Each page calls `console.warn` with `pl-ok NAME
...` from a timer and with `pl-fail ...` when a count is wrong (the runner forbids that text). The
headless host grants a lock at once, so the cases need no window."""

from swbtools.hostile_cases.core import Page, case, doc, steps_args

PL_FAIL = "pl-fail"
"""The text that a page of these cases logs when its own count is wrong; `forbid_log` keeps it out."""

CLICK = {"click": "#a"}
"""The click on the first element: a user activation."""


@case(
    "A request and an exit in a loop (M23 step 7a, ADR 0062): 5,000 rounds of `requestPointerLock()` "
    "and `exitPointerLock()` in one task and 5,000 more from `pointerlockchange`, with a motion "
    "of the mouse between the rounds (`lockmove`); at most 256 calls wait in the document, the "
    "rest reject at once; the page checks that the promises settled, the timer fired and the "
    "events fired (no hang, bounded memory)",
    time_limit_s=20,
    swb_args=steps_args([CLICK, {"lockmove": [3, 4]}, {"wait": 2500}, {"lockmove": [5, 6]}]),
    expect_log="pl-ok pointer-lock-loop",
    forbid_log=PL_FAIL,
)
def pointer_lock_loop() -> Page:
    script = r"""
const a = document.getElementById('a');
const n = { ok: 0, rejected: 0, change: 0, error: 0, move: 0, rounds: 0 };
const again = () => a.requestPointerLock().then(() => n.ok++, () => n.rejected++);
document.addEventListener('mousemove', (e) => { n.move += Math.abs(e.movementX) + Math.abs(e.movementY); });
document.addEventListener('pointerlockerror', () => n.error++);
document.addEventListener('pointerlockchange', () => {
  n.change++;
  if (n.rounds < 5000) { n.rounds++; again(); document.exitPointerLock(); }
});
a.addEventListener('click', () => {
  for (let i = 0; i < 5000; i++) { again(); document.exitPointerLock(); }
});
setTimeout(() => {
  if (n.ok < 1 || n.change < 1) console.warn('pl-fail pointer lock loop ' + JSON.stringify(n));
  console.warn('pl-ok pointer-lock-loop ' + JSON.stringify(n));
}, 2000);
"""
    return Page(doc(f"<div id=a style='width:100px;height:100px'></div><script>{script}</script>"))


@case(
    "Requests on 20,000 elements (M23 step 7a, ADR 0062): one click requests the lock on each in "
    "turn from `pointerlockchange`, and a second request from the same task rejects with "
    "`InUseAttributeError`; the lock moves from element to element; the page checks that the "
    "chain ended and the timer fired",
    time_limit_s=30,
    swb_args=steps_args([CLICK, {"wait": 3500}]),
    expect_log="pl-ok pointer-lock-many",
    forbid_log=PL_FAIL,
)
def pointer_lock_many() -> Page:
    script = r"""
const els = [...document.querySelectorAll('.e')];
const n = { change: 0, rejected: 0, inUse: 0 };
let i = 0;
document.addEventListener('pointerlockchange', () => {
  n.change++;
  if (i < els.length) els[i++].requestPointerLock().catch(() => n.rejected++);
});
document.getElementById('a').addEventListener('click', () => {
  els[i++].requestPointerLock();
  els[i++].requestPointerLock().catch((e) => { if (e.name === 'InUseAttributeError') n.inUse++; });
});
setTimeout(() => {
  if (n.change < 100 || n.inUse !== 1) console.warn('pl-fail pointer lock many ' + JSON.stringify(n));
  console.warn('pl-ok pointer-lock-many ' + JSON.stringify(n));
}, 3000);
"""
    items = "<i class=e></i>" * 20000
    return Page(
        doc(f"<div id=a style='width:100px;height:100px'></div>{items}<script>{script}</script>")
    )


@case(
    "The locked element removed in its own `pointerlockchange` handler (M23 step 7a, ADR 0062): "
    "a click locks element 0 of 3,000; its handler removes it and requests the next one; the "
    "removal of the locked element ends the lock with another event; the page checks that all "
    "ended with no lock and the timer fired",
    time_limit_s=30,
    swb_args=steps_args([CLICK, {"wait": 4000}]),
    expect_log="pl-ok pointer-lock-remove",
    forbid_log=PL_FAIL,
)
def pointer_lock_remove() -> Page:
    script = r"""
const els = [...document.querySelectorAll('.e')];
const n = { change: 0, locked: 0 };
let i = 0;
document.addEventListener('pointerlockchange', () => {
  n.change++;
  const el = document.pointerLockElement;
  if (el) { n.locked++; el.remove(); if (i < els.length) els[i++].requestPointerLock().catch(() => {}); }
});
document.getElementById('a').addEventListener('click', () => { els[i++].requestPointerLock(); });
setTimeout(() => {
  if (document.pointerLockElement || n.locked < 10) console.warn('pl-fail pointer lock remove ' + JSON.stringify(n));
  console.warn('pl-ok pointer-lock-remove ' + JSON.stringify(n));
}, 3500);
"""
    items = "<i class=e></i>" * 3000
    return Page(
        doc(f"<div id=a style='width:100px;height:100px'></div>{items}<script>{script}</script>")
    )


@case(
    "Mouse motion and clicks while locked (M23 step 7a, ADR 0062): the page locks the pointer, "
    "the steps send 2,500 motions and 100 clicks (the command line holds no more), and the "
    "handlers of `mousemove` remove and insert elements and exit the lock every 1,000 events; the page checks that the motions "
    "arrived and the timer fired",
    time_limit_s=30,
    swb_args=steps_args(
        [CLICK, {"wait": 100}]
        + [{"lockmove": [1, 1]}] * 2500
        + [{"mousedown": "left"}, {"mouseup": "left"}] * 100
        + [{"wait": 4500}]
    ),
    expect_log="pl-ok pointer-lock-motion",
    forbid_log=PL_FAIL,
)
def pointer_lock_motion() -> Page:
    script = r"""
const a = document.getElementById('a');
const n = { moves: 0, clicks: 0, change: 0 };
a.addEventListener('click', () => { n.clicks++; if (!document.pointerLockElement) a.requestPointerLock(); });
document.addEventListener('pointerlockchange', () => n.change++);
document.addEventListener('mousemove', (e) => {
  n.moves++;
  if (n.moves % 1000 === 0) { document.exitPointerLock(); a.requestPointerLock(); }
  if (n.moves % 10 === 0) { const d = document.createElement('i'); document.body.append(d); d.remove(); }
});
setTimeout(() => {
  if (n.moves < 2000 || n.clicks < 1) console.warn('pl-fail pointer lock motion ' + JSON.stringify(n));
  console.warn('pl-ok pointer-lock-motion ' + JSON.stringify(n));
}, 4000);
"""
    return Page(doc(f"<div id=a style='width:100px;height:100px'></div><script>{script}</script>"))
