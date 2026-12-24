#!/bin/bash
# Builds swb and packs it as an application: out/macos/swb.app.
#
# Usage: tools/macos/bundle.sh [extra cargo arguments]
#
# With an FFmpeg build of `just ffmpeg` in out/ffmpeg/, the application plays
# sound and video (the feature `media`, ADR 0047). It always has WebGL 2 (the
# feature `webgl`, ADR 0179): the system's OpenGL needs no library of ours. The
# GPU process is the application's own binary, started with `--gpu-process`.
#
# The application has an ad-hoc signature: it runs on the machine that built
# it. It installs nothing; drag it to the Applications folder for that.
set -euo pipefail

cd "$(dirname "$0")/../.."
for argument in "$@"; do
    case "$argument" in
        --profile* | --target* | --debug)
            echo "bundle: $argument changes where cargo puts the binary" >&2
            exit 2
            ;;
    esac
done
unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR
target=aarch64-apple-darwin
app=out/macos/swb.app

ffmpeg=out/ffmpeg/$(sed -n 's/^FFMPEG_VERSION=//p' tools/ffmpeg/ffmpeg.env)
if [ -f "$ffmpeg/swb-build.txt" ]; then
    set -- --features media "$@"
else
    echo "bundle: no FFmpeg build, so without sound and video (just ffmpeg)" >&2
fi

cargo build --release --locked --target "$target" -p swb --features webgl "$@"
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)

# Build next to the old application and swap, so that a failure keeps it.
new=out/macos/swb.app.new
rm -rf "$new"
mkdir -p "$new/Contents/MacOS" "$new/Contents/Resources"
cp "target/$target/release/swb" "$new/Contents/MacOS/swb"
cp tools/macos/swb.icns "$new/Contents/Resources/swb.icns"
cp LICENSE THIRD_PARTY_NOTICES.md "$new/Contents/Resources/"
if [ -f "$ffmpeg/swb-build.txt" ]; then
    # The license of the FFmpeg libraries in the binary, from the source that they were built from.
    source=$(basename "$ffmpeg")
    tar -xJOf "out/ffmpeg/ffmpeg-$source.tar.xz" "ffmpeg-$source/COPYING.LGPLv2.1" \
        > "$new/Contents/Resources/FFmpeg-LICENSE-LGPL-2.1.txt"
fi
sed "s/@VERSION@/${version:-0.0.0}/" tools/macos/Info.plist > "$new/Contents/Info.plist"
plutil -lint -s "$new/Contents/Info.plist"
codesign --force --sign - "$new"
codesign --verify --strict "$new"
rm -rf "$app"
mv "$new" "$app"
echo "$PWD/$app"
