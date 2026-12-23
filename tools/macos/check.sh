#!/bin/bash
# The checks of the macOS port: format, clippy, licenses, and the tests of the
# given crates. `just check` cannot run on macOS (crates for Linux only).
#
# Usage: tools/macos/check.sh CRATE...     (without the prefix swb-, for example: text layout engine)
#        tools/macos/check.sh all          (every crate that builds on macOS)
#
# The test programs of all crates share one queue, six at a time (JOBS=n
# changes it). Logs go to tmp/check/CRATE/. A test that fails here can depend on
# the load: repeat it alone (CLAUDE.md "Checks").
set -euo pipefail

cd "$(dirname "$0")/../.."
export PATH="$HOME/.cargo/bin:$PATH" TMPDIR="$PWD/tmp" ROOT="$PWD"
target=(--target aarch64-apple-darwin --locked)
[ $# -gt 0 ] || { sed -n '2,12s/^# \{0,1\}//p' "$0" >&2; exit 2; }
if [ "$1" = all ]; then
    set -- automation canvas css dom engine idb js js-regexp js-syntax js-text layout macos media \
        media-ffi net paint style swb text wasm web webidl
fi
media=()
if ls out/ffmpeg/*/swb-build.txt > /dev/null 2>&1; then
    media=(--features swb/media)
else
    echo "check: no FFmpeg build, so without media (just ffmpeg)" >&2
fi

cargo fmt --all --check
cargo deny check licenses bans sources
packages=()
for crate in "$@"; do
    case "$crate" in
        swb) packages+=(-p swb) ;;
        *) packages+=(-p "swb-$crate") ;;
    esac
done
# `-p swb` is always there, because the feature belongs to it.
cargo clippy "${target[@]}" -p swb "${packages[@]}" --all-targets ${media[@]+"${media[@]}"} -- -D warnings
cargo build "${target[@]}" -p swb ${media[@]+"${media[@]}"}

queue=tmp/check/queue
rm -rf tmp/check
mkdir -p tmp/check
for crate in "$@"; do
    mkdir -p "tmp/check/$crate"
    package="swb-$crate" features=()
    case "$crate" in
        swb) package=swb features=(${media[@]+"${media[@]}"}) ;;
        engine) [ ${#media[@]} -eq 0 ] || features=(--features media) ;;
    esac
    if ! cargo test "${target[@]}" -p "$package" ${features[@]+"${features[@]}"} --no-run > "tmp/check/$crate.build" 2>&1; then
        grep -E "^error" -A8 "tmp/check/$crate.build" >&2 || true
        exit 1
    fi
    sed -nE "s/.*Executable.*\((.*)\)$/$crate \1/p" "tmp/check/$crate.build" >> "$queue"
done

one() {
    case "$2" in /*) program=$2 ;; *) program=$ROOT/$2 ;; esac
    name=$(basename "$program")
    cd "$ROOT/crates/$1"
    CARGO_MANIFEST_DIR=$PWD "$program" --test-threads=3 > "$ROOT/tmp/check/$1/$name.log" 2>&1 ||
        echo "FAILED $1 $name"
}
export -f one
# shellcheck disable=SC2016
xargs -P "${JOBS:-6}" -L1 bash -c 'one "$0" "$1"' < "$queue" | tee tmp/check/failed
for crate in "$@"; do
    cat "tmp/check/$crate"/*.log | awk -v c="$crate" \
        '/^test result/ { p += $4; f += $6 } END { print c ": " p + 0 " passed, " f + 0 " failed" }'
done
[ ! -s tmp/check/failed ]
