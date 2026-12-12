import QtQuick
import QtQuick.Controls

// A small floating pill at the bottom-right of the canvas, in the same dark glass as the tool dock:
// the zoom, a Fit button, and the two snap toggles. Like the dock it is an overlay, so it never
// changes the canvas's size, and it slides away and fades with the rest of the interface.
Item {
    id: pill
    // Screen pixels per document unit (1 is 100%), and the zoom step it is (4 steps per doubling).
    property real zoom: 1
    property int zoomIndex: 0
    // Lit when Fit was used and the zoom has not changed since.
    property bool fitActive: false
    // The snap actions (checkable), owned by the window so the menu and the keys share them.
    property var gridAction
    property var snapAction
    // Slide in and fade in when true, out when false.
    property bool shown: true
    signal fit()
    // The zoom presets menu (a popup, so not among the children), for the scenarios.
    readonly property alias zoomMenuPopup: zoomMenu
    // Go to the zoom step `index` (centred on the view).
    signal zoomTo(int index)
    // The presets, as zoom steps: the zoom moves in quarter-octave steps, so 150% itself does not
    // exist; 141% is the nearest step below it.
    readonly property var presets: [-8, -4, -2, 0, 2, 4, 8, 12]
    function percentOf(index) { return Math.round(Math.pow(2, index / 4) * 100) }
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
        color: Theme.glass
        border.color: Theme.divider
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

    Row {
        id: row
        anchors.centerIn: parent
        spacing: 2
        // The zoom: click for the presets.
        Rectangle {
            id: zoomButton
            objectName: "zoomReadout"
            property string text: Math.round(pill.zoom * 100) + "%"
            implicitWidth: zoomLabel.implicitWidth + 28
            implicitHeight: 22
            radius: 11
            color: zoomMenu.opened ? Theme.surfaceHover : (zoomMouse.containsMouse ? Theme.hover : "transparent")
            Behavior on color { ColorAnimation { duration: 110 } }
            Label {
                id: zoomLabel
                x: 9
                anchors.verticalCenter: parent.verticalCenter
                font.pixelSize: 12
                color: zoomMouse.containsMouse || zoomMenu.opened ? "white" : Theme.text
                text: zoomButton.text
            }
            // A small down-pointing arrow.
            Canvas {
                id: arrow
                x: parent.width - 16; y: 9; width: 8; height: 5
                onPaint: {
                    var c = getContext("2d")
                    c.reset()
                    c.fillStyle = zoomMouse.containsMouse || zoomMenu.opened ? "#ffffff" : "#a9adb8"
                    c.beginPath(); c.moveTo(0, 0); c.lineTo(8, 0); c.lineTo(4, 5); c.closePath(); c.fill()
                }
                Connections { target: zoomMouse; function onContainsMouseChanged() { arrow.requestPaint() } }
                Connections { target: zoomMenu; function onOpenedChanged() { arrow.requestPaint() } }
            }
            MouseArea {
                id: zoomMouse
                anchors.fill: parent
                hoverEnabled: true
                onClicked: zoomMenu.opened ? zoomMenu.close() : zoomMenu.open()
            }
            ToolTip.visible: zoomMouse.containsMouse && !zoomMenu.opened
            ToolTip.delay: 450
            ToolTip.text: "Zoom"
            Menu {
                id: zoomMenu
                objectName: "zoomMenu"
                y: -height - 6
                Repeater {
                    model: pill.presets
                    delegate: MenuItem {
                        required property int modelData
                        objectName: "zoomPreset" + modelData
                        text: pill.percentOf(modelData) + "%"
                        checkable: true
                        checked: pill.zoomIndex === modelData
                        autoExclusive: true
                        onTriggered: pill.zoomTo(modelData)
                    }
                }
            }
        }
        Chip { objectName: "fitChip"; text: "Fit"; tip: "Zoom to fit the whole drawing"; active: pill.fitActive; onClicked: pill.fit() }
        // A thin divider, then the two snap switches under their caption.
        Item { width: 9; height: 22; Rectangle { anchors.centerIn: parent; width: 1; height: 14; color: "#40ffffff" } }
        Label {
            height: 22
            verticalAlignment: Text.AlignVCenter
            rightPadding: 3
            font.pixelSize: 12
            color: Theme.textDim
            text: "Snap"
        }
        Chip {
            objectName: "gridChip"
            text: "Grid"; tip: "Snap to the grid (G)"
            active: pill.gridAction ? pill.gridAction.checked : false
            onClicked: if (pill.gridAction) pill.gridAction.trigger()
        }
        Chip {
            objectName: "snapChip"
            text: "Objects"; tip: "Snap to other objects (S)"
            active: pill.snapAction ? pill.snapAction.checked : false
            onClicked: if (pill.snapAction) pill.snapAction.trigger()
        }
    }
}
