import QtQuick
import QtQuick.Controls

// The right-hand panel: collapsible sections, and the whole panel folds to a thin strip.
Rectangle {
    id: panel
    required property var backend
    property bool expanded: true
    // Which colour picker is open: "", "fill" or "stroke".
    property string pickerOpen: ""

    width: expanded ? 248 : 26
    color: "#f4f4f4"

    Rectangle { width: 1; height: parent.height; color: "#c8c8c8" }   // left edge

    Button {
        id: fold
        anchors { top: parent.top; left: parent.left; margins: 2 }
        width: 22; height: 24
        flat: true
        text: panel.expanded ? "»" : "«"
        onClicked: panel.expanded = !panel.expanded
        ToolTip.visible: hovered
        ToolTip.text: panel.expanded ? "Collapse panel" : "Expand panel"
    }

    Flickable {
        anchors { top: fold.bottom; topMargin: 4; left: parent.left; leftMargin: 1; right: parent.right; bottom: parent.bottom }
        visible: panel.expanded
        contentHeight: column.implicitHeight
        clip: true
        boundsBehavior: Flickable.StopAtBounds

        Column {
            id: column
            width: parent.width
            spacing: 6

            Section {
                id: props
                title: "Properties"
                width: column.width

                Label {
                    visible: panel.backend.selectionCount === 0
                    text: "Nothing selected"
                    color: "#808080"
                }

                // Fill.
                Row {
                    visible: panel.backend.selectionCount > 0
                    spacing: 8
                    CheckBox {
                        id: fillOn
                        text: "Fill"
                        checked: panel.backend.styleFillOn
                        onToggled: panel.backend.setFill(panel.backend.styleFill, checked)
                    }
                    Rectangle {
                        width: 56; height: 24; radius: 3
                        anchors.verticalCenter: parent.verticalCenter
                        color: panel.backend.styleFill
                        opacity: panel.backend.styleFillOn ? 1 : 0.35
                        border.color: panel.pickerOpen === "fill" ? "#2979ff" : "#808080"
                        border.width: panel.pickerOpen === "fill" ? 2 : 1
                        MouseArea {
                            anchors.fill: parent
                            onClicked: panel.pickerOpen = panel.pickerOpen === "fill" ? "" : "fill"
                        }
                    }
                }
                ColorPicker {
                    visible: panel.backend.selectionCount > 0 && panel.pickerOpen === "fill"
                    width: parent.width
                    value: Qt.color(panel.backend.styleFill === "" ? "#000000" : panel.backend.styleFill)
                    onPicked: (c) => panel.backend.setFill(String(c), true)
                }

                // Stroke.
                Row {
                    visible: panel.backend.selectionCount > 0
                    spacing: 8
                    CheckBox {
                        text: "Stroke"
                        checked: panel.backend.styleStrokeOn
                        onToggled: panel.backend.setStroke(panel.backend.styleStroke === "" ? "#000000" : panel.backend.styleStroke, checked)
                    }
                    Rectangle {
                        width: 56; height: 24; radius: 3
                        anchors.verticalCenter: parent.verticalCenter
                        color: panel.backend.styleStroke === "" ? "#000000" : panel.backend.styleStroke
                        opacity: panel.backend.styleStrokeOn ? 1 : 0.35
                        border.color: panel.pickerOpen === "stroke" ? "#2979ff" : "#808080"
                        border.width: panel.pickerOpen === "stroke" ? 2 : 1
                        MouseArea {
                            anchors.fill: parent
                            onClicked: panel.pickerOpen = panel.pickerOpen === "stroke" ? "" : "stroke"
                        }
                    }
                }
                ColorPicker {
                    visible: panel.backend.selectionCount > 0 && panel.pickerOpen === "stroke"
                    width: parent.width
                    value: Qt.color(panel.backend.styleStroke === "" ? "#000000" : panel.backend.styleStroke)
                    onPicked: (c) => panel.backend.setStroke(String(c), true)
                }

                // Stroke width, in tenths of a unit.
                Row {
                    visible: panel.backend.selectionCount > 0
                    spacing: 8
                    enabled: panel.backend.styleStrokeOn
                    Label { text: "Width"; anchors.verticalCenter: parent.verticalCenter }
                    SpinBox {
                        id: widthBox
                        from: 0; to: 2000; stepSize: 5
                        editable: true
                        value: Math.round(panel.backend.styleStrokeWidth * 10)
                        textFromValue: (v) => (v / 10).toFixed(1)
                        valueFromText: (t) => Math.round(parseFloat(t) * 10)
                        onValueModified: panel.backend.setStrokeWidth(value / 10)
                    }
                }
            }
        }
    }
}
