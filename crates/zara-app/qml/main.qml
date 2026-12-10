import QtQuick
import QtQuick.Controls
import com.zara.app

ApplicationWindow {
    id: root
    width: 1280
    height: 800
    visible: true
    title: "Zara"
    color: "#e0e0e0"

    Backend {
        id: backend
    }

    TileCanvas {
        id: canvas
        anchors.fill: parent

        onViewChanged: backend.updateView(width * dpr, height * dpr, panX, panY, zoomIndex, dpr)

        // Middle button pans.
        DragHandler {
            id: pan
            acceptedButtons: Qt.MiddleButton
            target: null
            property real lastX: 0
            property real lastY: 0
            onActiveChanged: { lastX = 0; lastY = 0 }
            onTranslationChanged: {
                canvas.panBy(translation.x - lastX, translation.y - lastY)
                lastX = translation.x
                lastY = translation.y
            }
        }

        WheelHandler {
            id: wheel
            enabled: !tool.dragging
            property real acc: 0
            onWheel: (e) => {
                acc += e.angleDelta.y / 120
                var steps = Math.trunc(acc)
                if (steps !== 0) {
                    acc -= steps
                    canvas.zoomAt(steps, point.position.x, point.position.y)
                }
            }
        }

        // The selection tool: click, shift-click, rubber band, drag to move, and the
        // scale and rotate handles around the selection.
        MouseArea {
            id: tool
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton
            hoverEnabled: true
            cursorShape: {
                if (mode === 1 && dragging) return Qt.ClosedHandCursor
                var h = mode === 2 ? handle : hoverHandle
                switch (h) {
                case 0: case 4: return Qt.SizeFDiagCursor
                case 2: case 6: return Qt.SizeBDiagCursor
                case 1: case 5: return Qt.SizeVerCursor
                case 3: case 7: return Qt.SizeHorCursor
                case 8: return Qt.PointingHandCursor
                default: return Qt.ArrowCursor
                }
            }
            // -1 = idle, 0 = rubber band, 1 = move, 2 = scale or rotate handle
            property int mode: -1
            property int handle: -1             // handle being dragged (0-7 scale, 8 rotate)
            property int hoverHandle: -1
            property bool dragging: false
            property bool finishing: false      // drop finished; waiting for tiles before hiding the overlay
            property real startX: 0
            property real startY: 0
            property real curX: 0
            property real curY: 0
            property bool touchBand: false      // Alt held: the rubber band selects anything it touches
            // Affine currently applied to the overlay, in logical item pixels:
            // x' = a x + c y + tx, y' = b x + d y + ty
            property var shown: [1, 0, 0, 1, 0, 0]
            readonly property real handleGap: 24    // rotation handle distance above the box (px)
            readonly property real handleTol: 7     // grab radius (px)

            // Show the dragged layer once the tiles beneath it no longer contain the objects.
            function applyOverlay() {
                if (!dragging || (mode !== 1 && mode !== 2)) return
                if (backend.busy || !canvas.overlayActive) return
                if (mode === 1) {
                    shown = [1, 0, 0, 1, curX - startX, curY - startY]
                } else {
                    // World affine -> screen: same linear part, translation M*o + s*t - o,
                    // where o is the pan in logical pixels.
                    var a = backend.xfA, b = backend.xfB, c = backend.xfC, d = backend.xfD
                    var s = canvas.scale
                    var ox = canvas.panX / canvas.dpr, oy = canvas.panY / canvas.dpr
                    shown = [a, b, c, d,
                             a * ox + c * oy + s * backend.xfE - ox,
                             b * ox + d * oy + s * backend.xfF - oy]
                }
                canvas.setOverlayTransform(shown[0], shown[1], shown[2], shown[3], shown[4], shown[5])
            }

            function worldTol() { return handleTol / canvas.scale }
            function worldGap() { return handleGap / canvas.scale }

            onPressed: (m) => {
                startX = curX = m.x
                startY = curY = m.y
                dragging = false
                handle = -1
                touchBand = (m.modifiers & Qt.AltModifier) !== 0
                shown = [1, 0, 0, 1, 0, 0]
                forceActiveFocus()
                var wx = canvas.worldX(m.x), wy = canvas.worldY(m.y)
                var h = backend.selectionCount > 0 ? backend.hitHandle(wx, wy, worldTol(), worldGap()) : -1
                if (h >= 0) {
                    mode = 2
                    handle = h
                    return
                }
                var tol = 4 / canvas.scale
                mode = backend.press(wx, wy, tol, (m.modifiers & Qt.ShiftModifier) !== 0)
            }
            onPositionChanged: (m) => {
                if (!pressed) {
                    hoverHandle = backend.selectionCount > 0
                        ? backend.hitHandle(canvas.worldX(m.x), canvas.worldY(m.y), worldTol(), worldGap()) : -1
                    return
                }
                if (mode < 0) return
                curX = m.x
                curY = m.y
                touchBand = (m.modifiers & Qt.AltModifier) !== 0
                if (!dragging) {
                    if (Math.hypot(curX - startX, curY - startY) < 3) return   // still a click
                    dragging = true
                    if (mode === 1 || mode === 2) backend.beginMove()
                }
                if (mode === 2) {
                    // Shift: keep proportions (scale) or snap to 15 degrees (rotate). Alt: scale from the centre.
                    backend.updateTransform(handle,
                                            canvas.worldX(startX), canvas.worldY(startY),
                                            canvas.worldX(curX), canvas.worldY(curY),
                                            ((m.modifiers & Qt.ShiftModifier) ? 1 : 0)
                                                | ((m.modifiers & Qt.AltModifier) ? 2 : 0))
                }
                applyOverlay()
            }
            onReleased: (m) => {
                if ((mode === 1 || mode === 2) && dragging) {
                    if (mode === 1) {
                        var s = canvas.scale
                        backend.commitMove((curX - startX) / s, (curY - startY) / s)
                    } else {
                        backend.commitTransform()
                    }
                    // Keep the overlay at the drop position until the re-rendered tiles are in.
                    if (backend.busy) finishing = true
                    else canvas.clearOverlay()
                } else if (mode === 0 && dragging) {
                    backend.marquee(canvas.worldX(startX), canvas.worldY(startY),
                                    canvas.worldX(curX), canvas.worldY(curY),
                                    (m.modifiers & Qt.AltModifier) !== 0,
                                    (m.modifiers & Qt.ShiftModifier) !== 0)
                }
                mode = -1
                handle = -1
                dragging = false
            }
            onCanceled: { mode = -1; handle = -1; dragging = false }
        }

        Connections {
            target: backend
            function onBusyChanged() {
                if (!backend.busy && tool.finishing) {
                    canvas.clearOverlay()
                    tool.finishing = false
                }
                tool.applyOverlay()
            }
        }
        Connections {
            target: canvas
            function onOverlayChanged() { tool.applyOverlay() }
        }

        // Selection bounds. While a drag preview is showing it follows the overlay.
        Rectangle {
            id: selBox
            readonly property bool previewing: canvas.overlayActive
            visible: backend.selectionCount > 0 && backend.selW >= 0
            x: backend.selX * canvas.scale - canvas.panX / canvas.dpr
            y: backend.selY * canvas.scale - canvas.panY / canvas.dpr
            width: backend.selW * canvas.scale
            height: backend.selH * canvas.scale
            color: "transparent"
            border.color: "#2979ff"
            border.width: 1
            // Item space -> screen: A l + (A - I)(x, y) + t, with (a b c d tx ty) = tool.shown.
            transform: Matrix4x4 {
                matrix: {
                    var m = selBox.previewing ? tool.shown : [1, 0, 0, 1, 0, 0]
                    return Qt.matrix4x4(m[0], m[2], 0, (m[0] - 1) * selBox.x + m[2] * selBox.y + m[4],
                                        m[1], m[3], 0, m[1] * selBox.x + (m[3] - 1) * selBox.y + m[5],
                                        0, 0, 1, 0,
                                        0, 0, 0, 1)
                }
            }
        }

        // Scale handles (8) and the rotation handle, hidden while a drag preview shows.
        Repeater {
            model: 9
            delegate: Item {
                id: hnd
                required property int index
                readonly property var fx: [0, 0.5, 1, 1, 1, 0.5, 0, 0]
                readonly property var fy: [0, 0, 0, 0.5, 1, 1, 1, 0.5]
                readonly property real bx: backend.selX * canvas.scale - canvas.panX / canvas.dpr
                readonly property real by: backend.selY * canvas.scale - canvas.panY / canvas.dpr
                readonly property real bw: backend.selW * canvas.scale
                readonly property real bh: backend.selH * canvas.scale
                visible: backend.selectionCount > 0 && !canvas.overlayActive && !tool.dragging
                x: index < 8 ? bx + fx[index] * bw : bx + bw / 2
                y: index < 8 ? by + fy[index] * bh : by - tool.handleGap
                Rectangle {
                    // Stem joining the rotation handle to the box.
                    visible: hnd.index === 8
                    x: -0.5; y: 0
                    width: 1; height: tool.handleGap
                    color: "#2979ff"
                }
                Rectangle {
                    x: -width / 2; y: -height / 2
                    width: hnd.index === 8 ? 10 : 8
                    height: width
                    radius: hnd.index === 8 ? width / 2 : 0
                    color: "white"
                    border.color: "#2979ff"
                    border.width: 1
                }
            }
        }

        // Rubber band.
        Rectangle {
            visible: tool.mode === 0 && tool.dragging
            x: Math.min(tool.startX, tool.curX)
            y: Math.min(tool.startY, tool.curY)
            width: Math.abs(tool.curX - tool.startX)
            height: Math.abs(tool.curY - tool.startY)
            // Blue: select what is fully inside. Green: Alt held, select what it touches.
            color: tool.touchBand ? "#2000a050" : "#202979ff"
            border.color: tool.touchBand ? "#00a050" : "#2979ff"
            border.width: tool.touchBand ? 2 : 1
        }
    }

    Shortcut { sequences: [StandardKey.Delete, "Backspace"]; onActivated: backend.deleteSelection() }
    Shortcut { sequences: [StandardKey.Undo]; enabled: !tool.dragging; onActivated: backend.undo() }
    Shortcut { sequences: [StandardKey.Redo, "Ctrl+Y"]; enabled: !tool.dragging; onActivated: backend.redo() }
    Shortcut { sequences: [StandardKey.SelectAll]; onActivated: backend.selectAll() }
    Shortcut { sequences: ["Escape"]; onActivated: backend.clearSelection() }

    Label {
        anchors { left: parent.left; bottom: parent.bottom; margins: 8 }
        color: "#404040"
        text: backend.objectCount + " objects · " + backend.selectionCount + " selected · zoom " + canvas.zoomIndex
              + " · " + canvas.tileCount + " tiles" + (backend.busy ? " · rendering" : "")
    }

    // `ZARA_SCREENSHOT=file.png` renders the first complete frame, saves it and quits.
    // With `ZARA_SHOT_ZOOM=n` it then zooms n steps about the centre and saves the very
    // next frames instead (combine with `ZARA_DELAY_MS` to catch the scaled preview).
    // With `ZARA_SHOT_DRAG=1` it instead runs a scripted selection: rubber-band a region,
    // drag it, drop it, undo, saving file.png (selected), file-drag.png (mid-drag),
    // file-moved.png and file-undo.png.
    Timer {
        id: shot
        interval: 100
        repeat: true
        running: backend.screenshotPath() !== ""
        property int quiet: 0
        property bool zoomed: false
        property int stage: 0
        property int wait: 0
        function name(suffix) {
            var p = backend.screenshotPath()
            return suffix === "" ? p : p.replace(/\.png$/, "-" + suffix + ".png")
        }
        function save(suffix, then) {
            running = false
            canvas.grabToImage(function(result) {
                result.saveToFile(name(suffix))
                console.log('saved ' + name(suffix) + ' busy=' + backend.busy + ' sel=' + backend.selectionCount)
                if (then) { running = true; then() } else Qt.quit()
            })
        }
        function idle() { return !backend.busy && canvas.tileCount > 0 }
        onTriggered: {
            if (backend.screenshotDrag() !== "") { dragScript(); return }
            if (zoomed) { save("", null); return }
            quiet = idle() ? quiet + 1 : 0
            if (quiet < 3) return
            var z = backend.screenshotZoom()
            if (z !== 0) {
                zoomed = true
                canvas.zoomAt(z, canvas.width / 2, canvas.height / 2)
            } else {
                save("", null)
            }
        }
        // "1" or "move" drags the selection; "scale" and "rotate" use the handles.
        function dragScript() {
            var kind = backend.screenshotDrag()
            var xform = kind === "scale" || kind === "rotate"
            if (stage === 0) {                       // wait for the first full render, then select
                quiet = idle() ? quiet + 1 : 0
                if (quiet < 3) return
                backend.marquee(canvas.worldX(canvas.width * 0.25), canvas.worldY(canvas.height * 0.25),
                                canvas.worldX(canvas.width * 0.55), canvas.worldY(canvas.height * 0.6), false, false)
                stage = 1
            } else if (stage === 1) {
                stage = 2
                save("", function() { backend.beginMove() })
            } else if (stage === 2) {                // overlay ready and tiles under it re-rendered
                if (!idle() || !canvas.overlayActive) return
                tool.dragging = true
                if (xform) {
                    var x0 = backend.selX, y0 = backend.selY, w = backend.selW, h = backend.selH
                    tool.mode = 2
                    if (kind === "scale") {
                        tool.handle = 4              // SE corner, dragged out by half the box
                        backend.updateTransform(4, x0 + w, y0 + h, x0 + 1.5 * w, y0 + 1.5 * h, 0)
                    } else {
                        tool.handle = 8              // rotate handle, swept 30 degrees clockwise
                        var cx = x0 + w / 2, cy = y0 + h / 2
                        var fx = cx, fy = y0 - tool.worldGap()
                        var t = Math.PI / 6
                        var dx = fx - cx, dy = fy - cy
                        backend.updateTransform(8, fx, fy,
                                                cx + dx * Math.cos(t) - dy * Math.sin(t),
                                                cy + dx * Math.sin(t) + dy * Math.cos(t), 0)
                    }
                } else {
                    tool.mode = 1
                    tool.startX = 0; tool.startY = 0; tool.curX = 220; tool.curY = 140
                }
                tool.applyOverlay()
                stage = 3
            } else if (stage === 3) {
                stage = 4
                save("drag", function() {
                    if (xform) backend.commitTransform()
                    else backend.commitMove(220 / canvas.scale, 140 / canvas.scale)
                    tool.finishing = backend.busy
                    if (!backend.busy) canvas.clearOverlay()
                    tool.dragging = false
                    tool.mode = -1
                })
            } else if (stage === 4) {
                if (!idle() || canvas.overlayActive) return
                stage = 5
                save("moved", function() { backend.undo() })
            } else if (stage === 5) {
                if (!idle()) return
                stage = 6
                save("undo", null)
            }
        }
    }

    // `ZARA_SELFTEST=1`: scripted pan, zoom and window resizes while recording frame
    // intervals; prints a report and quits. Frame interval ~16.7 ms means no UI stall.
    FrameAnimation {
        id: selftest
        running: backend.selfTest()
        property real t: 0
        property var frames: ({ pan: [], zoom: [], resize: [] })
        property int zoomTick: 0
        property int resizeTick: 0
        onTriggered: {
            var dt = frameTime * 1000
            t += frameTime
            var phase = t < 3 ? "pan" : (t < 7 ? "zoom" : "resize")
            if (t > 1) frames[phase].push(dt)   // skip start-up
            if (phase === "pan") {
                canvas.panBy(8 * Math.cos(t * 2), 5 * Math.sin(t * 1.3))
            } else if (phase === "zoom") {
                if (Math.floor(t * 5) !== zoomTick) {      // 5 zoom steps per second
                    zoomTick = Math.floor(t * 5)
                    var dir = (zoomTick % 16) < 8 ? 1 : -1
                    canvas.zoomAt(dir, canvas.width / 2, canvas.height / 2)
                }
            } else if (t < 9.5) {
                if (Math.floor(t * 4) !== resizeTick) {    // resize 4 times a second
                    resizeTick = Math.floor(t * 4)
                    root.width = (resizeTick % 2) ? 1000 : 1280
                    root.height = (resizeTick % 2) ? 640 : 800
                }
            } else {
                running = false
                report()
                Qt.quit()
            }
        }
        function pct(a, p) {
            var s = a.slice().sort(function(x, y) { return x - y })
            return s.length ? s[Math.floor((s.length - 1) * p)] : 0
        }
        function report() {
            for (var k in frames) {
                var a = frames[k]
                console.log("selftest " + k + ": frames=" + a.length + " p50=" + pct(a, 0.5).toFixed(1)
                    + "ms p95=" + pct(a, 0.95).toFixed(1) + "ms p99=" + pct(a, 0.99).toFixed(1)
                    + "ms max=" + pct(a, 1).toFixed(1) + "ms")
            }
            console.log("selftest " + backend.stats())
        }
    }

    Component.onCompleted: {
                backend.attachCanvas(canvas)
        canvas.setView(3000 * canvas.dpr - canvas.width * canvas.dpr / 2,
                       2000 * canvas.dpr - canvas.height * canvas.dpr / 2, 0)
        backend.loadDemo(10000)
    }
}
