import QtQuick
import QtQuick.Controls

// A small text button: lit blue when on, a soft highlight under the pointer. Used for the status
// pill's switches and for the Fill and Stroke switches in the options bar.
Rectangle {
    id: chip
    property string text: ""
    property bool active: false
    property string tip: ""
    signal clicked()
    implicitWidth: label.implicitWidth + 16
    implicitHeight: 22
    radius: height / 2
    color: active ? Theme.accent : (m.containsMouse ? Theme.hover : "transparent")
    Behavior on color { ColorAnimation { duration: 110 } }
    Label {
        id: label
        anchors.centerIn: parent
        text: chip.text
        font.pixelSize: 12
        color: chip.active || m.containsMouse ? "white" : Theme.text
    }
    MouseArea {
        id: m
        anchors.fill: parent
        hoverEnabled: true
        onClicked: chip.clicked()
    }
    ToolTip.visible: m.containsMouse && chip.tip !== ""
    ToolTip.delay: 450
    ToolTip.text: chip.tip
}
