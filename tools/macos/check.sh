#!/bin/bash
# The checks of the macOS port: format, clippy, licenses, and the tests of the
# given crates. `just check` cannot run on macOS (its recipes need tools of Linux).
#
# Usage: tools/macos/check.sh CRATE...     (without the prefix swb-, for example: text layout engine)
#        tools/macos/check.sh all          (every crate that builds on macOS)
#
# The test programs of all crates share one queue, six at a time (JOBS=n
# changes it). Logs go to tmp/check/CRATE/. A test that fails here can depend on
# the load: repeat it alone (CLAUDE.md "Checks").
#
# Everything is built with WebGL (the feature `webgl`, ADR 0179), as the
# application is; WEBGL=0 builds without it. The WebGL tests (the driver tests
# of gl-ffi, the GPU process tests of swb, the tests of web, engine and
# automation with a GPU process) run on Apple's software renderer, as
# `just check-webgl` runs them on llvmpipe; the driver tests run a second time
# on the accelerated one. `tools/macos/check.sh webgl` is the crates of that
# recipe. The voxel game test of automation takes about 10
# minutes on that renderer.
set -euo pipefail

cd "$(dirname "$0")/../.."
export PATH="$HOME/.cargo/bin:$PATH" TMPDIR="$PWD/tmp" ROOT="$PWD"
target=(--target aarch64-apple-darwin --locked)
[ $# -gt 0 ] || { sed -n '2,20s/^# \{0,1\}//p' "$0" >&2; exit 2; }
if [ "$1" = all ]; then
    set -- automation canvas css dom engine gl-ffi glsl gpu gpu-ipc idb js js-regexp js-syntax \
        js-text layout macos media media-ffi net paint style swb text wasm web webidl
elif [ "$1" = webgl ]; then
    set -- gl-ffi glsl gpu gpu-ipc swb web engine automation
fi
webgl=${WEBGL:-1}
# The features of the workspace build (clippy, the binary) and of the crates' test builds.
all=() media=0
if ls out/ffmpeg/*/swb-build.txt > /dev/null 2>&1; then
    all+=(swb/media) media=1
else
    echo "check: no FFmpeg build, so without media (just ffmpeg)" >&2
fi
if [ "$webgl" = 1 ]; then
    all+=(swb/webgl swb-automation/webgl)
    # The GPU process of the tests: Apple's software renderer only.
    export SWB_WEBGL_RENDERER=software
fi
join() { local IFS=,; echo "$*"; }
workspace=()
[ ${#all[@]} -eq 0 ] || workspace=(--features "$(join "${all[@]}")")
# The features of the test build of crate $1, as cargo arguments.
features_of() {
    local list=()
    case "$1" in
        swb | engine) [ "$media" = 0 ] || list+=(media) ;;
    esac
    if [ "$webgl" = 1 ]; then
        case "$1" in
            swb | engine | web) list+=(webgl) ;;
            gl-ffi) list+=(driver-tests) ;;
            gpu | gpu-ipc) list+=(gpu-test-commands) ;;
        esac
    fi
    [ ${#list[@]} -eq 0 ] || echo "--features $(join "${list[@]}")"
}
# The test builds of crate $1, one line of cargo arguments for each. The tests
# of `automation` expect a build without WebGL, as `just check` has it (a probe
# case asks for the type of `WebGL2RenderingContext`); only its voxel game test
# is built with the feature, as in `just test-webgl`.
builds_of() {
    echo "$(features_of "$1")"
    if [ "$webgl" = 1 ] && [ "$1" = automation ]; then
        echo "--features webgl --test voxel_game"
    fi
}

cargo fmt --all --check
cargo deny check licenses bans sources
packages=()
for crate in "$@"; do
    case "$crate" in
        swb) packages+=(-p swb) ;;
        *) packages+=(-p "swb-$crate") ;;
    esac
done
# `-p swb` and `-p swb-automation` are always there, because the features belong
# to them. Clippy also gets the test features of the given crates (the driver
# tests, the test commands), as `just lint-webgl` has them. The binary is built
# first: the WebGL tests start it as their GPU process.
lint=(${all[@]+"${all[@]}"})
if [ "$webgl" = 1 ]; then
    for crate in "$@"; do
        case "$crate" in
            gl-ffi) lint+=(swb-gl-ffi/driver-tests) ;;
            gpu) lint+=(swb-gpu/gpu-test-commands) ;;
            gpu-ipc) lint+=(swb-gpu-ipc/gpu-test-commands) ;;
        esac
    done
fi
linted=()
[ ${#lint[@]} -eq 0 ] || linted=(--features "$(join "${lint[@]}")")
cargo clippy "${target[@]}" -p swb -p swb-automation "${packages[@]}" --all-targets \
    ${linted[@]+"${linted[@]}"} -- -D warnings
cargo build "${target[@]}" -p swb -p swb-automation ${workspace[@]+"${workspace[@]}"}

queue=tmp/check/queue
rm -rf tmp/check
mkdir -p tmp/check
for crate in "$@"; do
    mkdir -p "tmp/check/$crate"
    package="swb-$crate"
    [ "$crate" != swb ] || package=swb
    while IFS= read -r arguments; do
        # shellcheck disable=SC2086
        if ! cargo test "${target[@]}" -p "$package" $arguments --no-run > "tmp/check/$crate.build" 2>&1; then
            grep -E "^error" -A8 "tmp/check/$crate.build" >&2 || true
            exit 1
        fi
        sed -nE "s/.*Executable.*\((.*)\)$/$crate \1/p" "tmp/check/$crate.build" >> "$queue"
    done < <(builds_of "$crate")
done

one() {
    case "$2" in /*) program=$2 ;; *) program=$ROOT/$2 ;; esac
    name=$(basename "$program")${3:+-$3}
    cd "$ROOT/crates/$1"
    CARGO_MANIFEST_DIR=$PWD "$program" --test-threads=3 > "$ROOT/tmp/check/$1/$name.log" 2>&1 ||
        echo "FAILED $1 $name"
}
export -f one
# shellcheck disable=SC2016
xargs -P "${JOBS:-6}" -L1 bash -c 'one "$0" "$1"' < "$queue" | tee tmp/check/failed
# The driver tests again, on the accelerated renderer, which has faults that the
# other one does not have (`crates/gl-ffi/src/mac/deletes.rs`, `blits.rs`).
driver=$(sed -nE 's/^gl-ffi (.*\/driver-[0-9a-f]+)$/\1/p' "$queue" | tail -1)
if [ "$webgl" = 1 ] && [ -n "$driver" ]; then
    (
        export SWB_DRIVER_TESTS_ON_GPU=1 SWB_WEBGL_RENDERER=accelerated
        one gl-ffi "$driver" accelerated
    ) | tee -a tmp/check/failed
fi
for crate in "$@"; do
    cat "tmp/check/$crate"/*.log | awk -v c="$crate" \
        '/^test result/ { p += $4; f += $6 } END { print c ": " p + 0 " passed, " f + 0 " failed" }'
done
[ ! -s tmp/check/failed ]
