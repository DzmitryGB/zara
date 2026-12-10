#!/usr/bin/env bash
# Start the most recent release build of Zara. Qt's Wayland platform hangs on some setups, so
# use X11 (XWayland) unless the caller chose a platform.
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export QT_QPA_PLATFORM="${QT_QPA_PLATFORM:-xcb}"
exec "$here/target/release/zara-app" "$@"
