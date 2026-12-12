import QtQuick
import QtCore
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import QtQuick.Shapes
import com.zara.app

ApplicationWindow {
    id: root
    width: 1280
    height: 800
    visible: true
    title: (backend.filePath !== "" ? String(backend.filePath).split("/").pop() : "Untitled")
           + (backend.modified ? " *" : "") + " — Zara"
    color: Theme.window
    // Every standard control, menu, dialog and tooltip takes its colours from here.
    palette {
        window: Theme.window; windowText: Theme.text
        base: Theme.field; text: Theme.text; alternateBase: Theme.surface
        button: Theme.surface; buttonText: Theme.text
        highlight: Theme.accent; highlightedText: Theme.textStrong
        light: Theme.surfaceHover; midlight: Theme.surfaceHover; mid: Theme.border; dark: Theme.border; shadow: "#000000"
        placeholderText: Theme.textDim; brightText: Theme.textStrong
        toolTipBase: "#101114"; toolTipText: Theme.text
        link: Theme.accentHover
    }

    // The active tool: -1 select, 0 rectangle, 1 ellipse, 2 line, 3 hand, 4 zoom, 5 pen, 6 node, 7 text.
    // Interface settings, kept between sessions (and, for tests, under XDG_CONFIG_HOME).
    Settings {
        id: ui
        category: "ui"
        // Where the tool dock floats: "left" (the default), "right", "top" or "bottom".
        property string toolbarSide: "left"
        // Whether the width and height boxes keep the proportions (the chain between them).
        property bool keepProportions: false
    }
    // What the window was before fullscreen (windowed or maximised), so leaving fullscreen puts it back
    // the way it was instead of always un-maximising.
    property int beforeFullscreen: Window.Windowed
    function toggleFullscreen() {
        if (root.visibility === Window.FullScreen) {
            root.visibility = root.beforeFullscreen
        } else {
            root.beforeFullscreen = root.visibility === Window.Maximized ? Window.Maximized : Window.Windowed
            root.visibility = Window.FullScreen
        }
    }
    // True while the toolbars and panels are hidden (Tab).
    property bool chromeHidden: false
    // True while the keyboard is typing into a text box (the canvas's text, or a number box in the
    // panel), where Tab must stay an ordinary key.
    function typingInText() {
        if (backend.textEditing) return true
        var f = root.activeFocusItem
        return !!f && f.cursorPosition !== undefined
    }
    // True while a number box (in the bar or the panel) has the keyboard, where Escape means "put the
    // old number back", not "deselect".
    function inNumberBox() {
        var f = root.activeFocusItem
        return !backend.textEditing && !!f && f.cursorPosition !== undefined
    }
    property int activeTool: -1
    // Delete removes the selected objects, except while the node tool has an anchor selected
    // (it removes that) or the pen has a path half drawn (Backspace removes its last anchor).
    readonly property bool deleteObjects: backend.selectionCount > 0 && !(activeTool === 6 && backend.nodeSelected)
    // Leaving the pen tool with a path half drawn keeps what was drawn.
    onActiveToolChanged: {
        if (activeTool !== 5 && backend.penSvg !== "") backend.penFinish()
        if (activeTool !== 6) backend.nodeExit()
        else backend.nodeEnter()     // a selected path is ready to edit, no extra click needed
        if (activeTool !== 7) backend.textExit()
    }
    // Where the corner-radius handle of the selected rectangle is, in world space, or null. The
    // sum only lists what the position depends on, so the binding is re-evaluated when any of it changes.
    readonly property var radiusPos: {
        var dep = backend.cornerRadius + backend.selX + backend.selY + backend.selW + backend.selH
                  + backend.selectionCount + backend.objectCount + canvas.scale
        var s = backend.radiusHandle(canvas.scale)
        return s === "" ? null : JSON.parse(s)
    }
    // Keys for the text being edited, from the key handler on the canvas. See Backend::text_key.
    function textKey(e) {
        var ctrl = (e.modifiers & Qt.ControlModifier) !== 0
        var flags = (e.modifiers & Qt.ShiftModifier) ? 1 : 0
        var k = -1
        switch (e.key) {
        case Qt.Key_Backspace: k = 1; break
        case Qt.Key_Delete: k = 2; break
        case Qt.Key_Left: k = ctrl ? 5 : 3; break
        case Qt.Key_Right: k = ctrl ? 6 : 4; break
        case Qt.Key_Up: k = 7; break
        case Qt.Key_Down: k = 8; break
        case Qt.Key_Home: k = ctrl ? 11 : 9; break
        case Qt.Key_End: k = ctrl ? 12 : 10; break
        case Qt.Key_Return: case Qt.Key_Enter: k = 13; break
        case Qt.Key_Escape: k = 15; break
        }
        e.accepted = true
        if (ctrl && e.key === Qt.Key_A) { backend.textKey(14, "", 0); return }
        if (ctrl && (e.key === Qt.Key_C || e.key === Qt.Key_X)) {
            var sel = backend.textSelectedText()
            if (sel !== "") {
                clipboard.setPlainText(sel)
                if (e.key === Qt.Key_X) backend.textKey(1, "", 0)
            }
            return
        }
        if (ctrl && e.key === Qt.Key_V) {
            var t = clipboard.plainText()
            if (t !== "") backend.textKey(0, t, 0)
            return
        }
        if (k >= 0) { backend.textKey(k, "", flags); return }
        if (!ctrl && e.text.length > 0) backend.textKey(0, e.text, 0)
    }
    // Space held: the hand tool, whatever tool is active.
    property bool spaceDown: false

    // View commands.
    // The zoom Fit last chose (the Fit chip is lit while the zoom is still that).
    property real fitScale: -1
    function fitAll() {
        var r = backend.contentBounds()
        if (r.width > 0 || r.height > 0) {
            canvas.zoomToRect(r.x, r.y, r.x + r.width, r.y + r.height, 40)
            root.fitScale = canvas.scale
        }
    }
    function zoomSelection() {
        if (backend.selectionCount > 0)
            canvas.zoomToRect(backend.selX, backend.selY, backend.selX + backend.selW, backend.selY + backend.selH, 40)
    }
    function actualSize() { canvas.zoomAt(-canvas.zoomIndex, canvas.width / 2, canvas.height / 2) }

    Backend {
        id: backend
    }

    // ---- File handling -------------------------------------------------------------
    property var pendingAction: null        // what to do once unsaved changes are dealt with
    property bool closeConfirmed: false
    property string errorText: ""

    function urlToPath(url) { return decodeURIComponent(String(url).replace(/^file:\/\//, "")) }
    Clipboard { id: clipboard }

    // Copy (or cut) the selection to the system clipboard in several formats: Zara's own, SVG
    // (also as text) and PNG, so other programs can take what suits them.
    function copySelection(cut) {
        if (backend.prepareCopy(cut) === 0) return false
        clipboard.set(backend.clipZara(), backend.clipSvg(), backend.clipPng())
        if (cut) backend.deleteSelection()
        return true
    }

    // Paste whatever the clipboard holds: Zara objects, else SVG (a vector format, or SVG text).
    function pasteClipboard(inPlace) {
        var err = ""
        var own = clipboard.text("application/x-zara-clip")
        if (own !== "") {
            err = backend.paste(own, inPlace)
        } else {
            var svg = clipboard.text("image/svg+xml")
            if (svg === "") {
                var t = clipboard.plainText()
                if (t.indexOf("<svg") >= 0) svg = t
            }
            if (svg !== "") {
                err = backend.pasteSvg(svg)
                if (err === "") showImportNotes("the pasted SVG")
            } else if (clipboard.hasImage()) {
                err = "The clipboard holds a bitmap image. Placing bitmaps is not supported yet."
            }
        }
        if (err !== "") showError(err)
    }

    function showImportNotes(name) {
        if (backend.importNotes === "") return
        importDialog.file = name
        importDialog.open()
    }

    // Import an SVG; if parts of it could not be reproduced exactly, list them.
    function importSvgFile(path) {
        var err = backend.importSvg(path)
        if (err !== "") { showError(err); return }
        showImportNotes(path.replace(/^.*\//, ""))
    }
    // Import a PDF: a single page goes straight in, several ask which pages to take.
    function importPdfFile(path) {
        var info = backend.pdfPageInfo(path)
        if (info.indexOf("error:") === 0) { showError(info.substring(6).trim()); return }
        var lines = info.split("\n")
        if (lines.length === 1) { runPdfImport(path, "1"); return }
        pdfPages.clear()
        for (var i = 0; i < lines.length; i++) pdfPages.append({ size: lines[i], on: i === 0 })
        pdfPagesDialog.path = path
        pdfPagesDialog.open()
    }
    function runPdfImport(path, pages) {
        if (pages === "") return
        var err = backend.importPdf(path, pages)
        if (err !== "") { showError(err); return }
        showImportNotes(path.replace(/^.*\//, ""))
    }
    function showError(msg) { errorText = msg; errorDialog.open() }
    // Save to the current file. Returns false if there was none (the Save As dialog opens) or it failed.
    function save() {
        if (backend.filePath === "") { saveDialog.open(); return false }
        var err = backend.saveFile(backend.filePath)
        if (err !== "") { showError(err); return false }
        return true
    }
    // Run `action` now, or after the user has saved or discarded unsaved changes.
    function confirmDiscard(action) {
        if (!backend.modified) { action(); return }
        pendingAction = action
        discardDialog.open()
    }
    function saveThen(action) {
        if (backend.filePath !== "") { if (save()) action() }
        else { saveDialog.after = action; saveDialog.open() }
    }
    function openPath(path) {
        var err = backend.openFile(path)
        if (err !== "") showError(err)
        else fitAll()
    }
    onClosing: (close) => {
        if (backend.modified && !closeConfirmed) {
            close.accepted = false
            confirmDiscard(function() { closeConfirmed = true; root.close() })
        }
    }

    FileDialog {
        id: openDialog
        title: "Open"
        fileMode: FileDialog.OpenFile
        nameFilters: ["Zara documents (*.zara)", "All files (*)"]
        onAccepted: root.openPath(root.urlToPath(selectedFile))
    }
    FileDialog {
        id: importSvgDialog
        title: "Import SVG"
        fileMode: FileDialog.OpenFile
        nameFilters: ["SVG images (*.svg *.svgz)", "All files (*)"]
        onAccepted: root.importSvgFile(root.urlToPath(selectedFile))
    }
    FileDialog {
        id: importPdfDialog
        title: "Import PDF"
        fileMode: FileDialog.OpenFile
        nameFilters: ["PDF documents (*.pdf)", "All files (*)"]
        onAccepted: root.importPdfFile(root.urlToPath(selectedFile))
    }
    ListModel { id: pdfPages }
    Dialog {
        id: pdfPagesDialog
        title: "Import PDF pages"
        modal: true
        anchors.centerIn: parent
        standardButtons: Dialog.Ok | Dialog.Cancel
        property string path: ""
        function chosen() {
            var out = []
            for (var i = 0; i < pdfPages.count; i++) if (pdfPages.get(i).on) out.push(i + 1)
            return out.join(",")
        }
        function setAll(v) { for (var i = 0; i < pdfPages.count; i++) pdfPages.setProperty(i, "on", v) }
        onAccepted: root.runPdfImport(path, chosen())
        ColumnLayout {
            spacing: 6
            RowLayout {
                Label { text: pdfPages.count + " pages. Pick the ones to import:"; Layout.fillWidth: true }
                Button { text: "All"; onClicked: pdfPagesDialog.setAll(true) }
                Button { text: "None"; onClicked: pdfPagesDialog.setAll(false) }
            }
            ListView {
                Layout.preferredWidth: 380
                Layout.preferredHeight: Math.min(300, contentHeight)
                clip: true
                model: pdfPages
                delegate: Check {
                    text: "Page " + (index + 1) + "     " + size + " px"
                    checked: on
                    onToggled: pdfPages.setProperty(index, "on", checked)
                }
            }
            Label {
                text: "Each page becomes a group, laid out side by side."
                color: Theme.textDim
            }
        }
    }
    FileDialog {
        id: exportDialog
        title: "Export as SVG"
        fileMode: FileDialog.SaveFile
        nameFilters: ["SVG images (*.svg)", "All files (*)"]
        onAccepted: {
            var p = root.urlToPath(selectedFile)
            if (!/\.[^\/]+$/.test(p)) p += ".svg"
            var err = backend.exportSvg(p)
            if (err !== "") root.showError(err)
        }
    }
    FileDialog {
        id: saveDialog
        title: "Save As"
        fileMode: FileDialog.SaveFile
        nameFilters: ["Zara documents (*.zara)", "All files (*)"]
        property var after: null
        onAccepted: {
            var p = root.urlToPath(selectedFile)
            if (!/\.[^\/]+$/.test(p)) p += ".zara"
            var err = backend.saveFile(p)
            if (err !== "") { root.showError(err); after = null; return }
            if (after) { var a = after; after = null; a() }
        }
        onRejected: after = null
    }
    Dialog {
        id: discardDialog
        title: "Unsaved changes"
        modal: true
        anchors.centerIn: parent
        standardButtons: Dialog.Save | Dialog.Discard | Dialog.Cancel
        Label { text: "The document has unsaved changes." }
        onAccepted: { var a = root.pendingAction; root.pendingAction = null; root.saveThen(a) }
        onDiscarded: { var a = root.pendingAction; root.pendingAction = null; close(); if (a) a() }
        onRejected: root.pendingAction = null
    }
    Dialog {
        id: errorDialog
        title: "Zara"
        modal: true
        anchors.centerIn: parent
        standardButtons: Dialog.Ok
        Label { text: root.errorText; wrapMode: Text.Wrap; width: 360 }
    }

    // PNG export: pick the resolution and background first, then where to save.
    Dialog {
        id: pngOptions
        title: "Export as PNG"
        modal: true
        anchors.centerIn: parent
        standardButtons: Dialog.Ok | Dialog.Cancel
        property real dpi: 96
        property bool selOnly: false
        onAboutToShow: { selOnly = false; selectionBox.checked = false; dpiBox.currentIndex = 0 }
        onAccepted: pngDialog.open()
        ColumnLayout {
            spacing: 10
            RowLayout {
                Label { text: "Resolution" }
                ComboBox {
                    id: dpiBox
                    model: ["96 dpi (1 px per unit)", "192 dpi (2x)", "300 dpi (print)", "600 dpi", "Custom"]
                    onActivated: {
                        var v = [96, 192, 300, 600]
                        if (currentIndex < 4) { pngOptions.dpi = v[currentIndex]; customDpi.text = v[currentIndex] }
                    }
                    Component.onCompleted: pngOptions.dpi = 96
                }
                TextField {
                    id: customDpi
                    text: "96"
                    implicitWidth: 64
                    validator: DoubleValidator { bottom: 1; top: 4800 }
                    onTextEdited: {
                        var v = parseFloat(text)
                        if (!isNaN(v)) { pngOptions.dpi = v; dpiBox.currentIndex = 4 }
                    }
                }
                Label { text: "dpi" }
            }
            Check { id: transparentBox; text: "Transparent background" }
            Check {
                id: selectionBox
                text: "Selection only"
                enabled: backend.selectionCount > 0
                onToggled: pngOptions.selOnly = checked
            }
            Label {
                text: backend.pngSize(pngOptions.dpi, pngOptions.selOnly && backend.selectionCount > 0)
                color: Theme.textDim
            }
        }
    }
    FileDialog {
        id: pdfDialog
        title: "Export as PDF"
        fileMode: FileDialog.SaveFile
        nameFilters: ["PDF documents (*.pdf)", "All files (*)"]
        onAccepted: {
            var p = root.urlToPath(selectedFile)
            if (!/\.[^\/]+$/.test(p)) p += ".pdf"
            var err = backend.exportPdf(p)
            if (err !== "") root.showError(err)
        }
    }
    FileDialog {
        id: pngDialog
        title: "Export as PNG"
        fileMode: FileDialog.SaveFile
        nameFilters: ["PNG images (*.png)", "All files (*)"]
        onAccepted: {
            var p = root.urlToPath(selectedFile)
            if (!/\.[^\/]+$/.test(p)) p += ".png"
            var err = backend.exportPng(p, pngOptions.dpi, transparentBox.checked,
                                        pngOptions.selOnly && backend.selectionCount > 0)
            if (err !== "") root.showError(err)
        }
    }
    Dialog {
        id: importDialog
        title: "Imported with differences"
        modal: true
        anchors.centerIn: parent
        standardButtons: Dialog.Ok
        property string file: ""
        ColumnLayout {
            spacing: 8
            Label {
                text: "Some parts of " + importDialog.file + " could not be reproduced exactly:"
                wrapMode: Text.Wrap
                Layout.preferredWidth: 420
            }
            Label {
                text: backend.importNotes
                wrapMode: Text.Wrap
                Layout.preferredWidth: 420
                color: Theme.warning
            }
        }
    }

    // ---- Actions (menus, toolbar buttons and shortcuts share these) ---------------
    Action { id: actNew; text: "&New"; shortcut: StandardKey.New; onTriggered: root.confirmDiscard(function() { backend.newDocument() }) }
    Action { id: actOpen; text: "&Open…"; shortcut: StandardKey.Open; onTriggered: root.confirmDiscard(function() { openDialog.open() }) }
    Action { id: actSave; text: "&Save"; shortcut: StandardKey.Save; onTriggered: root.save() }
    Action { id: actSaveAs; text: "Save &As…"; shortcut: StandardKey.SaveAs; onTriggered: saveDialog.open() }
    Action { id: actImportSvg; text: "&Import SVG…"; shortcut: "Ctrl+I"; onTriggered: importSvgDialog.open() }
    Action { id: actImportPdf; text: "Import &PDF…"; shortcut: "Ctrl+Shift+I"; onTriggered: importPdfDialog.open() }
    Action { id: actExportPng; text: "Export as &PNG…"; shortcut: "Ctrl+Shift+P"; onTriggered: pngOptions.open() }
    Action { id: actExportPdf; text: "Export as P&DF…"; shortcut: "Ctrl+Shift+D"; onTriggered: pdfDialog.open() }
    Action { id: actExportSvg; text: "Export as &SVG…"; shortcut: "Ctrl+Shift+E"; onTriggered: exportDialog.open() }
    Action { id: actQuit; text: "&Quit"; shortcut: StandardKey.Quit; onTriggered: root.close() }

    Action { id: actUndo; text: "&Undo"; shortcut: StandardKey.Undo; enabled: backend.canUndo && !tool.dragging; onTriggered: backend.undo() }
    // Redo is bound explicitly, each key to exactly one owner: StandardKey.Redo means Ctrl+Y on some
    // desktops and Ctrl+Shift+Z on others, and where it was Ctrl+Y it collided with the separate
    // Ctrl+Y shortcut below, which Qt treats as ambiguous (so the key fired only some of the time).
    Action { id: actRedo; text: "&Redo"; shortcut: "Ctrl+Shift+Z"; enabled: backend.canRedo && !tool.dragging; onTriggered: backend.redo() }
    readonly property bool canCopy: backend.selectionCount > 0 && !(activeTool === 6 && backend.nodeSelected) && !tool.dragging
    Action { id: actCut; text: "Cu&t"; shortcut: StandardKey.Cut; enabled: root.canCopy; onTriggered: root.copySelection(true) }
    Action { id: actCopy; text: "&Copy"; shortcut: StandardKey.Copy; enabled: root.canCopy; onTriggered: root.copySelection(false) }
    Action { id: actPaste; text: "&Paste"; shortcut: StandardKey.Paste; enabled: !tool.dragging; onTriggered: root.pasteClipboard(false) }
    Action { id: actPasteInPlace; text: "Paste in P&lace"; shortcut: "Ctrl+Shift+V"; enabled: !tool.dragging; onTriggered: root.pasteClipboard(true) }
    Action { id: actDuplicate; text: "&Duplicate"; shortcut: "Ctrl+D"; enabled: root.canCopy; onTriggered: backend.duplicate() }
    Action { id: actDelete; text: "&Delete"; shortcut: StandardKey.Delete; enabled: root.deleteObjects; onTriggered: backend.deleteSelection() }
    // Path operations on the selected shapes; a refusal is reported in a small message at the bottom of the canvas.
    property string pathOpStatus: ""
    // The message goes away by itself after a few seconds (it also goes when the selection changes).
    onPathOpStatusChanged: if (pathOpStatus !== "") toastTimer.restart()
    Timer { id: toastTimer; interval: 5000; repeat: false; onTriggered: root.pathOpStatus = "" }
    function pathOp(op) {
        var r = backend.booleanOp(op)
        pathOpStatus = r === 0 ? "" : r === 1 ? "Select at least two shapes." : r === 2 ? "Nothing would be left, so nothing was changed." : "That could not be done."
    }
    // Other path commands: "reverse", "toPath", "join", "break". The panel shows what went wrong.
    function pathCmd(name) {
        var r = name === "reverse" ? backend.reversePaths()
              : name === "toPath" ? backend.objectsToPaths()
              : name === "join" ? backend.joinPaths()
              : name === "group" ? backend.groupSelection()
              : name === "ungroup" ? backend.ungroupSelection()
              : backend.breakAtNode()
        var why = {
            reverse: "Select a path to reverse.",
            toPath: "Nothing to convert: the selection is already paths. Only rectangles, ellipses and text turn into paths (a rectangle from an import, a paste or a boolean operation already is one).",
            join: "Select open paths with at least three points in total (one path closes itself).",
            group: "Select two or more objects that are not already the whole contents of one group.",
            ungroup: "Select a group to ungroup (a group with a clipping outline is kept as it is).",
            "break": "Select an anchor in the middle of an open path, or any anchor of a closed one."
        }
        pathOpStatus = r === 0 ? "" : r === 1 ? why[name] : "That could not be done."
        // A converted shape is now a path: switch to the Node tool so its nodes can be edited at once.
        if (name === "toPath" && r === 0) activeTool = 6
    }
    // Grouping. Ctrl+G groups the selection (one group per set of objects), Ctrl+Shift+G ungroups.
    Action { id: actGroup; text: "&Group"; shortcut: "Ctrl+G"; enabled: root.canArrange; onTriggered: root.pathCmd("group") }
    Action { id: actUngroup; text: "&Ungroup"; shortcut: "Ctrl+Shift+G"; enabled: root.canArrange; onTriggered: root.pathCmd("ungroup") }
    // Stacking order: 0 front, 1 forward one step, 2 backward one step, 3 back.
    function arrangeCmd(how) {
        var r = backend.arrange(how)
        pathOpStatus = r === 0 ? "" : r === 1 ? "Already there." : "That could not be done."
    }
    readonly property bool canArrange: backend.selectionCount > 0 && !backend.textEditing && root.activeTool !== 6
    Action { id: actFront; text: "Bring to &Front"; shortcut: "Ctrl+F"; enabled: root.canArrange; onTriggered: root.arrangeCmd(0) }
    Action { id: actForward; text: "Bring F&orward"; shortcut: "Ctrl+Shift+F"; enabled: root.canArrange; onTriggered: root.arrangeCmd(1) }
    Action { id: actBackward; text: "Send Back&ward"; shortcut: "Ctrl+Shift+B"; enabled: root.canArrange; onTriggered: root.arrangeCmd(2) }
    Action { id: actBack; text: "Send to &Back"; shortcut: "Ctrl+B"; enabled: root.canArrange; onTriggered: root.arrangeCmd(3) }
    Action { id: actReverse; text: "&Reverse Direction"; enabled: backend.selectionCount > 0; onTriggered: root.pathCmd("reverse") }
    Action { id: actToPath; text: "Convert to &Path"; shortcut: "Ctrl+Shift+C"; enabled: backend.selectionCount > 0; onTriggered: root.pathCmd("toPath") }
    Action { id: actJoin; text: "&Join Paths"; shortcut: "Ctrl+J"; enabled: backend.selectionCount > 0; onTriggered: root.pathCmd("join") }
    Action { id: actBreak; text: "&Break at Node"; shortcut: "Ctrl+Shift+K"; enabled: root.activeTool === 6 && backend.nodeSelected; onTriggered: root.pathCmd("break") }
    Connections { target: backend; function onSelectionCountChanged() { root.pathOpStatus = "" } }
    Action { id: actUnion; text: "&Union"; enabled: backend.selectionCount >= 2; onTriggered: root.pathOp(0) }
    Action { id: actSubtract; text: "&Subtract (bottom minus the rest)"; enabled: backend.selectionCount >= 2; onTriggered: root.pathOp(1) }
    Action { id: actIntersect; text: "&Intersect"; enabled: backend.selectionCount >= 2; onTriggered: root.pathOp(2) }
    Action { id: actExclude; text: "E&xclude"; enabled: backend.selectionCount >= 2; onTriggered: root.pathOp(3) }
    Action { id: actSelectAll; text: "Select &All"; shortcut: StandardKey.SelectAll; onTriggered: backend.selectAll() }
    Action { id: actSelectNone; text: "Select &None"; onTriggered: backend.clearSelection() }

    Action { id: actZoomIn; text: "Zoom &In"; shortcut: StandardKey.ZoomIn; onTriggered: canvas.zoomAt(2, canvas.width / 2, canvas.height / 2) }
    Action { id: actZoomOut; text: "Zoom &Out"; shortcut: StandardKey.ZoomOut; onTriggered: canvas.zoomAt(-2, canvas.width / 2, canvas.height / 2) }
    Action { id: actFit; text: "&Fit All"; shortcut: "Ctrl+0"; onTriggered: root.fitAll() }
    Action { id: actActual; text: "&Actual Size"; shortcut: "Ctrl+1"; onTriggered: root.actualSize() }
    Action { id: actZoomSel; text: "Zoom to &Selection"; shortcut: "Ctrl+2"; enabled: backend.selectionCount > 0; onTriggered: root.zoomSelection() }
    // Tab hides or shows the dock, the side panel and the menu bar, as in GIMP. F11 is true fullscreen.
    Action {
        id: actChrome
        text: root.chromeHidden ? "Show &Toolbars and Panels" : "Hide &Toolbars and Panels"
        shortcut: "Tab"
        enabled: !root.typingInText()
        onTriggered: root.chromeHidden = !root.chromeHidden
    }
    Action {
        id: actFullscreen
        text: root.visibility === Window.FullScreen ? "Leave &Fullscreen" : "&Fullscreen"
        shortcut: "F11"
        onTriggered: root.toggleFullscreen()
    }
    ActionGroup { id: sideGroup }
    Action { id: actSideLeft; text: "&Left"; checkable: true; ActionGroup.group: sideGroup; checked: ui.toolbarSide === "left"; onTriggered: ui.toolbarSide = "left" }
    Action { id: actSideRight; text: "&Right"; checkable: true; ActionGroup.group: sideGroup; checked: ui.toolbarSide === "right"; onTriggered: ui.toolbarSide = "right" }
    Action { id: actSideTop; text: "&Top"; checkable: true; ActionGroup.group: sideGroup; checked: ui.toolbarSide === "top"; onTriggered: ui.toolbarSide = "top" }
    Action { id: actSideBottom; text: "&Bottom"; checkable: true; ActionGroup.group: sideGroup; checked: ui.toolbarSide === "bottom"; onTriggered: ui.toolbarSide = "bottom" }
    Action { id: actGrid; text: "Snap to &Grid"; shortcut: "G"; checkable: true; checked: backend.snapGrid; onTriggered: backend.snapGrid = checked }
    Action { id: actObjSnap; text: "Snap to &Objects"; shortcut: "S"; checkable: true; checked: backend.snapObjects; onTriggered: backend.snapObjects = checked }

    // Extra key bindings for actions above.
    Shortcut { sequences: ["Backspace"]; enabled: root.deleteObjects && backend.penSvg === ""; onActivated: backend.deleteSelection() }
    Shortcut { sequences: ["Ctrl+Y"]; enabled: backend.canRedo && !tool.dragging; onActivated: backend.redo() }
    Shortcut { sequences: ["Ctrl+="]; onActivated: actZoomIn.trigger() }

    // The menus: not the window's own menu bar but the first thing in the options bar's row, so the
    // properties start right after "View" and the whole strip hides and shows together.
    MenuBar {
        id: mainMenu
        parent: optbar.menuSlot
        height: 24
        background: Item {}
        delegate: MenuBarItem { implicitHeight: 24; topPadding: 0; bottomPadding: 0 }
        Menu {
            title: "&File"
            MenuItem { action: actNew }
            MenuItem { action: actOpen }
            MenuSeparator {}
            MenuItem { action: actSave }
            MenuItem { action: actSaveAs }
            MenuSeparator {}
            MenuItem { action: actImportSvg }
            MenuItem { action: actImportPdf }
            MenuItem { action: actExportPng }
            MenuItem { action: actExportPdf }
            MenuItem { action: actExportSvg }
            MenuSeparator {}
            MenuItem { action: actQuit }
        }
        Menu {
            title: "&Edit"
            MenuItem { action: actUndo }
            MenuItem { action: actRedo }
            MenuSeparator {}
            MenuItem { action: actCut }
            MenuItem { action: actCopy }
            MenuItem { action: actPaste }
            MenuItem { action: actPasteInPlace }
            MenuItem { action: actDuplicate }
            MenuSeparator {}
            MenuItem { action: actDelete }
            MenuItem { action: actSelectAll }
            MenuItem { action: actSelectNone }
        }
        Menu {
            title: "&Object"
            MenuItem { action: actUnion }
            MenuItem { action: actSubtract }
            MenuItem { action: actIntersect }
            MenuItem { action: actExclude }
            MenuSeparator {}
            MenuItem { action: actGroup }
            MenuItem { action: actUngroup }
            MenuSeparator {}
            MenuItem { action: actFront }
            MenuItem { action: actForward }
            MenuItem { action: actBackward }
            MenuItem { action: actBack }
            MenuSeparator {}
            MenuItem { action: actToPath }
            MenuItem { action: actReverse }
            MenuItem { action: actJoin }
            MenuItem { action: actBreak }
        }
        Menu {
            title: "&View"
            MenuItem { action: actZoomIn }
            MenuItem { action: actZoomOut }
            MenuItem { action: actFit }
            MenuItem { action: actActual }
            MenuItem { action: actZoomSel }
            MenuSeparator {}
            MenuItem { action: actGrid }
            MenuItem { action: actObjSnap }
            MenuSeparator {}
            MenuItem { action: actChrome }
            MenuItem { action: actFullscreen }
            Menu {
                title: "&Toolbar position"
                MenuItem { action: actSideLeft }
                MenuItem { action: actSideRight }
                MenuItem { action: actSideTop }
                MenuItem { action: actSideBottom }
            }
        }
    }

    SidePanel {
        id: panel
        backend: backend
        anchors { right: parent.right; top: parent.top; bottom: parent.bottom; rightMargin: root.chromeHidden ? -width : 0 }
        // It slides out toward its edge and fades; the canvas takes the freed space at once (a
        // canvas that resized on every animation frame would re-render on every frame).
        opacity: root.chromeHidden ? 0 : 1
        visible: opacity > 0.01
        Behavior on anchors.rightMargin { NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }
        Behavior on opacity { NumberAnimation { duration: 140 } }
    }

    TileCanvas {
        id: canvas
        // The canvas takes its final place at once: anchored to where the bar and the panel will rest
        // (their height and width), not to their animated edges. Following those would resize the canvas
        // on every frame of the slide, re-rendering tiles each time and making anything floating over
        // it (the dock, the pill) drift while it slides in.
        anchors { left: parent.left; top: parent.top; bottom: parent.bottom; right: parent.right
                  topMargin: root.chromeHidden ? 0 : optbar.height
                  rightMargin: root.chromeHidden ? 0 : panel.width }

        onViewChanged: backend.updateView(width * dpr, height * dpr, panX, panY, zoomIndex, dpr)

        // When the canvas moves down or up in the window (the options bar grew or shrank, or the
        // chrome was hidden), shift the view the opposite way so the drawing stays exactly where it
        // was on screen instead of jumping.
        property real lastY: -1
        onYChanged: {
            if (lastY >= 0 && Math.abs(y - lastY) > 0.01) setView(panX, panY + (y - lastY) * dpr, zoomIndex)
            lastY = y
        }

        // Middle button pans.
        DragHandler {
            id: pan
            // Mouse only: a touch drag belongs to the tools (and the pinch), and this handler
            // would otherwise steal it from them.
            acceptedDevices: PointerDevice.Mouse
            acceptedButtons: Qt.MiddleButton
            target: null
            property real lastX: 0
            property real lastY: 0
            onActiveChanged: { lastX = 0; lastY = 0 }
            onTranslationChanged: {
                canvas.panBy(translation.x - lastX, translation.y - lastY)
                lastX = translation.x
                lastY = translation.y
            }
        }

        WheelHandler {
            id: wheel
            enabled: !tool.dragging
            property real acc: 0
            onWheel: (e) => {
                acc += e.angleDelta.y / 120
                var steps = Math.trunc(acc)
                if (steps !== 0) {
                    acc -= steps
                    canvas.zoomAt(steps, point.position.x, point.position.y)
                }
            }
        }

        // Two fingers (touchscreen) or a touchpad pinch: zoom about the midpoint between the
        // fingers while it moves with them, so the drawing follows the fingers. Zoom comes in
        // the same quarter-octave steps as the wheel; the soft preview fills in between.
        PinchHandler {
            id: pinch
            target: null
            acceptedDevices: PointerDevice.TouchScreen | PointerDevice.TouchPad
            minimumPointCount: 2
            maximumPointCount: 2
            dragThreshold: 2                    // start almost at once: little movement is lost
            property int appliedSteps: 0
            property real lastX: 0
            property real lastY: 0
            onActiveChanged: {
                if (active) {
                    tool.abortGesture()         // a finger that had started a tool action stops it
                    appliedSteps = 0
                    // Count from where the midpoint first landed, not from where the gesture
                    // crossed its threshold, so the first bit of movement isn't lost.
                    lastX = centroid.pressPosition.x
                    lastY = centroid.pressPosition.y
                    follow()
                }
            }
            function follow() {
                if (!active) return
                canvas.panBy(centroid.position.x - lastX, centroid.position.y - lastY)
                lastX = centroid.position.x
                lastY = centroid.position.y
                if (activeScale <= 0) return
                var steps = Math.round(4 * Math.log(activeScale) / Math.LN2)
                if (steps !== appliedSteps) {
                    canvas.zoomAt(steps - appliedSteps, centroid.position.x, centroid.position.y)
                    appliedSteps = steps
                }
            }
            onCentroidChanged: follow()
            onActiveScaleChanged: follow()
        }

        // The selection tool: click, shift-click, rubber band, drag to move, and the
        // scale and rotate handles around the selection.
        MouseArea {
            id: tool
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton
            hoverEnabled: true
            focus: true
            readonly property int toolNow: root.spaceDown ? 3 : root.activeTool
            // While text is being edited every key is for the text, so single-letter tool
            // shortcuts must not fire; Ctrl combinations stay shortcuts except the ones a text
            // field owns (select all, clipboard, word and text-wide movement).
            Keys.onShortcutOverride: (e) => {
                if (!backend.textEditing) return
                if ((e.modifiers & (Qt.ControlModifier | Qt.MetaModifier)) === 0) { e.accepted = true; return }
                switch (e.key) {
                case Qt.Key_A: case Qt.Key_C: case Qt.Key_X: case Qt.Key_V:
                case Qt.Key_Left: case Qt.Key_Right: case Qt.Key_Home: case Qt.Key_End:
                    e.accepted = true
                }
            }
            Keys.onPressed: (e) => {
                if (backend.textEditing) { root.textKey(e); return }
                if (e.key === Qt.Key_Space && !e.isAutoRepeat) { root.spaceDown = true; e.accepted = true }
            }
            Keys.onReleased: (e) => { if (e.key === Qt.Key_Space && !e.isAutoRepeat) { root.spaceDown = false; e.accepted = true } }
            cursorShape: {
                if (toolNow === 3) return mode === 4 ? Qt.ClosedHandCursor : Qt.OpenHandCursor
                if (toolNow === 7) return Qt.IBeamCursor
                if (toolNow <= 2 && (hoverRadius || mode === 10)) return Qt.PointingHandCursor
                if (toolNow > 2 || (toolNow >= 0 && mode !== 2 && hoverHandle < 0)) return Qt.CrossCursor
                if (mode === 1 && dragging) return Qt.ClosedHandCursor
                var h = mode === 2 ? handle : hoverHandle
                switch (h) {
                case 0: case 4: return Qt.SizeFDiagCursor
                case 2: case 6: return Qt.SizeBDiagCursor
                case 1: case 5: return Qt.SizeVerCursor
                case 3: case 7: return Qt.SizeHorCursor
                case 8: return Qt.PointingHandCursor
                default: return Qt.ArrowCursor
                }
            }
            // -1 = idle, 0 = rubber band, 1 = move, 2 = scale or rotate handle, 3 = drawing a shape, 4 = hand pan, 5 = zoom, 6 = pen, 7 = node editing
            property int mode: -1
            property int handle: -1             // handle being dragged (0-7 scale, 8 rotate)
            property int hoverHandle: -1
            property bool hoverRadius: false    // the pointer is over the corner-radius handle
            property bool dragging: false
            property bool finishing: false      // drop finished; waiting for tiles before hiding the overlay
            property real startX: 0
            property real startY: 0
            property real curX: 0
            property real curY: 0
            property bool touchBand: false      // Alt held: the rubber band selects anything it touches
            // Affine currently applied to the overlay, in logical item pixels:
            // x' = a x + c y + tx, y' = b x + d y + ty
            property var shown: [1, 0, 0, 1, 0, 0]
            readonly property real handleGap: 24    // rotation handle distance above the box (px)
            readonly property real handleTol: 7     // grab radius (px)

            // Show the dragged layer once the tiles beneath it no longer contain the objects.
            function applyOverlay() {
                if (!dragging || (mode !== 1 && mode !== 2)) return
                // Rectangles and ellipses being scaled are edited live, so there is no layer to
                // stretch: drop the one that was started.
                if (backend.liveResize) {
                    if (canvas.overlayActive) canvas.clearOverlay()
                    return
                }
                if (backend.busy || !canvas.overlayActive) return
                if (mode === 1) {
                    shown = [1, 0, 0, 1, backend.mvDx * canvas.scale, backend.mvDy * canvas.scale]
                } else {
                    // World affine -> screen: same linear part, translation M*o + s*t - o,
                    // where o is the pan in logical pixels.
                    var a = backend.xfA, b = backend.xfB, c = backend.xfC, d = backend.xfD
                    var s = canvas.scale
                    var ox = canvas.panX / canvas.dpr, oy = canvas.panY / canvas.dpr
                    shown = [a, b, c, d,
                             a * ox + c * oy + s * backend.xfE - ox,
                             b * ox + d * oy + s * backend.xfF - oy]
                }
                canvas.setOverlayTransform(shown[0], shown[1], shown[2], shown[3], shown[4], shown[5])
            }

            // Modifier bits for the backend: 1 Shift (constrain), 2 Alt (from centre), 4 Ctrl (bypass snapping).
            function flagsOf(mods) {
                return ((mods & Qt.ShiftModifier) ? 1 : 0) | ((mods & Qt.AltModifier) ? 2 : 0)
                       | ((mods & Qt.ControlModifier) ? 4 : 0)
            }

            function worldTol() { return handleTol / canvas.scale }
            function worldGap() { return handleGap / canvas.scale }

            onPressed: (m) => {
                startX = curX = m.x
                startY = curY = m.y
                dragging = false
                handle = -1
                touchBand = (m.modifiers & Qt.AltModifier) !== 0
                shown = [1, 0, 0, 1, 0, 0]
                forceActiveFocus()
                if (toolNow === 3) { mode = 4; return }     // hand: drag pans
                if (toolNow === 4) { mode = 5; return }     // zoom: click zooms, drag zooms to a box
                if (toolNow === 7) {                        // text: click into text, or start new text
                    mode = 7 + backend.textPress(canvas.worldX(m.x), canvas.worldY(m.y), worldTol(), flagsOf(m.modifiers))
                    return
                }
                if (toolNow === 6) {                        // node tool: pick a path, grab a node or handle
                    mode = 7
                    backend.nodePress(canvas.worldX(m.x), canvas.worldY(m.y), worldTol(), flagsOf(m.modifiers))
                    return
                }
                if (toolNow === 5) {                        // pen: click adds a corner, drag pulls out handles
                    mode = 6
                    var closed = backend.penPress(canvas.worldX(m.x), canvas.worldY(m.y), worldTol())
                    if (closed) mode = -1
                    return
                }
                if (root.radiusPos !== null
                        && backend.radiusHandleHit(canvas.worldX(m.x), canvas.worldY(m.y), canvas.scale)) {
                    mode = 10                               // the corner-radius handle of a selected rectangle
                    backend.radiusBegin()
                    return
                }
                if (toolNow >= 0 && toolNow <= 2 && backend.selectionCount > 0) {
                    // A shape tool still lets you scale or rotate what is selected: grabbing one
                    // of its handles works as with the select tool. Anywhere else draws.
                    var gh = backend.hitHandle(canvas.worldX(m.x), canvas.worldY(m.y), worldTol(), worldGap())
                    if (gh >= 0) {
                        mode = 2
                        handle = gh
                        return
                    }
                }
                if (toolNow >= 0) {                         // a shape tool: the drag draws a new shape
                    mode = 3
                    return
                }
                var wx = canvas.worldX(m.x), wy = canvas.worldY(m.y)
                var h = backend.selectionCount > 0 ? backend.hitHandle(wx, wy, worldTol(), worldGap()) : -1
                if (h >= 0) {
                    mode = 2
                    handle = h
                    return
                }
                var tol = 4 / canvas.scale
                mode = backend.press(wx, wy, tol, (m.modifiers & Qt.ShiftModifier) !== 0)
            }
            onPositionChanged: (m) => {
                if (!pressed) {
                    if (toolNow === 5) backend.penHover(canvas.worldX(m.x), canvas.worldY(m.y), worldTol())
                    hoverRadius = toolNow <= 2 && root.radiusPos !== null
                                  && backend.radiusHandleHit(canvas.worldX(m.x), canvas.worldY(m.y), canvas.scale)
                    hoverHandle = backend.selectionCount > 0
                        ? backend.hitHandle(canvas.worldX(m.x), canvas.worldY(m.y), worldTol(), worldGap()) : -1
                    return
                }
                if (mode < 0) return
                if (mode === 10) {
                    dragging = true
                    backend.radiusDrag(canvas.worldX(m.x), canvas.worldY(m.y), canvas.scale)
                    return
                }
                if (mode === 8 || mode === 9) {     // text: select by dragging, or size an area
                    if (!dragging && Math.hypot(m.x - startX, m.y - startY) < 3) return   // still a click
                    dragging = true
                    backend.textDrag(canvas.worldX(m.x), canvas.worldY(m.y))
                    return
                }
                if (mode === 6) {
                    if (!dragging && Math.hypot(m.x - startX, m.y - startY) < 3) return   // still a click
                    dragging = true
                    backend.penDrag(canvas.worldX(m.x), canvas.worldY(m.y))
                    return
                }
                if (mode === 7) {
                    if (!dragging && Math.hypot(m.x - startX, m.y - startY) < 3) return   // still a click
                    dragging = true
                    // Alt: drag one handle of a smooth anchor on its own.
                    backend.nodeDrag(canvas.worldX(m.x), canvas.worldY(m.y), flagsOf(m.modifiers))
                    return
                }
                if (mode === 4) {
                    canvas.panBy(m.x - curX, m.y - curY)
                    curX = m.x
                    curY = m.y
                    return
                }
                curX = m.x
                curY = m.y
                touchBand = (m.modifiers & Qt.AltModifier) !== 0
                if (!dragging) {
                    if (Math.hypot(curX - startX, curY - startY) < 3) return   // still a click
                    dragging = true
                    if (mode === 1 || mode === 2) backend.beginMove()
                }
                if (mode === 5) return
                if (mode === 3) {
                    // Shift: square, circle or 45 degree line. Alt: draw from the centre.
                    backend.updatePreview(root.activeTool,
                                          canvas.worldX(startX), canvas.worldY(startY),
                                          canvas.worldX(curX), canvas.worldY(curY),
                                          flagsOf(m.modifiers))
                    return
                }
                if (mode === 2) {
                    // Shift: keep proportions (scale) or snap to 15 degrees (rotate). Alt: scale from the centre.
                    backend.updateTransform(handle,
                                            canvas.worldX(startX), canvas.worldY(startY),
                                            canvas.worldX(curX), canvas.worldY(curY),
                                            flagsOf(m.modifiers))
                }
                if (mode === 1) {
                    backend.updateMove((curX - startX) / canvas.scale, (curY - startY) / canvas.scale,
                                       (m.modifiers & Qt.ControlModifier) !== 0)
                }
                applyOverlay()
            }
            onReleased: (m) => {
                if (mode === 9) {
                    backend.textEnd(canvas.worldX(m.x), canvas.worldY(m.y), dragging)
                } else if (mode === 10) {
                    backend.radiusEnd()
                } else if (mode === 6) {
                    backend.penRelease()
                } else if (mode === 7) {
                    backend.nodeRelease()
                } else if ((mode === 1 || mode === 2) && dragging) {
                    if (mode === 1) {
                        backend.commitMove(backend.mvDx, backend.mvDy)
                    } else {
                        backend.commitTransform()
                    }
                    // Keep the overlay at the drop position until the re-rendered tiles are in.
                    if (backend.busy) finishing = true
                    else canvas.clearOverlay()
                } else if (mode === 5) {
                    if (dragging) {
                        canvas.zoomToRect(canvas.worldX(Math.min(startX, curX)), canvas.worldY(Math.min(startY, curY)),
                                          canvas.worldX(Math.max(startX, curX)), canvas.worldY(Math.max(startY, curY)), 0)
                    } else {
                        // Click: zoom in one octave about the cursor; Alt zooms out.
                        canvas.zoomAt((m.modifiers & Qt.AltModifier) ? -4 : 4, m.x, m.y)
                    }
                } else if (mode === 3 && dragging) {
                    backend.createShape(root.activeTool,
                                        canvas.worldX(startX), canvas.worldY(startY),
                                        canvas.worldX(curX), canvas.worldY(curY),
                                        flagsOf(m.modifiers))
                } else if (mode === 0 && dragging) {
                    backend.marquee(canvas.worldX(startX), canvas.worldY(startY),
                                    canvas.worldX(curX), canvas.worldY(curY),
                                    (m.modifiers & Qt.AltModifier) !== 0,
                                    (m.modifiers & Qt.ShiftModifier) !== 0)
                }
                mode = -1
                handle = -1
                dragging = false
            }
            // Stop whatever the pointer had started, without leaving a trace: a move or
            // transform in progress is dropped (the objects stay where they were), a shape
            // preview or guide disappears, a pen tap loses its anchor, a node drag is undone.
            // Used when a second finger turns the touch into a pinch, or the grab is lost.
            function abortGesture() {
                if ((mode === 1 || mode === 2) && dragging) {
                    backend.commitMove(0, 0)               // unchanged: restores the hidden tiles
                    shown = [1, 0, 0, 1, 0, 0]
                    canvas.setOverlayTransform(1, 0, 0, 1, 0, 0)
                    if (backend.busy) finishing = true
                    else canvas.clearOverlay()
                } else if (mode === 3) {
                    backend.clearGuides()
                } else if (mode === 6) {
                    backend.penRelease()
                    backend.penBackspace()
                } else if (mode === 7) {
                    backend.nodeRelease()
                    if (dragging) backend.undo()
                } else if (mode === 10) {
                    backend.radiusEnd()
                    if (dragging) backend.undo()
                }
                mode = -1
                handle = -1
                dragging = false
            }
            onCanceled: abortGesture()
            // Double-clicking text with the select tool (or the text tool) edits it.
            // With the Node tool, double-clicking a path's line adds a node there. With the select tool,
            // double-clicking a path switches to the Node tool to edit it.
            onDoubleClicked: (m) => {
                var wx = canvas.worldX(m.x), wy = canvas.worldY(m.y)
                if (root.activeTool === 6) { backend.nodeAddAt(wx, wy, worldTol()); return }
                if (root.activeTool !== -1 && root.activeTool !== 7) return
                var wasText = root.activeTool === 7
                root.activeTool = 7
                if (!backend.textBeginAt(wx, wy, worldTol()) && !wasText) {
                    root.activeTool = -1
                    if (backend.nodePress(wx, wy, worldTol(), 0) === 4) {
                        backend.nodeRelease()
                        root.activeTool = 6
                    }
                }
            }

            // Right-click in the Node tool: a menu for the node or the line under the pointer.
            TapHandler {
                acceptedButtons: Qt.RightButton
                enabled: root.activeTool === 6
                onTapped: (ep, button) => {
                    var x = ep.position.x, y = ep.position.y
                    var wx = canvas.worldX(x), wy = canvas.worldY(y)
                    var kind = backend.nodeContext(wx, wy, tool.worldTol())
                    if (kind === 1) nodeMenu.popup(x, y)
                    else if (kind === 2) { lineMenu.wx = wx; lineMenu.wy = wy; lineMenu.popup(x, y) }
                }
            }
            Menu {
                id: nodeMenu
                MenuItem { text: "Break at Node"; onTriggered: root.pathCmd("break") }
                MenuItem { text: "Delete Node"; onTriggered: backend.nodeDelete() }
            }
            Menu {
                id: lineMenu
                property real wx: 0
                property real wy: 0
                MenuItem { text: "Add Node Here"; onTriggered: backend.nodeAddAt(lineMenu.wx, lineMenu.wy, tool.worldTol()) }
                MenuItem {
                    text: "Add Node and Break Here"
                    onTriggered: root.pathOpStatus = backend.nodeBreakAt(lineMenu.wx, lineMenu.wy, tool.worldTol()) === 0 ? "" : "That could not be done."
                }
            }
        }

        Connections {
            target: backend
            function onBusyChanged() {
                if (!backend.busy && tool.finishing) {
                    canvas.clearOverlay()
                    tool.finishing = false
                }
                tool.applyOverlay()
            }
        }
        Connections {
            target: canvas
            function onOverlayChanged() { tool.applyOverlay() }
        }

        // Grid lines, shown while grid snapping is on.
        Shape {
            id: gridLines
            anchors.fill: parent
            visible: backend.snapGrid
            // Rebuilt whenever the view or the grid spacing changes.
            readonly property var lines: {
                var out = []
                var s = canvas.scale, step = backend.gridStep
                if (!backend.snapGrid || step <= 0 || s <= 0) return out
                var ox = canvas.panX / canvas.dpr, oy = canvas.panY / canvas.dpr
                var w = width, h = height
                for (var x = Math.floor(ox / s / step) * step; x * s - ox <= w; x += step) {
                    var sx = Math.round(x * s - ox) + 0.5
                    out.push([Qt.point(sx, 0), Qt.point(sx, h)])
                }
                for (var y = Math.floor(oy / s / step) * step; y * s - oy <= h; y += step) {
                    var sy = Math.round(y * s - oy) + 0.5
                    out.push([Qt.point(0, sy), Qt.point(w, sy)])
                }
                return out
            }
            ShapePath {
                strokeColor: "#302979ff"
                strokeWidth: 1
                fillColor: "transparent"
                PathMultiline { paths: gridLines.lines }
            }
        }

        // Snap guides: the lines a drag has locked onto (above the selection outline).
        Rectangle {
            visible: backend.hasGuideX
            z: 5
            x: Math.round(backend.guideX * canvas.scale - canvas.panX / canvas.dpr)
            y: 0; width: 1; height: parent.height
            color: "#ff2d95"
        }
        Rectangle {
            visible: backend.hasGuideY
            z: 5
            x: 0; width: parent.width; height: 1
            y: Math.round(backend.guideY * canvas.scale - canvas.panY / canvas.dpr)
            color: "#ff2d95"
        }

        // Selection bounds. While a drag preview is showing it follows the overlay.
        Rectangle {
            id: selBox
            readonly property bool previewing: canvas.overlayActive
            visible: backend.selectionCount > 0 && backend.selW >= 0 && root.activeTool !== 6
            x: backend.selX * canvas.scale - canvas.panX / canvas.dpr
            y: backend.selY * canvas.scale - canvas.panY / canvas.dpr
            width: backend.selW * canvas.scale
            height: backend.selH * canvas.scale
            color: "transparent"
            border.color: "#2979ff"
            border.width: 1
            // Item space -> screen: A l + (A - I)(x, y) + t, with (a b c d tx ty) = tool.shown.
            transform: Matrix4x4 {
                matrix: {
                    var m = selBox.previewing ? tool.shown : [1, 0, 0, 1, 0, 0]
                    return Qt.matrix4x4(m[0], m[2], 0, (m[0] - 1) * selBox.x + m[2] * selBox.y + m[4],
                                        m[1], m[3], 0, m[1] * selBox.x + (m[3] - 1) * selBox.y + m[5],
                                        0, 0, 1, 0,
                                        0, 0, 0, 1)
                }
            }
        }

        // Scale handles (8) and the rotation handle, hidden while a drag preview shows.
        Repeater {
            model: 9
            delegate: Item {
                id: hnd
                required property int index
                readonly property var fx: [0, 0.5, 1, 1, 1, 0.5, 0, 0]
                readonly property var fy: [0, 0, 0, 0.5, 1, 1, 1, 0.5]
                readonly property real bx: backend.selX * canvas.scale - canvas.panX / canvas.dpr
                readonly property real by: backend.selY * canvas.scale - canvas.panY / canvas.dpr
                readonly property real bw: backend.selW * canvas.scale
                readonly property real bh: backend.selH * canvas.scale
                visible: backend.selectionCount > 0 && !canvas.overlayActive && !tool.dragging && root.activeTool !== 6
                x: index < 8 ? bx + fx[index] * bw : bx + bw / 2
                y: index < 8 ? by + fy[index] * bh : by - tool.handleGap
                Rectangle {
                    // Stem joining the rotation handle to the box.
                    visible: hnd.index === 8
                    x: -0.5; y: 0
                    width: 1; height: tool.handleGap
                    color: "#2979ff"
                }
                Rectangle {
                    x: -width / 2; y: -height / 2
                    width: hnd.index === 8 ? 10 : 8
                    height: width
                    radius: hnd.index === 8 ? width / 2 : 0
                    color: "white"
                    border.color: "#2979ff"
                    border.width: 1
                }
            }
        }

        // Preview of the shape being drawn.
        Item {
            id: preview
            visible: tool.mode === 3 && tool.dragging
            readonly property real s: canvas.scale
            readonly property real ox: canvas.panX / canvas.dpr
            readonly property real oy: canvas.panY / canvas.dpr
            readonly property real x0: backend.pvX0 * s - ox
            readonly property real y0: backend.pvY0 * s - oy
            readonly property real x1: backend.pvX1 * s - ox
            readonly property real y1: backend.pvY1 * s - oy
            Rectangle {
                visible: root.activeTool === 0
                radius: Math.min(backend.newCornerRadius * preview.s, Math.min(width, height) / 2)
                x: preview.x0; y: preview.y0
                width: preview.x1 - preview.x0; height: preview.y1 - preview.y0
                color: "#304a90d9"
                border.color: "#1e3250"
                border.width: 1
            }
            Shape {
                anchors.fill: parent
                visible: root.activeTool === 1
                ShapePath {
                    strokeColor: "#1e3250"
                    strokeWidth: 1
                    fillColor: "#304a90d9"
                    PathAngleArc {
                        centerX: (preview.x0 + preview.x1) / 2
                        centerY: (preview.y0 + preview.y1) / 2
                        radiusX: Math.abs(preview.x1 - preview.x0) / 2
                        radiusY: Math.abs(preview.y1 - preview.y0) / 2
                        startAngle: 0
                        sweepAngle: 360
                    }
                }
            }
            Shape {
                anchors.fill: parent
                visible: root.activeTool === 2
                ShapePath {
                    strokeColor: "#1e3250"
                    strokeWidth: 2
                    fillColor: "transparent"
                    startX: preview.x0
                    startY: preview.y0
                    PathLine { x: preview.x1; y: preview.y1 }
                }
            }
        }

        // The corner-radius handle: a yellow-edged circle on the top edge of a selected rectangle.
        Rectangle {
            id: radiusHandleItem
            readonly property bool shown: root.radiusPos !== null && root.activeTool <= 2
                                          && (!tool.dragging || tool.mode === 10)
            visible: shown
            // Same size and stroke as the corner handles (8 px, white, 1 px border), a circle, in yellow.
            width: 8; height: 8
            radius: width / 2
            color: "white"
            border.color: tool.mode === 10 ? "#e09b00" : "#f5b400"
            border.width: 1
            x: shown ? root.radiusPos[0] * canvas.scale - canvas.panX / canvas.dpr - width / 2 : 0
            y: shown ? root.radiusPos[1] * canvas.scale - canvas.panY / canvas.dpr - height / 2 : 0
        }

        // The box being dragged for new area text.
        Item {
            id: textPreview
            anchors.fill: parent
            visible: tool.mode === 9 && tool.dragging
            readonly property real s: canvas.scale
            Rectangle {
                x: backend.pvX0 * textPreview.s - canvas.panX / canvas.dpr
                y: backend.pvY0 * textPreview.s - canvas.panY / canvas.dpr
                width: (backend.pvX1 - backend.pvX0) * textPreview.s
                height: (backend.pvY1 - backend.pvY0) * textPreview.s
                color: "#202979ff"
                border.color: "#2979ff"
                border.width: 1
            }
        }

        // Text being edited: its frame, the selected characters and a blinking caret.
        Item {
            id: textOv
            anchors.fill: parent
            visible: backend.textEditing
            readonly property real s: canvas.scale
            readonly property real ox: canvas.panX / canvas.dpr
            readonly property real oy: canvas.panY / canvas.dpr
            property bool caretOn: true
            Timer {
                interval: 530; repeat: true; running: backend.textEditing
                onTriggered: textOv.caretOn = !textOv.caretOn
            }
            Connections {
                target: backend
                function onTextCaretChanged() { textOv.caretOn = true }
            }
            Shape {
                transform: [Scale { xScale: textOv.s; yScale: textOv.s }, Translate { x: -textOv.ox; y: -textOv.oy }]
                ShapePath {
                    strokeColor: "#802979ff"
                    strokeWidth: 1 / textOv.s
                    fillColor: "transparent"
                    PathSvg { path: backend.textFrame }
                }
                ShapePath {
                    strokeColor: "transparent"
                    fillColor: "#552979ff"
                    PathSvg { path: backend.textSelection }
                }
                ShapePath {
                    strokeColor: "#101010"
                    strokeWidth: 1.5 / textOv.s
                    fillColor: "transparent"
                    PathSvg { path: textOv.caretOn ? backend.textCaret : "" }
                }
            }
        }

        // The pen path being drawn: outline with the rubber band, then anchors and handles.
        Item {
            id: pen
            anchors.fill: parent
            visible: backend.penSvg !== ""
            readonly property real s: canvas.scale
            readonly property real ox: canvas.panX / canvas.dpr
            readonly property real oy: canvas.panY / canvas.dpr
            readonly property var pts: backend.penAnchors === "" ? [] : JSON.parse(backend.penAnchors)

            Shape {
                transform: [Scale { xScale: pen.s; yScale: pen.s }, Translate { x: -pen.ox; y: -pen.oy }]
                ShapePath {
                    strokeColor: "#1e3250"
                    strokeWidth: 1.5 / pen.s
                    fillColor: "#204a90d9"
                    PathSvg { path: backend.penSvg }
                }
            }
            Repeater {
                model: pen.pts
                delegate: Item {
                    required property var modelData
                    required property int index
                    readonly property real ax: modelData[0] * pen.s - pen.ox
                    readonly property real ay: modelData[1] * pen.s - pen.oy
                    readonly property real ix: modelData[2] * pen.s - pen.ox
                    readonly property real iy: modelData[3] * pen.s - pen.oy
                    readonly property real ex: modelData[4] * pen.s - pen.ox
                    readonly property real ey: modelData[5] * pen.s - pen.oy
                    readonly property bool smooth: Math.abs(ix - ax) + Math.abs(iy - ay) > 0.5
                    // Handle lines and ends.
                    Shape {
                        visible: smooth
                        ShapePath {
                            strokeColor: "#6080b0"; strokeWidth: 1; fillColor: "transparent"
                            startX: ix; startY: iy
                            PathLine { x: ex; y: ey }
                        }
                    }
                    Rectangle { visible: smooth; x: ix - 3; y: iy - 3; width: 6; height: 6; radius: 3; color: "white"; border.color: "#2979ff" }
                    Rectangle { visible: smooth; x: ex - 3; y: ey - 3; width: 6; height: 6; radius: 3; color: "white"; border.color: "#2979ff" }
                    // The anchor: the first one grows and turns green when a click would close the path.
                    Rectangle {
                        readonly property bool closing: index === 0 && backend.penClosable
                        x: ax - width / 2; y: ay - height / 2
                        width: closing ? 12 : 8; height: width
                        color: closing ? "#2ecc71" : (index === pen.pts.length - 1 ? "#2979ff" : "white")
                        border.color: closing ? "#1b8a4b" : "#2979ff"
                        border.width: 1.5
                    }
                }
            }
        }

        // Node editing: handle lines, handles and anchors of the path being edited.
        Item {
            id: nodes
            anchors.fill: parent
            visible: root.activeTool === 6 && backend.nodesJson !== ""
            readonly property real s: canvas.scale
            readonly property real ox: canvas.panX / canvas.dpr
            readonly property real oy: canvas.panY / canvas.dpr
            readonly property var info: backend.nodesJson === "" ? ({ subs: [], sel: null }) : JSON.parse(backend.nodesJson)

            Repeater {
                model: nodes.info.subs
                delegate: Item {
                    required property var modelData
                    required property int index
                    readonly property int sub: index
                    Repeater {
                        model: modelData.a
                        delegate: Item {
                            required property var modelData
                            required property int index
                            readonly property bool selected: nodes.info.sel !== null && nodes.info.sel[0] === sub && nodes.info.sel[1] === index
                            readonly property real ax: modelData[0] * nodes.s - nodes.ox
                            readonly property real ay: modelData[1] * nodes.s - nodes.oy
                            readonly property real ix: modelData[2] * nodes.s - nodes.ox
                            readonly property real iy: modelData[3] * nodes.s - nodes.oy
                            readonly property real ex: modelData[4] * nodes.s - nodes.ox
                            readonly property real ey: modelData[5] * nodes.s - nodes.oy
                            readonly property bool hasIn: Math.abs(ix - ax) + Math.abs(iy - ay) > 0.5
                            readonly property bool hasOut: Math.abs(ex - ax) + Math.abs(ey - ay) > 0.5
                            Shape {
                                visible: hasIn || hasOut
                                ShapePath {
                                    strokeColor: "#6080b0"; strokeWidth: 1; fillColor: "transparent"
                                    startX: hasIn ? ix : ax; startY: hasIn ? iy : ay
                                    PathLine { x: ax; y: ay }
                                    PathLine { x: hasOut ? ex : ax; y: hasOut ? ey : ay }
                                }
                            }
                            Rectangle { visible: hasIn; x: ix - 4; y: iy - 4; width: 8; height: 8; radius: 4; color: "white"; border.color: "#2979ff"; border.width: 1.5 }
                            Rectangle { visible: hasOut; x: ex - 4; y: ey - 4; width: 8; height: 8; radius: 4; color: "white"; border.color: "#2979ff"; border.width: 1.5 }
                            // Squares are corners, circles are smooth anchors; the selected one is filled.
                            Rectangle {
                                x: ax - 5; y: ay - 5; width: 10; height: 10
                                radius: modelData[6] ? 5 : 0
                                color: selected ? "#2979ff" : "white"
                                border.color: "#2979ff"; border.width: 1.5
                            }
                        }
                    }
                }
            }
        }

        // The zoom, Fit and the snap toggles, floating at the bottom-right.
        // The message for an operation that did nothing ("Select at least two shapes.", "Already there.").
        Rectangle {
            id: toast
            objectName: "toast"
            z: 20
            anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 18 }
            width: toastLabel.implicitWidth + 32
            height: 30
            radius: 15
            color: Theme.glass
            border.color: Theme.divider
            opacity: root.pathOpStatus !== "" ? 1 : 0
            visible: opacity > 0.01
            Behavior on opacity { NumberAnimation { duration: 140 } }
            Label { id: toastLabel; anchors.centerIn: parent; text: root.pathOpStatus; color: Theme.text; font.pixelSize: 12 }
            // A click dismisses it, and does not reach the canvas under it.
            MouseArea { anchors.fill: parent; onClicked: root.pathOpStatus = "" }
        }

        StatusPill {
            id: pill
            z: 20
            zoom: canvas.scale
            zoomIndex: canvas.zoomIndex
            fitActive: root.fitScale > 0 && Math.abs(canvas.scale - root.fitScale) < 1e-9
            onZoomTo: (index) => canvas.zoomAt(index - canvas.zoomIndex, canvas.width / 2, canvas.height / 2)
            gridAction: actGrid
            snapAction: actObjSnap
            shown: !root.chromeHidden
            onFit: root.fitAll()
        }

        // The tool dock floats over the canvas (it never resizes it).
        Toolbar {
            id: dock
            z: 20
            side: ui.toolbarSide
            current: root.activeTool
            shown: !root.chromeHidden
            onPicked: (t) => { root.activeTool = t; tool.forceActiveFocus() }
        }

        // Rubber band.
        Rectangle {
            visible: (tool.mode === 0 || tool.mode === 5) && tool.dragging
            x: Math.min(tool.startX, tool.curX)
            y: Math.min(tool.startY, tool.curY)
            width: Math.abs(tool.curX - tool.startX)
            height: Math.abs(tool.curY - tool.startY)
            // Blue: select what is fully inside. Green: Alt held, select what it touches.
            color: tool.mode === 0 && tool.touchBand ? "#2000a050" : "#202979ff"
            border.color: tool.mode === 0 && tool.touchBand ? "#00a050" : "#2979ff"
            border.width: tool.mode === 0 && tool.touchBand ? 2 : 1
        }
    }

    // The options bar: size now, and (next) properties, transparency and the active tool's options.
    OptionsBar {
        id: optbar
        backend: backend
        menuWidth: mainMenu.implicitWidth
        z: 10
        rectActive: root.activeTool === 0 || backend.rectSelected
        textActive: root.activeTool === 7 || backend.textEditing
        nodeActive: root.activeTool === 6
        onTextStyle: (json) => {
            backend.textSetStyle(json)
            if (backend.textEditing) tool.forceActiveFocus()    // keep typing into the text
        }
        onPathCommand: (name) => root.pathCmd(name)
        linked: ui.keepProportions
        onLinkedChanged: ui.keepProportions = linked
        // The width follows where the panel will be, not its animated edge, so the bar does not re-lay
        // itself out on every frame of the slide.
        anchors { left: parent.left; right: root.chromeHidden ? parent.right : panel.left; top: parent.top
                  topMargin: root.chromeHidden ? -height : 0 }
        // Like the panel, it slides away and fades while the canvas takes its place at once.
        opacity: root.chromeHidden ? 0 : 1
        visible: opacity > 0.01
        Behavior on anchors.topMargin { NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }
        Behavior on opacity { NumberAnimation { duration: 140 } }
        onDone: tool.forceActiveFocus()
    }
    Shortcut { sequence: "V"; onActivated: root.activeTool = -1 }
    Shortcut { sequence: "R"; onActivated: root.activeTool = 0 }
    Shortcut { sequence: "E"; onActivated: root.activeTool = 1 }
    Shortcut { sequence: "L"; onActivated: root.activeTool = 2 }
    Shortcut { sequence: "P"; onActivated: root.activeTool = 5 }
    Shortcut { sequence: "A"; onActivated: root.activeTool = 6 }
    Shortcut { sequence: "T"; onActivated: root.activeTool = 7 }
    Shortcut { sequence: "C"; enabled: root.activeTool === 6 && backend.nodeSelected; onActivated: backend.nodeToggleSmooth() }
    Shortcut { sequences: ["Delete", "Backspace"]; enabled: root.activeTool === 6 && backend.nodeSelected; onActivated: backend.nodeDelete() }
    Shortcut { sequences: ["Return", "Enter"]; enabled: backend.penSvg !== ""; onActivated: backend.penFinish() }
    Shortcut { sequence: "Backspace"; enabled: backend.penSvg !== ""; onActivated: backend.penBackspace() }
    Shortcut { sequence: "H"; onActivated: root.activeTool = 3 }
    Shortcut { sequence: "Z"; onActivated: root.activeTool = 4 }

    // View: zoom about the centre, fit everything, zoom to the selection, 100%.

    // Nudge the selection: 1 world unit, 10 with Shift.
    Shortcut { sequence: "Left"; enabled: !tool.dragging; onActivated: backend.nudge(-1, 0) }
    Shortcut { sequence: "Right"; enabled: !tool.dragging; onActivated: backend.nudge(1, 0) }
    Shortcut { sequence: "Up"; enabled: !tool.dragging; onActivated: backend.nudge(0, -1) }
    Shortcut { sequence: "Down"; enabled: !tool.dragging; onActivated: backend.nudge(0, 1) }
    Shortcut { sequence: "Shift+Left"; enabled: !tool.dragging; onActivated: backend.nudge(-10, 0) }
    Shortcut { sequence: "Shift+Right"; enabled: !tool.dragging; onActivated: backend.nudge(10, 0) }
    Shortcut { sequence: "Shift+Up"; enabled: !tool.dragging; onActivated: backend.nudge(0, -10) }
    Shortcut { sequence: "Shift+Down"; enabled: !tool.dragging; onActivated: backend.nudge(0, 10) }

    Shortcut { sequences: ["Escape"]; enabled: !root.inNumberBox(); onActivated: { if (backend.penSvg !== "") backend.penCancel(); else if (root.activeTool >= 0) root.activeTool = -1; else backend.clearSelection() } }

    Label {
        anchors { left: parent.left; bottom: parent.bottom; margins: 8 }
        color: "#404040"
        text: backend.objectCount + " objects · " + backend.selectionCount + " selected · zoom " + canvas.zoomIndex
              + " · " + canvas.tileCount + " tiles" + (backend.busy ? " · rendering" : "")
    }

    // `ZARA_SCREENSHOT=file.png` renders the first complete frame, saves it and quits.
    // With `ZARA_SHOT_ZOOM=n` it then zooms n steps about the centre and saves the very
    // next frames instead (combine with `ZARA_DELAY_MS` to catch the scaled preview).
    // With `ZARA_SHOT_DRAG=1` it instead runs a scripted selection: rubber-band a region,
    // drag it, drop it, undo, saving file.png (selected), file-drag.png (mid-drag),
    // file-moved.png and file-undo.png.
    Timer {
        id: shot
        interval: 100
        repeat: true
        running: backend.screenshotPath() !== ""
        property int quiet: 0
        property bool zoomed: false
        property int stage: 0
        property int wait: 0
        function name(suffix) {
            var p = backend.screenshotPath()
            return suffix === "" ? p : p.replace(/\.png$/, "-" + suffix + ".png")
        }
        function save(suffix, then, keepRunning, item) {
            running = false
            var target = item ? item : canvas
            target.grabToImage(function(result) {
                result.saveToFile(name(suffix))
                console.log('saved ' + name(suffix) + ' busy=' + backend.busy + ' sel=' + backend.selectionCount)
                if (then) { running = true; then() }
                else if (keepRunning) running = true
                else Qt.quit()
            })
        }
        function idle() { return !backend.busy && canvas.tileCount > 0 }
        onTriggered: {
            if (backend.screenshotDrag() !== "") { dragScript(); return }
            if (zoomed) { save("", null); return }
            quiet = idle() ? quiet + 1 : 0
            if (quiet < 3) return
            var z = backend.screenshotZoom()
            if (z !== 0) {
                zoomed = true
                canvas.zoomAt(z, canvas.width / 2, canvas.height / 2)
            } else {
                save("", null)
            }
        }
        // Path operations: on a fresh document draw an ellipse and a rectangle that overlap,
        // select both and run each operation, undoing after each, then check the failure codes.
        function boolScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            var ops = ["union", "subtract", "intersect", "exclude"]
            if (stage === 0) {
                backend.newDocument()
                backend.createShape(1, X(0.2), Y(0.25), X(0.6), Y(0.75), 0)     // ellipse (bottom)
                backend.createShape(0, X(0.4), Y(0.4), X(0.8), Y(0.9), 0)       // rectangle (top)
                backend.selectAll()
                console.log("boolcheck start: objects=" + backend.objectCount + " selected=" + backend.selectionCount)
                stage = 1
            } else if (stage === 1) {
                stage = 2
                save("operands", null, true)
            } else if (stage >= 2 && stage < 2 + 2 * ops.length) {
                var k = Math.floor((stage - 2) / 2), phase = (stage - 2) % 2
                if (phase === 0) {
                    var r = backend.booleanOp(k)
                    console.log("boolcheck " + ops[k] + ": status=" + r + " objects=" + backend.objectCount
                                + " selected=" + backend.selectionCount + " canUndo=" + backend.canUndo)
                    stage++
                } else {
                    stage++
                    save(ops[k], function() {
                        backend.undo()
                        backend.selectAll()
                        console.log("boolcheck undo " + ops[k] + ": objects=" + backend.objectCount + " selected=" + backend.selectionCount)
                    }, true)
                }
            } else if (stage === 2 + 2 * ops.length) {
                stage++
                save("undone", null, true)
            } else if (stage === 3 + 2 * ops.length) {
                stage++
                backend.clearSelection()
                console.log("boolcheck none selected: status=" + backend.booleanOp(0))
                // Subtracting a shape that covers the bottom one leaves nothing: refused, nothing changed.
                backend.createShape(0, X(0.1), Y(0.1), X(0.95), Y(0.95), 0)
                backend.selectAll()
                console.log("boolcheck covered: status=" + backend.booleanOp(1) + " objects=" + backend.objectCount)
                backend.undo(); backend.undo(); backend.undo()   // back to the empty document, so quitting asks nothing
                console.log("boolcheck cleaned up: objects=" + backend.objectCount + " modified=" + backend.modified)
            } else if (stage === 4 + 2 * ops.length) {
                stage++
                save("end", null)
            }
        }

        // Touch: inject real touch sequences through QtTest (loaded only here, so the app itself
        // needs no test module). Each gesture is played one frame per timer tick, like a real
        // finger; injecting it all at once would let Qt coalesce the moves into a single jump.
        property var touch: null
        property var gframes: null        // frames of [op, finger, x, y]
        property int gi: 0
        property var gseq: null
        // Play the next frame; true once the gesture (frames, then lift) is finished.
        function gplay() {
            if (gi === 0) gseq = touch.touchEvent(canvas)
            if (gi < gframes.length) {
                var fr = gframes[gi++]
                for (var k = 0; k < fr.length; k++) {
                    var e = fr[k]
                    if (e[0] === "press") gseq.press(e[1], canvas, e[2], e[3])
                    else gseq.move(e[1], canvas, e[2], e[3])
                }
                gseq.commit()
                return false
            }
            for (var f in gend) gseq.release(f, canvas, gend[f][0], gend[f][1])
            gseq.commit()
            gi = 0; gframes = null
            return true
        }
        property var gend: ({})
        // Frames for fingers 0 and 1 moving linearly between two configurations over n steps.
        function fingersFrames(a0, b0, a1, b1, n) {
            var out = [[["press", 0, a0[0], a0[1]], ["press", 1, b0[0], b0[1]]]]
            for (var s = 1; s <= n; s++) {
                var t = s / n
                out.push([["move", 0, a0[0] + (a1[0] - a0[0]) * t, a0[1] + (a1[1] - a0[1]) * t],
                          ["move", 1, b0[0] + (b1[0] - b0[0]) * t, b0[1] + (b1[1] - b0[1]) * t]])
            }
            gend = { "0": a1, "1": b1 }
            return out
        }
        property var gcheck: null         // state captured before a gesture, for its report
        function pinchScript() {
            var cx = canvas.width / 2, cy = canvas.height / 2
            function worldAt(x, y) { return [canvas.worldX(x), canvas.worldY(y)] }
            function offBy(w, x, y) {       // how far (px) world point w is from screen point (x, y)
                return Math.hypot((canvas.worldX(x) - w[0]) * canvas.scale, (canvas.worldY(y) - w[1]) * canvas.scale)
            }
            // While a gesture is playing, keep going every tick; otherwise wait for rendering.
            if (gframes !== null) { gplay(); return }
            if (!idle()) return
            if (stage === 0) {
                touch = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "touch")
                backend.newDocument()
                backend.createShape(0, canvas.worldX(cx - 200), canvas.worldY(cy - 100), canvas.worldX(cx - 40), canvas.worldY(cy + 60), 0)
                backend.createShape(1, canvas.worldX(cx + 40), canvas.worldY(cy - 100), canvas.worldX(cx + 200), canvas.worldY(cy + 60), 0)
                stage = 1
            } else if (stage === 1) {
                stage = 2
                save("start", null, true)
            } else if (stage === 2) {
                // Spread two fingers from 100 px to 400 px apart (4x), centred on the view.
                gcheck = { z: canvas.zoomIndex, w: worldAt(cx, cy) }
                gframes = fingersFrames([cx - 50, cy], [cx + 50, cy], [cx - 200, cy], [cx + 200, cy], 20)
                stage = 3
            } else if (stage === 3) {
                console.log("pinchcheck spread 4x: zoomIndex " + gcheck.z + " -> " + canvas.zoomIndex
                            + " (4 steps per octave, so +8), pinch.active=" + pinch.active)
                console.log("pinchcheck midpoint held: world point under it is off by "
                            + offBy(gcheck.w, cx, cy).toFixed(2) + " px")
                stage = 4
            } else if (stage === 4) {
                stage = 5
                save("zoomed", null, true)
            } else if (stage === 5) {
                // Squeeze from 300 px to 100 px apart (1/3) while both fingers drift right and down.
                gcheck = { z: canvas.zoomIndex, w: worldAt(cx, cy) }
                gframes = fingersFrames([cx - 150, cy], [cx + 150, cy], [cx + 50, cy + 80], [cx + 150, cy + 80], 20)
                stage = 6
            } else if (stage === 6) {
                console.log("pinchcheck squeeze 3x while drifting: zoomIndex " + gcheck.z + " -> " + canvas.zoomIndex
                            + " (expect -6)")
                console.log("pinchcheck drawing follows the fingers: world point first under the midpoint is now off by "
                            + offBy(gcheck.w, cx + 100, cy + 80).toFixed(2) + " px from the midpoint's new position")
                stage = 7
            } else if (stage === 7) {
                // Same spacing, both fingers move together: a pure pan.
                gcheck = { z: canvas.zoomIndex, w: worldAt(cx, cy) }
                gframes = fingersFrames([cx - 40, cy], [cx + 40, cy], [cx + 56, cy + 40], [cx + 136, cy + 40], 16)
                stage = 8
            } else if (stage === 8) {
                console.log("pinchcheck two-finger pan: zoomIndex " + gcheck.z + " -> " + canvas.zoomIndex
                            + " (expect unchanged); world point under the start midpoint is off by "
                            + offBy(gcheck.w, cx + 96, cy + 40).toFixed(2) + " px from where the midpoint went")
                root.fitAll()
                stage = 9
            } else if (stage === 9) {
                // Control: one finger alone drags a selected shape (touch is mouse for the tools).
                backend.selectAll()
                var hx = canvas.width * 0.3, hy = canvas.height * 0.5
                gcheck = { x: backend.selX }
                gend = { "0": [hx + 60, hy] }
                var fr = [[["press", 0, hx, hy]]]
                for (var c = 1; c <= 12; c++) fr.push([["move", 0, hx + 5 * c, hy]])
                gframes = fr
                stage = 10
            } else if (stage === 10) {
                console.log("pinchcheck one finger drags: selection moved by " + (backend.selX - gcheck.x).toFixed(1)
                            + " world units (60 px = " + (60 / canvas.scale).toFixed(1) + ")")
                backend.undo()
                stage = 11
            } else if (stage === 11) {
                // One finger starts dragging, then a second lands and they pinch: the drag is dropped.
                backend.selectAll()
                var gx = canvas.width * 0.3, gy = canvas.height * 0.5
                gcheck = { x: backend.selX, y: backend.selY, undo: backend.canUndo, z: canvas.zoomIndex }
                var f2 = [[["press", 0, gx, gy]]]
                for (var m = 1; m <= 6; m++) f2.push([["move", 0, gx + 6 * m, gy + 3 * m]])
                var p0 = [gx + 36, gy + 18], p1 = [cx + 120, cy]
                f2.push([["press", 1, p1[0], p1[1]]])
                for (var n = 1; n <= 12; n++)
                    f2.push([["move", 0, p0[0] - 6 * n, p0[1]], ["move", 1, p1[0] + 6 * n, p1[1]]])
                gend = { "0": [p0[0] - 72, p0[1]], "1": [p1[0] + 72, p1[1]] }
                gframes = f2
                stage = 12
            } else if (stage === 12) {
                console.log("pinchcheck interrupted drag: tool.mode=" + tool.mode + " dragging=" + tool.dragging
                            + ", zoomIndex " + gcheck.z + " -> " + canvas.zoomIndex)
                console.log("pinchcheck nothing was moved: selection box shifted by (" + (backend.selX - gcheck.x).toFixed(3)
                            + ", " + (backend.selY - gcheck.y).toFixed(3) + ") in world units while the view changed zoom; canUndo "
                            + gcheck.undo + " -> " + backend.canUndo)
                stage = 13
            } else if (stage === 13) {
                stage = 14
                while (backend.canUndo) backend.undo()      // back to the empty document, so quitting asks nothing
                save("end", null)
            }
        }

        // SVG import: write a small SVG with a feature that cannot be imported, import it, and check
        // placement, selection, the notes and undo.
        function importScript() {
            if (!idle()) return
            var cx = canvas.width / 2, cy = canvas.height / 2
            if (stage === 0) {
                backend.newDocument()
                stage = 1
            } else if (stage === 1) {
                var src = backend.screenshotPath().replace(/\.png$/, "") + "-src.svg"
                stage = 2
                save("before", function() {
                    var err = backend.importSvg(src)
                    console.log("importcheck import: error='" + err + "' selected=" + backend.selectionCount
                                + " notes='" + backend.importNotes.replace(/\n/g, " | ") + "'")
                    // The drawing's centre is the view centre (within a pixel or two).
                    var mx = backend.selX + backend.selW / 2, my = backend.selY + backend.selH / 2
                    console.log("importcheck centre offset from the view centre: ("
                                + ((mx - canvas.worldX(cx)) * canvas.scale).toFixed(1) + ", "
                                + ((my - canvas.worldY(cy)) * canvas.scale).toFixed(1) + ") px")
                    console.log("importcheck bad file: error='" + backend.importSvg("/nonexistent/x.svg") + "'")
                }, true)
            } else if (stage === 2) {
                stage = 3
                save("imported", function() {
                    backend.undo()
                    console.log("importcheck after one undo: objects=" + backend.objectCount + " canUndo=" + backend.canUndo)
                }, true)
            } else if (stage === 3) {
                stage = 4
                save("undone", null)
            }
        }

        // PDF import: export the sample drawing as a PDF, import that back (one page, then the
        // same page twice for the multi-page path), and check placement, selection and undo.
        function pdfImportScript() {
            if (!idle()) return
            var cx = canvas.width / 2, cy = canvas.height / 2
            var base = backend.screenshotPath().replace(/\.png$/, "")
            if (stage === 0) {
                backend.newDocument()
                stage = 1
            } else if (stage === 1) {
                stage = 2
                var err = backend.importSvg(base + "-src.svg")
                err += backend.exportPdf(base + ".pdf")
                while (backend.canUndo) backend.undo()
                console.log("pdfimportcheck prepared: error='" + err + "' objects=" + backend.objectCount)
                console.log("pdfimportcheck info: '" + backend.pdfPageInfo(base + ".pdf").replace(/\n/g, " | ") + "'")
                console.log("pdfimportcheck bad file: '" + backend.pdfPageInfo("/nonexistent/x.pdf") + "'")
                console.log("pdfimportcheck not a pdf: '" + backend.pdfPageInfo(base + "-src.svg") + "'")
            } else if (stage === 2) {
                stage = 3
                save("before", function() {
                    var err = backend.importPdf(base + ".pdf", "1")
                    console.log("pdfimportcheck import: error='" + err + "' selected=" + backend.selectionCount
                                + " objects=" + backend.objectCount + " notes='" + backend.importNotes.replace(/\n/g, " | ") + "'")
                    var mx = backend.selX + backend.selW / 2, my = backend.selY + backend.selH / 2
                    console.log("pdfimportcheck centre offset from the view centre: ("
                                + ((mx - canvas.worldX(cx)) * canvas.scale).toFixed(1) + ", "
                                + ((my - canvas.worldY(cy)) * canvas.scale).toFixed(1) + ") px")
                    console.log("pdfimportcheck bad page: '" + backend.importPdf(base + ".pdf", "5") + "'")
                    console.log("pdfimportcheck not a pdf: '" + backend.importPdf(base + "-src.svg", "1") + "'")
                }, true)
            } else if (stage === 3) {
                stage = 4
                save("imported", function() {
                    backend.undo()
                    console.log("pdfimportcheck after one undo: objects=" + backend.objectCount + " canUndo=" + backend.canUndo)
                    var err = backend.importPdf(base + ".pdf", "1,1")
                    console.log("pdfimportcheck two pages: error='" + err + "' selW=" + backend.selW.toFixed(1)
                                + " selH=" + backend.selH.toFixed(1))
                }, true)
            } else if (stage === 4) {
                stage = 5
                save("twopages", function() {
                    while (backend.canUndo) backend.undo()
                }, true)
            } else if (stage === 5) {
                stage = 6
                save("undone", null)
            }
        }

        // SVG export: draw a few shapes, export, and report the result. The file is checked
        // outside (see the README); exporting must not touch the modified state or file name.
        function svgScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            if (stage === 0) {
                backend.newDocument()
                backend.createShape(0, X(0.1), Y(0.2), X(0.4), Y(0.6), 0)
                backend.createShape(1, X(0.5), Y(0.3), X(0.9), Y(0.8), 0)
                stage = 1
            } else if (stage === 1) {
                var path = backend.screenshotPath().replace(/\.png$/, "") + ".svg"
                var modified = backend.modified, file = backend.filePath
                var err = backend.exportSvg(path)
                console.log("svgcheck export: error='" + err + "' path=" + path)
                console.log("svgcheck state: modified " + modified + " -> " + backend.modified
                            + ", file '" + file + "' -> '" + backend.filePath + "'")
                console.log("svgcheck bad path: error='" + backend.exportSvg("/nonexistent-dir/x.svg") + "'")
                backend.undo(); backend.undo()
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("end", null)
            }
        }

        // PNG export: two shapes, export all / selection / transparent / 2x, and a bad path.
        function pngScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            if (stage === 0) {
                backend.newDocument()
                backend.createShape(0, X(0.1), Y(0.2), X(0.4), Y(0.6), 0)
                backend.createShape(1, X(0.5), Y(0.3), X(0.9), Y(0.8), 0)
                stage = 1
            } else if (stage === 1) {
                var base = backend.screenshotPath().replace(/\.png$/, "")
                var modified = backend.modified, file = backend.filePath
                console.log("pngcheck size all 96: " + backend.pngSize(96, false)
                            + ", selection only: " + backend.pngSize(96, true)
                            + ", 2x: " + backend.pngSize(192, false)
                            + ", bad dpi: " + backend.pngSize(0, false))
                console.log("pngcheck all: '" + backend.exportPng(base + "-all.png", 96, false, false) + "'")
                console.log("pngcheck 2x: '" + backend.exportPng(base + "-2x.png", 192, false, false) + "'")
                console.log("pngcheck transparent: '" + backend.exportPng(base + "-clear.png", 96, true, false) + "'")
                console.log("pngcheck selection (is the last shape): '" + backend.exportPng(base + "-sel.png", 96, false, true) + "'")
                console.log("pngcheck bad path: '" + backend.exportPng("/nonexistent-dir/x.png", 96, false, false) + "'")
                console.log("pngcheck bad dpi: '" + backend.exportPng(base + "-bad.png", 9999, false, false) + "'")
                console.log("pngcheck state: modified " + modified + " -> " + backend.modified
                            + ", file '" + file + "' -> '" + backend.filePath + "'")
                backend.undo(); backend.undo()
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("end", null)
            }
        }

        // Clipboard: copy, paste (repeated, in place), cut, duplicate, SVG paste and bad input,
        // each checked and undone.
        function clipScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            function log(what) {
                console.log("clipcheck " + what + ": objects=" + backend.objectCount
                            + " selected=" + backend.selectionCount + " canUndo=" + backend.canUndo)
            }
            if (stage === 0) {
                backend.newDocument()
                backend.createShape(0, X(0.1), Y(0.2), X(0.3), Y(0.5), 0)
                backend.createShape(1, X(0.5), Y(0.3), X(0.8), Y(0.7), 0)
                stage = 1
            } else if (stage === 1) {
                log("two shapes drawn")
                backend.clearSelection()
                console.log("clipcheck copy with nothing selected: " + root.copySelection(false))
                backend.selectAll()
                console.log("clipcheck copy: " + root.copySelection(false))
                console.log("clipcheck formats: " + clipboard.formats().replace(/\n/g, ", "))
                console.log("clipcheck text/plain holds the svg: " + (clipboard.plainText().indexOf("<svg") >= 0))
                console.log("clipcheck zara data bytes: " + clipboard.text("application/x-zara-clip").length)
                root.pasteClipboard(false); log("pasted once (offset 10)")
                root.pasteClipboard(false); log("pasted twice (offset 20)")
                root.pasteClipboard(true); log("pasted in place")
                backend.undo(); backend.undo(); backend.undo(); log("after three undos")
                stage = 2
            } else if (stage === 2) {
                // Cut: the objects go, and the first paste lands where they were.
                backend.selectAll()
                console.log("clipcheck cut: " + root.copySelection(true)); log("after cut")
                root.pasteClipboard(false); log("pasted after cut (in place)")
                backend.undo(); backend.undo(); log("undone cut and paste")
                // Duplicate.
                backend.selectAll()
                console.log("clipcheck duplicate: " + backend.duplicate()); log("after duplicate")
                backend.undo(); log("after undo")
                stage = 3
            } else if (stage === 3) {
                // SVG text on the clipboard, then things that are not ours.
                clipboard.set("", '<svg xmlns="http://www.w3.org/2000/svg" width="60" height="40"><rect width="60" height="40" fill="#c33"/><circle cx="30" cy="20" r="10" fill="#fff"/></svg>', "")
                root.pasteClipboard(false); log("pasted SVG text")
                console.log("clipcheck notes after svg paste: '" + backend.importNotes + "'")
                backend.undo()
                console.log("clipcheck bad zara data: '" + backend.paste("nonsense", false) + "'")
                console.log("clipcheck bad svg text: '" + backend.pasteSvg("hello") + "'")
                log("after the refusals")
                stage = 4
            } else if (stage === 4) {
                backend.undo(); backend.undo()   // back to the empty document, so the app can exit
                stage = 5
                save("end", null)
            }
        }

        // Two-process clipboard check on a real display: this instance copies two shapes and
        // keeps the clipboard for a while; `clippaste` (another instance) reads it.
        property real holdUntil: 0
        function clipCopyScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            if (stage === 0) {
                backend.newDocument()
                backend.createShape(0, X(0.1), Y(0.2), X(0.3), Y(0.5), 0)
                backend.createShape(1, X(0.5), Y(0.3), X(0.8), Y(0.7), 0)
                stage = 1
            } else if (stage === 1) {
                backend.selectAll()
                console.log("clipcopy copied: " + root.copySelection(false))
                console.log("clipcopy formats: " + clipboard.formats().replace(/\n/g, ", "))
                holdUntil = Date.now() + 14000
                stage = 2
            } else if (stage === 2) {
                if (Date.now() < holdUntil) return
                backend.undo(); backend.undo()
                stage = 3
                save("end", null)
            }
        }
        function clipPasteScript() {
            if (!idle()) return
            if (stage === 0) {
                backend.newDocument()
                stage = 1
            } else if (stage === 1) {
                console.log("clippaste formats seen: " + clipboard.formats().replace(/\n/g, ", "))
                console.log("clippaste hasImage: " + clipboard.hasImage())
                var svg = clipboard.text("image/svg+xml")
                console.log("clippaste svg: " + svg.length + " bytes, starts '" + svg.substring(0, 5) + "', has a circle/path: " + (svg.indexOf("<ellipse") >= 0 || svg.indexOf("<path") >= 0))
                console.log("clippaste svg text again via plain text: " + (clipboard.plainText() === svg))
                root.pasteClipboard(false)
                console.log("clippaste pasted Zara objects: objects=" + backend.objectCount + " selected=" + backend.selectionCount)
                backend.undo()
                console.log("clippaste svg import: '" + backend.pasteSvg(svg) + "' objects=" + backend.objectCount)
                backend.undo()
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("end", null)
            }
        }

        // PDF export: a styled shape and an empty document, a bad path, state untouched.
        function pdfScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            if (stage === 0) {
                backend.newDocument()
                console.log("pdfcheck empty document: '" + backend.exportPdf(backend.screenshotPath().replace(/\.png$/, "") + "-empty.pdf") + "'")
                backend.createShape(0, X(0.1), Y(0.2), X(0.4), Y(0.6), 0)
                backend.createShape(1, X(0.5), Y(0.3), X(0.9), Y(0.8), 0)
                stage = 1
            } else if (stage === 1) {
                var base = backend.screenshotPath().replace(/\.png$/, "")
                var modified = backend.modified, file = backend.filePath
                console.log("pdfcheck export: '" + backend.exportPdf(base + ".pdf") + "'")
                console.log("pdfcheck bad path: '" + backend.exportPdf("/nonexistent-dir/x.pdf") + "'")
                console.log("pdfcheck state: modified " + modified + " -> " + backend.modified
                            + ", file '" + file + "' -> '" + backend.filePath + "'")
                backend.undo(); backend.undo()
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("end", null)
            }
        }

        // Path commands: convert shapes to paths, join, reverse and break, each undone.
        function pathsScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            var tol = 7 / canvas.scale
            function log(what) {
                console.log("pathscheck " + what + ": objects=" + backend.objectCount + " selected=" + backend.selectionCount)
            }
            if (stage === 0) {
                backend.newDocument()
                backend.createShape(0, X(0.15), Y(0.2), X(0.45), Y(0.5), 0)     // rectangle
                backend.createShape(1, X(0.55), Y(0.2), X(0.85), Y(0.5), 0)     // ellipse
                backend.selectAll()
                log("start")
                stage = 1
            } else if (stage === 1) {
                stage = 2
                save("shapes", null, true)
            } else if (stage === 2) {
                console.log("pathscheck reverse of shapes: status=" + backend.reversePaths() + " (1 = nothing to reverse)")
                console.log("pathscheck to-path: status=" + backend.objectsToPaths())
                stage = 3
            } else if (stage === 3) {
                stage = 4
                save("topath", function() {                       // the same picture as before the conversion
                    console.log("pathscheck join of closed shapes: status=" + backend.joinPaths() + " (1 = not open paths)")
                    backend.undo()
                }, true)
            } else if (stage === 4) {
                stage = 5
                save("undone", function() {
                    // Open paths: pen two polylines that nearly meet, then join them.
                    backend.clearSelection()
                    root.activeTool = 5
                    backend.penPress(X(0.15), Y(0.8), tol); backend.penRelease()
                    backend.penPress(X(0.3), Y(0.65), tol); backend.penRelease()
                    backend.penPress(X(0.45), Y(0.8), tol); backend.penRelease()
                    backend.penFinish()
                    backend.penPress(X(0.55), Y(0.8), tol); backend.penRelease()
                    backend.penPress(X(0.7), Y(0.65), tol); backend.penRelease()
                    backend.penPress(X(0.85), Y(0.8), tol); backend.penRelease()
                    backend.penFinish()
                    root.activeTool = -1
                    backend.marquee(X(0.1), Y(0.55), X(0.9), Y(0.9), false, false)   // just the two open paths
                    log("two open paths")
                }, true)
            } else if (stage === 5) {
                stage = 6
                save("open", function() {
                    console.log("pathscheck join: status=" + backend.joinPaths())
                    log("joined")
                }, true)
            } else if (stage === 6) {
                stage = 7
                save("joined", function() {
                    console.log("pathscheck reverse: status=" + backend.reversePaths())
                    backend.undo()                                  // reverse, then undo
                    // Break the joined path at its middle anchor (index 3 of 6) with the node tool.
                    root.activeTool = 6
                    backend.nodePress(X(0.5), Y(0.8), tol, 0)       // pick the path by its closing gap line
                    backend.nodeRelease()
                    var d = JSON.parse(backend.nodesJson), a = d.subs[0].a[2]
                    var r = backend.nodePress(a[0], a[1], tol, 0)  // third anchor (interior)
                    backend.nodeRelease()
                    console.log("pathscheck node picked: press=" + r + " anchors=" + d.subs[0].a.length + " selected=" + backend.nodeSelected)
                    console.log("pathscheck break: status=" + backend.breakAtNode())
                    log("broken")
                }, true)
            } else if (stage === 7) {
                stage = 8
                save("broken", function() {
                    backend.undo()                                  // the break
                    backend.undo()                                  // the join
                    backend.undo()                                  // the two paths
                    backend.undo()                                  // the conversion
                    backend.undo(); backend.undo()                  // both shapes
                    log("all undone")
                }, true)
            } else if (stage === 8) {
                stage = 9
                save("end", null)
            }
        }

        // Node editing: draw a closed four-corner path with the pen, then with the node tool
        // drag a corner, split a segment (Alt), smooth the new anchor, drag one of its handles
        // and delete a corner; finally undo everything and check the frame is as it started.
        function nodeScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            function data() { return JSON.parse(backend.nodesJson) }
            function a(i) { return data().subs[0].a[i] }
            function count() { return data().subs[0].a.length }
            var tol = 7 / canvas.scale
            if (stage === 0) {
                stage = 1
                save("before", null, true)
            } else if (stage === 1) {
                root.activeTool = 5
                backend.penPress(X(0.25), Y(0.7), tol); backend.penRelease()
                backend.penPress(X(0.25), Y(0.3), tol); backend.penRelease()
                backend.penPress(X(0.75), Y(0.3), tol); backend.penRelease()
                backend.penPress(X(0.75), Y(0.7), tol); backend.penRelease()
                backend.penPress(X(0.25), Y(0.7), tol)          // close on the first anchor
                root.activeTool = 6                             // the new path is selected
                var r = backend.nodePress(X(0.5), Y(0.5), tol, 0) // click inside: pick it for editing
                backend.nodeRelease()
                console.log("nodecheck picked: result=" + r + " nodes=" + count())
                stage = 2
            } else if (stage === 2) {
                // Drag corner 1 (top left) up and left.
                var p = a(1)
                var r1 = backend.nodePress(p[0], p[1], tol, 0)
                backend.nodeDrag(p[0] - 40 / canvas.scale, p[1] - 30 / canvas.scale, 0)
                backend.nodeDrag(p[0] - 90 / canvas.scale, p[1] - 60 / canvas.scale, 0)
                backend.nodeRelease()
                var q1 = a(1)
                console.log("nodecheck moved: grabbed=" + r1 + " dx=" + ((q1[0] - p[0]) * canvas.scale).toFixed(1)
                            + "px dy=" + ((q1[1] - p[1]) * canvas.scale).toFixed(1) + "px")
                // Alt+click the top edge (between corners 1 and 2) to split it.
                var m = [(a(1)[0] + a(2)[0]) / 2, (a(1)[1] + a(2)[1]) / 2]
                var r2 = backend.nodePress(m[0], m[1], tol, 2)
                backend.nodeRelease()
                console.log("nodecheck split: result=" + r2 + " nodes=" + count() + " selSmooth=" + backend.nodeSmooth)
                stage = 3
            } else if (stage === 3) {
                // The split node starts smooth, with handles. Toggle: it becomes a corner without handles;
                // toggle again: smooth with handles once more.
                var born = a(2)
                console.log("nodecheck new anchor starts smooth (expect true, handles): smooth=" + backend.nodeSmooth + " hasHandles="
                            + (Math.abs(born[4] - born[0]) > 1e-6))
                backend.nodeToggleSmooth()
                var corner = a(2)
                console.log("nodecheck toggled to corner (expect false, no handles): smooth=" + backend.nodeSmooth + " hasHandles="
                            + (Math.abs(corner[4] - corner[0]) > 1e-6))
                backend.nodeToggleSmooth()
                var s = a(2)
                console.log("nodecheck toggled back to smooth (expect true, handles): smooth=" + backend.nodeSmooth + " hasHandles="
                            + (Math.abs(s[4] - s[0]) > 1e-6))
                // Drag its outgoing handle down: the incoming one must stay in line (mirrored direction).
                var r3 = backend.nodePress(s[4], s[5], tol, 0)
                backend.nodeDrag(s[4], s[5] + 80 / canvas.scale, 0)
                backend.nodeRelease()
                var t = a(2)
                var cross = (t[2] - t[0]) * (t[5] - t[1]) - (t[3] - t[1]) * (t[4] - t[0])
                console.log("nodecheck handle (expect grabbed=2, collinear, smooth): grabbed=" + r3 + " collinear=" + (Math.abs(cross) < 1e-6 * Math.hypot(t[4] - t[0], t[5] - t[1]) * Math.hypot(t[2] - t[0], t[3] - t[1]) + 1e-6)
                            + " smooth=" + backend.nodeSmooth)
                stage = 4
            } else if (stage === 4) {
                stage = 5
                save("edited", function() {
                    // Delete corner 0 (bottom left).
                    var z = a(0)
                    backend.nodePress(z[0], z[1], tol, 0); backend.nodeRelease()
                    backend.nodeDelete()
                    console.log("nodecheck deleted: nodes=" + count() + " selected=" + backend.nodeSelected)
                })
            } else if (stage === 5) {
                stage = 6
                save("deleted", function() {
                    for (var i = 0; i < 7; i++) backend.undo()      // commit, move, split, corner, smooth again, handle, delete
                    console.log("nodecheck after 7 undos: objects=" + backend.objectCount + " modified=" + backend.modified)
                })
            } else if (stage === 6) {
                stage = 7
                save("undone", null)
            }
        }

        // Pen: click a corner, click-drag a smooth anchor, click a third, hover, then close on
        // the first anchor. Checks the preview, the committed shape, and that undo removes it.
        function penScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            var tol = 7 / canvas.scale
            if (stage === 0) {
                stage = 1
                save("before", null, true)
            } else if (stage === 1) {
                root.activeTool = 5
                backend.penPress(X(0.25), Y(0.7), tol); backend.penRelease()
                backend.penPress(X(0.5), Y(0.25), tol); backend.penDrag(X(0.62), Y(0.25)); backend.penRelease()
                backend.penPress(X(0.75), Y(0.7), tol); backend.penRelease()
                backend.penHover(X(0.254), Y(0.703), tol)
                console.log("pencheck drawing: closable=" + backend.penClosable + " anchors=" + backend.penAnchors)
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("drawing", function() {
                    var n = backend.objectCount
                    var finished = backend.penPress(X(0.25), Y(0.7), tol)
                    console.log("pencheck closed: finished=" + finished + " objects " + n + " -> " + backend.objectCount
                                + " selected=" + backend.selectionCount + " penSvg='" + backend.penSvg + "'")
                })
            } else if (stage === 3) {
                stage = 4
                save("after", function() {
                    backend.undo()
                    console.log("pencheck undone: objects=" + backend.objectCount + " modified=" + backend.modified)
                })
            } else if (stage === 4) {
                stage = 5
                save("undone", null)
            }
        }

        // Rounded rectangles drawn with real mouse events, then, with the rectangle tool still active,
        // Convert to Path on a rectangle drawn with the mouse, then after a radius change, a corner
        // resize and a radius-handle drag: each must convert (status 0), never "nothing to convert".
        function topathScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function log(what, r) {
                console.log("topathcheck " + what + ": result=" + r + " objects=" + backend.objectCount + " selected=" + backend.selectionCount
                            + " rect=" + backend.rectSelected)
            }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            function convertAndUndo(what) { var r = backend.objectsToPaths(); log(what, r); backend.undo() }
            var steps = [
                function() { tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                             backend.newDocument(); root.activeTool = 0
                             drag(tl * 0.25, th * 0.3, tl * 0.55, th * 0.6)
                             convertAndUndo("plain rectangle, rectangle tool still active") },
                function() { root.activeTool = -1; convertAndUndo("same, select tool") },
                function() { backend.applyCornerRadius(30); convertAndUndo("after a radius change (panel)") },
                function() {
                    var hx = (backend.selX + backend.selW) * canvas.scale - canvas.panX / canvas.dpr
                    var hy = (backend.selY + backend.selH) * canvas.scale - canvas.panY / canvas.dpr
                    tc.mousePress(tool, hx, hy, Qt.LeftButton, Qt.NoModifier)
                    for (var q = 1; q <= 10; q++) tc.mouseMove(tool, hx + 5 * q, hy + 3 * q, 0, Qt.LeftButton)
                    tc.mouseRelease(tool, hx + 50, hy + 30, Qt.LeftButton, Qt.NoModifier)
                    convertAndUndo("after a corner resize") },
                function() {
                    var rp = backend.radiusHandle(canvas.scale)
                    if (rp !== "") {
                        var p = JSON.parse(rp)
                        var rx = p[0] * canvas.scale - canvas.panX / canvas.dpr, ry = p[1] * canvas.scale - canvas.panY / canvas.dpr
                        tc.mousePress(tool, rx, ry, Qt.LeftButton, Qt.NoModifier)
                        for (var q = 1; q <= 6; q++) tc.mouseMove(tool, rx + 4 * q, ry, 0, Qt.LeftButton)
                        tc.mouseRelease(tool, rx + 24, ry, Qt.LeftButton, Qt.NoModifier)
                    }
                    convertAndUndo("after a radius-handle drag") },
                function() { root.activeTool = 0
                             drag(tl * 0.1, th * 0.1, tl * 0.2, th * 0.2)
                             root.pathCmd("toPath")
                             console.log("topathcheck first press through the panel/menu command: status='" + root.pathOpStatus + "' selected=" + backend.selectionCount)
                             root.pathCmd("toPath")
                             console.log("topathcheck second press (already a path): status='" + root.pathOpStatus + "'") },
            ]
            if (stage % 2 === 0) {
                var i = stage / 2
                if (i >= steps.length) { root.closeConfirmed = true; Qt.quit(); return }
                steps[i]()
                stage++
            } else {
                stage++
            }
        }
        // Node tool after Convert to Path, and adding nodes by double-click, with real mouse events:
        // a rectangle is drawn and converted (the Node tool must come up on it with its 4 nodes showing),
        // double-clicking the top edge adds a node and selects it, Break at Node cuts there, undo steps
        // back, and the right-click context says "line" on the line and "anchor" on an anchor.
        function nodeaddScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function nodes() { var j = backend.nodesJson; return j === "" ? 0 : JSON.parse(j).subs[0].a.length }
            function subs() { var j = backend.nodesJson; return j === "" ? 0 : JSON.parse(j).subs.length }
            function log(what) {
                console.log("nodeaddcheck " + what + ": tool=" + root.activeTool + " nodes=" + nodes() + " subpaths=" + subs()
                            + " nodeSelected=" + backend.nodeSelected + " smooth=" + backend.nodeSmooth + " objects=" + backend.objectCount)
            }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            // Screen position of a world point.
            function sx(wx) { return wx * canvas.scale - canvas.panX / canvas.dpr }
            function sy(wy) { return wy * canvas.scale - canvas.panY / canvas.dpr }
            var steps = [
                function() { tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                             backend.newDocument(); root.activeTool = 0
                             drag(tl * 0.25, th * 0.3, tl * 0.6, th * 0.65)
                             log("rectangle drawn (rectangle tool)") },
                function() { root.pathCmd("toPath"); log("after To path (expect tool=6, 4 nodes showing, none selected)") },
                function() {
                    // The middle of the top edge, in screen pixels, from the path's own nodes.
                    var d = JSON.parse(backend.nodesJson).subs[0].a
                    var xs = d.map(function(q) { return q[0] }), ys = d.map(function(q) { return q[1] })
                    var x0 = Math.min.apply(null, xs), x1 = Math.max.apply(null, xs), y0 = Math.min.apply(null, ys)
                    tc.mouseDoubleClickSequence(tool, sx((x0 + x1) / 2), sy(y0), Qt.LeftButton, Qt.NoModifier)
                    log("double-click on the top edge (expect 5 nodes, the new one selected and smooth)") },
                function() { log("break at the selected node: status " + backend.breakAtNode() + " (expect subpaths=1, open, 6 anchors: the cut node at both ends)") },
                function() { backend.undo(); log("undo the break (expect 5 nodes, closed)") },
                function() { backend.undo(); log("undo the added node (expect 4 nodes)") },
                function() {
                    var d = JSON.parse(backend.nodesJson).subs[0].a
                    var xs = d.map(function(q) { return q[0] }), ys = d.map(function(q) { return q[1] })
                    var mx = (Math.min.apply(null, xs) + Math.max.apply(null, xs)) / 2, ty = Math.min.apply(null, ys)
                    var onLine = backend.nodeContext(mx, ty, 7 / canvas.scale)
                    var onAnchor = backend.nodeContext(d[0][0], d[0][1], 7 / canvas.scale)
                    var off = backend.nodeContext(mx, ty + 80, 7 / canvas.scale)
                    console.log("nodeaddcheck context (expect line=2 anchor=1 empty=0): line=" + onLine + " anchor=" + onAnchor + " empty=" + off)
                    var r = backend.nodeBreakAt(mx, ty, 7 / canvas.scale)
                    log("add node and break here: status " + r + " (expect 0; the cut leaves the node at both ends: 6 anchors, open)") },
                function() { backend.undo(); backend.undo(); log("two undos (expect 4 nodes closed again)") },
                function() { backend.nodeExit(); root.activeTool = 0
                             drag(tl * 0.7, th * 0.1, tl * 0.9, th * 0.25)    // a second rectangle
                             root.pathCmd("toPath") },                         // converted: the Node tool is up on it
                function() {
                    var d = JSON.parse(backend.nodesJson).subs[0].a
                    var xs = d.map(function(q) { return q[0] }), ys = d.map(function(q) { return q[1] })
                    var lo = Math.min.apply(null, xs), hi = Math.max.apply(null, xs)
                    stash = [lo + 0.3 * (hi - lo), Math.min.apply(null, ys)]   // on the line, clear of the handles
                    root.activeTool = -1
                    log("back on the select tool (expect tool=-1, no nodes showing)") },
                function() {
                    // Double-click the path's top edge with the select tool: it switches to the Node tool.
                    tc.mouseDoubleClickSequence(tool, sx(stash[0]), sy(stash[1]), Qt.LeftButton, Qt.NoModifier)
                    log("select tool, double-click a path (expect tool=6 with its 4 nodes showing)") },
            ]
            if (stage % 2 === 0) {
                var i = stage / 2
                if (i >= steps.length) { root.closeConfirmed = true; Qt.quit(); return }
                steps[i]()
                stage++
            } else {
                stage++
                if (stage / 2 - 1 === 2 || stage / 2 - 1 === 3) save("n" + (stage / 2 - 1), null, true)
            }
        }
        // Grouping with real key presses and mouse. Three overlapping rectangles; select all and press
        // Ctrl+G (one group, selected), Ctrl+G again (refused: it already is one group), Ctrl+Shift+G
        // (three objects again), Ctrl+G (a group again). With the group in place, a click on one member
        // must select the whole group (same size as all three together) and a drag moves all of it.
        function groupScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function log(what) {
                console.log("groupcheck " + what + ": objects=" + backend.objectCount + " selected=" + backend.selectionCount
                            + " selW=" + backend.selW.toFixed(1) + " selX=" + backend.selX.toFixed(1)
                            + " status='" + root.pathOpStatus.substring(0, 40) + "' modified=" + backend.modified)
            }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            function key(k, mods) { tc.keyClick(k, mods) }
            var C = Qt.ControlModifier, CS = Qt.ControlModifier | Qt.ShiftModifier
            var steps = [
                function() { tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                             backend.newDocument(); root.activeTool = 0 },
                function() { drag(tl * 0.20, th * 0.20, tl * 0.40, th * 0.40); backend.setFill("#e53935", true) },
                function() { drag(tl * 0.35, th * 0.30, tl * 0.55, th * 0.50); backend.setFill("#43a047", true) },
                function() { drag(tl * 0.50, th * 0.40, tl * 0.70, th * 0.60); backend.setFill("#1e88e5", true)
                             root.activeTool = -1; backend.selectAll(); log("three rectangles, all selected") },
                function() { key(Qt.Key_G, C);  log("Ctrl+G (expect 1 selected: the group, spanning all three)") },
                function() { key(Qt.Key_G, C);  log("Ctrl+G again (expect refused: still 1, message says it is one group's contents)") },
                function() { key(Qt.Key_G, CS); log("Ctrl+Shift+G (expect 3 selected, the same total width as before, no message)") },
                function() { key(Qt.Key_G, CS); log("Ctrl+Shift+G with nothing to ungroup (expect 3, message)") },
                function() { key(Qt.Key_G, C);  log("Ctrl+G (expect a group again: 1 selected)") },
                function() { backend.clearSelection()
                             tc.mouseClick(tool, tl * 0.25, th * 0.25, Qt.LeftButton, Qt.NoModifier)
                             log("click on the first rectangle only (expect the whole group: 1 selected, full width)") },
                function() { var x0 = backend.selX
                             drag(tl * 0.25, th * 0.25, tl * 0.25 + 60, th * 0.25 + 40)
                             console.log("groupcheck dragged the group 60 px right: selX moved " + ((backend.selX - x0) * canvas.scale).toFixed(1)
                                         + " px (expect 60.0), selected=" + backend.selectionCount) },
                function() { backend.undo(); backend.undo(); backend.undo(); log("undo drag, group, ungroup... (3 undos)") },
            ]
            if (stage % 2 === 0) {
                var i = stage / 2
                if (i >= steps.length) { root.closeConfirmed = true; Qt.quit(); return }
                steps[i]()
                stage++
            } else {
                stage++
            }
        }
        // The drawing stays where it is on screen when the canvas moves (the options bar changing height as
        // the tool changes, Tab hiding and showing everything), and the status pill: zoom readout, Fit,
        // and the two snap toggles, clicked for real, without drawing anything underneath.
        function steadyScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function find(item, name) {
                if (item.objectName === name) return item
                for (var i = 0; i < item.children.length; ++i) { var r = find(item.children[i], name); if (r) return r }
                return null
            }
            // Where the selection's top-left corner is in the window, in pixels.
            function wx() { return canvas.x + backend.selX * canvas.scale - canvas.panX / canvas.dpr }
            function wy() { return canvas.y + backend.selY * canvas.scale - canvas.panY / canvas.dpr }
            function log(what) {
                console.log("steadycheck " + what + ": corner=(" + wx().toFixed(2) + "," + wy().toFixed(2) + ") barH=" + Math.round(optbar.height)
                            + " canvasY=" + Math.round(canvas.y) + " hidden=" + root.chromeHidden + " zoom=" + canvas.scale.toFixed(3) + " objects=" + backend.objectCount)
            }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            function chip(name) { var c = find(pill, name); tc.mouseClick(c, c.width / 2, c.height / 2, Qt.LeftButton, Qt.NoModifier) }
            var steps = [
                function() { tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                             backend.newDocument(); root.activeTool = 0; log("start, rectangle tool") },
                function() { drag(tl * 0.3, th * 0.3, tl * 0.6, th * 0.6); root.activeTool = -1 },
                function() { log("rectangle drawn and selected (the reference position)") },
                function() { root.activeTool = 7 },
                function() { log("text tool: the bar grows for the text options (expect the same corner)") },
                function() { root.activeTool = -1 },
                function() { log("back to select, the bar shrinks (expect the same corner)") },
                function() { tc.keyClick(Qt.Key_Tab) },
                function() { },
                function() { log("Tab hid everything, the canvas moved to the top (expect the same corner)") },
                function() { tc.keyClick(Qt.Key_Tab) },
                function() { },
                function() { log("Tab showed everything (expect the same corner)") },
                function() { var g = find(pill, "gridChip"), s = find(pill, "snapChip")
                             console.log("steadycheck pill: zoom readout='" + find(pill, "zoomReadout").text + "' (expect " + Math.round(canvas.scale * 100) + "%) grid=" + actGrid.checked + " snap=" + actObjSnap.checked
                                         + " chips lit " + g.active + "/" + s.active) },
                function() { var f = find(pill, "fitChip")
                             console.log("steadycheck before any Fit: fit lit=" + f.active + " (expect false)") },
                function() { chip("fitChip") },
                function() { var f = find(pill, "fitChip")
                             console.log("steadycheck after Fit: fit lit=" + f.active + " zoom=" + canvas.scale.toFixed(3) + " (expect lit)") },
                function() { tc.mouseMove(canvas, tl * 0.5, th * 0.5); canvas.zoomAt(1, canvas.width / 2, canvas.height / 2) },
                function() { console.log("steadycheck after one zoom step: fit lit=" + find(pill, "fitChip").active + " (expect not lit)") },
                function() { var z = find(pill, "zoomReadout"); tc.mouseClick(z, z.width / 2, z.height / 2, Qt.LeftButton, Qt.NoModifier) },
                function() { var m = pill.zoomMenuPopup; var out = []
                             for (var i = 0; i < m.count; i++) out.push(m.itemAt(i).text + (m.itemAt(i).checked ? "*" : ""))
                             console.log("steadycheck zoom menu opened=" + m.opened + " items: " + out.join(" ") + " (the current step is starred)")
                             m.contentItem.grabToImage(function(r) { r.saveToFile("target/menu-zoom.png") })
                             m.parent.grabToImage(function(r) { r.saveToFile("target/menu-zoom-btn.png") }) },

                function() { var m = pill.zoomMenuPopup, it = null
                             for (var i = 0; i < m.count; i++) if (m.itemAt(i).objectName === "zoomPreset-4") it = m.itemAt(i)
                             tc.mouseClick(it, it.width / 2, it.height / 2, Qt.LeftButton, Qt.NoModifier) },
                function() { console.log("steadycheck chose 50%: zoomIndex=" + canvas.zoomIndex + " (expect -4) readout='" + find(pill, "zoomReadout").text + "' menu closed=" + !pill.zoomMenuPopup.opened + " fit lit=" + find(pill, "fitChip").active) },
                function() { chip("fitChip") },
                function() { console.log("steadycheck Fit again: fit lit=" + find(pill, "fitChip").active + " zoom=" + canvas.scale.toFixed(3)) },
                function() { var c = find(optbar, "fillChip")
                             console.log("steadycheck fill chip: text='" + c.text + "' lit=" + c.active + " styleFillOn=" + backend.styleFillOn + " (expect lit, on)")
                             tc.mouseClick(c, c.width / 2, c.height / 2, Qt.LeftButton, Qt.NoModifier) },
                function() { var c = find(optbar, "fillChip")
                             console.log("steadycheck clicked Fill: lit=" + c.active + " styleFillOn=" + backend.styleFillOn + " (expect off, off)")
                             tc.mouseClick(c, c.width / 2, c.height / 2, Qt.LeftButton, Qt.NoModifier) },
                function() { var c = find(optbar, "fillChip"), k = find(optbar, "strokeChip")
                             console.log("steadycheck clicked Fill again: lit=" + c.active + " styleFillOn=" + backend.styleFillOn + " (expect on, on); stroke chip lit=" + k.active + " styleStrokeOn=" + backend.styleStrokeOn)
                             tc.mouseClick(k, k.width / 2, k.height / 2, Qt.LeftButton, Qt.NoModifier) },
                function() { var k = find(optbar, "strokeChip")
                             console.log("steadycheck clicked Stroke: lit=" + k.active + " styleStrokeOn=" + backend.styleStrokeOn + " (expect it flipped)")
                             tc.keyClick(Qt.Key_Z, Qt.ControlModifier) },
                function() { var k = find(optbar, "strokeChip")
                             console.log("steadycheck Ctrl+Z: stroke lit=" + k.active + " styleStrokeOn=" + backend.styleStrokeOn + " (expect back to the first state)") },
                function() { mainMenu.menuAt(2).popup(60, 0) },
                function() { var vm = mainMenu.menuAt(2)
                             console.log("steadycheck object menu opened=" + vm.opened + " title=" + vm.title)
                             vm.contentItem.grabToImage(function(r) { r.saveToFile("target/menu-object.png") }) },
                function() { mainMenu.menuAt(2).close() },
                function() { chip("gridChip"); chip("snapChip") },
                function() { var g = find(pill, "gridChip"), s = find(pill, "snapChip")
                             console.log("steadycheck clicked Grid and Snap: grid=" + actGrid.checked + " snap=" + actObjSnap.checked + " chips lit " + g.active + "/" + s.active + " objects=" + backend.objectCount + " (Snap starts on, so expect grid on and snap off, 1 object)") },
                function() { chip("gridChip") },
                function() { console.log("steadycheck clicked Grid again: grid=" + actGrid.checked + " (expect off)") },
                function() { tc.mouseClick(pill, 3, 3, Qt.LeftButton, Qt.NoModifier); chip("fitChip") },
                function() { console.log("steadycheck clicked the pill's own edge, then Fit: objects=" + backend.objectCount + " zoom=" + canvas.scale.toFixed(3) + " readout='" + find(pill, "zoomReadout").text + "' (expect 1 object; the rectangle fits the view)") },
            ]
            if (stage % 2 === 0) {
                var i = stage / 2
                if (i >= steps.length) { root.closeConfirmed = true; Qt.quit(); return }
                steps[i]()
                stage++
            } else {
                var n = (stage - 1) / 2
                stage++
                if (n === steps.length - 1) root.closeConfirmed = true
                save("y" + n, null, n < steps.length - 1)
            }
        }
        // The tool options in the bar, with real clicks and typing: the rectangle's corner radius (one undo
        // step), text font/size/bold/align/line height while a text is being typed (the typing carries on
        // afterwards), the node buttons (enabled only with a node selected), and each tool's options
        // showing only for that tool.
        function toolOptsScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function find(item, name) {
                if (item.objectName === name) return item
                for (var i = 0; i < item.children.length; ++i) { var r = find(item.children[i], name); if (r) return r }
                return null
            }
            function vis(name) { var it = find(optbar, name); return it && it.visible ? "shown" : "hidden" }
            function ts() { return backend.textStyle === "" ? {} : JSON.parse(backend.textStyle) }
            function nodes() { var j = backend.nodesJson; return j === "" ? "-" : JSON.parse(j).subs.map(function(q) { return q.a.length }).join("+") }
            function log(what) {
                console.log("toolcheck " + what + ": tool=" + root.activeTool + " radiusBox=" + vis("radiusBox") + " text=" + vis("textGroup")
                            + " node=" + vis("nodeGroup") + " objects=" + backend.objectCount + " sel=" + backend.selectionCount)
            }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            function typeInto(name, text) {
                var box = find(optbar, name)
                tc.mouseClick(box.field, 10, 10, Qt.LeftButton, Qt.NoModifier)
                tc.keyClick(Qt.Key_A, Qt.ControlModifier)
                for (var c = 0; c < text.length; c++) tc.keyClick(text.charAt(c))
                tc.keyClick(Qt.Key_Return)
            }
            function press(name) { var b = find(optbar, name); tc.mouseClick(b, b.width / 2, b.height / 2, Qt.LeftButton, Qt.NoModifier) }
            function sx(wx) { return wx * canvas.scale - canvas.panX / canvas.dpr }
            function sy(wy) { return wy * canvas.scale - canvas.panY / canvas.dpr }
            var C = Qt.ControlModifier, CS = Qt.ControlModifier | Qt.ShiftModifier
            var steps = [
                function() { tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                             backend.newDocument(); root.activeTool = 0; log("rectangle tool (expect only the radius box)") },
                function() { drag(tl * 0.2, th * 0.15, tl * 0.6, th * 0.5); log("rectangle drawn") },
                function() { typeInto("radiusBox", "25") },
                function() { console.log("toolcheck radius typed 25 + Enter: cornerRadius=" + backend.cornerRadius + " rectSelected=" + backend.rectSelected + " canvasFocus=" + (root.activeFocusItem === tool)) },
                function() { tc.keyClick(Qt.Key_Z, C) },
                function() { console.log("toolcheck Ctrl+Z (expect radius back to 0, rectangle kept, one step): cornerRadius=" + backend.cornerRadius + " objects=" + backend.objectCount) },
                function() { tc.keyClick(Qt.Key_Z, CS) },
                function() { console.log("toolcheck Ctrl+Shift+Z (expect 25): cornerRadius=" + backend.cornerRadius) },
                function() { backend.clearSelection(); root.activeTool = 7; log("text tool, nothing selected (expect only the text options)") },
                function() { tc.mouseClick(tool, tl * 0.25, th * 0.75, Qt.LeftButton, Qt.NoModifier); tc.keyClick("H"); tc.keyClick("i") },
                function() { log("typed Hi on the canvas: editing=" + backend.textEditing + " fontsListed=" + (find(optbar, "fontFamily").count)) },
                function() { typeInto("textSize", "40") },
                function() { console.log("toolcheck size 40 + Enter: style.size=" + ts().size + " editing=" + backend.textEditing + " canvasFocus=" + (root.activeFocusItem === tool)) },
                function() { tc.keyClick("!") },
                function() { backend.textKey(14, "", 0); console.log("toolcheck typed ! with the real keyboard afterwards, text now: " + JSON.stringify(backend.textSelectedText()) + " (expect \"Hi!\")") },
                function() { press("textBold") },
                function() { console.log("toolcheck Bold clicked: weight=" + ts().weight + " editing=" + backend.textEditing) },
                function() { press("textAligncenter") },
                function() { console.log("toolcheck Centre clicked: align=" + ts().align + " checked=" + find(optbar, "textAligncenter").checked) },
                function() { typeInto("textLineHeight", "150") },
                function() { console.log("toolcheck line height 150 + Enter: lineHeight=" + ts().lineHeight) },
                function() { tc.keyClick(Qt.Key_Escape); root.activeTool = 0; backend.clearSelection(); drag(tl * 0.5, th * 0.15, tl * 0.85, th * 0.5); root.pathCmd("toPath") },
                function() { log("rectangle drawn and sent To path (expect the node tool with only the node options): nodes=" + nodes()
                                 + " smooth/break enabled=" + find(optbar, "nodeSmooth").enabled + "/" + find(optbar, "nodeBreak").enabled) },
                function() {
                    var d = JSON.parse(backend.nodesJson).subs[0].a
                    tc.mouseClick(tool, sx(d[0][0]), sy(d[0][1]), Qt.LeftButton, Qt.NoModifier) },
                function() { console.log("toolcheck clicked a corner node: nodeSelected=" + backend.nodeSelected + " smooth=" + backend.nodeSmooth
                                         + " buttons enabled=" + find(optbar, "nodeSmooth").enabled + "/" + find(optbar, "nodeBreak").enabled + " label='" + find(optbar, "nodeSmooth").text + "'") },
                function() { press("nodeSmooth") },
                function() { console.log("toolcheck pressed Make smooth: smooth=" + backend.nodeSmooth + " label='" + find(optbar, "nodeSmooth").text + "'") },
                function() { press("nodeBreak") },
                function() { console.log("toolcheck pressed Break: anchors per subpath=" + nodes() + " (expect an open path, one more anchor than before)") },
                function() { tc.keyClick(Qt.Key_Z, C); tc.keyClick(Qt.Key_Z, C) },
                function() { console.log("toolcheck two Ctrl+Z (the break, then the smoothing): anchors=" + nodes() + " smooth=" + backend.nodeSmooth) },
                function() { root.activeTool = 5; log("pen tool (expect no tool options)") },
            ]
            if (stage % 2 === 0) {
                var i = stage / 2
                if (i >= steps.length) { root.closeConfirmed = true; Qt.quit(); return }
                steps[i]()
                stage++
            } else {
                var n = (stage - 1) / 2
                stage++
                if (n === steps.length - 1) root.closeConfirmed = true
                var more = n < steps.length - 1
                if ([10, 16, 22, 24, 28].indexOf(n) < 0) { save("o" + n, null, more); return }
                // Whole-window views are stitched afterwards from three grabs (the window itself can't be
                // grabbed in one go): the canvas, then the options bar, then the side panel.
                save("o" + n, function() {
                    var c = canvas.mapToItem(root.contentItem, 0, 0), b = optbar.mapToItem(root.contentItem, 0, 0), q = panel.mapToItem(root.contentItem, 0, 0)
                    console.log("toolcheck layout " + n + ": W=" + root.contentItem.width + " H=" + root.contentItem.height + " canvas=" + c.x + "," + c.y
                                + " bar=" + b.x + "," + b.y + " panel=" + q.x + "," + q.y)
                    save("b" + n, function() { save("p" + n, null, more, panel) }, more, optbar)
                }, more)
            }
        }
        // The width and height boxes, with real typing: a size lands exactly, Enter returns the keyboard to the
        // canvas (so the next Ctrl+Z is the document's undo), one edit is one undo step, the chain keeps the
        // proportions, Tab moves between boxes instead of hiding things, Escape and bad input put the old
        // number back, nothing selected disables the boxes, and the chain setting is kept for the next run.
        function sizeScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function find(item, name) {
                if (item.objectName === name) return item
                for (var i = 0; i < item.children.length; ++i) { var r = find(item.children[i], name); if (r) return r }
                return null
            }
            var wb = find(optbar, "sizeW"), hb = find(optbar, "sizeH"), ab = find(optbar, "sizeAngle"), chain = find(optbar, "sizeLink")
            function n2(v) { return Number(v).toFixed(2) }
            function log(what) {
                console.log("sizecheck " + what + ": geom=" + n2(backend.geomW) + "x" + n2(backend.geomH) + " boxes=" + wb.field.text + "," + hb.field.text
                            + " linked=" + optbar.linked + " objects=" + backend.objectCount + " sel=" + backend.selectionCount
                            + " angle=" + n2(backend.geomAngle) + " angleBox=" + ab.field.text + " angleEnabled=" + ab.enabled + " angleOk=" + backend.angleOk
                            + " enabled=" + wb.enabled + "," + hb.enabled + " chromeHidden=" + root.chromeHidden + " focus=" + (wb.field.activeFocus ? "W" : hb.field.activeFocus ? "H" : ab.field.activeFocus ? "angle" : root.activeFocusItem === tool ? "canvas" : "other"))
            }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            function typeInto(box, text, key) {
                tc.mouseClick(box.field, 10, 10, Qt.LeftButton, Qt.NoModifier)
                tc.keyClick(Qt.Key_A, Qt.ControlModifier)
                for (var c = 0; c < text.length; c++) tc.keyClick(text.charAt(c))
                if (key !== undefined) tc.keyClick(key)
            }
            var steps = [
                function() { tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                             backend.newDocument(); log("empty document, chain as kept from any earlier run (expect boxes disabled)") },
                function() { root.activeTool = 0; drag(tl * 0.3, th * 0.3, tl * 0.6, th * 0.6); root.activeTool = -1; stash = [backend.geomW, backend.geomH]
                             log("rectangle drawn and selected (boxes show its size)") },
                function() { typeInto(wb, "200", Qt.Key_Return) },
                function() { log("W typed 200 + Enter, chain off (expect 200 x " + n2(stash[1]) + ", focus back on canvas)") },
                function() { tc.keyClick(Qt.Key_Z, Qt.ControlModifier) },
                function() { log("Ctrl+Z (expect the original " + n2(stash[0]) + " x " + n2(stash[1]) + " and the rectangle still there: one step)") },
                function() { tc.keyClick(Qt.Key_Z, Qt.ShiftModifier | Qt.ControlModifier) },
                function() { log("Ctrl+Shift+Z (expect 200 again)") },
                function() { tc.mouseClick(chain, 15, 14, Qt.LeftButton, Qt.NoModifier) },
                function() { log("clicked the chain (expect linked=true)") },
                function() { typeInto(wb, "400", Qt.Key_Return) },
                function() { log("W 400 + Enter with the chain on (expect 400 x " + n2(stash[1] * 2) + ": height doubled with it)") },
                function() { typeInto(hb, "100", Qt.Key_Tab) },
                function() { log("H 100 + Tab (expect W follows to " + n2(100 * 400 / (stash[1] * 2)) + ", focus moved on to the angle box)") },
                function() { typeInto(hb, "55"); tc.keyClick(Qt.Key_Escape) },
                function() { log("typed 55 in H then Escape (expect H back to 100, nothing applied, focus on canvas)") },
                function() { typeInto(wb, "0"); tc.keyClick(Qt.Key_Tab) },
                function() { log("typed 0 in W then Tab (expect W back to 90.91, nothing applied, focus now in H)") },
                function() { typeInto(wb, "120", Qt.Key_Return) },
                function() { typeInto(ab, "30", Qt.Key_Return) },
                function() { log("angle 30 + Enter (expect angle 30.00, focus back on canvas; the W and H boxes now read the turned shape's outer box)") },
                function() { tc.keyClick(Qt.Key_Z, Qt.ControlModifier) },
                function() { log("Ctrl+Z (expect angle 0.00: one step)") },
                function() { tc.keyClick(Qt.Key_Z, Qt.ShiftModifier | Qt.ControlModifier) },
                function() { log("Ctrl+Shift+Z (expect angle 30.00 again)") },
                function() { typeInto(ab, "180", Qt.Key_Return) },
                function() { log("angle 180 + Enter (expect 180.00, not 0: a half-turn of a rectangle keeps its angle)") },
                function() { typeInto(ab, "270", Qt.Key_Return) },
                function() { log("angle 270 + Enter (expect -90.00: angles read between -180 and 180)") },
                function() { typeInto(ab, "999"); tc.keyClick(Qt.Key_Tab) },
                function() { log("typed 999 in angle then Tab (expect refused: still -90.00, box back to -90, focus on W)") },
                function() { tc.keyClick(Qt.Key_Escape); tc.mouseClick(tool, tl * 0.92, th * 0.92, Qt.LeftButton, Qt.NoModifier) },
                function() { log("clicked empty canvas (expect nothing selected, boxes disabled, angle box disabled)") },
                function() { var b = find(optbar, "fadeButton"); tc.mouseClick(b, b.width / 2, b.height / 2, Qt.LeftButton, Qt.NoModifier) },
                function() { var mn = optbar.fadeMenuPopup
                             console.log("sizecheck nothing selected, clicked Transparency: menu opened=" + mn.opened + " entries enabled=" + mn.itemAt(0).enabled + "," + mn.itemAt(1).enabled + "," + mn.itemAt(2).enabled + "," + mn.itemAt(3).enabled + " texts=" + mn.itemAt(0).text + "/" + mn.itemAt(1).text + "/" + mn.itemAt(2).text + "/" + mn.itemAt(3).text + " (expect opened, all disabled, plain names)")
                             mn.contentItem.grabToImage(function(r) { r.saveToFile("target/menu-fade-off.png") }) },
                function() { optbar.fadeMenuPopup.close() },
                function() { console.log("sizecheck the side panel at start: expanded=" + panel.expanded + " width=" + panel.width + " layers open=" + panel.layersOpen) },
                function() { var l = find(panel, "layersStrip"); tc.mouseClick(l, l.width / 2, l.height / 2, Qt.LeftButton, Qt.NoModifier) },
                function() { console.log("sizecheck clicked the Layers label: expanded=" + panel.expanded + " width=" + panel.width + " layers open=" + panel.layersOpen + " (expect both open)") },
            ]
            if (stage % 2 === 0) {
                var i = stage / 2
                if (i >= steps.length) { root.closeConfirmed = true; Qt.quit(); return }
                steps[i]()
                stage++
            } else {
                var n = (stage - 1) / 2
                stage++
                if (n === steps.length - 1) root.closeConfirmed = true
                save("s" + n, null, n < steps.length - 1, n === 11 ? optbar : null)
            }
        }
        // Tab and F11 with real key presses: everything hides and comes back, the canvas takes the freed
        // space, tool keys and drawing still work while hidden, Tab stays a plain key while text is being
        // typed, and the frames during the animation keep their pace.
        property var swaps: []   // frame-swap times, for the pacing check
        property var dockTrace: []   // the dock's x and y on every frame, for the slide check
        function tabScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function state() {
                return "hidden=" + root.chromeHidden + " dock=" + (dock.visible ? "on" : "off") + " panel=" + (panel.visible ? "on" : "off")
                       + " menu=" + (mainMenu.visible ? "on" : "off") + " snap=" + (pill.visible ? "on" : "off")
                       + " canvas=" + Math.round(canvas.width) + "x" + Math.round(canvas.height) + " window=" + root.width + "x" + root.height
            }
            function log(what) { console.log("tabcheck " + what + ": " + state() + " tool=" + root.activeTool + " objects=" + backend.objectCount) }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            function animating() { return root.chromeHidden ? (dock.visible || panel.visible || mainMenu.visible) : (dock.opacity < 0.99 || panel.opacity < 0.99) }
            // Re-run this step on the next tick while something is still sliding.
            function settle() { if (animating() && stash[0]++ < 80) stage -= 2 }
            function pacing(what) {
                var t = swaps.slice(stash[1]), d = []
                for (var i = 1; i < t.length; i++) d.push(t[i] - t[i - 1])
                d.sort(function(a, b) { return a - b })
                // Only the frames where the dock can be seen count: while it is hidden its resting place
                // may change at once (the canvas resizes), and nobody sees that.
                var started = stash[2]
                var tr = dockTrace.filter(function(q) { return q[0] >= started && q[3] }), xs = tr.map(function(q) { return q[1] }), ys = tr.map(function(q) { return q[2] })
                var mono = true
                for (var k = 1; k < xs.length; k++) if (Math.abs(xs[k] - xs[0]) < Math.abs(xs[k - 1] - xs[0]) - 0.01 && what.indexOf("showing") >= 0 && xs[k] < xs[k - 1]) mono = false
                console.log("tabcheck " + what + " dock slide, visible frames only: " + tr.length + " frames, x " + Math.round(xs[0]) + " -> " + Math.round(xs[xs.length - 1])
                            + ", y spread = " + (ys.length ? (Math.max.apply(null, ys) - Math.min.apply(null, ys)).toFixed(2) : "n/a") + " px (expect 0: it only slides sideways)")
                console.log("tabcheck " + what + ": " + t.length + " frames in " + (Date.now() - stash[2]) + " ms, interval p50="
                            + (d.length ? d[Math.floor(d.length / 2)] : 0) + " p95=" + (d.length ? d[Math.floor(d.length * 0.95)] : 0) + " max=" + (d.length ? d[d.length - 1] : 0) + " ms")
            }
            function press(k) { stash = [0, swaps.length, Date.now()]; tc.keyClick(k, Qt.NoModifier) }
            // Press Tab with the scenario's own timer paused, so no screenshot grab can land inside the
            // measured window: only the animation and its frames are timed. Resumes 700 ms later.
            function measured(what) {
                stash = [0, swaps.length, Date.now()]
                running = false
                tc.keyClick(Qt.Key_Tab, Qt.NoModifier)
                var t = Qt.createQmlObject('import QtQuick; Timer { interval: 700; running: true; repeat: false }', root, "pace")
                t.triggered.connect(function() { pacing(what); running = true; t.destroy() })
            }
            var steps = [
                function() { tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                             root.frameSwapped.connect(function() { swaps.push(Date.now()); dockTrace.push([Date.now(), dock.x, dock.y, dock.visible]) })
                             backend.newDocument(); root.activeTool = 0 },
                function() { drag(tl * 0.30, th * 0.25, tl * 0.60, th * 0.55); root.activeTool = -1; log("start, one rectangle (expect all on)") },
                function() { measured("hiding, no screenshot in the window") },
                function() { settle() },
                function() { log("after Tab (expect hidden, dock/panel/menu/snap off, canvas as big as the window)") },
                function() { tc.keyClick(Qt.Key_R); drag(tl * 0.65, th * 0.3, tl * 0.9, th * 0.6) },
                function() { log("R then a drag while hidden (expect tool=0, objects=2)"); root.activeTool = -1 },
                function() { measured("showing, no screenshot in the window") },
                function() { settle() },
                function() { log("after Tab again (expect all on, canvas back beside the panel)") },
                function() { root.activeTool = 7; tc.mouseClick(tool, tl * 0.3, th * 0.75, Qt.LeftButton, Qt.NoModifier) },
                function() { tc.keyClick(Qt.Key_A); console.log("tabcheck typing: textEditing=" + backend.textEditing) },
                function() { tc.keyClick(Qt.Key_Tab); log("Tab while typing text (expect hidden=false: Tab is an ordinary key there)") },
                function() { tc.keyClick(Qt.Key_Escape); root.activeTool = -1 },
                function() { root.visibility = Window.Maximized },
                function() { console.log("tabcheck maximised: visibility=" + root.visibility + " (Maximized=" + Window.Maximized + ")"); tc.keyClick(Qt.Key_F11) },
                function() { console.log("tabcheck F11 from maximised: visibility=" + root.visibility + " (FullScreen=" + Window.FullScreen + ")"); tc.keyClick(Qt.Key_F11) },
                function() { console.log("tabcheck F11 again, expect back to maximised: visibility=" + root.visibility + " (Maximized=" + Window.Maximized + ")"); root.visibility = Window.Windowed },
                function() { tc.keyClick(Qt.Key_F11) },
                function() { tc.keyClick(Qt.Key_F11) },
                function() { console.log("tabcheck F11 twice from windowed: visibility=" + root.visibility + " (Windowed=" + Window.Windowed + ")") },
            ]
            if (stage % 2 === 0) {
                var i = stage / 2
                if (i >= steps.length) { root.closeConfirmed = true; Qt.quit(); return }
                steps[i]()
                stage++
            } else {
                var n = (stage - 1) / 2
                stage++
                if (n === steps.length - 1) root.closeConfirmed = true
                save("t" + n, null, n < steps.length - 1)
            }
        }
        // The tool dock, with real mouse events: every button, a click on the pill's own background (which
        // must not draw), hover growth, and the four placements, each with a frame saved. The setting is
        // left on "bottom" so a second run can show that it was kept.
        function dockScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function log(what) {
                console.log("dockcheck " + what + ": tool=" + root.activeTool + " side=" + ui.toolbarSide + " objects=" + backend.objectCount
                            + " dock=(" + Math.round(dock.x) + "," + Math.round(dock.y) + " " + Math.round(dock.width) + "x" + Math.round(dock.height) + ")"
                            + " canvas=" + Math.round(canvas.width) + "x" + Math.round(canvas.height))
            }
            function find(item, name) {
                if (item.objectName === name) return item
                for (var i = 0; i < item.children.length; ++i) { var r = find(item.children[i], name); if (r) return r }
                return null
            }
            function clickTool(t) { var b = find(dock, "tool" + t); tc.mouseClick(b, b.width / 2, b.height / 2, Qt.LeftButton, Qt.NoModifier) }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            var order = [-1, 0, 1, 2, 5, 6, 7, 3, 4]
            var steps = [
                function() { tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                             backend.newDocument(); log("start (side as kept from any earlier run)") },
                // Hover with moves only (no clicks yet): onto Line, then onto Pen, then well away.
                function() { var b = find(dock, "tool2"); tc.mouseMove(b, b.width / 2, b.height / 2) },
                function() { },
                function() { var g = []; for (var i = 0; i < order.length; i++) g.push(order[i] + "=" + find(dock, "tool" + order[i]).grow.toFixed(2))
                             console.log("dockcheck pointer on Line: " + g.join(" ") + " (expect only 2=1.16)") },
                function() { var b = find(dock, "tool5"); tc.mouseMove(b, b.width / 2, b.height / 2) },
                function() { },
                function() { var g = []; for (var i = 0; i < order.length; i++) g.push(order[i] + "=" + find(dock, "tool" + order[i]).grow.toFixed(2))
                             console.log("dockcheck pointer moved on to Pen: " + g.join(" ") + " (expect only 5=1.16)") },
                function() { tc.mouseMove(canvas, tl * 0.6, th * 0.5) },
                function() { },
                function() { var g = []; for (var i = 0; i < order.length; i++) g.push(order[i] + "=" + find(dock, "tool" + order[i]).grow.toFixed(2))
                             console.log("dockcheck pointer well away: " + g.join(" ") + " (expect all 1.00)") },
                function() { var got = []
                             for (var i = 0; i < order.length; i++) { clickTool(order[i]); got.push(root.activeTool) }
                             console.log("dockcheck clicked the nine buttons, tool after each: " + got.join(",") + " (expect " + order.join(",") + ")") },
                function() { clickTool(0); drag(tl * 0.45, th * 0.3, tl * 0.75, th * 0.6); log("rectangle tool picked in the dock, one rectangle drawn (expect objects=1)") },
                function() { tc.mouseMove(canvas, tl * 0.6, th * 0.8) },       // away from the dock before the next click
                function() { var x = dock.x + dock.width / 2, y = dock.y + 4     // 4 px in: the pill's padding, outside every button
                             tc.mouseClick(canvas, x, y, Qt.LeftButton, Qt.NoModifier); log("clicked the pill's padding with the rectangle tool (expect tool=0, objects still 1)") },
                function() { tc.mouseMove(canvas, tl * 0.6, th * 0.8); ui.toolbarSide = "right"; root.activeTool = -1 },
                function() { log("side right") },
                function() { ui.toolbarSide = "top" },
                function() { log("side top") },
                function() { ui.toolbarSide = "bottom" },
                function() { log("side bottom (left as the setting for the next run)") },
            ]
            if (stage % 2 === 0) {
                var i = stage / 2
                if (i >= steps.length) { root.closeConfirmed = true; Qt.quit(); return }
                steps[i]()
                stage++
            } else {
                var n = (stage - 1) / 2
                stage++
                if (n === steps.length - 1) root.closeConfirmed = true
                save("k" + n, null, n < steps.length - 1)
            }
        }
        // Transparency, driven through the side panel's own buttons and sliders with real mouse
        // events. A dark rectangle with a red one on top (so a fade has something to show); then
        // None -> Flat -> slider -> Linear -> the end and start sliders -> Swap -> angle -> Radial,
        // each with a frame saved, and Ctrl+Z back to the start, which must give the first frame again.
        function fadeScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function log(what) {
                console.log("fadecheck " + what + ": mode=" + backend.transparencyMode
                            + " start=" + backend.transparencyStart.toFixed(1) + " end=" + backend.transparencyEnd.toFixed(1)
                            + " angle=" + backend.transparencyAngle.toFixed(1) + " selected=" + backend.selectionCount
                            + " canUndo=" + backend.canUndo)
            }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            function find(item, name) {
                if (item.objectName === name) return item
                for (var i = 0; i < item.children.length; ++i) {
                    var r = find(item.children[i], name)
                    if (r) return r
                }
                return null
            }
            function click(name, fx) {      // a real click on the control `name`, `fx` of the way across it
                var it = find(optbar, name)
                if (!it || !it.visible) { console.log("fadecheck MISSING or hidden control " + name); return }
                tc.mouseClick(it, it.width * (fx === undefined ? 0.5 : fx), it.height / 2, Qt.LeftButton, Qt.NoModifier)
            }
            // Choose entry `k` of the transparency menu, which the step before opened.
            function pick(k) {
                var it = optbar.fadeMenuPopup.itemAt(k)
                if (!optbar.fadeMenuPopup.opened || !it) { console.log("fadecheck menu not open or entry " + k + " missing"); return }
                tc.mouseClick(it, it.width / 2, it.height / 2, Qt.LeftButton, Qt.NoModifier)
            }
            function slide(row, fx) { var r = find(optbar, row); if (!r || !r.visible) { console.log("fadecheck MISSING or hidden " + row); return }
                                      tc.mouseClick(r.slider, r.slider.width * fx, r.slider.height / 2, Qt.LeftButton, Qt.NoModifier) }
            var C = Qt.ControlModifier, CS = Qt.ControlModifier | Qt.ShiftModifier
            var steps = [
                function() { tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                             backend.newDocument(); root.activeTool = 0 },
                function() { drag(tl * 0.15, th * 0.15, tl * 0.85, th * 0.85); backend.setFill("#263238", true) },
                function() { drag(tl * 0.25, th * 0.25, tl * 0.75, th * 0.75); backend.setFill("#e53935", true)
                             root.activeTool = -1; log("two rectangles, the red one selected (expect mode 0)") },
                // A real hand moves onto the button, rests there until the tooltip shows, then clicks.
                function() { var b = find(optbar, "fadeButton"); tc.mouseMove(b, b.width / 2, b.height / 2) },
                function() { },
                function() { },
                function() { var b = find(optbar, "fadeButton")
                             console.log("fadecheck hovering: tooltip shown=" + b.ToolTip.visible) },
                function() { click("fadeButton") },
                function() { console.log("fadecheck after the click: menu opened=" + optbar.fadeMenuPopup.opened + " visible=" + optbar.fadeMenuPopup.visible) },
                function() { pick(1); log("chose Flat (expect mode 1, 50%)") },
                function() { slide("fadeFlat", 0.8); log("flat slider clicked 80% across (expect about 85: the handle takes some of the width)") },
                function() { click("fadeButton") },
                function() { pick(2); log("chose Linear (expect mode 2, start kept at about 85, end 0)") },
                function() { slide("fadeEnd", 0.99); log("end slider clicked at the far right (expect end about 100)") },
                function() { slide("fadeStart", 0.012); log("start slider clicked at its far left, 1 px in (expect start 0)") },
                function() { click("fadeSwap");   log("clicked Swap (expect start 100, end 0)") },
                function() { slide("fadeAngle", 0.25); log("angle slider a quarter of the way (expect 90, snapped to 5 degree steps)") },
                function() { click("fadeButton") },
                function() { pick(3); log("chose Radial (expect mode 3, start 100, end 0, angle 0)") },
                // Eight undo steps: Flat, its slider, Linear, end, start, Swap, the angle and Radial. The last
                // thing clicked was the Radial button, so this is Ctrl+Z straight after using the panel.
                function() { for (var i = 0; i < 8; i++) tc.keyClick(Qt.Key_Z, C) },
                function() { log("after 8 Ctrl+Z, a tick later (expect mode 0: the panel changes are undone, the drawing is kept)") },
                function() { tc.keyClick(Qt.Key_Z, CS) },
                function() { log("Ctrl+Shift+Z press 1, canRedo=" + backend.canRedo) },
                function() { tc.keyClick(Qt.Key_Z, CS) },
                function() { log("Ctrl+Shift+Z press 2, canRedo=" + backend.canRedo) },
                function() { tc.keyClick(Qt.Key_Z, CS) },
                function() { log("Ctrl+Shift+Z press 3, canRedo=" + backend.canRedo) },
                function() { tc.keyClick(Qt.Key_Z, CS) },
                function() { log("Ctrl+Shift+Z press 4, canRedo=" + backend.canRedo) },
                function() { tc.keyClick(Qt.Key_Y, C) },
                function() { log("Ctrl+Y press 1, canRedo=" + backend.canRedo) },
                function() { tc.keyClick(Qt.Key_Y, C) },
                function() { log("Ctrl+Y press 2, canRedo=" + backend.canRedo) },
                function() { tc.keyClick(Qt.Key_Y, C) },
                function() { log("Ctrl+Y press 3, canRedo=" + backend.canRedo) },
                function() { tc.keyClick(Qt.Key_Y, C) },
                function() { log("Ctrl+Y press 4, canRedo=" + backend.canRedo) },
                function() { slide("fadeStart", 0.5); tc.keyClick(Qt.Key_Z, C) },
                function() { log("start slider clicked, then one Ctrl+Z straight away (expect start back to 100, no stuck focus)") },
                function() { var b = find(optbar, "fadeButton")
                             console.log("fadecheck while selected: button text='" + b.text + "' lit=" + b.active + " fadeStart visible=" + find(optbar, "fadeStart").visible + " swap visible=" + find(optbar, "fadeSwap").visible)
                             backend.clearSelection() },
                function() { var b = find(optbar, "fadeButton")
                             console.log("fadecheck after deselecting: selected=" + backend.selectionCount + " button text='" + b.text + "' lit=" + b.active + " fadeStart visible=" + find(optbar, "fadeStart").visible + " swap visible=" + find(optbar, "fadeSwap").visible + " (expect no text, not lit, sliders hidden)") },
            ]
            if (stage % 2 === 0) {
                var i = stage / 2
                if (i >= steps.length) { Qt.quit(); return }
                steps[i]()
                stage++
            } else {
                var n = (stage - 1) / 2
                stage++
                if (n === steps.length - 1) root.closeConfirmed = true   // the document is modified; quit without asking
                // After Flat, Linear (once both sliders are set) and Radial, also save the options bar.
                var panelToo = n === 9 || n === 14 || n === 17
                save("f" + n, panelToo ? function() { save("p" + n, null, true, optbar) } : null, n < steps.length - 1)
            }
        }
        // Stacking order with real key presses. Three overlapping rectangles (red, green, blue, drawn
        // in that order, each pair overlapping where the third does not reach, so every stacking
        // order paints different pixels); then Ctrl+B / Ctrl+F / Ctrl+Shift+B / Ctrl+Shift+F on the blue one. The frames
        // saved after each press must show the change, and going forward again must give back the same
        // pixels as the start.
        function arrangeScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function log(what) {
                console.log("arrangecheck " + what + ": objects=" + backend.objectCount + " selected=" + backend.selectionCount
                            + " status='" + root.pathOpStatus + "'")
            }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            function key(k, mods) { tc.keyClick(k, mods) }
            var C = Qt.ControlModifier, CS = Qt.ControlModifier | Qt.ShiftModifier
            // [what to do, name of the frame saved afterwards]
            var steps = [
                function() { tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                             backend.newDocument(); root.activeTool = 0 },
                function() { drag(tl * 0.20, th * 0.20, tl * 0.50, th * 0.50); backend.setFill("#e53935", true) },
                function() { drag(tl * 0.40, th * 0.20, tl * 0.70, th * 0.50); backend.setFill("#43a047", true) },
                function() { drag(tl * 0.30, th * 0.40, tl * 0.60, th * 0.70); backend.setFill("#1e88e5", true)
                             root.activeTool = -1; log("three drawn, blue selected on top") },
                function() { key(Qt.Key_B, C);  log("Ctrl+B (blue to the back)") },
                function() { key(Qt.Key_F, C);  log("Ctrl+F (blue to the front)") },
                function() { key(Qt.Key_B, CS); log("Ctrl+Shift+B (blue one step down)") },
                function() { key(Qt.Key_F, CS); log("Ctrl+Shift+F (blue one step up)") },
                function() { key(Qt.Key_F, C);  log("Ctrl+F again (already in front: nothing to do)") },
                function() { backend.undo(); log("undo (blue back one step down)") },
                function() { backend.undo(); log("undo (blue at the front again before that)") },
            ]
            if (stage % 2 === 0) {
                var i = stage / 2
                if (i >= steps.length) { Qt.quit(); return }
                steps[i]()
                stage++
            } else {
                var n = (stage - 1) / 2
                stage++
                if (n === steps.length - 1) root.closeConfirmed = true   // the document is modified; quit without asking
                save("s" + n, null, n < steps.length - 1)
            }
        }
        // a corner handle dragged to scale what was drawn (it must not draw a second rectangle).
        property var tc: null
        property var stash: [0, 0]     // a position carried from one scripted step to the next
        function cornersScript() {
            if (!idle()) return
            var tl = canvas.width, th = canvas.height
            function log(what) {
                console.log("cornercheck " + what + ": objects=" + backend.objectCount + " selected=" + backend.selectionCount
                            + " rect=" + backend.rectSelected + " radius=" + backend.cornerRadius
                            + " new=" + backend.newCornerRadius + " selW=" + backend.selW.toFixed(1) + " selH=" + backend.selH.toFixed(1))
            }
            function drag(x0, y0, x1, y1) {
                tc.mousePress(tool, x0, y0, Qt.LeftButton, Qt.NoModifier)
                for (var i = 1; i <= 10; i++)
                    tc.mouseMove(tool, x0 + (x1 - x0) * i / 10, y0 + (y1 - y0) * i / 10, 0, Qt.LeftButton)
                tc.mouseRelease(tool, x1, y1, Qt.LeftButton, Qt.NoModifier)
            }
            if (stage === 0) {
                tc = Qt.createQmlObject('import QtQuick; import QtTest; TestCase { when: false }', root, "tc")
                backend.newDocument()
                stage = 1
                save("before", null, true)
            } else if (stage === 1) {
                backend.applyCornerRadius(24)
                log("radius set with nothing selected (expect new=24, nothing drawn)")
                root.activeTool = 0
                drag(tl * 0.25, th * 0.3, tl * 0.55, th * 0.6)
                log("drew with the mouse (expect 1 object, a rectangle, radius 24)")
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("drawn", function() {
                    // The bottom right handle sits at the corner of the selection box.
                    var hx = (backend.selX + backend.selW) * canvas.scale - canvas.panX / canvas.dpr
                    var hy = (backend.selY + backend.selH) * canvas.scale - canvas.panY / canvas.dpr
                    var w0 = backend.selW
                    drag(hx, hy, hx + 90, hy + 50)
                    log("dragged the corner handle with the rectangle tool still active (expect 1 object, selW grown from "
                        + w0.toFixed(1) + " by about " + (90 / canvas.scale).toFixed(1) + ")")
                    // Hold a corner drag half way: the rectangle itself is being resized (live), its radius
                    // kept, with no stretched layer. Then abort it, as a second finger would: all restored.
                    var sw0 = backend.selW, sh0 = backend.selH
                    var cx = (backend.selX + backend.selW) * canvas.scale - canvas.panX / canvas.dpr
                    var cy = (backend.selY + backend.selH) * canvas.scale - canvas.panY / canvas.dpr
                    tc.mousePress(tool, cx, cy, Qt.LeftButton, Qt.NoModifier)
                    for (var q = 1; q <= 10; q++) tc.mouseMove(tool, cx + 6 * q, cy + 4 * q, 0, Qt.LeftButton)
                    log("mid-drag, held (expect live=true, selW " + sw0.toFixed(1) + " -> about " + (sw0 + 60 / canvas.scale).toFixed(1)
                        + ", radius kept) live=" + backend.liveResize)
                    tool.abortGesture()
                    tc.mouseRelease(tool, cx + 60, cy + 40, Qt.LeftButton, Qt.NoModifier)
                    log("after the abort (expect live=false, selW " + sw0.toFixed(1) + " selH " + sh0.toFixed(1) + ") live=" + backend.liveResize)
                    // The yellow handle on the top edge sets the corner radius; the pointer's drift off the edge is ignored.
                    var r0 = backend.cornerRadius
                    var hp = JSON.parse(backend.radiusHandle(canvas.scale))
                    var rx = hp[0] * canvas.scale - canvas.panX / canvas.dpr
                    var ry = hp[1] * canvas.scale - canvas.panY / canvas.dpr
                    drag(rx, ry, rx + 30, ry + 6)
                    log("dragged the radius handle 30 px right (expect radius " + r0.toFixed(1) + " + " + (30 / canvas.scale).toFixed(1) + "), size kept")
                    // Away from the handles the rectangle tool still draws.
                    drag(tl * 0.08, th * 0.72, tl * 0.2, th * 0.9)
                    log("dragged on empty canvas (expect a second object, selected, radius 24)")
                    backend.applyCornerRadius(40)
                    log("radius 40 on the selection (the new rectangle)")
                })
            } else if (stage === 3) {
                stage = 4
                save("scaled", function() {
                    var n = 0
                    while (backend.canUndo && n < 10) { backend.undo(); n++ }
                    log("after " + n + " undos (expect 5: draw, scale, radius drag, draw, radius; empty) modified=" + backend.modified)
                })
            } else if (stage === 4) {
                stage = 5
                save("undone", null)
            }
        }

        // Text: type point text, restyle it, make area text by dragging, edit with the keyboard and
        // the mouse, then undo everything and check the picture is exactly as it started.
        // Double and triple clicks in text, and empty text being destroyed. Several presses inside one
        // call are well within the double-click time, like fast clicks.
        function textselScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            var tol = 4 / canvas.scale
            function sel() { return JSON.stringify(backend.textSelectedText()) }
            function click(x, y, n) {
                for (var i = 0; i < n; i++) { backend.textPress(x, y, tol, 0); backend.textEnd(x, y, false) }
            }
            if (stage === 0) {
                stage = 1
                save("before", null, true)
            } else if (stage === 1) {
                var n0 = backend.objectCount
                root.activeTool = 7
                backend.textPress(X(0.1), Y(0.3), tol, 0); backend.textEnd(X(0.1), Y(0.3), false)
                backend.textKey(0, "alpha beta gamma delta", 0)
                backend.textExit()
                var x0 = X(0.1)
                // The text starts at x0; scan to find where each word lies (3 clicks, 3 spots).
                var out = []
                for (var dx = 6; dx <= 300; dx += 6) {
                    click(x0 + dx, Y(0.3) - 6, 2)
                    var w = backend.textSelectedText()
                    if (out.length === 0 || out[out.length - 1] !== w) out.push(w)
                    backend.textExit()
                }
                console.log("textselcheck words met by double clicks while scanning right: " + JSON.stringify(out) + " (expect each word whole, no spaces)")
                click(x0 + 60, Y(0.3) - 6, 1)
                console.log("textselcheck single click: selected=" + sel() + " (expect empty)")
                click(x0 + 60, Y(0.3) - 6, 1)
                console.log("textselcheck a second quick click: selected=" + sel() + " (expect one word)")
                click(x0 + 60, Y(0.3) - 6, 1)
                console.log("textselcheck a third quick click: selected=" + sel() + " (expect the whole text)")
                click(x0 + 200, Y(0.3) - 6, 1)
                console.log("textselcheck a click far away starts over: selected=" + sel() + " (expect empty)")
                // A double click with the Select tool starts editing and selects the word.
                backend.textExit()
                root.activeTool = -1
                backend.textBeginAt(x0 + 60, Y(0.3) - 6, tol)
                console.log("textselcheck Select-tool double click: selected=" + sel() + " editing=" + backend.textEditing + " (expect one word, editing)")
                click(x0 + 60, Y(0.3) - 6, 1)
                console.log("textselcheck one more quick press then: selected=" + sel() + " (expect the whole text)")
                backend.textExit()
                console.log("textselcheck objects after all that: " + backend.objectCount + " (expect " + (n0 + 1) + ")")
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("sel", function() {
                    // Empty text: type then delete everything, and leave. The object goes, and so does the typing
                    // from the undo history.
                    root.activeTool = 7
                    var n1 = backend.objectCount, u1 = backend.canUndo
                    backend.textPress(X(0.1), Y(0.6), tol, 0); backend.textEnd(X(0.1), Y(0.6), false)
                    backend.textKey(0, "oops", 0)
                    var during = backend.objectCount
                    for (var i = 0; i < 4; i++) backend.textKey(1, "", 0)   // backspace
                    console.log("textselcheck emptied while editing: objects=" + backend.objectCount + " (expect " + during + ", still there)")
                    backend.textExit()
                    console.log("textselcheck after leaving: objects=" + backend.objectCount + " (expect " + n1 + ") selected=" + backend.selectionCount + " (expect 0)")
                    // A click that never typed leaves nothing either.
                    backend.textPress(X(0.1), Y(0.7), tol, 0); backend.textEnd(X(0.1), Y(0.7), false)
                    backend.textExit()
                    console.log("textselcheck click and leave: objects=" + backend.objectCount + " (expect " + n1 + ")")
                    // Existing text emptied: comes back with one undo.
                    backend.textPress(x0b(), Y(0.3) - 6, tol, 0); backend.textEnd(x0b(), Y(0.3) - 6, false)
                    backend.textKey(14, "", 0)
                    backend.textKey(1, "", 0)
                    backend.textExit()
                    console.log("textselcheck emptied the existing text and left: objects=" + backend.objectCount + " (expect " + (n1 - 1) + ")")
                    backend.undo()
                    console.log("textselcheck one undo: objects=" + backend.objectCount + " (expect " + n1 + ")")
                    function x0b() { return X(0.1) + 20 }
                })
            } else if (stage === 3) {
                stage = 4
                root.closeConfirmed = true     // the document is modified; quitting must not ask
                save("after", null)
            }
        }

        function textScript() {
            if (!idle()) return
            function X(f) { return canvas.worldX(canvas.width * f) }
            function Y(f) { return canvas.worldY(canvas.height * f) }
            var tol = 4 / canvas.scale
            function log(what) {
                console.log("textcheck " + what + ": objects=" + backend.objectCount + " selected=" + backend.selectionCount
                            + " editing=" + backend.textEditing + " canUndo=" + backend.canUndo)
            }
            if (stage === 0) {
                stage = 1
                save("before", null, true)
            } else if (stage === 1) {
                var n0 = backend.objectCount
                root.activeTool = 7
                var r = backend.textPress(X(0.1), Y(0.3), tol, 0)
                backend.textEnd(X(0.1), Y(0.3), false)
                log("clicked (mode " + r + ", nothing typed yet, expect objects unchanged " + n0 + ")")
                backend.textKey(0, "Hello, ", 0)
                backend.textKey(0, "Zara", 0)
                backend.textKey(13, "", 0)
                backend.textKey(0, "office fi ffi AV To", 0)
                log("typed point text (expect +1)")
                backend.textKey(14, "", 0)
                console.log("textcheck selected text: " + JSON.stringify(backend.textSelectedText()) + " selection svg " + (backend.textSelection !== "" ? "drawn" : "MISSING"))
                backend.textKey(12, "", 0)
                backend.textSetStyle(JSON.stringify({ size: 44, weight: 700, align: "center" }))
                console.log("textcheck style: " + backend.textStyle)
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("typed", function() {
                    backend.textExit()
                    var r2 = backend.textPress(X(0.55), Y(0.2), tol, 0)
                    backend.textDrag(X(0.9), Y(0.45))
                    backend.textEnd(X(0.9), Y(0.45), true)
                    backend.textSetStyle(JSON.stringify({ size: 22, weight: 400, align: "start", italic: true }))
                    backend.textKey(0, "Area text wraps inside the box that was dragged out, however long the sentence runs.", 0)
                    log("area text (mode " + r2 + ", expect +1 more)")
                }, false, null)
            } else if (stage === 3) {
                stage = 4
                save("area", function() {
                    // Click into the first text, select the word "Zara" with Shift+Right, replace it.
                    backend.textExit()
                    var hit = backend.textPress(X(0.1) + 40, Y(0.3) + 5, tol, 0)
                    backend.textEnd(X(0.1) + 40, Y(0.3) + 5, false)
                    backend.textKey(11, "", 0)                       // text start
                    for (var i = 0; i < 7; i++) backend.textKey(4, "", 0)
                    for (var j = 0; j < 4; j++) backend.textKey(4, "", 1)
                    console.log("textcheck selecting: " + JSON.stringify(backend.textSelectedText()) + " (click returned " + hit + ")")
                    backend.textKey(0, "World", 0)
                    log("replaced")
                })
            } else if (stage === 4) {
                stage = 5
                save("edited", function() {
                    root.activeTool = -1
                    // Four steps: point text (creation and typing), its restyle, the area text, the replace.
                    for (var n = 0; n < 4; n++) backend.undo()
                    console.log("textcheck undid " + n + " steps, modified=" + backend.modified)
                    log("after undo")
                })
            } else if (stage === 5) {
                stage = 6
                save("undone", null)
            }
        }

        // Layers: add, draw on the new one, hide and show the demo layer, reorder, rename,
        // then undo all six edits and check the picture is exactly as it started.
        function layersScript() {
            if (!idle()) return
            function layers() { return JSON.parse(backend.layersJson) }
            if (stage === 0) {
                stage = 1
                console.log("layercheck start: " + backend.layersJson)
                save("before", null, true)
            } else if (stage === 1) {
                var base = layers()[0].id
                backend.addLayer()
                var top = layers()[0]
                console.log("layercheck added: " + backend.layersJson)
                backend.createShape(1, canvas.worldX(canvas.width * 0.2), canvas.worldY(canvas.height * 0.2),
                                    canvas.worldX(canvas.width * 0.7), canvas.worldY(canvas.height * 0.7), 0)
                console.log("layercheck drew on the new (active) layer: " + backend.layersJson)
                backend.setLayerVisible(base, false)
                console.log("layercheck hid the demo layer: " + backend.layersJson + " objects=" + backend.objectCount)
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("hidden", function() {
                    var ls = layers()
                    var base2 = ls[ls.length - 1].id, top2 = ls[0].id
                    backend.setLayerVisible(base2, true)
                    backend.moveLayer(top2, -1)               // the new layer goes under the demo layer
                    backend.renameLayer(top2, "  Sketch  ")
                    console.log("layercheck shown, reordered and renamed: " + backend.layersJson)
                }, false, panel)
            } else if (stage === 3) {
                stage = 4
                save("reordered", function() {
                    for (var i = 0; i < 6; i++) backend.undo()
                    console.log("layercheck after 6 undos: " + backend.layersJson + " modified=" + backend.modified)
                })
            } else if (stage === 4) {
                stage = 5
                save("undone", null)
            }
        }

        // Recolour the selection the way a slider drag does (many edits in a row), check it
        // undoes as one step, and capture the properties panel with the picker open.
        function styleScript() {
            if (!idle()) return
            if (stage === 0) {
                backend.marquee(canvas.worldX(canvas.width * 0.3), canvas.worldY(canvas.height * 0.3),
                                canvas.worldX(canvas.width * 0.5), canvas.worldY(canvas.height * 0.5), false, false)
                stage = 1
            } else if (stage === 1) {
                console.log("stylecheck before: fill=" + backend.styleFill + " on=" + backend.styleFillOn
                            + " stroke=" + backend.styleStroke + " on=" + backend.styleStrokeOn
                            + " width=" + backend.styleStrokeWidth + " selected=" + backend.selectionCount)
                stage = 2
                save("before", null, true)
            } else if (stage === 2) {
                // A 24-step drag across the colour square.
                for (var i = 0; i <= 24; i++) {
                    var c = Qt.hsva(i / 30, 0.4 + i * 0.02, 0.9, 1)
                    backend.setFill(String(c), true)
                }
                backend.setStroke("#cc0033", true)
                backend.setStrokeWidth(3)
                backend.setStrokeWidth(5)
                console.log("stylecheck after: fill=" + backend.styleFill + " stroke=" + backend.styleStroke
                            + " width=" + backend.styleStrokeWidth)
                optbar.openPicker("fill", optbar.fillSwatch())
                stage = 3
            } else if (stage === 3) {
                stage = 4
                save("panel", function() {
                    optbar.pickerPopup.close()
                    save("after", function() {
                        backend.undo(); backend.undo(); backend.undo()
                        console.log("stylecheck after 3 undos (fill run, stroke colour, width run): fill=" + backend.styleFill
                                    + " stroke=" + backend.styleStroke + " strokeOn=" + backend.styleStrokeOn
                                    + " width=" + backend.styleStrokeWidth + " canUndo=" + backend.canUndo)
                    }, false, null)
                }, false, optbar.pickerPopup.contentItem)
            } else if (stage === 4) {
                stage = 5
                save("undone", null)
            }
        }

        // Save, edit, undo, new, reopen: the file round trip and the modified flag.
        function fileScript() {
            if (!idle()) return
            var path = "target/file-test.zara"
            if (stage === 0) {
                stage = 1
                save("before", null, true)
            } else if (stage === 1) {
                console.log("filecheck start: objects=" + backend.objectCount + " modified=" + backend.modified)
                var err = backend.saveFile(path)
                console.log("filecheck saved: err='" + err + "' modified=" + backend.modified + " filePath=" + backend.filePath)
                backend.createShape(0, canvas.worldX(100), canvas.worldY(100), canvas.worldX(200), canvas.worldY(200), 0)
                console.log("filecheck after edit: objects=" + backend.objectCount + " modified=" + backend.modified)
                backend.undo()
                console.log("filecheck after undo back to the saved point: modified=" + backend.modified)
                backend.createShape(0, canvas.worldX(100), canvas.worldY(100), canvas.worldX(200), canvas.worldY(200), 0)
                backend.undo()
                backend.createShape(1, canvas.worldX(300), canvas.worldY(300), canvas.worldX(400), canvas.worldY(400), 0)
                backend.undo()
                console.log("filecheck after edit+undo+different edit+undo: modified=" + backend.modified)
                stage = 2
            } else if (stage === 2) {
                backend.newDocument()
                console.log("filecheck new: objects=" + backend.objectCount + " modified=" + backend.modified + " filePath='" + backend.filePath + "'")
                stage = 3
            } else if (stage === 3) {
                console.log("filecheck open missing: '" + backend.openFile("target/nope.zara") + "'")
                console.log("filecheck open non-zara: '" + backend.openFile("Cargo.toml") + "'")
                console.log("filecheck still empty after failed opens: objects=" + backend.objectCount)
                var e2 = backend.openFile(path)
                console.log("filecheck reopened: err='" + e2 + "' objects=" + backend.objectCount + " modified=" + backend.modified)
                stage = 4
            } else if (stage === 4) {
                stage = 5
                save("after", null)
            }
        }

        // Zoom to the selection, then to everything, then 100%, checking what fits where.
        function fitScript() {
            function view() {
                var s = canvas.scale, ox = canvas.panX / canvas.dpr, oy = canvas.panY / canvas.dpr
                return "zoom=" + canvas.zoomIndex + " scale=" + s.toFixed(3)
                    + " sel on screen x " + (backend.selX * s - ox).toFixed(1) + ".." + ((backend.selX + backend.selW) * s - ox).toFixed(1)
                    + " of " + canvas.width + ", y " + (backend.selY * s - oy).toFixed(1) + ".." + ((backend.selY + backend.selH) * s - oy).toFixed(1)
                    + " of " + canvas.height
            }
            if (!idle()) return
            if (stage === 0) {
                backend.marquee(canvas.worldX(canvas.width * 0.3), canvas.worldY(canvas.height * 0.3),
                                canvas.worldX(canvas.width * 0.5), canvas.worldY(canvas.height * 0.5), false, false)
                console.log("fitcheck start: " + view())
                root.zoomSelection()
                stage = 1
            } else if (stage === 1) {
                console.log("fitcheck zoom-to-selection: " + view())
                stage = 2
                save("selection", function() { root.fitAll() })
            } else if (stage === 2) {
                var r = backend.contentBounds()
                var s2 = canvas.scale, ox2 = canvas.panX / canvas.dpr, oy2 = canvas.panY / canvas.dpr
                console.log("fitcheck fit-all: content " + (r.x * s2 - ox2).toFixed(1) + ".." + ((r.x + r.width) * s2 - ox2).toFixed(1)
                            + " of " + canvas.width + ", y " + (r.y * s2 - oy2).toFixed(1) + ".." + ((r.y + r.height) * s2 - oy2).toFixed(1)
                            + " of " + canvas.height + " zoom=" + canvas.zoomIndex)
                stage = 3
                save("all", function() { root.actualSize() })
            } else if (stage === 3) {
                console.log("fitcheck 100%: zoom=" + canvas.zoomIndex + " scale=" + canvas.scale)
                stage = 4
                save("actual", null)
            }
        }

        // Drag a selection so it lands 1.5 px off a grid line and check it snaps onto it.
        function snapScript() {
            if (stage === 0) {
                if (!idle()) return
                backend.snapGrid = true
                backend.snapObjects = false
                backend.marquee(canvas.worldX(canvas.width * 0.25), canvas.worldY(canvas.height * 0.25),
                                canvas.worldX(canvas.width * 0.55), canvas.worldY(canvas.height * 0.6), false, false)
                backend.beginMove()
                stage = 1
            } else if (stage === 1) {
                if (!idle() || !canvas.overlayActive) return
                var g = backend.gridStep
                var want = Math.round((backend.selX + 60) / g) * g
                var dx = want - backend.selX + 1.5 / canvas.scale
                tool.mode = 1; tool.dragging = true
                backend.updateMove(dx, 37, false)
                console.log("snapcheck grid=" + g + " asked dx=" + dx + " got dx=" + backend.mvDx
                            + " guideX=" + backend.guideX + " hasGuideX=" + backend.hasGuideX)
                tool.applyOverlay()
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("drag", function() {
                    backend.commitMove(backend.mvDx, backend.mvDy)
                    tool.dragging = false; tool.mode = -1
                    tool.finishing = backend.busy
                    if (!backend.busy) canvas.clearOverlay()
                })
            } else if (stage === 3) {
                if (!idle() || canvas.overlayActive) return
                var gg = backend.gridStep
                console.log("snapcheck after drop: selX=" + backend.selX + " selX/grid=" + (backend.selX / gg)
                            + " selY/grid=" + (backend.selY / gg) + " hasGuideX=" + backend.hasGuideX)
                stage = 4
                save("", null)
            }
        }

        // Draw a rectangle, an ellipse and a line, then undo them all.
        function drawScript() {
            var W = canvas.width, H = canvas.height
            function wx(f) { return canvas.worldX(W * f) }
            function wy(f) { return canvas.worldY(H * f) }
            if (!idle()) return
            if (stage === 0) {
                stage = 1
                save("before", null, true)
            } else if (stage === 1) {
                // Show the preview of an ellipse being dragged out.
                root.activeTool = 1
                tool.mode = 3; tool.dragging = true
                backend.updatePreview(1, wx(0.55), wy(0.2), wx(0.8), wy(0.45), 0)
                stage = 2
            } else if (stage === 2) {
                stage = 3
                save("preview", function() { tool.mode = -1; tool.dragging = false })
            } else if (stage === 3) {
                backend.createShape(0, wx(0.1), wy(0.1), wx(0.3), wy(0.3), 0)
                backend.createShape(1, wx(0.55), wy(0.2), wx(0.8), wy(0.45), 0)
                backend.createShape(2, wx(0.1), wy(0.6), wx(0.5), wy(0.9), 0)
                root.activeTool = -1
                stage = 4
            } else if (stage === 4) {
                stage = 5
                save("drawn", function() { backend.undo(); backend.undo(); backend.undo() })
            } else if (stage === 5) {
                stage = 6
                save("undone", null)
            }
        }

        // "1" or "move" drags the selection; "scale" and "rotate" use the handles.
        function dragScript() {
            var kind = backend.screenshotDrag()
            if (kind === "draw") { drawScript(); return }
            if (kind === "snap") { snapScript(); return }
            if (kind === "fit") { fitScript(); return }
            if (kind === "file") { fileScript(); return }
            if (kind === "style") { styleScript(); return }
            if (kind === "layers") { layersScript(); return }
            if (kind === "pen") { penScript(); return }
            if (kind === "node") { nodeScript(); return }
            if (kind === "text") { textScript(); return }
            if (kind === "textsel") { textselScript(); return }
            if (kind === "corners") { cornersScript(); return }
            if (kind === "arrange") { arrangeScript(); return }
            if (kind === "topath") { topathScript(); return }
            if (kind === "nodeadd") { nodeaddScript(); return }
            if (kind === "group") { groupScript(); return }
            if (kind === "fade") { fadeScript(); return }
            if (kind === "dock") { dockScript(); return }
            if (kind === "tab") { tabScript(); return }
            if (kind === "size") { sizeScript(); return }
            if (kind === "toolopts") { toolOptsScript(); return }
            if (kind === "steady") { steadyScript(); return }
            if (kind === "bool") { boolScript(); return }
            if (kind === "paths") { pathsScript(); return }
            if (kind === "svg") { svgScript(); return }
            if (kind === "png") { pngScript(); return }
            if (kind === "pdf") { pdfScript(); return }
            if (kind === "clip") { clipScript(); return }
            if (kind === "clipcopy") { clipCopyScript(); return }
            if (kind === "clippaste") { clipPasteScript(); return }
            if (kind === "pinch") { pinchScript(); return }
            if (kind === "import") { importScript(); return }
            if (kind === "pdfimport") { pdfImportScript(); return }
            var xform = kind === "scale" || kind === "rotate"
            if (stage === 0) {                       // wait for the first full render, then select
                quiet = idle() ? quiet + 1 : 0
                if (quiet < 3) return
                backend.marquee(canvas.worldX(canvas.width * 0.25), canvas.worldY(canvas.height * 0.25),
                                canvas.worldX(canvas.width * 0.55), canvas.worldY(canvas.height * 0.6), false, false)
                stage = 1
            } else if (stage === 1) {
                stage = 2
                save("", function() { backend.beginMove() })
            } else if (stage === 2) {                // overlay ready and tiles under it re-rendered
                if (!idle() || !canvas.overlayActive) return
                tool.dragging = true
                if (xform) {
                    var x0 = backend.selX, y0 = backend.selY, w = backend.selW, h = backend.selH
                    tool.mode = 2
                    if (kind === "scale") {
                        tool.handle = 4              // SE corner, dragged out by half the box
                        backend.updateTransform(4, x0 + w, y0 + h, x0 + 1.5 * w, y0 + 1.5 * h, 0)
                    } else {
                        tool.handle = 8              // rotate handle, swept 30 degrees clockwise
                        var cx = x0 + w / 2, cy = y0 + h / 2
                        var fx = cx, fy = y0 - tool.worldGap()
                        var t = Math.PI / 6
                        var dx = fx - cx, dy = fy - cy
                        backend.updateTransform(8, fx, fy,
                                                cx + dx * Math.cos(t) - dy * Math.sin(t),
                                                cy + dx * Math.sin(t) + dy * Math.cos(t), 0)
                    }
                } else {
                    tool.mode = 1
                    tool.startX = 0; tool.startY = 0; tool.curX = 220; tool.curY = 140
                }
                tool.applyOverlay()
                stage = 3
            } else if (stage === 3) {
                stage = 4
                save("drag", function() {
                    if (xform) backend.commitTransform()
                    else backend.commitMove(220 / canvas.scale, 140 / canvas.scale)
                    tool.finishing = backend.busy
                    if (!backend.busy) canvas.clearOverlay()
                    tool.dragging = false
                    tool.mode = -1
                })
            } else if (stage === 4) {
                if (!idle() || canvas.overlayActive) return
                stage = 5
                save("moved", function() { backend.undo() })
            } else if (stage === 5) {
                if (!idle()) return
                stage = 6
                save("undo", null)
            }
        }
    }

    // `ZARA_SELFTEST=1`: scripted pan, zoom and window resizes while recording frame
    // intervals; prints a report and quits. Frame interval ~16.7 ms means no UI stall.
    FrameAnimation {
        id: selftest
        running: backend.selfTest()
        property real t: 0
        property var frames: ({ pan: [], zoom: [], resize: [] })
        property int zoomTick: 0
        property int resizeTick: 0
        onTriggered: {
            var dt = frameTime * 1000
            t += frameTime
            var phase = t < 3 ? "pan" : (t < 7 ? "zoom" : "resize")
            if (t > 1) frames[phase].push(dt)   // skip start-up
            if (phase === "pan") {
                canvas.panBy(8 * Math.cos(t * 2), 5 * Math.sin(t * 1.3))
            } else if (phase === "zoom") {
                if (Math.floor(t * 5) !== zoomTick) {      // 5 zoom steps per second
                    zoomTick = Math.floor(t * 5)
                    var dir = (zoomTick % 16) < 8 ? 1 : -1
                    canvas.zoomAt(dir, canvas.width / 2, canvas.height / 2)
                }
            } else if (t < 9.5) {
                if (Math.floor(t * 4) !== resizeTick) {    // resize 4 times a second
                    resizeTick = Math.floor(t * 4)
                    root.width = (resizeTick % 2) ? 1000 : 1280
                    root.height = (resizeTick % 2) ? 640 : 800
                }
            } else {
                running = false
                report()
                Qt.quit()
            }
        }
        function pct(a, p) {
            var s = a.slice().sort(function(x, y) { return x - y })
            return s.length ? s[Math.floor((s.length - 1) * p)] : 0
        }
        function report() {
            for (var k in frames) {
                var a = frames[k]
                console.log("selftest " + k + ": frames=" + a.length + " p50=" + pct(a, 0.5).toFixed(1)
                    + "ms p95=" + pct(a, 0.95).toFixed(1) + "ms p99=" + pct(a, 0.99).toFixed(1)
                    + "ms max=" + pct(a, 1).toFixed(1) + "ms")
            }
            console.log("selftest " + backend.stats())
        }
    }

    Component.onCompleted: {
                backend.attachCanvas(canvas)
        canvas.setView(3000 * canvas.dpr - canvas.width * canvas.dpr / 2,
                       2000 * canvas.dpr - canvas.height * canvas.dpr / 2, 0)
        backend.loadDemo(10000)
    }
}
