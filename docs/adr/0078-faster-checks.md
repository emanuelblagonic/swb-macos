# ADR 0078: Faster checks: low priority, jobs without `sleep`, tests in parallel

- Status: accepted (the tools; the full check uses them from its own commit on)
- Date: 2026-12-30
- Applies to: `tools/slice.sh`, `tools/low`, `.cargo/run-capped`, `tools/swbtools/jobs.py`,
  `tools/hooks/no_sleep.py`, `.claude/settings.json`, `tools/swbtools/test_run.py`,
  `tools/swbtools/test_repeat.py`, `tools/swbtools/check_all.py`, `tools/record-runner`, `tools/load_sensitive.toml`, `tools/link-fixtures.sh`, `justfile`

## Context

M27 took 10.4 hours and M28 14. An analysis of both (2026-12-30) gave these parts:

- The implementers were alive for 1,476 minutes and waited for 60 % of them: for builds, for
  tests, and in `sleep` after a job had already ended (56 to 122 minutes in M28 alone).
- `cargo test` runs one test program after another. The suite used 2.2 of 20 threads and took
  26 minutes; `just check` took 33 to 45 minutes, with media 60 to 65.
- 17 of 20 full checks were red. 15 tests that fail only under load made all but two of these
  failures.

The owner's conditions: the level of proof stays the same for all code; the work stays on this
machine; the owner's own programs always go first; a timing test that fails because the machine is
busy is repeated when it is quieter, and only the commit waits for it.

## Decision

### 1. All builds and tests run at the lowest priority

`tools/low COMMAND` runs a command in the systemd slice `swb.slice`. The slice has
`CPUWeight=idle`: the kernel gives it only the CPU time that no other program of the user wants. It
uses at most 4 of 5 threads (16 of 20) and has one memory limit for everything in it (64 GB). Each
tree has its own slice in it: the main repository may use all 16 threads, a worktree 8. The disk
priority is idle too.

The recipes of the `justfile` that build or test use `tools/low`. `.cargo/run-capped`, cargo's
runner, puts each test program into the slice. `just run` keeps the normal priority. Without a
systemd user manager (CI) the commands run directly.

### 2. Agents wait with `just job` and `just wait`, not with `sleep`

Claude Code moves a command of a sub-agent to the background after 120 s, and the notice of its end
reaches the agent only with its next command. So agents slept, and slept too long; a rule in the
task text did not change that.

`just job NAME COMMAND...` starts a command and returns at the moment it ends, or after 110 s with
the exit code 75. `just wait NAME` waits again. Both print the exit code, the lines of the log that
name a failure, and the end of the log. A hook of Claude Code refuses a command that sleeps for
more than 5 s and names these two.

### 3. Test programs run in parallel, failures again alone

`tools/swbtools/test_run.py` lets cargo build the test programs and start each with a runner that
only records it. So the programs, their directories and their environment are exactly those of
`cargo test`. It then runs 6 programs at a time, the longest first, each with 8 CPU threads, and
the doc tests at the end.

Each failed test runs again alone, up to 3 times. The result is one of:

| Verdict | Meaning |
|---|---|
| passed alone | It passed alone, and `tools/load_sensitive.toml` has it: counts as passed, with one line in a log. |
| NOT LISTED | It passed alone, but the list does not have it. The run is red until someone explains the failure. |
| REAL FAILURE | It failed alone on a quiet machine. |
| UNDECIDED | It failed alone while other programs left fewer than 8 threads free. |

`just retry-undecided` waits until the machine has been quiet for 60 s and repeats the undecided
tests of the kept runs of the same files. Each run names the git tree of its files, so that a later
change cannot use its result. A program that ends without its result line, or that crashes, is
a failure and runs again as a whole. A run in which cargo starts no program is red.

The list of load-sensitive tests was prose in the roadmap (269 lines). It is now a data file with
one entry per test; a test of the tools checks that every entry names a test that exists.

### 4. One build setup for the edit loop

Each selection `-p CRATE` gives the dependencies another set of Cargo features, and so another
build (18 to 127 s at its first use). `just t FILE [FILTER]`, `just t-lib CRATE [FILTER]` and `just
test-crates CRATE...` build in the whole workspace and select the test files by name, so that all of
them use one build.
(`resolver.feature-unification` would do the same, but is not stable in Cargo 1.99.)

### 5. A fix round continues the implementer of its step

A new agent for each fix round started in an empty worktree and compiled everything again (68 of
258 minutes). The orchestrator now sends the findings to the implementer of the step: its worktree
still has the build.

We first wanted two kept worktrees that every implementer uses in turn. That does not work: Claude
Code pins an agent to the worktree in which it starts and refuses the switch. Agents without that
pin could write into the main repository by mistake, so we keep the pin.

### 6. The Python tests run 4 at a time

`just tools-check` uses `pytest-xdist` with 4 workers. The tests with a window stay in one worker,
one after another. `just tools-check-data` runs only the tests that read case files, for a change
that touches nothing else in `tools/`. `just hostile` checks the limits of a case before it runs
anything: 9 sessions of M27 and M28 learned about the maximum of 40 s from the last test run.

### 7. The full check in parallel

`just test` and `just test-media` use the runner of section 3. `just check-all` runs every check of a
commit and prints one summary. The checks without Rust tests run in two lanes: those that use the
debug build one after another, and beside them those with a build of their own (the Python tools
with the release binary, the sanitizers). The Rust tests come after them, because a compiler beside
them makes tests with a time limit fail. The WebGL tests still run one program after another: only
commits that change WebGL code need them, and they took 3.6 minutes in M23.

The result belongs to a git tree, which the summary names. A file (other than docs and
`tools/load_sensitive.toml`) that changes during the run makes it red.

`just hostile` runs 4 cases at a time. A case past its time or memory limit, or stopped before the
limit that it is for, runs again alone, and that run counts. A panic or an error counts at once.

`just check` stays as it was for CI, where the runner takes one program at a time (a third of the
threads, at most 6) and prints the output of a failed test.

### 8. A shorter end of the milestone

In M28 the end took 3.4 hours, one task after another. The reviews of the codebase now start with
the review of the last feature, the cleanup and the exit test run at the same time, the exit
measurement runs beside them, and both go into one commit after one full check (CLAUDE.md,
"Maintenance").

## Consequences

- The tests of `style`, `web` and `engine` (204 programs) take about 3 minutes, not 12. The Python
  tests take 77 s, not 274.
- A test can now fail because 5 other programs run beside it. The list and the runs alone handle
  that; a test that fails falsely a second time is repaired in the same milestone.
- On a busy machine everything takes longer, and a commit can wait for undecided tests.

## Not chosen

- Another, slower machine only for swb: the owner prefers this one.
- `cargo-nextest`: it runs each test in its own process, about 10,000 of them, many with a
  setup that the tests of one program share; its retries do not know the load of the machine.
- Fewer tests in the implementer's session with the full check as the only net: in 6 of the 16
  feature steps of M27 and M28 the wide runs found old tests that the change broke. Each would
  have cost a red full check. They now run beside the review.
