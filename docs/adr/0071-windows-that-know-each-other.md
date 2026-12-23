# ADR 0071: Windows that know each other

- Status: accepted (2026-12-23)
- Applies to: `crates/engine/src/windows.rs`, `crates/engine/src/page/new_window.rs`,
  `crates/web/src/window_open.rs`, `window_proxy.rs`, `frames.rs`, `messaging.rs`,
  `crates/swb/src/gui/tabs.rs`
- Amends: ADR 0063 (`window.open` returned `null`), ADR 0031 section 13 (no auxiliary
  browsing contexts)

## Context

"Sign in with Google" (and Apple, Microsoft, Facebook, PayPal, 3-D Secure) opens a window
and waits for a message from it, or for `popup.closed`. swb opened a tab, but
`window.open()` returned `null` and the new page had no `opener`, so such a sign-in never
ended.

The pages of two tabs are separate: each has its own script runtimes. In other browsers a
window and its opener of the same origin share one: `popup.document` and `opener.f()`
work. One runtime for several pages would change the life of a page, its budgets, its heap
limits and its event loop.

## Decision

### 1. The pages stay separate, and each sees the other as a cross-origin window

`window.opener` and the result of `window.open()` are `WindowProxy` objects without a
target, as those of frames of another origin (ADR 0031), whatever the origins are. So
their rules hold without new code: which members they have, the errors, what a script can
hold after the window is gone.

A runtime knows a frame by a number. A window of another page has a number too, with
`WINDOW_BIT` (bit 29; the frames of a page are below it, and bit 30 marks a
`Location`). The page's frame registry answers for both (`swb_web::FrameHost`).

### 2. A hub that the front end owns

`WindowGroup` (`engine/src/windows.rs`) has the windows of all tabs. The front end gives it
to each page (`Page::set_window_group`), as it does with the `BroadcastGroup`. All pages
run on one thread, so it has no locks.

- A page has a `Seat`. Its drop ends the window: the numbers mean nothing from then on,
  what waited goes, and `closed` reads true. A number is not used twice. No page holds
  another one, so the memory of a closed page goes with it.
- A new window gets its seat when the script or the link asks for it. The `NewWindow` carries
  it to the page of the new tab. If the front end drops the `NewWindow`, the window is
  closed.
- A page leaves plain data for another: messages and one navigation per frame. It wakes the
  other page's loop, which takes them at its next turn. No script of another page runs
  inside a call.
- `close()` and `focus()` set a flag that the front end reads (`Page::wants_close`,
  `Page::take_focus_request`).

### 3. Messages

`postMessage()` does what it does between two origins: the sender serializes, and the
receiver checks `targetOrigin` against its document at the delivery. `event.origin` comes
from the sender's document, never from the script. `event.source` is the proxy of the
sender's window, the same object as `opener` or the result of `open()`.

Bounds: the budget of the sender (ADR 0031 section 11) and a second one of the page that
receives, because a sender gets a new budget with each document: 65,536 messages, 256 MiB.
Further messages are dropped with a warning. A page knows at most 2,000 frames of another.

`MessagePort`s belong to the port hub of a page. A message with one throws a
`DataCloneError` that says so.

A page behind the active one gets its messages at once (`Page::pump_without_timers`), but its
timers keep their rate of once a second. It runs for messages and the network at most 50 times
between two turns of its timers (`gui/tabs.rs`, `Pace`), because two pages can answer each
other without end.

### 4. What a page of the same origin gets more

Other browsers give the whole window. swb gives what the hub knows:

- the `Location` to read (`href`, `search`, `hash` and the others), `assign()`,
  `reload()`, `toString()`. Many sign-ins poll `popup.location.href` until it is of their
  origin, and many windows end with `opener.location.reload()`;
- `name`, and `opener = null`, a usual guard after `open()`.

The hub has the URL of a page after each turn of its loop, so a change shows at the next turn.
The registry compares the origin of the running runtime with that of the other document at
each access.

**Not there**: `popup.document` (also `popup.document.write()`), `opener.callback()`,
listeners on the other window. They throw the `SecurityError` of a cross-origin window, and
the log has one warning per runtime.

### 5. Behaviour is that of Chrome 159

Measured with servers on 127.0.0.1, localhost and x.localhost. `crates/engine/tests/window_opener.rs`
has the values.

- An opener: `window.open()` without `noopener` and `noreferrer`; a link or form with a name
  as its target; `target=_blank` only with `rel=opener`; never a click with Command, Shift or
  the middle button.
- `window.open(url, name)` finds a window with that name in the same browsing context group
  that the caller may navigate. The caller becomes the opener. With `noopener` the window
  navigates, the result is `null`, and the opener stays.
- Who may navigate or close a window: the frame that asks counts, not its page
  (`Table::reaches`). It is the frame that opened the window, or it has the origin of the
  window, of the opener frame, or of a frame around the opener. The opener itself is open to
  the top level of its window, but not to the frames there: an advertisement in a sign-in
  window cannot send the opener to another page. A refusal is a `SecurityError`; for a name it
  is a new window. A `javascript:` URL is always refused.
- `about:blank` of a new window has the origin of the page that opened it.
- One activation brings another tab to the front once, and stays for the rest.
- `window.open(url, '')` opens a window (HTML: the page itself navigates).
- `closed` is true at once after `close()`. `opener`, `window` and `self` of a window that is
  gone are `null`.
- The first page of a window takes the place of `about:blank` in the history.
- The user goes to another site through the address field or a bookmark: the pair is cut, for
  the tab of the window and for that of the opener. Back and forward, and another page of the
  same site, keep it.

**Departures**:

- Scripts close only windows that a page opened. Chrome also lets a page close the user's own
  tab while its history has one entry. In swb the last tab is the browser.
- A document in a sandbox navigates only the windows that it opened (HTML). Chrome gives one
  with `allow-same-origin` the rights of its origin.
- After the user cut the pair, `closed` is true for the other page and the name is empty. In
  Chrome `closed` stays false and the name stays, but nothing else works; and going back to
  the page before joins the two again. In swb they stay cut.
- The hub knows the origins of the top levels of other pages, not of their frames. A document
  that would reach a window only through the origin of a frame in a third page does not.

### 6. `Cross-Origin-Opener-Policy`

The policy of the response and that of the old document decide at the commit
(`Policy::switches`; HTML "check if a COOP value requires a browsing context group switch").
If they cut, or if the user went to another site, the page gets another seat: the pages that
knew it see a closed window, and it has no opener and no name. Going back does not join them
again. Only a secure context has a policy. The policies of the redirects on the way are not looked at, and there are no reports.

### 7. Without tabs nothing changes

Without a group (Linux, headless runs, automation) `window.open()` returns `null`, `opener` is
`null` and `close()` does nothing.

## Consequences

- A tab that a script closes shows the tab that opened it. If it is the only one, an empty tab
  takes its place.
- `width` and `height` in the features open a tab, not a window.
- `length` of another window is 0, and `parent` of one of its frames is its top level: the hub
  does not have the frame trees.
- `pagehide` and `unload` do not run when a tab closes (as before).
- A new window has an empty `sessionStorage` (HTML copies that of the opener).
- A sandbox still needs `allow-popups-to-escape-sandbox` to open a window.
