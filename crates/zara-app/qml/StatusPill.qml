import QtQuick
import QtQuick.Controls

// A small floating pill at the bottom-right of the canvas, in the same dark glass as the tool dock:
// the zoom, a Fit button, and the two snap toggles. Like the dock it is an overlay, so it never
// changes the canvas's size, and it slides away and fades with the rest of the interface.
Item {
    id: pill
    // Screen pixels per document unit (1 is 100%).
    property real zoom: 1
    // The snap actions (checkable), owned by the window so the menu and the keys share them.
    property var gridAction
    property var snapAction
    // Slide in and fade in when true, out when false.
    property bool shown: true
    signal fit()

    readonly property int gap: 10
    width: row.implicitWidth + 14
    height: 30
    anchors.right: parent.right
    anchors.rightMargin: gap
    anchors.bottom: parent.bottom
    anchors.bottomMargin: shown ? gap : -(height + 8)
    opacity: shown ? 1 : 0
    visible: opacity > 0.01
    Behavior on anchors.bottomMargin { NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }
    Behavior on opacity { NumberAnimation { duration: 140 } }

    Rectangle {
        anchors.fill: parent
        radius: 15
        color: "#e61c1d21"
        border.color: "#33ffffff"
        border.width: 1
        // A click on the pill's own background must not reach the canvas under it.
        MouseArea { anchors.fill: parent; hoverEnabled: true }
    }

    // A small text button: lit blue when on, a soft highlight under the pointer.
    component Chip: Rectangle {
        id: chip
        property string text: ""
        property bool active: false
        property string tip: ""
        signal clicked()
        implicitWidth: label.implicitWidth + 16
        implicitHeight: 22
        radius: 11
        color: active ? "#3d7bf7" : (m.containsMouse ? "#30ffffff" : "transparent")
        Behavior on color { ColorAnimation { duration: 110 } }
        Label {
            id: label
            anchors.centerIn: parent
            text: chip.text
            font.pixelSize: 12
            color: chip.active || m.containsMouse ? "white" : "#d4d7de"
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

    Row {
        id: row
        anchors.centerIn: parent
        spacing: 2
        Label {
            objectName: "zoomReadout"
            width: 46
            height: 22
            horizontalAlignment: Text.AlignRight
            verticalAlignment: Text.AlignVCenter
            rightPadding: 6
            font.pixelSize: 12
            color: "#d4d7de"
            text: Math.round(pill.zoom * 100) + "%"
        }
        Chip { objectName: "fitChip"; text: "Fit"; tip: "Zoom to fit the whole drawing"; onClicked: pill.fit() }
        Chip {
            objectName: "gridChip"
            text: "Grid"; tip: "Snap to the grid (G)"
            active: pill.gridAction ? pill.gridAction.checked : false
            onClicked: if (pill.gridAction) pill.gridAction.trigger()
        }
        Chip {
            objectName: "snapChip"
            text: "Snap"; tip: "Snap to other objects (S)"
            active: pill.snapAction ? pill.snapAction.checked : false
            onClicked: if (pill.snapAction) pill.snapAction.trigger()
        }
    }
}
