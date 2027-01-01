# swb for macOS

An experimental web browser, written from scratch in Rust. This is a port of
[senko/swb](https://github.com/senko/swb), which runs on Linux, to macOS on
Apple silicon, with additions.

What this repository has and the original does not:

- **An application for macOS:** `swb.app`, with the fonts, keys, menus, sound
  and color emoji of the system, sharp on Retina displays.
- **Tabs, history, bookmarks, downloads, find in page** (on macOS).
- **WebGL 1 and the rest of WebGL 2**, on the OpenGL of macOS and on Linux.
- **More of the web platform, on both systems:** `WebSocket`, IndexedDB,
  WebAssembly, editable content, multi-column layout, 3D transforms and more.

[docs/port-differences.md](docs/port-differences.md) has the whole list and
says what changes on Linux. [docs/macos-port.md](docs/macos-port.md) has the
state of the port and its open problems.

![swb on macOS with the GitHub page of the original](docs/images/macos.png)

*swb on macOS shows the GitHub page of the original, with JavaScript on.*

An AI agent (Claude) designs, writes and maintains all of the code. The
project owner sets the goals and checks the results. See
[docs/ground-rules.md](docs/ground-rules.md).

swb uses general-purpose libraries (HTTP, TLS, HTML tokenizing, image
decoding, WOFF and WOFF2 decoding, font shaping, 2D rasterization,
windowing). The browser parts (CSS, style, layout, painting, page loading,
the JavaScript engine, the DOM and the other web APIs, user interface) are
written in this repository.

## Build it yourself

There is no download of a finished application: it has no signature of a
developer, so macOS would refuse it on another Mac. The build takes a few
minutes.

### macOS

You need a Mac with Apple silicon (M1 or later) and about 5 GB of free disk
space. The port is tested on macOS 26 only.

1. Install the command line tools of Xcode, if you do not have them:

   ```sh
   xcode-select --install
   ```

2. Install Rust with [rustup](https://rustup.rs/). The build installs the
   version that it needs (`rust-toolchain.toml`) by itself.

3. Get the code and build the application:

   ```sh
   git clone https://github.com/emanuelblagonic/swb-macos.git
   cd swb-macos
   tools/ffmpeg/build.sh      # for sound and video; downloads FFmpeg from ffmpeg.org
   tools/macos/bundle.sh      # builds out/macos/swb.app
   ```

4. Open it:

   ```sh
   open out/macos/swb.app
   ```

   To keep it, drag `out/macos/swb.app` to the Applications folder in the
   Finder.

The scripts write into the folder of the repository; Rust keeps its toolchain
and the source of the libraries in `~/.rustup` and `~/.cargo`. Nothing needs
Homebrew or `sudo`. Without `tools/ffmpeg/build.sh` the browser works, but
plays no sound and no video. On an M1 Max the two scripts take about four
minutes. For a new version: `git pull`, then both scripts again (the first one
does nothing if FFmpeg is up to date).

To start it from the terminal with an address:

```sh
out/macos/swb.app/Contents/MacOS/swb --js https://senko.net/
```

If the build says that `cargo` is not found, open a new terminal window after
the installation of Rust.

### Linux

The original is developed and tested on Linux (Wayland or X11). The automatic
checks of this repository ran on Linux in a container (2026-12-25), not on a
real desktop. To use swb on Linux without the additions, take
[the original](https://github.com/senko/swb).

Requirements (Debian/Ubuntu package names):

- Rust toolchain via [rustup](https://rustup.rs/). The version is pinned in
  `rust-toolchain.toml` and installed automatically.
- `libfontconfig-dev`, `libxkbcommon-dev`, `libwayland-dev`, `pkg-config`.
- A C compiler, `make` and `sh` (`build-essential`): the build compiles
  jemalloc, the memory allocator of the binaries, from source (ADR 0029).
- [`just`](https://github.com/casey/just) (optional).

```sh
git clone https://github.com/emanuelblagonic/swb-macos.git
cd swb-macos
just run https://senko.net/                    # build (release) and open a window
just run --js https://github.com/senko/swb     # the same, with JavaScript on
```

Audio and video need a media build: `just run-media --js <url>` builds the
pinned FFmpeg first (once; it needs `nasm`) and links PipeWire
(`libpipewire-0.3-dev`). On macOS it needs neither: it uses the tools of
Xcode and Core Audio. See ADR 0047.

A full build has every optional feature (today media and WebGL):
`just run-full --js <url>`, or `just build-full` for the binary alone.
WebGL needs EGL at run time (`libEGL.so.1`); without it, pages get no
WebGL context. See ADR 0060.

Without `just`: `cargo run --release -p swb -- https://senko.net/`. The
binary is `target/release/swb`.

## Before you use it

This is an experiment, not a browser for daily or sensitive use. All tabs run
in one process without a sandbox. On macOS, cookies, history and the data of
pages are stored on disk without encryption (readable by your user account
only). Do not use it for banking or important accounts.

## Use

The toolbar has back, forward and reload buttons, the JavaScript toggle
(**JS**) and the address bar. In the address bar, an address without a
scheme gets `https://`, and an absolute path opens a local file. On the
command line, a relative file path also works.

| Key                                  | Action |
|--------------------------------------|--------|
| Ctrl+L                               | Focus the address bar |
| Alt+Left, Alt+Right, mouse back and forward buttons | Back, forward |
| Backspace                            | Back (when no text field has the focus) |
| F5, Ctrl+R                           | Reload |
| Escape                               | Stop loading |
| Tab, Shift+Tab                       | Move the focus between links and form controls |
| Enter                                | Follow the focused link |
| Ctrl+A, Ctrl+C                       | Select all text, copy the selection |
| Ctrl+X, Ctrl+V                       | Cut, paste (in text fields and the address bar) |
| Ctrl+Shift+J                         | Turn JavaScript on or off |
| Ctrl+Plus, Ctrl+Minus, Ctrl+wheel    | Zoom the page in or out (25 to 500 %, per site) |
| Ctrl+0                               | Reset the zoom to 100 % |
| Ctrl+Q, Ctrl+W                       | Quit |

When the zoom is not 100 %, a button at the right end of the address bar
shows it; a click resets it. The zoom of each site lasts until swb quits. On
macOS there is no such button, the wheel does not zoom, and swb keeps the zoom
of each site.

On macOS the window has tabs in its title bar and a menu bar with the commands
and their keys; Command takes the place of Ctrl. Text in the address field that
is no address is searched with DuckDuckGo. Command+click or a middle click opens
a link in a new tab; the secondary button opens a menu. The keys that differ
there:

| Input (macOS)                        | Action |
|--------------------------------------|--------|
| Command+Left, Command+Right          | Back, forward (in a text field: the ends of the line) |
| Command with the two keys right of P (`[`, `]` on a US keyboard) | Back, forward |
| Command+Up, Command+Down             | The top and the bottom of the page (or of the text) |
| Option+Up, Option+Down               | One screen up or down |
| Option with an arrow or Backspace    | Move or delete by words in a text field |
| Command+Backspace                    | Delete to the start of the line |
| Command+M, Command+H                 | Minimize, hide |
| Command+T, Command+W, Command+Shift+T | New tab, close the tab, open the closed tab again |
| Command+1 to 8, Command+9            | The tab with this number, the last tab |
| Ctrl+Tab, Ctrl+Shift+Tab             | The next tab, the one before |
| Command+D                            | Add or remove the bookmark of the page |
| Command+Option+L                     | The list of the downloads |
| Command+F, Command+G, Command+Shift+G | Find in the page, the next match, the one before |
| Command++, Command+-, Command+0      | Larger, smaller, 100 % |

JavaScript is off by default (on in the application `swb.app`). On macOS the
menu View has the switch instead of the button. The JS button and
Ctrl+Shift+J apply to the next page that loads; reload to apply the change to
the current page.
`--js` starts with JavaScript on. JavaScript needs a stack limit of at
least 8 MiB (`ulimit -s`). Below it, the button is gray and JavaScript
stays off. On macOS the limit does not matter: `swb` sets its own stack
size.

Headless mode (for tests and scripts):

```sh
swb --headless --screenshot page.png https://senko.net/
swb --headless --full-page --screenshot page.png https://senko.net/
swb --headless --with-chrome --screenshot window.png https://senko.net/
swb --headless --dump-layout https://senko.net/
swb --headless --js --eval 'document.title' https://senko.net/
swb --headless --bench 20 https://senko.net/   # time each pipeline stage
```

Remote control: `swb --headless --remote-port 0` starts a WebSocket server
on 127.0.0.1 that tests and tools use to drive the browser (also with a
window: `swb --remote-port 9222`). See [docs/automation.md](docs/automation.md).

See `swb --help` for all options.

## Status

Early development.

- Sixteen [target pages](docs/targets.md) work and match Chromium:
  senko.net, Hacker News, a Wikipedia article, a Craigslist posting, the
  Ars Technica and BBC front pages, the GitHub page of this repository,
  an OpenStreetMap map, the videojs.org player, a live radio stream on
  1.fm, a clock, two canvas games, the YouTube watch page with playback,
  git.kernel.org behind its proof-of-work challenge, and a WebGL 2 voxel
  game. Most of them
  also work with JavaScript on, with the interactions that the targets
  list names.
- swb has its own JavaScript engine (`crates/js*`); 41,877 tests of its
  [test262](https://github.com/tc39/test262) subset pass.
- Audio and video play in a build with the `media` feature (FFmpeg, with
  PipeWire or Core Audio, ADR 0047). Dedicated workers run (classic and module,
  nested).
- This port adds, among others: tabs, history, bookmarks and downloads (on
  macOS), `WebSocket`, IndexedDB, WebAssembly, editable content, the rest of
  the 2D canvas, `Intl` for more languages, multi-column layout, 3D
  transforms ([the whole list](docs/port-differences.md)).
- WebGL 1 and WebGL 2 run on macOS on the system's OpenGL (ADR 0179 to
  0185), with the extensions that Apple's OpenGL can serve, with images,
  canvases and videos as textures, on `OffscreenCanvas` and in dedicated
  workers.
- Not done: `SharedWorker` and service workers, WebRTC, Web Audio, WebGPU,
  CSS anchor positioning.

The [roadmap](docs/roadmap.md) lists the milestones, what each one
includes, and the backlog. The [development log](docs/devlog.md) has the
latest changes.

## Development

```sh
just check                  # Linux: format check, clippy, license check, Python tools, all tests
just check-macos layout net # macOS: format check, clippy, license check, the tests of these crates
just --list                 # all commands
```

The checks need [`just`](https://github.com/casey/just) and
[`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny)
(`cargo install just cargo-deny`).

[docs/testing.md](docs/testing.md) describes the tests and the tools that
compare swb with Chromium. [CLAUDE.md](CLAUDE.md) has the instructions and
the workflow of the AI agents that write the code.

## Documentation

- [Ground rules](docs/ground-rules.md), [target pages](docs/targets.md)
- [The macOS port](docs/macos-port.md), [differences from the original](docs/port-differences.md),
  [what changed, by push](docs/changes.md)
- [Architecture](docs/architecture.md)
- [Testing and tools](docs/testing.md), [performance](docs/performance.md)
- [Automation protocol](docs/automation.md)
- [Decision records](docs/adr/)
- [Roadmap](docs/roadmap.md), [milestone records](docs/milestone-records.md),
  [development log](docs/devlog.md)
- [Credits and sources](docs/credits.md)

## License

swb's own source code is MIT-licensed. See [LICENSE](LICENSE). The
contributors who hold its copyright are listed in
[CONTRIBUTORS.md](CONTRIBUTORS.md).

Some of swb's source code and some of the material in swb binaries are
third-party material that keeps its own license; the MIT License does
not apply to it:

- the Public Suffix List under the Mozilla Public License 2.0 (MPL-2.0, a
  one-off exception,
  [ADR 0014](docs/adr/0014-public-suffix-list-license-exception.md));
- stylesheets based on the WHATWG HTML Standard under CC BY 4.0;
- code derived from Chromium and Skia under the BSD-3-Clause license
  (copies of swb's source code and binaries must include their license
  texts), and one file derived from Servo under the MPL-2.0;
- the WebIDL files of `crates/web/idl/`, copied from WHATWG standards
  (BSD-3-Clause) and W3C specifications (W3C Software and Document
  License);
- tables generated from the Unicode Character Database and Unicode CLDR
  (Unicode License v3).

See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the details and
license texts.

The test data in `fixtures/` (snapshots of web pages, fonts) is
third-party material under its own licenses; see
[fixtures/pages/README.md](fixtures/pages/README.md) and
[fixtures/fonts/README.md](fixtures/fonts/README.md). It is not part of
swb binaries. The fixtures for JavaScript (`fixtures/js/`) are local
only and not in the repository, except `senko-clock`, `senko-rts` and
`super-on-and-off-road` (ground rules, 2026-12-04).
