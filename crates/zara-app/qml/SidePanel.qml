import QtQuick
import QtQuick.Controls

// The right-hand panel: collapsible sections, and the whole panel folds to a thin strip. Fill, stroke,
// size and transparency live in the options bar; this holds the path operations and layers.
Rectangle {
    id: panel
    required property var backend
    property bool expanded: true
    // Path operations are run by the window (they share actions with the menu).
    signal pathOp(int op)
    signal pathCommand(string name)
    property string pathStatus: ""

    width: expanded ? 248 : 26
    color: Theme.window

    Rectangle { width: 1; height: parent.height; color: Theme.divider }   // left edge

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
                            { name: "Join", cmd: "join", tip: "Join open paths end to end (one path closes itself)" }
                        ]
                        delegate: Button {
                            required property var modelData
                            width: (pathOps.width - 20 - 6) / 2
                            text: modelData.name
                            enabled: panel.backend.selectionCount > 0
                            onClicked: panel.pathCommand(modelData.cmd)
                            ToolTip.visible: hovered
                            ToolTip.text: modelData.tip
                        }
                    }
                }
                Label {
                    width: parent.width
                    wrapMode: Text.WordWrap
                    color: panel.pathStatus === "" ? Theme.textDim : Theme.warning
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
                            color: modelData.active ? Theme.rowActive : (rowArea.containsMouse ? Theme.row : "transparent")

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
                                color: row.modelData.visible ? Theme.text : Theme.textOff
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
                                color: row.modelData.visible ? Theme.text : Theme.textOff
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
                                color: Theme.textDim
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
