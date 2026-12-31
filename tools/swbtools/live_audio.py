"""Measures swb's playback of a live audio stream (M16 step 1a, docs/testing.md "Live
streams"): the page that does what the 1.fm page does, the headless run against the
local live server, and the analysis of the page's marks.

The page (`page_html`) makes `new Audio(url)`, sets `volume`, calls `play()` (as the
1.fm bundle does), listens to every media event and samples the element every
`SAMPLE_MS`. `analyze` turns the marks into numbers: when `playing` came, the media
time against the wall clock, the stalls (the media time stands still while the
element plays), `waiting` and `readyState` over time, the buffered end ahead of the
media time. Headless runs go in real time (`--settle-ms` waits on the real clock; a
test of the tool checked this), with the silent output: they separate the byte source
and the pipeline from the audio output.
"""

import json
import logging
import subprocess
import time
from pathlib import Path
from typing import Any

from swbtools import leftovers
from swbtools.live_stream import LiveServer, Plan, Recording
from swbtools.procsample import AT_S, ProcessSampler, summarize

log = logging.getLogger(__name__)

SAMPLE_MS = 250
# The list is kept apart from `EVENTS` of `tools/probes/live-audio.js` (the page of the probe
# cases): that one has `play` and not `timeupdate`; this one has `timeupdate` and not `play`.
EVENTS = [
    *("loadstart", "durationchange", "loadedmetadata", "loadeddata", "canplay"),
    *("canplaythrough", "playing", "waiting", "stalled", "suspend", "progress", "pause"),
    *("ended", "error", "emptied", "abort", "seeking", "seeked", "ratechange"),
    *("volumechange", "timeupdate"),
]
QUIET_IN_CONSOLE = ("timeupdate", "progress")
"""The events that the console does not get (the console log keeps 1000 lines)."""
QUIET_EVENTS = ("progress", "suspend", "timeupdate")
"""The events that `event_lines` leaves out by default (they come in numbers)."""
LEAN_CONSOLE_MS = 60_000
"""The lean page (`page_html(lean=True)`) writes one sample to the console per this time."""
STALL_MIN_MS = 400.0
"""A sample interval in which the media time moved less than this share of the wall
time counts toward a stall; a run of such intervals longer than this is a stall."""


def page_html(
    url: str,
    sample_ms: int = SAMPLE_MS,
    click: bool = False,
    console: bool = False,
    lean: bool = False,
    bare: bool = False,
) -> str:
    """The page of a live run: `new Audio(url)`, `volume`, `play()` at the load (or at
    a click: `click`, for the GUI's user activation), every media event and a sample
    of the element every `sample_ms`, in `window.__m`. With `console`, each mark is
    also written to the console as `livemark JSON`, so a run without the automation
    server (the GUI with sound) has them in its log.

    With `lean` the page keeps no history, so that a long run measures the browser and
    not the page (M16 step 4a2): `window.__m.s` holds only the last sample (`last`),
    `window.__m.ev` only the events that are not in `QUIET_EVENTS` (`n` counts all
    events by name), and the console gets those events and one sample per
    `LEAN_CONSOLE_MS`.

    With `bare` the page has no listener and no sampler: `new Audio`, `volume`, `play()`
    and the `click` and `play` marks only. A page that reads the element every second
    and handles its events makes the engine's own garbage (the JavaScript heap grows in
    steps and falls back), which a memory measurement of 30 minutes counts as the
    browser's (step 4a2); the run has no media analysis, only the record's gaps."""
    events = json.dumps(EVENTS)
    return (
        "<!doctype html><meta charset=utf-8><title>live</title>"
        "<body><button id=b>play</button><script>\n"
        "const m=window.__m={ev:[],s:[],play:null,n:{}};\n"
        "const T0=Date.now();const now=()=>Date.now()-T0;\n"
        f"const CONSOLE={json.dumps(console)};\n"
        f"const LEAN={json.dumps(lean)};\n"
        f"const BARE={json.dumps(bare)};\n"
        f"const LEAN_MS={LEAN_CONSOLE_MS};\n"
        f"const QUIET={json.dumps(QUIET_EVENTS if lean else QUIET_IN_CONSOLE)};\n"
        "let lastOut=-1e9;\n"
        "const out=(k,o)=>{o.t=now();o.k=k;"
        "if(CONSOLE&&!QUIET.includes(o.e2))console.warn('livemark '+JSON.stringify(o))};\n"
        "let a=null;\n"
        "const state=()=>({ct:a.currentTime,rs:a.readyState,ns:a.networkState,p:a.paused,"
        "e:a.ended,d:String(a.duration),"
        "b:Array.from({length:a.buffered.length},(_,i)=>[a.buffered.start(i),a.buffered.end(i)]),"
        "sk:Array.from({length:a.seekable.length},(_,i)=>[a.seekable.start(i),a.seekable.end(i)])});\n"
        "function start(){\n"
        f"  a=new Audio({json.dumps(url)});a.volume=0.8;\n"
        f"  if(!BARE)for(const e of {events})a.addEventListener(e,()=>{{"
        "m.n[e]=(m.n[e]||0)+1;if(LEAN&&QUIET.includes(e))return;"
        "const o=state();o.e2=e;m.ev.push(o);out('ev',o);o.t=now()});\n"
        "  out('click',{});m.t0=now();\n"
        "  a.play().then(()=>{m.play='resolved';out('play',{r:'resolved'})},"
        "e=>{m.play='rejected '+e;out('play',{r:'rejected '+e})});\n"
        "  if(!BARE)setInterval(()=>{const o=state();o.t=now();\n"
        "    if(LEAN){m.last=o;if(o.t-lastOut>=LEAN_MS){lastOut=o.t;out('s',o)}return}\n"
        f"    m.s.push(o);out('s',o)}},{sample_ms});\n"
        "}\n"
        + ("document.addEventListener('click',start,{once:true});\n" if click else "start();\n")
        + "</script>\n"
    )


def read_marks(value: Any) -> dict[str, Any]:
    """The marks of `window.__m` from the `--eval` answer (a JSON line)."""
    if isinstance(value, str):
        value = json.loads(value)
    return value if isinstance(value, dict) else {}


def analyze(marks: dict[str, Any], seconds: float) -> dict[str, Any]:
    """The numbers of a run from its marks: the events with times, the media time
    against the wall clock, the stalls and the buffered end."""
    samples = marks.get("s") or []
    events = marks.get("ev") or []
    t0 = marks.get("t0") or 0
    first = {}
    counts: dict[str, int] = {}
    for e in events:
        name = e.get("e2", "?")
        counts[name] = counts.get(name, 0) + 1
        first.setdefault(name, round(e["t"] - t0))
    out: dict[str, Any] = {
        "play_promise": marks.get("play"),
        "event_counts": counts,
        "first_event_ms": first,
        "waiting_at_ms": [round(e["t"] - t0) for e in events if e.get("e2") == "waiting"][:40],
    }
    if len(samples) >= 2:
        out.update(media_time(samples, t0))
    return out


def media_time(samples: list[dict[str, Any]], t0: float) -> dict[str, Any]:
    """The media time against the wall clock over the samples after the first
    `playing` sample: the rate, the stalls (runs where it stood still), the largest
    lag, the readyState and the buffered end ahead of the media time."""
    playing = [s for s in samples if not s["p"] and s["ct"] > 0]
    if len(playing) < 2:
        return {"playing_samples": len(playing)}
    start = playing[0]
    stalls: list[tuple[float, float]] = []
    run_start: dict[str, Any] | None = None
    last_moved = start
    for s in playing[1:]:
        if s["ct"] > last_moved["ct"] + 1e-6:
            if run_start is not None and s["t"] - run_start["t"] >= STALL_MIN_MS:
                stalls.append((round(run_start["t"] - t0), round(s["t"] - run_start["t"])))
            run_start = None
            last_moved = s
        elif run_start is None:
            run_start = last_moved
    if run_start is not None and playing[-1]["t"] - run_start["t"] >= STALL_MIN_MS:
        stalls.append((round(run_start["t"] - t0), round(playing[-1]["t"] - run_start["t"])))
    end = playing[-1]
    wall = (end["t"] - start["t"]) / 1000
    lag = max(abs((s["ct"] - start["ct"]) - (s["t"] - start["t"]) / 1000) for s in playing)
    ahead = [
        round(s["b"][-1][1] - s["ct"], 2) for s in playing if s["b"] and s["b"][-1][1] >= s["ct"]
    ]
    return {
        "playing_samples": len(playing),
        "first_playing_sample_ms": round(start["t"] - t0),
        "ct_start": round(start["ct"], 3),
        "ct_end": round(end["ct"], 3),
        "wall_s": round(wall, 2),
        "ct_rate": round((end["ct"] - start["ct"]) / wall, 4) if wall > 0 else None,
        "max_lag_s": round(lag, 3),
        "stalls": stalls[:40],
        "stall_count": len(stalls),
        "stall_total_ms": sum(length for _, length in stalls),
        "ready_states": sorted({s["rs"] for s in samples}),
        "network_states": sorted({s["ns"] for s in samples}),
        "buffered_ahead_s": {
            "min": min(ahead) if ahead else None,
            "max": max(ahead) if ahead else None,
            "last": ahead[-1] if ahead else None,
        },
        "duration": end["d"],
        "seekable_last": end["sk"],
        "ended": end["e"],
    }


def probe_values(text: str) -> dict[str, dict[str, Any]]:
    """The first `js` value of each case in the output of `swbtools probe --json` of
    `tools/probes/live-audio.json` (`liveRun`: `{m: marks, log: the server's view,
    end}` and the case's own fields), by case name. Cases without such a value are
    left out."""
    data = json.loads(text)
    values: dict[str, dict[str, Any]] = {}
    for case in data.get("cases", []):
        for row in case.get("results", []):
            value = row.get("value") if row.get("kind") == "js" else None
            if isinstance(value, dict) and isinstance(value.get("m"), dict):
                values[case["name"]] = value
                break
    return values


def event_lines(marks: dict[str, Any], skip: tuple[str, ...] = QUIET_EVENTS) -> list[str]:
    """The events of a run as text lines: the time since the click in ms, the event,
    the media time, `readyState`, `networkState`, the buffered range, `duration` and
    `seekable` at the event. `skip` names the events left out (the many `progress`
    and `suspend`); a skipped event shows as a count in the next line."""
    t0 = marks.get("t0") or 0
    lines = []
    skipped = 0
    for e in marks.get("ev") or []:
        if e.get("e2") in skip:
            skipped += 1
            continue
        buffered = " ".join(f"{a:.2f}-{b:.2f}" for a, b in e.get("b", []))
        seekable = " ".join(
            f"{a:.2f}-{b if b is None else round(b, 2)}" for a, b in e.get("sk", [])
        )
        lines.append(
            f"{round(e['t'] - t0):7d} ms {e.get('tag', ''):6s} {e.get('e2', '?'):14s} "
            f"ct={e['ct']:.2f} rs={e['rs']} ns={e['ns']} buffered=[{buffered}] "
            f"duration={e['d']} seekable=[{seekable}]"
            + (f" error={e['er']}" if e.get("er") is not None else "")
            + (f" (+{skipped} skipped)" if skipped else "")
        )
        skipped = 0
    return lines


def run_headless(
    binary: Path,
    recording: Recording,
    plan: Plan,
    seconds: float,
    work: Path,
    name: str,
    url: str | None = None,
) -> dict[str, Any]:
    """One headless run (real time, `--js`, the silent output) of the page against the
    local live server for `seconds`; the result is the analysis, the server's view
    and the swb log's warnings. `url` replaces the local server (the real stream:
    network; only when the notes allow it)."""
    work.mkdir(parents=True, exist_ok=True)
    server = None if url is not None else LiveServer(recording, plan)
    result: dict[str, Any] = {"name": name, "seconds": seconds, "plan": plan.__dict__}
    if server is not None:
        server.start()
    try:
        stream = url if url is not None else server.url  # type: ignore[union-attr]
        page = work / f"{name}.html"
        page.write_text(page_html(stream, click=True), encoding="utf-8")
        # The click is the user activation (no autoplay in swb headless, as in Chromium);
        # the wait step runs the page's clock in real time.
        steps = json.dumps([{"click": "#b"}, {"wait": int(seconds * 1000)}])
        command = [
            str(binary), "--headless", "--js", "--timeout", "60", "--steps", steps,
            "--eval", "JSON.stringify(window.__m)", f"file://{page}",
        ]  # fmt: skip
        env = {"RUST_LOG": "warn,swb_media=debug,swb_net=debug", "PATH": "/usr/bin:/bin"}
        started = time.monotonic()
        leftovers.guard()
        process = subprocess.Popen(
            command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env
        )
        sampler = ProcessSampler(process.pid).start()
        try:
            stdout, stderr = process.communicate(timeout=seconds + 90)
        except subprocess.TimeoutExpired:
            process.kill()
            process.communicate()
            raise
        finally:
            sampler.stop()
        result["wall_s"] = round(time.monotonic() - started, 1)
        (work / f"{name}.log").write_text(stderr, encoding="utf-8")
    finally:
        if server is not None:
            server.stop()
    result["exit"] = process.returncode
    result["process"] = summarize(sampler.samples, at_s=AT_S)
    value = None
    for line in stdout.splitlines():
        if line.startswith('{"value"'):
            value = json.loads(line).get("value")
    marks = read_marks(value)
    (work / f"{name}.marks.json").write_text(json.dumps(marks), encoding="utf-8")
    result.update(analyze(marks, seconds))
    if server is not None and server.connections:
        result["server"] = [c.summary(sends=True) for c in server.connections]
    return result
