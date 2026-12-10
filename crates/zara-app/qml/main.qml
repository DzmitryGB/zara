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

        // The selection tool: click, shift-click, rubber band, drag to move.
        MouseArea {
            id: tool
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton
            // -1 = idle, 0 = rubber band, 1 = move
            property int mode: -1
            property bool dragging: false
            property bool finishing: false      // drop finished; waiting for tiles before hiding the overlay
            property real startX: 0
            property real startY: 0
            property real curX: 0
            property real curY: 0
            property bool touchBand: false      // Alt held: the rubber band selects anything it touches
            property real shownDx: 0            // overlay offset actually applied (logical px)
            property real shownDy: 0

            // Show the dragged layer once the tiles beneath it no longer contain the objects.
            function applyOffset() {
                if (mode === 1 && dragging && !backend.busy && canvas.overlayActive) {
                    shownDx = curX - startX
                    shownDy = curY - startY
                    canvas.setOverlayOffset(shownDx, shownDy)
                }
            }

            onPressed: (m) => {
                var tol = 4 / canvas.scale
                mode = backend.press(canvas.worldX(m.x), canvas.worldY(m.y), tol, (m.modifiers & Qt.ShiftModifier) !== 0)
                startX = curX = m.x
                startY = curY = m.y
                dragging = false
                touchBand = (m.modifiers & Qt.AltModifier) !== 0
                shownDx = shownDy = 0
                forceActiveFocus()
            }
            onPositionChanged: (m) => {
                if (!pressed || mode < 0) return
                curX = m.x
                curY = m.y
                touchBand = (m.modifiers & Qt.AltModifier) !== 0
                if (!dragging) {
                    if (Math.hypot(curX - startX, curY - startY) < 3) return   // still a click
                    dragging = true
                    if (mode === 1) backend.beginMove()
                }
                applyOffset()
            }
            onReleased: (m) => {
                if (mode === 1 && dragging) {
                    var s = canvas.scale
                    backend.commitMove((curX - startX) / s, (curY - startY) / s)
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
                dragging = false
            }
            onCanceled: { mode = -1; dragging = false }
        }

        Connections {
            target: backend
            function onBusyChanged() {
                if (!backend.busy && tool.finishing) {
                    canvas.clearOverlay()
                    tool.finishing = false
                }
                tool.applyOffset()
            }
        }
        Connections {
            target: canvas
            function onOverlayChanged() { tool.applyOffset() }
        }

        // Selection bounds (follows the dragged overlay).
        Rectangle {
            id: selBox
            visible: backend.selectionCount > 0 && backend.selW > 0
            x: backend.selX * canvas.scale - canvas.panX / canvas.dpr + (canvas.overlayActive ? tool.shownDx : 0)
            y: backend.selY * canvas.scale - canvas.panY / canvas.dpr + (canvas.overlayActive ? tool.shownDy : 0)
            width: backend.selW * canvas.scale
            height: backend.selH * canvas.scale
            color: "transparent"
            border.color: "#2979ff"
            border.width: 1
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
            if (backend.screenshotDrag()) { dragScript(); return }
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
        function dragScript() {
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
                canvas.setOverlayOffset(220, 140)
                tool.shownDx = 220; tool.shownDy = 140
                stage = 3
            } else if (stage === 3) {
                stage = 4
                save("drag", function() {
                    backend.commitMove(220 / canvas.scale, 140 / canvas.scale)
                    tool.shownDx = 220; tool.shownDy = 140
                    tool.finishing = backend.busy
                    if (!backend.busy) canvas.clearOverlay()
                })
            } else if (stage === 4) {
                if (!idle() || canvas.overlayActive) return
                tool.shownDx = 0; tool.shownDy = 0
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
