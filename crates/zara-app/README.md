# zara-app

Qt 6 Qt Quick shell (M1). The UI is QML; the backend is Rust via `cxx-qt`; the
canvas is a small C++ `QQuickItem` (`cpp/tilecanvas.*`) because `cxx-qt` cannot
override `updatePaintNode`. Tiles render on the worker pool, and finished tiles
are handed to the canvas zero-copy as scene-graph textures.

## Build

Needs Qt 6 (tested with 6.8) with `qmake6` on `PATH`, plus `cmake` and a C++
compiler. On Debian: `qt6-base-dev qt6-declarative-dev cmake` and the
`qml6-module-*` packages (QtQuick, Controls, Window, Layouts, Templates).

```bash
cargo run --release -p zara-app
```

## Controls

| Input | Action |
|---|---|
| Left click | Select the object under the cursor (empty space clears) |
| Shift + click | Add or remove the object from the selection |
| Left drag on empty space | Rubber band: select objects fully inside |
| Alt + rubber band | Select anything the band touches (the band turns green) |
| Shift + rubber band | Add to the current selection instead of replacing it |
| Left drag on a selected object | Move the selection (one undo step) |
| Drag a corner or edge handle | Scale the selection about the opposite handle |
| Shift + scale drag | Keep proportions |
| Alt + scale drag | Scale about the centre |
| Drag the circle above the box | Rotate about the centre |
| Shift + rotate drag | Snap to 15 degree steps |
| Delete / Backspace | Delete the selection |
| Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y | Undo, redo |
| Ctrl+A, Escape | Select all, clear selection |
| Ctrl+N / Ctrl+O / Ctrl+S / Ctrl+Shift+S | New, open, save, save as (File menu). Files are Zara documents (`.zara`, JSON). Saving writes beside the target and renames, so a failure never leaves a half-written file. The title shows `*` when there are unsaved changes, and New, Open and closing the window ask first. |
| V, R, E, L (or the tool bar) | Select, rectangle, ellipse and line tool; Escape returns to Select |
| Drag with a shape tool | Draw a shape on the top layer and select it (one undo step) |
| Shift + shape drag | Square, circle, or a line snapped to 45 degrees |
| Grab a handle with a shape tool | The selection's scale and rotate handles work under the rectangle, ellipse and line tools too, so a shape just drawn can be adjusted without switching to Select. A drag anywhere else still draws a new shape. |
| Corner radius | The **Rectangle** section of the side panel (shown with the rectangle tool or a rectangle selected) rounds the selected rectangles and sets the radius for ones drawn next; the preview while drawing is rounded too. The radius is capped at half the shorter side. Changing it by dragging the spin box is one undo step. |
| Node tool: add and cut | With the Node tool, double-click a path's line to add a node there and select it; Alt-click still adds one and grabs it to drag. A node added on a straight edge starts smooth: a handle line and grip on each side, along the edge, so the shape does not change and there is something to drag out (circles are smooth nodes, squares corners). The selected node's smooth/corner state switches with C or the panel's button under Path operations. Right-click a node for Break at Node and Delete Node; right-click the line for Add Node Here or Add Node and Break Here (cuts the path at the new node). Double-clicking a path with the Select tool switches to the Node tool on it. After Convert to Path the Node tool comes up on the converted shape. A cut leaves the node at both ends; each step is its own undo step. |
| Grouping | Ctrl+G groups the selected objects (Object menu, or the Group button under Path operations); Ctrl+Shift+G ungroups. The group takes the topmost member's place, members keep their order, and nothing moves on the page even when they come from different groups or layers. A set of objects has one group: grouping what already is exactly one group's contents does nothing (so no group is wrapped around the same set twice), nor does grouping a single object. Ungrouping puts the members in the group's place with its transform folded in, and selects them; a group with a clipping outline is left alone, since dissolving it would change what shows. One undo step each. Clicking a member selects the whole group, and moving, scaling and rotating treat it as one object. |
| Tool dock | The tools float in a rounded dock over the canvas (it never resizes the canvas, so showing, hiding or moving it costs no re-rendering): Select, Rectangle, Ellipse, Line, Pen, Node, Text, Hand and Zoom, with the same single-letter keys as before (shown in each tooltip). Icons grow slightly under the pointer and the active tool is lit. **View > Toolbar position** puts it on the left (the default), right, top or bottom; the choice is kept between sessions (in `~/.config/Zara/Zara.conf`, or under `XDG_CONFIG_HOME`). |
| Hide the interface | **Tab** hides or shows the tool dock, the side panel, the snap buttons and the menu bar together (GIMP-style); the canvas takes the whole window and tool keys still work. Tab stays an ordinary key while text is being typed (on the canvas or in a number box). **F11** toggles fullscreen. Both are also in the View menu. Each hide or show slides and fades in about 150 ms; the canvas itself is resized once, not per frame, so there is no re-rendering during the animation. |
| Transparency | The Transparency section of the side panel, for the selected objects (a group's shapes each get it). **None / Flat / Linear / Radial** buttons: *Flat* is one slider, the same over the whole shape. *Linear* has Start and End sliders and an Angle slider (0 runs left to right, 90 top to bottom, in 5 degree steps). *Radial* has Centre and Edge sliders and fades along the ellipse that fits the shape, so a wide shape gets a wide ellipse. Values are percentages: 0 is solid, 100 is invisible. The bar under the sliders previews the fade (dark where solid), and **Swap** exchanges the two values. It is one setting for the whole shape, so a stroke does not show the fill through it where they overlap, and the gradients are laid over the shape's own box, so they turn and scale with it and with its group. Switching kind keeps what carries over (Flat to Linear starts at the flat value and fades the other way, Linear and Radial keep their values). A slider drag is one undo step, as is each button. Exports: PNG and the clipboard picture follow the canvas, SVG uses `opacity` or a `<mask>`, PDF a transparency group or a luminosity soft mask. |
| Stacking order | Object menu, with the selection: Ctrl+F bring to front, Ctrl+B send to back, Ctrl+Shift+F one step forward, Ctrl+Shift+B one step backward. Objects move only among their own siblings (a shape inside a group stays in the group; a group moves as one object), several selected objects keep their order relative to each other and a selected block moves together, and "already there" does nothing and adds no undo step. One undo step each. Layers keep their own up/down buttons in the Layers panel. |
| Radius handle | A selected rectangle shows a white circle with a yellow ring on its top edge (same size and stroke as the corner handles), a fixed distance beyond where the corner arc ends. Drag it along the top edge to set the radius: 0 at the left, the largest radius (half the shorter side) at the middle. It follows rotation and scale, hides on rectangles too small on screen to grab it apart from the scale handles, works under the Select and shape tools, and is one undo step per drag. The panel box and the handle stay in sync. |
| Resizing rectangles and ellipses | Dragging a scale handle on a rectangle or ellipse changes its size, not its scale: the corner radius and the border width keep their size, so changing proportions never stretches them. Gradients still stretch with the shape, and the radius only shrinks when the shape gets too small for it. The picture is live while you drag (the shape is edited each frame, one undo step; Esc or a second finger takes it back). Rotating, moving, other shapes, groups and anything inside a rotated rectangle's skewed frame still scale as before. |
| Alt + shape drag | Draw from the centre |
| Grid snap button or G | Snap to a grid (shown while on); spacing doubles as you zoom out so lines stay at least 8 px apart |
| Object snap button or S | Snap to the edges and centres of visible objects (on by default); pink guides show what a drag locked onto |
| Hold Ctrl while dragging | Bypass snapping for that drag |
| H or hold Space | Hand tool: drag with the left button to pan |
| Z | Zoom tool: click zooms in one octave about the cursor, Alt+click zooms out, drag a box to zoom to it |
| Ctrl++ / Ctrl+- | Zoom in or out about the centre of the window |
| Ctrl+0 / Ctrl+1 / Ctrl+2 | Fit everything / 100% / zoom to the selection |
| Arrow keys | Nudge the selection by 1 unit (Shift: 10); each press is one undo step |
| Side panel (right) | Collapsible sections; the `»` button folds the whole panel to a strip. **Properties** edits the selection's fill and stroke: tick boxes turn them on or off, a swatch opens an HSV colour picker (colour square, hue, alpha, hex field), and the width box sets stroke width. A run of changes from one drag is a single undo step. **Layers** lists layers topmost first: click one to make it the layer new shapes go on, double-click to rename, the circle toggles visibility, and the buttons add, reorder and delete (everything is undoable). |
| Text (T) | Click to start point text, drag for area text that wraps at the dragged width; nothing is created until you type the first character, so clicking and leaving changes nothing. Typing, deleting and pasting are one undo step per run; moving the caret starts a new run. Keys: arrows (Ctrl: by word), Home/End (Ctrl: whole text), Up/Down keep the column, Shift extends the selection, Ctrl+A/C/X/V, Enter for a new line, Esc to finish. Click or drag inside text to place the caret or select; double-click text with the Select tool to edit it. The **Text** section of the side panel sets family (installed fonts), size, bold, italic, alignment and line height for the text being edited, else for the selected text, and for text you create next; the colour is the fill. Object > Convert to Path turns text into outlines. |
| Pen (P) | Click adds a corner anchor, click-drag pulls out mirrored Bézier handles. Click the first anchor (it turns green) to close; Enter or switching tool finishes an open path; Backspace removes the last anchor; Esc discards. Closed paths get a fill and outline, open ones a stroke. |
| Node (A) | Click a path to edit its nodes. Drag an anchor (it takes its handles along) or a handle; on a smooth anchor the opposite handle turns to stay in line, and Alt drags one handle on its own. Alt+click on a segment splits it with a new anchor. C turns the selected anchor between smooth (circle) and corner (square). Delete or Backspace removes the selected anchor. Each drag is one undo step. Only paths are editable; rectangles and ellipses need converting first. |
| Path operations | With two or more shapes selected: **Union**, **Subtract** (the bottom shape minus the others), **Intersect** and **Exclude**, from the panel or the Object menu. Groups count as their contents. The result is one path with the bottom shape's style, in its place in the stacking order, and is selected; one undo restores the originals. If nothing would be left, nothing changes and the panel says so. |
| Convert to path | **Ctrl+Shift+C**, or Object menu or panel. Rectangles and ellipses (also inside groups) become ordinary paths with the same look, place and style, so the node tool can edit them. |
| Reverse direction | Object menu or panel. Reverses every selected path; a closed path keeps its first anchor. |
| Join | **Ctrl+J**. Several open paths are chained end to end, starting from the bottom one, each time taking the path whose end is nearest, reversing it if needed. Ends on the same point merge (keeping the outer handles); a gap is bridged with a straight segment. One open path with three or more anchors closes itself. The result takes the bottom path's style. |
| Break | Node tool: select an anchor and press **Ctrl+Shift+K** (or use the panel). An open path splits in two there, the second half becoming a new path just above; a closed path opens at that anchor. The ends of an open path can't be cut. |
| Cut, Copy, Paste, Paste in Place, Duplicate | **Ctrl+X / Ctrl+C / Ctrl+V / Ctrl+Shift+V / Ctrl+D**, or the Edit menu. Copy puts four formats on the system clipboard at once: Zara's own objects (pasting them back is exact, with fresh ids), SVG (`image/svg+xml`, and the same SVG as plain text), and a transparent PNG at up to 2x (at most 4096 px on a side), so other programs can take what suits them. Paste uses Zara's objects if present, otherwise SVG (a vector format, or SVG text copied from a browser or editor). A bitmap-only clipboard is reported, not pasted (placing bitmaps comes with M4b). Each paste lands on the active layer, selected, in one undo step, and steps 10 units down and right so copies do not hide each other; after a cut the first paste is exactly in place, and Paste in Place never moves. Duplicate copies next to the original without touching the clipboard. Very large copies (over 200,000 objects for SVG, 20,000 for PNG) skip those formats and keep Zara's own. |
| Import SVG | **Ctrl+I**, or File menu. Adds the drawing as one group on the active layer, centred in the view, selected, in one undo step. Anything that could not be reproduced exactly (masks, filters, patterns, GIF or WebP images, ...) is listed in a dialog afterwards. The supported subset is documented in `crates/zara-interop/README.md`. |
| Import PDF | **Ctrl+Shift+I**, or File menu. A one-page PDF goes straight in; with several pages a picker asks which to take (each becomes a group, side by side). Placed like an SVG import: one group, centred in the view, selected, one undo step, with a dialog for anything not reproduced exactly (blend modes, complex soft masks, tiling patterns, mesh shadings). Details in `crates/zara-interop/README.md`. |
| Export as PNG | **Ctrl+Shift+P**, or File menu. Choose the resolution (96/192/300/600 dpi or any value up to 4800), a transparent background, and "Selection only"; the dialog shows the resulting pixel size before you pick a file. The document is not touched. |
| Export as PDF | **Ctrl+Shift+D**, or File menu. One page of true vector artwork sized to the drawing (96 px = 1 inch), with fills, strokes, dashes, gradients and transparency. The document is not touched. |
| Export as SVG | **Ctrl+Shift+E**, or File menu. Writes the visible document as SVG 1.1: layers as Inkscape layers, groups, `rect`, `ellipse`/`circle` and `path` elements, styles as presentation attributes, gradients shared in `<defs>`. Hidden layers, groups and objects are left out. The canvas is the drawing's bounds (strokes included) in document units, so the `viewBox` can start away from 0,0. Exporting does not change the document's name or modified state. |
| Touch: two fingers | Pinch to zoom and drag to pan, both at once, about the midpoint between the fingers (also touchpad pinch). Zoom moves in the same quarter-octave steps as the wheel. A finger that had already started a tool action (a move, a shape, a pen click, a node drag) stops it cleanly when the second finger lands. One finger works like the mouse with the current tool; use the hand tool (H) to pan with one finger. |
| Middle drag | Pan |
| Scroll | Zoom (4 steps per octave, about the cursor) |

Alt+drag is claimed by some window managers for moving windows; if yours does, change
the binding in `qml/main.qml`.

 While tiles for a
new zoom level render, tiles from the two most recent levels are drawn scaled underneath,
so zooming shows a soft image straight away rather than blank space.

## Debug environment variables

| Variable | Effect |
| --- | --- |
| `ZARA_SELFTEST=1` | Scripted pan, zoom and window resizes; prints frame-interval percentiles and the longest backend GUI-thread times, then quits. |
| `ZARA_SCREENSHOT=file.png` | Saves the canvas once all tiles are rendered, then quits. |
| `ZARA_SHOT_ZOOM=n` | With `ZARA_SCREENSHOT`: after the first full render, zoom `n` steps about the centre and save the next frame. |
| `ZARA_SHOT_DRAG=move\|scale\|rotate` | With `ZARA_SCREENSHOT` (`1` means `move`): select a region, start a drag, drop it, then undo. Saves `file.png` (selected), `file-drag.png` (mid-drag), `file-moved.png` and `file-undo.png`. `scale` drags the south-east handle out by half the box, `rotate` sweeps the rotation handle 30 degrees. `pinch` injects real touch events through QtTest (one frame per tick): spread, squeeze with drift, two-finger pan, a one-finger drag, and a pinch that interrupts a drag. `import` imports `testdata/import-sample.svg` (copy it to `target/<screenshot name>-src.svg` first) and checks placement, selection, the notes, an unreadable file and a single undo. `png` exports a small document at several resolutions, transparent and selection-only (output goes to `target/<screenshot name>-*.png`), and tries a bad path and a bad dpi. `clip` copies, pastes (repeated, in place, after a cut), duplicates and pastes SVG text, each undone, and refuses bad input; `clipcopy` and `clippaste` run as two separate instances on a real display (`QT_QPA_PLATFORM=xcb`; start `clipcopy` first, it holds the clipboard for 14 s) to check the formats really cross processes. `pdf` exports a small document, tries an empty document and a bad path, and leaves the document state alone (check the result with `pdfinfo` / `pdftoppm`). `svg` exports a small document to `<screenshot name>.svg` and checks the state is untouched and a bad path reports an error. `paths` runs convert, join, reverse and break (undoing each, and checking the refusals). `bool` draws an ellipse and a rectangle, runs all four operations (undoing each) and checks the refusals. `node` draws a path with the pen, then drags a corner, splits an edge, smooths the new anchor, drags its handle and deletes a corner, and undoes all six edits. `pen` draws a path with a corner, a smooth anchor and a closing click, then undoes it. `layers` adds a layer, draws on it, hides and shows the demo layer, reorders and renames, then undoes all six edits and compares frames. `style` recolours the selection with a 25-step slider-like run plus stroke changes, undoes it in three steps and captures the panel (`file-panel.png`). `file` saves the document, edits and undoes (checking the unsaved-changes flag), starts a new document, tries to open missing and non-Zara files, and reopens the saved one (`file-before.png` and `file-after.png` must be identical). `fit` zooms to the selection, then to everything, then to 100%, logging where the content lands. `snap` drags a selection to 1.5 px off a grid line and logs whether it lands exactly on it. `draw` previews an ellipse, creates a rectangle, an ellipse and a line, then undoes them (`file-before.png`, `-preview`, `-drawn`, `-undone`). |
| `ZARA_DELAY_MS=n` | Slow every tile down by `n` ms, to make the scaled zoom preview visible. |
| `ZARA_THREADS=N` | Render worker count (default: cores - 1). |
| `QT_QPA_PLATFORM=xcb` | Use X11. The Wayland platform has hung in this environment. |
| `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software` | Headless run for the self-test; works when the session is locked. |

A locked or hidden window is throttled by Qt to about 1 frame per second, so
frame-interval numbers from the self-test are only meaningful with a visible window
or on the offscreen platform.
