# swb: instructions for agents

swb is a web browser written from scratch in Rust. The owner does not read or
write code. Claude designs, implements and maintains everything.

This repository is the port of [senko/swb](https://github.com/senko/swb) to
macOS on Apple silicon. Linux keeps working: see "macOS" below.

Before you start work, read:

1. [docs/ground-rules.md](docs/ground-rules.md): the owner's requirements.
2. [docs/architecture.md](docs/architecture.md): crates and data flow.
3. [docs/roadmap.md](docs/roadmap.md) and the latest entry in
   [docs/devlog.md](docs/devlog.md): current state and next steps.
4. [docs/targets.md](docs/targets.md): the pages that must work.
5. [docs/testing.md](docs/testing.md): the tests and the shared tools.
6. The ADRs in [docs/adr/](docs/adr/) that relate to your task.
7. [docs/macos-port.md](docs/macos-port.md): the state of the port, its
   decisions and open problems, and
   [docs/port-differences.md](docs/port-differences.md): what differs from
   the original.

Personal instructions for one checkout go in `CLAUDE.local.md` at the
root. Git ignores it, and Claude Code loads it after this file.

## Commands

- `just check-all`: every check that must pass before a commit, with one
  summary: format check, clippy (warnings are errors), cargo-deny, the lint
  and tests of the Python tools (`just tools-check`: ruff, pytest), all
  tests, 6 programs at a time. A failed check does not stop the others (see
  "Checks" below for what to do with a failure). With `--media` it also
  runs the checks of `just check-media` (`--no-asan`: without the
  sanitizers), with `--webgl` those of `just check-webgl`.
- `just check`: the same checks one after another; it stops at the first
  that fails (CI).
- `just fmt`, `just lint`, `just test`: the individual steps.
- `just t FILE [FILTER]`, `just t-lib CRATE [FILTER]`: the tests of one
  test file or the unit tests of one crate, for the edit loop. `just
  test-crates CRATE...`: all tests of some crates, 6 programs at a time;
  it runs failed tests again alone and gives each a verdict
  (docs/testing.md, "Tests in parallel").
- `just job NAME COMMAND...`, then `just wait NAME`: every command that can
  take more than a minute. They return when the command ends. Never wait
  with `sleep`: a hook refuses it.
- Builds and tests run at the lowest priority (ADR 0078). The recipes do
  that; put `tools/low` before a raw `cargo` command.
- `just run <url>`: build and run the browser.
- `just ffmpeg`: download, check and build the pinned FFmpeg into
  `out/ffmpeg/` (once; needs a C compiler, `make`, `nasm`). Media builds
  (the Cargo feature `media`, ADR 0047) need it; default builds do not.
- `just check-media`: clippy with media, the tests of the crates that
  depend on `swb-media` with media (the other crates' test binaries are
  the same as in `just check`), cargo-deny, and the sanitizers. A commit
  that changes media code (`crates/media*`, or code behind the feature)
  passes `just check-media` as well as `just check`. When it changes
  neither `crates/media` nor `crates/media-ffi`, `just
  check-media-no-asan` (the same without the sanitizers) is enough. A
  change in `swb-media` alone still needs the sanitizers: new Rust code
  can pass new inputs to the C code.
- `just check-webgl`: clippy with the WebGL features, cargo-deny, and the
  WebGL tests (`swb` built with `--features webgl` first, because the GPU
  process tests start that binary; the driver tests of `swb-gl-ffi`; the
  tests of `swb-gpu` and `swb-gpu-ipc`; the GPU process tests; the driver
  test of the shader checker). It needs EGL and Mesa and fails with the
  name of what is missing. It runs every WebGL test on llvmpipe (Mesa's
  vendor file, `LIBGL_ALWAYS_SOFTWARE=1`, `LP_NUM_THREADS=2`; ADR 0060).
  A commit that changes WebGL code (`crates/gl-ffi`, `crates/gpu`,
  `crates/gpu-ipc`, `crates/glsl`, or code behind the feature `webgl`)
  passes `just check-webgl` as well as `just check`.
- Use the rustup toolchain in `~/.cargo/bin`. `/usr/bin/cargo` is too old.
  The justfile sets `PATH`. In raw shell commands, run
  `export PATH="$HOME/.cargo/bin:$PATH"` first.
- `/tmp` is in memory on the development machine. Temporary files go to
  `tmp/` in the checkout (git-ignored): cargo and `just` set `TMPDIR` to
  it (`.cargo/config.toml`, `justfile`). Agents keep scratch files there
  or in `out/`, never in `/tmp`: also not in the "scratchpad" directory in
  `/tmp` that Claude Code names to its agents.
- No Chromium stays after its use, also not after an error or a timeout: the
  tools end it (docs/testing.md, "The end of Chromium"). Check with
  `ps -eo pid,etimes,args | grep '[h]eadless'` before the end of a turn. Run
  one probe command at a time, and no generated page sets in parallel: a page
  that hangs Chromium takes 0.4 GB of memory per second.
- Test binaries and `cargo run` run with a memory limit of 24 GB
  (`.cargo/run-capped`, a systemd scope; `SWB_MEMORY_MAX` changes it), so
  that a test that allocates without bound is killed alone.

### macOS

`just check` and its parts (`check-media`, `check-webgl`) need Linux. On macOS:

- `just check-macos CRATE...` (`tools/macos/check.sh`): format check, clippy,
  licenses and the tests of the crates that you name, without the prefix
  `swb-` (`all`: every crate that builds there; `webgl`: the crates of
  `just check-webgl`). It takes the place of `just check` before a commit and
  needs `cargo-deny`.
  Name each crate that you changed and the crates that show the change.
- `just app` (`tools/macos/bundle.sh`): build `out/macos/swb.app`. After `just
  ffmpeg` it has media; it always has WebGL.
- `SWB_WEBGL_RENDERER=software` selects Apple's software renderer for a WebGL
  test that you start by hand; `check.sh` sets it (ADR 0179).
- The recipes of ADR 0078 (`check-all`, `t`, `t-lib`, `test-crates`, `job`,
  `wait`) are for Linux, and no hook refuses `sleep` here: the original's
  `.claude/settings.json` is left out (docs/port-differences.md).
- The Python tools need `uv`. The memory limit of the test binaries needs
  systemd, so it does not act: watch the memory of a test that can allocate
  without bound.

Rules for the code:

- Code for macOS is behind `cfg(target_os = "macos")`, where possible in files
  of its own (`mac/`, `mac.rs`, `crates/macos`).
- A change in shared code is a change on Linux too. If results of existing
  calls would change there, keep them behind a constant or a `cfg`, or run the
  checks of Linux (docs/testing.md), and add a line to
  docs/port-differences.md ("What changes on Linux").
- A feature that the original does not have gets a line in
  docs/port-differences.md.

## Workflow

Work on one feature at a time:

1. Plan the milestone as an ordered list of features in `docs/roadmap.md`.
   For each feature, state its scope: the cases that the target pages need.
2. Implement the feature on top of `main`, with tests. Run the checks
   (see "Checks" below).
3. Review: one sub-agent with a clean context (type `reviewer`) reviews the
   final diff with the checklist below. Fix what it finds. Review the fixes
   again only if they are large or concern security or performance, and
   then only the fix delta.
4. Commit. Then start the next feature.

Do not run implementation work in parallel: parallel work on the central
files (`block.rs`, `box_tree.rs`, `inline/`, `display_list/`,
`raster.rs`, the style property tables) costs more in rebases and merges
than it saves. Parallel sub-agents are allowed only for read-only work
(measurements, research) or for changes in crates that the plan names as
separate.

Findings outside the feature's scope go to the backlog in
`docs/roadmap.md`. Do not fix them in the same task.

### Checks

The full checks (`just check-all`, with `--media` for media code) take
about 15 minutes, with media about 25. Each commit gets one
green run of them on the exact code that it commits. Do not run them
more often than this:

- Implementers (of a feature or of a fix round) do not run the full
  checks. They run clippy for both feature sets (`just lint`, and
  `just lint-media` for media code), the test files that they changed or
  expect to be affected (`just t`, `just t-lib`; for media code
  `just features=swb/media t ...`), and `just tools-check` when they changed
  `tools/` (`just tools-check-data` when they changed only case files).
  For WebGL code: `just lint-webgl` and the WebGL tests of the changed
  crates with the environment of `just test-webgl`.
- The orchestrator runs all tests of the changed crates (`just
  test-crates`; for media code a second time as `just features=swb/media
  test-crates`) in the implementer's worktree beside the review. Their
  failures go into the same fix round as the findings of the review.
- The orchestrator runs the full checks once in main on the final code
  (after the review fixes), before the commit: `just job full just
  check-all` with the options that the change needs. The summary names the
  git tree that passed. When the staged files differ from it only in docs
  and `tools/load_sensitive.toml` (`git diff --cached --stat TREE`), it does
  not run them again, only the tests that read these files (`just t
  'm*_exit'`, `tools/tests/test_test_run.py`). A failure in a crate that the implementer did not test goes to
  a fix round like a review finding.
- The next step does not wait for this run: its implementer can start
  in its own worktree on top of the checked code. (M24: the
  orchestrator's checks took 3.6 h in which nothing else ran.)
- The run repeats a failed test alone and gives a verdict (docs/testing.md,
  "Tests in parallel"). `passed alone` counts as green: add the step to the
  entry in `tools/load_sensitive.toml`. `UNDECIDED`: other programs kept the
  machine busy; `just retry-undecided` repeats the test on a quiet machine,
  and the commit waits for that, the next step does not. Any other verdict
  is a real failure until shown otherwise.
- A test that fails falsely a second time is repaired in the same
  milestone (ADR 0078).
- Do not `cargo clean` before a check: incremental builds are reliable.
  Clean only for disk space (below 60 GB free).

### Agents

The main agent (the orchestrator) runs on Opus. It plans, writes small
changes, docs, merges and commits itself, and starts sub-agents only for
work that needs a clean context or much reading.

Sub-agent types (`.claude/agents/`). Always pass a type:

| Type               | Model, effort  | Use |
|--------------------|----------------|-----|
| `implementer-hard` | Opus, high     | Algorithmically hard features; the plan names them. |
| `implementer`      | Sonnet, medium | Other features, fix rounds. |
| `reviewer`         | Sonnet, medium | The review of each feature. |
| `measurer`         | Haiku, low     | Chromium probes, snapshots, `compare`, performance runs. |
| `analyst`          | Opus, high     | JavaScript engine study memos (ADR 0025). The only type that reads engine source. |

Rules for sub-agents:

- A fix round continues the implementer of the step (a message to the same
  agent): its worktree still has the build. Start a new agent only when
  that one is gone or its transcript is very long.
- A task must be small enough to finish in one session. If a sub-agent
  stops (for example at a usage limit) and its transcript is long, a new
  sub-agent continues from the patch and the notes file.
- The common rules of a milestone's tasks come from
  [docs/agent-brief.md](docs/agent-brief.md).
- Report in at most 30 lines: what changed, scores, open issues. Details go
  to a notes file in `out/`, which the orchestrator reads only when needed.
- Use the shared tools (docs/testing.md): the Chromium probe tool (add
  cases; do not write new probe scripts), the hostile-page set, and the
  persistent review worktree with its own target directory. Never build a
  tree with another tree's target directory.
- Stop only the processes that you started, by their PID. Never use
  `pkill` or `killall` with a name pattern: the owner's browsers and
  tools run on the same machine.
- Do not read the source code of other browsers or rendering engines
  (Chromium, Blink, WebKit, Gecko, Servo, Skia, Ladybird). Derive
  behaviour from the specifications and from black-box measurements in
  Chromium (ADR 0021).
- Do not read the source code of JavaScript engines. Only `analyst`
  sessions read the engines that ADR 0025 allows, and write study memos
  in `docs/js-study/`; all other sessions use the memos.

Review checklist:

- Correctness on the cases of the feature's scope, compared with Chromium.
- Robustness: the hostile-page set passes; no new panics.
- Provenance: no code or data copied from other projects.
- Code quality, tests, docs.

No open-ended fuzzing, no timing hunts beyond the hostile-page set.

### Commits and docs

- The owner approves each commit manually. Make coarse commits: one commit
  for a substantial body of work (what would otherwise be one branch).
- At every commit, all checks pass and the browser binary is usable.
- Experiments that can fail go on a separate branch.
- Run `git commit` in its own Bash call. Do not chain it with other commands.
- Commit message: a summary line, then a body that says what changed and why,
  notable decisions, and references to ADRs.

Documentation, in the same commit as the code:

- `docs/architecture.md` when the structure changes.
- A new ADR for each significant decision (see ADR 0001).
- An entry in `docs/devlog.md`.
- `docs/roadmap.md` and `docs/targets.md` when status changes.
- `docs/credits.md` when ideas come from a document or another project.

Maintenance: at the end of each milestone, review the whole codebase for
duplication, dead code, unclear names and outdated docs, and clean up. Use
at most two `reviewer` sub-agents (read-only, each with a part of the
crates), make the changes yourself or with one `implementer`, and show
with `just snapshot` that behaviour is unchanged.

The end of a milestone does not run one step after another (ADR 0078):

1. The two reviews of the codebase start when the last feature goes to its
   review.
2. When the fixes of that feature are in, the cleanup and the exit test
   start, each in its own worktree.
3. The exit measurements (`compare`, `perf`, `just hostile`) start when the
   last feature is committed, beside the cleanup. If the cleanup changes
   behaviour after all, repeat the measurements that it touches.
4. The cleanup and the exit test are one commit after one `just check-all
   --media --webgl` (always with WebGL: a limit of that build broke unseen in
   M27). If it is red and the cause is not clear, run the failed programs
   without the patch of the exit test.

## Code conventions

- Every crate has `[lints] workspace = true`. The workspace lints are in the
  root `Cargo.toml`. Exceptions with their own lint tables:
  `crates/media-ffi`, `crates/gl-ffi` and `crates/macos`.
- No `unsafe` code (the lint forbids it). If it is ever necessary, write an
  ADR first. Exceptions: `crates/media-ffi`, the FFmpeg, PipeWire and Core
  Audio bindings (ADR 0047 section 4); `crates/gl-ffi`, the driver bindings of
  WebGL (ADR 0060 section 8, ADR 0179); `crates/macos`, the window glue of
  macOS (ADR 0162).
- Content from the network (HTML, CSS, images, fonts, headers, URLs) must
  never cause a panic. No `unwrap()` outside tests (the lint warns).
  `expect()` only for internal invariants, with a message that states the
  invariant. Index into slices only when the index is known to be valid.
- Errors: `thiserror` enums in library crates, `anyhow` in the binary.
- Logging: `log` macros. `warn!` for unsupported or malformed content that
  affects the result, `debug!`/`trace!` for details.
- Each module starts with a `//!` comment that states its purpose. When code
  implements a spec algorithm, give the spec section URL.
- Public items have doc comments. Use `pub` only for the crate API, otherwise
  `pub(crate)` (the `unreachable_pub` lint checks this).
- Prefer plain data structures and functions over deep trait hierarchies.
  Keep functions short.
- Unit tests go in the same file (`#[cfg(test)] mod tests`). Integration
  tests go in `crates/<name>/tests/`. Tests never access the network.
- Dependencies: declare versions only in the root `[workspace.dependencies]`;
  crates use `name.workspace = true`. Follow ADR 0003 (licenses and scope).
- When you implement a web feature, follow the spec. Comment on deliberate
  deviations.

## Writing style

Docs, comments and commit messages: plain, direct, Simplified Technical
English. Active voice. No filler, no marketing language.
