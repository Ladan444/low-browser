#!/bin/bash
# Pure selection test with harmless ABI fixtures, never installed as system libs.
set -euo pipefail
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
cat > "$root/webkit.c" <<'C'
unsigned int webkit_get_major_version(void) { return MAJOR; }
unsigned int webkit_get_minor_version(void) { return MINOR; }
#ifdef CALL
void webkit_web_view_call_async_javascript_function(void) {}
#endif
#ifdef FINISH
void webkit_web_view_call_async_javascript_function_finish(void) {}
#endif
C
for variant in legacy modern-staging; do
  case "$variant" in legacy) capability='legacy-build; autofill-disabled' ;; modern-staging) capability='modern-staging; autofill-disabled' ;; esac
  cat > "$root/$variant" <<SH
#!/bin/sh
if [ "\$#" -eq 1 ] && [ "\$1" = '--linux-runtime-capability' ]; then
    printf '%s\\n' '$capability'; exit 0
fi
printf '%s\\n' '$variant' "\$@"
SH
  chmod +x "$root/$variant"
done
"$here/package-candidate.sh" "$root/legacy" "$root/modern-staging" "$root/archive"
archive="$root/archive"
fixture="$root/lib"
mkdir "$fixture"
set_runtime() { cc -shared -fPIC "$root/webkit.c" "$@" -o "$fixture/libwebkit2gtk-4.1.so.0"; }
selected() { LD_LIBRARY_PATH="$fixture" "$archive/low-browser" --linux-select-variant; }
set_runtime -DMAJOR=2 -DMINOR=38 -DCALL -DFINISH
[ "$(selected)" = legacy ]
set_runtime -DMAJOR=2 -DMINOR=39 -DCALL -DFINISH
[ "$(selected)" = legacy ]
set_runtime -DMAJOR=2 -DMINOR=40 -DCALL
[ "$(selected)" = legacy ]
set_runtime -DMAJOR=2 -DMINOR=40 -DFINISH
[ "$(selected)" = legacy ]
set_runtime -DMAJOR=2 -DMINOR=40 -DCALL -DFINISH
[ "$(selected)" = modern-staging ]
[ "$(LD_LIBRARY_PATH="$fixture" "$archive/low-browser" --profile 'two words')" = $'modern-staging\n--profile\ntwo words' ]
# A modern loader/runtime disagreement must only select the valid legacy binary.
cp "$archive/low-browser-modern-staging" "$root/modern-good"
printf '#!/bin/sh\nexit 127\n' > "$archive/low-browser-modern-staging"
[ "$(selected)" = legacy ]
cp "$root/modern-good" "$archive/low-browser-modern-staging"
set_runtime -DMAJOR=2 -DMINOR=37 -DCALL -DFINISH
if selected >/dev/null 2>&1; then echo 'unsupported runtime accepted'; exit 1; fi
set_runtime -DMAJOR=3 -DMINOR=0 -DCALL -DFINISH
if selected >/dev/null 2>&1; then echo 'unknown ABI accepted'; exit 1; fi
printf 'not a shared object\n' > "$fixture/libwebkit2gtk-4.1.so.0"
if selected >/dev/null 2>&1; then echo 'failed loader accepted'; exit 1; fi
# Real entry point in a disposable HOME; prove check is non-mutating and
# install does not touch data or the first installation. No sudo or network.
set_runtime -DMAJOR=2 -DMINOR=40 -DCALL -DFINISH
export HOME="$root/home" XDG_DATA_HOME="$root/home/user data" LD_LIBRARY_PATH="$fixture"
mkdir -p "$XDG_DATA_HOME/low-browser" "$archive/data"
printf 'profile bytes\n' > "$XDG_DATA_HOME/low-browser/state.json"
printf 'portable bytes\n' > "$archive/data/state.json"
[ "$("$archive/install.sh" --check)" = modern-staging ]
[ ! -e "$XDG_DATA_HOME/low-browser-app" ]
if [ "$(id -u)" -ne 0 ]; then
    first=$("$archive/install.sh")
    [ "$("$first" --version)" = $'modern-staging\n--version' ]
    [ ! -e "$(dirname -- "$first")/portable.txt" ]
    set_runtime -DMAJOR=2 -DMINOR=38
    [ "$("$first" --linux-select-variant)" = legacy ]
    second=$("$archive/install.sh")
    [ "$first" != "$second" ]
    [ -x "$first" ] && [ -x "$second" ]
    [ "$(cat "$XDG_DATA_HOME/low-browser/state.json")" = 'profile bytes' ]
    [ "$(cat "$archive/data/state.json")" = 'portable bytes' ]
    [ "$("$second" --linux-select-variant)" = legacy ]
else
    echo 'Root refusal verified; nonroot install requires separate run.'
    if "$archive/install.sh"; then exit 1; fi
fi
printf '%s\n' 'Linux selector and explicit install fixture passed.'
