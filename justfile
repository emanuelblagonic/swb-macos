# Developer commands. Run `just --list` for an overview.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Prefer the rustup toolchain over a system-wide cargo.
export PATH := env_var('HOME') + "/.cargo/bin:" + env_var('PATH')

# Temporary files (cargo, tests, the Python tools, Chromium) go to tmp/ in
# the checkout, not to /tmp, which is in memory on the development machine.
export TMPDIR := justfile_directory() + "/tmp"

# Runs a command at the lowest priority, so that the other programs of the
# machine go first (ADR 0078).
low := justfile_directory() + "/tools/low"

# The Cargo features of `just t`, `just t-lib`, `just repeat` and `just test-crates`, for media and WebGL code. Example: just features=swb/media t media_element
features := ""
feature_args := if features == "" { "" } else { "--features " + features }

default: check

# Run every check that must pass before a commit. The tests run last, so a failing test does not skip the other steps.
check: fmt-check lint deny tools-check test

# Format all code.
fmt:
    cargo fmt --all

# Fail if code is not formatted.
fmt-check:
    cargo fmt --all -- --check

# Run clippy on all crates and targets; warnings are errors.
lint:
    {{low}} cargo clippy --workspace --all-targets --locked -- -D warnings

# Every check of a commit in one command, with one summary: the checks of `just check`, with --media also those of `check-media` (--no-asan: without the sanitizers), with --webgl also those of `check-webgl`. Every check runs, also after a failed one. Example: just job full just check-all --media
check-all *ARGS:
    @{{low}} env PYTHONPATH=tools python3 -m swbtools.check_all {{ARGS}}

# Run all tests, 6 programs at a time; a failed test runs again alone (docs/testing.md, "Tests in parallel").
test:
    {{low}} python3 tools/swbtools/test_run.py run -- --workspace

# Run the tests of one test file (the edit loop), of every crate that has a file with this name. It builds with the features of the whole workspace, so every such command uses the same build. Example: just t css_transitions transition_probe
[positional-arguments]
t FILE *FILTER:
    @{{low}} cargo test --locked --workspace {{feature_args}} --test "$1" -- "${@:2}"

# Run the unit tests of one crate (the edit loop). Example: just t-lib style cascade::
[positional-arguments]
t-lib CRATE *FILTER:
    @{{low}} python3 tools/swbtools/test_run.py lib {{feature_args}} "$@"

# Run all tests of some crates, 6 programs at a time; a failed test runs again alone (docs/testing.md, "Tests in parallel"). Example: just job tests just test-crates style web engine
test-crates +CRATES:
    {{low}} python3 tools/swbtools/test_run.py run {{prepend("--crate ", CRATES)}} -- {{feature_args}}

# Does a test pass every time? Runs each test 20 times alone and 10 times beside busy loops on every thread of the slice (a test over 20 s: 5 and 3): the proof for a repaired load-sensitive test. Example: just job rep just repeat slow_replay without_a_rule_nothing_changes; with media: just features=swb/media repeat media_element TEST
[positional-arguments]
repeat *ARGS:
    @PYTHONPATH=tools {{low}} python3 -m swbtools.test_repeat {{feature_args}} "$@"

# Run the tests again that a test run could not decide, because other programs kept the machine busy. Waits until the machine is quiet.
retry-undecided:
    {{low}} python3 tools/swbtools/test_run.py retry-undecided

# Generate the Web API binding glue from crates/web/idl/ (and the test IDL) with swb-webidl; the freshness test fails until this ran.
bindings:
    cargo run -q -p swb-webidl

# Check dependency licenses, bans and sources (offline-safe subset).
deny:
    cargo deny --offline check licenses bans sources

# Check security advisories (needs network).
audit:
    cargo deny check advisories

# Build and run the browser (release mode). Example: just run https://senko.net/
run *ARGS:
    cargo run --release -p swb -- {{ARGS}}

# Build the release binary.
build:
    {{low}} cargo build --release -p swb

# macOS: build swb and pack it as an application, out/macos/swb.app (docs/macos-port.md).
app *ARGS:
    tools/macos/bundle.sh {{ARGS}}

# macOS: format, clippy, licenses and the tests of the given crates (`all`: every crate that builds there), in place of `check`.
check-macos +CRATES:
    tools/macos/check.sh {{CRATES}}

# --- Media builds (the Cargo feature `media`, FFmpeg; ADR 0047). ---
# The recipes above build without media and need no C library. A commit
# that changes media code passes `just check-media` as well as `just check`.

# Download (once), check and build the pinned FFmpeg into out/ffmpeg/VERSION/ (tools/ffmpeg/); a no-op when it is up to date.
ffmpeg:
    tools/ffmpeg/build.sh

# Build the release binary with media.
build-media: ffmpeg
    {{low}} cargo build --release -p swb --features media

# Build and run the browser with media (release mode). Example: just run-media https://senko.net/
run-media *ARGS: ffmpeg
    cargo run --release -p swb --features media -- {{ARGS}}

# Run the tests with media of the crates that depend on swb-media. The other crates build without a change, so their test binaries are the ones of `just test` (measured: a workspace build after this one compiles nothing).
test-media: ffmpeg
    {{low}} python3 tools/swbtools/test_run.py run -- --features swb/media -p swb-media-ffi -p swb-media -p swb-engine -p swb-automation -p swb

# Run clippy with media on all crates and targets; warnings are errors.
lint-media: ffmpeg
    {{low}} cargo clippy --workspace --all-targets --locked --features swb/media -- -D warnings

# Run the decode tests with AddressSanitizer and UndefinedBehaviorSanitizer on the C boundary, FFmpeg's and PipeWire's file (own target directory).
media-asan: ffmpeg
    SWB_MEDIA_ASAN=1 ASAN_OPTIONS=verify_asan_link_order=0:detect_leaks=1 UBSAN_OPTIONS=print_stacktrace=1:halt_on_error=1 \
        {{low}} cargo test --locked --target-dir target/media-asan -p swb-media-ffi -p swb-media --features swb-media/ffmpeg,swb-media/pipewire

# Every check of a media commit (with `just check`): FFmpeg, clippy with media and with every optional feature, cargo-deny, the sanitizers, the tests with media.
check-media: ffmpeg lint-media lint-full deny media-asan test-media

# `check-media` without the sanitizers: enough for a commit that changes neither crates/media nor crates/media-ffi (CLAUDE.md). CI runs `check-media`.
check-media-no-asan: ffmpeg lint-media lint-full deny test-media

# --- WebGL builds (the Cargo feature `webgl`, ADR 0060). ---
# The recipes above build without WebGL and need no EGL. These need glvnd's
# libEGL.so.1 and Mesa's EGL (llvmpipe); every test runs on llvmpipe only
# (Mesa's EGL vendor file, `LIBGL_ALWAYS_SOFTWARE`, two llvmpipe threads). A commit that changes
# WebGL code passes `just check-webgl` as well as `just check`.

# Every check of a WebGL commit (with `just check`): clippy with the WebGL features, cargo-deny, the WebGL tests on llvmpipe, the WebGL hostile cases.
check-webgl: lint-webgl deny test-webgl hostile-webgl

# Run clippy with the WebGL features (webgl, the driver tests, the test-only commands) on all crates and targets; warnings are errors.
lint-webgl:
    {{low}} cargo clippy --workspace --all-targets --locked --features swb/webgl,swb-automation/webgl,swb-gl-ffi/driver-tests,swb-gpu/gpu-test-commands -- -D warnings

# Fails with the name of what is missing without glvnd's libEGL.so.1, Mesa's EGL (libEGL_mesa.so.0) or an EGL vendor file of Mesa; the check of test-webgl and hostile-webgl (the recipe's name goes into the message).
_check-egl name:
    #!/usr/bin/env bash
    set -euo pipefail
    ldconfig_bin="$(command -v ldconfig || echo /sbin/ldconfig)"
    libraries="$("$ldconfig_bin" -p 2>/dev/null || true)"
    for library in libEGL.so.1 libEGL_mesa.so.0; do
        if ! grep -q "$library " <<<"$libraries"; then
            echo "{{name}}: the library $library is missing (WebGL needs glvnd's libEGL.so.1 and Mesa's EGL, libEGL_mesa.so.0, for llvmpipe)" >&2
            exit 1
        fi
    done
    vendor="${SWB_TEST_EGL_VENDOR_FILE:-$(grep -l libEGL_mesa /usr/share/glvnd/egl_vendor.d/*.json 2>/dev/null | head -n 1 || true)}"
    if [ -z "$vendor" ]; then
        echo "{{name}}: no EGL vendor file of Mesa's library (libEGL_mesa) in /usr/share/glvnd/egl_vendor.d; set SWB_TEST_EGL_VENDOR_FILE" >&2
        exit 1
    fi

# Run the WebGL tests on llvmpipe: first the swb binary with webgl (the GPU process that the tests start), then the driver tests of swb-gl-ffi, the tests of swb-gpu and swb-gpu-ipc, the GPU process tests and the driver test of the shader checker, the tests of swb-web with webgl (the validation against a recorder; no driver), the engine's WebGL tests (pages with a GPU process) and the voxel game against Chromium (swb-automation). Fails with the name of what is missing without EGL or Mesa.
test-webgl: (_check-egl "test-webgl")
    #!/usr/bin/env bash
    set -euo pipefail
    vendor="${SWB_TEST_EGL_VENDOR_FILE:-$(grep -l libEGL_mesa /usr/share/glvnd/egl_vendor.d/*.json 2>/dev/null | head -n 1 || true)}"
    {{low}} cargo test --locked -p swb --features webgl --no-run
    export __EGL_VENDOR_LIBRARY_FILENAMES="$vendor" LIBGL_ALWAYS_SOFTWARE=1 LP_NUM_THREADS=2
    status=0
    {{low}} cargo test --locked --no-fail-fast -p swb-gl-ffi --features driver-tests || status=1
    {{low}} cargo test --locked --no-fail-fast -p swb-gpu -p swb-gpu-ipc --all-features || status=1
    {{low}} cargo test --locked --no-fail-fast -p swb --features webgl --test gpu_process --test gpu_process_hostile --test gpu_process_shaders --test gpu_process_shader_effects --test gpu_process_state --test gpu_process_framebuffers --test gpu_process_flag --test gpu_process_uniform_blocks --test gpu_process_webgl1 --test gpu_process_compressed --test gpu_process_pixel_buffers --test gpu_process_transform_feedback --test gpu_process_levels || status=1
    {{low}} cargo test --locked --no-fail-fast -p swb-web --features webgl || status=1
    {{low}} cargo test --locked --no-fail-fast -p swb-engine --features webgl --test webgl --test webgl_workers || status=1
    {{low}} cargo test --locked --no-fail-fast -p swb-automation --features webgl --test voxel_game || status=1
    exit "$status"

# Run the WebGL hostile cases (default: all of them, `tools/swbtools/hostile_cases/webgl.py`) with the WebGL build of the tests (`target/debug/swb`, as `just test-webgl` builds it); the GPU process runs on llvmpipe only.
hostile-webgl *NAMES: (_check-egl "hostile-webgl")
    {{low}} cargo test --locked -p swb --features webgl --no-run
    {{low}} uv run --project tools swbtools hostile --webgl-build --swb target/debug/swb {{NAMES}}

# --- Full builds: every optional feature of the browser. ---
# `--all-features` of the crate `swb`: today `media` and `webgl`. A new
# feature of `swb` is in these builds without a change here; a feature that
# needs a setup step (as `media` needs `ffmpeg`) adds that step to the
# dependencies of these recipes. Test-only features never go in `swb`'s
# feature list (crates/swb/Cargo.toml). The needs are those of each
# feature: FFmpeg and libpipewire-0.3-dev to build; EGL at run time for
# WebGL (without it, pages get no WebGL context).

# Build the release binary with every optional feature. The binary is target/release/swb; the next `just build` or `just run` replaces it with the default build.
build-full: ffmpeg
    {{low}} cargo build --release -p swb --all-features

# Build and run the browser with every optional feature (release mode). Example: just run-full --js https://senko.net/
run-full *ARGS: ffmpeg
    cargo run --release -p swb --all-features -- {{ARGS}}

# Run clippy with every optional feature on all crates and targets; warnings are errors. Part of `check-media`, so that the features are also built together.
lint-full: ffmpeg
    #!/usr/bin/env bash
    set -euo pipefail
    # Every feature of the crate `swb` (today swb/media,swb/webgl).
    features=$(cargo metadata --no-deps --format-version 1 --locked | python3 -c 'import json, sys; m = json.load(sys.stdin); print(",".join("swb/" + f for p in m["packages"] if p["name"] == "swb" for f in sorted(p["features"]) if f != "default"))')
    echo "lint-full: --features $features"
    {{low}} cargo clippy --workspace --all-targets --locked --features "$features" -- -D warnings

# --- JavaScript engine tools (crates/js, tools/). See docs/testing.md. ---

# The test262 commit that `just test262` uses (the only place that names it).
test262_commit := "2e0a56762801e275a9fdf96dc49d90ba0cddcf63"
test262_url := env_var_or_default("TEST262_URL", "https://github.com/tc39/test262.git")

# Run the test262 subset with swb-js and compare the pass counts with crates/js/test262/scores.json (--update writes it). TEST262_DIR overrides out/test262.
test262 *ARGS:
    #!/usr/bin/env bash
    set -euo pipefail
    dir="${TEST262_DIR:-out/test262}"
    if [ ! -d "$dir/harness" ]; then
        echo "cloning test262 into $dir at {{test262_commit}}"
        mkdir -p "$(dirname "$dir")"
        GIT_CONFIG_GLOBAL=/dev/null git clone --quiet --no-checkout "{{test262_url}}" "$dir"
        GIT_CONFIG_GLOBAL=/dev/null git -C "$dir" checkout --quiet "{{test262_commit}}"
    fi
    if [ -e "$dir/.git" ] && [ "$(git -C "$dir" rev-parse HEAD 2>/dev/null)" != "{{test262_commit}}" ]; then
        echo "warning: $dir is not at {{test262_commit}}; the scores may not match" >&2
    fi
    cargo run --release -q -p swb-js -- test262 --dir "$dir" {{ARGS}}

# The commit of the web platform tests that `just wpt` uses (the only place that names it), and the directories that it checks out.
wpt_commit := "9d4b343975d942eb1edc3569ee8a9cdf576ec317"
wpt_url := env_var_or_default("WPT_URL", "https://github.com/web-platform-tests/wpt.git")
wpt_dirs := "common encoding fetch/api FileAPI resources streams WebCryptoAPI workers"

# Run a subset of the web platform tests (tools/wpt/subset.json) in swb and compare the pass counts with tools/wpt/scores.json (--update writes it). Example: just wpt streams --diff
wpt *ARGS: build
    #!/usr/bin/env bash
    set -euo pipefail
    dir="${WPT_DIR:-out/wpt}"
    # HEAD moves only at the end of a checkout, so this also repeats an interrupted one and follows a new wpt_commit.
    if [ "$(git -C "$dir" rev-parse --verify --quiet HEAD 2>/dev/null)" != "{{wpt_commit}}" ] || [ ! -e "$dir/.git" ]; then
        if [ -n "${WPT_DIR:-}" ] && [ -e "$dir/.git" ]; then
            echo "warning: $dir is not at {{wpt_commit}}; the scores may not match" >&2
        else
            echo "fetching a part of the web platform tests into $dir at {{wpt_commit}}"
            export GIT_CONFIG_GLOBAL=/dev/null
            mkdir -p "$dir"
            git -C "$dir" init --quiet
            git -C "$dir" config remote.origin.url "{{wpt_url}}"
            git -C "$dir" sparse-checkout set --cone {{wpt_dirs}}
            git -C "$dir" fetch --quiet --depth 1 --filter=blob:none origin "{{wpt_commit}}"
            git -C "$dir" checkout --quiet --force FETCH_HEAD
        fi
    fi
    uv run --project tools swbtools wpt --dir "$dir" {{ARGS}}

# The commit of the Khronos WebGL conformance suite that `just webgl-cts-record` uses (the only place that names it).
webgl_cts_commit := "39443210f7f81db4773eb104facadfb85d05dfa4"
webgl_cts_url := env_var_or_default("WEBGL_CTS_URL", "https://github.com/KhronosGroup/WebGL.git")

# Record the shader compiles and links of conformance2/glsl3 in Chromium (swiftshader and llvmpipe) into crates/glsl/tests/data/khronos-glsl3.json. WEBGL_CTS_DIR overrides out/webgl-cts/WebGL.
webgl-cts-record *ARGS:
    #!/usr/bin/env bash
    set -euo pipefail
    dir="${WEBGL_CTS_DIR:-out/webgl-cts/WebGL}"
    if [ ! -d "$dir/sdk/tests/conformance2/glsl3" ]; then
        echo "cloning the WebGL conformance suite into $dir at {{webgl_cts_commit}}"
        export GIT_CONFIG_GLOBAL=/dev/null
        mkdir -p "$dir"
        git -C "$dir" init --quiet
        git -C "$dir" config remote.origin.url "{{webgl_cts_url}}"
        git -C "$dir" sparse-checkout set --no-cone /LICENSE.txt /sdk/tests/
        git -C "$dir" fetch --quiet --depth 1 --filter=blob:none origin "{{webgl_cts_commit}}"
        git -C "$dir" checkout --quiet --force FETCH_HEAD
    elif [ "$(git -C "$dir" rev-parse HEAD 2>/dev/null)" != "{{webgl_cts_commit}}" ]; then
        echo "warning: $dir is not at {{webgl_cts_commit}}; the data file will name its commit" >&2
    fi
    WEBGL_CTS_DIR="$dir" uv run --project tools swbtools webgl-cts record {{ARGS}}

# Score swb-glsl's compile verdicts against Chromium's on the recorded Khronos shaders (crates/glsl/tests/data/khronos-glsl3-scores.json). --update writes the new counts; --list prints the cases that differ.
glsl-scores *ARGS:
    #!/usr/bin/env bash
    set -euo pipefail
    for arg in {{ARGS}}; do
        case "$arg" in
            --update) export SWB_GLSL_SCORES_UPDATE=1 ;;
            --list) export SWB_GLSL_SCORES_LIST=1 ;;
            *) echo "usage: just glsl-scores [--update] [--list]" >&2; exit 64 ;;
        esac
    done
    cargo test -q -p swb-glsl --test khronos -- --nocapture

# Run JavaScript files in swb-js and Node.js 22 and diff stdout and the uncaught error. Example: just jsdiff a.js b.js
jsdiff +FILES:
    cargo build --release -q -p swb-js
    uv run --project tools swbtools jsdiff {{FILES}}

# Benchmark the JavaScript engine against node --jitless; with DIR, also lex, parse and compile its scripts. Example: just jsbench out/bbc-js
jsbench *DIR:
    uv run --project tools swbtools jsbench {{DIR}}

# --- Test tools (tools/, Python with uv). See docs/testing.md. ---

# Run a test tool command. Example: just tools list
tools *ARGS:
    uv run --project tools swbtools {{ARGS}}

# Download a page into fixtures/pages/NAME. Example: just capture https://senko.net/ senko-net
capture URL NAME *ARGS:
    uv run --project tools swbtools capture {{URL}} {{NAME}} {{ARGS}}

# Measure what the scripts of fixtures/js/NAME do in Chromium (JavaScript on). Example: just js-survey bbc; capture with `just capture URL NAME --js`.
js-survey *NAMES:
    uv run --project tools swbtools js-survey {{ if NAMES == "" { "--all" } else { NAMES } }}

# Add the responses that a fixture does not have (after swb learned to load more). Example: just capture-missing senko-net
capture-missing NAME *ARGS: build
    uv run --project tools swbtools capture-missing {{NAME}} {{ARGS}}

# Replace the images and non-free fonts of fixtures with placeholders and free fonts. Example: just substitute bbc
substitute +NAMES:
    uv run --project tools swbtools substitute {{NAMES}}

# Write Chromium's boxes and screenshot for fixtures (default: all).
reference *NAMES:
    uv run --project tools swbtools reference {{ if NAMES == "" { "--all" } else { NAMES } }}

# Build swb, run it on fixtures and compare with Chromium (default: all). Reports: out/compare/.
compare *NAMES: build
    uv run --project tools swbtools compare {{ if NAMES == "" { "--all" } else { NAMES } }}

# Compare all fixtures and write the scores to fixtures/scores.json.
update-scores: build
    uv run --project tools swbtools compare --all --update-scores

# Time swb's pipeline stages for fixtures (default: all); prints a Markdown table.
perf *NAMES: build
    uv run --project tools swbtools perf {{NAMES}}

# Run swb on the hostile-page set (default: all cases), 4 cases at a time, and check time and memory limits (--jobs 1: to compare times). Pages and logs: out/hostile/.
hostile *NAMES: build
    {{low}} uv run --project tools swbtools hostile {{NAMES}}

# Build the release binary with media and run the hostile cases that play media (default: all of them; M14 feature 10a). The release binary is then a media build; `just hostile` builds it again without media.
hostile-media *NAMES: build-media
    {{low}} uv run --project tools swbtools hostile --media --swb target/release/swb {{NAMES}}

# Write tests/layout/*.boxes.json with Chromium (default: all layout tests).
layout-refs *NAMES:
    uv run --project tools swbtools layout-refs {{NAMES}}

# Ask Chromium (and swb with --with-swb) about the cases of JSON files. Example: just probe --with-swb tools/probes/example.json
probe *ARGS:
    uv run --project tools swbtools probe {{ARGS}}

# Write layout dumps, DOM dumps and screenshots of all fixtures and layout tests to DIR. Compare two snapshots with `diff -r`.
snapshot DIR: build
    tools/snapshot.sh {{DIR}}

# --- Long commands without `sleep` (tools/swbtools/jobs.py, ADR 0078). ---

# Start a command at the lowest priority and wait up to 110 s for its end; the output goes to tmp/jobs/NAME.log. Exit code 75: it still runs, call `just wait NAME`. Example: just job lint just lint
[no-exit-message, positional-arguments]
@job NAME *COMMAND:
    python3 tools/swbtools/jobs.py job "$@"

# Wait up to 110 s for the end of a job: returns when it ends, with its exit code and its failures (75: it still runs).
[no-exit-message]
@wait NAME:
    python3 tools/swbtools/jobs.py wait {{NAME}}

# List the jobs of this tree.
@jobs:
    python3 tools/swbtools/jobs.py jobs

# Stop a job.
[no-exit-message]
@stop-job NAME:
    python3 tools/swbtools/jobs.py stop-job {{NAME}}

# Prepare the persistent review worktree (../swb-review). Example: just review-tree staged
review-tree *ARGS:
    tools/review-tree.sh {{ARGS}}

# In a new worktree: link the page fixtures and the FFmpeg build that git ignores from the main repository.
link-fixtures:
    tools/link-fixtures.sh

# Lint, format check and tests of the Python tools, 4 tests at a time (the tests with a window one after another). The automation tests use the release binary.
tools-check: build
    uv --directory tools run ruff check
    uv --directory tools run ruff format --check
    {{low}} uv --directory tools run pytest -q -n 4 --dist loadgroup

# `tools-check` for a change that touches only case files in tools/ (tools/probes/*.json, tools/swbtools/hostile_cases/*.py): ruff, and the tests that read such files. With any other changed file in tools/ it runs all of `tools-check`.
tools-check-data:
    #!/usr/bin/env bash
    set -euo pipefail
    changed="$(git status --porcelain --untracked-files=all --no-renames -- tools | cut -c4-)"
    patterns=()
    if grep -qE '^tools/probes/.*\.json$' <<<"$changed"; then patterns+=(-e probes); fi
    if grep -qE '^tools/swbtools/hostile_cases/.*\.py$' <<<"$changed"; then patterns+=(-e hostile_cases); fi
    if [ "${#patterns[@]}" -eq 0 ] || grep -qvE '^tools/(probes/.*\.json|swbtools/hostile_cases/.*\.py)$' <<<"$changed"; then
        echo "tools-check-data: not only case files changed; running tools-check"
        exec just tools-check
    fi
    uv --directory tools run ruff check
    uv --directory tools run ruff format --check
    mapfile -t tests < <(cd tools && grep -lE "${patterns[@]}" tests/test_*.py)
    {{low}} uv --directory tools run pytest -q -n 4 --dist loadgroup "${tests[@]}"

# Format the Python tools and apply safe lint fixes.
tools-fmt:
    uv --directory tools run ruff format
    uv --directory tools run ruff check --fix
