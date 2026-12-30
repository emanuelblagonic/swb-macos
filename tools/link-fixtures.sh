#!/usr/bin/env bash
# Links the files that git ignores and that tests need from the main
# repository into this worktree: the page fixtures with scripts
# (fixtures/js/, without them their tests skip) and the FFmpeg build
# (out/ffmpeg/, without it a media build starts with a build of FFmpeg).
# The links are ignored too, so they never get into a patch. An implementer
# runs it once in a new worktree (`just link-fixtures`).
set -euo pipefail
tree=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
main=$(dirname "$(git -C "$tree" rev-parse --path-format=absolute --git-common-dir)")
if [ "$tree" = "$main" ]; then
    echo "link-fixtures: this is the main repository" >&2
    exit 2
fi
count=0
for source in "$main"/fixtures/js/*/ "$main"/out/ffmpeg/; do
    [ -d "$source" ] || continue
    source=${source%/}
    target=$tree/${source#"$main"/}
    [ -e "$target" ] && continue
    mkdir -p "$(dirname "$target")"
    ln -sfn "$source" "$target"
    count=$((count + 1))
done
echo "linked $count directories from $main"
