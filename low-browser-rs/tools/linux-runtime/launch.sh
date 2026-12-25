#!/bin/sh
# Portable and installed entry point. Determine actual current runtime on every launch.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
mode=$("$here/low-runtime-probe") || exit 1
# Verify that the exact executable really loads under the current runtime.
# A missing loader dependency or contradictory capability may fall back only
# to the separately shipped legacy binary, never to an arbitrary executable.
check() {
    [ -f "$1" ] && [ -x "$1" ] &&
        result=$("$1" --linux-runtime-capability 2>/dev/null) && [ "$result" = "$2" ]
}
case "$mode" in
    modern-staging)
        bin="$here/low-browser-modern-staging"
        if ! check "$bin" 'modern-staging; autofill-disabled'; then
            mode=legacy
        fi
        ;;
    legacy) ;;
    *) printf '%s\n' 'LOW: unknown runtime probe result; refusing launch.' >&2; exit 1 ;;
esac
if [ "$mode" = legacy ]; then
    bin="$here/low-browser-legacy"
    if ! check "$bin" 'legacy-build; autofill-disabled'; then
        printf '%s\n' 'LOW: no compatible executable can start; use supported system/runtime.' >&2
        exit 1
    fi
fi
if [ "$#" -eq 1 ] && [ "$1" = '--linux-select-variant' ]; then
    printf '%s\n' "$mode"
    exit 0
fi
exec "$bin" "$@"
