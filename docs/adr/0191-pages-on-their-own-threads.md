# ADR 0191: Each page of the window of macOS has a thread of its own

- Status: accepted (2026-12-29)
- Applies to: `crates/swb/src/gui/` (`host.rs`, `view.rs`, `frame.rs` and their users), `crates/automation`,
  `crates/engine/src/windows.rs`, `crates/web/src/storage.rs`, `crates/macos/src/threads.rs`
- Amends: ADR 0028 section 2 (the page of the GUI is on the main thread), ADR 0163 ("Tabs are pages on the main thread"),
  ADR 0187 (who draws the layers and who puts them together)

## Context

The window, its toolbar and the pages of all tabs ran on one thread. A script, a layout or a parser that takes long
stopped everything: the user could not change the tab, close the page or type an address. ADR 0028 left this for later.

How long the window does not answer in the first 8 seconds of a page (the time above 50 ms of each answer to a question
that a client asks every 10 ms, together; release build, M1 Max):

| Page | Before | Now |
|---|---|---|
| A local page whose script works 1.5 s of each 1.7 s | 6,152 ms | 64 ms |
| A travel site | 3,543 ms | 0 |
| A product page with many animations | 2,991 ms | 0 |
| A forum | 2,031 ms | 0 |
| A news page | 972 ms | 0 |
| A page of a code host | 874 ms | 0 |
| A sports club | 635 ms | 0 |

Three ways were possible:

1. Give the work of a page back to the window more often. Parsers and the loader do that already (ADR 0188). A script and a
   layout cannot stop in the middle.
2. A thread for each page.
3. A process for each page. It also gives the wall that a sandbox needs, and it needs everything that a thread needs
   (orders, states and frames as data) and more: the network, the storage and the windows of a group behind messages,
   textures that go to another process.

## Decision

The second way, with an interface that the third can use later.

**The rule: the window never waits for a page.** A page may wait for the window, which always answers.

### Two halves

- `Host` (`gui/host.rs`) is the page's half: the `Page`, its event loop, its drawing. `Page` is not `Send`, so it is made on
  its thread and never leaves it. The thread has the stack of a headless page (16 MiB), so scripts no longer depend on
  the main thread's stack.
- `View` (`gui/view.rs`) is the window's half: what the page said about itself last (`PageState`), and a way to give it
  orders. It has the names of `Page`, so the code of the window reads as before.
- **Orders** go through a channel, each with a number. An order is a closure that gets the `Host`; those that come often
  (moves, wheel, sizes) are values, so that a page that was busy finds one in place of a hundred.
- **What the page says** goes into a `Mailbox`: its state, the number of the last order that it carried out, its news (new
  windows, downloads, menus, answers) and its frames. The page wakes the window once for all that is in it.
- **A place** goes to the page in device pixels of the window. Only the page knows its zoom at the moment when the order
  arrives.

### What the user sees of a busy page

The window shows the result of some orders before the page has carried them out (`Expected`): the address of a
navigation, the state of Reload and Stop, the end of fullscreen and of the pointer lock, the switch of JavaScript. Each goes
when the page reports the number of its order; from then on the page's own state counts.

**Find.** A page gets the key of "find" first and can take it for a search of its own. The bar has the keyboard from the press on,
so that no letter goes to a page that is busy, but it shows only when the page leaves the key to the browser, or after 100 ms.
If the page takes the key, the bar goes, unless the user wrote in it already.

### Frames

- A frame is data (`PageFrame`): what changes in the textures, the steps that put them together, and the damage. The page
  draws the pixels and the window shows them (`Compositor` stays on the main thread). The window adds the toolbar, and it
  can show the last frame again with another toolbar without asking the page.
- The page draws a frame when the window has taken the last one and the display is ready. So a page is never more than one
  frame ahead, and frames do not collect.
- Frames depend on those before them. Each has the number of its run; after a loss (another tab, another size of a
  software frame, a failure of the graphics card) the window starts a new run and drops what is left of the old one.
- After a change of the tab the old picture stays until the first frame of the new page, for 150 ms at most. Then the page
  area is white. A picture of one page must not stand under the address of another for longer.

### Several pages at once

- What pages share is behind locks that are held for one operation, never while a script runs: the storage
  (`SharedStorage`), the windows of a group (ADR 0171), the zoom of each host. The network client, the cookies, the HTTP
  cache and the databases had locks before.
- A page behind another runs its timers once a second (ten times while it plays media) and at most 50 rounds a second for
  messages and the network, as before; now its own thread counts that.
- Dialogs and the clipboard belong to the window. The page sends the question and waits; the other pages go on. A page
  that ends while it asks gets the answer of a user who does nothing.

### The end of a page

- Closing a tab closes the mailbox and sends `End`. A script that is running ends by its own time limit (ADR 0028 section 16):
  an endless loop after 15 s, one that calls `alert()` without end after 28 s (measured). Nobody waits for it, and what it says goes nowhere.
- The browser ends without waiting for pages. The window saves the session from what the pages said last, and the storage
  itself. With a busy page the browser is gone after 42 ms (1.3 s before). The window does not wait for a download either whose
  thread waits for macOS, which asks the user first whether swb may use the folder.
- **A panic ends one page, not the browser.** The tab shows "This page stopped working", and Reload loads the address
  again. Locks go on after a panic (`PoisonError::into_inner`): each operation leaves its data in order.

### The other systems

Linux and the headless runner have the page where it was. There the same `Host` is on the thread of the window
(`Link::Inline`), an order runs at once, and the state is new after each one. `SWB_PAGE_THREADS=off` does this on macOS, to
compare. A system whose window can show frames as data can turn the threads on.

## Consequences

- The numbers of the table. A new tab, a change of the tab and typing in the address field take at most 16 ms
  next to a page that is busy; the zoom took 9 to 57 ms, because the page itself carries it out. Scrolling, animations, video
  and WebGL have the frame rates that they had. The memory of one page is the same; five tabs with real pages took 1,443 MB, and
  1,324 MB before (one run each).
- **A slow page is still slow.** Its own scroll waits for its script. The window could scroll the kept layers itself
  (ADR 0187); that is a step for later.
- A question to the page has no answer at once. The code of the window that needs one (the context menu, find, the caret for
  an input method, a picture for a client) asks, goes on, and acts when the answer comes. Whoever writes such code must
  expect that the tab or the page is another one by then.
- A test that drives the window waits for a state, not for a moment after an order. The automation server answers a request
  for the page after the page carried it out, as before.
- One thread more for each tab, and the threads of its loader as before.
- No sandbox yet: all pages are in one process and share its memory. Orders, states and frames are values now except the
  closures, so a page in another process needs messages for those, and its storage and network behind messages too.
- `unsafe`: one call in `swb-macos` (the priority of the thread that the user sees), as ADR 0162 allows there.
