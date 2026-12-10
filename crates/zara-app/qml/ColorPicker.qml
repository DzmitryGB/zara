import QtQuick
import QtQuick.Controls

// An HSV colour picker: a saturation/value square, hue and alpha bars, and a hex field.
// `value` is set by the owner; `picked(c)` fires as the user changes it.
Item {
    id: picker
    property color value: "#000000"
    signal picked(color c)

    implicitWidth: 224
    implicitHeight: 200

    // The colour being edited, kept as HSV so greys keep their hue while you drag.
    property real hue: 0
    property real sat: 0
    property real val: 0
    property real alpha: 1
    property bool dragging: false

    function syncFromValue() {
        if (dragging) return                       // our own edits are in flight
        var c = picker.value
        if (c.hsvHue >= 0) hue = c.hsvHue          // greys report no hue: keep the old one
        sat = c.hsvSaturation
        val = c.hsvValue
        alpha = c.a
    }
    onValueChanged: syncFromValue()
    Component.onCompleted: syncFromValue()

    function emitPicked() { picked(Qt.hsva(hue, sat, val, alpha)) }

    // Saturation (left to right) and value (top to bottom) at the current hue.
    Rectangle {
        id: sv
        width: parent.width
        height: 110
        radius: 3
        color: Qt.hsva(picker.hue, 1, 1, 1)
        Rectangle {
            anchors.fill: parent; radius: 3
            gradient: Gradient {
                orientation: Gradient.Horizontal
                GradientStop { position: 0; color: "#ffffffff" }
                GradientStop { position: 1; color: "#00ffffff" }
            }
        }
        Rectangle {
            anchors.fill: parent; radius: 3
            gradient: Gradient {
                GradientStop { position: 0; color: "#00000000" }
                GradientStop { position: 1; color: "#ff000000" }
            }
        }
        Rectangle {
            x: picker.sat * sv.width - width / 2
            y: (1 - picker.val) * sv.height - height / 2
            width: 12; height: 12; radius: 6
            color: "transparent"
            border.color: "white"; border.width: 2
            Rectangle { anchors.fill: parent; anchors.margins: -1; radius: width / 2; color: "transparent"; border.color: "#80000000"; border.width: 1 }
        }
        MouseArea {
            anchors.fill: parent
            function pick(m) {
                picker.sat = Math.max(0, Math.min(1, m.x / width))
                picker.val = 1 - Math.max(0, Math.min(1, m.y / height))
                picker.emitPicked()
            }
            onPressed: (m) => { picker.dragging = true; pick(m) }
            onPositionChanged: (m) => { if (pressed) pick(m) }
            onReleased: picker.dragging = false
        }
    }

    // Hue bar.
    Rectangle {
        id: hueBar
        y: sv.height + 8
        width: parent.width
        height: 14
        radius: 3
        gradient: Gradient {
            orientation: Gradient.Horizontal
            GradientStop { position: 0.0 / 6; color: Qt.hsva(0.0 / 6, 1, 1, 1) }
            GradientStop { position: 1.0 / 6; color: Qt.hsva(1.0 / 6, 1, 1, 1) }
            GradientStop { position: 2.0 / 6; color: Qt.hsva(2.0 / 6, 1, 1, 1) }
            GradientStop { position: 3.0 / 6; color: Qt.hsva(3.0 / 6, 1, 1, 1) }
            GradientStop { position: 4.0 / 6; color: Qt.hsva(4.0 / 6, 1, 1, 1) }
            GradientStop { position: 5.0 / 6; color: Qt.hsva(5.0 / 6, 1, 1, 1) }
            GradientStop { position: 6.0 / 6; color: Qt.hsva(0.0, 1, 1, 1) }
        }
        Rectangle {
            x: picker.hue * hueBar.width - width / 2
            y: -2
            width: 6; height: parent.height + 4; radius: 2
            color: "white"; border.color: "#60000000"
        }
        MouseArea {
            anchors.fill: parent
            function pick(m) {
                picker.hue = Math.max(0, Math.min(0.9999, m.x / width))
                picker.emitPicked()
            }
            onPressed: (m) => { picker.dragging = true; pick(m) }
            onPositionChanged: (m) => { if (pressed) pick(m) }
            onReleased: picker.dragging = false
        }
    }

    // Alpha bar over a checkerboard.
    Rectangle {
        id: alphaBar
        y: hueBar.y + hueBar.height + 8
        width: parent.width
        height: 14
        radius: 3
        color: "#ffffff"
        clip: true
        Grid {
            rows: 2; columns: Math.ceil(parent.width / 7)
            Repeater {
                model: Math.max(0, 2 * Math.ceil(alphaBar.width / 7))
                Rectangle {
                    width: 7; height: 7
                    color: ((index % Math.ceil(alphaBar.width / 7)) + Math.floor(index / Math.ceil(alphaBar.width / 7))) % 2 ? "#c8c8c8" : "#ffffff"
                }
            }
        }
        Rectangle {
            anchors.fill: parent; radius: 3
            gradient: Gradient {
                orientation: Gradient.Horizontal
                GradientStop { position: 0; color: Qt.hsva(picker.hue, picker.sat, picker.val, 0) }
                GradientStop { position: 1; color: Qt.hsva(picker.hue, picker.sat, picker.val, 1) }
            }
        }
        Rectangle {
            x: picker.alpha * alphaBar.width - width / 2
            y: -2
            width: 6; height: parent.height + 4; radius: 2
            color: "white"; border.color: "#60000000"
        }
        MouseArea {
            anchors.fill: parent
            function pick(m) {
                picker.alpha = Math.max(0, Math.min(1, m.x / width))
                picker.emitPicked()
            }
            onPressed: (m) => { picker.dragging = true; pick(m) }
            onPositionChanged: (m) => { if (pressed) pick(m) }
            onReleased: picker.dragging = false
        }
    }

    // Hex entry: #rrggbb, or #aarrggbb for transparency.
    TextField {
        id: hex
        y: alphaBar.y + alphaBar.height + 8
        width: parent.width
        height: 30
        font.family: "monospace"
        text: String(Qt.hsva(picker.hue, picker.sat, picker.val, picker.alpha))
        validator: RegularExpressionValidator { regularExpression: /^#([0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/ }
        onEditingFinished: {
            if (acceptableInput) {
                var c = Qt.color(text)
                picker.value = c
                picker.picked(c)
            }
        }
    }
}
