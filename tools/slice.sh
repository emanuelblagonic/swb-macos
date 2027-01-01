# Sourced by tools/low and .cargo/run-capped (ADR 0078): the systemd slices
# of swb's builds and tests, so that they never slow down the other programs
# of the machine.
#
# `swb.slice` holds all of them: `CPUWeight=idle` (the kernel gives it only
# the CPU time that no other program of the user wants), at most 4 of 5
# threads, and one memory limit for everything in it ($SWB_SLICE_MEMORY,
# 64G). Each tree has its own slice in it: `swb-main.slice` (the main
# repository) may use all of that, the slice of a worktree half of the CPU.
# The settings are made at run time (/run) and end with the login session.
# shellcheck shell=bash

# Whether this process already runs in one of the slices.
swb_in_slice() {
    grep -q '/swb\.slice/' /proc/self/cgroup 2>/dev/null
}

# Whether a systemd user manager is there (not in CI).
swb_have_systemd() {
    [[ -n "${XDG_RUNTIME_DIR:-}" && -S "$XDG_RUNTIME_DIR/systemd/private" ]] &&
        command -v systemd-run >/dev/null
}

# Sets `swb_slice` to the slice of the tree at $1, and its limits when this
# login session does not have them yet.
swb_set_slice() {
    local tree=$1 name threads cpu settings stamp
    threads=$(getconf _NPROCESSORS_ONLN)
    if [[ -d "$tree/.git" ]]; then
        name=main
        cpu=$((threads * 80))
    else
        # A `-` in the name of a slice means a slice in a slice.
        name=$(basename "$tree" | tr -cd 'A-Za-z0-9')
        cpu=$((threads * 40))
    fi
    swb_slice=swb-$name.slice
    settings="$((threads * 80)) $cpu ${SWB_SLICE_MEMORY:-64G}"
    stamp=$XDG_RUNTIME_DIR/swb-slices/$name
    [[ "$(cat "$stamp" 2>/dev/null)" == "$settings" ]] && return
    systemctl --user set-property --runtime swb.slice CPUWeight=idle \
        CPUQuota="$((threads * 80))%" MemoryMax="${SWB_SLICE_MEMORY:-64G}" MemorySwapMax=0
    systemctl --user set-property --runtime "$swb_slice" CPUQuota="$cpu%"
    mkdir -p "$(dirname "$stamp")"
    echo "$settings" >"$stamp"
}
