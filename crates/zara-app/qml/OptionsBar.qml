import QtQuick
import QtQuick.Controls

// The options bar: a strip under the menu bar with what applies to the selection and the active
// tool, wrapping onto more rows when the window is narrow. It is docked (the canvas sits below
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

    readonly property bool hasSel: backend.selectionCount > 0
    // The colour popup (fill or stroke), for the scenarios to look at.
    readonly property alias pickerPopup: pop

    color: "#f4f4f4"
    implicitHeight: Math.max(flow.implicitHeight, extraRow.implicitHeight) + 12
    height: implicitHeight
    clip: true

    Rectangle { anchors { left: parent.left; right: parent.right; bottom: parent.bottom } height: 1; color: "#c8c8c8" }

    // Numbers shown in the boxes: up to two decimals, no trailing zeros.
    function fmt(v) { return String(Number((v || 0).toFixed(2))) }

    // The fill swatch (for the scenarios to click or open).
    function fillSwatch() { return findByName(bar, "fillSwatch") }
    function findByName(item, name) {
        if (item.objectName === name) return item
        for (var i = 0; i < item.children.length; ++i) { var r = findByName(item.children[i], name); if (r) return r }
        return null
    }

    // Open (or close, if already open for it) the colour popup under `item`, for "fill" or "stroke".
    function openPicker(which, item) {
        if (pop.opened && pop.which === which) { pop.close(); return }
        pop.which = which
        var p = item.mapToItem(Overlay.overlay, 0, item.height + 4)
        pop.x = Math.max(4, Math.min(p.x, Overlay.overlay.width - pop.width - 4))
        pop.y = p.y
        pop.open()
    }

    // One labelled number box. Commits on Enter or when it loses focus; Escape puts the old number
    // back. A TextField, not a SpinBox: nothing to nudge, and Tab moves on to the next box.
    component NumberBox: Row {
        id: nb
        property string label: ""
        property real value: 0
        property string unit: "px"
        property real minimum: 0.01
        property alias field: tf
        property bool active: true
        signal committed(real v)
        spacing: 4
        enabled: active
        opacity: active ? 1 : 0.45
        function refresh() { tf.text = bar.fmt(nb.value) }
        onValueChanged: refresh()
        Component.onCompleted: refresh()
        Label { text: nb.label; visible: text !== ""; anchors.verticalCenter: parent.verticalCenter }
        TextField {
            id: tf
            width: 74
            height: 28
            selectByMouse: true
            horizontalAlignment: Text.AlignRight
            validator: DoubleValidator { bottom: nb.minimum; top: 1000000; decimals: 2; notation: DoubleValidator.StandardNotation }
            onAccepted: { focus = false }                       // Enter: leaving the box commits it
            onEditingFinished: {
                var v = parseFloat(text.replace(",", "."))
                if (isFinite(v) && v >= nb.minimum && Math.abs(v - nb.value) > 1e-9) nb.committed(v)
                nb.refresh()
                // Hand the keyboard back to the canvas, unless Tab is carrying it to the other box
                // (checked a moment later, once the focus has settled).
                Qt.callLater(function() {
                    var f = bar.Window.window ? bar.Window.window.activeFocusItem : null
                    if (!(f && f.cursorPosition !== undefined)) bar.done()
                })
            }
            Keys.onEscapePressed: { nb.refresh(); focus = false }
            // Leaving with something half-typed that is not a valid number puts the old one back.
            onActiveFocusChanged: if (!activeFocus) nb.refresh()
        }
        Label { text: nb.unit; visible: text !== ""; color: "#808080"; anchors.verticalCenter: parent.verticalCenter }
    }

    // A compact slider with its label and value: a percentage (0 is solid, 100 invisible) or, with
    // another unit and range, an angle. A slider rather than a number box on purpose: an editable
    // box keeps the keyboard focus after a click and swallows Ctrl+Z.
    component FadeSlider: Row {
        id: fr
        property string label: ""
        property string unit: "%"
        property real to: 100
        property real step: 1
        property real percent: 0
        property alias slider: sld
        signal edited(real percent)
        spacing: 4
        Label { text: fr.label; anchors.verticalCenter: parent.verticalCenter }
        Slider {
            id: sld
            width: 86
            height: 28
            anchors.verticalCenter: parent.verticalCenter
            from: 0; to: fr.to; stepSize: fr.step
            snapMode: Slider.SnapAlways
            focusPolicy: Qt.ClickFocus
            value: fr.percent
            onMoved: fr.edited(value)
        }
        Label {
            width: 38
            anchors.verticalCenter: parent.verticalCenter
            horizontalAlignment: Text.AlignRight
            text: Math.round(fr.percent) + fr.unit
        }
    }

    // A fill or stroke: a checkbox, and a swatch that opens the colour popup.
    component PaintRow: Row {
        id: pr
        property string which: "fill"
        property string title: "Fill"
        property string color: "#000000"
        property bool on: false
        property alias swatch: sw
        signal toggled(bool on)
        spacing: 4
        enabled: bar.hasSel
        opacity: bar.hasSel ? 1 : 0.45
        CheckBox {
            text: pr.title
            focusPolicy: Qt.NoFocus
            checked: pr.on
            onToggled: pr.toggled(checked)
        }
        Rectangle {
            id: sw
            objectName: pr.which + "Swatch"
            width: 40; height: 24; radius: 4
            anchors.verticalCenter: parent.verticalCenter
            color: pr.color
            opacity: pr.on ? 1 : 0.35
            border.color: pop.opened && pop.which === pr.which ? "#2979ff" : "#808080"
            border.width: pop.opened && pop.which === pr.which ? 2 : 1
            MouseArea { anchors.fill: parent; onClicked: bar.openPicker(pr.which, sw) }
        }
    }

    Popup {
        id: pop
        property string which: "fill"
        parent: Overlay.overlay
        padding: 8
        focus: false
        modal: false
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
        contentItem: ColorPicker {
            implicitWidth: 224
            implicitHeight: 200
            value: Qt.color(pop.which === "fill"
                            ? (bar.backend.styleFill === "" ? "#000000" : bar.backend.styleFill)
                            : (bar.backend.styleStroke === "" ? "#000000" : bar.backend.styleStroke))
            onPicked: (c) => pop.which === "fill" ? bar.backend.setFill(String(c), true)
                                                  : bar.backend.setStroke(String(c), true)
        }
    }

    Item {
        anchors { fill: parent; margins: 6 }

        Flow {
            id: flow
            anchors { left: parent.left; right: extraRow.left; rightMargin: 12; top: parent.top }
            spacing: 16

            // ---- Size ----
            Row {
                id: sizeRow
                spacing: 4
                readonly property bool has: bar.hasSel && bar.backend.geomW > 0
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

            // ---- Fill and stroke ----
            PaintRow {
                objectName: "fillRow"
                which: "fill"; title: "Fill"
                color: bar.backend.styleFill === "" ? "#000000" : bar.backend.styleFill
                on: bar.backend.styleFillOn
                onToggled: (on) => bar.backend.setFill(bar.backend.styleFill, on)
            }
            Row {
                spacing: 4
                PaintRow {
                    objectName: "strokeRow"
                    which: "stroke"; title: "Stroke"
                    color: bar.backend.styleStroke === "" ? "#000000" : bar.backend.styleStroke
                    on: bar.backend.styleStrokeOn
                    onToggled: (on) => bar.backend.setStroke(bar.backend.styleStroke === "" ? "#000000" : bar.backend.styleStroke, on)
                }
                NumberBox {
                    objectName: "strokeWidth"
                    value: bar.backend.styleStrokeWidth
                    minimum: 0
                    active: bar.hasSel && bar.backend.styleStrokeOn
                    onCommitted: (v) => bar.backend.setStrokeWidth(v)
                    anchors.verticalCenter: parent.verticalCenter
                }
            }

            // ---- Transparency ----
            Row {
                id: fadeGroup
                spacing: 8
                enabled: bar.hasSel
                opacity: bar.hasSel ? 1 : 0.45
                // 0 none, 1 flat, 2 linear, 3 radial.
                readonly property int mode: bar.backend.transparencyMode
                readonly property bool fades: mode >= 2
                Label { text: "Transparency"; anchors.verticalCenter: parent.verticalCenter }
                Row {
                    id: modeRow
                    spacing: 2
                    anchors.verticalCenter: parent.verticalCenter
                    Repeater {
                        model: ["None", "Flat", "Linear", "Radial"]
                        delegate: Button {
                            required property int index
                            required property string modelData
                            objectName: "fadeMode" + index
                            width: 54; height: 28
                            padding: 4
                            text: modelData
                            focusPolicy: Qt.NoFocus
                            highlighted: fadeGroup.mode === index
                            onClicked: bar.backend.applyTransparencyMode(index)
                            ToolTip.visible: hovered
                            ToolTip.delay: 400
                            ToolTip.text: [
                                "Solid: no transparency",
                                "The same transparency over the whole shape",
                                "Fade from one value to another across the shape",
                                "Fade from the middle out to the edge, following the shape"
                            ][index]
                        }
                    }
                }
                FadeSlider {
                    objectName: "fadeFlat"
                    visible: fadeGroup.mode === 1
                    anchors.verticalCenter: parent.verticalCenter
                    label: "Amount"
                    percent: bar.backend.transparencyStart
                    onEdited: (p) => bar.backend.applyTransparencyStart(p)
                }
                FadeSlider {
                    objectName: "fadeStart"
                    visible: fadeGroup.fades
                    anchors.verticalCenter: parent.verticalCenter
                    label: fadeGroup.mode === 3 ? "Centre" : "Start"
                    percent: bar.backend.transparencyStart
                    onEdited: (p) => bar.backend.applyTransparencyStart(p)
                }
                Button {
                    objectName: "fadeSwap"
                    visible: fadeGroup.fades
                    anchors.verticalCenter: parent.verticalCenter
                    width: 34; height: 28
                    padding: 2
                    text: "⇄"
                    focusPolicy: Qt.NoFocus
                    onClicked: bar.backend.swapTransparency()
                    ToolTip.visible: hovered
                    ToolTip.delay: 400
                    ToolTip.text: fadeGroup.mode === 3 ? "Swap the centre and edge values" : "Swap the start and end values"
                }
                FadeSlider {
                    objectName: "fadeEnd"
                    visible: fadeGroup.fades
                    anchors.verticalCenter: parent.verticalCenter
                    label: fadeGroup.mode === 3 ? "Edge" : "End"
                    percent: bar.backend.transparencyEnd
                    onEdited: (p) => bar.backend.applyTransparencyEnd(p)
                }
                // 0 runs left to right, 90 top to bottom.
                FadeSlider {
                    objectName: "fadeAngle"
                    visible: fadeGroup.mode === 2
                    anchors.verticalCenter: parent.verticalCenter
                    label: "Angle"
                    unit: "°"
                    to: 355
                    step: 5
                    percent: bar.backend.transparencyAngle
                    onEdited: (a) => bar.backend.applyTransparencyAngle(a)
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
