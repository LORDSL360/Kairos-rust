#!/bin/sh
# Runs a Windows build under Wine on a virtual screen (development on Linux only). A clean environment: Wine can abort on a crowded one.
d="${DISPLAY:-:99}"
DISPLAY="$d" xdpyinfo >/dev/null 2>&1 || { Xvfb "$d" -screen 0 1600x1000x24 >/dev/null 2>&1 & sleep 1; }
unset TMPDIR
exec env -i HOME="$HOME" PATH="$PATH" DISPLAY="$d" LANG=C.UTF-8 WINEDEBUG="${WINEDEBUG:--all}" WINEPREFIX="${WINEPREFIX:-$HOME/.wine}" \
  KAIROS_ASSETS="${KAIROS_ASSETS:-}" KAIROS_DATA="${KAIROS_DATA:-}" KAIROS_PIPE="${KAIROS_PIPE:-}" KAIROS_FAKE="${KAIROS_FAKE:-}" wine "$@"
