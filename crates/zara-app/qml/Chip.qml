import QtQuick
import QtQuick.Controls

// A small text button: lit blue when on, a soft highlight under the pointer. Used for the status
// pill's switches and for the Fill and Stroke switches in the options bar.
Rectangle {
    id: chip
    property string text: ""
    property bool active: false
    property string tip: ""
    // A small arrow after the text, for a button that opens a menu.
    property bool caret: false
    // Set while the chip's own menu is open, so the tooltip does not sit on top of it.
    property bool quiet: false
    // Something drawn before the text, such as an icon: declare it as the chip's child and give its width.
    default property alias leading: leadingSlot.data
    property real leadingWidth: 0
    readonly property bool hovered: m.containsMouse
    signal clicked()
    readonly property real gap: leadingWidth > 0 && text !== "" ? 6 : 0
    implicitWidth: 8 + leadingWidth + gap + (text !== "" ? label.implicitWidth : 0) + 8 + (caret ? 11 : 0)
    implicitHeight: 22
    radius: height / 2
    color: active ? Theme.accent : (m.containsMouse ? Theme.hover : "transparent")
    Behavior on color { ColorAnimation { duration: 110 } }
    Item { id: leadingSlot; x: 8; width: chip.leadingWidth; height: parent.height }
    Label {
        id: label
        visible: chip.text !== ""
        x: 8 + chip.leadingWidth + chip.gap
        anchors.verticalCenter: parent.verticalCenter
        text: chip.text
        font.pixelSize: 12
        color: chip.active || m.containsMouse ? "white" : Theme.text
    }
    Label {
        visible: chip.caret
        x: chip.width - 17
        anchors.verticalCenter: parent.verticalCenter
        text: "\u25BE"
        font.pixelSize: 12
        color: chip.active || m.containsMouse ? "white" : Theme.textDim
    }
    MouseArea {
        id: m
        anchors.fill: parent
        hoverEnabled: true
        onClicked: chip.clicked()
    }
    ToolTip.visible: m.containsMouse && chip.tip !== "" && !chip.quiet
    ToolTip.delay: 450
    ToolTip.text: chip.tip
}
