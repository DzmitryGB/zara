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

        DragHandler {
            id: drag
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
    }

    Label {
        anchors { left: parent.left; bottom: parent.bottom; margins: 8 }
        color: "#404040"
        text: backend.objectCount + " objects · zoom " + canvas.zoomIndex + " · " + canvas.tileCount + " tiles" + (backend.busy ? " · rendering" : "")
    }

    // `ZARA_SCREENSHOT=file.png` renders the first complete frame, saves it and quits.
    // With `ZARA_SHOT_ZOOM=n` it then zooms n steps about the centre and saves the very
    // next frames instead (combine with `ZARA_DELAY_MS` to catch the scaled preview).
    Timer {
        id: shot
        interval: 100
        repeat: true
        running: backend.screenshotPath() !== ""
        property int quiet: 0
        property bool zoomed: false
        function grab() {
            running = false
            console.log('screenshot: busy=' + backend.busy + ' zoom=' + canvas.zoomIndex + ' tiles=' + canvas.tileCount)
            canvas.grabToImage(function(result) {
                result.saveToFile(backend.screenshotPath())
                Qt.quit()
            })
        }
        onTriggered: {
            if (zoomed) { grab(); return }
            quiet = (!backend.busy && canvas.tileCount > 0) ? quiet + 1 : 0
            if (quiet < 3) return
            var z = backend.screenshotZoom()
            if (z !== 0) {
                zoomed = true
                canvas.zoomAt(z, canvas.width / 2, canvas.height / 2)
            } else {
                grab()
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
