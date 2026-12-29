#!/bin/sh
# Runs a Windows build under Wine on a virtual screen (development on Linux only).
export WINEDEBUG="${WINEDEBUG:--all}" WINEPREFIX="${WINEPREFIX:-$HOME/.wine}"
[ -n "$DISPLAY" ] || export DISPLAY=:99
xdpyinfo >/dev/null 2>&1 || { Xvfb "$DISPLAY" -screen 0 1600x1000x24 >/dev/null 2>&1 & sleep 1; }
exec wine "$@"
