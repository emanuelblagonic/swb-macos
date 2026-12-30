# Performance

How to measure swb's speed. Measure before you optimize. The sections
are dated records: the newest pipeline baseline is the M8 feature 7b1
table in "Baseline"; the newest GUI budgets are in "M14 exit: media
budgets", "The hero's main thread" and "The YouTube watch page in the
GUI". Run `just perf` for current numbers, and compare them with the
baseline after changes to style, layout or paint.

## Measuring

`just perf` builds the release binary and runs `swbtools perf` (directly:
`uv run --project tools swbtools perf [NAME...] [--runs N]`, which uses the
existing binary). For each page fixture, it runs:

```
swb --headless --replay fixtures/pages/NAME --test-fonts --size 1280x800 --animations off --bench 20 URL
```

`--bench N` loads the page, renders it once, and then runs each stage N
times:

| Stage | What it measures |
|-------|------------------|
| `parse` | HTML parsing of the document (the bytes are fetched again from the fixture and parsed N times) |
| `stylesheets` | Parsing all stylesheets and building the rule index (`Stylist`); in the browser a rebuild of the stylist after a change parses only new or changed sheets, the benchmark drops the parsed sheets before each run |
| `style` | The cascade: computed styles of all elements |
| `layout` | Box tree construction and layout (text shaping included) |
| `display_list` | Building the display list |
| `raster` | Rasterizing the first viewport (1280×800 device pixels) |

Before each run, all results are discarded (`Page::restart_pipeline`), so
every stage runs again. Fonts, shape plans and glyph masks stay cached
between runs, as they do in the browser (shaping results are cached only
within one layout pass). `--bench` prints JSON:

```json
{
  "url": "https://senko.net/",
  "runs": 20,
  "elements": 65,
  "viewport": [1280.0, 800.0],
  "stages": {
    "layout": {"first_ms": 0.43, "median_ms": 0.305},
    ...
  },
  "flushes": {
    "style": {"runs": 1, "ms": 0.08},
    "layout": {"runs": 1, "ms": 0.43},
    "forced_style": {"runs": 0, "ms": 0.0},
    "forced_layout": {"runs": 0, "ms": 0.0},
    "element_style": {"runs": 0, "ms": 0.0}
  }
}
```

`flushes` counts the style and layout runs of the load (up to and
including the first render, before the N runs): all full runs, the runs
that script queries forced, and the computations of the style of one
element and its ancestors (ADR 0028 section 9). With JavaScript off, the
forced and element counts are 0.

`first_ms` is the time at the end of loading: the last time each stage ran
while the page loaded (stages run again when stylesheets and images
arrive, so this is not always the first, cold run), and the first raster.
`median_ms` is the median of the N runs. `swbtools perf` prints the medians as a Markdown
table.

With `RUST_LOG=swb_engine=debug`, swb also logs the duration of each stage
whenever it runs (style, layout, display list).

### Interaction stages (`--bench`, M11)

After the stages, `--bench` runs three interaction stages (`animation`,
`hover`, `scroll`) with the page's normal input paths: `Page::mouse_move`
or `Page::wheel`, then `Page::render_update` (hover and animation) or
`Page::render` (scroll) into the viewport pixmap when the input says that
the page needs a repaint, as the GUI does. The GUI's composition of the window (the
toolbar and the copies, 5.5 ms at 1280 x 900 before M11 feature 3) is not
part of the times. The result is the key `interaction` of the JSON (the
sample shows the keys; the numbers of `animation`, `render` and
`raster_cache` are illustrative):

```json
"interaction": {
  "animation": {
    "frames": 30, "median_ms": 12.0, "style_ms": 3.0, "layout_ms": 0.0,
    "display_list_ms": 2.0, "raster_ms": 4.0, "restyled_elements": 120,
    "paint_only_frames": 30, "layout_runs": 0, "paint_ms": 1.5,
    "render": { "raster_ms": 4.0, "raster_p90_ms": 6.0, "damage_ms": 0.8,
      "full_frames": 1, "region_frames": 29, "empty_frames": 0,
      "region_pixels_median": 90000 }
  },
  "hover": {
    "grid": [8, 6], "rounds": 5, "steps": 240, "changed": 120,
    "changed_median_ms": 91.6, "changed_p90_ms": 123.9,
    "median_ms": 75.6, "p90_ms": 123.3,
    "style_runs_per_change": 1.0, "layout_runs_per_change": 0.6,
    "style_ms_per_change": 24.1, "layout_ms_per_change": 3.1,
    "render": { "raster_ms": 8.0, "raster_p90_ms": 20.0, "damage_ms": 1.0,
      "full_frames": 1, "region_frames": 119, "empty_frames": 0,
      "region_pixels_median": 40000 }
  },
  "scroll": {
    "steps": 40, "median_ms": 5.8, "p90_ms": 15.3,
    "step_ms": [6.6, 6.1, "..."], "step_kinds": "MMMM...",
    "style_runs": 0, "layout_runs": 0, "style_ms": 0.0, "layout_ms": 0.0,
    "render": { "raster_ms": 4.0, "raster_p90_ms": 9.0, "damage_ms": 0.2,
      "full_frames": 2, "region_frames": 38, "empty_frames": 0,
      "region_pixels_median": 700000 }
  },
  "scroll_full": { "steps": 40, "median_ms": 7.0, "p90_ms": 13.0, "...": "as scroll" },
  "raster_cache": {
    "peak_bytes": 8000000, "bytes": 6000000, "entries": 12, "hits": 300, "misses": 14
  }
}
```

- Hover: a grid of 8 x 6 points over the viewport (the centers of the
  cells, so inset from the edges), visited row by row. The pointer starts
  outside the page (`mouse_leave`). The grid is visited for `min(N, 5)`
  rounds (`rounds`); each step is one move and, if the move needs a
  repaint, one render. A step
  `changed` the hover state if it ran a style pass (the style run counter
  of `FlushCounters` moved: a move that keeps the hovered element, or
  changes nothing that a selector or script sees, runs none). The times
  are of the move and its render together, in milliseconds: the median
  and 90th percentile (nearest rank) of the steps that changed it, and of
  all steps. `style_runs_per_change` and `layout_runs_per_change` are the
  runs of the style pass and of layout per changing step (layout runs
  when a style change needs it); `*_ms_per_change` their time. The
  `per_change` values are `null` if no step changed anything.
  `state_restyles` (since M11 feature 5, ADR 0041) counts the paths of
  the restyles of all hover steps: `targeted`, `nothing` (a targeted
  restyle that found no element to restyle), `restyled_elements`, and the
  full restyles by reason (`full_other_states`, `full_everything`,
  `full_root_font_size`, `full_containers`, `full_counters`,
  `full_too_large`, `full_structure`; the last two since M11 feature 6,
  ADR 0042); the same counts of the load are in `flushes.state_restyles`,
  and `flushes.dom_restyles` has the paths of the restyles after DOM
  changes with the same keys. The hover stage reports the state paths
  only. `swbtools perf` prints them as a third table.
- Scroll: `Page::wheel` of 100 px down at the middle of the viewport,
  from the top of the page, until the page does not scroll any more or 20
  steps; then the same up. A step that does not scroll is not counted.
  `steps` is the number of steps, `median_ms` and `p90_ms` their time,
  `style_runs`, `layout_runs` and their time (`*_ms`) are the totals of all
  steps. A scroll changes no style, so style and layout stay 0 unless a
  script's scroll handler changes the page.
- Animation (since M13 feature 3b, ADR 0044 section 8; first in the
  JSON): with the page's frames painted (`Page::set_paints_frames`), up to
  30 frames in at most 3 s of real time; each frame is the page's pump at
  its next frame (the rendering update moves the animations) and a render
  if the frame is outdated. `frames` counts the frames that restyled,
  `median_ms` is their median time, `style_ms` and `layout_ms` the
  medians of the style and layout time that the frames ran (0 for a frame
  without a layout; since M13 feature 4a), `display_list_ms` and
  `raster_ms` the medians of the stage times of those frames (the last run
  of each stage), `restyled_elements` the elements that their restyles
  restyled. Since feature 4a also `paint_only_frames` (frames whose layout
  stayed: ADR 0044 section 9), `layout_runs` and `paint_ms` (the time of
  the refresh of the fragments). Without a running animation
  (`--animations off`, as `swbtools perf` runs) the stage does nothing:
  `{"frames": 0, ...}`.
- Paint-only changes (since M13 feature 4a): the hover stage also reports
  `paint_only_changes` (the changing steps whose restyle changed paint
  properties only, so that the layout stayed and the fragments got the new
  styles), `paint_fallbacks` (those whose refresh gave up and laid out
  again) and `paint_ms_per_change`. `swbtools perf` prints
  `paint_only_changes` as a column of the interaction table.
- Damage (since M13 feature 4b, ADR 0044 section 18): the hover and
  animation steps render with `Page::render_update` into the pixmap of the
  last frame, as the GUI does, so their raster is that of the damage. Since
  M28 step 2 (ADR 0075) the scroll steps do too: each moves the kept pixels
  and rasterizes the damage of the scroll; `scroll_full` holds the same
  steps with a full raster each. Both scroll stages start with empty
  raster caches (`Page::clear_raster_cache`), so that they do the same
  work; they also report the time of each step (`step_ms`) and what it
  drew (`step_kinds`: `M` moved pixels and regions, `F` a full raster,
  `R` regions, `E` nothing). The stages
  report `render` for the steps that rendered: `raster_ms` and
  `raster_p90_ms` (the raster of the damage), `damage_ms` (the median time
  of the diff of the display lists), `full_frames`, `region_frames` and
  `empty_frames` (frames without damage), and `region_pixels_median` (the
  device pixels of a region frame).
- Raster cache (since M13 feature 4c, ADR 0044 section 19): `raster_cache`
  has the counts of the document's raster cache after the stages:
  `peak_bytes` (the most bytes it held), `bytes`, `entries`, `hits` and
  `misses`. Since M19 step 5b the results of filter groups (the blurs of box
  shadows; ADR 0045, amendment of 2026-12-09) have their own counts in the
  same object: `filter_peak_bytes`, `filter_bytes`, `filter_entries`,
  `filter_hits` and `filter_misses`.
- Layers (ADR 0187): `animation_layers` and `scroll_layers` are the stages
  `animation` and `scroll` with `Page::render_layers`, as the window of macOS
  draws, without the copies to the graphics card and its own work. `layers` is
  the number of layers of the last frame (0: the page is drawn as one picture),
  `layers_bytes` the size of their textures.

The stages work with JavaScript on: `--js --virtual-time` (and the
fixture's `--now` and `--settle-ms`) as for the other JS tools. `swbtools
perf --js NAME...` runs the fixtures of `fixtures/js/` that way and prints
the interaction numbers as a second Markdown table (columns: the hover
steps, those that changed the state, the median and p90 of the changing
steps and of all steps, the style and layout runs per change; the scroll
steps, median, p90, style and layout runs).

### The frame log of the GUI (M11)

`RUST_LOG=swb::gui=debug swb URL` makes the GUI print three kinds of lines on
standard error, with times in seconds of `CLOCK_MONOTONIC` (six decimals):

```
batch start=12.500000 end=12.562500 moves=3 wheels=1 presses=0 releases=2 keys=4 frame=1
frame at=100.250000 render=0.010000 compose=0.003000 present=0.001500 full=0 moved=0 rects=2 pixels=31500
media at=100.500000 wakeups=640 shown=300 dropped=0 decoded=306 converted=300
```

- `batch`: one per batch of window events that had input, from the start of
  `new_events` to the end of `about_to_wait` (the wheel is applied, and
  the page's tasks that are due run, inside the batch). The counts are the
  input events that the window delivered in the batch (`moves`: pointer
  moves; `wheels`: wheel events; `presses` and `releases`: mouse buttons;
  `keys`: key events). `frame` is 1 if the batch requested a redraw (the
  frame decision at the end of `about_to_wait`, ADR 0040 section 2), else
  0: the batch changed nothing that a frame shows (M11 feature 7). A batch
  without input prints no line.
  On macOS the pages have threads of their own (ADR 0191): the page's tasks are
  not in the batch, and `render` below is the time on the page's thread.
- `frame`: one per presented frame. `at` is the time after `present`; the
  other three are durations: from the start of the redraw to the end of
  the page render (the surface resize and the allocation of the pixmaps
  included), the composition (the copy of the page into the frame, the
  toolbar, the conversion into the window buffer), and `present`. Since
  M13 feature 4b the damage of the page raster follows (ADR 0044 section
  18): `full` 1 for a full raster, `rects` the rectangles of damage that
  were rasterized and `pixels` the device pixels rasterized; all 0 when the
  page was not drawn (a frame for the toolbar or the bubble only, or a frame
  without damage).
- `media at=T wakeups=N shown=N dropped=N decoded=N converted=N` (M14
  feature 7b): at most twice a second, and only when a number changed.
  `wakeups` counts the wake-ups of the event loop since the start (one per
  `new_events`); the other four are the counters of the video pipelines of
  the page: frames shown, dropped, decoded, and converted to pixels.
- `sync at=T video=S media=S audio=A` (M14 feature 8): after each
  present, one line per playing painted video. `video` is the
  presentation time of the frame drawn, `media` the element's media time
  on its clock at the present, and `audio` 1 when that clock is the audio
  clock. `media - video` is at most a frame period plus the time to draw.
  Measured on a private PipeWire daemon (docs/testing.md "Audio output")
  over 180 s of `mux-1080p30-20s.mp4` (`loop`, muted, 1280 x 720): `media -
  video` 0.07 to 16.0 ms, no frame over the frame period (33.3 ms), 0
  dropped; after 10 seeks 0 to 18.6 ms. Sound costs 0.3 to 0.4 % of a
  core for an AAC file; the demux thread wakes about twice a second per
  playing audio element (the timed wait for room in the ring).

- `thread at=T wakeups=N busy=S pump=S redraw=S` (M15 step 7c1): at most
  twice a second, when the thread was busy: the seconds that the main
  thread's batches took since the last such line (`new_events` to the end of
  `about_to_wait`), of which the page's `pump` (tasks, the rendering update
  with the animation frame callbacks and the style and layout that they
  force, the media steps) and the redraws (render, composition, present);
  the rest is the handling of window events. `RUST_LOG=task-time=debug`
  adds, for each task of 1 ms or more, the split into the script body, the
  microtask checkpoint and the rest; `swb_engine::document::frame_damage=debug`
  adds a `raster: D (damage D)` line to each render that rasterized.

The log costs a few counters per event; the clock reads and the lines exist
only at the debug level. `swbtools gui-latency` (docs/testing.md) reads
these lines. Together with `RUST_LOG=swb_engine::document::pipeline=debug`
(the style, layout and display list stages) they show what a burst of input
costs.

## Default media controls (M14 feature 9)

Release build with media, GUI on a private Xvfb, `--no-audio-output` with
an empty `PIPEWIRE_RUNTIME_DIR`, window 1280 x 720, `mux-1080p30-20s.mp4`
muted, `autoplay`, `loop`, in a 640 x 360 box; 4 s of warm-up (6 s for the
cases with a still pointer) and 10 s measured; one run each (with a script
before `swbtools media-gui` existed; the numbers come from the frame log;
the tool's controls cases repeat them in "M14 exit: media budgets", which
supersedes this table):

| Case | CPU % | Frames/s | Dropped | Wake-ups/s |
|---|---|---|---|---|
| Controls, the pointer moves every 0.3 s (controls shown) | 36.7 | 33.3 | 0 | 77.4 |
| No controls, the same pointer | 33.6 | 30.0 | 0 | 69.5 |
| Controls, the pointer still (hidden after 2.5 s) | 34.9 | 30.0 | 0 | 64.5 |
| No controls, the pointer still | 34.1 | 30.0 | 0 | 64.7 |
| Controls, paused, the pointer in the video | 0.0 | 0 | 0 | 0 |

Shown controls cost 9 % more CPU than none (budget 10 %): about three
extra frames a second for the hover and the quarter-second steps of the
position, each with a build of the display list. Hidden controls cost
nothing (the same frames and wake-ups), and so do paused controls with a
still pointer. A change of the controls runs no layout (tested with the
layout counter) but builds the whole display list again: 0.54 ms on the
ars-technica fixture (1,943 elements; layout 6.5 ms), at 4 Hz while the
controls show and at 60 Hz during the 0.7 s fade (backlog: splice the
controls' items into the list).

## Media memory (M14 feature 10a)

Release build with media, headless, virtual time, peak RSS (an empty page
72 MiB); before is the binary of 0ea59c7:

| Page | Before 10a | After 10a |
|---|---|---|
| 1 video at the size limit (8192 x 4352), playing | 1,280 MiB | 792 MiB |
| 4 videos at the size limit, playing | 4,297 MiB | 2,230 MiB |
| 16 videos at the size limit, playing | killed at the 16 GiB cap | 2,292 MiB |
| 32 videos at the size limit, playing | killed at the 16 GiB cap | 2,475 MiB |
| 16 / 32 at the size limit, `preload=auto` (paused) | 16,131 / 16,128 MiB | 2,170 / 2,191 MiB |
| 300 paused 320 x 240 videos | 349 MiB | 361 MiB |
| 1,000 paused 320 x 240 videos | 586 MiB | 562 MiB |
| 300 paused 1080p videos | 4,380 MiB | 2,461 MiB |
| 1,000 paused 1080p videos | 10,057 MiB | 2,547 MiB |
| 1,000 `<video preload=auto>` (320 x 240) | 583 MiB | 554 MiB |
| 16 videos that declare 16 x 16 and switch to 8192 x 4352 | over 4 GiB (killed at the cap) | 2,077 to 2,216 MiB |

Bounds: 2 GiB of decoded frames per process (open runs; a frame that grows
in the stream grows its run's share or fails the run), 256 MiB of retained
frames per document (reduced copies at the size of the box before frames
go; a reduction costs 3.5 to 4 ms for a 1080p frame and 14.5 ms for a 4K
frame in a release build, at most 8 Mpx of source pixels per sync, about
15 ms), FFmpeg's own frames on top (at most 2 frame threads above the 4K
frame, by the declared size). ADR 0047 "Implementation notes (M14 feature
10a)".

## M14 exit: media budgets (feature 10b)

`swbtools media-gui --suite budgets --runs 3 --check` (docs/testing.md
"Media in the GUI"), release build with media, GUI on a private Xvfb, window
1280 x 720, idle machine (load 0.3), silent (`--no-audio-output`); the M4A
and the sync also on the private PipeWire daemon. Chromium:
`docs/media-diagnosis.md` section 6 (CPU of all its processes). The limit
is the worst of three idle runs plus 25 %, rounded up (26 to 31 % above
the worst; 1 % of a core at least for a file that plays; twice the worst
for the start times; 0.2 % for the idle states). Limits in `BUDGETS` of
`tools/swbtools/media_gui.py`.

| Budget | Chromium | swb, 3 runs | Limit |
|---|---|---|---|
| 1080p 30 fps playing, CPU % of one core | 24.9 | 42.6, 41.8, 41.7 | 55 (was 150) |
| 1080p: RSS above the idle page, MiB | 537 (all processes) | 166.5, 168.8, 168.3 | 220 (was 600) |
| 1080p: frames a second, dropped | 30.0, 0 | 29.99, 29.98, 29.98; 0 | 0.98 of the rate; 0 |
| Wikimedia 2558 x 1626, 25 fps: CPU % | 21.6 | 50.8, 50.8, 50.4 | 65 (was 150) |
| Wikimedia: RSS above idle, MiB; dropped | 510; 0 | 239.8, 242.0, 227.3; 0 | 310 (was 600); 0 |
| 4K 24 fps: peak RSS, MiB; CPU %; dropped | 984; 93.2; 0 | 515.2, 516.1, 511.6; 109.3, 108.3, 109.4; 0 | 650 (was 1,536); no CPU budget |
| paused, ended (1080p, Wikimedia, 4K): CPU % | 0.0, 0.1 | 0.0 (all runs) | 0.2 |
| `display: none` paused; hidden window paused: CPU % | not measured | 0.0 (all runs) | 0.2 |
| hidden window, playing: CPU % | not measured | 11.6, 11.8, 11.4 | 15 |
| M4A playing: CPU %, silent / on the private daemon | not measured | 0.1, 0.2, 0.2 / 0.3, 0.4, 0.4 | 1 (was 3) |
| 1080p: `loadedmetadata`, ms | not measured | 14, 18, 13 | 40 (was 300) |
| 1080p: first frame, ms | not measured | 49.7, 48.6, 45.4 | 100 (was 500) |
| 1080p: seek to its frame (paused), ms | not measured | 58.8, 61.1, 65.1 | 85 (was 250) |
| controls: CPU with / without (moving pointer; still) | not measured | 1.053; 1.0 (medians) | 1.10 |
| controls paused: CPU % | not measured | 0.0 | 0.2 |
| 1080p, 180 s + 10 seeks: `media - video`, ms | at most 33.3 | 0.06 to 17.0; after seeks 0.06 to 16.9 (7 runs; one line of 37,000 at 33.98) | 33.3 (one period) |

Wake-ups a second while a painted video plays: 64.0 (1080p 30 fps), 52.5
(Wikimedia 25 fps), 51.8 (4K); with controls and a moving pointer 70.5 to
71.5 against 67.0. Two turns of the loop per frame (the due time, then
winit's redraw turn 8 to 15 microseconds later); drawing in
`about_to_wait` halves them (34.6) at the same CPU. CPU by thread for the
Wikimedia file: main thread 35 to 37 % (the page raster of each frame),
the video thread (conversion) 8.5 to 8.9 %, eight decode threads 0.7 to
0.9 % each. A second set of three runs with another process (the owner's
video capture) at 10 % of a core: CPU 8 to 17 % higher, within the limits;
the one line of the sync over a frame period was in a run with that
process. ADR 0047 "Implementation notes (M14 feature 10b)".

## Live audio streams (M16)

The budgets and the numbers of a live audio stream (CPU and memory over 30 minutes, works item 5, the
process sampler's `at` numbers at 600 and 1,800 s, the comparison with Chromium) are in ADR 0047
"Implementation notes (M16 step 4b)".

## The hero's main thread (M15 step 7c1)

Release build with media, GUI on a private Xvfb, window 1280 x 720 (the
viewport is 1280 x 720 for the hero and 1280 x 680 for the plain page),
silent. The hero is `hero:session:full` (the replay of
`fixtures/js/videojs-player`), the plain page is `1080p:playing:full` (M14).
The owner's desktop ran: Chrome's GPU process at 70 % of a core, Firefox at
20 %, load average 2.0 to 2.5. Runs, logs and the scripts: `out/m15-f7c/`.
Chromium was not run in this step. No `perf` is installed, so the stages
come from the logs: `swbtools media-gui --rust-log-extra
task-time=debug,swb_engine::document::pipeline=debug,swb_engine::document::frame_damage=debug`
(the log costs a few percent of the thread; the numbers below are from one
such run of 10 s, 433 presents, and agree with two more) and a new `thread`
line of the frame log ("The frame log of the GUI (M11)").

### Where the time goes, hero `playing`

43.3 presents a second; 24 carry a new video frame, 19 do not. The main
thread is 98 % busy (the share of step 7a's runs without the debug log; all
threads 107 %). In the logged run of the table below it is 102 % (the log
itself costs some), by the `thread` line: the page's pump 45 %, the redraws
56 %. Milliseconds per present:

| Stage | Median | p90 | ms per second | Share of the thread |
|---|---|---|---|---|
| script: the animation frame callback task (the callback 0.2, the microtask checkpoint 2.8) | 2.98 | 3.15 | 134 | 13 % |
| style: a full restyle of the document, and the targeted restyle of the animated elements | 4.00 | 4.21 | 174 | 17 % |
| layout of the whole document | 1.61 | 1.68 | 70 | 7 % |
| display list | 0.72 | 0.78 | 28 | 3 % |
| raster, all presents (with a new video frame 14.55, without 7.83) | 13.96 | 14.87 | 500 | 50 % |
| composition into the window buffer | 0.35 | 0.49 | 13 | 1 % |
| present | 0.01 | 0.01 | 0.2 | 0 % |
| the rest: timers, observers, media events, the loop | | | about 80 | 8 % |

The video's conversion to RGBA and its upload are not on this thread: the
video thread takes 1.4 % of a core and the eight decode threads about 1 %
each. The pump's share (script, style, layout) is the page's own work.

### Why 43 presents a second, and what each changes

The page's `requestAnimationFrame` callbacks come from one place: the
`time` store of Video.js 10 (`volume.Cnpbkj37.js`): while the video plays,
it calls `requestAnimationFrame` again after each frame and sets the
store's `currentTime` when it changed (in swb, `currentTime` moves on every
page frame). Each set makes the subscribers render: React updates the time
slider (its fill and thumb) and, twice a second, the time text. One
callback runs per frame (`pf` of the trace: 1). What the DOM changes per
frame: the `style` attribute of `.media-time-slider-chapter` and of
`.media-slider`, and `aria-valuenow` of `.media-slider-thumb`; every 0.5 s
also the text and `datetime` of the two `time` elements, `aria-label` and
`aria-valuetext`. Nothing is inserted or removed.

Why 43 and not 60: the data does not measure a cause. A present costs about
23 ms of the thread (the table's ms per second add up to about 1000, over
43.3 presents: the stages 21 ms and the rest 2 ms), so a thread that is busy
all the time cannot run more than about 43 presents a second. This is a
derivation from the numbers, not a measured cause.

| Present | Per second | What changed | Style | Layout | Raster |
|---|---|---|---|---|---|
| with a new video frame | 24 | the frame (generation of its image) and the slider | full restyle 4.0 ms | 1.6 ms | full, 14.55 ms (the damage is 8 rectangles, more than half of the viewport) |
| the page only | 19 | the slider | full restyle 4.0 ms | 1.6 ms | one rectangle of 1280 x 187 px, 7.83 ms |

The restyle is a full one every time (`full restyle after DOM changes
(Containers)`, 434 of 434): the skin's rules are `@container media-root
(...)` and `@container not style(...)`, the slider's elements read a query
container, and the targeted restyle gives up when a restyled element read
one (ADR 0041 section 4, item 5). A frame whose callbacks change nothing
does less: the frames of the paused phase (4.3 a second with the init
script's poll, 0.3 without it) cost about 1 ms: the targeted restyle of the
9 elements of the page's CSS animations (0.2 to 0.4 ms), the paint-only
refresh and the display list (0.35 to 0.6 ms); no layout, and no raster
(the damage is none). A new video frame alone, in the plain page,
rasterizes the video's rectangle, which is the whole viewport there
(`damage: full raster (2 rectangles cover more than half of the
viewport)`, 720 of 722 presents); in a box on a page (M14) the region
raster draws only the box.

### Against the plain page

`1080p:playing:full:20`, three runs (before the fixes): CPU 46.05, 45.9,
48.7 %, the main thread 29.5, 29.7, 30.7 %, 30 presents a second, no
dropped frame; the pump is 0.2 % of the thread and the redraw 29 %: the
raster is 9.0 ms per present (the video, 1920 x 1080 into 1280 x 680). The
hero's 43 presents cost 14.6 ms (with a video frame: 9 ms of video and 5.6
ms of the page's overlays) or 7.8 ms (without), and the pump adds 10 ms per
present (the script, style and layout above). So the video itself is about
a fifth of the hero's thread (9 ms for 24 frames a second); the page around
it is the rest: its overlays (5.6 ms for each frame, 7.8 ms for each
page-only present), and the pump (10 ms for each present).

### The peak memory at 2160p

`hero:quality:full`, three runs with a sampler of `/proc` every 0.1 s
(`rss_sampler.py`, in the notes of the step; at each new maximum it adds up
the mappings of `smaps` by kind). The harness number is `VmHWM` above the
page before play: 640.1, 645.6, 635.6 MiB (limit 600). RSS of run 1 against
the actions (seconds from the click on play):

| Time | Event | RSS, MiB |
|---|---|---|
| before | the page loaded | 458 |
| 6 s | 720p playing | 613 |
| 16 s | 360p chosen and playing; 2160p chosen at 16.7 s | 654 |
| 18.1 s | the 2160p segments are loaded, the video is still 360p | 809 |
| 20.1 s | the video is 3840 x 2160 | 1063 |
| 20.4 s | peak | 1097 |
| 20 to 32 s | 2160p playing | 1060 to 1080 |
| 32 s | Auto: 720p again; the 2160p pipeline closes | 765 |
| 36 s | | 730 |

Shares of the +639 MiB at the peak: +196 while the page plays at 720p and
360p (page growth, the first pipelines); +155 while the 2160p segments
arrive (page side: the response body, the `ArrayBuffer` copy of `response`,
the `appendBuffer` snapshot and the frames' own `Arc`s, until the next
collection: ADR 0048 "the cost table"); +254 when the 2160p pipeline opens,
and +34 above that for a moment. The 295 MiB that go at the switch back are
the pipeline: a queue of 2 frames and the 3 extra pixmaps (ADR 0047 section
6) are 5 x 33.2 MB = 166 MB, and the decoder's frame threads probably hold
the rest. Measured: the RSS before and after the switch, and the sums by
kind below. Not measured: the size of FFmpeg's own frames (the "130 MB" of
the notes is an estimate from the frame size and the thread count). The 116
MiB that stay are the 2160p data in the source buffers and the page's heap.

By kind of mapping at the sampled maximum, from the `.cats` files of the
runs (KiB there, MiB here). The sampler sorts the mappings by address
alignment, not by owner, so the names are the likely owners. The kinds,
fixed: glibc arenas are the mappings that start at a 64 MiB boundary
(`arena64-full`, which also end at one, plus `arena64-start`; FFmpeg's
frames and its thread arenas); jemalloc is `anon-2M` (anonymous mappings
that start at a 2 MiB boundary) plus `anon-other` (the other anonymous
mappings of 8 KiB and more); file is the mapped files; the rest is
`anon-small` (under 8 KiB), `heap-brk` and the stacks. The sample of a
run is the RSS at its own maximum, so it differs from the harness's
`VmHWM`.

| Run | RSS | glibc arenas | jemalloc | file | rest |
|---|---|---|---|---|---|
| `mem-hero-decay0` (jemalloc decay 0) | 972.8 | 288.9 | 605.1 | 43.3 | 36.3 |
| `fix-hero-1` (after the fixes) | 1081.9 | 516.9 | 469.3 | 44.0 | 54.8 |
| `fix-hero-2` (after the fixes) | 1069.1 | 329.9 | 657.7 | 43.8 | 42.3 |
| `fix-hero-3` (after the fixes) | 1018.6 | 319.9 | 607.5 | 43.9 | 47.3 |
| `fix-hero-d1000` (decay 1000 ms) | 1075.9 | 84.2 | 897.1 | 43.3 | 50.3 |
| `mem-4k` (plain 4K file) | 498.1 | 194.4 | 258.8 | 37.7 | 7.3 |
| `fix-4k` (plain 4K file) | 502.5 | 208.4 | 252.0 | 38.6 | 3.5 |

The split between the two allocators moves by 200 MiB from run to run at
the same total (glibc arenas 320 to 517, jemalloc 469 to 658 in the three
default runs): which one holds the freed memory when the pipeline opens
varies. The plain 4K file (`4k:playing:full:20`) peaks at 515 MiB (85
idle). jemalloc's decay
(`_RJEM_MALLOC_CONF=dirty_decay_ms:0,muzzy_decay_ms:0`) took the peak to
991 MiB (548 above the page) and the settled value after the switch to 632
to 648 (726 to 730), with 42 frames dropped instead of 33 to 35 (one run:
the purge of each reduction level may cost page faults); with
`dirty_decay_ms:1000,muzzy_decay_ms:0` the peak stayed at 1083 MiB (629.8
above). The peak is bounded: by the queue and the budgets of ADR 0047 (2
GiB of frames in all), by the eight decode threads, and by the 36 s of the
stream in the source buffers; it does not grow with the time played (flat
from 20 to 32 s). One of the runs after the fixes made its first quality
choice at 15.8 s instead of 3.8 s (the tool's retry), so 2160p came at 32 s
and the peak was 575 MiB above the page: the peak depends on how much freed
memory the allocators hold when the pipeline opens, and varies by 60 MiB
between runs.

### The init script's rectangle poll

`hero:session:full`, 20 s phases, three runs of each, alternating
(`--poll page`: the 250 ms timer of `tools/player/gui-marks.js`; `--poll
tool`: the timer stops after `canplay` and the tool calls
`window.__swbPoll()` through the automation server only while it waits for
a control). CPU % of the process:

| Phase | Page poll | Tool poll | Difference |
|---|---|---|---|
| loaded (before play) | 2.1, 2.15, 2.1 | 1.4, 1.55, 1.35 | 0.7 |
| playing | 107.4, 108.1, 107.85 | 107.2, 107.9, 108.3 | 0 |
| paused | 1.05, 1.2, 1.2 | 0.5, 0.6, 0.6 | 0.6 |
| ended | 1.1, 1.25, 1.2 | 0.55, 0.55, 0.6 | 0.6 |

The poll costs 0.55 to 0.7 points of a core while the page is idle and
nothing while the hero plays (its forced layout runs the work that the next
frame would do). That is under the limit of 1 point, so the budgets stay as
they are; `--poll tool` is in the tool for a run that wants the page
without it (the paused page presents 0.3 frames a second instead of 4.3).
It is for silent runs only: a sound run (`--audio pw-private`) has no
automation server, and the tool rejects the combination.

### Fixes made

Two changes in the paint crate, both local, each with a test; the other
causes above are too large for this step (see "Proposals for later").

1. **A video frame is drawn with the `Source` blend** (`Rasterizer::image`,
   for `rounds_size`, which only video frames have): the frame is opaque
   (the pipeline converts to RGBA with alpha 255), so `Source` gives the
   pixels of `SourceOver` (within 1 level per channel at the anti-aliased
   edge of a fractional rectangle; equal for whole-pixel rectangles) and
   skips the read of the destination. It applies only to frames that no
   clip cuts: with a clip mask (an open `PushClip` that cuts the frame, for
   example a video half scrolled out of an `overflow: hidden` box) `Source`
   would write transparent pixels where the mask coverage is below 1, so
   the draw keeps `SourceOver` there. Tests:
   `a_video_frame_draws_the_same_pixels_as_an_opaque_image` (equal bytes,
   scaled down, up and 1:1, over a colored background and in a clip),
   `a_video_frame_under_a_cutting_clip_keeps_the_page_around_it` (a cutting
   `PushClip`, scales 1, 1.5 and 2) and
   `a_video_frame_at_a_fractional_rectangle_is_within_one_level`. Plain
   1080p page, three runs: CPU 46.05, 45.9, 48.7 % to 42.35, 43.75, 43.55
   %; main thread 29.5, 29.7, 30.7 % to 26.5, 27.1, 26.7 % (the raster 9.0
   ms a frame to about 8); these runs are from before the mask fallback.
2. **The halving of a 2160p frame takes half the time** (`reduce::halve_both`:
   the four channels of a pixel in one `u32`, whole rows; the same bytes as
   the loop before, test `halving_both_axes_equals_the_pixel_loop`). A frame
   drawn at a scale under 0.5 (3840 x 2160 into 1280 x 720) is drawn from a
   halved copy that paint makes on the page thread: 12 ms before, 6 ms now
   (the halving alone). Plain 4K file, CPU 114.4 % (one run before the
   fixes) to 96.6, 95.5, 107.7 % (three runs after), main thread 52.3 % to
   32.5, 32.1, 38.0 %: these numbers include both fixes (the halving and
   the Source blend), the baseline is a single run, and the third run after
   is noisy (video thread 13 %). The peak RSS does not change (514.7 to
   519.7, 513.6, 516.1 MiB). In the hero the full raster of a present at
   2160p goes from 27.7 ms (median, 70 presents) to 17.7 and 19.9 ms (two
   runs), and at 720p from 15.7 to 14.2 and 15.1 ms (the Source blend).

The hero's budgets (`--suite hero --runs 3 --check` after the fixes, 7a's
worst of three in brackets): `session` playing CPU 108.7, 107.5, 107.9 %
in the first set and 107.7 to 107.95 % in the repeat (107.85); `quality`
CPU 125.57, 124.33, 126.31 % (125.73), settled memory above the page
272.2, 275.1, 259.8 MiB (270.8), peak 630.6, 637.3, 639.1 MiB (643.2),
dropped frames 29, 34, 31 (30). The numbers did not move beyond the noise,
so `HERO_LIMITS` stay as step 7a set them (`worst` fields and limits
unchanged), and every known miss stays: the dropped frames fall where the
menu opens and closes and at the switches (14 to 18 s, 25 to 28 s), not at
2160p itself, and the page's pump (script, style, layout: 10 ms a present)
and its overlays are untouched. The first set of three `session` runs had
one outlier (a paused seek to `seeked` in 79 ms, limit 55; the other two 35
and 30), and a repeat of the case passed all 12 budgets (35 ms at most).
The check output is in `out/m15-f7c/hero-check.out` and
`hero-check-session2.out`. The sound suite (`hero-audio`) was not rerun as
a check: the fixes cannot make the page draw later. Three runs of
`hero:sync:full` with sound on the private daemon (no problems, no gap
longer than in 7a) gave `media - video` maxima of 79.1, 72.0, 79.7 ms over
the stream (limit 100), 84.7, 84.0, 86.3 ms after the seeks (105) and
127.5, 121.6, 94.6 ms after the quality choices (150), and the diagnostic
excess over a period plus the draw time of 58.9, 53.2, 28.1 ms after the
choices, where the limit is 55 (7a's worst of three: 43.6). So the limits
of 7a stay, and one run is over the diagnostic limit of the switches; the
cause is not known (the load of the machine, or the spread of these
numbers, which 7a measured with three runs only).

### Proposals for later

Each is a backlog line (cause, numbers, the fix, its size); none is
started.

1. **Style and layout on every page frame** (24 % of the hero's thread,
   5.6 ms a present). The slider's `style` and `aria-valuenow` writes make
   a full restyle (4.0 ms) and a layout (1.6 ms) at each of the 43 frames,
   because the targeted restyle gives up with `FullReason::Containers` when
   a restyled element read a query container. Fix: let the targeted pass
   restyle such an element when the container log holds the current sizes:
   evaluate its conditions against the logged sizes, add its new reads to
   the log and the set of readers (ADR 0041 section 4 item 5, ADR 0038
   section 6). The oracle tests compare the log entry by entry and need
   "the same results, no fewer reads". Size: medium (style crate, ADR 0041
   update). Saving: about 4 to 5 ms a present, 20 points of the thread.
2. **The video draw on the page thread** (8 ms a frame at 1080p into 1280 x
   720 after fix 1; 6 ms more for a 2160p frame after fix 2). Fix: scale on
   the video thread to the device size of the box (swscale), only for an
   axis-aligned box without a mask, so that paint copies 1:1; headless and
   screenshots keep the native frame. Size: large (media API for a target
   size per element, engine sync with the layout, a paint path for an
   exact-size frame, the pixel tests against Chromium). Saving: about 7 ms
   a video frame.
3. **The overlay raster** (the 19 presents a second without a new frame
   redraw the 1280 x 187 px of the control bar in 7.8 ms, because the video
   under it is drawn again; a new frame rasterizes everything: 8
   rectangles, more than half of the viewport). Fix: draw the video in a
   layer of its own under the page's overlay, so that a page-only present
   redraws the overlay and a new frame redraws the video and blends the
   overlay. Size: large (paint: layers across a video item; damage).
   Saving: about 6 ms on those presents.
4. **React in the engine** (2.8 ms of microtasks in each animation frame
   task, 13 % of the thread; the callback is 0.2 ms): the store update and
   the render of the slider and the time display. Fix: engine speed (a
   profile of the render, then the hot natives). Size: open.
5. **The raster on its own thread**: it is half of the hero's thread.
6. **The 2160p peak memory** (634 to 646 MiB above the page, limit 600).
   The parts are above; each fix is small to medium: four decode threads
   above 1080p (about 50 MB; needs a throughput check at 24 fps); the bytes
   of an XHR body moved into the `ArrayBuffer` with a collection after a
   large charge (128 MB, ADR 0048 notes); a way to set glibc's arena
   options for FFmpeg's threads (the arenas hold 289 to 517 MiB at the
   sampled maximum; no safe way is in the code today). jemalloc's decay at
   0 takes 106 MiB off the peak and costs frames in one run; at 1000 ms it
   does nothing.
7. **Page thread collections** of 20 to 24 ms (two in 12 s while the hero
   plays, with 76 and 106 MiB live).

## Page load budgets

The budget of a page with JavaScript on is the rule of ADR 0028 section
16: with a replayed fixture (release build, test fonts, 1280 x 800,
virtual time), the `load` event comes within three times Chromium's
jitless `TaskDuration` plus the JavaScript-off pipeline time of the page.
Senko.net and Hacker News stay within 50 ms of their JavaScript-off
times. The numbers, with the load time at the exit of the milestone that
set the budget:

| Page | Budget | Basis | At the exit |
|------|--------|-------|-------------|
| Wikipedia (Web browser) | 0.7 s | 3 x 217 ms + 37 ms (M8) | 0.285 s |
| Craigslist posting | 3.65 s | legacy path: 3 x 1.217 s + 2 ms (M8; the modern path takes 149 ms in Chromium) | 3.32 s (M8) |
| Ars Technica | 1.74 s | M9 step 1 | not recorded here |
| BBC | 4.60 s, to the hydrated page | 3 x 1.523 s + 25 ms (M9) | `load` 0.37 s, hydrated 3.2 s |
| GitHub (senko/swb) | 1.514 s, to the final DOM | M10; the first value, 1.56 s, was measured under load | `load` 0.60 s, final DOM 1.20 s |
| OpenStreetMap (Zagreb) | 0.40 s | 3 x 0.129 s + 12 ms (M12) | 0.20 s |

No test enforces these numbers: the exit tests of M8 to M12 report the
`load` times, and `swbtools perf` and the sections below record them.

## Baseline

2026-10-09, M5 (commit 1cbcadb). Release build, Linux, Intel Core i5-13500,
20 runs, median times in ms.

| Fixture | Elements | parse | stylesheets | style | layout | display list | raster | Total |
|---|---|---|---|---|---|---|---|---|
| ars-technica | 1943 | 3.15 | 4.13 | 20.70 | 6.81 | 0.47 | 5.06 | 40.33 |
| bbc | 2745 | 4.05 | 2.30 | 4.65 | 10.39 | 0.70 | 3.35 | 25.45 |
| hacker-news | 818 | 0.65 | 0.46 | 1.46 | 1.82 | 0.14 | 0.67 | 5.20 |
| senko-net | 65 | 0.06 | 0.24 | 0.08 | 0.38 | 0.03 | 0.56 | 1.34 |
| wikipedia-web-browser | 4052 | 5.26 | 5.54 | 10.00 | 12.99 | 1.17 | 2.23 | 37.19 |

Observations:

- The whole pipeline, HTML parsing included, takes at most 30 ms
  (Wikipedia), without any incremental work.
- On Wikipedia, stylesheet parsing (6.8 ms) runs only when the stylesheets
  or the media query results change. Since M8 feature 3b, a sheet is
  parsed once (`SheetSlot::parsed`): a resize or a DOM change that marks
  the stylist dirty builds only the rule index again.
- A hover change on a page with `:hover` rules costs style plus layout
  (about 16 ms on Wikipedia), see ADR 0009. Scrolling does not restyle for
  `:hover`; the next mouse movement does.
- Raster time depends on the window size and on how much of the page has
  text; glyph masks are cached.

M8 feature 3b (the split of `Page` into the page and `DocumentState`, the
journal drain, the parsed-stylesheet cache), 2026-10-23: four interleaved
runs of the base (77f26a3) and the new binary, 60 runs each, mean of the
medians in ms. All stages within ±3 % except `stylesheets`, which is 10 to
11 % faster on the large pages: the parsed sheets are no longer freed
inside the timed stage. (The `parse` stage of senko-net, 0.06 ms, is
bimodal for both binaries: 0.06 or 0.09 ms in single runs.)

| Fixture | parse | stylesheets | style | layout | display list | raster | Total |
|---|---|---|---|---|---|---|---|
| ars-technica | 3.10 → 3.12 | 3.94 → 3.54 | 19.66 → 19.68 | 6.45 → 6.49 | 0.43 → 0.44 | 4.77 → 4.82 | 38.34 → 38.09 |
| bbc | 4.02 → 3.99 | 2.19 → 1.95 | 4.46 → 4.43 | 9.91 → 9.84 | 0.66 → 0.65 | 3.17 → 3.17 | 24.41 → 24.02 |
| craigslist-posting | 0.27 → 0.28 | 0.27 → 0.27 | 0.17 → 0.17 | 0.24 → 0.24 | 0.03 → 0.03 | 0.96 → 0.95 | 1.94 → 1.94 |
| hacker-news | 0.66 → 0.65 | 0.43 → 0.42 | 1.40 → 1.39 | 1.73 → 1.75 | 0.13 → 0.13 | 0.66 → 0.65 | 5.02 → 4.98 |
| senko-net | 0.06 → 0.07 | 0.22 → 0.22 | 0.07 → 0.07 | 0.37 → 0.36 | 0.02 → 0.02 | 0.54 → 0.52 | 1.29 → 1.26 |
| wikipedia-web-browser | 5.17 → 5.11 | 5.27 → 4.67 | 9.49 → 9.43 | 12.06 → 11.98 | 0.94 → 0.92 | 2.02 → 2.03 | 34.95 → 34.14 |

M8 feature 4c2 (the script runtime of a document, JavaScript off),
2026-10-23: three interleaved runs of the base (f66e69e) and the new
binary, 40 runs each, mean of the medians in ms. Every stage and total
within ±2 % (one 5 % on a 0.07 ms stage); with JavaScript off no runtime
is created.

| Fixture | Total |
|---|---|
| ars-technica | 38.65 → 38.69 |
| bbc | 24.27 → 24.21 |
| craigslist-posting | 1.92 → 1.92 |
| hacker-news | 5.00 → 4.98 |
| senko-net | 1.28 → 1.26 |
| wikipedia-web-browser | 34.84 → 34.86 |

M8 feature 7b1 (geometry and scrolling from scripts, JavaScript off),
2026-10-28: three interleaved runs of the base (605938f) and the new
binary, 40 runs each, mean of the medians in ms. Within noise (the
`parse` stage of senko-net is bimodal, 0.06 or 0.09 ms).

| Fixture | parse | stylesheets | style | layout | display list | raster | Total |
|---|---|---|---|---|---|---|---|
| ars-technica | 3.24 → 3.27 | 3.86 → 3.86 | 21.05 → 20.95 | 7.24 → 7.30 | 0.52 → 0.53 | 5.13 → 5.09 | 41.03 → 40.98 |
| bbc | 4.13 → 4.20 | 2.10 → 2.10 | 4.97 → 4.74 | 11.04 → 11.11 | 0.78 → 0.76 | 3.45 → 3.44 | 26.46 → 26.36 |
| craigslist-posting | 0.28 → 0.30 | 0.30 → 0.29 | 0.18 → 0.18 | 0.26 → 0.26 | 0.03 → 0.03 | 1.00 → 0.99 | 2.05 → 2.04 |
| hacker-news | 0.66 → 0.70 | 0.51 → 0.49 | 1.51 → 1.46 | 1.90 → 1.93 | 0.16 → 0.16 | 0.85 → 0.83 | 5.58 → 5.58 |
| senko-net | 0.06 → 0.09 | 0.24 → 0.25 | 0.08 → 0.08 | 0.39 → 0.39 | 0.02 → 0.02 | 0.55 → 0.54 | 1.34 → 1.37 |
| wikipedia-web-browser | 5.48 → 5.53 | 5.15 → 5.08 | 10.36 → 10.15 | 13.64 → 13.54 | 1.13 → 1.10 | 2.30 → 2.23 | 38.07 → 37.63 |

### The loads of the JavaScript targets

`swb --headless --replay fixtures/js/NAME --test-fonts --size 1280x800
--virtual-time --js --bench 3 URL` gives the flushes of the load (with
the benchmark's own first render); the load time is the wall time of the
process with `--dump-boxes`, best of 5. M8 feature 7b1, 2026-10-28
(release build, Intel Core i5-13500):

| Fixture | style runs (ms) | layout runs (ms) | forced style / layout | load, JS on | load, JS off |
|---|---|---|---|---|---|
| hacker-news | 1 (1.7) | 2 (4.3) | 0 / 0 | 21 ms | 18 ms |
| wikipedia-web-browser | 1 (10.8) | 2 (30.8) | 0 / 0 | 97 ms | 86 ms |
| craigslist-posting | 1 (0.5) | 1 (1.5) | 0 / 0 | 19 ms | 14 ms |

No load forces a style or layout run: the scripts of these pages read
no geometry during the load (Wikipedia stops at its known script error;
the geometry reads of Craigslist's Leaflet run in handlers). The base
binary (605938f) loads in 21, 96 and 20 ms.

The exit of feature 7 (after 7b2: `innerText`, `matchMedia`, the
rendering update with `requestAnimationFrame`, the SVG geometry methods),
2026-10-29, same machine and commands:

| Fixture | style runs (ms) | layout runs (ms) | forced style / layout | element style runs | load, JS on | load, JS off |
|---|---|---|---|---|---|---|
| hacker-news | 1 (1.8) | 2 (6.5) | 0 / 0 | 0 | 24 ms | 19 ms |
| wikipedia-web-browser | 1 (11.2) | 2 (31.2) | 0 / 0 | 0 | 90 ms | 83 ms |
| craigslist-posting | 1 (0.5) | 1 (1.4) | 0 / 0 | 0 | 19 ms | 13 ms |

The base binary (b5da2c3, 7b1) loads in 23, 97 and 19 ms with JavaScript
on. The loads still force no style or layout run: Craigslist's scripts
read `matchMedia` (no flush) and Leaflet now takes its SVG path
(`createSVGRect`), whose geometry reads run in handlers; animation frames
do not lay out (style and layout stay lazy). With JavaScript on and
`compare --js`, the scores are those of 7b1: hacker-news geometry 1.0000,
pixels 0.9986; wikipedia-web-browser 0.1810, 0.9735 (its script error
`Cannot read properties of undefined (reading 'match')` stays);
craigslist-posting 0.1895, 0.7332 (its scripts read `location`, which
comes with 8a).

### BBC with hydration (M9 feature 8)

The budget of the BBC page is 4.60 s (3 × Chromium's jitless task time of
1.523 s, plus the JS-off pipeline of 25 ms; ADR 0028 section 16). Since M9
feature 6 the page hydrates (Next.js, styled-components, 813 `insertRule`
calls) and since feature 7 its cookie banner runs. Release build, Intel
Core i5-13500, load average 1.6, `swb --headless --js --replay
fixtures/js/bbc --test-fonts --size 1280x800 --now 1792694203000
--virtual-time --settle-ms S`, wall time with the process start, median of
7 (minimum and maximum in brackets):

| Point | Time | Of the budget |
|---|---|---|
| `load` event (S = 0) | 0.340 s (0.337 to 0.347) | 7 % |
| Hydrated page, 1.5 s of page time after `load` (S = 1500) | 2.785 s (2.757 to 2.804) | 61 % |
| The same, binary of abf312b (before feature 8) | 0.348 s, 2.805 s | |

Which point counts: Chromium's replay hydrates before `load` (the measures
`Next.js-before-hydration` 0 to 285 ms and `Next.js-hydration` 285 to
364 ms, the `load` event at 725 and 845 ms in two runs; the Register button
exists at `load`). swb fires `load` first (the Register button does not
exist yet) and hydrates in the first 100 ms of page time after it, then the
page is idle (S = 500: 2.8 to 2.9 s, S = 12,000: 2.8 s, three runs each,
measured while the hostile set ran). The later point, the hydrated page,
is the one that is compared with the budget: 2.785 s, 61 % of 4.60 s.
Feature 8 does not change the engine's speed (the base binary needs 0.348 s
and 2.805 s).

Flushes of the load (`--bench 3 --js`, which adds one render of its own):
style 7 runs (31.9 ms), layout 9 runs (77.2 ms), of which forced by
scripts: style 6 (27.5 ms) and layout 6 (51.4 ms); 800 sheet changes (the
`insertRule` calls that the page makes) cost 4 builds of the stylist
(3.0 ms): the style system restyles once for each flush, not once for each
inserted rule. Style and layout together are about 105 ms, 4 % of the
2.785 s.

Where the time goes. The callgrind profile of the S = 1500 run (6.69 G
instructions; made with `--now` set to 2025-10-22, a year before the
capture, so the page saw other cookies and compiled 84 scripts where the
run at the capture time compiles 88) gives the shares of the instructions;
the table puts the time next to them (the
logs `swb_js=debug` and `swb_engine=debug` have the time of each script
compile, of each image decode and of each style and layout run):

| Work | Instructions | Time |
|---|---|---|
| `Runtime::compile`, 88 scripts, 4.85 M units | 34 % (2.29 G) | 0.244 s (9 %) |
| WebP and other image decoding, 21 images, 0.40 MB, on the page thread | 16 % | 0.070 s (2.5 %) |
| Style and layout, 7 and 9 runs | 7 % | about 0.105 s (4 %) |
| Script execution and the rest (DOM, collector, process start, fixture reads) | 43 % | about 2.37 s (85 %, by difference) |

The compile code runs at about 9 G instructions per second (a tight loop
with few cache misses); the rest of the process at about 1.7 G
instructions per second. So the share of instructions over-states the
time of the compile (34 % against 9 %), and the time is in the execution of
the page's scripts and the work they cause, not in the front end.

Why the compile time differs from the 176 ms of the survey. The M7
measurement (`swb-js bench-compile out/bbc-js`, best of three passes) had
60 scripts and 3.5 MB; the page of the fixture compiles 88 scripts (8 of
them inline scripts of the document) with 4.85 M code units: 80 scripts
with 8 bits per unit (3.20 M units, 145 ms) and 8 with 16-bit text (1.66 M
units, 98 ms; `tinypass.min.js` 495,000 units 31 ms,
`echo-2.6.0-avi.min.js` 407,000 units 24 ms, the BBC's own `_next` chunk
301,000 units 19 ms). The same 88 scripts in `swb-js bench-compile` need
212 ms (best of three passes), the browser 244 ms (one pass, cold). Both
are 44 to 50 ns for each unit, the rate of the survey (176 ms for 3.5 MB:
50 ns). No script is compiled twice (88 different texts). The 16-bit path
costs 30 % more for each unit (parse and compile 59 ns against 45 ns, the
parse 24 ns against 20 ns); the 16-bit scripts are 34 % of the units and
40 % of the compile time. The difference to the survey is the size of the
set (4.85 against 3.5 MB), and the 34 % of the callgrind profile is a share
of instructions, not of time.

Shares for the backlog (the things that this feature does not build): an
incremental restyle and incremental layout after inserted rules would save
at most the 105 ms of style and layout (4 %); lazy compilation of
functions (M7 13f) at most the 244 ms of the compile (9 %), less the
compile of the functions that run; image decoding in a thread at most 70
ms (2.5 %). None of the three is needed for the budget (2.785 s of 4.60
s). The part that dominates, the 2.4 s of script execution, is the
interpreter's speed on the Next.js and styled-components code (about 1.7 G
instructions per second); the next step for the time is there.

## A page zoom step (M24, 2026-12-24)

Works item 7 of M24: the time from a zoom key to the first frame at the
new zoom. A timing run with the owner's agreement (load 1 to 3 on 20
cores; data and script in `out/m24/timing/`, local). Chromium: the
`timing-*` window cases of `tools/probes/zoom-chromium.json` (the
`eval` before `ctrl+equal` to `resize` and to the first and second
`requestAnimationFrame`; three runs). swb: release build of d0728222 with
M24 step 4a, headless with the fixture, JavaScript on, 1280 x 800;
`input.browserKey` with Control and `=` (or `-`) and then
`page.screenshot`, 10 rounds; the stage times from
`RUST_LOG=swb_engine=debug`.

| Fixture | Chromium resize / raf1 / raf2 (ms, median of 3) | swb key + screenshot, in / out (ms, median of 10) | swb screenshot without a change (ms) | swb style / layout / display list per step (ms) |
|---|---|---|---|---|
| wikipedia-web-browser | 4.3 / 4.4 / 26.7 | 42.8 / 47.1 | 31.0 | 5.9 / 6.3 / 0.9 |
| youtube-watch | 49.3 / 49.9 / 67.9 | 28.7 / 28.3 | 7.6 | 2.2 / 0.6 / 0.03 |
| github-swb | 34.1 / 34.1 / 38.3 | 98.1 / 97.4 | 23.1 | 48.2 / 10.5 / 0.6 |

The first frame at the new zoom is between `raf1` and `raf2` in
Chromium. swb's screenshot includes the PNG encoding, so its times are an
upper bound of the headless render. On GitHub the step runs the full
style and layout twice (24 + 5 ms each): the page's own handlers change
something after the zoom that restyles the whole document (roadmap
backlog, "Style and restyle"). The budget: 100 ms in the GUI (step 6).

## Interaction in the GUI (M11 diagnosis)

2026-11-15, after M10 (37acef8). The owner reported that GitHub and Ars
Technica react slowly in the GUI: a scroll right after the load lags 4 to
5 s, hover menus open after seconds, clicks take seconds, and the CPU is at
100 % meanwhile; with JavaScript off it is less, but still there. The page
loads themselves are within their budgets. This section is the diagnosis
that planned M11 (roadmap, M11). Release build, Intel Core i5-13500.

Method. Headless runs through the automation server (time and CPU of each
input, the stage logs); the GUI on a private X server (Xvfb) with real X
input events (XTest), timed from the input to the first changed pixels;
a stack sampler on the page thread (`eu-stack`, as `perf` is not
available); two sessions of the owner on GNOME Wayland, recorded with
`WAYLAND_DEBUG=1` (pointer events with the compositor's time stamps, the
commits of the window surface, the window size), the pipeline log and the
CPU of each thread. The scripts of this diagnosis were working files; the
tools of M11 feature 1 replace them.

The owner's sessions (window 1280 x 935, not maximized; display 60 Hz):

| | GitHub, JS on, 52 s | Ars Technica, JS on, 29 s |
|---|---|---|
| CPU of the main thread | 32.1 s | 28.0 s (96 to 100 % in every second) |
| Input | 1,102 pointer moves (up to 108 in one second), 89 wheel notches, 7 presses | 779 moves, 155 notches, 5 presses; an article opened at 7.8 s |
| Frames (commits of the window surface) | 153; 0 or 1 per second while the pointer moves | 1,244, up to 95 per second |
| Style runs | 275, each 15 to 40 ms (7.8 s) | 402 (4.7 s) |
| Pointer move to the next frame | median 1.4 s, p90 3.1 s, max 4.7 s | median 56 ms, p90 589 ms |
| Wheel notch to the next frame | 10 to 20 ms without a backlog, up to 1.9 s behind one | median 22 ms, p90 323 ms |
| Press to the next frame | 160 to 180 ms without a backlog, 1.3 to 2.4 s behind one | median 44 ms |

Causes, by their effect:

1. A hover change restyles the whole document. `DocumentState::update_states`
   restyles every element when any selector of the page depends on the
   changed state (`Stylist::state_dependencies`), then
   `StyleMap::same_styles` compares every element's old and new style, and
   if one differs the whole document is laid out again and the whole
   window drawn. One hover change (headless replay, median and p90):

   | Page | JS on | JS off | Style run | Layout |
   |---|---|---|---|---|
   | GitHub | 88 / 130 ms | 75 / 113 ms | 22 to 26 ms | 3 ms (in 60 % of the changes) |
   | Ars Technica | 37 / 38 ms | 28 / 32 ms | 14 to 16 ms | 0.5 to 2.4 ms |
   | Wikipedia | | 27 / 39 ms | 8 ms | 3.7 ms |
   | BBC | | 5 / 11 ms | | |
   | Hacker News | | 1.7 / 3.5 ms | | |

   A move that keeps the hovered element costs 0.04 to 0.2 ms. On GitHub,
   71 % of a hover change is the comparison: every element has about 2,131
   custom properties (`getComputedStyle(document.body)`), and the equality
   of `CustomProperties` looks up every key of one map in the other
   (SipHash). Old and new maps never share an `Arc`, and the type is not
   `Eq`, so `Arc`'s pointer check does not apply. 1,747 elements x 2,131
   properties are about 3.7 M lookups per hover change. On Ars Technica (220
   custom properties per element) the comparison is 25 % and the styles of
   `::before` and `::after` are 36 %: every element gets a full cascade for
   them (rules such as `*, ::before, ::after` match all), although almost
   none has `content` and makes a box.
2. The GUI handles every pointer move at once (`handle_cursor_moved` calls
   `Page::mouse_move`); only the wheel is coalesced per batch of events.
   Wayland delivers up to 108 moves in one batch; each move that changes
   the hovered element costs one hover change (about 125 ms on GitHub in
   the owner's session), and the frame comes after the whole batch. Wheel
   notches and presses wait behind the moves. With the pointer at rest, a
   wheel notch reaches the screen in 10 to 20 ms.
3. The GUI redraws after every turn of the event loop that ran a task
   (`Pump::changed`), also when the task changed nothing. Ars Technica's
   pages run an obfuscated `setTimeout(fn, 10)` loop (about 100 ticks per
   second, no DOM change): the GUI draws up to 95 frames per second and the
   main thread stays at 96 to 100 % without input. GitHub has 2 timers in 5
   s.
4. Every frame is drawn in full. `compose_frame` allocates two pixmaps of
   the window size, rasterizes the whole viewport, copies the page into the
   frame with `Pixmap::draw_pixmap` (tiny-skia's blending pipeline for a
   plain copy), rasterizes the toolbar, and converts each pixel into the
   window buffer. The overhead without the page raster: 5.5 ms at 1280 x
   900, 17.8 ms at 2560 x 1440, 35.7 ms at 5120 x 1440. The page raster
   (`--bench`): GitHub 10.7 / 20.6 / 22.5 ms, Ars Technica 7.0 / 18.5 /
   20.8 ms, Wikipedia 1.9 / 3.1 / 3.9 ms at 1280 x 800, 2560 x 1340 and
   5120 x 1340. In a replay of the owner's input on the Ars Technica
   article, 89 % of the main thread was `redraw` (44 % the copy and other
   blending, 36 % the page raster), 7 % restyles, 4 % script tasks.
5. Every style flush is a full restyle, also after a script's DOM change:
   the click on GitHub's Code button costs 250 ms (two full restyles, one
   forced by `getBoundingClientRect` in a microtask, and the comparison);
   the scripts' own time is small.
6. Small items: the GUI calls `set_title` after every turn of the event
   loop that changed something (`sync_address`; on Wayland the
   window decorations are then drawn again, 5 new buffers: 6,525 commits in
   the Ars Technica session) and `set_cursor` for every move (2,145
   cursor-shape requests in the GitHub session).

Not causes: hit testing, the moves that keep the hovered element, the wheel
alone (19 ms of CPU per notch at 1280 x 900, 37 ms at 5120 x 1400), the
pages' own handlers of pointer events (10 to 13 ms of a hover change on
GitHub and Ars Technica), the window size (the owner's window was at swb's
default size).

Open: after a click at 21.4 s, the owner's Ars Technica session had about
40 pairs of a style run (9 ms) and a layout (15 ms) without input; a replay
of the same input on the same article did not reproduce them.

## Interaction baseline (M11 feature 1)

2026-11-15, base 37acef8 with the tools of M11 feature 1 (after the fixes
of its review), release build, Intel Core i5-13500. The tools: the
interaction stages of `--bench` and `swbtools perf` (above, "Interaction
stages"), the frame log of the GUI, `swbtools gui-latency`
(docs/testing.md). These are the numbers that M11 must improve (targets:
roadmap, M11 "Exit"). Load average (1 minute) 1.3 before and 0.8 after the
runs; one run each.

### `--bench`: hover and scroll, headless

`swbtools perf --all --runs 10` (JavaScript off; hover: 5 rounds of the 8
x 6 grid) and `swbtools perf --js github-swb ars-technica
wikipedia-web-browser hacker-news bbc --runs 10` (JavaScript on, the
fixtures of `fixtures/js/`). Times in ms; a step is one move or wheel step
with its render when it needs one; "changed" is a step that ran a style
pass.

JavaScript off (`fixtures/pages`), viewport 1280 x 800:

| Fixture | Hover steps | changed | change median ms | change p90 ms | all median ms | all p90 ms | style runs/change | layout runs/change | Scroll steps | median ms | p90 ms | style runs | layout runs |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| ars-technica | 240 | 85 | 38.36 | 40.66 | 0.04 | 39.74 | 1.0 | 0.8 | 40 | 18.30 | 22.66 | 0 | 0 |
| bbc | 240 | 65 | 19.33 | 20.55 | 0.04 | 19.64 | 1.0 | 0.8 | 40 | 3.84 | 5.55 | 0 | 0 |
| craigslist-posting | 240 | 0 | 0.00 | 0.00 | 0.00 | 0.00 | - | - | 4 | 1.01 | 1.14 | 0 | 0 |
| github-swb | 240 | 120 | 92.52 | 129.30 | 75.69 | 125.86 | 1.0 | 0.6 | 40 | 5.66 | 15.09 | 0 | 0 |
| hacker-news | 240 | 136 | 2.32 | 4.20 | 2.18 | 4.09 | 1.0 | 0.4 | 10 | 0.68 | 0.83 | 0 | 0 |
| senko-net | 240 | 85 | 0.64 | 1.00 | 0.00 | 0.65 | 1.0 | 0.1 | 2 | 0.64 | 0.64 | 0 | 0 |
| wikipedia-web-browser | 240 | 120 | 29.14 | 29.97 | 25.90 | 29.67 | 1.0 | 0.3 | 40 | 1.34 | 1.86 | 0 | 0 |

JavaScript on (`fixtures/js`, `--js --virtual-time`, the fixture's clock):

| Fixture | Hover steps | changed | change median ms | change p90 ms | all median ms | all p90 ms | style runs/change | layout runs/change | Scroll steps | median ms | p90 ms | style runs | layout runs |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| github-swb | 240 | 135 | 96.15 | 134.88 | 82.28 | 134.29 | 1.0 | 0.6 | 40 | 5.11 | 12.80 | 0 | 0 |
| ars-technica | 240 | 91 | 48.20 | 49.04 | 0.11 | 48.53 | 1.0 | 0.0 | 40 | 22.88 | 25.71 | 0 | 0 |
| wikipedia-web-browser | 240 | 135 | 27.85 | 37.28 | 25.79 | 28.71 | 1.0 | 0.4 | 40 | 1.71 | 2.00 | 0 | 0 |
| hacker-news | 240 | 121 | 2.32 | 4.18 | 2.16 | 4.10 | 1.0 | 0.4 | 10 | 0.74 | 0.86 | 0 | 0 |
| bbc | 240 | 1 | 20.19 | 20.19 | 0.08 | 14.01 | 1.0 | 0.0 | 40 | 14.88 | 16.74 | 0 | 0 |

Every changing step runs one full style pass and, in 0 to 80 % of the
cases, a layout. A step that changes nothing needs no render, so the
"all" columns are low where few steps change the state. A scroll step
runs no style and no layout. The bench's hover time includes the render
(raster 7 to 11 ms on Ars Technica and GitHub), which the diagnosis's
style and layout numbers do not; that and the different points (a grid
over the whole viewport) explain why the headless numbers are 10 to 20 %
above the diagnosis (GitHub JS off 92.5 against 75 ms, Ars Technica JS
off 38.4 against 28 ms, Wikipedia 29.1 against 27 ms). The Ars Technica
JS-on fixture has 2,698 elements against 1,943 with JavaScript off. On BBC
with JavaScript on, only 1 of 240 grid steps changed the hover state (65
with JavaScript off); the cause is not examined (backlog).

### A scroll moves the pixels (M28 step 2)

ADR 0075. After a scroll of the viewport by whole device px, the frame
moves the kept pixels and rasterizes only the damage of the scroll.
Release build, `swb --bench 3 --js` with the fixture's clock,
`--size 1280x800`, the `scroll` stage (one wheel step with its render, up
to 40 steps down and back up), medians of three runs; before: `8460f381`
(each step a full raster). `scroll_full` is the same steps with a full
raster each in the same build; both scroll stages start with empty raster
caches.

| Fixture, scale | Median before | Median after | p90 before | p90 after | `scroll_full` |
|---|---|---|---|---|---|
| wikipedia-web-browser, 1 | 1.96 | 1.91 | 2.18 | 2.10 | 1.97 |
| wikipedia-web-browser, 2 | 4.36 | 4.12 | 5.05 | 4.53 | 4.19 |
| github-swb, 1 | 5.73 | 3.53 | 11.38 | 6.86 | 3.63 |
| github-swb, 2 | 16.34 | 9.04 | 38.98 | 19.29 | 12.15 |
| bbc, 1 | 9.10 | 9.25 | 15.86 | 10.66 | 9.09 |
| bbc, 2 | 29.03 | 27.70 | 30.66 | 29.11 | 27.91 |

Times in ms. The two builds ran in turns, one run each, three times
(`out/m28/step2-scrollbench.py`), at a load average of 2.5 to 6. Full
rasters of this step are faster than before also without the move (the
region raster changes and the bands of rounded borders apply to them
too). On GitHub a step rasterizes 17 % of the viewport (median of 0.70
Mpx of 4.1 Mpx at scale 2) and every step moves its pixels; at the top of
the page a region frame costs about a full raster (the coverage of two
clip paths that the viewport cuts and the ring of a large rounded border
do not depend on the region), and the first step takes 0.5 ms longer
than a full raster. On Wikipedia a step rasterizes 30 %, and the copy of
the move (about 2 ms at scale 2) costs about what the raster saves; on BBC
a fixed layer covers the viewport and every step is a full raster. The
fork's numbers (Apple silicon, scale 2): Wikipedia 5.1 to 3.2 ms, GitHub
21.8 to 7.4 ms, BBC 1.8 ms both.

### Paint-only frames (M13 feature 4a)

ADR 0044 section 17. A restyle that changes paint properties only keeps the
layout; the fragments get the new styles and the display list is built
again. Release build, `swb --bench 3` (JavaScript off, animations off,
`--replay` of the page fixtures at 1280 x 800), one run each; before is the
commit of feature 3c. The hover stage, the steps that changed the state; each
cell is before / after:

| Fixture | Steps | Changed | Change median ms | Change p90 ms | Layout runs per change | Layout ms per change | Paint-only changes |
|---|---|---|---|---|---|---|---|
| videojs | 144 | 30 | 30.15 / 30.48 | 32.51 / 31.23 | 0.40 / 0.00 | 0.63 / 0.00 | 0 / 12 |
| hacker-news | 144 | 82 | 0.71 / 0.70 | 2.62 / 0.92 | 0.37 / 0.00 | 0.56 / 0.00 | 0 / 30 |
| wikipedia-web-browser | 144 | 72 | 2.31 / 2.28 | 15.80 / 3.85 | 0.33 / 0.00 | 3.72 / 0.00 | 0 / 24 |
| github-swb | 144 | 72 | 18.05 / 12.75 | 18.87 / 13.42 | 0.58 / 0.00 | 2.89 / 0.00 | 0 / 42 |

The hover time includes the render. On videojs it stays at 30 ms because the
raster of the hero takes 30 ms (feature 4b). With JavaScript on (videojs
JS fixture, `--js`): layout runs per change 1.4 to 0.13 (39 of 45 changing
steps paint-only), median 31.7 to 30.1 ms, p90 51.7 to 50.7 ms.

Animation frames (videojs JS fixture, `--js`, real time, animations on, 25
frames): layout 1.39 ms to 0 (24 of 25 frames paint-only, the refresh of the
fragments 0.05 ms a frame); style 0.65 ms, display list 0.33 ms, raster
36 ms; frame median 38.9 to 37.4 ms. The JS-off page runs no animation in
the bench.

`gui-latency videojs --js --trace videojs-page --window 1280x840`: pointer
move to frame median 50 to 49 ms and p90 70 to 68 ms, frames per second 19.5
to 19.7, CPU during the trace 40.5 % to 40.2 %, layout runs in the trace 430
(650 ms) to 233 (348 ms).

Hostile cases, before / after:

| Case | Time | Peak memory |
|---|---|---|
| `paint-only-color-animation-10000-elements` (150 frames) | 14.6 s / 11.7 s | 187 / 167 MiB |
| `paint-only-inherited-color-100000-text-fragments` (8 frames) | 3.11 s / 1.61 s | 425 / 418 MiB |
| `paint-only-transform-in-1000-scroll-containers` (150 frames) | 0.10 s / 0.05 s | 79 / 79 MiB |
| `paint-only-opacity-toggle-10000-elements` (100 toggles) | 5.7 s / 5.3 s | 153 / 152 MiB |

The refresh of 10,000 changed styles takes 0.9 ms; the classification of
10,000 changed styles about 6 ms; both run only on frames that restyle. In the
first case a frame costs 95 ms before (style 69, layout 26) and 76 ms after
(style 75 with the classification, refresh 0.9): the cascade of the animated
elements dominates. The load stages of `perf videojs` and `perf hacker-news`
(5 runs) are the same within noise.

### Frame budgets (M13 feature 4c)

ADR 0044 section 19: a raster cache (the coverage of clips, the layers of
composited groups), composited groups for running `transform` and `opacity`
animations, pointwise operations that skip known pixels, and a window
buffer that gets only the rows that changed. Release build, own Xvfb;
before is the commit of feature 4b. Against the budgets of the diagnosis
(`videojs-diagnosis.md` section 5):

| Budget | Before | After | Target |
|---|---|---|---|
| Frame time p90 (render + compose), `videojs-page` | 10.1 ms | 8.6 / 8.7 ms | 16 |
| Frame time max after the first paint | 42.5 ms | 27.2 / 27.3 ms | 33 |
| Pointer move to frame p90 | 60 ms | 28 / 12 ms | 50 |
| videojs at the marquee and the bars, 10 s idle | 30.0 % CPU | 12.3 % | 15 |
| Spinner page / marquee page idle | 0.7 % / 4.7 % | 0.0 % / 1.3 % | 5 / 15 |
| Frames per second at the marquee | 58.9 | 61.1 | 60 |

(`gui-latency videojs --js --trace videojs-page --window 1280x840`, two runs
after; `scroll12-idle10`: 12 wheel notches, then 10 s at rest; `idle-10s` on
a page with only the spinner or only the marquee.) The reveal frames cost
8 to 9 ms (37 to 42 ms before); the longest frames now are the end of the
reveal (the static render of the hero, 24 to 27 ms) and wheel steps at the
hero (23 to 28 ms). At the marquee a region frame costs 1.6 ms (4.0 ms
before) and the composition 0.04 ms (0.41 ms).

`--bench 3` (animations on; hover change median / p90, animation frame
median, in ms; before / after):

| Fixture | Hover change median | Hover change p90 | Animation frame median | Raster cache peak |
|---|---|---|---|---|
| videojs (`--js`, real time) | 0.72 / 0.75 | 20.5 / 29.1 | 37.8 / 8.8 | 8.2 MB |
| videojs | 0.15 / 0.15 | 14.2 / 3.2 | – | 5.5 MB |
| github-swb | 11.6 / 5.1 | 17.6 / 16.5 | 13.5 / 9.4 | 5.3 MB |
| wikipedia-web-browser | 0.37 / 0.37 | 2.5 / 2.1 | – | 0.05 MB |
| hacker-news | 0.04 / 0.05 | 0.35 / 0.28 | – | 0 |

The hover p90 of videojs with JavaScript is higher: hovers over the player
during the reveal change the content of its composited layer, which is drawn
again whole. `perf videojs` and `perf hacker-news` (5 runs): the load stages
are the same, except the raster stage of videojs, 30.1 to 23.3 ms (the bench
rasterizes the same viewport again and finds the clips' coverage; the
product of a clip skips its inside).

### CSS transitions (M13 feature 5)

ADR 0044 section 20. Release build; before is the commit of feature 4c
(7e42ff1). `perf videojs hacker-news --runs 5` (animations off, as the
comparisons): the load stages are the same within noise (videojs style
12.70 / 12.87 ms, total 51.2 / 48.0 ms; Hacker News total 5.71 / 4.99 ms).
`--bench 3` with animations on (load style stage ms; hover change median /
p90 ms; before / after):

| Fixture | Style | Hover change median | Hover change p90 | Paint-only changes |
|---|---|---|---|---|
| videojs (`--js`) | 14.7 / 14.2 | 0.85 / 1.24 | 25.0 / 26.0 | 19 / 23 |
| videojs | 15.2 / 12.8 | 0.18 / 0.15 | 3.5 / 3.1 | 13 / 14 |
| github-swb | 28.1 / 29.3 | 6.88 / 6.89 | 18.9 / 19.0 | 62 / 56 |
| wikipedia-web-browser | 11.3 / 11.0 | 0.39 / 0.41 | 3.4 / 2.8 | 24 / 24 |
| hacker-news | 1.54 / 1.68 | 0.04 / 0.05 | 0.27 / 0.29 | 15 / 15 |

The hovers of videojs with JavaScript now start transitions (the search
button, the player's controls); their frames take the paint-only path.
GUI (`gui-latency videojs --js --trace videojs-page --window 1280x840`, own
Xvfb, before / after): pointer move to frame median 2 / 2 ms, p90 28 / 20
ms; frame time (render + compose from the frame log, all frames of the
trace) median 2.5 / 2.5 ms, p90 10.1 / 10.3 ms, max 57.2 / 57.0 ms (the
frames of the load, the same before); 24.9 / 27.6 frames per second during
the trace; CPU 18.0 / 18.9 % during the trace, 0.7 / 0.7 % idle after it.

Fix round (ADR 0044 section 20, "Fix round of feature 5"; before is the
feature's first binary). Pages that declare transitions, 20,005 elements,
`--bench 3`, load style / restyle median with unchanged styles in ms
(`--animations off` / on before / on after):

| Page | Load style | Restyle median |
|---|---|---|
| `*{transition:all .2s}` | 11.8 / 40.9 / 11.7 | 11.4 / 262.9 / 15.5 |
| four properties on a class | 11.7 / 41.3 / 11.6 | 11.6 / 59.8 / 16.0 |

A `transition` list of 10,000 custom properties on 3,000 elements and one
class change: 2,095 ms / 79 ms, peak 3.8 GB / 83 MiB. 100,000 inherited
`color` transitions (hostile case): 1,100 / 574 MiB. `perf videojs
hacker-news --runs 5`, `--bench 3` on the fixtures and the GUI numbers of
`videojs-page` are equal within noise (frame render max after the first
paint 26.6 / 27.2 ms, budget 33; 60 frames per second while transitions
run).

Second fix round (ADR 0044 section 20, "Second fix round of feature 5";
before is the first fix round's binary). The animation ticks of 20,000
elements under a body whose `color` animates, a script reading a style in
each `requestAnimationFrame`, frames in 3 s headless (181 is the frame
rate):

| Page | Frames before / after | ms per frame |
|---|---|---|
| no `transition` | 181 / 181 | 17 / 17 |
| `.a{transition:opacity .2s}` | 34 / 181 | 93 / 17 |
| `*{transition:color .2s}` | 32 / 35 | 98 / 92 |

A list that cannot name an inherited value keeps the style sharing and
needs no kept style; a list that can (`color`, `all`) computes each
child's after-change style from its parent's kept style. `perf videojs
hacker-news --runs 5` (videojs style 11.75 / 11.83 ms, total 42.5 / 43.3
ms; Hacker News total 4.95 / 4.95 ms), `--bench 3` on the fixtures and the
pages of the first review, and the GUI numbers of `videojs-page` (frame
render p90 8.3 / 8.3 ms, max after the first paint 26.7 / 27.4 ms, move to
frame p90 24 / 23 ms, 60 frames per second while transitions run, CPU 15.2
/ 15.0 % in the trace, 0.0 % idle) are equal within noise.

### GUI: input latency on Xvfb, 1280 x 900

`swbtools gui-latency NAME --js --trace TRACE` (fixtures of `fixtures/js`;
JavaScript off: `--fixtures js` without `--js`). The input times are the
medians, 90th percentiles and maxima in ms. "To frame" is the time to the
first frame presented at or after the start of the event's batch (winit
draws the frame of a turn after its input, inside the batch); it counts
only the events that a frame follows within 2 s of their batch ("no
frame" are the others). A move or wheel step that changes nothing draws
nothing, so its "to frame" is the time to the next frame that any other
input caused; "to batch end" has no such effect. On X11 a wheel notch
makes 2 window events (the press and the release of the button), so the
GUI scrolls twice per notch; the tool accounts for that when it maps
events to batches.

| Run | Input | Events | to batch end (ms) | to frame (ms) | no frame |
|---|---|---|---|---|---|
| GitHub, github-owner, JS on | move | 1065 | 2405 / 4059 / 4575 | 2451 / 4048 / 4575 | 12 |
| GitHub, github-owner, JS on | press | 6 | 704 / 3004 / 3004 | 703 / 3000 / 3000 | 0 |
| GitHub, github-owner, JS on | release | 6 | 640 / 2916 / 2916 | 639 / 2912 / 2912 | 0 |
| GitHub, github-owner, JS on | wheel | 89 | 7 / 496 / 2440 | 30 / 1591 / 2439 | 7 |
| GitHub, github-owner, JS off | move | 1065 | 1285 / 3458 / 4219 | 1378 / 3464 / 4219 | 10 |
| GitHub, github-owner, JS off | press | 6 | 311 / 2402 / 2402 | 311 / 2402 / 2402 | 0 |
| GitHub, github-owner, JS off | release | 6 | 247 / 2314 / 2314 | 247 / 2314 / 2314 | 0 |
| GitHub, github-owner, JS off | wheel | 89 | 0 / 215 / 1319 | 26 / 629 / 1463 | 7 |
| Ars Technica, ars-owner, JS on | move | 234 | 121 / 483 / 667 | 118 / 475 / 659 | 0 |
| Ars Technica, ars-owner, JS on | press | 1 | 177 / 177 / 177 | 177 / 177 / 177 | 0 |
| Ars Technica, ars-owner, JS on | release | 1 | 81 / 81 / 81 | 81 / 81 / 81 | 0 |
| Ars Technica, ars-owner, JS on | wheel | 27 | 66 / 154 / 186 | 57 / 153 / 185 | 0 |
| Ars Technica, ars-owner, JS off | move | 234 | 0 / 140 / 356 | 123 / 517 / 589 | 148 |
| Ars Technica, ars-owner, JS off | press | 1 | 61 / 61 / 61 | 61 / 61 / 61 | 0 |
| Ars Technica, ars-owner, JS off | release | 1 | 67 / 67 / 67 | 63 / 63 / 63 | 0 |
| Ars Technica, ars-owner, JS off | wheel | 27 | 0 / 4 / 9 | 30 / 33 / 37 | 13 |
| Wikipedia, pointer-sweep, JS on | move | 375 | 16 / 87 / 237 | 48 / 164 / 372 | 2 |
| Hacker News, pointer-sweep, JS on | move | 375 | 0 / 10 / 15 | 43 / 618 / 914 | 0 |

| Run | Frames/s | CPU trace | CPU idle | Style runs (ms) | Layout runs (ms) | Drain (s) |
|---|---|---|---|---|---|---|
| GitHub, github-owner, JS on | 1.9 | 55.8 % | 1.0 % | 249 (6907) | 89 (496) | 0.2 |
| GitHub, github-owner, JS off | 1.38 | 45.0 % | 0.0 % | 219 (5109) | 62 (310) | 0.05 |
| Ars Technica, ars-owner, JS on | 26.75 | 97.5 % | 97.3 % | 50 (1319) | 10 (72) | 0.1 |
| Ars Technica, ars-owner, JS off | 2.99 | 16.0 % | 0.0 % | 22 (448) | 8 (46) | 0.05 |
| Ars Technica, idle-10s, JS on | 48.9 | 95.1 % | 94.0 % | 1 (26) | 1 (7) | 0.0 |
| Ars Technica, idle-10s, JS off | 0.0 | 0.0 % | 0.0 % | 0 (0) | 0 (0) | 0.0 |
| Wikipedia, pointer-sweep, JS on | 20.0 | 67.0 % | 0.0 % | 54 (525) | 20 (213) | 0.0 |
| Hacker News, pointer-sweep, JS on | 21.33 | 23.0 % | 0.0 % | 65 (96) | 12 (20) | 0.05 |

"CPU trace" is the CPU of the swb process (all threads) during the trace
as a share of one core, "CPU idle" the same during 3 s after the input
drained. "Style runs" and "Layout runs" are those logged during the trace.
Moves that the tool sends to the place where the pointer is, and so give no
X event, are skipped (8 in the GitHub trace); the counts of the frame log
matched the injected events in every run. The frame times of the first
run of the tool (before the review): render 1.5 to 20 ms, composition 6.6
ms, `present` under 0.1 ms on Xvfb (the real compositor's cost is not in
it).

Agreement with the diagnosis (owner's sessions on Wayland):

- GitHub hover change: 92.5 ms (JS off) and 96.2 ms (JS on) in the bench,
  with the render; the diagnosis: 75 and 88 ms without it. Agrees.
- GitHub owner trace, pointer move to frame: median 2.5 s, p90 4.0 s, max
  4.6 s (diagnosis: 1.4 s, 3.1 s, 4.7 s; the same order, in seconds; the
  replay is another run on another display server). 249 style runs of 28
  ms on average (diagnosis: 275 of 15 to 40 ms). Wheel to frame p90 1.6 s
  (diagnosis: up to 1.9 s behind a backlog); press 0.7 s median
  (diagnosis: 1.3 to 2.4 s behind a backlog). Agrees.
- Ars Technica, 10 s without input: 94 to 95 % of one core with
  JavaScript on, 48.9 frames per second (the diagnosis: 96 to 100 %, 1,244
  frames in 29 s, 43 per second on average, up to 95 in one second); 0 %
  and 0 frames with JavaScript off. Agrees.
- Ars Technica owner trace: move to frame p90 0.48 s (diagnosis 0.59 s),
  median 0.12 s (0.056 s); wheel median 0.06 s (0.022 s). The p90 agrees;
  the medians are 2 to 3 times the diagnosis's. Not examined (X11 and
  Wayland deliver input differently; the replay starts the trace in a
  fixed state, and the page's 10 ms timer competes for the main thread).

## The YouTube watch page in the GUI (M20 step 7)

Fixture `fixtures/js/youtube-watch` (replay, no network), window 1280 x 840
(toolbar and a viewport of 1280 x 800, the size of the capture), release
build, Xvfb. Load average 1 to 4 (other sessions); each number is the range of
three runs. `swbtools gui-latency youtube-watch --js --trace youtube-session
--window 1280x840 --settle 20` (trace: docs/testing.md); Chromium: `swbtools
replay youtube-watch --animations on --pause-ms 0 --steps
tools/probes/youtube-gui.json --init-script tools/probes/youtube-gui-init.js
--record 'window.__ytGuiTake()'` (the same sequence with real input through
Playwright, a viewport of 1280 x 800, `wheel` steps of 96 px like the notch on
Xvfb) and `swbtools animation-cpu youtube-watch --js` (headless; its frames
are not a window's, and the numbers are `requestAnimationFrame` intervals, not
presented frames). Chromium did not vary between its three runs (intervals,
long tasks, CPU within 0.3 points).

**The window size matters.** The page puts its viewport size in the body of
the `next` request (the comments). At a viewport of 860 px the fixture has no
entry for it, the comments never load, and their "loading" spinner (17
infinite CSS animations, 600 px below the fold) runs for ever: 58 frames a
second of no damage, 21 elements restyled and a display list per frame, 25 %
of a core at rest (Chromium at rest: 1.1 %). The trace uses 800 px. That is a
fixture artefact, but the cost of a hidden animation is real (backlog below).

**States in the window** (screenshots of the private Xvfb at 11 times of the
trace): the consent dialog closes at the click on "Reject all"; the wheel
scrolls to the comments (20 threads, loaded at the load) and back; the click on
"...more" opens the description and the click on "Show less" (reached with 19
notches) closes it and scrolls the page to 495 px, as in Chromium; the hover
on a related thumbnail shows the moving preview and the link in the status
bubble. Nothing that works headless failed in the window. The cursor is not in
the captures (not checked).

**Numbers.** First frame of the whole page 0.14 to 0.16 s after the start of
the process, load (`page.waitForLoad`) 1.4 to 1.6 s. Session of 25.06 s:

| | swb at 5654d8c9 | swb with the container fix | Chromium |
|---|---|---|---|
| move, to frame, median / p90 / max (ms) | 618 to 733 / 887 to 1241 / 987 to 1374 | 195 to 273 / 596 to 610 / 668 to 701 | |
| click on a button (3), to frame (ms) | 455 to 2416 (median), max 2495 | 1606 to 1645 | `click` to next frame callback 3.5 to 16 |
| wheel, to frame, median / p90 / max (ms) | 37 to 130 / 715 to 817 / 892 to 946 | 28 to 34 / 441 to 472 / 592 to 605 | wheel to next frame callback 19 to 29 (max 37) |
| frames per second in the trace | 3.35 to 4.23 | 4.43 to 4.71 | 60 (every interval 16.7 ms) |
| frame interval, median / p90 / max (ms) | 94 to 99 / 900 to 918 / 3516 to 3614 | 67 to 70 / 591 to 602 / 3507 to 3638 | 16.7 / 16.8 / 16.8 |
| render per frame, median / max (ms) | 7 to 8 / 84 to 97 | 7 to 8 / 63 to 88 | |
| style runs, number (total ms) | 326 to 352 (3416 to 4385) | 380 to 390 (4804 to 4865) | |
| layout runs, number (total ms) | 205 to 207 (2066 to 2142) | 224 to 225 (2219 to 2249) | |
| CPU during the trace, one core | 51.6 to 57.5 % | 46.2 to 47.4 % | |
| CPU at rest, top of the page | 2.8 to 6.6 % (3 runs) | same | 1.1 % |
| CPU at rest, scrolled to the comments | 4.4 % | | 1.3 % (scroll 1,344 px) |
| process RSS after the trace (peak) | 838 to 852 (851 to 858) MiB | 852 to 856 (857 to 861) MiB | |
| tasks of 30 ms or more in the session | 24 (6 of 845 to 875 ms, one of 1,154 ms; one run) | | none; 9 of 51 to 358 ms at the load |

The script heap is not exposed in the window; the step 6b numbers hold (399 to
406 MiB after the load, peaks 437 to 439 MiB). Chromium's page heap is 43 MB
(`performance.memory`, rounded). In the session, the stages in the frame
intervals: the work is in the page's tasks and in the style and layout runs that
they force, not in the render (7 ms) or in the composition and `present` (under
1 ms).

**Where the time goes** (`task-time=debug`, one run of the session before the
fix, 9.9 s of tasks in 25 s):

- the events `mouseenter` and `mouseleave`: 5.2 s in 6 tasks of 845 to 875 ms.
  Each task has about 20 rounds of a style run (31 ms, a full restyle) and a
  layout run (10 ms) inside one dispatch;
- `click`: 1.4 s in three tasks, one of 1,154 ms;
- animation frame callbacks: 1.2 s in 22 callbacks; the largest (155 to
  170 ms) are microtasks;
- `mousemove`, `mouseover`, `mousedown` and `pointermove`: 1.1 s; timers:
  0.5 s; intersection observers: 0.4 s.

24 tasks last 30 ms or more. Garbage collections: 18 in 25 s, each 85 to
117 ms (350 MB live).

The slow tasks are the page's scripts that change the DOM and read the layout
in a loop, so each round forces a style and a layout run. In Chromium each
round costs about nothing.

**Fixed.** `FullReason::Containers` made 256 of the page's restyles after DOM
changes full restyles (31 ms each): the walk reached an `a` that had read a
container (the thumbnail links of the related list). A restyled element that
reads containers now stays in the targeted pass when the map's container log
holds its reads (ADR 0041, amendment of M20 step 7; about 80 changed lines in
`crates/style` and tests). After it: no full restyle in the session; moves to
frame 3 times shorter at the median; the clicks' median 1.6 s (it was 0.5 to
2.4 s); wheel p90 35 to 45 % lower; CPU during the trace 5 to 10 points lower.
The style total did not fall: the targeted restyles that replaced the full ones
are large (next item).

**Fixed in step 7b: attribute keys** (ADR 0042, amendment of M20 step 7b).
A temporary log of the index entries of the large plans confirmed cause 1
below: one rule, `:has(> [role=dialog]:not([aria-hidden=true]) .X)
[dialog]:not(:has(.X))`, was in 268 of the 270 plans of 300 or more restyled
elements, with 99.3 % of the elements that the restyles after DOM changes
restyled. Compounds of attribute selectors only now have the key of their
first attribute, so the relative selector's compound needs an element with
`role` in the inserted or removed subtree, and the roots restyle only the
elements with `dialog`. Three runs each, before (afa268c8) and after
alternating, load average 0.5 to 4:

| | before (afa268c8) | after step 7b |
|---|---|---|
| targeted restyles in the trace, after DOM changes / after state changes | 238 to 243 / 140 to 150 | 285 to 294 / 177 to 192 |
| elements restyled by them | 544,352 to 544,598 | 9,518 to 9,646 |
| style runs, number (total ms) | 378 to 393 (4,822 to 4,853) | 462 to 485 (407 to 420) |
| layout runs, number (total ms) | 220 to 228 (2,182 to 2,284) | 257 to 263 (2,500 to 2,531) |
| frames per second in the trace | 4.35 to 4.55 | 6.58 to 6.66 |
| frame interval, median / p90 (ms) | 63 to 66 / 585 to 596 | 45 to 46 / 216 to 225 |
| move, to frame, median / p90 / max (ms) | 184 to 336 / 372 to 956 / 684 to 1,039 | 73 to 179 / 194 to 278 / 228 to 345 |
| press (3 clicks), to frame, median / max (ms) | 1,605 to 1,736 / same | 74 to 654 / 359 to 693 |
| wheel, to frame, median / p90 / max (ms) | 30 to 31 / 480 to 482 / 600 to 603 | 20 to 32 / 131 to 175 / 200 to 236 |
| CPU during the trace, one core | 46.0 to 48.2 % | 34.1 to 34.6 % |
| CPU at rest (10 s after the trace) | 5.9 to 6.0 % | 5.9 to 7.1 % |

The page now runs more style and layout runs in the same session (more
frames), and layout is most of the work (2.5 s). The index build of the
stylist: GitHub 8.1 to 8.6 ms before, 8.4 to 8.9 ms after (27,929 to 28,145
rules); YouTube 9.6 to 9.7 ms before, 9.9 to 10.0 ms after (32,163 rules).
GitHub in the GUI (`gui-latency github-swb --js --trace github-clicks`, two
runs each): style 243 to 246 ms to 157 to 158 ms in the same 234 to 237 style
runs, 2,575 to 2,580 elements restyled to 1,251 to 1,255, release to frame
median 69 to 70 ms to 64 to 67 ms. The JS-off snapshots are identical, and
`compare --js` of the 16 JS fixtures gives the same scores (Ars Technica's
pixels 0.9980 or 0.9990 and `senko-rts` vary between runs of both builds).
The review's fix of the removed keys (a change or a move after a removal)
keeps these numbers: one run of the committed build, load 1 to 2.5, gave
9,772 elements restyled, style 481 runs in 413 ms, 6.3 frames a second, CPU
34.7 % during the trace.

**Fixed in step 7c: the loading spinner below the fold** (ADR 0044 section
22). The spinner (17 animations on 13 owners: a rotating container, four
absolute layers, eight absolute circles in clipping halves) counted as
visible, because the rule gave no clip to an absolute owner and no bound to a
`transform` animation without a clipping ancestor. The clip search now
follows the containing blocks, and an animation of rotations only has the
bound of the disc around its transform origin. `gui-latency youtube-watch
--js --window 1280x900 --trace idle-10s --settle 20` (the fixture has no
entry for the comments at this window size, so the spinner stays at y 1253;
load average 2 to 4), two runs each:

| | before (cd811f26) | after step 7c |
|---|---|---|
| frames per second | 59.1, 59.1 | 1.8, 1.7 |
| CPU during the trace / at rest, one core | 25.4 and 29.6 % / 28.0 and 28.7 % | 3.7 and 3.9 % / 6.7 and 7.3 % |
| style runs in the trace (ms) | 591 (240), 590 (261) | 19 (11), 18 (11) |
| damage per frame | 0 | 0 |

Chromium at rest on the page (`animation-cpu youtube-watch --js`, which takes
no window size: its default viewport): 1.8 % of a core in total. The
`youtube-session` trace (window 1280 x 840, two runs each) is unchanged
within the noise (6.03 and 6.07 frames a second before, 6.26 and 5.95 after;
CPU 36.2 and 37.0 % before, 35.3 and 36.4 % after; the input latencies equal
within the spread of the runs), and the videojs page (`videojs-page`) gives 25.5
and 26.0 frames a second and 15.6 and 15.4 %. What remains at rest (6.7 to 7.3
%, 1.7 frames a second) is not diagnosed: the event times of the invisible
animations (the ends of their iterations, which an invisible animation keeps,
ADR 0044 section 8) and the page's own tasks are the candidates. The review's
fix (nested rotating owners fold their discs, not their boxes now) keeps
these numbers: one run of the committed build, load 1.3 to 2.7, gave 1.7
frames a second, CPU 3.6 % during the trace and 6.7 % at rest. Its
`compare --js super-on-and-off-road` pixels were 0.9857, 0.9866 and 0.9869
in three runs (0.9861 and 0.9843 in the implementer's runs before and
after): the game's pixels vary between runs.

**Larger causes, not started** (the notes of the step have the evidence):

1. *Fixed in step 7b (above).* *One rule makes every DOM insertion restyle the page.* Each insertion or
   removal of a node restyles on average 2,250 elements (about 240 restyles after DOM
   changes, 544,000 elements in all, 4.8 s of style; the plan of a span insertion
   restyles 3,400). The plan has about 22 roots (the ancestors
   of the change), each with the key set "any element": the index has entries
   whose subject has no key (`Key::Any`: a compound of attribute selectors or
   `:not()`) and an anchor of a `:has()` with no key, which every child-list change
   can flip. Two entries (a descendant reach and a self reach, anchor kind "has,
   ancestors", empty anchor keys) give the roots. The rules in the page's style
   sheet that fit (not confirmed entry by entry): `:has(>[role=dialog]:not([aria-hidden=true])
   .X) [dialog]:not(:has(.X))` and `.Y :has(>.yt-icon-shape)`. A key for the
   attribute names of the subject (`Key::Attribute`, matched with `data.attr`) in
   `swb-css` (`reach.rs`) and in `KeySet` would restyle only the elements that have
   the attribute. Gain: style 4.8 s to about 1 s in the session, and the large
   restyles' layout runs; size 150 to 250 lines in two crates with tests.
2. *Layout is not incremental.* 224 layout runs of 10 ms each (8,800 elements)
   after changes of one span. Gain: about 2 s in the session; size: large.
3. *The interpreter and the collector.* Rounds of 100 to 170 ms in animation
   frame callbacks and handlers, 18 collections of 85 to 117 ms. The idle CPU (3
   to 6 % against 1.1 %) is three animation frame callbacks of about 120 ms in 11 s.
4. *Scrolling draws the whole page.* In `wheel-burst` on the page, 11 of 15
   frames are full rasters (render median 29 ms, 1,024,000 pixels), 6 frames a
   second; Chromium scrolls tiles on the compositor. A scrolled page could blit
   the old pixels and draw the exposed strip.
5. *Fixed in step 7c (above).* *A hidden infinite animation costs a core quarter* (see the window size
   above): frames without damage still restyle the animated elements and build the
   display list. Size small to medium (skip the frame when the animated elements
   are outside the viewport and nothing else changed).

## Frame scheduling in the GUI (M11 feature 2)

ADR 0040 sections 1 to 4: coalesced pointer moves, a frame only when
`Page::frame_outdated()` or the toolbar says so, `pre_present_notify`, the
window title and cursor only on change. Release build, Xvfb, 1280 x 900,
`swbtools gui-latency`; before = commit 0d74692, after = this change. Times
in ms (median / p90 / max); "to frame" counts only moves that change pixels
in the sense that the next frame after the batch is what it measures (a move
that changes nothing waits for the next frame that other input causes, so its
number is high by definition; the "no frame" column counts those).

| Run | Input | Before: to batch end | Before: to frame | After: to batch end | After: to frame |
|---|---|---|---|---|---|
| GitHub, JS on, `github-owner` | move (1065) | 3130 / 6554 / 7426 | 3133 / 6557 / 7421 | 165 / 256 / 640 | 147 / 587 / 1091 |
| | press (6) | 1901 / 6186 / 6186 | 1900 / 6181 / 6181 | 409 / 512 / 512 | 438 / 951 / 951 |
| | wheel (89) | 13 / 1089 / 3033 | 58 / 1740 / 3032 | 2 / 106 / 286 | 26 / 256 / 569 |
| GitHub, JS off, `github-owner` | move | 1528 / 3830 / 4593 | 1616 / 3832 / 4593 | 134 / 221 / 287 | 144 / 447 / 2000 |
| | press (6) | 486 / 2776 / 2776 | 486 / 2776 / 2776 | 242 / 261 / 261 | 248 / 937 / 937 |
| | wheel | 5 / 405 / 1504 | 36 / 944 / 1648 | 0 / 114 / 273 | 27 / 256 / 542 |

| Run | Frames/s before | CPU before | Frames/s after | CPU after |
|---|---|---|---|---|
| GitHub, JS on, `github-owner` | 1.65 | 61.4 % | 2.08 | 26.3 % |
| GitHub, JS off, `github-owner` | 1.24 | 49.3 % | 2.0 | 23.3 % |
| Ars Technica, JS on, `ars-owner` | 24.4 | 97.4 % | 2.99 | 33.2 % |
| Ars Technica, JS on, `idle-10s` | 43.3 | 93.4 % | 0.1 | 3.3 % |

Ars Technica without input: 0.1 frames per second (one frame at the first
paint) and 2.3 to 3.3 % of one core, which is the page's 10 ms timer running
its script (the CPU after the trace is 92 % before). On GitHub the hover
change itself still costs about 90 ms (features 4 and 5); the move is now
applied once per batch instead of once per event, so the batch end is 130 to
170 ms after the input instead of seconds.

After the review: the frame that winit delivers inside a batch (after the
batch's window events, before `about_to_wait`) now applies the pending move
and wheel first. Before, that frame showed the state before the batch's
last move, and a second frame followed in the next turn; `gui-latency`
counts the first frame at or after the start of a move's batch, so it
counted the stale frame and gave numbers lower than what the screen
showed. Two A/B runs each of the GitHub trace with JavaScript on (same
commit, the redraw change alone): move to frame median / p90 121 to 129 /
490 to 497 ms without it (the stale frame) against 237 to 247 / 709 ms with
it (the frame that shows the move); to batch end, CPU (25 %) and style runs
(117 to 119) the same; 2.2 against 1.85 frames per second (no second
frame). The "with" numbers are the true latency; they are the baseline for
features 3 to 5:

| Run (after the review) | Input | to batch end | to frame | no frame |
|---|---|---|---|---|
| GitHub, JS on, `github-owner` | move (1065) | 138 / 218 / 313 | 247 / 709 / 1999 | 70 |
| | press (6) | 317 / 449 / 449 | 389 / 1019 / 1019 | 0 |
| | wheel (89) | 2 / 100 / 254 | 21 / 229 / 651 | 7 |

## Frame composition in the GUI (M11 feature 3)

ADR 0040 section 5: the pixmaps stay between frames, the page is drawn into
a kept pixmap and not copied with `draw_pixmap`, the toolbar and the status
bubble are drawn only when they changed, and one pass converts the layers
into the softbuffer buffer. Release build, Xvfb, `swbtools gui-latency`,
github-swb (`github-owner` with JS on, `pointer-sweep` with JS off); before =
commit ab059e1, after = this change. Compose time of the frame log (toolbar,
bubble, conversion; the page raster is in "render"), median / p90 in ms:

| Run | Window | Compose before | Compose after | Render before | Render after |
|---|---|---|---|---|---|
| `github-owner`, JS on | 1280 x 900 | 6.8 / 7.4 | 0.5 / 0.6 | 11.5 | 10.6 |
| | 5120 x 1400 | 42.6 / 45.0 | 3.4 / 4.0 | 16.8 | 14.2 |
| `pointer-sweep`, JS off | 1280 x 900 | 6.8 / 8.6 | 0.5 / 0.7 | 18.7 | 12.5 |
| | 5120 x 1400 | 43.2 / 43.2 | 3.2 / 3.9 | 25.2 | 30.3 |

What remains of the compose time is the conversion (0.5 ms and 3.3 ms in
the bench of the diagnosis), which writes every pixel because softbuffer's
buffer can be a new one each frame. Input latency does not change in these
traces (move to frame, median: 244 ms before, 247 after, 1280 x 900,
`github-owner`): a frame costs the page's render, and the hover restyle
dominates (features 4 and 5). Frames that need no page raster (the toolbar,
the status bubble) now cost the conversion plus the small raster.

## Cheaper style comparison and pseudo-elements (M11 feature 4)

ADR 0007, "Update (2026-11-15, cheaper comparison and pseudo-elements)":
custom-property maps that compare by pointer and are reused across
restyles, no copy of the parent's map without a change, and no cascade for
`::before` and `::after` that no matched rule gives a `content`. Release
build, Intel Core i5-13500, `swbtools perf --runs 10`, before = 48a3e4a,
after = this change; "change median" is a hover change with its render (ms).

| Fixture | JS | Before | After | `style` stage before | after |
|---|---|---|---|---|---|
| github-swb | off | 91.8 | 40.5 | 24.5 | 22.8 |
| | on | 95.8 | 43.4 | 28.0 | 26.0 |
| ars-technica | off | 37.7 | 22.0 | 20.8 | 7.5 |
| | on | 47.4 | 20.0 | 25.7 | 8.7 |
| wikipedia-web-browser | off | 29.1 | 13.1 | 9.6 | 9.6 |
| | on | 27.6 | 13.4 | 9.4 | 9.4 |
| bbc, hacker-news, senko-net | off | unchanged | | | |

The other columns (parse, stylesheets, layout, display list, raster, scroll)
did not change beyond noise. The step that took most: GitHub 92 to 44.7 ms
with the maps alone (pointer equality, pool); Ars Technica 37.7 to 27.1 ms
with the `content` flag, and to 21.9 ms when an element that re-declares
what it inherits stopped copying the parent's map (the `*, ::before,
::after { --tw-...: ... }` rule of Tailwind-style sheets).

What is left of a hover change (instruction counts of `valgrind
--tool=callgrind swb --headless --replay ... --bench 3`, scaled to the
median):

| | GitHub (40.5 ms) | Ars Technica (22.0 ms) |
|---|---|---|
| Style run (`compute_styles_reusing`) | about 23.5 ms, of which selector matching 19 of 23.5 (82 %), the cascade 14 %, custom properties 8 % | about 6 ms |
| Comparison (`same_styles`) | 0.2 ms (2.7 M instructions; it was 71 % of a change) | 0.1 ms |
| Layout (0.6 / 0.8 runs per change) | about 3.5 ms | about 5 ms |
| Display list and raster | about 13 ms | about 11 ms |

On GitHub the style run is 59 % of a hover change and selector matching
(`Stylist::matching_rules`, about 200 k instructions per element) is most of
it; on Ars Technica the render and the layout are more than half. The next
steps are not in feature 4: an invalidation that restyles only the elements
whose matched rules depend on the changed state, and paint-only changes
without layout (see the roadmap and the notes of this feature).

## Restyle of the elements that a state change affects (M11 feature 5)

ADR 0041: a change of hover, active, focus, focus-visible or focus-within
restyles only the elements that a selector can make it affect. Release
build, Intel Core i5-13500, `swbtools perf --runs 10` (JavaScript off, all
page fixtures) and `swbtools perf --js github-swb ars-technica
wikipedia-web-browser --runs 10`; before = 04f5421 (feature 4), built and
run in the same session as after (the "before" numbers are 5 to 15 % above
those of feature 4's section: another run on a busier machine). "Change
median" is a hover change with its render (ms).

| Fixture | JS | change median before | after | change p90 before | after | style ms per change before | after |
|---|---|---|---|---|---|---|---|
| github-swb | off | 45.86 | 18.22 | 47.84 | 20.14 | 28.6 | 1.18 |
| | on | 49.91 | 18.76 | 52.99 | 21.27 | | |
| ars-technica | off | 25.50 | 15.35 | 28.75 | 17.59 | 9.0 | 0.23 |
| | on | 23.29 | 12.51 | 25.94 | 13.79 | | |
| wikipedia-web-browser | off | 15.97 | 2.14 | 30.50 | 17.20 | 11.6 | 0.05 |
| | on | 16.34 | 3.06 | 30.28 | 18.91 | | |
| bbc | off | 21.91 | 15.31 | 24.32 | 16.36 | | |
| hacker-news | off | 2.81 | 0.75 | 5.14 | 2.92 | | |
| senko-net | off | 0.68 | 0.59 | 1.05 | 1.01 | | |

The load stages, the scroll steps and the number of changing steps did not
change beyond noise (a targeted restyle counts as a style run, so the
steps that "changed" are the same). The paths of the hover steps
(`interaction.hover.state_restyles`, the third table of `swbtools perf`):
every changing step took the targeted path or found nothing to restyle; no
fallback on any fixture. Elements restyled per changing step: GitHub 12
(of 1,732), Ars Technica 7.5 (of 1,943), Wikipedia 1 (of 4,052), BBC 3,
Hacker News 0.7.

What remains of a hover change: on GitHub layout 3.4 ms (in 58 % of the
changes) and the display list and raster (about 13 ms); on Ars Technica
layout 6.2 ms (81 % of the changes, JavaScript off; none with JavaScript
on) and the raster (about 10 ms). The style run of GitHub (1.2 ms for 12
elements) is mostly the cascade of the hovered chain's elements (2,131
custom properties each); the setup outside the walk is 0.12 ms
(`Styler::new`: the `@media` lists, the Bloom filter), the marking 0.03
ms. The full `StateSet` (0.14 ms) and the seed of the whole custom-property
pool (0.1 ms) were replaced by the lazy set and a seed of the restyled
elements' maps (ADR 0041, implementation notes).

GUI on Xvfb, 1280 x 900, JavaScript on, `swbtools gui-latency` (median /
p90 / max in ms; before and after in the same session):

| Run | Input | to batch end before | after | to frame before | after |
|---|---|---|---|---|---|
| GitHub, `github-owner` | move (1065) | 50 / 90 / 179 | 1 / 19 / 118 | 124 / 503 / 1995 | 101 / 661 / 1994 |
| | press (6) | 194 / 381 / 381 | 19 / 32 / 32 | 228 / 937 / 937 | 38 / 860 / 860 |
| | release (6) | 130 / 293 / 293 | 62 / 175 / 175 | 148 / 873 / 873 | 193 / 1381 / 1381 |
| | wheel (89) | 2 / 23 / 82 | 1 / 4 / 25 | 12 / 74 / 1073 | 9 / 132 / 1020 |
| Ars Technica, `ars-owner` | move (234) | 1 / 25 / 67 | 0 / 2 / 56 | 438 / 921 / 1057 | 433 / 905 / 1041 |
| | wheel (27) | 22 / 59 / 62 | 19 / 29 / 54 | 54 / 73 / 97 | 47 / 63 / 67 |

| Run | CPU trace before | after | style runs (ms) before | after | frames/s before | after |
|---|---|---|---|---|---|---|
| GitHub, `github-owner` | 17.4 % | 8.8 % | 174 (6,303) | 243 (716) | 2.48 | 3.01 |
| Ars Technica, `ars-owner` | 22.3 % | 15.5 % | 48 (613) | 51 (48) | 3.12 | 3.38 |

The time to the end of a batch is what the restyle changed; "to frame" of
a move counts moves that change no pixel up to the next frame that other
input causes (performance.md, "Interaction baseline"), so its p90 and max
move with the timing of the page's own frames, not with the restyle. In
the GitHub trace 227 restyles were targeted (1,376 elements in all) and 2
fell back to a full restyle for query containers (0.9 %); in the Ars
Technica trace all 48 were targeted (73 elements).

## Restyle of the elements that a DOM change affects (M11 feature 6)

ADR 0042: a DOM change (an attribute, an insertion or removal, text, the
top layer) restyles only the elements that a selector can make it affect;
the old styles stay from the drain to the next flush. Release build, Intel
Core i5-13500; base = 34a1b6f (the main checkout's binary), measured in the
same session.

**GitHub clicks, headless** (JS fixture, 1280 x 800, `out/m11-f6/clicks.py`
from the orchestrator's `clicks_headless.py`: a click and 1.5 s of the log;
style = the sum of the style runs logged after the click, state restyles
included):

| Click | style ms before | after | full restyles ms before | restyles after DOM changes ms after | call ms before | after |
|---|---|---|---|---|---|---|
| code open | 87.9 | 19.6 | 78.2 | 10.6 | 156 | 85 |
| blank (dismiss) | 30.2 | 8.9 | 24.7 | 3.3 | 67 | 44 |
| platform open | 59.6 | 15.5 | 49.5 | 5.5 | 60 | 38 |
| Escape | 25.4 | 5.6 | 25.1 | 5.3 | 16 | 8 |
| code open | 64.5 | 18.5 | 54.5 | 8.5 | 118 | 67 |
| Escape | 26.2 | 3.6 | 25.9 | 3.3 | 44 | 20 |
| platform open | 60.8 | 16.8 | 50.0 | 5.7 | 62 | 48 |
| platform close (click) | 31.8 | 11.7 | 25.1 | 5.2 | 17 | 15 |
| branch open | 90.6 | 19.7 | 80.4 | 9.7 | 160 | 82 |
| Escape | 26.0 | 3.7 | 25.7 | 3.4 | 44 | 20 |
| commit dots | 84.0 | 10.4 | 77.5 | 3.8 | 32 | 30 |
| Escape | 26.5 | 2.0 | 26.1 | 1.6 | 5 | 4 |
| code open | 62.6 | 15.9 | 55.4 | 8.6 | 140 | 90 |
| blank (dismiss) | 32.8 | 9.1 | 25.9 | 3.4 | 72 | 44 |
| all 14 | 709 | 161 | 624 | 78 | | |

All restyles after DOM changes of the 14 clicks took the targeted path (no
fallback). The rest of a click's style time is ADR 0041's restyles after
the state changes of the press, release and focus (3 to 4 per click, 0.3 to
4 ms each).

**GUI on Xvfb**, 1280 x 900, JavaScript on, `swbtools gui-latency
github-swb --js` (median / p90 / max in ms; several values are separate
runs; six releases make the median of `github-owner` noisy):

| Trace | Input | to batch end before | after | to frame before | after |
|---|---|---|---|---|---|
| `github-owner` | release (6) | 62 / 174 / 174, 53 / 164 / 164 | 45 / 128 / 128, 27 / 81 / 81, 29 / 78 / 78 | 191 / 1382 / 1382, 178 / 1371 / 1371 | 145 / 1375 / 1375, 95 / 1373 / 1373, 92 / 1371 / 1371 |
| | press (6) | 17 / 34 / 34 | 19 / 23 / 23 | 37 / 858 / 858 | 36 / 854 / 854 |
| | move (1065) | 1 / 20 / 112 | 1 / 15 / 50 | 102 / 682 / 1997 | 95 / 677 / 1997 |
| `github-clicks` | release (12) | 93 / 164 / 171 | 40 / 81 / 89, 34 / 70 / 76 | 178 / 1343 / 1345 | 96 / 1346 / 1346, 83 / 1341 / 1341 |
| | press (12) | 16 / 64 / 69 | 19 / 41 / 51, 13 / 32 / 35 | 29 / 77 / 81 | 32 / 53 / 65, 25 / 43 / 49 |

| Trace | style runs (ms) before | after | layout runs (ms) before | after | CPU before | after |
|---|---|---|---|---|---|---|
| `github-owner` | 237 (698) | 244 to 250 (220 to 320) | 99 (774) | 99 to 100 (551 to 710) | 8.7 % | 5.6 to 7.8 % |
| `github-clicks` | 68 (794) | 68 (158 to 213) | 55 (349) | 55 (307 to 368) | 8.8 % | 5.2 to 6.2 % |

The final build (with the layout of section 6 moved aside while a restyle
is pending, and the fallback for container sizes that the log does not
hold) runs the same style and layout runs on each of the 14 headless
clicks as the build of the tables: the restyles after the Code popover's
DOM changes 10.7, 8.7 and 8.6 ms, the 14 clicks' style 164 ms. GUI:
`github-owner` release to batch end 26 / 77 / 77 ms, to frame 92 / 1374 /
1374 ms, style 246 runs (258 ms); `github-clicks` release to batch end
33 / 77 / 81 ms, to frame 90 / 1341 / 1342 ms, style 68 runs (159 ms).

The `github-clicks` trace (new, `tools/traces/`) clicks the Code button, the
branch selector and the "..." button of the latest commit and closes each
again (each click checked with screenshots in the GUI). Before, its
releases waited for two to three full restyles of 25 to 28 ms each.

**The load** (`--bench` "flushes", JavaScript on, median of three loads):

| Fixture | style runs | style ms before | after | layout runs before | after | layout ms before | after |
|---|---|---|---|---|---|---|---|
| github-swb | 17 | 457 | 153 | 17 | 11 | 98 | 63 |
| ars-technica | 17 | 150 | 28 | 21 | 20 | 143 | 132 |
| wikipedia-web-browser | 5 | 48 | 44 | 6 | 6 | 69 | 62 |
| bbc | 9 | 42 | 28 | 11 | 11 | 108 | 113 |
| craigslist-posting | 7 | 5.0 | 4.0 | 7 | 7 | 4.9 | 4.9 |

On GitHub the layout runs of the load fall from 17 to 11: six flushes
changed only attributes that the style system alone reads and no style. The
paths of the load's restyles after DOM changes: GitHub 12 targeted and 1
with nothing to restyle; Ars Technica 14 targeted, 1 full for a change of
the `body` (structure) and 1 for too many inserted elements; Wikipedia 1
targeted, 1 full for counters; BBC 4 targeted; Craigslist 5 targeted and 1
too large.

`swbtools perf --all --runs 10` (JavaScript off) and `swbtools perf --js
github-swb ars-technica wikipedia-web-browser bbc craigslist-posting --runs
10`: the load stages and the hover and scroll steps are those of the base
within noise (the stages run each step in full, so the targeted restyle does
not change them). The index of the dependencies takes 9.1 to 9.7 ms on
GitHub's 27,793 rules, once per stylist build.

The JS-off snapshot is identical, `compare --all --js` gives the same
scores. Hostile cases (new): `dom-class-toggles-20000-siblings` 2.2 s
(base: over the 5 s script limit), `dom-deep-has-3000` 3.9 s (base 2.9 s),
`dom-insert-100000-children` 1.7 s (1.8 s), `dom-attribute-rules-10000` 0.1
s (0.1 s), `dom-append-with-layout-1000` 2.4 s (2.1 s). The last and the
deep `:has()` case restyle nearly every element at each flush; there the
targeted pass costs up to about 1.3 to 1.6 times a full one (backlog). The
whole hostile set: 524 cases ok, 1 known failure (as before).

## M11 exit (feature 7)

Release build of 1d18ee9 with the frame log change of feature 7, GUI at
1280 x 900 on Xvfb, JavaScript on, the fixtures; baseline = feature 1.

**The measurement.** Since feature 2 the GUI draws only when something
drawn changed. A move that changes no hover state, or a wheel notch at the
end of the page, requests no frame, and `gui-latency` gave it the time to
the next frame that later input caused: in the owner's traces, the pauses
of the input (2 to 5 s on GitHub). With that rule the GitHub move p90 was
674 ms and the Ars Technica move p90 895 ms (worse than feature 1, whose
Ars Technica frames came 49 times a second without input). The batch line
of the frame log now says whether the batch requested a frame (`frame=1`),
and "to frame" counts only those events; the others are "no frame needed"
(GitHub owner trace: about 970 of 1,065 moves, 17 of 89 wheel events, 1
of 6 presses; Ars Technica: 224 of 234 moves).

| Target | Feature 1 | Now (separate runs) | Target | Result |
|---|---|---|---|---|
| GitHub owner trace, move to frame p90 | 4.0 s | 35, 36, 36 ms | 100 ms | met |
| GitHub owner trace, wheel to frame p90 | 1.6 s | 15, 17, 19 ms | 50 ms | met |
| GitHub owner trace, press to frame (max of 6) | 3.0 s (p90) | 32, 34, 36 ms | 150 ms | met |
| Ars Technica, 10 s without input, CPU | 95 % | 1.5, 1.8 % | 5 % | met |
| Ars Technica owner trace, move to frame p90 | 577 ms | 50, 49, 52 ms | 50 ms | at the target |
| Hover change with render, GitHub (JS off / on) | 93 / 96 ms | 17.6 / 16.6 ms | 20 ms | met |
| Hover change with render, Ars Technica | 38 / 48 ms | 14.6 / 11.2 ms | 15 ms | met |
| Hover change with render, Wikipedia | 29 / 28 ms | 2.0 / 2.6 ms | 8 ms | met |

Also: GitHub owner trace, release to frame p90 91, 91 and 101 ms; the
`github-clicks` trace press p90 45 and 42 ms, release p90 95 and 96 ms;
Ars Technica wheel to frame p90 54, 51, 47 ms. CPU during the GitHub owner
trace 5.8 to 7.2 % (feature 1: 55 %).

Ars Technica moves: only about 10 of the 234 moves request a frame, so the
p90 is the ninth of ten values. The moves over 50 ms (52 and 53 ms) come
during the wheel burst: the move arrives while a frame renders (24 to 29
ms, the raster of the whole page), and its own frame costs the same; no
style or layout run is between. Damage rectangles (backlog of feature 3)
would cut the raster.

Examined: after some move batches with `frame=0` the log shows a restyle
of 14 to 34 elements, a layout and a display list before the next press.
These lines belong to the press batch (a batch line is printed at its
end): the press sets `:active` on the chain of the pointed element (in
the case checked in detail, the release restyled the same 34 elements). A
move with a pending
change would have requested a frame (`Page::frame_outdated()` includes
pending pipeline work).

Rendering: `compare --all --js` gives the scores of the end of M10 for every
page; `compare --all` geometry 1.0 on every page; the JS-off snapshot was
identical to its base at each feature of M11; the hostile set 524 of 525
(the known failure `nest-div-100000`).

## Hover update after the content under the pointer changes (M12 feature 3a)

Release builds of fa0c8c9 (base) and of the feature, GUI at 1280 x 900 on
Xvfb, JavaScript on, the fixtures; load average 0.4 to 4.8 before the runs.
The rendering update now hit-tests once if a task, a scroll, a resize or a
network completion could change what is under the pointer
(`Page::refresh_hover`), and sends the boundary events and the `:hover`
update as Chromium does (measured: also after each wheel step of a burst).

| Measure | Base | Feature (separate runs) |
|---|---|---|
| GitHub owner trace, move to frame p90 | 35, 32, 36 ms | 37, 35, 37 ms |
| GitHub owner trace, wheel to frame p90 | 16.4, 15.7, 15.9 ms | 25.7, 26.1, 27.9 ms |
| GitHub owner trace, press to frame p90 | 27, 31, 32 ms | 31, 35, 54 ms |
| GitHub owner trace, release to frame p90 | 89, 91, 91 ms | 112, 93, 107 ms |
| Ars Technica owner trace, move / wheel to frame p90 | 51 / 51 ms | 48 / 50 ms |
| OSM map trace, move / wheel to frame p90 | 16.6 / 37.5 ms | 16.0 / 38.9 ms |
| OSM `idle-10s`, CPU in the idle period | 0.0 % | 0.0 % |
| `perf --js` hover change p90 (GitHub, Ars Technica, Wikipedia) | 17.5, 11.1, 14.6 ms | 17.2, 11.2, 14.3 ms |

The wheel notches of the GitHub trace now cause 59 more targeted restyles
(46 ms) and 25 more layouts (187 ms in total) in the trace: after a scroll
step another element is under the pointer, so `:hover` moves and the page
restyles. Chromium does this at each frame of a wheel burst; the wheel to
frame p90 stays at half of the M11 target (50 ms). Snapshot (JavaScript off)
and `compare --all --js`: identical to the base.

## Blend groups of one image and layers of opacity 1 (M12 feature 5a)

Release builds of 2b72f26 (base, feature 4) and of the change; the GUI trace
`osm-map` (`gui-latency osm-zagreb --js --trace osm-map`) at 1280 x 900 on
Xvfb; load average 1.5 to 4.7. Leaflet's `mix-blend-mode: plus-lighter` makes
each of the 24 tiles a blend group in its own layer, and the pane around them
an isolating layer (ADR 0043). Measured in the base: the 24 layer pops took
6.0 ms of the 17.8 ms median frame; with the pane's isolating layer left out,
the frame took 6.7 ms.

Two paths in the rasterizer cut this:

- A blend group that holds one image (`blend_image_group`) draws the image
  with the operator and the opacity straight onto the surface, without a
  layer. The layer starts transparent, so the blend sees the same source
  pixels, and a clip is a whole-pixel rectangle (mask coverage 0 or 1).
  The result differs by at most 2 levels per channel (6 for the
  non-separable modes): the layer rounded the image to 8 bits first.
- A layer of opacity 1 and source-over (`composite::source_over`)
  copies its opaque pixels, skips its empty ones and blends only the runs of
  translucent pixels, which is exactly what a full draw gives (the unit test
  compares the bytes); a layer with many runs, or with more than a quarter
  of its pixels translucent, draws as a whole (the review measured a
  1280 x 800 layer at alpha 128: 5.2 ms by runs, 3.4 ms as a whole).

| Measure (`osm-map`) | Base (2b72f26) | Change (3 runs) | 3dabe44 (2 runs) |
|---|---|---|---|
| Render median | 17.8 ms | 8.8, 8.9, 8.9 ms | 9.5, 9.4 ms |
| Move to frame median / p90 | 29.2 / 37.2 ms | 11.0 / 11.4, 11.1 / 12.7, 11.2 / 11.6 ms | 11.8 / 12.5, 11.7 / 12.2 ms |
| Frames per second | 23 | 27.5, 27.2, 27.5 | 27.5, 26.9 |

The review measured the change again: render median 8.7 and 8.8 ms, move
to frame p90 11.3 and 11.5 ms (load 2.3 to 3.8). The GitHub owner trace
(move p90 40.5 ms, wheel p90 30 ms, press max 34 ms, release p90 95 ms)
and the Ars Technica owner trace (move p90 44.5 ms, wheel p90 37 ms) stay
within the M11 targets.

## M12 exit (feature 5)

Release build of 2b72f26 with feature 5, the fixture `osm-zagreb`
(`fixtures/js`, JavaScript on, the page clock at the capture time), load
average 0.5 to 4 (other sessions' headless Chromium ran during the later
GUI runs).

**Budget (item 14).** `js-survey osm-zagreb --runs 3` (Chromium, idle):
jitless task 0.129 s (script 86 ms), JIT task 0.142 s; `perf osm-zagreb`
(JavaScript off, 10 runs): 11.6 ms. Budget = 3 x 0.129 + 0.012 = 0.40 s
(feature 1: 0.44 s). swb to `load` (release, replay, `--virtual-time`, the
original fixture without a `Worker` stub, 7 runs with process start):
0.195 to 0.213 s (median 0.201) with `--settle-ms 0`, median 0.202 s with
`--settle-ms 1500`. Met with a margin of 2.

**Drags and the wheel in the GUI (item 3).** `gui-latency osm-zagreb --js
--trace osm-map --urls` read the URL after each of the five drags: each
moved the view by the drag vector within the 5 decimals of the URL (at
most 0.4 px), for example `#map=16/45.81308/15.97721` to
`16/45.81308/15.98365` after a drag of 300 px to the left. The wheel part
(three notches in, three out, a burst of five in) ended at
`#map=15/45.81314/15.97172`. The same notches as steps (`wheel` of 96 px,
the pixels that the GUI gives a notch on X11) in swb headless and in
Chromium's replay give the same URLs after each notch (zoom 16, 18, 19,
19, 17, 15, 13, then 15 after the burst) when the events have about the
same spacing (the burst: 30 ms apart in swb's virtual time, 44 to 51 ms in
Chromium with `--pause-ms 0`); with `replay`'s default pause of 600 ms between steps, Chromium
zooms at each burst notch and ends at 19 (Leaflet ignores a wheel zoom
while its zoom animation of 250 ms runs).

**GUI latency, `osm-map`** (separate runs without `--urls`):

| Measure | Feature 1 (stub fixture) | Feature 4 (2b72f26) | Feature 5 |
|---|---|---|---|
| Render median | not logged | 17.9 ms | 8.7 to 8.9 ms (load 1.5 to 3.8); 9.9 to 10.2 ms (load 4) |
| Move to frame p90 | 13 ms | 37.6 to 38.0 ms | 11.3 to 12.7 ms; 14.3 to 21.5 ms (load 4) |
| Frames per second | 27.4 | 22.4 to 23.4 | 27.2 to 27.5; 26.2 to 26.7 (load 4) |
| CPU in the trace / idle after it | 31.9 % / 0 % | 40.7 to 42.0 % / 0 % | 30.2 to 31.0 % / 0 %; 34.5 to 37.3 % (load 4) |

The wheel notches: 8 or 9 of the 11 request no frame at once (Leaflet's
`wheelDebounceTime`); the others reach their frame in 33 to 60 ms, after
Leaflet's debounce timer.

**Rendering (items 1 to 13).** The exit test `osm_zagreb.rs` passes with
one departure (the "+" glyph of the zoom button, icon-font rasterization).
JavaScript off (item 13): geometry 1.0000, pixels 0.9993; JavaScript on:
geometry 1.0000, pixels 0.9982. `compare --all` and `compare --all --js`
are unchanged by feature 5, and the hostile set passes except the known
`nest-div-100000`.

## M13 exit (feature 6)

Release build of b43f23d with feature 6 and its fix round (the changes to
swb: the vendor prefixes of `hyphens` are no properties; completed transitions;
the order of passive `wheel` listeners and the scroll; the `color` transition at
a change of the used color scheme; a script's `blur()` schedules a frame), the fixture `videojs`
(`fixtures/js`, JavaScript on, the page clock at the capture time), own Xvfb
for the GUI runs, idle machine (load average 0.8 to 1.1). Two runs of each
GUI measurement; budgets from `videojs-diagnosis.md` section 5.

| Budget (item 5) | Run 1 | Run 2 | Target |
|---|---|---|---|
| Frame time p90 (render + compose), `videojs-page` | 8.6 ms | 8.7 ms | 16 |
| Frame time max after the first paint | 26.6 ms | 29.6 ms | 33 |
| Pointer move to frame p90 | 2 ms | 2 ms | 50 |
| Frames per second while animations and transitions run (median gap of frames less than 50 ms apart) | 60.0 | 59.9 | 60 |
| Idle CPU after `videojs-page` | 0.0 % | 0.0 % | 0 |
| Idle CPU, marquee and bars in view (12 wheel notches, then 10 s at rest) | 12.0 % | 11.8 % | 15 |
| Idle CPU, page with only the spinner (8 `steps(8)` segments, 3 s) | 0.3 % | 0.7 % | 5 |
| Idle CPU, page with only the marquee (3 s) | 1.7 % | 0.7 % | 15 |

(`gui-latency videojs --js --trace videojs-page --window 1280x840 [--log
FILE]`; the frame times are the `render` and `compose` fields of the frame
log, the first two frames of the load left out (the first paint is 41 ms:
the page's full raster); the longest frames are the end of the reveal and
wheel steps at the hero, 24 to 30 ms. The trace with the marquee:
`--trace SCROLL12 --idle 10`, a scratch trace of one move and 12 notches 100
ms apart; the two single-animation pages are small scratch pages and
`--trace idle-10s --idle 3 --url file://...`.)

After the fix round (the build of the whole feature, `videojs-page` once on a
private Xvfb): frame time p90 8.7 ms, max after the first paint 27.4 ms, move to
frame p90 2 ms, 60.0 frames per second, idle CPU 0.0 % (561 frames).

**`load` (item 6).** `swb --headless --replay fixtures/js/videojs --test-fonts
--size 1280x800 --js --now CAPTURED --virtual-time --settle-ms 0
--screenshot`, wall time with process start, 7 runs, median: 0.182 s with
animations on (0.178 to 0.195) and 0.300 s with `--animations off` (0.296 to
0.308); with `--settle-ms 1500` 0.524 and 0.513 s. Budget 1.34 s: met by a
factor of 4. The two numbers differ by the screenshot, not by the load:
without `--screenshot` both runs take 0.13 s. With animations on, the hero is
still in its delayed reveal (opacity 0) at the time of the capture, so the
screenshot rasters less (the poster and the title text are not painted); with
animations off the hero is fully visible.

**Rendering and checks.** `just snapshot` of the base and of this tree are
byte-equal (also after the fix round, 382 files); `compare --all` and `compare --js --all` give the same numbers
with both binaries (videojs JS off: geometry 1.0000, pixels 0.9999; JS on:
geometry 0.8852, size 0.9244, relative 0.9188, pixels 0.9979);
`just hostile`: 601 of 602 ok, the known `nest-div-100000` (also after the fix
round). The exit test (`videojs.rs`, 9 tests) takes 5.5 s in the dev profile.

## Script runtime of a document

The engine creates a `swb_web::ScriptRuntime` for each document that
commits with JavaScript on (ADR 0028 section 2): a `js::Runtime` with its
realm and built-ins, the 16 generated interface classes with their
interface objects and prototypes, the named properties object, the
`Window` global, and the serializer of `evaluate`. With
`RUST_LOG=swb_engine::page::script=debug`, swb logs the time and the heap
size after the creation.

M8 feature 4c2, 2026-10-23, release build, Intel Core i5-13500, 30 runs of
`swb --headless --js` on senko-net: median 1.25 ms (0.84 to 1.30 ms); the
heap holds 360 KiB after the creation. A navigation drops the runtime with
the document: `crates/engine/tests/script_memory.rs` measures the resident
set size of a page whose script holds about 100 MiB (20 MiB before, 117
MiB with the data, 52 MiB after the next document; the allocator keeps
part of the freed memory).

M8 feature 7b1, 2026-10-28, seven interleaved runs on senko-net: the
heap after the creation grew from 1,140,798 to 1,177,969 bytes (+37 KB
for 5 interfaces and about 60 members of `Window`, `Document`, `Element`
and `HTMLElement`), the median time from 3.38 to 3.58 ms (the runs
overlap: 3.24–3.85 and 2.53–3.72 ms). The lazy creation of interfaces,
open then, was done later (ADR 0028, "Lazy interfaces notes").

M8 feature 7b2, 2026-10-29, seven interleaved runs: the heap grew from
1,177,969 to 1,197,385 bytes (+19 KB: `MediaQueryList`,
`MediaQueryListEvent`, `SVGRect` and the new members of `Window`,
`HTMLElement` and the SVG interfaces); the median time is 3.52 ms before
and 3.40 ms after (within noise: 2.59–3.93 and 2.43–3.91 ms).

## JavaScript engine

The dated entries below are history. Where an entry says that something
comes with "feature 13" (M7), it is done: the sections "Inline caches (M7
13a)" to "Compiler and memory (M7 13e)" give the results. Where an entry
says "before inline caches" or "swb has no ropes", it describes the
engine of that date.

`just jsbench [DIR]` (`swbtools jsbench`) builds `swb-js`, the `vm_bench`
example (`crates/js/examples/vm_bench.rs`) and the `lex_files` example
(`crates/js-syntax/examples/lex_files.rs`), then prints two Markdown tables.

1. The small programs of `vm_bench`. Each program runs five times in the
   engine and the best time counts. The same programs (`vm_bench
   --print-js`) run in `node --jitless` (V8's interpreter, used as a black
   box) with the same best-of-5 timing. The ratio is swb / Node. The
   programs run through the embedding API, not through the `swb-js`
   shell, because the shell has no clock.
2. With a directory DIR: `lex_files` lexes all `*.js` files (best of
   `--runs`, default 5); `swb-js bench-compile DIR` parses and compiles each
   file (best of 3 passes) and reports the count of scripts that compile,
   the time and code size of those, the time that the front end needs until
   the first unsupported construct for all scripts, and the peak resident
   memory of the process. The BBC scripts (60 files, 3.5 MB) are not in the
   repository. The fixture `fixtures/pages/bbc` has no scripts (the
   browser runs without JavaScript). To get the set, open https://www.bbc.com/
   in a browser, save the page's scripts (the `<script src>` files and the
   inline scripts) with the developer tools or with `curl` into one
   directory, one `.js` file per script. Any directory of `.js` files works;
   the numbers of the table "BBC scripts (M6 spike)" are for the 60 scripts
   of the M6 spike run, so they compare only with the same set; the
   section "Compiler and memory (M7 13e)" has the current compile
   measurement of the same 60 scripts (`swb-js bench-compile`). Example: `just jsbench out/bbc-js`.

Two examples are not part of `jsbench`:

- `cargo run --release -p swb-js --example heap_bench` measures the heap
  (the collection pause for one million small objects, allocation speed,
  the cost of a handle access and of recording a handle, memory per
  small object).
- `cargo run --release -p swb-js-syntax --example parse_files -- FILE_OR_DIRECTORY...`
  parses files with the scope analysis; with `--generate MB` it parses a
  generated program and reports the time, the memory of the tree and the
  bytes per token.

2026-10-09, end of the M6 spike (commit f3dd6c3). Release
build, Linux, Intel Core i5-13500, Node.js 22.11.

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| fib(27) | 55.4 | 10.7 | 5.18x |
| sum 10M integers | 121.5 | 113.7 | 1.07x |
| o.x = o.x + o.y, 5M times | 397.3 | 77.5 | 5.13x |
| closure counter 1M calls | 64.0 | 20.1 | 3.18x |
| 1M small objects | 251.8 | 22.8 | 11.04x |
| string: 20k appends of 'ab' | 25.0 | 0.3 | 83.33x |
| sum 10M integers in a try | 140.9 | 123.8 | 1.14x |
| sum 10M integers in a try-finally | 204.4 | 219.3 | 0.93x |
| throw and catch 1M times | 24.4 | 308.2 | 0.08x |
| throw TypeError 1M times | 248.5 | 3997.0 | 0.06x |
| forEach over 1M elements | 107.2 | 11.0 | 9.75x |
| for loop over 1M elements | 129.9 | 16.4 | 7.92x |
| join 1M elements | 133.4 | 66.1 | 2.02x |

Programs added in M7 3f (2026-10-15, same machine):

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| 1M calls that read arguments | 558 | 50 | 11.2x |
| 1M calls that write mapped arguments | 510 | 65 | 7.8x |
| 1M calls of new Function code | 87 | 17.5 | 5.0x |

The cost of the first two is the creation of the arguments object
(about 0.5 µs; a cached shape and a bulk element store are feature 13).

Programs added in M7 6a (2026-10-16, same machine; the arrays are made
outside the timed function):

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| string: split 100k times into 8 pieces | 20.2 (was 98.8) | 3.8 | 5.3x |
| array: sort 100k integers (default order) | 15.5 | 19.0 | 0.82x |
| array: sort 100k integers with (a, b) => a - b | 113 | 22.6 | 5.0x |
| array: 1M push, then 1M pop | 198 | 38.6 | 5.1x |
| array: indexOf on 100k elements, 200 times | 10.8 | 13.4 | 0.81x |
| array: filter of 100k elements, 10 times | 103 | 11.2 | 9.2x |
| array: reduce of 100k elements, 10 times | 96 | 8.2 | 11.7x |

The split row repeats one constant string, which both engines cache
(with 100 different strings: swb 86 ms, Node.js 19 ms). The callback rows
(`filter`, `reduce`, the comparator `sort`, and `forEach`, 93 ms, was
107) cost the re-entry of each call, about 65 ns (feature 13); `push`
and `pop` the interpreter's method calls. `join 1M elements` went from
131 to 106 ms.

`shift` moves the whole dense vector: `while (h.length) h.shift()` on
100,000 elements takes 4.1 s (`node --jitless` 0.59 s), on 200,000 about
19 s (found in the 6a review; backlog).

Programs added in M7 6b (2026-10-16, same machine; the keys are made
outside the timed function):

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| map: set and get of 100k integer keys | 21.4 | 8.8 | 2.4x |
| map: set and get of 100k string keys | 36.2 | 12.2 | 3.0x |
| set: add and has of 100k integers | 19.6 | 8.0 | 2.5x |
| map: for-of over 100k entries, 5 times | 224 | 42.1 | 5.3x |
| set: for-of over 100k values, 5 times | 19.9 | 9.7 | 2.1x |
| map: 1M alternating inserts and deletes | 171 | 56.5 | 3.0x |

About 75 ns of each call is the native call of the interpreter (a call of
`Math.abs` costs the same, feature 13); the table itself takes about 30 ns
for an integer key and about 100 ns for a string key (the keyed `SipHash`
of the content and a comparison through two handles; a cached hash in the
string is a backlog item). The iterator steps need no result object when
`next` is the built-in one (`Runtime::builtin_step`), so `for (const v of
set)` costs 40 ns per element. `for (const [k, v] of map)` costs 450 ns
per entry: reading `e[0]` of the pair instead of destructuring it takes
140 ns, of which 100 ns make the pair array; so the destructuring of the pair costs about 300 ns, as it
does for any two-element array (it creates an Array Iterator). A shortcut
for a dense array with the unmodified iterator is a backlog item for
feature 13. The other rows are within noise of the 6a numbers.

Programs added in M7 6c (2026-10-16, same machine; the arrays are made
outside the timed function):

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| iterator: values().map().filter().toArray() of 100k, 5 times | 116 | 19.7 | 5.9x |
| iterator: Iterator.from(user iterator).map().toArray() of 100k, 5 times | 241 | 26.0 | 9.3x |
| iterator: take, drop, flatMap and reduce over 100k, 5 times | 352 | 51.7 | 6.8x |
| iterator: for-of over map().filter() of 100k, 5 times | 117 | 20.9 | 5.6x |

A step of a helper over a built-in iterator or another helper takes no
result object, so the cost is the callbacks (about 65 ns each for the
re-entry, as for `Array.prototype.map`; 230 ns per element with two
callbacks). A user iterator costs a call of `next`, a result object and
two property reads per element (480 ns). The other rows are within noise
of the 6b numbers.

Programs added in M7 7a (2026-10-17, same machine):

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| generator: for-of over 1M yielded values | 340 | 45.7 | 7.4x |
| generator: yield* chain of depth 10, 100k values | 177 | 53.6 | 3.3x |

A step of `for`-`of` over a generator costs about 340 ns: the native call
of `next`, the move of the frame's registers in and out, the result
object and two property reads. A level of `yield*` adds about 150 ns per
value (the resumption of the level, the call of the delegate's `next`
as a frame and the read of `done`; the delegate's result object passes
through without a copy). A step without the result object when `for`-`of`
calls the built-in `next` of a generator is a backlog item for feature 13.
The other rows are within noise of a build of the previous commit, measured
alternately (three runs each, best of each), except `string: toLowerCase,
toUpperCase 4M calls`, which takes 545 to 600 ms in both builds: its
collection threshold depends on whether a live string happens to occupy a
high slot of the string arena after a burst of garbage (the slot vector
counts as live with its whole capacity), so the count of collections in the
best run is 1 or 7.

Programs added in M7 7b (2026-10-17, same machine). A promise program
returns a promise; its time includes the jobs (`Runtime::run_jobs`; in
Node.js, `await run()`):

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| promise: chain of 100k then | 29.3 | 4.0 | 7.3x |
| promise: Promise.all of 100k values | 52.9 | 7.8 | 6.8x |
| promise: 100k Promise.resolve(i).then | 80.6 | 9.2 | 8.8x |

Measured parts, per call: `Promise.resolve(i)` 160 ns, `then` on a
pending promise 195 ns, a job that calls a function 90 ns more than one
with an empty handler (195 ns for `then` and its job), a closure with a
`prototype` (the handler of the last row) 390 ns, `new Promise(executor)`
with a new closure 1.2 µs (1.4 µs before `length` and `name` of the
resolving functions skipped the checks of `[[DefineOwnProperty]]`). Most of
it is the native call from script code (about 100 ns, as for
`Object.keys`), the allocations of the promise and its state, and the
closures; feature 13 works on these. Memory: `Promise.all` over a million
values needs a heap limit between 384 and 512 MiB (about 450 bytes per
element at the peak: the element function, the result promise of `then`,
the job and the lists), Node.js 22 an old space between 128 and 192 MiB.
The other rows are within noise of a build of the previous commit, measured
alternately (four runs each, the median of each; mean change +0.03 %); the
rows beyond 3 % are the `toLowerCase` row (-7 %, the effect above), two
JSON rows (-4 % and -5 %, 0.3 ms), `localeCompare` (-3 %) and `throw new
Error 10 frames deep` (+3.1 %).

Programs added in M7 7c (2026-10-17, same machine); the time includes the
jobs:

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| async: 100k await in a loop | 17.7 | 4.9 | 3.6x |
| async: 100k calls of an async function | 23.6 | 3.5 | 6.7x |
| async: recursion of depth 1000, 100 times | 41.1 | 8.6 | 4.8x |

An `await` of a number in a loop takes 177 ns (the new promise of
`PromiseResolve`, the reaction, the job, the resumption of the frame); a
call of an async function that returns at once 236 ns, about as much as a
call of a function that returns `Promise.resolve(x)`: the result promise
and the internal generator object (176 bytes of state) are most of it.
The other rows against a build of the previous commit, measured
alternately: the mean change is +0.2 % (two runs each). Four variants of
the interpreter arms and of the return path were measured; each moved a
different handful of rows by 3 to 6 % in both directions (layout
effects; the variant with separate inline arms made `fib(27)` 4 % and the
closure row 4 % slower). The one kept (one out-of-line arm for the three
async instructions, the generator part of `return_from_frame` out of
line): `string: indexOf` +6 %, the `sort` with a comparator +3 %, `new
Function` code +4 %, `toLowerCase` +4 % (the effect above), `Promise.all`
-4 %, `sum 10M integers in a try` -3 %, `throw and catch` -3 %.

Programs added in M7 7d (2026-10-17, same machine); the time includes the
jobs:

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| async: for await over an async generator of 100k values | 81.0 | 14.7 | 5.5x |
| async: for await over an array of 100k values | 73.8 | 10.7 | 6.9x |
| async: Array.fromAsync of 100k values | 67.2 | 7.2 | 9.3x |

A step of `for await` over an async generator takes 810 ns: the call of
`next` (the request's promise, the queue, the resumption of the
generator's frame), the iterator result, the resolution of the request,
the `await` of the request's promise and two jobs. Over an array, the
Async-from-Sync Iterator steps the built-in Array Iterator without its
result object (as `for`-`of` does; 112 ms before that shortcut), and the
rest is the wrapper promise of the value, the continuation that builds
the result and two jobs. `Array.fromAsync` has the same costs without the
frame. Feature 13 works on the promise and job costs.
The other rows against a build of the previous commit, measured
alternately (four runs each, the median of each): the mean change is
+0.3 %. Rows beyond 3 %: `fib(27)` +8 %, `sum 10M integers in a try` +7 %,
`throw TypeError 1M times` +5 %, `localeCompare` +5 %, `string: indexOf`
-9 %. None of them runs a new instruction; `fib(22)` runs 3 % fewer
machine instructions than at the previous commit (cachegrind, startup
included), so these are layout effects of the interpreter loop. Three
variants (the new instructions at the end of `Insn`, the arm at the end
of the loop's `match`, `CodeKind::AsyncGenerator` at the end of its
enum) moved `fib(27)` between +7 % and +13 %; the first is kept, the
other two are not.

### Regular expressions

`cargo run --release -p swb-js-regexp --example bench`
(`crates/js-regexp/examples/bench.rs`) times the matcher alone: typical
patterns of the target scripts and patterns that backtrack much, each
finding all matches over its input like a global `exec` loop (a new
`Matcher` per match, as `exec` makes one), averaged over the runs; it
also prints the steps of the matcher.
`node --jitless crates/js-regexp/examples/bench.js` runs the same cases
in V8's regular expression interpreter (no native code), which is the
fair comparison for an interpreter; without `--jitless` V8 compiles hot
patterns to machine code. 2026-10-17, M7 8a, same machine, Node.js 22.11:

| Case | Input | swb (ms) | node --jitless (ms) | ratio |
|---|---|---|---|---|
| trim `^\s+\|\s+$` /g | 102 KB, 2 matches | 0.064 | 0.061 | 1.0x |
| query `([^&=]+)=([^&]*)` /g | 56 KB, 8,000 | 0.899 | 0.848 | 1.1x |
| word `\b(?:fox\|dog)\b` /gi | 126 KB, 4,000 | 0.322 | 0.462 | 0.7x |
| class `[A-Z]` /g | 126 KB, 2,000 | 0.151 | 0.436 | 0.3x |
| tag `<a href="([^"]*)">(.*?)</a>` /g | 118 KB, 2,000 | 0.620 | 0.386 | 1.6x |
| literal `Headline` /g | 118 KB, 2,000 | 0.145 | 0.124 | 1.2x |
| alternation `(?:quick\|lazy\|again)\s(\w+)` /g | 126 KB, 6,000 | 0.700 | 0.927 | 0.8x |
| dot-star `o.*z` /g | 126 KB, 1 | 0.131 | 0.040 | 3.3x |
| nested `(a+)+b` | 22 `a`, no match | 291.8 | 152.7 | 1.9x |
| redos `^(\w+\s?)*$` | 21 units, no match | 0.462 | 0.347 | 1.3x |
| backref `(\w+)\s\1` /g | 120 KB, 10,000 | 0.804 | 1.567 | 0.5x |
| lookbehind `(?<=\$)\d+` /g | 145 KB, 10,000 | 0.774 | 2.230 | 0.3x |

The search skips start positions whose character cannot start a match
(the set of first characters, after zero-width terms); without that,
`trim` took 1.1 ms and `lookbehind` 1.7 ms. A loop over one character
test without captures (`\w+`, `.*`, `[^&]*`) is one instruction that gives
back one character per backtrack. `nested` is exponential in both engines
(88 million steps in swb, 3.3 ns per step); the time check of the
caller stops such a match (ADR 0026 section 9).

Pattern compile cost (release, one `Regex::new`): a class with `v` of
100,000 distinct characters 6.7 ms (35 s before the fix of the review
round: each element copied the set), `\q{...}` with 100,000 alternatives
6.7 ms, 50,000 nested `[x]` with `iv` 5.5 ms, 20,000 duplicate group names
with 20,000 `\k<a>` 6.3 ms and 3 MB (3.1 GB), `\W` 50,000 times with `iu`
9 ms (5.4 s), 1,000,000 times 0.19 s and 100 MB peak (107 s, 10 GB), and
100,000 identical classes `[Ā-ကa-z]` with `i` 9.8 ms (5.6 s). Different
classes still pay for their case closure: 20,000 distinct classes of the
last form take 1.35 s (67 µs each; the closure of a range of 3,800
characters walks about 300 changed characters).

Property escapes (M7 8c, release, wall time of `swb-js -e` minus 2 ms of
start-up): the data of all sets is 76 KB of delta-encoded ranges plus
2 KB of offsets, about 82 KB with the decoder in `swb-js`. A set is
decoded on use (`\p{L}` unites five values). The parser keeps the set and, outside a class,
the node of each property by property, `\P` and `i`: 10,000 times `\p{L}`,
`\P{L}` or `\p{Any}` with `iu` or `iv` compile in 1 to 2 ms and share one
set; 10,000 literals `/\p{L}/u` evaluated in a loop 5 ms. A class pays
for the union and the hash of its set: 10,000 times `[\p{L}--\p{Lu}]`
with `v` or `iv` 80 to 100 ms and 10,000 times `[\p{L}\d]` with `iu`
96 ms (about 10 µs each); 20 different properties 50 times each in
classes with `iv` 11 ms. One `\p{RGI_Emoji}` (about 3,800 strings)
takes 1 to 2 ms with `v` and 2 ms with `iv`; 20 of them 14 ms before and
11 to 12 ms after the cache of the decoded and folded strings of a
property (about 0.3 ms for each further occurrence); 200 of them with
`iv` 86 ms. Matching 1.1 MB of text with `/\p{L}+/gu` takes 24 ms.

Match time of `\p{RGI_Emoji}` (M7 8c fix round, release): the strings were
an alternation that tried all 3,800 strings at every position, about
43 µs per position. They are now a trie (one `Switch` per node, a few
steps per position) and the prefix scan skips positions that cannot
start a string.

| Case | Before | After |
|---|---|---|
| `/\p{RGI_Emoji}/v.test("a".repeat(1e6))` | 43 s | 5 ms (the prefix scan) |
| `/\p{RGI_Emoji}*b/v.test("a".repeat(1e6))` (no prefix scan) | 43 s | 33 ms |
| `/\p{RGI_Emoji}+/iv.test("\u{1F600}".repeat(2e5))` | not measured | 18 ms |
| `bench` example, `\p{RGI_Emoji}` with `gv` over 110k units, 10,000 matches | 1,154 ms, 501M steps | 0.85 ms, 128k steps |
| `bench`, same with `giv` | 1,160 ms | 0.88 ms |
| `/\p{RGI_Emoji}+x/v.test("\u{1F600}".repeat(2e5))` | runs until the limit | runs until the limit (quadratic) |

The other `bench` rows are within noise of the numbers before.

### The `RegExp` built-in

The `regexp:` rows of `vm_bench` (best of 5, release, against `node
--jitless`, 2026-10-17, M7 8b):

| Program | swb (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| `test` 300k times | 51.5 | 17.7 | 2.9x |
| `exec` with groups 300k times | 201.8 | 107.7 | 1.9x |
| 300k evaluations of a literal | 31.1 | 4.0 | 7.8x |
| 300k `replace` of a short string | 172.0 | 28.4 | 6.1x |
| global `replace`, 1M matches in 3M units | 53.1 | 98.2 | 0.5x |
| global `replace` with `$1`, 1M matches | 217.0 | 77.1 | 2.8x |
| global `replace` with a function, 1M matches | 225.9 | 48.2 | 4.7x |
| `split` of 3M units into 1M pieces | 118.7 | 39.0 | 3.0x |
| `match` with `g`, 1M matches | 114.0 | 16.0 | 7.1x |
| `matchAll`, 300k matches | 164.3 | 10.3 | 16x |

All rows are linear in the input. The global loops of `match` and
`replace` and the `split` of an unchanged `RegExp` run the matcher in a
native loop (`builtins/regexp_fast.rs`); the other paths take the steps
of the specification, with the captures instead of result arrays when
`exec` is the built-in one. Before the shapes of result arrays and `RegExp`
objects were kept in the realm, the literal row took 59 ms and `exec`
with groups 304 ms (the property definitions); before the shortcut of the
`flags` getter, a short `replace` took 233 ms. The remaining cost is
general: each match allocates its strings (V8 keeps one-character strings
in a cache, which the `match` row profits from), and each step of
`matchAll` makes a result array and an iterator result object through the
general property definition. Catastrophic backtracking
(`/(a*)*b/.test('a'.repeat(40))`) ends 0.05 ms after a deadline of 100 ms
(the "time limit" lines of `vm_bench`).

### Proxy

The `proxy:` rows of `vm_bench` (best of 5, release, against `node
--jitless`, 2026-10-17, M7 9a):

| Program | swb (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| 1M reads without a trap | 89.0 | 16.5 | 5.4x |
| 1M reads with a `get` trap | 201.1 | 27.5 | 7.3x |
| 1M writes with a `set` trap | 182.1 | 25.9 | 7.0x |
| 100k `Object.keys` with an `ownKeys` trap | 125.5 | 79.8 | 1.6x |
| 1M calls with an `apply` trap | 220.9 | 26.6 | 8.3x |

A read through a proxy leaves the heap's walk, opens a handle scope,
records the target, the handler and the key, reads the trap from the
handler (`[[Get]]` on the handler) and, with a trap, calls it through
re-entry (about 65 ns); V8 has native built-ins for the internal methods
of proxies. The trap names are atoms of the VM (reading them by name took
128 ns per read without a trap). A call through an `apply` trap makes the
argument array and is a tail call of the trap.

The other rows, before (ad32583) and after, each the best of two runs of
`vm_bench` alternating between the two builds: these moved by more than
3 %.

| Program | before (ms) | after (ms) | change |
|---|---|---|---|
| fib(27) | 62.1 | 66.9 | +7.7 % |
| sum 10M integers in a try | 135.9 | 142.0 | +4.5 % |
| new Error and read stack, 100k times | 323.9 | 335.6 | +3.6 % |
| 1M calls that read arguments | 560.0 | 578.3 | +3.3 % |
| 1M calls of new Function code | 89.7 | 98.1 | +9.4 % |
| regexp: test 300k times | 51.1 | 54.9 | +7.4 % |
| regexp: exec with groups 300k times | 194.8 | 223.6 | +14.8 % |
| throw TypeError 1M times | 439.4 | 420.4 | −4.3 % |
| iterator: take, drop, flatMap and reduce | 365.7 | 342.8 | −6.3 % |
| string: toLowerCase, toUpperCase 4M calls | 557.4 | 506.0 | −9.2 % |
| async: for await over an array of 100k values | 75.2 | 69.5 | −7.6 % |
| regexp: global replace, 1M matches in 3M units | 59.2 | 55.0 | −7.1 % |

Nine more rows were 3 to 6 % faster. The rows that move change from
build to build: in the builds of this work, the regular expression
rows `split` and `match` with `g` were 15 % slower in some and 5 %
faster in others, and `fib(27)` between 0 and +8 %. The same programs as
scripts of `swb-js` show no difference for `exec`, `split` and `match`,
and callgrind counts the same instructions within 1.2 % for `fib(22)`
and the `new Function` loop (+0.3 % for a mix of the `regexp`, property
and call programs), so the moves are effects of code placement, not of
work. The `exec` row also collects once more after the change (24 ms):
the realm has a few more objects, so the collections fall elsewhere.
The ordinary paths do one compare more per object of a prototype walk
(the kind of the record that the walk loads anyway) and one more lookup
of the object in a few runtime internal methods (`own_property`,
`define_own_property`).

### Weak collections

The `weakmap:` row of `vm_bench` (best of 5, release, 2026-10-18, M7 9b):
`set` and `get` of 100,000 object keys take 32.4 ms (`node --jitless`
10.3 ms, 3.1x; the `Map` row with integer keys: 21.2 ms and 8.8 ms). The
key is the handle of the object, hashed with the keyed hasher, in the
table of `Map`.

The collector without weak collections: the first marking phase has no
ephemeron check (the second phase is a separate instance of the drain),
and the drain no longer dispatches on the kind of an ordinary object or
an array (they have no payload to trace; with the four new kinds, the
match on the kind had added about 5 instructions per marked object).
Callgrind counts, before (3a0f0ec) and after: `Heap::collect` in a script that collects 2.25 million objects five times
2,600 → 2,284 million instructions (−12 %); in `heap_bench` 3,154 → 2,918
million (−7.5 %). The pause of `heap_bench` for one million reachable
objects is 16.7 to 17.1 ms before and 17.7 to 18.1 ms after (three runs
each); the half-reachable case is the same (13.1 to 13.2 ms).

The rows of `vm_bench` that moved by more than 3 % (best of two runs
alternating between the two builds) all run the same number of
instructions within 0.5 % (callgrind, the programs as `swb-js` scripts):
`set: for-of` +12 % (+0.01 % instructions), `join 1M elements` +8 %
(−0.5 %), `toLowerCase, toUpperCase` +8 % (−0.5 %), `regexp: test` +10 %
(0.0 %), `forEach over 1M elements` +6 % (+0.1 %), `closure counter`
+4 % (0.0 %); others moved by 3 to 6 % in both directions. These are
effects of code placement.

### BigInt

`cargo run --release -p swb-js-text --example bigint_bench`
(`crates/js-text/examples/bigint_bench.rs`) times the arithmetic of
`js-text` alone (M7 10a; no script can make a `BigInt` before 10b), best
of 5 runs, with the work units of `bigint::cost` per nanosecond: the cost
model is calibrated so that a unit takes 0.3 to 1.3 ns (about 0.7 ns for
the quadratic loops; one unit is one step of the schoolbook
multiplication; the review of 10a measured each operation at one or two
limbs and at the limit). `node --jitless crates/js-text/examples/bigint_bench.js`
runs the same values in Node.js 22.11; its times include the
interpreter's dispatch of one operation (about 25 ns). 2026-10-18, same
machine:

| Case | swb | node --jitless |
|---|---|---|
| add, 1 limb | 14.9 ns | 39.8 ns |
| mul, 1 × 1 limb | 14.5 ns | 39.1 ns |
| div, 2 by 1 limb | 30.0 ns | 51.4 ns |
| toString(10), 1 limb | 44.9 ns | 53.2 ns |
| add, 10 limbs | 23.0 ns | 44.4 ns |
| mul, 10 × 10 limbs | 72.8 ns | 171.6 ns |
| div, 20 by 10 limbs | 224 ns | 310 ns |
| toString(10), 10 limbs | 556 ns | 723 ns |
| add, 1,000 limbs | 0.72 µs | 0.66 µs |
| mul, 1,000 × 1,000 limbs | 709 µs | 282 µs |
| div, 2,000 by 1,000 limbs | 728 µs | 655 µs |
| toString(10), 1,000 limbs | 1.9 ms | 1.0 ms |

A result of one or two limbs is computed in 128-bit arithmetic. Most
paths give it a vector of exactly its limbs; two reserve one limb more:
`from_f64` of a double from 2^53 to 2^64, and a left shift (`x << 32n`
of a 1-limb value holds 16 bytes). The heap charges the reserved bytes.
The division of two limbs by one (all single-limb divisions,
`toString`, the quotient estimate of Algorithm D)
multiplies by a precomputed reciprocal (Möller and Granlund 2011); the
reciprocals of the radix powers of `toString` are constants, and a
1-limb value prints its digits directly (before both, `toString(10)` of a
1-limb value took 88 ns). V8's multiplication is faster from about 100
limbs on (Karatsuba and beyond).

The size limit (ADR 0026 sections 7 and 15): the slowest operations on
values of 2^18 bits (4,096 limbs):

| Case | swb | node (with JIT) |
|---|---|---|
| `*`, two values of 2^17 bits | 3.0 ms | 0.56 ms |
| `/`, 2^18 bits by 2^17 bits | 3.1 ms | 1.9 ms |
| `toString()` (radix 10; radixes 3 and 36 the same) | 32.2 ms | 8.5 ms |
| `toString(2)` | 0.33 ms | |
| `BigInt` of the decimal text (78,914 digits) | 3.0 ms | |
| `3n ** 165394n` (2^18 bits) | 4.0 ms | |
| `x ** 7n`, x of 2^18 / 7 bits | 4.4 ms | |
| `^` of two values at the limit | 7.8 µs | |
| `BigInt.asUintN(2 ** 18, -x)` | 2.4 µs | |
| `x << (1n << 40n)`, `3n ** (2n ** 64n - 1n)` (errors at once) | 40 to 50 ns | |

With 2^19 bits `toString()` took 126 ms, more than the 100 ms that one
operation may take; so the limit is 2^18. Chromium 148 prints a value of
a million bits in 36 ms (`tools/probes/js-bigint.json`).

`BigInt` in the language (M7 10b). The `bigint:` rows of `vm_bench`
(best of 5, release, against `node --jitless`, 2026-10-18):

| Program | swb | node --jitless |
|---|---|---|
| 1M steps `s = (s * c + i) % m` on 64-bit values | 280 ms | 80 ms |
| 100k int64 joins and splits (`<<`, `\|`, `asIntN`, `&`, `>>`, `Number`) | 80 ms | 11 ms |

An operation on one-limb values costs about 70 ns in a loop: the library
call (15 to 30 ns), `ToNumeric`, the time charge, the handle scope of the
general path and the allocation of the result (the library grows the
result vector, `RawVec::finish_grow`, and `malloc`/`free` are about a
third of the instructions). The loops of the time limit: endless loops
of the slowest operations on values at the limit (`*`, `/`, `%`,
`toString` in radixes 10 and 36, powers, `BigInt` of a 65,536-digit hex
text, shifts, bitwise operators, `asUintN`, `==` with a long text,
`toLocaleString`, `console.log`) end 2 to 10 ms after `swb-js
--time-limit 200` (process start included); `BigInt` of a text of 50
million digits and `<` with it, 39 ms after. The 165 error paths that
the review of 10b tried with a value at the limit in the message (`big
in big`, `Object.create(big)`, `[1, 2].sort(big)` and others) end 4 to
37 ms after `--time-limit 300`, since the message text is charged
(`Promise.all(big)` 130 ms after: collector pauses for the rejected
promises that the loop keeps, also with a Number). The countdown became
a `Cell` for that, with no cost (callgrind: a global `sum` loop −0.8 %,
`fib(20)` −0.3 % instructions).

The rows of `vm_bench` before (7ee436a) and after, best of two runs
alternating between the two builds: the number rows did not get slower
(`sum 10M integers` 118.6 → 107.3 ms, `in a try` 136.3 → 126.2,
`try-finally` 196.3 → 184.5, `fib(27)` 65.7 → 63.2, `o.x = o.x + o.y`
364.8 → 365.7). Callgrind (the programs as `swb-js` scripts): `sum 10M
integers` −5.2 % instructions, `fib(27)` +0.3 %, `array: filter`
+0.7 % (`Elements::next_index`, which 10b did not change: placement of
inlined code after the new object kind). A first version had the integer
`++` store its result after the match with the general path, three
instructions more per `i++` (+1.0 % on `sum 10M integers`); the integer
arms of `Inc` and `Dec` now store directly. Rows that moved by more than
3 % without a number path: the async rows +4 to +7 % (callgrind of
`for await over an array`: +1.0 % instructions, all in `Shape::find` of
the global object, which has one property more, `BigInt`), `regexp: test`
−15 %, `set: for-of` −11 %, `toLowerCase, toUpperCase` +4 %, `JSON.parse`
+5 %: code placement.

### ArrayBuffer and DataView

The `dataview:` and `arraybuffer:` rows of `vm_bench` (best of 5,
release, 2026-10-18, M7 11a; the interpreter is unchanged, so the other
rows are not measured again):

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| dataview: 1M getInt32 reads | 121.1 | 23.2 | 5.2x |
| dataview: 1M setUint32 writes | 96.5 | 24.1 | 4.0x |
| arraybuffer: 100k new ArrayBuffer(256) and slice | 59.6 | 68.0 | 0.9x |

A read or write allocates nothing (a 32-bit integer is a `Value::Int`);
most of the time is the call of a native method, which costs about as
much as `Math.abs` (a `getInt32` call takes about 24 ns more than a
`Math.abs` call in the same loop; V8's `DataView` methods are
compiled builtins). Large buffers: 40 allocations of 64 MiB take 271 ms
(`node --jitless` 21 ms: V8 maps zeroed pages lazily, swb zero-fills
fallibly and touches every page), 40 `slice`s of 64 MiB 355 ms (Node.js
307 ms). Endless loops of 64 MiB and 256 MiB allocations, slices,
transfers and resizes end within 21 ms of a 200 ms time limit (process
start included).

### Typed arrays

The `typed:` rows of `vm_bench` and the `array:` rows that do the same
with an `Array` (best of 5, release, 2026-10-18, M7 11b; the arrays are
globals, as in the `for loop over 1M elements` row):

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| typed: sum a Float64Array of 1M elements | 177.6 | 21.0 | 8.5x |
| for loop over 1M elements (an `Array`) | 127.2 | 16.5 | 7.7x |
| typed: fill a Uint8Array of 1M elements | 63.2 | 13.0 | 4.9x |
| array: fill an array of 1M elements | 65.0 | 14.5 | 4.5x |
| typed: Int32Array read-modify-write, 1M times | 137.0 | 22.7 | 6.0x |
| array: read-modify-write, 1M times | 137.1 | 23.4 | 5.9x |
| typed: 100k new Uint8Array(64) and subarray | 50.9 | 24.9 | 2.0x |

A read `ta[i]` takes the element in `get_with_receiver` (out of line,
with the slots of the array passed along), a write of a `Value::Int` to
an integer type stores its low bits without a conversion of a double,
and the element bytes are read and written with fixed-size loads and
stores (a first version with `copy_from_slice` and the conversions of
`DataView` took 1.50 G instructions for the read-modify-write program
against 1.24 G for the `Array`; now 1.35 G). `ta.length` reads the
length without the call when the getter is the built-in one; it still
walks two prototypes to find the accessor (`Float64Array.prototype`,
`%TypedArray%.prototype`), so the sum loop with `i < f.length` is slower
than the `Array` loop, whose `length` is an own property (inline caches,
M7 feature 13).

The other paths did not get slower: callgrind (instructions, the
programs as `swb-js` scripts with the loops in a function) against
cc701dd: an `Array` element read loop (1M appends, then 3M reads with
`arr.length`) +0.7 %, an element write loop +0.7 %, the `Array`
read-modify-write loop +0.7 %, `o.x = o.x + o.y` 5M times +0.3 %. The
walks of `[[Get]]`, `[[Set]]` and `[[HasProperty]]` test proxies and typed
arrays with one comparison (adjacent variants of `ObjectKind`), handle
them out of line, and `[[Set]]` keeps the fast path of an own property in
a short function; a first version that tested the kind in
`own_property_of` and re-wrapped its result cost +7.7 % on the `o.x`
row.

The methods of `%TypedArray%.prototype` (best of 5, release,
2026-10-18, M7 11c; the Node.js column is `node --jitless`, v22.11):

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| typed: default sort of a Float64Array of 1M random values (a `slice` and `sort`) | 28.4 | 73.7 | 0.4x |
| typed: indexOf over a 1M Int32Array, 20 searches | 4.4 | 4.3 | 1.0x |
| typed: map with a callback over 1M elements | 104.5 | 8.3 | 12.6x |
| typed: toBase64 of 16 MiB | 7.6 | 3.0 (`Buffer.from(...).toString('base64')`; Node.js 22 has no `toBase64`) | 2.5x |

The default sort turns the elements into 32-bit or 64-bit keys whose
unsigned order is the numeric order, sorts runs of 16,384 keys with the
standard library's `sort_unstable` and merges them (a charge of the time countdown
between the chunks); the one-byte types, and the two-byte types from
262,144 elements, are counted into a table (below that the key path is
faster: clearing and scanning the 65,536 counters costs 80 to 130 µs per
sort; 20,000 sorts of 8 elements of a `Uint16Array` took 1.65 s and take
13 ms with keys). The NaNs of the keys path sit in the tail of the key
vector, so a default sort of a `Float64Array` needs 2 x 8 bytes per
element and no more. The searches compare typed chunks of the buffer
without making a value (the first version compared a `RawValue` per
element and took 74.9 ms for the `indexOf` row; typed loops that the compiler vectorizes
took it to 4.4 ms). The callback methods cost a call per element, as
`Array.prototype.map` does (the `array:` rows above, 10 to 12 times
`node --jitless`; feature 13). No interpreter or property path changed
in 11c: the other rows of `vm_bench` are within noise of a build of
788905a measured in the same session (for example `o.x = o.x + o.y`
384.0 → 378.4 ms, `array: read-modify-write` 143.7 → 144.3 ms, `typed:
sum` 184.7 → 189.3 ms).

### Date

The `date:` rows of `vm_bench` (best of 5, release, 2026-10-18, M7 12a;
both engines in the zone of the machine, Europe/Zagreb; the Node.js
column is `node --jitless`, v22.11):

| Program | swb-js (ms) | node --jitless (ms) | ratio |
|---|---|---|---|
| `new Date(t).getFullYear()`, 1M times | 304.8 | 112.5 | 2.7x |
| `new Date(t).getUTCFullYear()`, 1M times | 278.7 | 75.3 | 3.7x |
| `new Date(y, m, d)`, 1M times | 406.5 | 157.0 | 2.6x |
| `Date.now()`, 1M times | 145.9 | 44.8 | 3.3x |
| `toISOString`, 1M times | 385.3 | 425.1 | 0.9x |
| `toString`, 1M times | 981.6 | 587.4 | 1.7x |
| `Date.parse` of an ISO string, 1M times | 174.7 | 154.3 | 1.1x |
| `Date.parse` of a local time string, 1M times | 219.2 | 200.9 | 1.1x |

The local getter costs about as much as the UTC one (30 ns more): the
offset of a UTC time is a binary search in `jiff`'s transitions. The cost
of the rows without a zone is the call, the object and the property
lookup (`new Date` and `Date.now` are two to three times `node
--jitless`, like other calls: feature 13). `toString` allocates the
abbreviation of the zone and the text (12b: a table of names). The row `new Date(y, m, d)` includes `UTC(t)`: one
`jiff` lookup of a local time. No interpreter path changed in 12a; the
new object kind adds one arm to the matches of `ObjectKind`.

Hostile cases (`date_hostile.rs`, debug build): the exact parsers stop at
the first wrong unit; the readers of the other forms (12b) look at each
unit at most once and the units are charged against the time limit, so
loops of parses of 1 M-unit texts and of every string form end within the
slack of a 300 ms deadline.
`swb-js` grows by 310 KB (4.35 MB to 4.66 MB stripped) with `jiff`
(ADR 0027).

12b (2026-10-21; best of 3, release, `swb-js` shell, zone Europe/Berlin,
a build of 17646c1 (12a) against the build of 12b, same session, 1M
calls): `toString` 551 ms before, 593 ms after (+8%: the text is 20 to
30 bytes longer; the name is a `&'static str` from a table, no
allocation, and the saving flag of a time from 1970 to 2038-01-19 costs
no second lookup; outside that range it costs the equivalent year and
one more `jiff` lookup: 616 ms for a date in 1800). `toDateString` no
longer computes the zone name. `Date.parse` (the exact form before, the
written forms after): `Jan 1 2000 5:06 PM EST` 285 ms (a form that 12a
rejected in 148 ms), `7/1/2024, 1:05:09 PM` 335 ms, `2024-07-01
17:06:07` 347 ms (153 ms before: NaN), `Mon, 01 Jul 2024 11:05:09 GMT`
195 ms (185 ms before, the exact form for `toUTCString`), the ISO form
`2024-07-01T17:06:07Z` 195 ms (179 ms), a text of words 219 ms (NaN in
150 ms before). A text of 10 M units of free text before a date: 29 ms;
50 M units of one word after a date: 29 ms; 100 M digits: 138 ms (15 ms
before): one pass, no memory grows. The zone name of a zone without a
CLDR name builds the text `GMT+01:00` for each call (one allocation).
`swb-js` grows by 56 KB stripped (4,660,272 to 4,715,872 bytes): 19 KB
of CLDR data, the table of names and the two readers. `vm_bench`, same
session, Europe/Zagreb: `toString` 659.1 ms, `Date.parse` of a local
time string 215.2 ms, of an ISO string 171.1 ms.

### Inline caches (M7 13a)

The monomorphic caches of the property sites, the global cache and the
literal shapes (ADR 0026 section 15). `vm_bench`, best of 5 within a run
and best of two runs, the base build (e9badd9) and 13a alternated in one
session, release, same machine; the Node.js column is `node --jitless`
v22.11 from the same session:

| Program | base (ms) | 13a (ms) | 13a / base | node --jitless (ms) | 13a / node |
|---|---|---|---|---|---|
| fib(27) | 63.0 | 42.4 | 0.67 | 10.6 | 4.0x |
| o.x = o.x + o.y, 5M times | 367.3 | 134.6 | 0.37 | 74.7 | 1.8x |
| closure counter 1M calls | 63.8 | 63.0 | 0.99 | 19.9 | 3.2x |
| 1M small objects | 239.1 | 76.0 | 0.32 | 22.3 | 3.4x |
| for loop over 1M elements | 123.9 | 64.6 | 0.52 | 16.3 | 4.0x |
| typed: sum a Float64Array of 1M elements | 181.5 | 87.9 | 0.48 | 22.3 | 3.9x |
| array: read-modify-write, 1M times | 132.5 | 72.5 | 0.55 | 24.2 | 3.0x |
| proxy: 1M reads without a trap | 95.6 | 90.3 | 0.94 | 17.0 | 5.3x |

The geometric mean of 13a / base over all 95 programs is 0.86. The rows
that gain most read globals (`fib`, the loops over the global arrays
`arr`, `f`, `b`), properties of one shape (`o.x`), `length` of arrays
and typed arrays, or make literals (`1M small objects`: the object is
made in its final shape, then the slots are written). The closure row
has no property access. No row became slower beyond noise: the rows that
were 3 to 8 % slower in one run were not in the other, and their
instruction counts (callgrind) are lower or equal; a write through a
proxy with a `set` trap costs about 90 instructions more (2.8 % of the
3,200 of the trap call: the checks of the entry before the generic
path). Under callgrind, `o.x = o.x + o.y` takes 645 instead of 1,264
instructions per iteration.

The cost is in the compile: every access has a site of its own (8 bytes
for its key) and every global access a site besides its name constant.
The BBC scripts (`swb-js bench-compile`, alternated four times) parse
and compile in 178 ms instead of 175 ms (+2 %), and their code objects
take 29.0 MB instead of 27.9 MB (+3.7 %). A function's cache table (28
bytes per site) exists only after the function ran.

### Call paths (M7 13b)

The frame setup and return of script calls, the binding of `this`, the
`gc_due` check, the handle scope of native calls, the 8-byte tag of
`Value` and the arguments object templates (ADR 0026 section 15).
`vm_bench`, best of 5 within a run and best of two runs, the base build
(bfe3560) and 13b alternated in one session, release, same machine; the
Node.js column is `node --jitless` v22.11 from `just jsbench` of the same
session. Instructions per call (or per loop iteration) from callgrind on
the same programs in the `swb-js` shell, the start-up subtracted:

| Program | base (ms) | 13b (ms) | 13b / base | node --jitless (ms) | 13b / node | instructions base → 13b |
|---|---|---|---|---|---|---|
| fib(27) | 42.6 | 29.8 | 0.70 | 10.7 | 2.8x | 1,089 → 903 per call |
| closure counter 1M calls | 64.2 | 47.4 | 0.74 | 20.2 | 2.3x | 1,149 → 995 |
| 1M calls that read arguments | 513.4 | 214.1 | 0.42 | 44.1 | 4.9x | 7,414 → 2,940 |
| 1M calls that write mapped arguments | 506.7 | 212.2 | 0.42 | 59.9 | 3.5x | 7,358 → 2,948 |
| 1M calls of new Function code | 63.7 | 45.1 | 0.71 | 17.4 | 2.5x | 1,146 → 934 |
| date: Date.now(), 1M times | 83.2 | 80.2 | 0.96 | 39.9 | 2.0x | 1,259 → 1,026 |
| dataview: 1M getInt32 reads | 87.4 | 84.6 | 0.97 | 23.2 | 3.6x | 1,494 → 1,320 |
| string: slice and charCodeAt 1M calls | 266.9 | 232.3 | 0.87 | 36.3 | 6.4x | 3,748 → 3,549 |
| array: 1M push, then 1M pop | 136.0 | 107.1 | 0.79 | 40.4 | 2.7x | 1,358 → 1,212 per call |
| async: 100k calls of an async function | 20.7 | 19.9 | 0.96 | 3.5 | 5.4x | 2,967 → 2,765 |

The geometric mean of 13b / base over all 95 programs is 0.85; against
`node --jitless` it is 2.5x (22 programs at 5x or more). No row became
slower beyond noise: three rows were 2 to 3 % slower in one comparison
(the default `sort` of 100k integers, 300k evaluations of a regular
expression literal, `indexOf` over an `Int32Array`); the first two run 4
to 5 % fewer instructions under callgrind, and the third takes 4 ms. The
call of a native costs about 100 instructions now; the rows of natives
are dominated by their bodies (`getInt32` about 300 instructions, the
system clock of `Date.now` about 200). The BBC scripts compile as before
(181 to 183 ms, 28.9 MB of code; the compiler is unchanged).

Layout of the interpreter loop: five builds with other alignments of
functions, loops and jump targets moved `fib(27)` between 29.5 and
30.4 ms and six other programs by at most 2 %; a build without the rare
instructions in its `match` (35 KB instead of 109 KB of machine code)
was 3 to 7 % slower. The loop is not sensitive to its layout on this
build.

### Callbacks from natives (M7 13c)

Native loops for the array and typed-array callback methods, `sort` with
a comparator and `replace` with a function; iterator results in one
shape; `for`-`of` over generators, String and `RegExp` String Iterators
without result objects (ADR 0026 section 15). `vm_bench`, best of 5
within a run and best of two runs, the base build (43e5f3e) and 13c
alternated in one session, release, same machine (other jobs ran on the
machine during part of the session); the Node.js column is
`node --jitless` v22.11 from `just jsbench` of the same session:

| Program | base (ms) | 13c (ms) | 13c / base | node --jitless (ms) | 13c / node |
|---|---|---|---|---|---|
| forEach over 1M elements | 66.3 | 50.9 | 0.77 | 11.0 | 4.6x |
| array: reduce of 100k elements, 10 times | 70.8 | 49.3 | 0.70 | 8.3 | 5.9x |
| array: filter of 100k elements, 10 times | 77.0 | 56.8 | 0.74 | 11.2 | 5.1x |
| typed: map with a callback over 1M elements | 82.3 | 69.5 | 0.84 | 8.4 | 8.3x |
| array: sort 100k integers with (a, b) => a - b | 89.4 | 80.0 | 0.89 | 23.4 | 3.4x |
| regexp: global replace with a function, 1M matches | 208.9 | 208.9 | 1.00 | 48.7 | 4.3x |
| regexp: matchAll, 300k matches | 149.6 | 87.6 | 0.59 | 11.2 | 7.8x |
| iterator: Iterator.from(user iterator).map().toArray() of 100k, 5 times | 139.0 | 139.9 | 1.01 | 24.9 | 5.6x |
| iterator: take, drop, flatMap and reduce over 100k, 5 times | 264.3 | 266.0 | 1.01 | 50.3 | 5.3x |
| generator: for-of over 1M yielded values | 265.6 | 68.5 | 0.26 | 46.1 | 1.5x |
| map: for-of over 100k entries, 5 times | 195.6 | 191.4 | 0.98 | 42.9 | 4.5x |
| proxy: 1M reads with a get trap | 134.5 | 143.1 | 1.06 | 27.8 | 5.1x |
| promise: 100k Promise.resolve(i).then | 63.7 | 64.2 | 1.01 | 9.0 | 7.1x |
| async: for await over an async generator of 100k values | 66.2 | 57.5 | 0.87 | 15.4 | 3.7x |

Instructions (callgrind, `swb-js` shell): `forEach` with an empty
callback 1,397 → 908 per element; a `for`-`of` step over a generator
4,835 → 1,226; `replace` with a function about 240 fewer per match (the
match string, its captures and the result string dominate). The
geometric mean of 13c / base over all 95 programs is 0.97; against
`node --jitless` 2.35x (21 programs at 5x or more). The rows that were
3 to 7 % slower in one comparison and ran again: the iterator helper rows
whose helpers call script functions (`values().map().filter()` 4 to 6 %,
`for`-`of` over `map().filter()` 2 to 5 %; 1 % more instructions, the
re-entry path) and `global replace with $1` (2 to 5 %); others that this
feature does not touch (`toBase64` of 16 MiB, the default sort of a
`Float64Array`, `sum 10M integers in a try`) showed the same spread with
the same instruction counts (layout and memory effects). The proxy row
was 1.01 to 1.06 in three comparisons; its path is the base path.

Measured and dropped: the proxy `get` trap as a native loop (133 →
181 ms), the iterator consumers as native loops (`take, drop, flatMap,
reduce` 272 → 299 ms at 1 % more instructions, 70 times more
instruction cache misses in cachegrind), the promise job queue as one
loop (`then` 64 ms both, 100k `await`s 10 % slower).

### Strings, collections, arrays and numbers (M7 13d)

The table of one-unit strings, the cache of method reads on primitives,
the local fixes of the string methods, the hash kept in string keys, the
fast path of `toFixed` and the start offset of dense arrays (ADR 0026
section 15). `vm_bench`, best of 5 within a run
and best of two runs, the base build (d36be4f with the new rows) and 13d
alternated in one session, release, same machine (other jobs ran on it,
load average about 4); the Node.js column is `node --jitless` v22.11 from
`just jsbench` of the same session:

| Program | base (ms) | 13d (ms) | 13d / base | node --jitless (ms) | 13d / node |
|---|---|---|---|---|---|
| string: for-of over 1M code units | 68.7 | 34.2 | 0.50 | 22.3 | 1.5x |
| string: charAt, s[i] and at over 1M units | 377.4 | 152.6 | 0.40 | 53.5 | 2.9x |
| string: split into 1M one-unit pieces | 35.4 | 12.5 | 0.35 | 1.2 | 10.4x |
| regexp: match with g, 1M matches | 118.7 | 65.3 | 0.55 | 15.3 | 4.3x |
| regexp: matchAll, 300k matches | 88.1 | 66.6 | 0.76 | 10.1 | 6.6x |
| regexp: global replace with $1, 1M matches | 213.3 | 138.2 | 0.65 | 78.4 | 1.8x |
| regexp: global replace with a function, 1M matches | 206.9 | 139.6 | 0.67 | 50.2 | 2.8x |
| string: slice and charCodeAt 1M calls | 235.0 | 168.0 | 0.71 | 36.7 | 4.6x |
| string: replace, trim, padStart 300k calls | 144.0 | 92.4 | 0.64 | 26.8 | 3.4x |
| string: toLowerCase, toUpperCase 4M calls on 10 units | 477.5 | 279.2 | 0.58 | 93.7 | 3.0x |
| string: split 100k times into 8 pieces | 17.8 | 13.4 | 0.75 | 3.9 | 3.4x |
| string: indexOf 1M calls | 185.9 | 111.1 | 0.60 | 45.9 | 2.4x |
| string: 20k appends of 'ab' | 2.1 | 2.0 | 0.95 | 0.3 | 6.7x |
| map: set and get of 100k string keys | 21.8 | 17.0 | 0.78 | 12.1 | 1.4x |
| map: 1M set and get on 1,000 string keys | 74.1 | 63.7 | 0.86 | 25.0 | 2.5x |
| number: toFixed(2), 1M calls | 280.0 | 121.8 | 0.43 | 90.4 | 1.3x |
| array: shift all of 100k elements | 3500.8 | 11.4 | 0.00 | 512.8 | 0.0x |

Instructions per iteration (callgrind, `swb-js` shell, start-up
subtracted), base → 13d: `slice` and `charCodeAt` 3,620 → 2,554;
`replace`/`trim`/`padStart` 9,147 → 5,851; four case conversions 7,621 →
5,727; `split` into 8 pieces 3,057 → 2,386; two `indexOf` 3,645 → 2,724;
`toFixed(2)` 5,615 → 2,229; a `Map` `set` and `get` with a string key
2,962 → 2,517; 20k appends of `'ab'` 1,566 → 1,547 (unchanged).

The geometric mean of 13d / base over all 102 programs (95 of 13c and 7
new rows) is 0.86; against `node --jitless` it is 2.21x (17 programs at
5x or more; 2.35x and 21 at 13c). These numbers include the integer
form on the double paths of the bitwise operators, which the review
removed: it made the integer paths of `|`, `&`, `^` and the shifts 25 %
slower (`array: read-modify-write` 1.10, `s = i | 0` over 8M iterations
110 → 138 ms) for a gain of 1 to 3 % (ADR 0026 section 15). After the
removal, `array: read-modify-write` is 61.1 ms (base 61.4), the
`Int32Array` read-modify-write 70.9 to 73.6 ms (base 72.7 to 73.1) and
the default `sort` of 100k integers 17.6 ms (base 17.5). The default sort
of a `Float64Array` (1.09 in one run) and `toBase64` of 16 MiB (1.17 in
the first run, 1.02 in the second) are noise.

Dropped or kept as is: the 20k appends (1.7 ms, 6.7x): the cost is the
allocation of a new leaf for each append; the right fix is a mutable
leaf or an inline small string (backlog). `toFixed` is 1.3x Node.js now
(290 → 121 ns).

Memory: `JsString` stays 40 bytes (slot 48): the cached hash is in the
padding. An object stays 88 bytes (slot 96): the start offset and the
count of non-holes share the 8 bytes after the vector. Compile time and
code size of the BBC scripts are unchanged (179 ms, 28.9 MB).

### Compiler and memory (M7 13e)

The elision of temporal-dead-zone checks, the source text of scripts with
few wide units, and array patterns without an Array Iterator (ADR 0026
sections 4 and 15). `vm_bench`, best of 5 within a run and best of two
runs, the base build (409c2f1 with the new rows) and 13e alternated in
one session, release, same machine; the Node.js column is `node
--jitless` v22.11 from `just jsbench` of the same session:

| Program | base (ms) | 13e (ms) | 13e / base | node --jitless (ms) | 13e / node |
|---|---|---|---|---|---|
| let/const: locals in a loop, 10M iterations | 169.3 | 168.5 | 1.00 | 132.0 | 1.3x |
| let/const: three captured constants read in a closure loop, 5M iterations | 138.2 | 127.3 | 0.92 | 77.7 | 1.6x |
| let/const: a closure called 3M times that reads a constant | 150.0 | 149.5 | 1.00 | 54.1 | 2.8x |
| destructuring: for (const [k, v] of map), 300k entries | 136.2 | 65.5 | 0.48 | 48.2 | 1.4x |
| destructuring: const [a, b] = pair, 1M times | 287.5 | 51.7 | 0.18 | 75.7 | 0.7x |
| destructuring: function f([a, b]), 1M calls | 350.7 | 90.1 | 0.26 | 90.0 | 1.0x |
| map: for-of over 100k entries, 5 times | 185.8 | 66.8 | 0.36 | 44.5 | 1.5x |

The geometric mean of 13e / base over all 108 rows is 0.957; without the
seven rows above, 1.002 (101 rows). The integer rows (`sum 10M integers`
1.01, `fib(27)` 1.02, `array: read-modify-write` 1.00) are unchanged,
and A/B runs of single rows (three alternations) agree within 2 %.
Against `node --jitless`, the pair destructuring is now faster than
Node.js (0.7x). The `for (const [k, v] of map)` row includes the
construction of the map. Layout noise: the rows `sum 10M integers in a
try` (1.07), `closure counter` (1.05) and a few others move by up to 7 %
in either direction between builds that differ in code that they do not
run (callgrind: equal instruction counts).

Measured and dropped:

- Charging the real size of the source text in the heap accounting of the
  script's code (`SourceText::byte_size`): it halves the accounted
  size for Latin-1 scripts, so the first collection of some rows moved
  (`toLowerCase` row 275 → 325 ms: one collection more; the instruction
  counts are equal), a pacing effect, not a cost of the change. The
  accounting stays at two bytes per unit (an upper bound).
- Boxing the cache of array patterns in `Vm` (one pointer in place of the
  cache): no effect on the rows; one build of that variant had `1M small
  objects` at 106 ms against 79 (layout); the plain `Option` has 83.
- The elision of the marker for a captured binding whose references all
  lost the check (one store per scope entry): not built.

Memory, the 60 BBC scripts (`swb-js bench-compile out/bbc-js`; the kept
source text is `source_text_bytes`): the kept text 4.71 MB → 3.54 MB
(the 7 scripts with 1 to 130 wide units took two bytes per unit: 1.18 M
units, 2.35 MB; now one byte per unit and 8 bytes per wide unit). The
code objects: 28.95 MB → 28.77 MB (-0.6 %) from the dead-zone checks that
are gone (this figure includes the source text at two bytes per unit,
see above). Parse and compile 176 to 179 ms before and after; peak
resident memory 30.3 to 31.1 MiB before, 30.0 to 30.4 MiB after. Ars
Technica scripts (24): code 10.11 → 10.08 MB, compile 58.6 → 59 ms.

For the decision on lazy compilation (13f), the numbers of the scripts:
BBC 16,653 functions (3.54 MB of text) in 28.8 MB of code objects, of
which 7.1 MB is the accounting of the source text, so about 21.7 MB for
the code (1.3 KB per function); parse with scope analysis 75 ms of the
176 ms, code generation and the objects 100 ms. Ars Technica: 5,843
functions in 10.08 MB (2.5 MB of that is the accounting of the source
text), parse 26 ms of 59 ms. The share of functions that never run was
not measured: the shell cannot run the page scripts (27 of the 84 stop
at a missing browser object).

Lazy compilation came with M20 step 3b (ADR 0054). Code bytes at the
compile of the scripts, all at once against with stubs (`swb-js
bench-compile --check-lazy`): YouTube 103.4 → 45.2 MiB, BBC 37.6 → 10.7,
Ars Technica 31.9 → 15.3, GitHub 33.2 → 3.9, Wikipedia 8.9 → 3.2. On the
YouTube page the code at the level is 37.9 MiB instead of 79.5 MiB.
Loads (`swb --headless --replay fixtures/js/NAME --test-fonts --js
--virtual-time --dump-boxes FILE URL`, best of 5, 2026-12-10, one binary
with and without stubs): YouTube 1,539 → 1,352 ms (real time, `--settle-ms
0`), BBC 363 → 358, Ars Technica 647 → 666, GitHub 581 → 608, OSM 199 →
189, 1.FM 136 → 151, Wikipedia 99 → 95, videojs 133 → 126,
super-on-and-off-road 34 → 25, Craigslist posting 2,429 → 2,435. The
cost is the second parse of each function at its first call: `vm_bench`
programs do not change (geometric mean 1.003), but a generated script
whose 29,197 functions all run takes 348 ms instead of 199 ms.

### Engine fast paths for the Craigslist page (M8 11a)

Element reads past the end, `split`, plain arrays in `concat`, `slice`,
`filter` and `ArraySpeciesCreate`, `filter(Boolean)`, small arrays,
function shapes and the mark bits of the collector (ADR 0026 section
16). The page runs its legacy path in swb (no `SharedWorker`, no `Intl`:
ES5 bundles and the formatjs polyfill), whose locale matcher dominates.
Release build, `swb --headless --js --test-fonts --now 1792697265000
--virtual-time --settle-ms 1500 --replay fixtures/js/craigslist-posting`,
Intel Core i5-13500, other jobs on the machine (load average 4 to 15);
the task time comes from a diagnostic build with a raised time limit:

| Measure | d3ef56c | 11a |
|---|---|---|
| `browsePostings` task (median of 5) | 5.66 s | 3.97 s |
| Process, `load` and 1.5 s of virtual time (median of 5) | 5.81 s (time limit raised; with the 5 s limit the task stops) | 4.05 s (normal build) |
| Instructions (callgrind, whole process) | 72.1 G | 47.8 G |
| Collections in the task, their pause | 15, 665 ms | 15, 508 to 535 ms |
| Script heap at `load` | 126 MB (diagnostic build; 97 MB when the limit stops the task) | 181 MB |
| The task with jemalloc preloaded (`LD_PRELOAD`, a measurement only) | 4.68 s | 3.21 s |

The budget of ADR 0028 section 16 for this page is 3 × 1.217 s + 2 ms =
3.65 s (Chromium `--jitless` on the same path); 11a does not meet it
with glibc's allocator. The two heap sizes are not of the same work: at
d3ef56c the task stops at the limit or (diagnostic build) its run
differs in time and in the points of the collections. The heap estimate
counts the capacity of the object arena (free slots too); after the last
collection it is about 105 MB. The review found no data that 11a keeps
alive longer (the `split` cache holds at most about 2.5 MiB; the other
new tables hold handles that the collector does not trace). In the shell,
with the same work, peak RSS fell: a loop of the locale matcher's shape
88 → 69 MB, one million kept `split` results 656 → 390 MB, 500,000
closures 212 → 182 MB.

`vm_bench` row of the same shape (`array: 100k locale tag matches`):
swb-js 153 to 159 ms, `node --jitless` 50 ms (3.1x); the same program in
the shell took 405 ms at d3ef56c. Over the 108 other rows, two `just
jsbench` runs against the base run give geometric means of 0.991 and
0.998; the rows that moved by more than 5 % in one run moved the other
way or stayed in the other (`array: read-modify-write` 0.87 and 1.28,
the case conversions 1.30 and 1.04), and A/B runs of those programs in
the shell show no slowdown (the read-modify-write of 1,000 elements
1,000 times 42 → 31 ms, case conversions 412 → 300 ms, the mapped
arguments and the array pattern rows equal).

### Element writes and typed array reads (M25 step 3a)

The interpreter's `a[i] = v` and `a[0] = v` replace the value of a stored
element without the general `put_value`, and `a[i]` of a typed array reads
the element without the general `get_property` (ADR 0026 section 16; the idea
is from the swb-macos fork). Five new `vm_bench` rows, and the rows around
them, before and after on the same machine (`target/release/examples/vm_bench
--only ROW`, alternating before and after, three rounds each, best of the
best-of-5 of each run; the machine was busy with another agent's tests and
the orchestrator's `just check`, load average 3 to 8, and the numbers of
both sides moved by less than 1.5 % between rounds):

| Row | Before (ms) | After (ms) | After / before |
|---|---:|---:|---:|
| `array: a[i] = a[i] + 1` over 1M elements, 5 passes | 276.9 | 240.9 | 0.87 |
| `Uint8Array: a[i] = a[i] + 1` over 1M elements, 5 passes | 458.3 | 362.9 | 0.79 |
| `Float64Array: a[i] = a[i] * 1.5` over 1M elements, 5 passes | 460.6 | 380.6 | 0.83 |
| 4 x 4 matrix products in `Float32Array`s, 100k times | 552.0 | 462.7 | 0.84 |
| 4 x 4 matrix products in an array, `a[0] = v`, 100k times | 27.6 | 20.8 | 0.75 |
| `typed: sum a Float64Array of 1M elements` | 68.1 | 63.1 | 0.93 |
| `typed: fill a Uint8Array of 1M elements` | 28.6 | 24.2 | 0.85 |
| `for loop over 1M elements` (array reads, unchanged path) | 35.8 | 36.8 | 1.03 |
| `fib(27)`, `o.x = o.x + o.y` (controls) | 30.0, 116.3 | 30.1, 112.2 | 1.00, 0.96 |

The read of a typed array comes after the read of a dense array in the same
instruction (two separate `if`s), and its function is out of line
(`#[inline(never)]`): with `Option::or_else` in one expression, or the
function inlined, the plain array read loop took 10 % and 5 % more time
(36 to 40 ms), because the interpreter's big `match` is compiled
differently. What stays is a 2 to 4 % loss on that one row, which the typed
array and write rows pay back many times. Not run: the whole `just jsbench`
(the machine was not idle).

### Global allocator (M8 11a2)

jemalloc is the global allocator of `swb` and `swb-js` (ADR 0029; the
system allocator on Windows with MSVC). The `vm_bench` example sets it
too. Numbers, same machine and settings as above, medians of 5 to 7
interleaved runs; the table of the other candidates is in the ADR.

| Measure | glibc | jemalloc |
|---|---|---|
| Craigslist load (`--js ... --replay`) | 4.09 to 4.28 s | 3.34 to 3.47 s |
| Craigslist peak RSS | 221 MiB | 272 MiB |
| JS-off pipeline total: ars-technica / bbc / wikipedia / hacker-news | 42.2 / 27.5 / 39.0 / 5.7 ms | 39.2 / 25.0 / 34.5 / 5.1 ms |
| JS-off peak RSS: ars-technica / bbc / wikipedia / hacker-news / senko-net | 163 / 164 / 51 / 29 / 26 MiB | 221 / 216 / 87 / 63 / 61 MiB |
| `vm_bench` geomean (110 rows) | 1 | 0.937 |

`peak RSS` is `ru_maxrss` of the child after `wait4`. The hostile set
passes (the peaks of small pages are 50 to 100 MiB higher).

### `WindowProxy` and the split of the binding state (M9 feature 12a)

The global this value, `SiteCache::WindowProperty`, the split of `WebState`
(ADR 0031 section 5). `vm_bench`, best of 5 within a run and best of two
alternating runs, base bb4603e with the new rows, release, Intel Core i5-13500,
other jobs on the machine; with `--host-global` (a `Window` of 300 more
properties, behind a `WindowProxy` in the new build):

| Program | base (ms) | 12a (ms) | 12a / base |
|---|---|---|---|
| window: read of `window.x`, 5M times | 166.8 | 79.6 | 0.48 |
| window: write of `window.x`, 5M times | 212.5 | 67.9 | 0.32 |
| window: call of `window.f()`, 3M times | 205.0 | 152.0 | 0.74 |
| window: `this` of a sloppy function, 3M calls | 120.3 | 126.0 | 1.05 (layout: instructions 0.996 in the shell) |
| global: 3 reads of globals per step, 5M steps | 146.6 | 143.0 | 0.98 |

Under callgrind, the row of global reads takes 16,559 M → 16,334 M
instructions (-1.4 %). The `window.x` rows got faster because the base has no
cache for them: a `Window` has a dictionary shape, so each read was a hash
lookup. The geometric
mean of 114 rows without `--host-global` is 1.0017. The rows that moved by more
than 3 % in both directions are spread (0.90 to 1.19); the largest,
`regexp: global replace, 1M matches in 3M units` 1.19 and `destructuring: for
(const [k, v] of map)` 1.08, execute the same instructions under callgrind
(5,833.36 M both, and 5,269 M against 5,278 M), which makes them layout.

Hot bindings under callgrind (`swb --headless --js`, 20,000 iterations of a
loop over global variables against an empty page, instructions per iteration;
the column "net" subtracts the 665 and 648 of the empty loop):

| Binding | base | 12a | iteration | net |
|---|---|---|---|---|
| `x = i` (the loop) | 665 | 648 | 0.975 | |
| `e.firstChild` | 1,354 | 1,318 | 0.974 | 0.972 |
| `e.getAttribute('id')` | 2,658 | 2,620 | 0.986 | 0.989 |
| `e.addEventListener('x', f)` | 2,778 | 2,794 | 1.006 | 1.016 |
| `document.getElementById('a')` | 2,624 | 2,650 | 1.010 | 1.022 |
| `e.style.color` | 6,732 | 6,759 | 1.004 | 1.007 |
| `e.children[0]` | 3,177 | 3,168 | 0.997 | 1.003 |
| `t.appendChild(n)` | 3,471 | 3,498 | 1.008 | 1.015 |
| `document` by name | 1,192 | 1,222 | 1.025 | 1.09 |
| `innerWidth` by name | 1,191 | 1,200 | 1.007 | 1.05 |
| `window.document` | 2,090 | 1,908 | 0.913 | 0.88 |
| `window.setTimeout` | 1,523 | 1,285 | 0.844 | 0.74 |

A native pays one load and one comparison at its entry (`Runtime::host_flag`)
and one load per use of `state.doc` (a `Box`). `needs_attention` lost the type
check of `host_data` (`Runtime::host_signal`, a cell of the runtime), which
pays for those. A getter by name has the proxy as its `this`, and the brand
check looks through it: about 45 instructions, which are all of the last
increase of `document.getElementById`.

The first version took a tuple of the two results in `glue::run` and a
`host_slot` that the compiler did not inline: 1.032 and 1.029 on `document`
and `getElementById`; `#[inline(always)]` and a cold `finish_slowly` removed that.

The pages (`--bench 3`, JavaScript on, callgrind, total instructions):
Hacker News 396.98 M → 396.84 M, senko.net 142.69 M → 142.70 M, Wikipedia
2,008.4 M → 2,008.3 M, BBC 4,909.8 M → 4,911.6 M, Ars Technica 7,761 M →
7,778 M (+0.2 %; one task reaches the time limit under callgrind in both).
Stages, normal runs,
minimum of three medians, ms, base → 12a: Hacker News parse 0.64 → 0.64,
stylesheets 0.38 → 0.37, style 1.46 → 1.42, layout 1.58 → 1.58, display list
0.13 → 0.13, raster 0.68 → 0.66; Ars Technica 3.04 → 3.01, 9.30 → 9.19,
23.26 → 23.14, 6.63 → 6.52, 0.50 → 0.51, 6.85 → 6.77.

The BBC page (median of 7, alternating, the command of "BBC with hydration"):
`load` 0.356 → 0.351 s, hydrated 2.890 → 2.831 s, 62 % of the budget of 4.60 s.
Peak RSS, JavaScript on, 500 ms after `load`, median of 3: Hacker News 67.1 →
67.0 MiB, Ars Technica 273.9 → 273.9 MiB, BBC 382.6 → 384.8 MiB.

### Scripts in frames (M9 feature 12b1)

Same-origin frame documents as documents of the page's runtime (ADR 0031 "Done
(feature 12b1)"). Release, callgrind, base 398c388.

The pages, `--bench 3`, JavaScript on, total instructions:

| Page | Base | New | Change |
|---|---|---|---|
| Hacker News | 396.75 M | 397.00 M | +0.06 % |
| senko.net | 142.64 M | 142.74 M | +0.07 % |
| Wikipedia | 2,009.1 M | 2,007.9 M | -0.06 % |
| BBC | 4,912.0 M | 4,909.4 M | -0.05 % |
| Ars Technica | 7,791 M | 7,612 M | -2.3 % |
| Craigslist posting | 2,909 M | 2,876 M | -1.1 % |

The last two vary from run to run under callgrind in both binaries, more than
any change here: an earlier run of Ars Technica gave +1.8 %, and four runs of
Craigslist with other jobs on the machine gave 2,910 to 3,821 M with the base
binary and 2,203 to 3,848 M with the new one. I did not find the cause of the
spread; so these two rows do not show a cost or a gain of the frames, and the
other four rows are the test of "one document pays what it paid". A native of a
runtime with several documents pays `switch_for_call` (about 45 instructions,
feature 12a), and a switch between documents two boxes. Its share of a run:
nothing on BBC and Ars Technica, whose scripts do not read a frame's window in
this run (no call of `switch_for_call`), 6,149 instructions on Craigslist, where
the storage frame has a realm.

A page of 1,000 `about:blank` frames (10×10 px) that no script touches, with a
10 ms interval; instructions per timer task and per `mouse_move` outside the
frames (differences of runs with 300 and 100 ticks, and with 300 and 0 moves):

| Page | Timer task, base → new | `mouse_move`, base → new |
|---|---|---|
| No frame | 8,824 → 8,266 (the difference of two totals: other runs gave 8,641 and 9,996, the noise of the method) | 50,865 → 51,645 |
| 1 frame | 12,082 → 13,668 | 47,987 → 46,792 |
| 1,000 frames | 854,364 → 859,347 | 921,410 → 925,537 |
| 1,000 frames after a script read every `contentWindow` (256 realms, 744 windows without a target) | 854,182 → 1,098,671 | 922,173 → 1,081,840 |

The walks of the frame tree in a turn of the event loop were there at base (lazy
images, refreshes, loads: about 850 instructions per frame). What grows with
realms is new and small: with a realm in the runtime, a turn looks for element
events and `fetch()` results of the frame documents (`has_pending_api_fetches`,
`deliver_frame_element_events`), about 240 instructions per frame. The task itself
costs what it touches: `run_task_in` lends the top-level document, and other
documents only at a switch.

The read of 1,000 `contentWindow`: 179 ms for 256 realms (0.7 ms each), and RSS
284 → 398 MiB (440 KiB per realm). 200 frames that each run a small script (`srcdoc`):
load 0.117 s → 0.316 s, RSS 88.6 → 198.1 MiB, all 200 ran.

The BBC page (median of 7, alternating, the command of "BBC with hydration"):
`load` 0.354 → 0.363 s, hydrated 2.869 → 2.842 s, 62 % of the budget of 4.60 s.
RSS 383.0 → 382.9 MiB. Peak RSS 500 ms after `load`, median of 3: Hacker News
65.5 → 65.9 MiB, Ars Technica 275.5 → 275.8 MiB.

### Nodes across documents and input in frames (M9 feature 12b2)

ADR 0031 "Done (feature 12b2)". Release, callgrind, base 8675211.

Hacker News, `--bench 3`, JavaScript on, three alternating runs: base 396.93,
396.93, 397.06 M, new 397.07, 396.91, 397.22 M (+0.036 %, -0.005 %, +0.041 %).

Hot bindings, the method of "Feature 12a" above (differences of 25,000 and 5,000
iterations; an empty loop costs about 650 instructions, included):

| Binding | Base | New | Ratio |
|---|---|---|---|
| `e.firstChild` | 1,396 | 1,399 | 1.003 |
| `e.getAttribute('id')` | 2,628 | 2,641 | 1.005 |
| `document.getElementById('a')` | 2,648 | 2,655 | 1.003 |
| `e.addEventListener('x', f)` | 2,793 | 2,793 | 1.000 |
| `e.style.color` | 6,720 | 6,714 | 0.999 |
| `e.children[0]` | 3,324 | 3,355 | 1.009 |
| `t.appendChild(n)`, same document | 3,549 | 3,482 | 0.981 |
| `t.insertBefore(n, null)`, same document | 3,593 | 3,522 | 0.980 |
| `document` by name | 1,220 | 1,227 | 1.006 |

An insertion of a node of the same document does not cost more. I did not look
for the cause of the decrease.

`vm_bench`, callgrind, one row each:

| Row | Base | New | Change |
|---|---|---|---|
| `promise: chain of 100k then` | 1,823.2 M | 1,830.7 M | +0.42 % |
| `promise: Promise.all of 100k values` | 4,504.0 M | 4,504.1 M | +0.00 % |
| `promise: 100k Promise.resolve(i).then` | 3,989.1 M | 3,993.5 M | +0.11 % |
| `async: 100k await in a loop` | 1,143.8 M | 1,148.4 M | +0.40 % |
| `async: 100k calls of an async function` | 1,284.9 M | 1,285.1 M | +0.01 % |

Two rows are above the target of 0.2 %. In the profile of the first, a reaction
job pays 11 more instructions in `Job::record` (5.5 M of the difference). The source
of that function and of what it calls did not change, and the new binary has a smaller
compilation of it that runs more instructions. A build with `Job::values` forced
inline gave the same counts. `run_jobs`, which has the code of this feature, adds
1.5 M, 3 instructions per job. I did not profile the `await` row. The runs
also vary: one base run of the first row gave 1,829.0 M.

`mouse_move` on a page without frames: JavaScript off 8,343 → 8,320 instructions
per move (differences of 2,500 and 500 moves). With JavaScript on, 5,000 moves
in one run: 339.55 → 339.54 M in all, and the function profiles show only other
inlining (`dispatch_event` in `run_task_in`, `events::data` in `Heap::generic`).
The difference of two runs gives 42,214 → 42,425 per move: this method has
a noise of a few hundred instructions at that size.

A move of a subtree of 100,000 children across documents (`d.body.appendChild`):
about 60 ms in the page's clock. The whole page with the build of the subtree 0.37 s
and 200 MiB peak RSS, against 0.02 s and 58 MiB without those nodes (three runs each).
A chain of 1,000,000 elements moved and moved back: about 1.3 s, 525 MiB (hostile
case `nodes-deep-subtree-moves-js-on`).

The BBC page (median of 7, alternating, the command of "BBC with hydration"):
`load` 0.353 → 0.352 s, hydrated 2.822 → 2.799 s, 61 % of the budget of 4.60 s,
RSS 378.9 → 385.1 MiB.

### The cross-origin `Window` and `Location` (M9 feature 13a)

ADR 0031 "Done (feature 13a)". Release, callgrind, base ff8d3da.

Hacker News, `--bench 3`, JavaScript on, three alternating runs: base 396.94, 396.96,
397.02 M, new 396.87, 397.24, 397.22 M (-0.018 %, +0.069 %, +0.052 %).

`vm_bench --host-global`, callgrind, one run each: `window: read of window.x`
9,134.37 → 9,134.39 M (+0.000 %), `global: 3 reads of globals` 16,334.35 → 16,334.37 M
(+0.000 %). The path with a target has no new code: the changes in `js` are in the cold
paths of a proxy.

The natives that take a cross-origin `this` (the method of "Feature 12a" above: the
difference of 25,000 and 5,000 iterations, by name, an empty loop included):

| Binding | Base | New | Ratio |
|---|---|---|---|
| `window` | 826 | 830 | 1.005 |
| `self` | 826 | 838 | 1.014 |
| `top` | 978 | 1,030 | 1.053 |
| `parent` | 1,080 | 1,122 | 1.039 |
| `length` | 883 | 924 | 1.047 |
| `closed` | 944 | 987 | 1.046 |
| `window.location` | 1,562 | 1,582 | 1.012 |
| `document`, a control | 902 | 911 | 1.009 |

About 40 instructions more on `top`, `parent`, `length` and `closed`, which no target
page reads in a loop. I did not look for the part of those 40 that the `Option` of the
check costs.

The BBC page (median of 7, alternating, the command of "BBC with hydration"):
`load` 0.354 → 0.353 s, hydrated 2.823 → 2.825 s, 61 % of the budget of 4.60 s,
RSS 385.1 → 385.4 MiB.

The hostile cases (one run, release): 1,000,000 caught `SecurityError`s 0.50 s and
130 MiB; the same-origin control, 1,000,000 caught `DOMException`s of
`createElement('')`, 0.35 s and 78 MiB. Each message has the origin, which a read of
the document gives. Every property of 1,000 frames in 20 rounds with descriptors 0.45 s
and 327 MiB (the frames themselves). All functions of a realm: 11.4 KB of script heap.

### One runtime per origin (M9 feature 13b)

ADR 0031 "Done (feature 13b)". Release, callgrind, base 471b585.

A page with one runtime. Hacker News, `--bench 3`, JavaScript on, two alternating runs on
the final code: base 397.30, 397.02 M, new 396.89, 396.83 M (within 0.2 %, and within the
variation of the base). A page without frames, 10 ms interval: a timer task,
difference of 1,000 ticks, base 8,607 and 8,889, new 9,188 and 8,682, the noise of the
method. 2,000 `mouse_move`s in one run: 189.83 → 189.89 M in all, +28 instructions per
move. A first version paid about 600 per move, in `AfterTask` (a larger struct, moved and
dropped per task) and in chained iterators on the paths of each turn: a task that leaves
nothing now skips `after_frame_changes`, and `any_runtime` and the limit checks take one
comparison.

The pages, `--bench 3`, two alternating runs, total instructions: Ars Technica 7,798 and
7,781 M → 7,720 and 7,788 M, which has no second runtime (its safeframe is not in the
fixture); BBC 5,016 and 4,914 M → 4,926 and 4,925 M, with two more runtimes: both vary from
run to run more than the difference. I did not separate the share of the new runtimes.

The BBC page (median of 7, alternating, the command of "BBC with hydration", quiet
machine, final code): `load` 0.351 → 0.353 s, hydrated 2.840 → 2.854 s, 62 % of the budget of
4.60 s, RSS 383.4 → 385.7 MiB. The Optimizely frame and the Sourcepoint frame now run their
scripts.

A page of 32 frames (10×10 px) of 32 origins, each with an inline script, and a 10 ms
interval in the top document: `load` 0.031 → 0.063 s, RSS 63.5 → 92.5 MiB (31 runtimes:
about 1 ms and 0.9 MiB each); a timer task 67,767 → 119,866 instructions, because each turn
asks each runtime for its next task and its frame work, and the limits add up the others;
a `mouse_move` 93,406 → 124,010.

The hostile cases `agents-*` (one run, release; each page also waits for its 1.5 s of
settling): 1,000 frames of one origin 2.26 s and 444 MiB, two frames that allocate without
end 319 MiB, a frame at its heap limit 306 MiB, 16 sandboxed frames with Blob URLs 491 MiB
(the frames share 256 MiB; a review measured 3,250 MiB for 12 frames with a budget per
runtime).

### Messages across runtimes (M9 feature 14a)

ADR 0031 "Done (feature 14a)". Release, callgrind, base af59c34, on the final code.

A page with one runtime. Hacker News, `--bench 3`, JavaScript on, two alternating runs: base
397.17, 397.10 M, new 396.95, 396.87 M (within 0.1 %, the noise of the method). The cost on
such a page is one load and one comparison after each task, and one more per message.

Loop pages, 5,000 and 15,000 messages, the difference per message, two runs:

| Page | Base | New |
|---|---|---|
| `MessageChannel` in one runtime | 15,305 and 15,297 | 14,407 and 14,407 |
| `postMessage` to self | 15,817 and 15,816 | 15,916 and 15,913 (+0.6 %) |
| `postMessage` across runtimes, per message of a round trip | | 30,750 |
| `MessagePort` across runtimes, per message of a round trip | | 18,510 |

The channel got faster: the port ids hash with one multiplication. A window message across
runtimes costs twice one in a runtime: each is a slice of its own through `run_agent_task`. A
port message pays less, because its record stays in the hub and only its task crosses.

The BBC page (median of 7, alternating, the command of "BBC with hydration", quiet machine):
`load` 0.360 → 0.360 s, hydrated 2.914 → 3.042 s (+4.4 %), 66 % of the budget of 4.60 s, RSS
387.4 → 383.7 MiB. The 30 messages of a load cost about 1 M instructions, so the rest is most
likely the work of the Sourcepoint app that now runs; not measured separately.

The hostile cases (one run, release; each page also waits for its 1.5 s of settling): a flood
of the parent 1.81 s and 150 MiB, a ping-pong of two origins 127 MiB, 10,000 ports 113 MiB, a
port ping-pong across runtimes 127 MiB, 200,000 channels with one end sent away 170 MiB, a chain
of 100,000 ports in queues 136 MiB, a message of 200 MiB in a loop 675 MiB, a flood of a frame
that navigates in a loop 253 MiB, of a frame that is removed 95 MiB, messages to a top level
near the room for messages 317 MiB, a runtime at the heap limit with waiting messages 359 MiB.

### The port hub behind a lock (M22 step 3.2)

ADR 0057 section 5: the hub, its counters and the budgets are shared by threads. Release, base
fee087c4, on a page with one runtime. Instructions with callgrind, the method above in virtual
time (`--js --virtual-time --settle-ms 5000`), two runs. Instructions do not show the cost of
atomic operations, so also the time of 400,000 messages in real time (a page that plays them
through one channel and logs the difference of `Date.now()`), five alternating runs.

| | Base | New |
|---|---|---|
| Instructions per message | 15,497 and 15,470 | 15,481 and 15,413 (−0.2 %) |
| 400,000 messages, median | 499 ms | 513 ms (+2.8 %) |

The limit was 5 %. A first version had +4.7 %: each message then took its two counts with one
atomic operation each, and each delivery counted a share of the hub. Now the number and the
bytes of the messages that wait are one atomic number, and only a record with ports holds the
hub. A new page runtime costs the same as before (0.74 ms, 714 KiB), and so does a worker's
(0.57 ms, 568 KiB).

### The threads of workers (M22 step 3.3)

Release, 20 cores, real time, 2026-12-17; three runs, equal within 10 %.

| | |
|---|---|
| `new Worker` of a Blob URL to its first message, median of 50 | 1.2 ms |
| 120 workers at once, until all have answered | 41 ms |
| A message to a worker and back | 9.2 µs |
| A message to a worker and back, 60,000 at once | 2.4 µs |
| A timer of 10 ms on the page, the largest gap in 2.5 s: no worker, and 128 workers in endless loops | 13.7 ms and 13.9 ms |
| `terminate()` of 129 workers in endless loops | 0.2 ms |

A flood: 8 workers that post without end. A timer of 1.5 s on the page is 1.2 to 1.8 s late (8
runs), because about 400,000 messages (256 MiB with their overhead) can wait before it; in Chromium
148 the same page is 3.3 to 3.9 s late (3 runs).

128 endless workers take about 300 MiB more resident memory (2.3 MiB each, with the stacks). The
challenge page of git.kernel.org hashes with its two workers at 9.4 kH/s.

Pages without workers against the base b5d6ec4a, five alternating runs, median: 400,000 messages of
a `MessageChannel` 532 and 529 ms; 300,000 `setTimeout` with `clearTimeout` 118 and 123 ms (the two
counts of the timers are atomic, because the workers of a page share theirs). A new runtime costs
the same as before.

### Workers in virtual time (M22 step 3.4)

Release, 20 cores, 2026-12-17; three runs, equal within 10 %. The page and its workers run one at a
time, so the real time of a run is the sum of their work.

| Virtual time | Real time of the process |
|---|---|
| 1 s of page time with one endless worker, `for (;;);` | 0.7 s |
| the same, a loop that calls a function | 4.6 s |
| 10 ms of the challenge page of git.kernel.org, whose two workers hash | 1.9 s |
| 20,000 messages to a worker and back | 0.23 s (11 µs each, two changes of the thread) |
| 120 workers that each post one message | 0.15 s |

The challenge page takes 0.17 s for each millisecond of page time: a step of the interpreter counts
as 5 ns, and a step of the hash (a loop of long straight code) takes 430 ns. The fixture's challenge
(difficulty 5) has its answer after 235 ms of page time, 205,090 hashes, in 40 s. A run of 1.5 s of
page time would take 4 minutes without the answer.

Pages without workers against the base 20579fb0, alternating runs. Four loops of `swb-js` (30 million
additions, 6 million calls, 3 million objects, 1 million strings), median of seven, ms: base 283, 271,
469, 192; new 285, 270, 471, 190. A first version had the hook of the time check as one more word in
the `Vm` struct, and the loop of calls took 297 ms (+9 %); the deadline and the hook are now in a box.
Six fixtures in virtual time (dump and screenshot, median of five runs, base and new, s): Hacker News
0.06 and 0.06, Wikipedia 0.39 and 0.38, BBC 3.04 and 3.01, Craigslist 2.59 and 2.62, videojs.org 0.55 and
0.54, YouTube 6.96 and 6.98.

### Storage keys and `storage` events (M9 feature 14b)

ADR 0031 "Done (feature 14b)". Release, callgrind, base 2776872, on the final code.

A page with one runtime and one document. Hacker News, `--bench 3`, JavaScript on, two alternating
runs: base 397.03, 397.04 M, new 397.15, 396.98 M (within 0.03 %, the noise of the method). A write
of an area pays one comparison (`docs.len() > 1`).

A loop of `localStorage.setItem` and `getItem` (20,000 and 60,000 iterations, the difference per
iteration, two runs): base 16,671 and 16,678, new 16,649 and 16,638 (−0.2 %). A first version with a
key of two strings (origin and site) cost +2.9 % here: a lookup hashed three fields instead of one.
The key is one string now (the origin, and for a third party NUL and the site).

The same loop with 10 same-origin frames that listen for `storage` events: base 18,757; new 21,289
per iteration (+13.5 %; earlier runs of the same code gave 20,594 and 21,342: the 60,000-iteration run
varies by 1 %). This is the saturated regime: after 65,536 waiting events each write fires nothing,
but it still scans the document table of the runtime (at most 256 realms), reads the old value and
makes the URL text before the budget refuses. The first 65,536 events cost about 17,500 instructions
each (the `Storage` object, the event, the dispatch). In wall time (the review, 10,000 writes in a
`load` listener) this is 7 to 10 microseconds per write with 10 to 250 same-origin frames, and a
receiver with no listener costs almost what a listening one costs. A single write costs nothing
measurable at any of these frame counts.

The BBC page (median of 7, alternating, the command of "BBC with hydration", quiet machine): `load`
0.362 → 0.362 s, hydrated 3.049 → 3.053 s, 66 % of the budget of 4.60 s, RSS 385.3 → 389.2 MiB. The
Craigslist page (`load`, budget 3.65 s, with the storage frame now loading): 2.482 → 2.456 s, RSS
272.3 → 275.2 MiB.

The hostile cases (one run, release; each page also waits for its 2.5 s of settling): 100 listening
frames and 200,000 writes 2.91 s and 213 MiB, a value at the quota written and removed 100 times with
three listeners 5.07 s and 361 MiB, 400,000 `clear()` calls with five listeners 2.91 s and 112 MiB, 30
origins that each write 4 MiB until the total of 64 MiB stops them 2.96 s and 179 MiB, a frame that
navigates in a loop 2.61 s and 151 MiB, a `Storage` object of a retired document 2.71 s and 112 MiB, 30
nested frames that listen 2.66 s and 158 MiB.

### `NodeIterator` (M9 feature 15a)

A removal in an arena without iterators pays one comparison (`NodeIterators::is_empty`).
Measured with callgrind (`valgrind --tool=callgrind`, instructions, base is the binary of
the commit before the feature):

| Page | Base | New |
|------|------|-----|
| Hacker News, `--bench 3`, two runs each | 397,036,963 and 396,802,198 | 396,759,658 and 396,825,963 (-0.03 %) |
| A loop of `removeChild` and `appendChild` of 100 children, per iteration (20,000 and 60,000 iterations, the difference), no iterator | 4,485.4 | 4,487.1 (+0.04 %) |
| The same loop with one live iterator that points at the removed children | | 4,912.8 (+9.5 % of the loop without iterator) |
| The same loop with 1,000 live iterators on the 100 children (ten at each, so each removal moves ten) | | 5,347.2 (+19.2 %) |
| `innerHTML = html` and `innerHTML = ''` of 30,000 nodes, per cycle, no iterator | 230,765,061 | 230,766,139 (+0.0005 %) |
| The same with one live iterator elsewhere (at the body) | 236,254,730 (the first version of the feature) | 239,127,059 (+1.2 %) |

BBC (`swb --headless --js --replay fixtures/js/bbc --virtual-time`, median of seven runs,
alternating the two binaries, on the final code of the feature): the load (`--settle-ms 0`)
0.374 s before and 0.370 s after, the hydrated page (`--settle-ms 1500`) 3.129 s before and
3.196 s after (69 % of the budget of 4.60 s), peak RSS 197.2 and 197.6 MiB, 387.7 and 385.6
MiB. The 0.07 s are the work that the feature starts: the Sourcepoint frame renders its
dialog (the app runs to its end, the frame lays out and paints 14 KB of markup).

The cost of the pre-removing steps follows the number of live iterators and the size of
the removed subtree: with at most eight iterators each pointer climbs 64 levels toward the root,
and a pointer that is deeper takes part in a walk where its climb and the walk through the
removed subtree take turns, so a removal costs the smaller of the subtree and the depth
(one iterator at the bottom of a chain of 100,000 levels and 100,000 `appendChild` and `remove`
of an unrelated element: 0.90 s, where the first version of the feature ended at the time limit
of 5 s; the hostile case `node-iterator-unrelated-removals-in-a-deep-chain-js-on`); with more it
walks the removed subtree once and looks each node up in the index
(the hostile cases: 100,000 live iterators 1.2 s, 378 MiB; 1,000,000 made and dropped
1.7 s, 119 MiB; a chain of 100,000 levels walked to the end and back, then cut, 0.9 s; the
same chain cut one node at a time with eleven iterators is quadratic and ends at the time limit
of 5 s, as designed). An iterator costs 96 bytes of its own and what the arena holds for it. The
entries of dropped iterators go at the next removal in their arena (the shared list of dead
ids), so removals do not pay for them any more.

### BBC scripts (M6 spike)

The BBC scripts (the 60 scripts of the target page):

| Measure | Value |
|---|---|
| Scripts | 60 (3.5 MB) |
| Lexing, all scripts | 29.1 ms, 121 MB/s, 38.9 million tokens/s (60 of 60 lex to the end) |
| Scripts that compile | 3 of 60 |
| Parse and compile, scripts that compile | 0.09 ms for 2 KB (21 MB/s) |
| Code objects, scripts that compile | 8 KB (4.2 bytes per source byte) |
| Parse until the first unsupported construct, all scripts | 4.6 ms for 0.14 MB read (30 MB/s) |
| Peak memory of the process | 8 MiB |
| Does not compile: for-in | 15 |
| Does not compile: destructuring | 13 |
| Does not compile: spread property | 11 |
| Does not compile: tagged template | 7 |
| Does not compile: default parameter | 6 |

Observations:

- Only 3 of the 60 scripts are inside the spike subset, so the compile
  numbers for real scripts come from tiny inputs. The speed of the front
  end on a large input is better shown by the generated 5.2 MB program of
  `vm_bench`: parse and compile in 182 ms (29 MB/s), code objects 38.7 MB
  (7.4 bytes per source byte), 1.1 million instructions. The measure "until
  the first unsupported construct" includes the per-file set-up and the
  error path, so its 30 MB/s is a lower bound.
- The lexer runs at 121 MB/s over the BBC scripts (7 of them need two-byte
  strings), and the parser and compiler at about a quarter of that speed.
  A page like the BBC scripts (3.5 MB) would need about 120 ms to compile
  at 29 MB/s if all of it were supported.
- The throw rows compare an engine without `stack` with V8, which builds
  stack traces; they were not comparable until M7 added `stack`. The string
  row is slow because swb had no ropes at the time of the M6 spike (ropes
  came in M7 5a): each append copied.
- The slowest rows (small objects 11x, `forEach` 9.8x, `for` loop 7.9x,
  property update 5.1x) point at M7 work: inline caches for property access,
  the global cache, and callbacks that do not re-enter the interpreter.

### WebGL pages in a window on macOS (2026-12-24)

Frames per second for 4 s, 20 s after the load, in a window of 1280 x 818
CSS px on a screen with 2 device pixels per CSS px (the release application
in the background; headless Chrome 159 with the same size and scale, also
with `--js-flags=--jitless`, its interpreter alone). Other builds ran on the
machine, so a difference of a few frames says nothing.

| Page | swb before | swb | Chrome | Chrome, interpreter only |
|---|---|---|---|---|
| three.js `webgl_volume_cloud`, `webgl_shaders_ocean`, `webgl_postprocessing_unreal_bloom`, a MapLibre globe | 59 to 61 | (same) | 60 to 61 | |
| WebGL aquarium, 500 fish | | 60 | 61 | 60 |
| WebGL aquarium, 5000 fish | 17 | 26 | 61 | 60 |
| three.js `webgl_instancing_dynamic` (10,000 matrices per frame in script) | 7 | 8 | 61 | 16 |

What changed:

- **A canvas with a scale.** The aquarium has a canvas of 1024 x 1024 pixels
  that CSS stretches over the window. The general path of the raster took
  56 ms on one thread for 2560 x 1636 device pixels; a path of its own took
  1.5 to 2.1 ms on six. Videos take the same path. Since 2026-12-25 it is
  the original's `raster/image_fast.rs` with threads: 2.2 ms with
  source-over and 1.6 ms for a video, with the general path's bytes
  (`cargo test --release -p swb-paint --lib time_of_a_scaled_canvas --
  --ignored --nocapture`).
- **Records that are sent early.** The page sent its records at the end of
  the script, so the GPU process first waited for the script and then the
  page for the GPU process (17 of 59 ms). Now 64 KiB of records go to a GPU
  process that finished all it had (`Channel::flush_early`).
- **Writes of elements.** `a[i] = v` and `a[0] = v` had no short path as the
  reads have. `swb-js`, best of 3: 5 million writes into an array 185 to
  145 ms, into a `Float32Array` 222 to 186 ms, 5 million reads of a
  `Float32Array` 231 to 196 ms, 100,000 products of 4 x 4 matrices in arrays
  132 to 101 ms, in `Float32Array`s 212 to 147 ms.

What is left is script: 71 % of the time of a frame of the aquarium with
5000 fish and about all of `webgl_instancing_dynamic`. swb has no compiler
for JavaScript (ADR 0025). Link-time optimization over all crates
(`lto = "fat"`, one codegen unit) did not help: the loop of the interpreter
became 10 to 25 % slower.
## The raster on threads (M25 step 5)

Layers, copies and scaled images of 192 Ki pixels or more divide their
rows among up to 6 threads (ADR 0068). Measured at the exit of M25 on a
machine with 20 cores and a load average of 2 to 3 (nothing else ran;
`out/m25/exit-measure.sh`), the commands A B A B:

- `cargo test --release -p swb-paint --lib --no-run`, then with the printed
  binary `taskset -c 0 BINARY time_of_a_scaled_canvas --ignored
  --nocapture` (one thread: the number of threads follows the cores of the
  process) and `BINARY time_of_a_scaled_canvas --ignored --nocapture`.
  A canvas of 1024 x 1024 px scaled to a window of 2560 x 1636 px (the fast
  path, the first of five runs left out): 10.0 to 10.5 ms on one core, 2.7
  to 3.1 ms on all (3.4 times); the general path takes 39.2 to 40.4 ms in
  both. Step 5's own runs at a load of 8 to 80 gave the same numbers.
- `cargo test --release -p swb-paint --lib
  parallel::tests::time_of_bands -- --ignored --nocapture`: the general path
  in one pass against bands, 1280 x 818 px: 9.9 ms and 2.8 ms; 2560 x 1636 px:
  39.5 ms and 9.3 ms (the second and third of three runs). The bands are off
  (the pixels differ by one level).
- `swbtools perf --swb BINARY --runs 5 bbc ars-technica youtube-watch`,
  the binary of step 4 (9a7415f8) against that of step 5, two rounds: the
  raster stage (1280 x 800 px) of bbc 1.51 and 1.50 ms against 1.40 and
  1.34 ms, ars-technica 2.53 and 2.52 against 2.48 and 2.45 ms,
  youtube-watch 1.48 and 1.49 against 1.14 and 1.10 ms; the other stages
  within 0.2 ms. These pages have no layer of 192 Ki pixels or more, so the
  threads do not start; the shorter raster comes from another part of step
  5 (the image paths of `image_fast.rs` are the likely one; not traced).
  `just snapshot` before and after: byte equal.
