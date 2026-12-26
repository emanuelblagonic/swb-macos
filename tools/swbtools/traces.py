"""Input traces for `swbtools gui-latency`: the format, the reader, and the
tools that make the traces in `tools/traces/`.

A trace is a JSON file:

    {
      "description": "text",
      "window": [1280, 935],
      "duration": 12.5,
      "events": [
        {"t": 0.016, "kind": "move", "x": 640, "y": 300},
        {"t": 0.5, "kind": "press", "button": 1},
        {"t": 0.58, "kind": "release", "button": 1},
        {"t": 1.0, "kind": "wheel", "notches": 1}
      ]
    }

- `t` is in seconds from the start of the trace, in ascending order. The
  tool starts a trace after the page loaded and has had its first frame.
- `kind` is `move` (the pointer goes to `x`, `y`), `press` or `release` (a
  mouse button, `button` 1 to 3, default 1; at the pointer) or `wheel` (one
  notch at the pointer: `notches` is 1 for down and -1 for up). Each event
  is one X event, so that the tool can count them in the frame log.
- `keydown` and `keyup` (a key, `key`: the X key symbol name, such as `Return`,
  `Left`, `space`, `w`) go to the window that has the keyboard focus; a key
  that stays down is repeated by the X server (as a keyboard does).
- `x`, `y` are window pixels: (0, 0) is the top left corner of the window,
  the toolbar included. The tool clamps them into the window it uses.
- `duration` is the length of the trace in seconds, at least the time of
  the last event (an idle trace has no events). `window` is the window
  size of the recording, or null for a synthetic trace; `description` says
  where the trace comes from.

`python tools/make_traces.py` makes the traces of the repository: the
pointer input of a Wayland recording (`WAYLAND_DEBUG=1`) and the synthetic
ones (`synthetic_traces`).
"""

import itertools
import json
import re
from collections.abc import Iterable
from dataclasses import dataclass
from pathlib import Path

from swbtools import paths

POINTER_KINDS = ("move", "press", "release", "wheel")
"""The kinds of pointer events: the latency report maps each to its batch."""

KEY_KINDS = ("keydown", "keyup")
"""The kinds of key events (M18 step 6): `key` is an X key symbol name (`Return`,
`Left`, `space`, `w`). The X server repeats a key that is held, so the GUI sees
more key events than the trace has; the report counts them and gives no
latency per key."""

KINDS = (*POINTER_KINDS, *KEY_KINDS)
"""The kinds of events."""


class TraceError(ValueError):
    """A trace file is not valid."""


@dataclass(frozen=True)
class Event:
    """One input event of a trace."""

    t: float
    kind: str
    x: int = 0
    y: int = 0
    button: int = 1
    notches: int = 0
    key: str = ""


@dataclass(frozen=True)
class Trace:
    """A trace: events in time order."""

    name: str
    description: str
    window: tuple[int, int] | None
    duration: float
    events: tuple[Event, ...]

    def count(self, kind: str) -> int:
        """The number of events of a kind."""
        return sum(1 for event in self.events if event.kind == kind)


def traces_dir() -> Path:
    """Returns `tools/traces/`."""
    return paths.repo_root() / "tools" / "traces"


def parse_trace(data: object, name: str) -> Trace:
    """Checks the JSON value of a trace file and returns the trace. Raises
    TraceError."""
    if not isinstance(data, dict):
        raise TraceError(f"{name}: not a JSON object")
    raw_events = data.get("events")
    if not isinstance(raw_events, list):
        raise TraceError(f"{name}: `events` is not a list")
    events = tuple(_parse_event(raw, name, index) for index, raw in enumerate(raw_events))
    for before, after in itertools.pairwise(events):
        if after.t < before.t:
            raise TraceError(f"{name}: the events are not in time order at t={after.t}")
    duration = data.get("duration")
    if not isinstance(duration, int | float) or isinstance(duration, bool) or duration < 0:
        raise TraceError(f"{name}: `duration` is not a number of seconds")
    if events and duration < events[-1].t:
        raise TraceError(f"{name}: `duration` is before the last event")
    window = data.get("window")
    if window is not None:
        if not (isinstance(window, list) and len(window) == 2 and all(_is_int(v) for v in window)):
            raise TraceError(f"{name}: `window` is not [width, height]")
        window = (window[0], window[1])
    return Trace(name, str(data.get("description", "")), window, float(duration), events)


def _is_int(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


def _parse_event(raw: object, name: str, index: int) -> Event:
    where = f"{name}: event {index}"
    if not isinstance(raw, dict):
        raise TraceError(f"{where}: not an object")
    t, kind = raw.get("t"), raw.get("kind")
    if not isinstance(t, int | float) or isinstance(t, bool) or t < 0:
        raise TraceError(f"{where}: `t` is not a time in seconds")
    if kind not in KINDS:
        raise TraceError(f"{where}: `kind` is not one of {', '.join(KINDS)}")
    if kind == "move":
        x, y = raw.get("x"), raw.get("y")
        if not (_is_int(x) and _is_int(y)):
            raise TraceError(f"{where}: a move needs integer `x` and `y`")
        return Event(float(t), kind, x=x, y=y)
    if kind in KEY_KINDS:
        key = raw.get("key")
        if not isinstance(key, str) or not key.replace("_", "").isalnum():
            raise TraceError(f"{where}: a key event needs a `key` (an X key symbol name)")
        return Event(float(t), kind, key=key)
    if kind == "wheel":
        if raw.get("notches") not in (1, -1):
            raise TraceError(f"{where}: `notches` of a wheel event is 1 or -1")
        return Event(float(t), kind, notches=raw["notches"])
    button = raw.get("button", 1)
    if button not in (1, 2, 3):
        raise TraceError(f"{where}: `button` is 1, 2 or 3")
    return Event(float(t), kind, button=button)


def load_trace(spec: str) -> Trace:
    """Loads a trace by file path, or by name from `tools/traces/` (`NAME` or
    `NAME.json`). Raises TraceError (also for a missing file)."""
    path = Path(spec)
    if not path.is_file():
        path = traces_dir() / (spec if spec.endswith(".json") else f"{spec}.json")
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise TraceError(f"{spec}: {error}") from error
    return parse_trace(data, path.stem)


def list_traces() -> list[str]:
    """The names of the traces in `tools/traces/`."""
    return sorted(p.stem for p in traces_dir().glob("*.json"))


# ----- Making traces -----


def trace_json(
    description: str, window: tuple[int, int] | None, duration: float, events: Iterable[Event]
) -> str:
    """The text of a trace file: one event per line."""
    lines = []
    for event in events:
        fields = {"t": round(event.t, 3), "kind": event.kind}
        if event.kind == "move":
            fields.update(x=event.x, y=event.y)
        elif event.kind == "wheel":
            fields["notches"] = event.notches
        elif event.kind in KEY_KINDS:
            fields["key"] = event.key
        else:
            fields["button"] = event.button
        lines.append("    " + json.dumps(fields))
    size = json.dumps(list(window)) if window else "null"
    body = ",\n".join(lines)
    return (
        f'{{\n  "description": {json.dumps(description)},\n  "window": {size},\n'
        f'  "duration": {round(duration, 3)},\n  "events": [\n{body}\n  ]\n}}\n'
    )


_EVENT = re.compile(
    r"^([0-9.]+) \[[0-9.]+\] (?:\{[^}]*\} )?(?: -> )?([a-z_0-9]+)#(\d+)\.([a-z_0-9]+)\((.*)\)$"
)
_XDG_SURFACE = re.compile(r"get_xdg_surface\(new id xdg_surface#\d+, wl_surface#(\d+)\)")

LEFT_BUTTON = 272
"""The Linux code of the left mouse button."""

NOTCH = 10.0
"""The value of `wl_pointer.axis` for one wheel notch."""


def wayland_events(lines: Iterable[str]) -> tuple[list[Event], float]:
    """The pointer input of a `WAYLAND_DEBUG=1` recording over the window's
    main surface, with times in seconds from the first commit of that
    surface; and the time of that commit on the clock of the log.

    Each line starts with the time of `CLOCK_MONOTONIC` in seconds; the
    events of `wl_pointer` carry the compositor's time stamp in milliseconds
    on the same clock, which is used for `motion`, `axis` and `button`.
    `enter` has no time stamp: the time of its line is used. The main
    surface is the one that `get_xdg_surface` names; the pointer over
    another surface (the window decorations) gives no event. A wheel event
    of value 10 is one notch down (a multiple of it, that many notches);
    only the left button is kept.
    """
    main: str | None = None
    current: str | None = None
    first_commit: float | None = None
    raw: list[tuple[float, Event]] = []
    for line in lines:
        text = line.rstrip("\n")
        found = _XDG_SURFACE.search(text)
        if found:
            main = found.group(1)
            continue
        match = _EVENT.match(text)
        if not match:
            continue
        stamp, interface, object_id, method, argument = match.groups()
        if interface == "wl_surface" and method == "commit":
            if object_id == main and first_commit is None:
                first_commit = float(stamp)
            continue
        if interface != "wl_pointer":
            continue
        parts = [part.strip() for part in argument.split(",")]
        if method == "enter":
            current = parts[1].removeprefix("wl_surface#")
            if current == main:
                raw.append((float(stamp), _move(parts[2], parts[3])))
        elif method == "leave":
            current = None
        elif current == main and method == "motion":
            raw.append((int(parts[0]) / 1000, _move(parts[1], parts[2])))
        elif current == main and method == "axis" and parts[1] == "0" and float(parts[2]):
            value = float(parts[2])
            count = max(1, round(abs(value) / NOTCH))
            notches = 1 if value > 0 else -1
            raw.extend(
                (int(parts[0]) / 1000, Event(0, "wheel", notches=notches)) for _ in range(count)
            )
        elif current == main and method == "button" and int(parts[2]) == LEFT_BUTTON:
            kind = "press" if parts[3] == "1" else "release"
            raw.append((int(parts[1]) / 1000, Event(0, kind)))
    if first_commit is None:
        raise TraceError("the recording has no commit of the main surface")
    raw.sort(key=lambda item: item[0])
    events = [
        Event(round(t - first_commit, 3), e.kind, e.x, e.y, e.button, e.notches)
        for t, e in raw
        if t >= first_commit
    ]
    return events, first_commit


def _move(x: str, y: str) -> Event:
    return Event(0, "move", x=round(float(x)), y=round(float(y)))


OSM_MAP_WINDOW = (1280, 900)
"""The window of the `osm-map` trace. The window's y includes swb's toolbar
(40 px: `TOOLBAR_HEIGHT` in `crates/swb/src/gui/toolbar.rs`)."""

OSM_MAP_AREA = (360, 150, 1200, 840)
"""The part of the window (left, top, right, bottom) that the `osm-map` pointer
stays in: the map of openstreetmap.org, not the sidebar (350 px with the
welcome box), the header (55 px under the toolbar) or the controls (right
edge)."""

OSM_DRAGS = (
    ((900, 450), (-300, 0)),
    ((600, 450), (250, 200)),
    ((850, 650), (0, -300)),
    ((850, 350), (-200, 250)),
    ((650, 600), (350, -100)),
)
"""The five drags of `osm-map`: the start point and the vector, 200 to 400 px
in different directions."""


def osm_map_trace() -> tuple[list[Event], float]:
    """The events and the duration of the `osm-map` trace: five drags of the
    map (press, moves at 60 Hz over 0.6 s, a rest of 0.1 s, release; 0.8 s
    between drags), wheel notches in and out one at a time 400 ms apart, and
    one burst of five notches 30 ms apart, all with the pointer on the map."""
    events: list[Event] = []
    t = 0.5
    steps = 36
    for (x0, y0), (dx, dy) in OSM_DRAGS:
        events.append(Event(round(t, 3), "move", x=x0, y=y0))
        events.append(Event(round(t + 0.05, 3), "press", button=1))
        t += 0.05
        for i in range(1, steps + 1):
            at = round(t + i / 60, 3)
            events.append(
                Event(at, "move", x=x0 + round(dx * i / steps), y=y0 + round(dy * i / steps))
            )
        t += steps / 60 + 0.1
        events.append(Event(round(t, 3), "release", button=1))
        t += 0.8
    events.append(Event(round(t, 3), "move", x=800, y=450))
    t += 0.4
    for notches in (-1, -1, -1, 1, 1, 1):
        events.append(Event(round(t, 3), "wheel", notches=notches))
        t += 0.4
    t += 0.4
    for i in range(5):
        events.append(Event(round(t + i * 0.03, 3), "wheel", notches=-1))
    t += 0.12 + 1.5
    return events, round(t, 3)


VIDEOJS_WINDOW = (1280, 840)
"""The window of the `videojs-page` trace: swb's toolbar (40 px) and a viewport
of 1280 x 800, the size of the fixture."""

VIDEOJS_STOPS = (
    ("blog", (1053, 100)),
    ("docs", (954, 100)),
    ("github", (1208, 100)),
    ("discord", (1164, 100)),
    ("play", (84, 720)),
    ("settings", (1123, 720)),
    ("timeline", (619, 720)),
    ("video", (640, 400)),
)
"""The elements of the front page of videojs.org that the pointer visits, with
their centers in window coordinates (the rectangles of the Chromium reference
of `fixtures/js/videojs`, plus the toolbar's 40 px)."""

VIDEOJS_APPEARANCE = (1122, 100)
"""The center of the appearance button of the page, in window coordinates."""


def videojs_page_trace() -> tuple[list[Event], float]:
    """The events and the duration of the `videojs-page` trace (M13 feature
    1): the pointer glides at 60 Hz over the header links and the controls of
    the player before play (0.7 s on each, so that a hover transition of
    200 to 300 ms ends before the next), a click on the appearance button
    and one on a blank area (a menu that opens and closes), 12 wheel notches
    100 ms apart (the bars come into view), 25 notches that reach the end of
    the page, and a gesture of 3 notches 30 ms apart at the end (the page's
    spring), then 1.5 s of rest."""
    events: list[Event] = []
    t = 0.5
    here = (640, 600)
    events.append(Event(round(t, 3), "move", x=here[0], y=here[1]))
    for _, (x, y) in VIDEOJS_STOPS:
        for i in range(1, 25):
            at = round(t + i / 60, 3)
            events.append(
                Event(
                    at,
                    "move",
                    x=here[0] + round((x - here[0]) * i / 24),
                    y=here[1] + round((y - here[1]) * i / 24),
                )
            )
        here = (x, y)
        t += 0.4 + 0.7
    events.append(Event(round(t, 3), "move", x=VIDEOJS_APPEARANCE[0], y=VIDEOJS_APPEARANCE[1]))
    t += 0.2
    events.append(Event(round(t, 3), "press", button=1))
    events.append(Event(round(t + 0.08, 3), "release", button=1))
    t += 1.0
    events.append(Event(round(t, 3), "move", x=300, y=400))
    events.append(Event(round(t + 0.05, 3), "press", button=1))
    events.append(Event(round(t + 0.13, 3), "release", button=1))
    t += 1.2
    for i in range(12):
        events.append(Event(round(t + i * 0.1, 3), "wheel", notches=1))
    t += 1.2 + 2.5
    for i in range(25):
        events.append(Event(round(t + i * 0.05, 3), "wheel", notches=1))
    t += 1.25 + 1.0
    for i in range(3):
        events.append(Event(round(t + i * 0.03, 3), "wheel", notches=1))
    t += 0.09 + 1.5
    return events, round(t, 3)


YOUTUBE_SESSION_WINDOW = (1280, 840)
"""The window of the `youtube-session` trace: swb's toolbar (40 px) and a viewport
of 1280 x 800, the size of the capture. The page sends its viewport size in the
body of the `next` request (the comments), so another size finds no entry in the
fixture, the comments do not load and their spinner runs for ever."""

YOUTUBE_REJECT = (663, 766)
"""The center of "Reject all" of the consent dialog, in window coordinates (the
rectangle in Chromium at a viewport of 1280 x 800, after the load, plus the toolbar's
40 px)."""

YOUTUBE_WHEEL_AT = (500, 500)
"""Where the pointer rests for the wheel: over the description column."""

YOUTUBE_EXPAND = (860, 787)
"""The center of the description's "...more" at the top of the page."""

YOUTUBE_COLLAPSE = (60, 660)
"""The center of the expanded description's "Show less" after 19 wheel notches
(1,824 px of scroll on the X server, where a notch is two window events of 48 px
each; the button lies at 2,444 px of the page)."""

YOUTUBE_THUMBNAIL = (1088, 302)
"""The center of the second related thumbnail at the top of the page."""


def youtube_session_trace() -> tuple[list[Event], float]:
    """The events and the duration of the `youtube-session` trace (M20 step 7):
    the pointer glides at 60 Hz between the targets; a click on "Reject all"
    of the consent dialog; 3 s of rest (the dialog closes); 14 wheel notches
    100 ms apart (to the comments), 3.5 s of rest (the related list loads more),
    14 notches back; a click on the description's "more", 2 s of rest, 19
    notches 60 ms apart down the expanded description, a click on "Show less",
    2 s of rest, 8 notches up; the pointer on a related thumbnail for 2.5 s
    (the preview). A notch scrolls 96 px on the X server (two window events).
    Run with `--settle 20` (the load of the comments: the page's `next` request
    must match the fixture, which needs a viewport of 1280 x 800)."""
    events: list[Event] = []
    t = 0.5
    here = (640, 600)
    events.append(Event(round(t, 3), "move", x=here[0], y=here[1]))

    def glide(target: tuple[int, int]) -> None:
        nonlocal t, here
        for i in range(1, 25):
            events.append(
                Event(
                    round(t + i / 60, 3),
                    "move",
                    x=here[0] + round((target[0] - here[0]) * i / 24),
                    y=here[1] + round((target[1] - here[1]) * i / 24),
                )
            )
        here = target
        t += 0.4 + 0.3

    def click() -> None:
        nonlocal t
        events.append(Event(round(t, 3), "press", button=1))
        events.append(Event(round(t + 0.08, 3), "release", button=1))
        t += 0.08

    def wheel(notches: int, gap: float, direction: int) -> None:
        nonlocal t
        for i in range(notches):
            events.append(Event(round(t + i * gap, 3), "wheel", notches=direction))
        t += notches * gap

    glide(YOUTUBE_REJECT)
    click()
    t += 3.0
    glide(YOUTUBE_WHEEL_AT)
    wheel(14, 0.1, 1)
    t += 3.5
    wheel(14, 0.1, -1)
    t += 1.0
    glide(YOUTUBE_EXPAND)
    click()
    t += 2.0
    glide(YOUTUBE_WHEEL_AT)
    wheel(19, 0.06, 1)
    t += 0.5
    glide(YOUTUBE_COLLAPSE)
    click()
    t += 2.0
    glide(YOUTUBE_WHEEL_AT)
    wheel(8, 0.06, -1)
    t += 0.5
    glide(YOUTUBE_THUMBNAIL)
    t += 2.5
    return events, round(t, 3)


RACE_DRIVE_WINDOW = (1280, 840)
"""The window of the `race-drive` trace: swb's toolbar (40 px) and a viewport of
1280 x 800, the size at which the racing game scales its canvas 2.5 times."""

RACE_DRIVE_KEYS = (
    # (key, down at, up at) in seconds of the trace.
    ("Return", 0.5, 0.58),  # the title screen: start a race on the first track
    ("Up", 5.0, 21.0),  # the accelerator, held for 16 s (after the countdown)
    ("Left", 7.0, 8.0),
    ("Right", 9.5, 10.5),
    ("a", 12.0, 12.8),  # WASD
    ("d", 14.0, 14.8),
    ("Down", 16.0, 17.0),  # the brake, while Up is held
    ("Left", 18.0, 19.0),
    ("Escape", 22.0, 22.08),  # the pause menu and back
    ("Escape", 24.0, 24.08),
)
"""The keys of `race-drive`: the title screen's Enter starts a race on Dust
Bowl; after the countdown the game is driven with held keys."""


def race_drive_trace() -> tuple[list[Event], float]:
    """The events and the duration of the `race-drive` trace (M18 step 6): the
    keys of `RACE_DRIVE_KEYS`, which the racing game takes from the title screen
    into a race and drives. The trace starts when the page has loaded and
    settled: run it with `--settle 10` (the game's boot takes 3 s of the
    interpreter, then the title screen waits for Enter)."""
    events = []
    for key, down, up in RACE_DRIVE_KEYS:
        events.append(Event(down, "keydown", key=key))
        events.append(Event(up, "keyup", key=key))
    events.sort(key=lambda e: e.t)
    return events, 26.0


VOXEL_PLAY_WINDOW = (1280, 760)
"""The window of the `voxel-play` trace: swb's toolbar (40 px) and a viewport of
1280 x 720, the size of the voxel game's budgets (M23 works item 2)."""

VOXEL_PLAY_KEYS = (
    # (key, down at, up at) in seconds of the trace.
    ("w", 2.0, 14.0),  # walk ahead
    ("a", 5.0, 6.0),  # strafe left
    ("d", 8.0, 9.0),  # strafe right
    ("space", 11.0, 11.1),  # jump
    ("w", 16.0, 26.0),  # walk again after a rest
    ("d", 20.0, 21.0),
)


def voxel_play_trace() -> tuple[list[Event], float]:
    """The events and the duration of the `voxel-play` trace (M23 step 8b): a
    click on the middle of the voxel game's canvas starts the game and locks
    the pointer (no pointer moves after it: a locked pointer has no position),
    then the keys of `VOXEL_PLAY_KEYS` walk, strafe and jump; the game plays
    until the end at 30 s. Run it with `--settle 8` (the world's build takes
    about 3 s, then the title screen waits for the click)."""
    x, y = VOXEL_PLAY_WINDOW[0] // 2, 40 + (VOXEL_PLAY_WINDOW[1] - 40) // 2
    events = [
        Event(0.0, "move", x=x, y=y),
        Event(0.5, "press", button=1),
        Event(0.58, "release", button=1),
    ]
    for key, down, up in VOXEL_PLAY_KEYS:
        events.append(Event(down, "keydown", key=key))
        events.append(Event(up, "keyup", key=key))
    events.sort(key=lambda e: e.t)
    return events, 30.0


RTS_PLAY_WINDOW = (1280, 900)
"""The window of the `rts-play` trace: swb's toolbar (40 px) and a viewport of
1280 x 860."""

RTS_WORKERS_BOX = ((40, 100), (1240, 700))
"""The box that `rts-play` drags in window coordinates: nearly the whole map
view, so that it holds the four workers wherever the random map puts the
settlement (the camera centers on it unless the map's edge stops it). The
clicks on the ground (the farm and the barracks) depend on the map: the game
may refuse them (\"Can't build there\"); the input is the same."""


def rts_play_trace() -> tuple[list[Event], float]:
    """The events and the duration of the `rts-play` trace (M19 step 5): the
    strategy game's input in the window. The start button, a box drag over
    the workers (button 1), a move order (button 3), the farm and the barracks
    from the build menu (B, F; B, B) with a click on the map, a control group
    (Ctrl+1, then 1 twice), a drag of the map with the middle button, the
    screen edge, the held arrow, the idle-worker key, Space, pause twice, and
    the menu (F10, Escape). Run it with `--settle 40`: the game's terrain
    takes up to 30 s, the title screen waits for the start button."""
    events: list[Event] = []

    def at(t: float, kind: str, **fields: int | str) -> None:
        events.append(Event(round(t, 3), kind, **fields))

    def click(t: float, x: int, y: int, button: int = 1) -> None:
        at(t, "move", x=x, y=y)
        at(t + 0.05, "press", button=button)
        at(t + 0.13, "release", button=button)

    def tap(t: float, key: str) -> None:
        at(t, "keydown", key=key)
        at(t + 0.08, "keyup", key=key)

    def drag(t: float, start: tuple[int, int], end: tuple[int, int], button: int) -> None:
        at(t, "move", x=start[0], y=start[1])
        at(t + 0.05, "press", button=button)
        for i in range(1, 11):
            x = start[0] + round((end[0] - start[0]) * i / 10)
            y = start[1] + round((end[1] - start[1]) * i / 10)
            at(t + 0.05 + i * 0.03, "move", x=x, y=y)
        at(t + 0.45, "release", button=button)

    click(0.5, 458, 614)  # Begin expedition
    drag(3.0, *RTS_WORKERS_BOX, 1)  # select the workers
    click(4.5, 560, 560, 3)  # move them
    tap(5.5, "b")  # the build menu
    tap(6.0, "f")  # a farm: the placement mode
    click(6.5, 170, 370)  # place it on the grass at the left of the hall
    tap(7.5, "Escape")
    tap(8.0, "b")
    tap(8.4, "b")  # a barracks
    click(8.9, 160, 220)
    tap(9.9, "Escape")
    at(10.5, "keydown", key="Control_L")  # control group 1
    tap(10.6, "1")
    at(10.8, "keyup", key="Control_L")
    tap(11.5, "1")
    tap(11.7, "1")  # twice: the view centers on the group
    drag(12.5, (640, 340), (480, 260), 2)  # pan with the middle button
    at(13.5, "move", x=2, y=340)  # the screen edge: the view scrolls
    at(14.7, "move", x=640, y=340)
    at(15.0, "keydown", key="Right")  # the held arrow
    at(16.0, "keyup", key="Right")
    tap(16.5, "period")
    tap(17.0, "space")
    tap(17.5, "p")
    tap(18.5, "p")
    tap(19.0, "F10")  # the menu
    tap(19.8, "Escape")
    return events, 21.0


ZOOM_STEPS_WINDOW = (1280, 840)
"""The window of the `zoom-steps` trace: a page area of 1280 x 800 below the
toolbar, as in Chromium's timing cases (M24 step 1)."""

ZOOM_STEPS_KEYS = ("equal", "equal", "equal", "minus", "minus", "0")
"""The keys that the `zoom-steps` trace presses with Control held (M24 step 6a)."""


def zoom_steps_trace() -> tuple[list[Event], float]:
    """The events and the duration of the `zoom-steps` trace (M24 works item 7):
    Control_L held from 0.5 s to the end of the keys, and `ZOOM_STEPS_KEYS`
    (Ctrl+= three times to 150 %, Ctrl+- twice to 110 %, Ctrl+0 to 100 %: every key
    changes the zoom) each pressed and released 80 ms
    later, 1.5 s apart, so that each zoom step finishes its frame (and its idle time)
    before the next. The release of a key and Control_L request no frame."""
    events = [Event(0.5, "keydown", key="Control_L")]
    when = 1.5
    for key in ZOOM_STEPS_KEYS:
        events.append(Event(round(when, 3), "keydown", key=key))
        events.append(Event(round(when + 0.08, 3), "keyup", key=key))
        when += 1.5
    events.append(Event(round(when - 0.5, 3), "keyup", key="Control_L"))
    return events, round(when + 0.5, 3)


def synthetic_traces() -> dict[str, tuple[str, tuple[int, int] | None, float, list[Event]]]:
    """The synthetic traces by name: (description, window, duration,
    events). The ones without a window of their own are for a window of
    at least 1280 x 900 pixels."""
    # A diagonal sweep over the page: 125 moves per second for 3 s, 4 px
    # across and 2 px down per move, wrapping inside the area x 50 to 1230,
    # y 100 to 700 (the pointer rate of a mouse).
    sweep = [
        Event(round(i / 125, 3), "move", x=50 + (i * 4) % 1180, y=100 + (i * 2) % 600)
        for i in range(375)
    ]
    # A wheel burst: the pointer to the middle of the page, 10 notches down
    # and 10 up, 30 ms apart (a fast wheel), a pause between.
    burst = [Event(0.0, "move", x=640, y=500)]
    burst += [Event(round(0.5 + i * 0.03, 3), "wheel", notches=1) for i in range(10)]
    burst += [Event(round(1.5 + i * 0.03, 3), "wheel", notches=-1) for i in range(10)]
    osm_events, osm_duration = osm_map_trace()
    vjs_events, vjs_duration = videojs_page_trace()
    race_events, race_duration = race_drive_trace()
    voxel_events, voxel_duration = voxel_play_trace()
    rts_events, rts_duration = rts_play_trace()
    yt_events, yt_duration = youtube_session_trace()
    zoom_events, zoom_duration = zoom_steps_trace()
    return {
        "zoom-steps": (
            "synthetic: page zoom (M24 works item 7): Control held, Ctrl+= three times, Ctrl+- "
            "twice and Ctrl+0 (every key changes the zoom), each key pressed and released 80 ms "
            "later, 1.5 s apart",
            ZOOM_STEPS_WINDOW,
            zoom_duration,
            zoom_events,
        ),
        "youtube-session": (
            "synthetic: the YouTube watch page (target 14): the consent dialog's Reject all, "
            "wheel scrolls to the comments and back, the description opened, scrolled and "
            "closed, a hover on a related thumbnail (the preview); run with --settle 20",
            YOUTUBE_SESSION_WINDOW,
            yt_duration,
            yt_events,
        ),
        "rts-play": (
            "synthetic: the strategy game (target 13): Begin expedition, a box over the "
            "workers, a move order with the right button, a farm and a barracks from the "
            "build menu, control group 1 (Ctrl+1), a middle-button drag, the screen edge, "
            "held and tapped keys, pause and the menu; run with --settle 40 so that the "
            "terrain is ready",
            RTS_PLAY_WINDOW,
            rts_duration,
            rts_events,
        ),
        "race-drive": (
            "synthetic: the racing game (target 12): Enter on the title screen, then the "
            "arrow keys and WASD held for 16 s (accelerate, steer, brake), then the pause key "
            "twice; run with --settle 10 so that the boot has finished",
            RACE_DRIVE_WINDOW,
            race_duration,
            race_events,
        ),
        "voxel-play": (
            "synthetic: the voxel game (target 16): a click on the canvas starts the game "
            "and locks the pointer, then W, A, D and Space for 30 s of play; run with "
            "--settle 8 and a webgl build",
            VOXEL_PLAY_WINDOW,
            voxel_duration,
            voxel_events,
        ),
        "osm-map": (
            "synthetic: drags of the map of openstreetmap.org (five drags of 200 to 400 px, "
            "60 Hz moves, a rest before the release), then wheel zooms (three in, three out, "
            "400 ms apart, and a burst of five)",
            OSM_MAP_WINDOW,
            osm_duration,
            osm_events,
        ),
        "videojs-page": (
            "synthetic: the front page of videojs.org (hovers over the header links and the "
            "controls of the player, the appearance menu, wheel scrolls past the bars to the end "
            "of the page, and the gesture of the page's spring)",
            VIDEOJS_WINDOW,
            vjs_duration,
            vjs_events,
        ),
        "pointer-sweep": (
            "synthetic: a diagonal pointer sweep, 125 moves per second for 3 s",
            None,
            3.0,
            sweep,
        ),
        "wheel-burst": (
            "synthetic: the pointer to the page's middle, then 10 wheel notches down and "
            "10 up, 30 ms apart",
            None,
            2.5,
            burst,
        ),
        "idle-10s": ("synthetic: no input for 10 s", None, 10.0, []),
    }
