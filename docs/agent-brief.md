# Common rules for the agents of a milestone

The orchestrator copies this file to `out/mNN/brief-common.md` at the start
of a milestone, replaces the names in capitals, and adds what only that
milestone needs. Each task names the copy. Change this file when a rule
turns out wrong or missing: it is the only template.

Main repository: MAIN. Read CLAUDE.md, the plan of the milestone in
docs/roadmap.md, and docs/testing.md "Probe Chromium behaviour".

## Browsers

Chromium 148 (Playwright build 1223) is installed for the probe tool. Do
not install, download or update any browser, and do not set
`PLAYWRIGHT_BROWSERS_PATH`. If the probe tool cannot start Chromium, stop
and report.

## Clean room

Do not read the source code of other browsers, rendering engines or
JavaScript engines (Chromium, Blink, WebKit, Gecko, Servo, Skia, Ladybird,
V8, SpiderMonkey, JavaScriptCore), online or on disk. Specifications and
black-box measurements only.

## Worktree and patches

- You work in your own git worktree. First run `git reset --hard BASE` with
  the base commit that your task names, check `git rev-parse HEAD`, and run
  `just link-fixtures`: it links the page fixtures that git ignores (without
  them the fixture tests skip silently). If your task names an earlier patch,
  apply it with `git apply --index PATCH`.
- Never `git commit`, not even a local base commit: the orchestrator commits
  in main after the review and the checks.
- Hand-back: `git add -A`, then
  `git diff --binary --cached BASE > MAIN/out/mNN/NAME.patch` with the file
  name that your task gives. Check that the file exists and is not empty.
- Notes: write details to `MAIN/out/mNN/stepN-notes.md` (never in `/tmp`,
  which is in memory). Include: what you changed and why, changed test expectations
  (each one), departures, open issues, proposed backlog items, a proposed
  devlog entry and a proposed commit message.
- Your worktree stays after your report. The findings of the review and the
  failures of the wide test run come as the next message to you. Fix them in
  the same tree and hand back a new patch.
- Report at most 30 lines.

## Commands

- One command per Bash call. Use `git -C DIR` and absolute paths instead of
  `cd`. Use the shared tools (`just`, `uv run --project tools swbtools`). Use
  Edit and Write for file changes; helper scripts only in `tmp/` of
  your worktree.
- Edit loop: `just t FILE [FILTER]` for one test file, `just t-lib CRATE
  [FILTER]` for unit tests. Do not use `cargo test -p CRATE`: each `-p`
  selection builds the dependencies again. Media code: `just
  features=swb/media t FILE`.
- Start every command that can take more than a minute with `just job NAME
  COMMAND...`, for example `just job lint just lint`. It returns when the
  command ends, or after 110 s with the exit code 75; then call `just wait
  NAME`. Never wait with `sleep`: a hook refuses it. Go on with other work
  while a job runs.
- For raw cargo calls: the PATH must contain `$HOME/.cargo/bin` first, and
  `tools/low` goes before `cargo` (lowest priority: the owner's programs go
  first).
- Build with your worktree's own target directory only. No tree copies and
  no base builds elsewhere. `free -g` before a heavy command: with less than
  50 GB available, stop and report.
- Chromium only through the shared tools, one probe command at a time, no
  generated page sets in parallel. When the probe says `case NAME hangs
  Chromium`, change or drop the case. Before the report, check that no
  `headless` process of yours is left (`ps -eo pid,ppid,etimes,args`).
- `df -h /home` before large builds: stop and report below 60 GB free.
- Stop only processes that you started, by their PID or with `just stop-job
  NAME`. Never `pkill` or `killall` with a name pattern (the owner's browsers
  run on this machine). Before the hand-back, check that no process you
  started still runs (`just jobs`).
- Run every `swb-js` or `swb` experiment with `--time-limit`/`--timeout` or
  under `timeout`.
- `rm -r` only on paths that you created, inside your worktree.

## Checks (CLAUDE.md "Checks")

- `cargo fmt --all`, `just lint`, the test files that you changed or expect
  to be affected, and `just tools-check` if you changed `tools/` (`just
  tools-check-data` if you changed only files in `tools/probes/` or
  `tools/swbtools/hostile_cases/`).
- Do NOT run all tests of a crate, `just check`, the full hostile set or
  performance runs. The orchestrator runs `just test-crates` in your worktree
  beside the review, and the full checks in main.
- The exit tests of earlier milestones (`crates/automation/tests/mNN_exit.rs`)
  count the rows of departure tables and the hostile cases of each Python
  file: if you change a `DEPARTURES` table or a file of hostile cases, run
  `just t 'm*_exit'`. Put new hostile cases in a new file when an exit test
  pins the old one, and change a pinned count only with a comment that names
  the step.
- A new hostile case: `time_limit_s` at most 40, `rss_limit_mib` at most 2048
  (4096 with media or WebGL). Run your own cases by name: `just hostile
  NAME...`.
- A new test must not depend on the speed of the machine: wait for the event,
  not for a time; use the limits for tests (`AgentLimits::for_tests`) when
  the test compares values; do not rely on the order of two network
  requests. Six test programs run at a time.
- `NOT LISTED`, `UNDECIDED` and the other verdicts of the test runner:
  docs/testing.md, "Tests in parallel".

## Docs

Write in the same patch: ADRs (numbered as the task says, listed in
docs/adr/README.md), docs/architecture.md when the structure changes,
docs/testing.md rows for new tests and probe files, and remove the backlog
items in docs/roadmap.md that your step closes (or narrow them). Do NOT edit
docs/devlog.md or the plan of the milestone: propose text in your notes
instead. Simplified Technical English, active voice.
