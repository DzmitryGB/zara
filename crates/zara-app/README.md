# zara-app

Qt 6 Qt Quick shell (M1). The UI is QML; the backend is Rust via `cxx-qt`; the
canvas is a small C++ `QQuickItem` (`cpp/tilecanvas.*`) because `cxx-qt` cannot
override `updatePaintNode`. Tiles render on the worker pool, and finished tiles
are handed to the canvas zero-copy as scene-graph textures.

## Build

Needs Qt 6 (tested with 6.8) with `qmake6` on `PATH`, plus `cmake` and a C++
compiler. On Debian: `qt6-base-dev qt6-declarative-dev cmake` and the
`qml6-module-*` packages (QtQuick, Controls, Window, Layouts, Templates).

```bash
cargo run --release -p zara-app
```

Drag to pan, scroll to zoom (4 steps per octave, about the cursor). While tiles for a
new zoom level render, tiles from the two most recent levels are drawn scaled underneath,
so zooming shows a soft image straight away rather than blank space.

## Debug environment variables

| Variable | Effect |
| --- | --- |
| `ZARA_SELFTEST=1` | Scripted pan, zoom and window resizes; prints frame-interval percentiles and the longest backend GUI-thread times, then quits. |
| `ZARA_SCREENSHOT=file.png` | Saves the canvas once all tiles are rendered, then quits. |
| `ZARA_SHOT_ZOOM=n` | With `ZARA_SCREENSHOT`: after the first full render, zoom `n` steps about the centre and save the next frame. |
| `ZARA_DELAY_MS=n` | Slow every tile down by `n` ms, to make the scaled zoom preview visible. |
| `ZARA_THREADS=N` | Render worker count (default: cores - 1). |
| `QT_QPA_PLATFORM=xcb` | Use X11. The Wayland platform has hung in this environment. |
| `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software` | Headless run for the self-test; works when the session is locked. |

A locked or hidden window is throttled by Qt to about 1 frame per second, so
frame-interval numbers from the self-test are only meaningful with a visible window
or on the offscreen platform.
