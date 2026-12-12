import QtQuick
import QtQuick.Controls

// A titled panel section that collapses when its header is clicked.
Item {
    id: section
    property string title: ""
    property bool expanded: true
    default property alias content: body.data

    implicitWidth: parent ? parent.width : 200
    implicitHeight: header.height + (expanded ? body.implicitHeight + 10 : 0)
    clip: true

    Rectangle {
        id: header
        width: parent.width
        height: 28
        color: headerArea.containsMouse ? Theme.surfaceHover : Theme.surface
        Label {
            anchors { left: parent.left; leftMargin: 10; verticalCenter: parent.verticalCenter }
            text: (section.expanded ? "▾  " : "▸  ") + section.title
            font.bold: true
        }
        MouseArea {
            id: headerArea
            anchors.fill: parent
            hoverEnabled: true
            onClicked: section.expanded = !section.expanded
        }
    }
    Column {
        id: body
        y: header.height + 8
        x: 10
        width: parent.width - 20
        spacing: 8
        visible: section.expanded
    }
}
