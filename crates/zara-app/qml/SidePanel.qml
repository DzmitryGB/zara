import QtQuick
import QtQuick.Controls

// The right-hand panel: collapsible sections, and the whole panel folds to a thin strip.
Rectangle {
    id: panel
    required property var backend
    property bool expanded: true
    // Which colour picker is open: "", "fill" or "stroke".
    property string pickerOpen: ""
    // Path operations are run by the window (they share actions with the menu).
    signal pathOp(int op)
    signal pathCommand(string name)
    // Change some fields of the text style; the argument is a JSON object of just those.
    signal textStyle(string json)
    // Show the rectangle section (the rectangle tool is active or a rectangle is selected).
    property bool rectActive: false
    // Show the text section (the text tool is active or text is being edited).
    property bool textActive: false
    property var fonts: []
    readonly property var ts: backend.textStyle === "" ? ({}) : JSON.parse(backend.textStyle)
    // The installed fonts are listed the first time the text section is needed.
    onTextActiveChanged: if (textActive && fonts.length === 0) fonts = JSON.parse(backend.fontFamilies())
    property string pathStatus: ""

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

            Section {
                id: rectSection
                title: "Rectangle"
                width: column.width
                visible: panel.rectActive
                height: visible ? implicitHeight : 0

                Row {
                    spacing: 8
                    Label { text: "Corner radius"; anchors.verticalCenter: parent.verticalCenter }
                    SpinBox {
                        from: 0; to: 5000; stepSize: 1
                        editable: true
                        focusPolicy: Qt.ClickFocus
                        value: Math.round(panel.backend.cornerRadius)
                        onValueModified: panel.backend.applyCornerRadius(value)
                    }
                }
                Label {
                    width: parent.width
                    wrapMode: Text.WordWrap
                    color: "#808080"
                    text: panel.backend.rectSelected
                          ? "Applies to the selected rectangles and to ones you draw next."
                          : "Applies to rectangles you draw next. Too large a radius is capped at half the shorter side."
                }
            }

            Section {
                id: textSection
                title: "Text"
                width: column.width
                visible: panel.textActive
                height: visible ? implicitHeight : 0

                ComboBox {
                    id: familyBox
                    width: parent.width
                    focusPolicy: Qt.NoFocus
                    model: ["Default sans-serif"].concat(panel.fonts)
                    displayText: panel.ts.family === undefined || panel.ts.family === "" ? "Default sans-serif" : panel.ts.family
                    onActivated: (i) => panel.textStyle(JSON.stringify({ family: i === 0 ? "" : panel.fonts[i - 1] }))
                }
                Row {
                    spacing: 8
                    Label { text: "Size"; anchors.verticalCenter: parent.verticalCenter }
                    SpinBox {
                        from: 1; to: 1000; stepSize: 1
                        editable: true
                        focusPolicy: Qt.ClickFocus
                        value: Math.round(panel.ts.size === undefined ? 24 : panel.ts.size)
                        onValueModified: panel.textStyle(JSON.stringify({ size: value }))
                    }
                }
                Row {
                    spacing: 6
                    Button {
                        text: "B"; font.bold: true; checkable: true; focusPolicy: Qt.NoFocus; width: 34
                        checked: panel.ts.weight !== undefined && panel.ts.weight >= 600
                        onClicked: panel.textStyle(JSON.stringify({ weight: checked ? 700 : 400 }))
                        ToolTip.visible: hovered; ToolTip.text: "Bold"
                    }
                    Button {
                        text: "I"; font.italic: true; checkable: true; focusPolicy: Qt.NoFocus; width: 34
                        checked: panel.ts.italic === true
                        onClicked: panel.textStyle(JSON.stringify({ italic: checked }))
                        ToolTip.visible: hovered; ToolTip.text: "Italic"
                    }
                    Item { width: 8; height: 1 }
                    Repeater {
                        model: [
                            { a: "start", t: "⯇", tip: "Align left" },
                            { a: "center", t: "≡", tip: "Centre" },
                            { a: "end", t: "⯈", tip: "Align right" },
                            { a: "justify", t: "☰", tip: "Justify" }
                        ]
                        delegate: Button {
                            required property var modelData
                            text: modelData.t; width: 34; focusPolicy: Qt.NoFocus
                            checkable: true
                            checked: panel.ts.align === modelData.a
                            onClicked: panel.textStyle(JSON.stringify({ align: modelData.a }))
                            ToolTip.visible: hovered; ToolTip.text: modelData.tip
                        }
                    }
                }
                Row {
                    spacing: 8
                    Label { text: "Line height"; anchors.verticalCenter: parent.verticalCenter }
                    SpinBox {
                        from: 50; to: 500; stepSize: 5
                        editable: true
                        focusPolicy: Qt.ClickFocus
                        value: Math.round((panel.ts.lineHeight === undefined ? 1.2 : panel.ts.lineHeight) * 100)
                        textFromValue: (v) => v + "%"
                        valueFromText: (t) => parseInt(t)
                        onValueModified: panel.textStyle(JSON.stringify({ lineHeight: value / 100 }))
                    }
                }
                Label {
                    width: parent.width
                    wrapMode: Text.WordWrap
                    color: "#808080"
                    text: "Click to type; drag for a box that wraps. Colour is the fill above."
                }
            }

            Section {
                id: pathOps
                title: "Path operations"
                width: column.width

                Grid {
                    columns: 2
                    spacing: 6
                    Repeater {
                        model: [
                            { name: "Union", op: 0, tip: "Merge the selected shapes into one" },
                            { name: "Subtract", op: 1, tip: "Cut the other shapes out of the bottom one" },
                            { name: "Intersect", op: 2, tip: "Keep only where all the shapes overlap" },
                            { name: "Exclude", op: 3, tip: "Keep everything except where an even number overlap" }
                        ]
                        delegate: Button {
                            required property var modelData
                            width: (pathOps.width - 20 - 6) / 2
                            text: modelData.name
                            enabled: panel.backend.selectionCount >= 2
                            onClicked: panel.pathOp(modelData.op)
                            ToolTip.visible: hovered
                            ToolTip.text: modelData.tip
                        }
                    }
                }
                Grid {
                    columns: 2
                    spacing: 6
                    Repeater {
                        model: [
                            { name: "Group", cmd: "group", tip: "Group the selected objects (Ctrl+G)" },
                            { name: "Ungroup", cmd: "ungroup", tip: "Dissolve the selected groups (Ctrl+Shift+G)" },
                            { name: "To path", cmd: "toPath", tip: "Turn rectangles and ellipses into editable paths" },
                            { name: "Reverse", cmd: "reverse", tip: "Reverse the direction of the selected paths" },
                            { name: "Join", cmd: "join", tip: "Join open paths end to end (one path closes itself)" },
                            { name: "Break", cmd: "break", tip: "Break the path at the selected anchor (node tool)" }
                        ]
                        delegate: Button {
                            required property var modelData
                            width: (pathOps.width - 20 - 6) / 2
                            text: modelData.name
                            enabled: modelData.cmd === "break" ? panel.backend.nodeSelected : panel.backend.selectionCount > 0
                            onClicked: panel.pathCommand(modelData.cmd)
                            ToolTip.visible: hovered
                            ToolTip.text: modelData.tip
                        }
                    }
                }
                Button {
                    // The selected node: smooth (handle lines on both sides, kept in line) or a corner.
                    width: parent.width
                    text: panel.backend.nodeSmooth ? "Make node a corner (C)" : "Make node smooth (C)"
                    enabled: panel.backend.nodeSelected
                    onClicked: panel.backend.nodeToggleSmooth()
                    ToolTip.visible: hovered
                    ToolTip.text: "Switch the selected node between smooth and corner"
                }
                Label {
                    width: parent.width
                    wrapMode: Text.WordWrap
                    color: panel.pathStatus === "" ? "#808080" : "#b04020"
                    text: panel.pathStatus !== "" ? panel.pathStatus
                          : panel.backend.selectionCount < 2 ? "Select two or more shapes." : ""
                }
            }

            Section {
                id: layersSection
                title: "Layers"
                width: column.width

                readonly property var layers: panel.backend.layersJson === "" ? [] : JSON.parse(panel.backend.layersJson)
                readonly property var active: {
                    for (var i = 0; i < layers.length; i++) if (layers[i].active) return layers[i]
                    return null
                }

                Column {
                    id: layerList
                    width: parent.width
                    spacing: 2

                    Repeater {
                        model: layersSection.layers
                        delegate: Rectangle {
                            id: row
                            required property var modelData
                            property bool editing: false
                            width: layerList.width
                            height: 30
                            radius: 3
                            color: modelData.active ? "#d6e4ff" : (rowArea.containsMouse ? "#ececec" : "transparent")

                            MouseArea {
                                id: rowArea
                                anchors.fill: parent
                                hoverEnabled: true
                                onClicked: panel.backend.setActiveLayer(row.modelData.id)
                                onDoubleClicked: { panel.backend.setActiveLayer(row.modelData.id); row.editing = true; nameEdit.forceActiveFocus(); nameEdit.selectAll() }
                            }
                            Label {
                                id: eye
                                anchors { left: parent.left; leftMargin: 6; verticalCenter: parent.verticalCenter }
                                text: row.modelData.visible ? "\u25C9" : "\u25CB"
                                color: row.modelData.visible ? "#202020" : "#a0a0a0"
                                font.pixelSize: 16
                                MouseArea {
                                    anchors { fill: parent; margins: -4 }
                                    onClicked: panel.backend.setLayerVisible(row.modelData.id, !row.modelData.visible)
                                    ToolTip.visible: containsMouse
                                    ToolTip.text: row.modelData.visible ? "Hide layer" : "Show layer"
                                    hoverEnabled: true
                                }
                            }
                            Label {
                                visible: !row.editing
                                anchors { left: eye.right; leftMargin: 8; right: count.left; rightMargin: 6; verticalCenter: parent.verticalCenter }
                                text: row.modelData.name
                                elide: Text.ElideRight
                                color: row.modelData.visible ? "#202020" : "#909090"
                                font.bold: row.modelData.active
                            }
                            TextField {
                                id: nameEdit
                                visible: row.editing
                                anchors { left: eye.right; leftMargin: 4; right: count.left; rightMargin: 4; verticalCenter: parent.verticalCenter }
                                height: 24
                                text: row.modelData.name
                                onAccepted: { panel.backend.renameLayer(row.modelData.id, text); row.editing = false }
                                onActiveFocusChanged: if (!activeFocus && row.editing) { panel.backend.renameLayer(row.modelData.id, text); row.editing = false }
                                Keys.onEscapePressed: { text = row.modelData.name; row.editing = false }
                            }
                            Label {
                                id: count
                                anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
                                text: row.modelData.count
                                color: "#808080"
                            }
                        }
                    }
                }

                Row {
                    spacing: 4
                    Button { text: "+"; implicitWidth: 40; onClicked: panel.backend.addLayer(); ToolTip.visible: hovered; ToolTip.text: "Add layer" }
                    Button {
                        text: "\u25B2"
                        implicitWidth: 40
                        enabled: layersSection.active !== null
                        onClicked: panel.backend.moveLayer(layersSection.active.id, 1)
                        ToolTip.visible: hovered; ToolTip.text: "Move layer up"
                    }
                    Button {
                        text: "\u25BC"
                        implicitWidth: 40
                        enabled: layersSection.active !== null
                        onClicked: panel.backend.moveLayer(layersSection.active.id, -1)
                        ToolTip.visible: hovered; ToolTip.text: "Move layer down"
                    }
                    Button {
                        text: "Delete"
                        implicitWidth: 76
                        enabled: layersSection.active !== null && layersSection.layers.length > 1
                        onClicked: panel.backend.deleteLayer(layersSection.active.id)
                    }
                }
            }
        }
    }
}
