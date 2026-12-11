import QtQuick
import QtQuick.Controls

// The options bar: a strip under the menu bar with what applies to the selection and the active
// tool, wrapping onto a second row when the window is narrow. It is docked (the canvas sits below
// it), so it changes the canvas's size when it appears, wraps or hides, but never while animating.
Rectangle {
    id: bar
    required property var backend
    // Whether a width or height typed in one box also sets the other, keeping the proportions.
    property bool linked: false
    // Extra controls pinned to the right end (the snap buttons).
    default property alias extras: extraRow.data
    // Typing is done (Enter, Escape or leaving the box): the window should take the keyboard back.
    signal done()

    color: "#f4f4f4"
    implicitHeight: Math.max(flow.implicitHeight, extraRow.implicitHeight) + 12
    height: implicitHeight
    clip: true

    Rectangle { anchors { left: parent.left; right: parent.right; bottom: parent.bottom } height: 1; color: "#c8c8c8" }

    // Numbers shown in the boxes: up to two decimals, no trailing zeros.
    function fmt(v) { return String(Number((v || 0).toFixed(2))) }

    // One labelled number box. Commits on Enter or when it loses focus; Escape puts the old number
    // back. A TextField, not a SpinBox: nothing to nudge, and Tab moves on to the next box.
    component NumberBox: Row {
        id: nb
        property string label: ""
        property real value: 0
        property string unit: "px"
        property alias field: tf
        property bool active: true
        signal committed(real v)
        spacing: 4
        enabled: active
        opacity: active ? 1 : 0.45
        function refresh() { tf.text = bar.fmt(nb.value) }
        onValueChanged: refresh()
        Component.onCompleted: refresh()
        Label { text: nb.label; anchors.verticalCenter: parent.verticalCenter }
        TextField {
            id: tf
            width: 74
            height: 28
            selectByMouse: true
            horizontalAlignment: Text.AlignRight
            validator: DoubleValidator { bottom: 0.01; top: 1000000; decimals: 2; notation: DoubleValidator.StandardNotation }
            onAccepted: { focus = false }                       // Enter: leaving the box commits it
            onEditingFinished: {
                var v = parseFloat(text.replace(",", "."))
                if (isFinite(v) && v > 0 && Math.abs(v - nb.value) > 1e-9) nb.committed(v)
                nb.refresh()
                // Hand the keyboard back to the canvas, unless Tab is carrying it to the other box
                // (checked a moment later, once the focus has settled).
                Qt.callLater(function() { if (!wBox.field.activeFocus && !hBox.field.activeFocus) bar.done() })
            }
            Keys.onEscapePressed: { nb.refresh(); focus = false }
            // Leaving with something half-typed that is not a valid size puts the old number back.
            onActiveFocusChanged: if (!activeFocus) nb.refresh()
        }
        Label { text: nb.unit; color: "#808080"; anchors.verticalCenter: parent.verticalCenter }
    }

    Item {
        anchors { fill: parent; margins: 6 }

        Flow {
            id: flow
            anchors { left: parent.left; right: extraRow.left; rightMargin: 12; top: parent.top }
            spacing: 14

            // ---- Size ----
            Row {
                id: sizeRow
                spacing: 4
                readonly property bool has: bar.backend.selectionCount > 0 && bar.backend.geomW > 0
                NumberBox {
                    id: wBox
                    objectName: "sizeW"
                    label: "W"
                    value: bar.backend.geomW
                    active: sizeRow.has
                    onCommitted: (v) => {
                        var h = bar.linked && bar.backend.geomW > 1e-9 ? v * bar.backend.geomH / bar.backend.geomW : bar.backend.geomH
                        bar.backend.applySelectionSize(v, h)
                    }
                    field.KeyNavigation.tab: hBox.field
                }
                // The proportion lock: two chain links, overlapping when joined and apart when not.
                Item {
                    id: chain
                    objectName: "sizeLink"
                    width: 30; height: 28
                    opacity: sizeRow.has ? 1 : 0.45
                    Rectangle {
                        width: 14; height: 9; radius: 4.5; y: 9.5; x: bar.linked ? 4.5 : 1
                        color: "transparent"; border.width: 1.8; border.color: bar.linked ? "#2979ff" : "#707070"
                        Behavior on x { NumberAnimation { duration: 90 } }
                    }
                    Rectangle {
                        width: 14; height: 9; radius: 4.5; y: 9.5; x: bar.linked ? 11.5 : 15
                        color: "transparent"; border.width: 1.8; border.color: bar.linked ? "#2979ff" : "#707070"
                        Behavior on x { NumberAnimation { duration: 90 } }
                    }
                    Rectangle { anchors.fill: parent; radius: 5; color: chainMouse.containsMouse ? "#1a000000" : "transparent" }
                    MouseArea {
                        id: chainMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        onClicked: bar.linked = !bar.linked
                    }
                    ToolTip.visible: chainMouse.containsMouse
                    ToolTip.delay: 400
                    ToolTip.text: bar.linked ? "Width and height change together. Click to change them separately."
                                             : "Width and height change separately. Click to keep the proportions."
                }
                NumberBox {
                    id: hBox
                    objectName: "sizeH"
                    label: "H"
                    value: bar.backend.geomH
                    active: sizeRow.has && bar.backend.geomH > 0
                    onCommitted: (v) => {
                        var w = bar.linked && bar.backend.geomH > 1e-9 ? v * bar.backend.geomW / bar.backend.geomH : bar.backend.geomW
                        bar.backend.applySelectionSize(w, v)
                    }
                    field.KeyNavigation.tab: wBox.field
                }
            }
        }

        Row {
            id: extraRow
            anchors { right: parent.right; top: parent.top }
            spacing: 4
        }
    }
}
