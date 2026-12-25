#!/bin/sh
# Explicit, offline, current-user-only install of the two staging binaries.
# Retains existing installations; no root, package-manager, symlink or network changes.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
if [ "$#" -eq 1 ] && [ "$1" = '--check' ]; then
    exec "$here/low-browser" --linux-select-variant
fi
if [ "$#" -ne 0 ]; then
    printf '%s\n' 'Usage: ./install.sh [--check]' >&2; exit 2
fi
if [ "$(id -u)" -eq 0 ]; then
    printf '%s\n' 'LOW: this is a current-user installer. Do not run as root.' >&2; exit 1
fi
mode=$("$here/low-browser" --linux-select-variant) || exit 1
for file in low-browser low-runtime-probe low-browser-legacy low-browser-modern-staging; do
    [ -f "$here/$file" ] && [ -x "$here/$file" ] || {
        printf '%s\n' "LOW: incomplete archive; missing $file." >&2; exit 1;
    }
done
root=${XDG_DATA_HOME:-${HOME:?HOME required}/.local/share}
case "$root" in /*) ;; *) printf '%s\n' 'LOW: XDG_DATA_HOME must be absolute.' >&2; exit 1 ;; esac
root=$root/low-browser-app
umask 077
mkdir -p -- "$root"
# Unique destination never overwrites an earlier executable or profile.
dest=$(mktemp -d -- "$root/low-browser-0.0.7-staging-XXXXXXXX")
for file in low-browser low-runtime-probe low-browser-legacy low-browser-modern-staging; do
    if ! install -m 700 -- "$here/$file" "$dest/$file"; then
        printf '%s\n' "LOW: incomplete installation at $dest; previous installs unchanged." >&2; exit 1
    fi
done
# Deliberately do not install portable.txt; existing ordinary profile remains at
# XDG_DATA_HOME/low-browser. Existing portable directories are untouched.
printf '%s\n' "LOW: selected $mode; autofill still disabled in both research builds." >&2
printf '%s\n' "$dest/low-browser"
