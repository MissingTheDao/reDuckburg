#!/bin/bash
# The importer with the player's own disc: from the image, and from the folder where the system shows the mounted image.
# Without a list of known files it makes that list first, which then has to be committed.
# usage: tools/heavy.sh "formats: importer with the real disc" crates/duck-importer/tests/real_disc.sh <disc image>
# Needs 1 GB of room below the target folder, no root: udisks mounts the image, read-only. Only what is mounted here is
# unmounted again, also if a test fails.
# Where the system wants a password for that, mount the image yourself before; then this uses what is mounted and leaves it there:
#   udisksctl loop-setup -r -f <disc image> && udisksctl mount -b "$(losetup -n -O NAME -j <disc image>)"
set -euo pipefail
[ $# = 1 ] && [ -f "$1" ] || { echo "usage: $0 <disc image>" >&2; exit 2; }
image=$(realpath "$1")
cd "$(dirname "$(realpath "$0")")/../../.."
list=crates/duck-importer/discs/europe-2003.txt
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-3}

if ! grep -qE '^[0-9a-f]{40} ' "$list"; then
    new=$(mktemp)
    # Only a finished list gets into the file.
    cargo run --offline --release -q -p duck-importer -- sums "$image" > "$new"
    { grep '^#' "$list"; cat "$new"; } > "$new.whole"
    cat "$new.whole" > "$list"
    rm -- "$new" "$new.whole"
    echo "the list is new: $(grep -cE '^[0-9a-f]{40} ' "$list") files; please commit it"
fi

loop=
release() {
    [ -n "$loop" ] || return 0
    udisksctl unmount --no-user-interaction -b "$loop" || true
    udisksctl loop-delete --no-user-interaction -b "$loop" || true
}
trap release EXIT
mounted=
there=$(losetup -n -O NAME -j "$image" | head -1)
[ -z "$there" ] || mounted=$(findmnt -n -o TARGET "$there" | head -1 || true)
if [ -z "$mounted" ]; then
    # "Mapped file <image> as /dev/loop<n>."
    loop=$(udisksctl loop-setup --no-user-interaction -r -f "$image" | grep -oE '/dev/loop[0-9]+')
    # Some desktops mount it by themselves.
    mounted=$(findmnt -n -o TARGET "$loop" | head -1 || true)
fi
if [ -z "$mounted" ]; then
    udisksctl mount --no-user-interaction -b "$loop" || true
    mounted=$(findmnt -n -o TARGET "$loop" | head -1 || true)
fi
[ -n "$mounted" ] || { echo "$image could not be mounted" >&2; exit 1; }
echo "mounted: $mounted"
DUCK_IMAGE=$image DUCK_MOUNTED=$mounted \
    cargo test --offline --release -p duck-importer --test from_disc_to_folder -- --ignored --nocapture the_real_disc
