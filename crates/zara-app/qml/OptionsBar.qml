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
    // Change some fields of the text style; the argument is a JSON object of just those.
    signal textStyle(string json)
    // A path command that the window runs (it shares them with the menu): "break" and the like.
    signal pathCommand(string name)
    // Which tool's options show: the rectangle options (rectangle tool, or a rectangle selected), the
    // text options (text tool, or text being edited) and the node options (node tool).
    property bool rectActive: false
    property bool textActive: false
    property bool nodeActive: false
    property var fonts: []
    readonly property var ts: backend.textStyle === "" ? ({}) : JSON.parse(backend.textStyle)
    // The installed fonts are listed the first time the text options are needed.
    onTextActiveChanged: if (textActive && fonts.length === 0) fonts = JSON.parse(backend.fontFamilies())

    readonly property bool hasSel: backend.selectionCount > 0
    // The colour popup (fill or stroke), for the scenarios to look at.
    readonly property alias pickerPopup: pop
    // The transparency menu, for the scenarios.
    readonly property alias fadeMenuPopup: fadeMenu
    // Where the window's menu (File, Edit, Object, View) sits: first in the row, with the properties after it.
    property real menuWidth: 0
    readonly property alias menuSlot: menuSlotItem

    color: Theme.window
    implicitHeight: Math.max(flow.implicitHeight, extraRow.implicitHeight) + 12
    height: implicitHeight
    clip: true

    Rectangle { anchors { left: parent.left; right: parent.right; bottom: parent.bottom } height: 1; color: Theme.divider }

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
        property string unit: ""
        // Shown when the pointer rests on the box.
        property string tip: ""
        property real minimum: 0.01
        property real maximum: 1000000
        property alias field: tf
        property bool active: true
        // The box's own width: the number boxes that hold short numbers are narrower.
        property real boxWidth: 74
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
            width: nb.boxWidth
            height: 24
            leftPadding: nb.boxWidth < 74 ? 5 : 8
            rightPadding: nb.boxWidth < 74 ? 5 : 8
            topPadding: 0
            bottomPadding: 0
            verticalAlignment: TextInput.AlignVCenter
            selectByMouse: true
            horizontalAlignment: Text.AlignRight
            ToolTip.visible: nb.tip !== "" && hovered && !activeFocus
            ToolTip.delay: 500
            ToolTip.text: nb.tip
            validator: DoubleValidator { bottom: nb.minimum; top: nb.maximum; decimals: 2; notation: DoubleValidator.StandardNotation }
            onAccepted: { focus = false }                       // Enter: leaving the box commits it
            onEditingFinished: {
                var v = parseFloat(text.replace(",", "."))
                if (isFinite(v) && v >= nb.minimum && v <= nb.maximum && Math.abs(v - nb.value) > 1e-9) nb.committed(v)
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
        Label { text: nb.unit; visible: text !== ""; color: Theme.textDim; anchors.verticalCenter: parent.verticalCenter }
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
            height: 24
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

    // A text alignment button drawn as four lines (no icon font needed).
    component AlignButton: Button {
        id: ab
        property string mode: "start"
        property string tip: ""
        width: 32; height: 24; padding: 0
        focusPolicy: Qt.NoFocus
        checkable: true
        ToolTip.visible: hovered
        ToolTip.delay: 400
        ToolTip.text: ab.tip
        contentItem: Item {
            Column {
                anchors.centerIn: parent
                spacing: 2.5
                Repeater {
                    model: [14, 9, 14, 9]
                    delegate: Rectangle {
                        required property int modelData
                        required property int index
                        height: 1.6; radius: 0.8
                        width: ab.mode === "justify" ? 14 : modelData
                        color: ab.checked ? Theme.accent : Theme.textDim
                        x: ab.mode === "center" ? (14 - width) / 2 : ab.mode === "end" ? 14 - width : 0
                    }
                }
            }
        }
    }

    // A fill or stroke: a button that switches it on and off (lit when on), and a swatch that opens
    // the colour popup.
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
        Chip {
            objectName: pr.which + "Chip"
            anchors.verticalCenter: parent.verticalCenter
            implicitHeight: 24
            text: pr.title
            active: pr.on
            tip: pr.on ? "Turn the " + pr.title.toLowerCase() + " off" : "Turn the " + pr.title.toLowerCase() + " on"
            onClicked: pr.toggled(!pr.on)
        }
        Rectangle {
            id: sw
            objectName: pr.which + "Swatch"
            width: 40; height: 24; radius: 4
            anchors.verticalCenter: parent.verticalCenter
            color: pr.color
            opacity: pr.on ? 1 : 0.35
            border.color: pop.opened && pop.which === pr.which ? Theme.accent : Theme.borderStrong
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
        background: Rectangle { radius: 8; color: Theme.window; border.color: Theme.border }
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
            // One spacing serves both directions, so it is small (rows sit close); each group carries
            // its own gap after it as right padding, and a hidden group takes no room at all.
            spacing: 4

            Item { id: menuSlotItem; width: bar.menuWidth + 8; height: 24 }

            // ---- Size ----
            Row {
                id: sizeRow
                spacing: 4
                rightPadding: 12
                readonly property bool has: bar.hasSel && bar.backend.geomW > 0
                // One label for the pair, then width, the proportion link, height.
                Label {
                    text: "W\u00d7H"
                    anchors.verticalCenter: parent.verticalCenter
                    color: Theme.textDim
                }
                NumberBox {
                    id: wBox
                    objectName: "sizeW"
                    tip: "Width of the selection in pixels, without strokes"
                    label: ""
                    boxWidth: 46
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
                    width: 30; height: 24
                    opacity: sizeRow.has ? 1 : 0.45
                    Rectangle {
                        width: 14; height: 9; radius: 4.5; y: 9.5; x: bar.linked ? 4.5 : 1
                        color: "transparent"; border.width: 1.8; border.color: bar.linked ? Theme.accent : Theme.textDim
                        Behavior on x { NumberAnimation { duration: 90 } }
                    }
                    Rectangle {
                        width: 14; height: 9; radius: 4.5; y: 9.5; x: bar.linked ? 11.5 : 15
                        color: "transparent"; border.width: 1.8; border.color: bar.linked ? Theme.accent : Theme.textDim
                        Behavior on x { NumberAnimation { duration: 90 } }
                    }
                    Rectangle { anchors.fill: parent; radius: 5; color: chainMouse.containsMouse ? Theme.hover : "transparent" }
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
                    tip: "Height of the selection in pixels, without strokes"
                    label: ""
                    boxWidth: 46
                    value: bar.backend.geomH
                    active: sizeRow.has && bar.backend.geomH > 0
                    onCommitted: (v) => {
                        var w = bar.linked && bar.backend.geomH > 1e-9 ? v * bar.backend.geomW / bar.backend.geomH : bar.backend.geomW
                        bar.backend.applySelectionSize(w, v)
                    }
                    field.KeyNavigation.tab: aBox.field
                }
                NumberBox {
                    id: aBox
                    objectName: "sizeAngle"
                    tip: "Rotation of the selected object in degrees, clockwise. Type an angle to turn it about its centre."
                    label: "\u03c6"
                    boxWidth: 60
                    unit: "\u00b0"
                    minimum: -360
                    maximum: 360
                    value: bar.backend.geomAngle
                    active: sizeRow.has && bar.backend.angleOk
                    onCommitted: (v) => bar.backend.applySelectionAngle(v)
                    field.KeyNavigation.tab: wBox.field
                }
            }

            // ---- Fill and stroke ----
            PaintRow {
                objectName: "fillRow"
                rightPadding: 12
                which: "fill"; title: "Fill"
                color: bar.backend.styleFill === "" ? "#000000" : bar.backend.styleFill
                on: bar.backend.styleFillOn
                onToggled: (on) => bar.backend.setFill(bar.backend.styleFill, on)
            }
            Row {
                spacing: 4
                rightPadding: 12
                PaintRow {
                    objectName: "strokeRow"
                    which: "stroke"; title: "Stroke"
                    color: bar.backend.styleStroke === "" ? "#000000" : bar.backend.styleStroke
                    on: bar.backend.styleStrokeOn
                    onToggled: (on) => bar.backend.setStroke(bar.backend.styleStroke === "" ? "#000000" : bar.backend.styleStroke, on)
                }
                NumberBox {
                    objectName: "strokeWidth"
                    tip: "Stroke width in pixels"
                    boxWidth: 46
                    value: bar.backend.styleStrokeWidth
                    minimum: 0
                    active: bar.hasSel && bar.backend.styleStrokeOn
                    onCommitted: (v) => bar.backend.setStrokeWidth(v)
                    anchors.verticalCenter: parent.verticalCenter
                }
            }

            // ---- Rectangle options ----
            NumberBox {
                objectName: "radiusBox"
                tip: "Corner radius in pixels, for the selected rectangles and ones you draw next"
                boxWidth: 46
                rightPadding: 12
                visible: bar.rectActive
                label: "Radius"
                value: bar.backend.cornerRadius
                minimum: 0
                // Applies to the selected rectangles and to ones drawn next; too large is capped at half
                // the shorter side.
                onCommitted: (v) => bar.backend.applyCornerRadius(v)
            }

            // ---- Text options ----
            Row {
                id: textGroup
                objectName: "textGroup"
                visible: bar.textActive
                spacing: 6
                rightPadding: 12
                ComboBox {
                    id: familyBox
                    objectName: "fontFamily"
                    width: 170; height: 24
                    focusPolicy: Qt.NoFocus
                    model: ["Default sans-serif"].concat(bar.fonts)
                    displayText: bar.ts.family === undefined || bar.ts.family === "" ? "Default sans-serif" : bar.ts.family
                    onActivated: (i) => bar.textStyle(JSON.stringify({ family: i === 0 ? "" : bar.fonts[i - 1] }))
                }
                NumberBox {
                    objectName: "textSize"
                    label: "Size"
                    unit: ""
                    minimum: 1; maximum: 1000
                    value: bar.ts.size === undefined ? 24 : bar.ts.size
                    onCommitted: (v) => bar.textStyle(JSON.stringify({ size: v }))
                }
                Button {
                    objectName: "textBold"
                    text: "B"; font.bold: true; checkable: true; focusPolicy: Qt.NoFocus
                    width: 32; height: 24; padding: 0
                    checked: bar.ts.weight !== undefined && bar.ts.weight >= 600
                    onClicked: bar.textStyle(JSON.stringify({ weight: checked ? 700 : 400 }))
                    ToolTip.visible: hovered; ToolTip.delay: 400; ToolTip.text: "Bold"
                }
                Button {
                    objectName: "textItalic"
                    text: "I"; font.italic: true; checkable: true; focusPolicy: Qt.NoFocus
                    width: 32; height: 24; padding: 0
                    checked: bar.ts.italic === true
                    onClicked: bar.textStyle(JSON.stringify({ italic: checked }))
                    ToolTip.visible: hovered; ToolTip.delay: 400; ToolTip.text: "Italic"
                }
                Row {
                    spacing: 2
                    Repeater {
                        model: [
                            { a: "start", tip: "Align left" },
                            { a: "center", tip: "Centre" },
                            { a: "end", tip: "Align right" },
                            { a: "justify", tip: "Justify" }
                        ]
                        delegate: AlignButton {
                            required property var modelData
                            objectName: "textAlign" + modelData.a
                            mode: modelData.a
                            tip: modelData.tip
                            checked: bar.ts.align === modelData.a
                            onClicked: bar.textStyle(JSON.stringify({ align: modelData.a }))
                        }
                    }
                }
                NumberBox {
                    objectName: "textLineHeight"
                    label: "Line"
                    unit: "%"
                    minimum: 50; maximum: 500
                    value: Math.round((bar.ts.lineHeight === undefined ? 1.2 : bar.ts.lineHeight) * 100)
                    onCommitted: (v) => bar.textStyle(JSON.stringify({ lineHeight: v / 100 }))
                }
            }

            // ---- Node options ----
            Row {
                id: nodeGroup
                objectName: "nodeGroup"
                visible: bar.nodeActive
                spacing: 6
                rightPadding: 12
                Button {
                    objectName: "nodeSmooth"
                    height: 24; padding: 8
                    text: bar.backend.nodeSmooth ? "Make corner" : "Make smooth"
                    enabled: bar.backend.nodeSelected
                    focusPolicy: Qt.NoFocus
                    onClicked: bar.backend.nodeToggleSmooth()
                    ToolTip.visible: hovered; ToolTip.delay: 400
                    ToolTip.text: "Switch the selected node between smooth and corner (C)"
                }
                Button {
                    objectName: "nodeBreak"
                    height: 24; padding: 8
                    text: "Break"
                    enabled: bar.backend.nodeSelected
                    focusPolicy: Qt.NoFocus
                    onClicked: bar.pathCommand("break")
                    ToolTip.visible: hovered; ToolTip.delay: 400
                    ToolTip.text: "Break the path at the selected node (Ctrl+Shift+K)"
                }
                Label {
                    visible: !bar.backend.nodeSelected
                    anchors.verticalCenter: parent.verticalCenter
                    color: Theme.textDim
                    text: "Click a node. Double-click a line to add one."
                }
            }

            // ---- Transparency ----
            Row {
                id: fadeGroup
                spacing: 8
                rightPadding: 12
                // 0 none, 1 flat, 2 linear, 3 radial.
                // Nothing selected means no transparency to show, whatever the last selection had.
                readonly property int mode: bar.hasSel ? bar.backend.transparencyMode : 0
                readonly property bool fades: mode >= 2
                // One button, always there. Its icon is a square split along a diagonal, one half solid and
                // the other chequered; once there is transparency it turns blue and names the kind (Flat,
                // Linear or Radial). It opens the menu to change it, also with nothing selected, where the
                // entries are greyed out so the menu can still be looked at.
                Chip {
                    id: fadeButton
                    objectName: "fadeButton"
                    anchors.verticalCenter: parent.verticalCenter
                    implicitHeight: 24
                    caret: true
                    leadingWidth: 16
                    quiet: fadeMenu.opened
                    text: fadeGroup.mode === 0 ? "" : ["", "Flat", "Linear", "Radial"][fadeGroup.mode]
                    active: fadeGroup.mode > 0
                    tip: "Transparency"
                    onClicked: fadeMenu.opened ? fadeMenu.close() : fadeMenu.popup(fadeButton, 0, fadeButton.height + 4)
                    Canvas {
                        id: fadeIcon
                        objectName: "fadeIcon"
                        anchors.verticalCenter: parent.verticalCenter
                        width: 16; height: 16
                        property color ink: fadeButton.active || fadeButton.hovered ? "#ffffff" : Theme.text
                        onInkChanged: requestPaint()
                        onPaint: {
                            var c = getContext("2d")
                            c.reset()
                            var s = String(ink)
                            c.strokeStyle = s; c.lineWidth = 1.2
                            c.strokeRect(0.6, 0.6, 14.8, 14.8)
                            // One half solid: above the diagonal from the top right to the bottom left.
                            c.fillStyle = s
                            c.beginPath(); c.moveTo(1, 1); c.lineTo(15, 1); c.lineTo(1, 15); c.closePath(); c.fill()
                            // The other half chequered: 4 by 4 squares of 3.5 px, every other one filled.
                            c.save()
                            c.beginPath(); c.moveTo(15, 1); c.lineTo(15, 15); c.lineTo(1, 15); c.closePath(); c.clip()
                            for (var y = 0; y < 4; y++)
                                for (var x = 0; x < 4; x++)
                                    if ((x + y) % 2 === 0) c.fillRect(1 + x * 3.5, 1 + y * 3.5, 3.5, 3.5)
                            c.restore()
                        }
                    }
                }
                Menu {
                    id: fadeMenu
                    objectName: "fadeMenu"
                    // Closes on Escape or a press elsewhere; not on a release that lands off the button,
                    // which a click that drifts a little would otherwise count as.
                    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
                    Repeater {
                        model: ["None", "Flat", "Linear", "Radial"]
                        delegate: MenuItem {
                            required property int index
                            required property string modelData
                            objectName: "fadeMode" + index
                            enabled: bar.hasSel     // greyed out with nothing selected
                            text: modelData
                            checkable: true
                            checked: fadeGroup.mode === index
                            autoExclusive: true
                            onTriggered: bar.backend.applyTransparencyMode(index)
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
                    width: 34; height: 24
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
