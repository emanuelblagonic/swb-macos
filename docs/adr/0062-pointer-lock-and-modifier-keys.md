# ADR 0062: Pointer lock and modifier keys

- Status: accepted (M23 step 7a). Amended by M23 step 7b (section 8).
- Date: 2026-12-22
- Replaces the departure of ADR 0028 that Shift, Control, Alt and Meta
  alone fire no key events. Follows the fullscreen precedent of ADR 0048
  section 10 for a state that the host grants and that Escape ends.

## Context

The voxel game (target 16) captures the mouse with pointer lock: a click
calls `canvas.requestPointerLock()?.catch(()=>{})`, the camera turns by
`movementX` and `movementY` of `mousemove`, the page shows its pause menu
on `pointerlockchange` when the lock is gone, and `showMenu()` calls
`document.exitPointerLock()`. Its sprint key is Shift alone
(`ShiftLeft` or `ShiftRight` in its set of held codes). swb had neither:
the page caught the missing promise, mouse look stopped at the window's
edge, and Shift alone fired no event (works item 2 of M23).

Chromium 148 was measured in headless mode with
`tools/probes/pointer-lock.json` (31 cases) and
`tools/probes/modifier-keys.json` (37 cases), three runs each. Headless
Chromium grants a lock at once, needs no user activation for a request,
and treats Escape as an ordinary key of the page. What a desktop
Chromium does after the user ends a lock cannot be measured headless.

## Decision

### 1. Scope

The Pointer Lock 2.0 API (https://w3c.github.io/pointerlock/) for the
top-level document: `Element.requestPointerLock(options)` returns a
promise; `Document.exitPointerLock()`; `pointerLockElement` on `Document`
and `ShadowRoot` (the shadow host rule of `fullscreenElement`);
`pointerlockchange` and `pointerlockerror`, plain events at the document
(no bubbling, not cancelable, not composed). The IDL is
`crates/web/idl/pointerlock.idl`. The answers are Chromium's: the promise
settles before `pointerlockchange`; a request for the locked element or
for another element while locked resolves in the same task and still
fires the event; after an exit or the removal of the element,
`pointerLockElement` is null at once and the event comes later. The
failures and their messages: a detached element `WrongDocumentError`, a
request while another waits `InUseAttributeError`, `unadjustedMovement:
true` `NotSupportedError` (as headless Chromium), a non-dictionary
argument `TypeError`; the promise rejects in the calling task and
`pointerlockerror` follows.

### 2. Where the state lives

`DocumentState` holds the lock state and the queue of calls
(`crates/engine/src/document/pointer_lock.rs`). The checks that Chromium
makes in the calling task run there; a call that fails rejects its promise
at once and queues its `pointerlockerror`. The queue has a bound. The page
applies the calls at the rendering update (`page/pointer_lock.rs`), one
job at a time, and delivers each job's promise and events before the next
job applies: this gives the measured order. A locked element that left the
document ends the lock at the next update.

### 3. The host

`PointerLockHost` says how a request is answered: `Grant` (headless and
tests: granted at once, as headless Chromium does), `Ask` (the GUI of step
7b: `Page::pointer_lock_pending()` and `Page::pointer_lock_answer(granted)`;
a refusal rejects with `SecurityError` and fires `pointerlockerror`) and
`Refuse` (the rejection comes at the next rendering update). The GUI set
`Refuse` in step 7a and sets `Ask` since step 7b (section 8). The host ends a lock with
`Page::end_pointer_lock(by_user)`. `Page::pointer_lock_wanted()` tells the
host when to release its grab. A window that loses the focus ends the lock
in the engine.

The activation rule depends on the host. With `Grant`, a request needs no
activation (measured in headless Chromium). With `Ask`, the rule of the
specification (`requestPointerLock()` steps 1 and 2): a request needs
transient activation, unless the document's last lock ended by its own
`exitPointerLock()`; after an end by the user (Escape, a lost grab) it
needs activation again; otherwise it rejects with `NotAllowedError`. A
request from a window that does not have the focus rejects with
`WrongDocumentError`. So a page in the GUI cannot capture the mouse
without a click or a key of the user. A request never consumes the
activation (measured). An Escape `keydown` gives transient activation
(measured in headless Chromium).

### 4. The mouse while locked

`Page::pointer_motion(dx, dy)` is a new input: the relative motion of a
locked mouse. While a lock holds, the page ignores absolute moves and
leaves; `mousemove` and `pointermove` go to the locked element with
`movementX` and `movementY` from the host; `clientX`, `screenX`, `pageX`
and the others keep their values of the time of the lock; presses,
releases, clicks and wheel go to the locked element at that point; no
`mouseover`, `mouseout`, `mouseenter` or `mouseleave` fires and `:hover`
does not change. Outside a lock nothing changed (ADR 0028).

### 5. Escape

As for fullscreen (ADR 0048 section 10): in the GUI, Escape ends the lock
and the page gets neither its `keydown` nor its `keyup`. The voxel page
then shows its pause menu through `pointerlockchange`; if it got the
Escape `keydown` after the lock ended, it would lock again at once.
Headless, Escape is a key of the page and the lock stays (measured).

### 6. Modifier keys

`Key` has `Shift`, `Control`, `Alt` and `Meta`, each with a side. Their
events as measured: `key` `Shift`, `Control`, `Alt`, `Meta`; `code`
`ShiftLeft`, `ShiftRight` and so on; `location` 1 or 2; `keyCode` 16, 17,
18, and 91 or 92 for Meta; `repeat` on a second `keydown` of a held key;
the key's own flag (`shiftKey` and the others) true on its `keydown` and
false on its `keyup`, and `getModifierState` alike. No `keypress`, no
text and no default action. Shift alone sets the keyboard modality of
`:focus-visible`; Control, Alt and Meta alone do not. The GUI maps
winit's modifier keys with their location. The automation API keeps the
modifiers that are held and adds them to later input, and the `modifiers`
of `key` steps and point steps press the modifier keys with events, as
Playwright does: pages in tests now see those `keydown` and `keyup`
events, as in Chromium.

### 7. Departures from Chromium

- The lock works for the top-level document only: a request in a frame
  rejects with `NotSupportedError` and fires no event (Chromium locks for
  the frame's document; the `allow-pointer-lock` sandbox rule is not
  implemented).
- No `pointerrawupdate` (Chromium fires it before `pointermove`, also for a
  locked mouse).
- The event of an exit fires at the next rendering update, after a
  `setTimeout(0)` of the same task; Chromium fires it before.
- Not measurable headless, so not verified: the activation rule of `Ask`
  (section 3), the messages of `NotAllowedError`, of a refusal by the host,
  of an unfocused window and of a lock that ended before the host granted
  it, an `exitPointerLock()` while a request waits for the host (swb
  resolves that request's promise), and `unadjustedMovement` on a desktop
  Chromium.

### 8. The GUI (step 7b)

The GUI sets `Ask`. When a request waits, it grabs the cursor with
winit's `CursorGrabMode::Locked`, else `Confined` (winit has no `Locked`
on X11), hides it, and answers `Page::pointer_lock_answer(granted)`:
false when the window has no focus or both grabs fail. The lock is active
only after the next rendering update, so the GUI keeps the grab while the
engine has calls or answers queued (`Page::pointer_lock_queued()`) and
releases it when the page no longer wants the lock.

- **Motion**: the raw `DeviceEvent::MouseMotion` of a batch is summed and
  sent as `Page::pointer_motion` before the next press, key or wheel event
  and at the end of the batch; no absolute position goes to the page. The
  unit is CSS pixels: on X11 the delta is in device pixels and is divided
  by the scale factor; on Wayland the relative pointer's delta is logical
  already. The motion is unaccelerated on both (XInput2 raw motion,
  `dx_unaccel`); Chromium without `unadjustedMovement` uses the
  accelerated motion, so the feel can differ (the owner's try, works
  item 9).
- **Input while locked**: presses, releases and the wheel go to the page,
  also over the toolbar; the toolbar takes no input; Back, Forward and
  Ctrl+L do nothing.
- **The end**: Escape ends a lock that holds or waits, releases the grab
  at once and swallows the key, its repeats and its release; with
  fullscreen at the same time, the first Escape ends the lock and the
  second leaves fullscreen (Chromium's order). Loss of the focus releases
  the grab and the engine ends the lock. Closing the window releases it.
  winit reports no grab that the system ends without a focus change.
- **The notice** "Press Esc to show your cursor" shows for 4 s below the
  toolbar after each granted lock, also when the grab stays (an exit and
  a new request in one task). While it shows, it replaces the fullscreen
  notice; a fullscreen notice that it hid shows for its full 4 s after
  it.
- **Test**: `swbtools gui-pointer-lock` on a private Xvfb
  (`docs/testing.md`, "GUI pointer lock").

## Consequences

- Step 7b only implements the GUI side: the cursor grab, the hidden
  cursor, the relative motion of the window and Escape.
- The probe tool has the step `lockmove [dx, dy]` and the automation API
  the method `input.pointerMotion`. Headless Chromium measures the motion
  of a locked mouse from (0, 0) and sends a motion back to (0, 0) after
  each `mouse.move(dx, dy)`, so the probe cases count positive motion only.
- The four hostile cases `pointer-lock-*` (`hostile_cases/pointer_lock.py`)
  cover request and exit loops, many elements, removal in the handler and
  motion with handlers that exit and request again.

## Alternatives

- **Lock in the GUI only, no engine state**: the page needs
  `pointerLockElement`, the promise, the events and the frozen mouse
  events, which only the engine can give.
- **Escape as a key of the page in the GUI too** (as headless): the voxel
  page would lock again at once after the user pressed Escape, and the
  user could not free the mouse.
