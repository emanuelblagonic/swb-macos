# ADR 0163: Tabs and the browser UI on macOS

- Status: accepted (2026-12-22)
- Applies to: `crates/swb/src/gui/`, `crates/macos`,
  `crates/engine/src/page/new_window.rs`, `crates/engine/src/page/find.rs`

## Context

The window had one page, a plain toolbar and no menu. A browser on
macOS needs the interface that people know from Chrome, Firefox and Safari. The
behavior on Linux must stay the same.

## Decision

**One switch.** `gui::BROWSER_UI` is true on macOS. The code of the UI has no
other dependency on the system, except the menus (`gui/mac.rs`) and the title
bar. Linux keeps its toolbar, its keys and its single page; the constant can
change there later.

**Drawn by swb.** The tab strip, the toolbar and the find bar are display lists,
as the old toolbar was. The window's content lies under a transparent title
bar, and the strip leaves room for the window's three buttons. `AppKit` moves a
window for each press in a title bar, so `swb-macos` makes winit's view answer
`mouseDownCanMoveWindow` with NO; the empty part of the strip calls
`drag_window`.

**Tabs are pages on the main thread.** The page of the active tab is in the
window (`App::page`), the others are parked (`gui/tabs.rs`). A parked page is
hidden (`Page::set_window_hidden`): it draws nothing, `document.hidden` is true,
and its timers run at most once a second (ten times a second while it plays
media). All pages share the network client and `localStorage`; each has its own
`sessionStorage`, history and fonts. A slow script in one tab stops them all:
processes or threads per tab need a design of their own. (2026-12-29: ADR 0191 is
that design. Each page has a thread, and the window never waits for one.)

**The page asks for windows, the shell makes tabs.** With
`Page::set_opens_windows`, a link with a new target, a click with Command, Shift
or the middle button, and `window.open` during a user activation put a
`NewWindow` in a list, which the shell takes. Without it nothing changes.
The new page has its opener, and the result of `window.open` is its window (ADR
0171); the script heaps of pages are separate.

**Commands.** `gui/command.rs` has one table of the commands with their keys. The
menu bar shows it, and a key that the menu does not take goes through the same
table. Find, reload and "select all" go to the page first; a script can cancel
them, as in other browsers.

**Search.** Text in the address field that is not an address opens DuckDuckGo
with it. It is sent only when the user presses Enter; there are no suggestions
from the network. DuckDuckGo works without an account and without consent
dialogs.

**Zoom** is the zoom of the page (ADR 0063), with its steps. The tabs share the
zoom of each host (`swb_engine::ZoomHosts`), and the profile keeps it (ADR 0164).
Command with `+`, `-` and `0` changes it; a page can cancel the key first. Ctrl
with these keys and Ctrl with the wheel do nothing of the kind on macOS, and the
address field has no percent button.

**Find in page** ignores case and accents. It selects the match. It does not
search shadow trees and frames.

**Automation of the window.** The methods `window.*` (docs/automation.md) press
keys and buttons in the window and take pictures of the whole UI, so that the UI
can be tested without the permission of macOS to control other applications.

## Consequences

- The chrome is not native: VoiceOver does not see it, as it does not see pages.
- The page gets the key of Copy, Cut, Paste, Select All, Find and Reload first and can
  cancel the command. The other keys of the menu do not reach it.
- A new window from a sandboxed frame needs `allow-popups-to-escape-sandbox`: tabs
  cannot have the flags of a sandbox yet.
- A font context per tab costs a few MB and the time of the first lookups.
- Pages follow the light or dark appearance of macOS.
