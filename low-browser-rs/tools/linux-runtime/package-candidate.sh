#!/bin/sh
# Development-only package; normal Linux/Windows release artifacts are unaffected.
set -eu
[ "$#" -eq 3 ] || { printf '%s\n' 'Usage: package-candidate.sh LEGACY MODERN OUT' >&2; exit 2; }
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
legacy=$1 modern=$2 out=$3
[ ! -e "$out" ] || { printf '%s\n' 'Output directory must not already exist.' >&2; exit 1; }
mkdir -p -- "$out"
cc -std=c11 -O2 -Wall -Wextra -Werror "$here/probe.c" -ldl -o "$out/low-runtime-probe"
install -m 755 -- "$legacy" "$out/low-browser-legacy"
install -m 755 -- "$modern" "$out/low-browser-modern-staging"
install -m 755 -- "$here/launch.sh" "$out/low-browser"
install -m 755 -- "$here/install.sh" "$out/install.sh"
printf '1\n' > "$out/portable.txt"
cp -- "$here/README.md" "$out/README.md"
