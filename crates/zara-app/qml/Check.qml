import QtQuick
import QtQuick.Controls

// A check box that reads on the dark theme: the standard indicator's outline nearly vanishes there.
CheckBox {
    id: box
    indicator: Rectangle {
        implicitWidth: 16
        implicitHeight: 16
        x: box.leftPadding
        y: box.topPadding + (box.availableHeight - height) / 2
        radius: 3
        color: box.checked ? Theme.accent : Theme.field
        border.color: box.checked ? Theme.accent : Theme.borderStrong
        Canvas {
            anchors.centerIn: parent
            width: 10; height: 8
            visible: box.checked
            onPaint: {
                var c = getContext("2d")
                c.reset()
                c.strokeStyle = "white"; c.lineWidth = 1.8; c.lineCap = "round"; c.lineJoin = "round"
                c.beginPath(); c.moveTo(1, 4); c.lineTo(3.8, 7); c.lineTo(9, 1); c.stroke()
            }
        }
    }
}
