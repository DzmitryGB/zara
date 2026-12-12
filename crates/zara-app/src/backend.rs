//! The Qt-facing backend: owns the document, the tile pool and the tile
//! bookkeeping; hands finished tiles to the C++ `TileCanvas`.

use core::ffi::c_void;
use core::pin::Pin;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use cxx_qt::{CxxQtThread, CxxQtType, Threading};
use zara_doc::boolean::BoolOp;
use zara_doc::handles::{self, DragOpts, Handle};
use zara_doc::kurbo::{Affine, Point, Rect as KRect};
use zara_doc::nodes::{NodeHit, NodePath, NodeRef, Side};
use zara_doc::snap::{self, SnapConfig, Snapped};
use zara_doc::textsession::TextSession;
use zara_doc::tools::{self, ShapeOpts, ShapeTool};
use zara_doc::{
    build_scene, scene_object, Command, DocError, Editor, Kind, Node, ObjId, Paint, PressAction,
    RectMode, Selection, Stroke, Style, SubTree, Transparency, TransparencyMode,
};
use zara_render::{
    Cancelled, Generation, Renderer, Scene, TileBuf, TileCache, TileKey, TilePool, TileRequest,
    Token, VelloCpuRenderer, TILE_SIZE,
};
use zara_text::edit::Key as TextKey;
use zara_text::{Align, TextStyle};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qrectf.h");
        type QRectF = cxx_qt_lib::QRectF;
    }

    unsafe extern "C++" {
        include!("tilecanvas.h");
        fn zara_register_types();
        unsafe fn zara_canvas_set_tile(
            canvas: *mut QObject,
            zoom: i32,
            x: i32,
            y: i32,
            rgba: *const u8,
            owner: *mut u8,
        );
        unsafe fn zara_canvas_clear(canvas: *mut QObject);
        unsafe fn zara_canvas_set_overlay_tile(
            canvas: *mut QObject,
            x: i32,
            y: i32,
            rgba: *const u8,
            owner: *mut u8,
        );
        unsafe fn zara_canvas_clear_overlay(canvas: *mut QObject);
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(bool, busy)]
        #[qproperty(i32, object_count, cxx_name = "objectCount")]
        #[qproperty(i32, selection_count, cxx_name = "selectionCount")]
        #[qproperty(f64, sel_x, cxx_name = "selX")]
        #[qproperty(f64, sel_y, cxx_name = "selY")]
        #[qproperty(f64, sel_w, cxx_name = "selW")]
        #[qproperty(f64, sel_h, cxx_name = "selH")]
        // The size of what the selection draws, without strokes: what the width and height boxes show.
        #[qproperty(f64, geom_w, cxx_name = "geomW")]
        #[qproperty(f64, geom_h, cxx_name = "geomH")]
        // The one selected object's angle in degrees, and whether there is exactly one.
        #[qproperty(f64, geom_angle, cxx_name = "geomAngle")]
        #[qproperty(bool, angle_ok, cxx_name = "angleOk")]
        #[qproperty(f64, xf_a, cxx_name = "xfA")]
        #[qproperty(f64, xf_b, cxx_name = "xfB")]
        #[qproperty(f64, xf_c, cxx_name = "xfC")]
        #[qproperty(f64, xf_d, cxx_name = "xfD")]
        #[qproperty(f64, xf_e, cxx_name = "xfE")]
        #[qproperty(f64, xf_f, cxx_name = "xfF")]
        #[qproperty(f64, pv_x0, cxx_name = "pvX0")]
        #[qproperty(f64, pv_y0, cxx_name = "pvY0")]
        #[qproperty(f64, pv_x1, cxx_name = "pvX1")]
        #[qproperty(f64, pv_y1, cxx_name = "pvY1")]
        /// Layers, topmost first, as JSON: `[{"id", "name", "visible", "count", "active"}]`.
        /// The pen path being drawn as SVG path data in world coordinates, including the
        /// rubber-band segment to the cursor. Empty when no path is open.
        /// The path under the node tool as JSON, in world coordinates:
        /// `{"subs": [{"closed": bool, "a": [[x, y, inX, inY, outX, outY, smooth], ...]}],
        /// "sel": [subpath, index] | null}`. Empty when the node tool has no path.
        #[qproperty(QString, nodes_json, cxx_name = "nodesJson")]
        #[qproperty(bool, node_selected, cxx_name = "nodeSelected")]
        #[qproperty(bool, node_smooth, cxx_name = "nodeSmooth")]
        #[qproperty(QString, pen_svg, cxx_name = "penSvg")]
        /// Its anchors for drawing markers: `[[x, y, inX, inY, outX, outY], ...]` (absolute).
        #[qproperty(QString, pen_anchors, cxx_name = "penAnchors")]
        #[qproperty(bool, pen_closable, cxx_name = "penClosable")]
        /// Text being edited: whether a session is open, and its frame, selection and caret
        /// as SVG path data in world space.
        /// Rectangle corner radius: of the first selected rectangle (else the radius new ones
        /// get), the radius new rectangles get, and whether the selection holds a rectangle.
        #[qproperty(f64, corner_radius, cxx_name = "cornerRadius")]
        #[qproperty(f64, new_corner_radius, cxx_name = "newCornerRadius")]
        #[qproperty(bool, rect_selected, cxx_name = "rectSelected")]
        /// A scale drag is editing rectangles or ellipses live (no stretched overlay): their
        /// corner radius and border must keep their size, which a bitmap cannot show.
        #[qproperty(bool, live_resize, cxx_name = "liveResize")]
        #[qproperty(bool, text_editing, cxx_name = "textEditing")]
        #[qproperty(QString, text_frame, cxx_name = "textFrame")]
        #[qproperty(QString, text_selection, cxx_name = "textSelection")]
        #[qproperty(QString, text_caret, cxx_name = "textCaret")]
        /// The style of the text being edited, else of the selected text, else of new text:
        /// `{family, size, weight, italic, align, lineHeight, letterSpacing}`.
        #[qproperty(QString, text_style, cxx_name = "textStyle")]
        #[qproperty(QString, layers_json, cxx_name = "layersJson")]
        #[qproperty(QString, style_fill, cxx_name = "styleFill")]
        #[qproperty(bool, style_fill_on, cxx_name = "styleFillOn")]
        #[qproperty(QString, style_stroke, cxx_name = "styleStroke")]
        #[qproperty(bool, style_stroke_on, cxx_name = "styleStrokeOn")]
        #[qproperty(f64, style_stroke_width, cxx_name = "styleStrokeWidth")]
        /// The selection's transparency as the panel shows it: the kind (0 none, 1 flat,
        /// 2 linear, 3 radial), the first and last values and the linear angle, the values as
        /// percentages (0 solid, 100 invisible).
        #[qproperty(i32, transparency_mode, cxx_name = "transparencyMode")]
        #[qproperty(f64, transparency_start, cxx_name = "transparencyStart")]
        #[qproperty(f64, transparency_end, cxx_name = "transparencyEnd")]
        #[qproperty(f64, transparency_angle, cxx_name = "transparencyAngle")]
        #[qproperty(QString, file_path, cxx_name = "filePath")]
        #[qproperty(QString, import_notes, cxx_name = "importNotes")]
        #[qproperty(bool, modified)]
        #[qproperty(bool, snap_grid, cxx_name = "snapGrid")]
        #[qproperty(bool, snap_objects, cxx_name = "snapObjects")]
        #[qproperty(f64, grid_step, cxx_name = "gridStep")]
        #[qproperty(bool, has_guide_x, cxx_name = "hasGuideX")]
        #[qproperty(bool, has_guide_y, cxx_name = "hasGuideY")]
        #[qproperty(f64, guide_x, cxx_name = "guideX")]
        #[qproperty(f64, guide_y, cxx_name = "guideY")]
        #[qproperty(f64, mv_dx, cxx_name = "mvDx")]
        #[qproperty(f64, mv_dy, cxx_name = "mvDy")]
        #[qproperty(bool, can_undo, cxx_name = "canUndo")]
        #[qproperty(bool, can_redo, cxx_name = "canRedo")]
        type Backend = super::BackendRust;

        #[qinvokable]
        #[cxx_name = "attachCanvas"]
        unsafe fn attach_canvas(self: Pin<&mut Backend>, canvas: *mut QObject);

        #[qinvokable]
        #[cxx_name = "loadDemo"]
        fn load_demo(self: Pin<&mut Backend>, objects: i32);

        #[qinvokable]
        #[cxx_name = "updateView"]
        fn update_view(
            self: Pin<&mut Backend>,
            width: f64,
            height: f64,
            pan_x: f64,
            pan_y: f64,
            zoom_index: i32,
            dpr: f64,
        );

        #[qinvokable]
        fn pump(self: Pin<&mut Backend>);

        /// Mouse press at a world point. Returns 1 = drag moves the selection,
        /// 2 = shift-click removed an object, 0 = drag draws a rubber band.
        #[qinvokable]
        fn press(self: Pin<&mut Backend>, x: f64, y: f64, tol: f64, shift: bool) -> i32;

        #[qinvokable]
        fn marquee(
            self: Pin<&mut Backend>,
            x0: f64,
            y0: f64,
            x1: f64,
            y1: f64,
            touch: bool,
            additive: bool,
        );

        #[qinvokable]
        #[cxx_name = "selectAll"]
        fn select_all(self: Pin<&mut Backend>);

        #[qinvokable]
        #[cxx_name = "clearSelection"]
        fn clear_selection(self: Pin<&mut Backend>);

        /// Start dragging the selection: renders it into the overlay layer and
        /// re-renders the tiles underneath without it.
        #[qinvokable]
        #[cxx_name = "beginMove"]
        fn begin_move(self: Pin<&mut Backend>);

        /// Finish the drag, moving the selection by a world-space delta (one undo step).
        #[qinvokable]
        #[cxx_name = "commitMove"]
        fn commit_move(self: Pin<&mut Backend>, dx: f64, dy: f64);

        /// The transform handle under a world point: 0-7 scale (NW N NE E SE S SW W),
        /// 8 rotate, -1 none. `tol` and `gap` are in world units.
        #[qinvokable]
        #[cxx_name = "hitHandle"]
        fn hit_handle(self: &Backend, x: f64, y: f64, tol: f64, gap: f64) -> i32;

        /// During a handle drag (after `beginMove`): set the transform for dragging
        /// `handle` from one world point to another. `flags`: 1 = constrain (keep
        /// proportions, snap rotation), 2 = scale from the centre. Publishes the result
        /// as `xfA`..`xfF`.
        #[qinvokable]
        #[cxx_name = "updateTransform"]
        fn update_transform(
            self: Pin<&mut Backend>,
            handle: i32,
            from_x: f64,
            from_y: f64,
            to_x: f64,
            to_y: f64,
            flags: i32,
        );

        /// Finish a handle drag, applying the current transform (one undo step).
        #[qinvokable]
        #[cxx_name = "commitTransform"]
        fn commit_transform(self: Pin<&mut Backend>);

        /// Shape tool preview: where a drag of `tool` (0 rectangle, 1 ellipse, 2 line)
        /// from one world point to another would land, published as `pvX0`..`pvY1`
        /// (the box for closed shapes, the end points for a line). `flags` as for
        /// `updateTransform`.
        #[qinvokable]
        #[cxx_name = "updatePreview"]
        fn update_preview(
            self: Pin<&mut Backend>,
            tool: i32,
            x0: f64,
            y0: f64,
            x1: f64,
            y1: f64,
            flags: i32,
        );

        /// Create the shape that dragging `tool` from one world point to another
        /// describes, on the active layer, and select it. One undo step.
        #[qinvokable]
        #[cxx_name = "createShape"]
        fn create_shape(
            self: Pin<&mut Backend>,
            tool: i32,
            x0: f64,
            y0: f64,
            x1: f64,
            y1: f64,
            flags: i32,
        );

        /// During a move drag: the world-space drag so far; publishes the snapped
        /// delta as `mvDx`, `mvDy` (and the guides it snapped to). `bypass` skips snapping.
        #[qinvokable]
        #[cxx_name = "updateMove"]
        fn update_move(self: Pin<&mut Backend>, dx: f64, dy: f64, bypass: bool);

        /// Move the selection by a world-space amount as one undo step (arrow keys).
        #[qinvokable]
        fn nudge(self: Pin<&mut Backend>, dx: f64, dy: f64);

        /// World-space bounds of everything in the document (empty if there is nothing).
        #[qinvokable]
        #[cxx_name = "contentBounds"]
        fn content_bounds(self: &Backend) -> QRectF;

        /// Properties panel: set the fill colour ("#RRGGBB" or "#AARRGGBB") of the
        /// selection, or remove the fill (`on` false). Edits made in a row (a colour
        /// slider drag) undo as one step.
        #[qinvokable]
        #[cxx_name = "setFill"]
        fn set_fill(self: Pin<&mut Backend>, color: &QString, on: bool);

        #[qinvokable]
        #[cxx_name = "setStroke"]
        fn set_stroke(self: Pin<&mut Backend>, color: &QString, on: bool);

        #[qinvokable]
        #[cxx_name = "setStrokeWidth"]
        fn set_stroke_width(self: Pin<&mut Backend>, width: f64);

        /// Transparency of the selected shapes. `applyTransparencyMode` takes 0 none, 1 flat,
        /// 2 linear, 3 radial and keeps what carries over; the others set one value, in percent,
        /// on each shape (a slider drag is one undo step). `swapTransparency` exchanges a
        /// gradient's start and end.
        #[qinvokable]
        #[cxx_name = "applyTransparencyMode"]
        fn set_transparency_mode_to(self: Pin<&mut Backend>, mode: i32);

        #[qinvokable]
        #[cxx_name = "applyTransparencyStart"]
        fn set_transparency_start_to(self: Pin<&mut Backend>, percent: f64);

        #[qinvokable]
        #[cxx_name = "applyTransparencyEnd"]
        fn set_transparency_end_to(self: Pin<&mut Backend>, percent: f64);

        #[qinvokable]
        #[cxx_name = "applyTransparencyAngle"]
        fn set_transparency_angle_to(self: Pin<&mut Backend>, degrees: f64);

        #[qinvokable]
        #[cxx_name = "swapTransparency"]
        fn swap_transparency(self: Pin<&mut Backend>);

        /// Pen tool. `penPress` adds an anchor (or closes the path when `x, y` is on the
        /// first anchor, returning true when that finished it); `penDrag` pulls out the
        /// new anchor's handles; `penRelease` ends the drag; `penHover` moves the
        /// rubber-band preview; `penFinish` commits an open path; `penCancel` discards it;
        /// `penBackspace` removes the last anchor.
        #[qinvokable]
        #[cxx_name = "penPress"]
        fn pen_press(self: Pin<&mut Backend>, x: f64, y: f64, tol: f64) -> bool;

        #[qinvokable]
        #[cxx_name = "penDrag"]
        fn pen_drag(self: Pin<&mut Backend>, x: f64, y: f64);

        #[qinvokable]
        #[cxx_name = "penRelease"]
        fn pen_release(self: Pin<&mut Backend>);

        #[qinvokable]
        #[cxx_name = "penHover"]
        fn pen_hover(self: Pin<&mut Backend>, x: f64, y: f64, tol: f64);

        #[qinvokable]
        #[cxx_name = "penFinish"]
        fn pen_finish(self: Pin<&mut Backend>);

        #[qinvokable]
        #[cxx_name = "penCancel"]
        fn pen_cancel(self: Pin<&mut Backend>);

        #[qinvokable]
        #[cxx_name = "penBackspace"]
        fn pen_backspace(self: Pin<&mut Backend>);

        /// Combine the selected shapes into one: 0 union, 1 subtract (the bottom shape minus
        /// the others), 2 intersect, 3 exclude. Returns 0 on success, 1 if fewer than two
        /// shapes are selected, 2 if nothing would be left, 3 for anything else (the
        /// document is untouched in every failure).
        #[qinvokable]
        #[cxx_name = "booleanOp"]
        fn boolean_op(self: Pin<&mut Backend>, op: i32) -> i32;

        /// Group the selected objects (a new group takes the topmost one's place, nothing
        /// moves on the page) and select the group. Returns 0 on success, 1 if there is
        /// nothing to group (fewer than two objects, or they already are one group's contents),
        /// 3 for anything else.
        #[qinvokable]
        #[cxx_name = "groupSelection"]
        fn group_selection(self: Pin<&mut Backend>) -> i32;

        /// Dissolve the selected groups, selecting their members. Groups with a clipping
        /// outline are left alone. Returns 0 on success, 1 if there is no group to dissolve.
        #[qinvokable]
        #[cxx_name = "ungroupSelection"]
        fn ungroup_selection(self: Pin<&mut Backend>) -> i32;

        /// Restack the selection: 0 to front, 1 forward one step, 2 backward one step, 3 to back.
        /// Returns 0 on success, 1 if it is already there (or nothing arrangeable is selected),
        /// 3 for anything else.
        #[qinvokable]
        fn arrange(self: Pin<&mut Backend>, how: i32) -> i32;

        /// Reverse the direction of the selected paths. Returns 0 on success, 1 if no path
        /// is selected, 3 for anything else.
        #[qinvokable]
        #[cxx_name = "reversePaths"]
        fn reverse_paths(self: Pin<&mut Backend>) -> i32;

        /// Turn the selected rectangles and ellipses into paths. Same return codes.
        #[qinvokable]
        #[cxx_name = "objectsToPaths"]
        fn objects_to_paths(self: Pin<&mut Backend>) -> i32;

        /// Join the selected open paths into one (one path closes itself). Returns 0 on
        /// success, 1 if the selection is not made of open paths, 3 for anything else.
        #[qinvokable]
        #[cxx_name = "joinPaths"]
        fn join_paths(self: Pin<&mut Backend>) -> i32;

        /// Node tool: cut the path at the selected anchor. Returns 0 on success, 1 if no
        /// anchor is selected or it is an end of an open path, 3 for anything else.
        #[qinvokable]
        #[cxx_name = "breakAtNode"]
        fn break_at_node(self: Pin<&mut Backend>) -> i32;

        /// Node tool. `nodePress` returns what it grabbed: 1 an anchor, 2 a handle, 3 a new
        /// anchor inserted on a segment (Alt held in `flags`), 4 a path selected for
        /// editing, 0 nothing. `nodeDrag` then moves the grabbed anchor or handle (Alt in
        /// `flags` drags one handle of a smooth anchor on its own); `nodeRelease` ends it.
        #[qinvokable]
        #[cxx_name = "nodePress"]
        fn node_press(self: Pin<&mut Backend>, x: f64, y: f64, tol: f64, flags: i32) -> i32;

        #[qinvokable]
        #[cxx_name = "nodeDrag"]
        fn node_drag(self: Pin<&mut Backend>, x: f64, y: f64, flags: i32);

        #[qinvokable]
        #[cxx_name = "nodeRelease"]
        fn node_release(self: Pin<&mut Backend>);

        /// Delete the selected anchor.
        #[qinvokable]
        #[cxx_name = "nodeDelete"]
        fn node_delete(self: Pin<&mut Backend>);

        /// Turn the selected anchor from smooth to corner or back.
        #[qinvokable]
        #[cxx_name = "nodeToggleSmooth"]
        fn node_toggle_smooth(self: Pin<&mut Backend>);

        /// Leave node editing (the node tool was deselected).
        #[qinvokable]
        #[cxx_name = "nodeExit"]
        fn node_exit(self: Pin<&mut Backend>);

        /// The node tool was chosen: if one path is selected, edit its nodes right away.
        #[qinvokable]
        #[cxx_name = "nodeEnter"]
        fn node_enter(self: Pin<&mut Backend>);

        /// Node tool, double-click: add an anchor on the edited path's line at this point and
        /// select it. Returns 1 if added, 0 if the point is not on the line (or is on an
        /// existing anchor or handle).
        #[qinvokable]
        #[cxx_name = "nodeAddAt"]
        fn node_add_at(self: Pin<&mut Backend>, x: f64, y: f64, tol: f64) -> i32;

        /// Node tool, right-click: what is under the point. Returns 1 for an anchor (now
        /// selected), 2 for a point on the path's line, 0 for anything else.
        #[qinvokable]
        #[cxx_name = "nodeContext"]
        fn node_context(self: Pin<&mut Backend>, x: f64, y: f64, tol: f64) -> i32;

        /// Add an anchor on the line at this point and cut the path there, as `nodeAddAt`
        /// followed by `breakAtNode`. Returns 0 on success, 1 if the point is not on the line.
        #[qinvokable]
        #[cxx_name = "nodeBreakAt"]
        fn node_break_at(self: Pin<&mut Backend>, x: f64, y: f64, tol: f64) -> i32;

        /// Text tool, mouse down. Returns 1 when it landed on text (now being edited, caret
        /// placed) and 2 when it starts new text (finished by `textEnd`).
        #[qinvokable]
        #[cxx_name = "textPress"]
        fn text_press(self: Pin<&mut Backend>, x: f64, y: f64, tol: f64, flags: i32) -> i32;

        /// Text tool, mouse moved with the button down: extends the selection, or sizes the
        /// box of new area text.
        #[qinvokable]
        #[cxx_name = "textDrag"]
        fn text_drag(self: Pin<&mut Backend>, x: f64, y: f64);

        /// Text tool, mouse up after `textPress` returned 2. A drag makes area text of that
        /// width, a click point text at the click.
        #[qinvokable]
        #[cxx_name = "textEnd"]
        fn text_end(self: Pin<&mut Backend>, x: f64, y: f64, dragged: bool);

        /// Start editing the text object at a point (a double click). False if none is there.
        #[qinvokable]
        #[cxx_name = "textBeginAt"]
        fn text_begin_at(self: Pin<&mut Backend>, x: f64, y: f64, tol: f64) -> bool;

        /// A key for the text being edited. `kind`: 0 insert `text`, 1 backspace, 2 delete,
        /// 3 left, 4 right, 5 word left, 6 word right, 7 up, 8 down, 9 line start, 10 line
        /// end, 11 text start, 12 text end, 13 enter, 14 select all, 15 finish. `flags`: 1 =
        /// Shift (extend the selection).
        #[qinvokable]
        #[cxx_name = "textKey"]
        fn text_key(self: Pin<&mut Backend>, kind: i32, text: &QString, flags: i32) -> bool;

        /// The selected characters of the text being edited.
        #[qinvokable]
        #[cxx_name = "textSelectedText"]
        fn text_selected_text(self: &Backend) -> QString;

        /// Close the editing session.
        #[qinvokable]
        #[cxx_name = "textExit"]
        fn text_exit(self: Pin<&mut Backend>);

        /// Change the style of the text being edited, else of the selected text, and the
        /// style new text starts with. `json` holds only the fields to change.
        #[qinvokable]
        #[cxx_name = "textSetStyle"]
        fn text_set_style(self: Pin<&mut Backend>, json: &QString);

        /// Round the corners of the selected rectangles, and of rectangles drawn from now on.
        /// Resize the selection so what it draws (without strokes) is `w` by `h`, keeping its
        /// top-left corner. One undo step; a bad size changes nothing. Returns false if nothing
        /// was changed (so the caller can put the old numbers back in its boxes).
        #[qinvokable]
        #[cxx_name = "applySelectionSize"]
        fn apply_selection_size(self: Pin<&mut Backend>, w: f64, h: f64) -> bool;
        #[qinvokable]
        #[cxx_name = "applySelectionAngle"]
        fn apply_selection_angle(self: Pin<&mut Backend>, degrees: f64) -> bool;

        #[qinvokable]
        #[cxx_name = "applyCornerRadius"]
        fn apply_corner_radius(self: Pin<&mut Backend>, radius: f64);

        /// Where the selected rectangle's corner-radius handle is, as `[x, y]` in world space
        /// (`""` when the selection is not exactly one rectangle, or it is too small on
        /// screen). `scale` is screen pixels per world unit.
        #[qinvokable]
        #[cxx_name = "radiusHandle"]
        fn radius_handle(self: &Backend, scale: f64) -> QString;

        /// Is world point (x, y) on the radius handle?
        #[qinvokable]
        #[cxx_name = "radiusHandleHit"]
        fn radius_handle_hit(self: &Backend, x: f64, y: f64, scale: f64) -> bool;

        /// Start, continue and end a drag of the radius handle. The drag is one undo step.
        #[qinvokable]
        #[cxx_name = "radiusBegin"]
        fn radius_begin(self: Pin<&mut Backend>);

        #[qinvokable]
        #[cxx_name = "radiusDrag"]
        fn radius_drag(self: Pin<&mut Backend>, x: f64, y: f64, scale: f64);

        #[qinvokable]
        #[cxx_name = "radiusEnd"]
        fn radius_end(self: Pin<&mut Backend>);

        /// Installed font families, as a JSON array of names.
        #[qinvokable]
        #[cxx_name = "fontFamilies"]
        fn font_families(self: &Backend) -> QString;

        /// Add an empty layer on top and make it the layer new shapes go on.
        #[qinvokable]
        #[cxx_name = "addLayer"]
        fn add_layer(self: Pin<&mut Backend>);

        /// Delete a layer and everything on it (the last layer can't be deleted).
        #[qinvokable]
        #[cxx_name = "deleteLayer"]
        fn delete_layer(self: Pin<&mut Backend>, id: i64);

        #[qinvokable]
        #[cxx_name = "setLayerVisible"]
        fn set_layer_visible(self: Pin<&mut Backend>, id: i64, visible: bool);

        #[qinvokable]
        #[cxx_name = "renameLayer"]
        fn rename_layer(self: Pin<&mut Backend>, id: i64, name: &QString);

        /// Move a layer up (`delta` > 0) or down in the paint order.
        #[qinvokable]
        #[cxx_name = "moveLayer"]
        fn move_layer(self: Pin<&mut Backend>, id: i64, delta: i32);

        /// Choose the layer new shapes are drawn on.
        #[qinvokable]
        #[cxx_name = "setActiveLayer"]
        fn set_active_layer(self: Pin<&mut Backend>, id: i64);

        /// Start an empty document.
        #[qinvokable]
        #[cxx_name = "newDocument"]
        fn new_document(self: Pin<&mut Backend>);

        /// Open a document file. Returns an error message, or an empty string on success.
        #[qinvokable]
        #[cxx_name = "openFile"]
        fn open_file(self: Pin<&mut Backend>, path: &QString) -> QString;

        /// Save the document to `path`. Returns an error message, or an empty string on success.
        #[qinvokable]
        #[cxx_name = "saveFile"]
        fn save_file(self: Pin<&mut Backend>, path: &QString) -> QString;

        /// Snapshot the selection for the clipboard. Returns how many top-level objects it
        /// holds (0 = nothing to copy). `cut` makes the next paste land in place.
        #[qinvokable]
        #[cxx_name = "prepareCopy"]
        fn prepare_copy(self: Pin<&mut Backend>, cut: bool) -> i32;

        /// The prepared snapshot in each clipboard format: Zara's own (JSON), SVG, and a
        /// base64 PNG. SVG and PNG are empty when the snapshot is too big to be worth it.
        #[qinvokable]
        #[cxx_name = "clipZara"]
        fn clip_zara(self: &Backend) -> QString;
        #[qinvokable]
        #[cxx_name = "clipSvg"]
        fn clip_svg(self: &Backend) -> QString;
        #[qinvokable]
        #[cxx_name = "clipPng"]
        fn clip_png(self: &Backend) -> QString;

        /// Paste Zara objects (the clipboard's JSON) on top of the active layer, selected.
        /// Plain pastes step 10 units down and right each time; `in_place` does not move them.
        /// Returns an error message or "".
        #[qinvokable]
        fn paste(self: Pin<&mut Backend>, zara: &QString, in_place: bool) -> QString;

        /// Paste SVG text like File > Import SVG. Returns an error message or "".
        #[qinvokable]
        #[cxx_name = "pasteSvg"]
        fn paste_svg(self: Pin<&mut Backend>, svg: &QString) -> QString;

        /// Duplicate the selection, 10 units down and right, next to the original.
        #[qinvokable]
        fn duplicate(self: Pin<&mut Backend>) -> i32;

        /// Import an SVG file as a group at the centre of the view, on the active layer.
        /// Returns an error message, or an empty string on success. `importNotes` then holds
        /// what could not be imported exactly (one per line, empty if all was reproduced).
        #[qinvokable]
        #[cxx_name = "importSvg"]
        fn import_svg(self: Pin<&mut Backend>, path: &QString) -> QString;

        /// List the pages of a PDF: one "W x H" line (document pixels) per page, or a line
        /// starting with "error:" if the file cannot be read.
        #[qinvokable]
        #[cxx_name = "pdfPageInfo"]
        fn pdf_page_info(self: Pin<&mut Backend>, path: &QString) -> QString;

        /// Import pages of a PDF as one group at the centre of the view. `pages` is a
        /// comma-separated list of 1-based page numbers (empty = the first). Returns an error
        /// message or an empty string; `importNotes` then holds what could not be imported.
        #[qinvokable]
        #[cxx_name = "importPdf"]
        fn import_pdf(self: Pin<&mut Backend>, path: &QString, pages: &QString) -> QString;

        /// The size an PNG export would have, as "W x H px" (or an explanation why it can't be
        /// exported). `dpi` is dots per inch (96 = one pixel per unit).
        #[qinvokable]
        #[cxx_name = "pngSize"]
        fn png_size(self: &Backend, dpi: f64, selection_only: bool) -> QString;

        /// Export the document (or just the area of the selection) as a PNG. Returns an error
        /// message, or an empty string on success. The document is unchanged.
        #[qinvokable]
        #[cxx_name = "exportPng"]
        fn export_png(
            self: Pin<&mut Backend>,
            path: &QString,
            dpi: f64,
            transparent: bool,
            selection_only: bool,
        ) -> QString;

        /// Export the visible document as a one-page vector PDF. Returns an error message, or an
        /// empty string on success. The document is unchanged.
        #[qinvokable]
        #[cxx_name = "exportPdf"]
        fn export_pdf(self: Pin<&mut Backend>, path: &QString) -> QString;

        /// Export the visible document as SVG to `path`. Returns an error message, or an empty
        /// string on success. The document, its file name and its modified state are unchanged.
        #[qinvokable]
        #[cxx_name = "exportSvg"]
        fn export_svg(self: Pin<&mut Backend>, path: &QString) -> QString;

        #[qinvokable]
        #[cxx_name = "clearGuides"]
        fn clear_guides(self: Pin<&mut Backend>);

        #[qinvokable]
        #[cxx_name = "deleteSelection"]
        fn delete_selection(self: Pin<&mut Backend>);

        #[qinvokable]
        fn undo(self: Pin<&mut Backend>);

        #[qinvokable]
        fn redo(self: Pin<&mut Backend>);

        #[qinvokable]
        #[cxx_name = "screenshotPath"]
        fn screenshot_path(self: &Backend) -> QString;

        #[qinvokable]
        #[cxx_name = "selfTest"]
        fn self_test(self: &Backend) -> bool;

        #[qinvokable]
        fn stats(self: &Backend) -> QString;

        #[qinvokable]
        #[cxx_name = "screenshotZoom"]
        fn screenshot_zoom(self: &Backend) -> i32;

        #[qinvokable]
        #[cxx_name = "screenshotDrag"]
        fn screenshot_drag(self: &Backend) -> QString;
    }

    impl cxx_qt::Threading for Backend {}
}

use cxx_qt_lib::{QRectF, QString};
use qobject::QObject;

/// Longest time the backend held the GUI thread, in nanoseconds (for the self-test).
static MAX_UPDATE_VIEW_NS: AtomicU64 = AtomicU64::new(0);
static MAX_PUMP_NS: AtomicU64 = AtomicU64::new(0);
static MAX_SCENE_BUILD_NS: AtomicU64 = AtomicU64::new(0);
static MAX_TILES_PER_PUMP: AtomicU64 = AtomicU64::new(0);

const WORLD_W: f64 = 6000.0;
const WORLD_H: f64 = 4000.0;

/// Hand a tile to the canvas without copying: the canvas keeps a reference to the
/// pixels and releases it through [`zara_release_tile`].
///
/// # Safety
/// `canvas` must be a live `TileCanvas` (or null-checked by the caller).
unsafe fn give_tile(canvas: *mut QObject, key: TileKey, tile: &Arc<TileBuf>) {
    let owner = Arc::into_raw(tile.clone());
    unsafe {
        qobject::zara_canvas_set_tile(
            canvas,
            key.zoom_level,
            key.x,
            key.y,
            (*owner).rgba.as_ptr(),
            owner as *mut u8,
        )
    };
}

/// Like [`give_tile`], for the drag overlay layer.
///
/// # Safety
/// `canvas` must be a live `TileCanvas`.
unsafe fn give_overlay_tile(canvas: *mut QObject, key: TileKey, tile: &Arc<TileBuf>) {
    let owner = Arc::into_raw(tile.clone());
    unsafe {
        qobject::zara_canvas_set_overlay_tile(
            canvas,
            key.x,
            key.y,
            (*owner).rgba.as_ptr(),
            owner as *mut u8,
        )
    };
}

/// Called by the canvas when it is done with a tile's pixels.
///
/// # Safety
/// `owner` must come from the `Arc::into_raw` in [`give_tile`], released exactly once.
#[no_mangle]
pub unsafe extern "C" fn zara_release_tile(owner: *mut c_void) {
    drop(unsafe { Arc::from_raw(owner as *const TileBuf) });
}

/// Test-only renderer that sleeps before each tile (`ZARA_DELAY_MS`).
struct SlowRenderer(VelloCpuRenderer, std::time::Duration);

impl Renderer for SlowRenderer {
    fn name(&self) -> &'static str {
        "vello_cpu (slowed)"
    }

    fn render_tile(
        &mut self,
        scene: &Scene,
        req: &TileRequest,
        token: &Token,
        out: &mut TileBuf,
    ) -> Result<(), Cancelled> {
        std::thread::sleep(self.1);
        self.0.render_tile(scene, req, token, out)
    }
}

/// World units -> device pixels, 4 zoom levels per octave.
/// "#RRGGBB" or "#AARRGGBB" (what QML colours print as) to RGBA bytes.
fn parse_color(s: &str) -> Option<[u8; 4]> {
    let h = s.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match h.len() {
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(2)?, byte(4)?, byte(6)?, byte(0)?]),
        _ => None,
    }
}

/// RGBA bytes as "#RRGGBB", or "#AARRGGBB" when not opaque.
fn color_string(c: [u8; 4]) -> String {
    if c[3] == 255 {
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", c[3], c[0], c[1], c[2])
    }
}

/// Copies of more objects than this are put on the clipboard as Zara objects only: turning
/// them into SVG or PNG would stall the copy for little gain.
const CLIP_SVG_LIMIT: usize = 200_000;
const CLIP_PNG_LIMIT: usize = 20_000;

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn level_scale(zi: i32) -> f32 {
    2f32.powf(zi as f32 / 4.0)
}

pub struct BackendRust {
    busy: bool,
    object_count: i32,
    selection_count: i32,
    sel_x: f64,
    sel_y: f64,
    sel_w: f64,
    sel_h: f64,
    geom_w: f64,
    geom_h: f64,
    geom_angle: f64,
    angle_ok: bool,
    pv_x0: f64,
    pv_y0: f64,
    pv_x1: f64,
    pv_y1: f64,
    nodes_json: QString,
    node_selected: bool,
    node_smooth: bool,
    /// The path the node tool is editing, its selected anchor, and what a drag grabbed.
    node_obj: Option<zara_doc::ObjId>,
    node_sel: Option<NodeRef>,
    node_grab: Option<NodeGrab>,
    node_last: Point,
    pen_svg: QString,
    pen_anchors: QString,
    pen_closable: bool,
    corner_radius: f64,
    new_corner_radius: f64,
    rect_selected: bool,
    live_resize: bool,
    /// The selected shapes as they were when a live resize drag began, and whether it has
    /// edited the document yet.
    live: Option<Vec<Node>>,
    live_edited: bool,
    text_editing: bool,
    text_frame: QString,
    text_selection: QString,
    text_caret: QString,
    text_style: QString,
    /// The open text editing session, how the mouse went down (1 on text, 2 new text), where,
    /// and the style new text starts with.
    text: Option<TextSession>,
    text_mode: i32,
    text_press: Point,
    /// Presses on the text being edited: when the last one was, and how many in a row (a double
    /// click selects a word, a triple click all of it).
    text_click: Option<(Instant, Point)>,
    text_clicks: u32,
    text_default: TextStyle,
    /// The path being drawn with the pen, and the anchor whose handles a drag is pulling.
    pen: zara_doc::pen::PenPath,
    pen_dragging: Option<usize>,
    layers_json: QString,
    /// The layer new shapes go on; the top layer if unset or gone.
    active_layer: Option<zara_doc::ObjId>,
    style_fill: QString,
    style_fill_on: bool,
    style_stroke: QString,
    style_stroke_on: bool,
    style_stroke_width: f64,
    transparency_mode: i32,
    transparency_start: f64,
    transparency_end: f64,
    transparency_angle: f64,
    file_path: QString,
    import_notes: QString,
    /// The last thing copied, ready to be turned into clipboard formats.
    clip: Option<zara_doc::Clip>,
    /// Pastes since the last copy (-1 after a cut, so the first paste is in place).
    paste_step: i32,
    modified: bool,
    /// `Editor::state_id` when the document was last opened or saved.
    saved_state: u64,
    snap_grid: bool,
    snap_objects: bool,
    grid_step: f64,
    has_guide_x: bool,
    has_guide_y: bool,
    guide_x: f64,
    guide_y: f64,
    mv_dx: f64,
    mv_dy: f64,
    can_undo: bool,
    can_redo: bool,
    xf_a: f64,
    xf_b: f64,
    xf_c: f64,
    xf_d: f64,
    xf_e: f64,
    xf_f: f64,
    canvas: *mut QObject,
    editor: Option<Editor>,
    selection: Selection,
    /// The whole document as a render scene.
    full_scene: Option<Arc<Scene>>,
    /// Position of each object in `full_scene` (by id), for patching after an edit.
    full_index: HashMap<u64, usize>,
    /// `Document::structure_epoch` that `full_scene` reflects. A different value means
    /// objects were added, removed, reordered or shown or hidden, so patching is not
    /// enough and the scene is rebuilt.
    scene_epoch: u64,
    /// What background tiles render: the full scene, or the scene minus the selection while dragging.
    scene: Option<Arc<Scene>>,
    /// The selection alone, rendered into the overlay layer while dragging.
    overlay_scene: Option<Arc<Scene>>,
    move_active: bool,
    /// Selection bounds when the current drag began (the box the handles sit on).
    move_box: Option<KRect>,
    /// World-space transform of the current handle drag.
    xform: Affine,
    pool: Option<TilePool>,
    gen: Generation,
    cache: TileCache,
    /// Tiles the canvas currently holds (for the current view).
    delivered: HashSet<TileKey>,
    inflight: HashSet<TileKey>,
    zoom_key: i32,
    view: View,
}

/// `updateTransform` flags: keep proportions or snap angles / scale about the centre.
/// The key a number from the QML key handler stands for.
fn text_key_of(kind: i32, text: &str) -> Option<TextKey> {
    Some(match kind {
        0 => TextKey::Insert(text.to_string()),
        1 => TextKey::Backspace,
        2 => TextKey::Delete,
        3 => TextKey::Left,
        4 => TextKey::Right,
        5 => TextKey::WordLeft,
        6 => TextKey::WordRight,
        7 => TextKey::Up,
        8 => TextKey::Down,
        9 => TextKey::Home,
        10 => TextKey::End,
        11 => TextKey::TextStart,
        12 => TextKey::TextEnd,
        13 => TextKey::Enter,
        14 => TextKey::SelectAll,
        _ => return None,
    })
}

fn align_name(a: Align) -> &'static str {
    match a {
        Align::Start => "start",
        Align::Center => "center",
        Align::End => "end",
        Align::Justify => "justify",
    }
}

fn text_style_json(s: &TextStyle) -> String {
    serde_json::json!({
        "family": s.family,
        "size": s.size,
        "weight": s.weight,
        "italic": s.italic,
        "align": align_name(s.align),
        "lineHeight": s.line_height,
        "letterSpacing": s.letter_spacing,
    })
    .to_string()
}

/// Apply the fields present in `v` (a JSON object) to `s`; absent or malformed ones are left.
fn apply_style_change(s: &mut TextStyle, v: &serde_json::Value) {
    if let Some(f) = v.get("family").and_then(|x| x.as_str()) {
        s.family = f.to_string();
    }
    let num = |k: &str| v.get(k).and_then(|x| x.as_f64()).filter(|x| x.is_finite());
    if let Some(x) = num("size") {
        s.size = x.clamp(1.0, 2000.0);
    }
    if let Some(x) = num("weight") {
        s.weight = x.clamp(1.0, 1000.0) as f32;
    }
    if let Some(x) = num("lineHeight") {
        s.line_height = x.clamp(0.5, 5.0);
    }
    if let Some(x) = num("letterSpacing") {
        s.letter_spacing = x.clamp(-100.0, 500.0);
    }
    if let Some(b) = v.get("italic").and_then(|x| x.as_bool()) {
        s.italic = b;
    }
    if let Some(a) = v.get("align").and_then(|x| x.as_str()) {
        s.align = match a {
            "center" => Align::Center,
            "end" => Align::End,
            "justify" => Align::Justify,
            _ => Align::Start,
        };
    }
}

/// The radius handle sits this many screen pixels beyond the end of the corner arc, and is
/// grabbed within this many pixels.
/// Merge key of the edits one live resize drag makes.
const LIVE_RUN: u64 = 0x4C49_5645;
const RADIUS_GAP_PX: f64 = 16.0;
const RADIUS_TOL_PX: f64 = 8.0;

const FLAG_CONSTRAIN: i32 = 1;
const FLAG_FROM_CENTER: i32 = 2;
/// Skip snapping for this update (the user is holding the bypass key).
const FLAG_BYPASS: i32 = 4;

/// Snap attraction distance and the closest grid lines are allowed to get, in logical pixels.
const SNAP_TOLERANCE_PX: f64 = 6.0;
const GRID_MIN_PX: f64 = 8.0;
/// Base grid spacing in world units.
const GRID_SIZE: f64 = 10.0;

/// Overlay tiles share the tile pool but are keyed far away from real zoom keys.
const OVERLAY_KEY_OFFSET: i32 = 1_000_000_000;

fn is_overlay(key: &TileKey) -> bool {
    key.zoom_level > OVERLAY_KEY_OFFSET / 2
}

/// World-space rectangle covered by a tile key (background or overlay).
fn tile_world_rect(key: &TileKey) -> KRect {
    let zk = if is_overlay(key) {
        key.zoom_level - OVERLAY_KEY_OFFSET
    } else {
        key.zoom_level
    };
    let zi = (zk as f64 / 1000.0).round() as i32;
    let dpr = (zk - zi * 1000) as f64 / 100.0;
    let size = TILE_SIZE as f64 / (level_scale(zi) as f64 * dpr);
    KRect::new(
        key.x as f64 * size,
        key.y as f64 * size,
        (key.x + 1) as f64 * size,
        (key.y + 1) as f64 * size,
    )
}

/// What a node-tool drag has hold of.
#[derive(Clone, Copy)]
enum NodeGrab {
    Anchor(NodeRef),
    Handle(NodeRef, Side),
}

/// What the QML side shows about the document; applied through the property setters.
struct Snapshot {
    objects: i32,
    selected: i32,
    bounds: Option<KRect>,
    geom: Option<KRect>,
    angle: Option<f64>,
    can_undo: bool,
    can_redo: bool,
    modified: bool,
    style: Option<Style>,
    layers: String,
    nodes: (String, bool, bool),
    busy: bool,
}

#[derive(Default, Clone, Copy)]
struct View {
    width: f64,
    height: f64,
    pan_x: f64,
    pan_y: f64,
    zoom_index: i32,
    dpr: f64,
}

impl Default for BackendRust {
    fn default() -> Self {
        Self {
            busy: false,
            object_count: 0,
            selection_count: 0,
            sel_x: 0.0,
            sel_y: 0.0,
            sel_w: 0.0,
            sel_h: 0.0,
            geom_w: 0.0,
            geom_h: 0.0,
            geom_angle: 0.0,
            angle_ok: false,
            pv_x0: 0.0,
            pv_y0: 0.0,
            pv_x1: 0.0,
            pv_y1: 0.0,
            nodes_json: QString::default(),
            node_selected: false,
            node_smooth: false,
            node_obj: None,
            node_sel: None,
            node_grab: None,
            node_last: Point::ZERO,
            pen_svg: QString::default(),
            pen_anchors: QString::default(),
            pen_closable: false,
            corner_radius: 0.0,
            new_corner_radius: 0.0,
            rect_selected: false,
            live_resize: false,
            live: None,
            live_edited: false,
            text_editing: false,
            text_frame: QString::default(),
            text_selection: QString::default(),
            text_caret: QString::default(),
            text_style: QString::default(),
            text: None,
            text_mode: 0,
            text_press: Point::ZERO,
            text_click: None,
            text_clicks: 0,
            text_default: TextStyle::default(),
            pen: zara_doc::pen::PenPath::new(),
            pen_dragging: None,
            layers_json: QString::default(),
            active_layer: None,
            style_fill: QString::default(),
            style_fill_on: false,
            style_stroke: QString::default(),
            style_stroke_on: false,
            style_stroke_width: 1.0,
            transparency_mode: 0,
            transparency_start: 0.0,
            transparency_end: 0.0,
            transparency_angle: 0.0,
            file_path: QString::default(),
            import_notes: QString::default(),
            clip: None,
            paste_step: 0,
            modified: false,
            saved_state: 0,
            snap_grid: false,
            snap_objects: true,
            grid_step: 10.0,
            has_guide_x: false,
            has_guide_y: false,
            guide_x: 0.0,
            guide_y: 0.0,
            mv_dx: 0.0,
            mv_dy: 0.0,
            can_undo: false,
            can_redo: false,
            xf_a: 1.0,
            xf_b: 0.0,
            xf_c: 0.0,
            xf_d: 1.0,
            xf_e: 0.0,
            xf_f: 0.0,
            canvas: std::ptr::null_mut(),
            editor: None,
            selection: Selection::new(),
            full_scene: None,
            full_index: HashMap::new(),
            scene_epoch: 0,
            scene: None,
            overlay_scene: None,
            move_active: false,
            move_box: None,
            xform: Affine::IDENTITY,
            pool: None,
            gen: Generation::new(),
            cache: TileCache::new(256 * 1024 * 1024),
            delivered: HashSet::new(),
            inflight: HashSet::new(),
            zoom_key: 0,
            view: View::default(),
        }
    }
}

// The raw canvas pointer is only ever touched on the Qt GUI thread.
unsafe impl Send for BackendRust {}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self) -> f64 {
        (self.next() >> 40) as f64 / (1u64 << 24) as f64
    }
}

/// A random demo document: coloured rectangles and ellipses, some with gradients and outlines.
fn demo_document(n: usize) -> Editor {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let mut rng = Rng(0x2A5A_0001_BEEF_CAFE);
    let mut cmds = Vec::with_capacity(n);
    for i in 0..n {
        let id = ed.doc.alloc_id();
        let kind = if i % 2 == 0 {
            Kind::Rect {
                w: 8.0 + rng.f() * 70.0,
                h: 8.0 + rng.f() * 70.0,
                radius: rng.f() * 8.0,
            }
        } else {
            Kind::Ellipse {
                rx: 5.0 + rng.f() * 40.0,
                ry: 5.0 + rng.f() * 40.0,
            }
        };
        let c = [
            (rng.next() % 200) as u8 + 30,
            (rng.next() % 200) as u8 + 30,
            (rng.next() % 200) as u8 + 30,
            255,
        ];
        let fill = if i % 3 == 0 {
            Paint::Linear {
                transform: Affine::IDENTITY,
                p0: zara_doc::kurbo::Point::new(-20.0, -20.0),
                p1: zara_doc::kurbo::Point::new(60.0, 60.0),
                stops: vec![
                    zara_doc::GradientStop {
                        offset: 0.0,
                        color: c,
                    },
                    zara_doc::GradientStop {
                        offset: 1.0,
                        color: [c[2], c[0], c[1], 255],
                    },
                ],
            }
        } else {
            Paint::Solid(c)
        };
        let stroke = (i % 4 == 0).then(|| Stroke::solid([30, 30, 30, 255], 1.5));
        let node = Node::new(id, kind)
            .with_transform(
                Affine::translate((rng.f() * WORLD_W, rng.f() * WORLD_H))
                    * Affine::rotate(rng.f() * std::f64::consts::TAU),
            )
            .with_style(Style {
                fill: Some(fill),
                stroke,
                ..Default::default()
            });
        cmds.push(Command::Add {
            parent: Some(layer),
            index: i,
            subtree: SubTree::single(node),
        });
    }
    ed.exec(Command::Batch(cmds)).expect("build demo document");
    ed
}

impl BackendRust {
    fn snapshot(&self) -> Snapshot {
        let ed = self.editor.as_ref();
        Snapshot {
            objects: self
                .full_scene
                .as_ref()
                .map_or(0, |s| s.objects.len() as i32),
            selected: self.selection.len() as i32,
            bounds: ed.and_then(|e| self.selection.bounds(&e.doc)),
            geom: ed.and_then(|e| e.doc.geometry_bounds(self.selection.ids())),
            angle: ed.and_then(|e| e.doc.rotation_degrees(self.selection.ids())),
            can_undo: ed.is_some_and(|e| e.can_undo()),
            can_redo: ed.is_some_and(|e| e.can_redo()),
            modified: ed.is_some_and(|e| e.state_id() != self.saved_state),
            style: ed.and_then(|e| e.doc.first_style(self.selection.ids())),
            layers: ed.map_or_else(|| "[]".to_string(), |e| self.layers_json_for(e)),
            nodes: self.nodes_state(),
            busy: !self.inflight.is_empty(),
        }
    }

    /// Logical pixels per world unit at the current zoom.
    fn px_per_unit(&self) -> f64 {
        level_scale(self.view.zoom_index) as f64
    }

    /// The part of the document currently on screen, in world units.
    fn visible_world_rect(&self) -> KRect {
        let v = &self.view;
        let dev = (level_scale(v.zoom_index) as f64 * v.dpr).max(1e-9); // device px per world unit
        KRect::new(
            v.pan_x / dev,
            v.pan_y / dev,
            (v.pan_x + v.width) / dev,
            (v.pan_y + v.height) / dev,
        )
    }

    /// The snapping settings now in force; `bypass` turns snapping off for one update.
    fn snap_config(&self, bypass: bool) -> SnapConfig {
        if bypass {
            return SnapConfig::OFF;
        }
        let ppu = self.px_per_unit();
        SnapConfig {
            grid: self
                .snap_grid
                .then(|| snap::effective_grid(GRID_SIZE, ppu, GRID_MIN_PX)),
            objects: self.snap_objects,
            tol: SNAP_TOLERANCE_PX / ppu.max(1e-9),
            region: Some(self.visible_world_rect()),
        }
    }

    /// Ids of the shapes being dragged: they must not attract themselves.
    fn dragged_ids(&self) -> HashSet<zara_doc::ObjId> {
        self.editor
            .as_ref()
            .map(|e| self.selection.shape_ids(&e.doc).into_iter().collect())
            .unwrap_or_default()
    }

    /// Snap a point in world space (no exclusions).
    fn snap_world_point(&self, p: Point, bypass: bool) -> Snapped {
        match &self.editor {
            Some(ed) => snap::snap_point(&ed.doc, p, &self.snap_config(bypass), &HashSet::new()),
            None => Snapped::default(),
        }
    }

    /// Both ends of a shape drag after snapping, and the snap of the moving end.
    fn snapped_drag(
        &self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        bypass: bool,
    ) -> (Point, Point, Snapped) {
        let (a, b) = (Point::new(x0, y0), Point::new(x1, y1));
        let sa = self.snap_world_point(a, bypass);
        let sb = self.snap_world_point(b, bypass);
        (
            Point::new(a.x + sa.dx, a.y + sa.dy),
            Point::new(b.x + sb.dx, b.y + sb.dy),
            sb,
        )
    }

    /// Make `ed` the open document, dropping everything rendered for the old one.
    fn install_editor(&mut self, ed: Editor) {
        self.saved_state = ed.state_id();
        self.active_layer = None;
        self.editor = Some(ed);
        self.selection.clear();
        self.move_active = false;
        self.move_box = None;
        self.overlay_scene = None;
        self.rebuild_scene();
        self.gen.bump(); // abandon anything rendering for the old scene
        self.cache = TileCache::new(256 * 1024 * 1024);
        self.delivered.clear();
        self.inflight.clear();
        if !self.canvas.is_null() {
            unsafe {
                qobject::zara_canvas_clear(self.canvas);
                qobject::zara_canvas_clear_overlay(self.canvas);
            }
        }
        self.request_tiles();
    }

    /// The path the node tool edits, with its anchors and handles in world space, and the
    /// transform that maps them back. `None` if the object is gone, isn't a path, or its
    /// transform can't be inverted.
    fn node_world(&self, id: zara_doc::ObjId) -> Option<(NodePath, Affine)> {
        let ed = self.editor.as_ref()?;
        let Kind::Path(bez) = &ed.doc.node(id)?.kind else {
            return None;
        };
        let w = ed.doc.world_transform(id)?;
        (w.determinant().abs() > 1e-12).then(|| (NodePath::from_bezpath(bez).transformed(w), w))
    }

    /// Change the edited path through `f` (working in world space), as an undoable edit.
    /// `merge` folds a run of drag steps into one undo step. Returns whether `f` changed
    /// anything.
    fn edit_nodes(&mut self, merge: bool, f: impl FnOnce(&mut NodePath) -> bool) -> bool {
        let Some(id) = self.node_obj else {
            return false;
        };
        let Some((mut np, w)) = self.node_world(id) else {
            return false;
        };
        if !f(&mut np) {
            return false;
        }
        let local = np.transformed(w.inverse()).to_bezpath();
        let Some(ed) = self.editor.as_mut() else {
            return false;
        };
        let cmd = Command::SetKind {
            id,
            kind: Kind::Path(local),
        };
        let dirty = if merge {
            let key = 0x6e6f_6465_u64 ^ id.0.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            ed.exec_merging(cmd, key)
        } else {
            ed.seal();
            ed.exec(cmd)
        };
        let dirty = dirty.ok().flatten();
        self.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
        true
    }

    /// What the node tool shows: the path as JSON, whether an anchor is selected, and
    /// whether that anchor is smooth.
    fn nodes_state(&self) -> (String, bool, bool) {
        let none = (String::new(), false, false);
        let Some((np, _)) = self.node_obj.and_then(|id| self.node_world(id)) else {
            return none;
        };
        let sel = self.node_sel.filter(|n| np.anchor(*n).is_some());
        let subs: Vec<_> = np
            .subpaths
            .iter()
            .enumerate()
            .map(|(sub, sp)| {
                let anchors: Vec<_> = sp
                    .anchors
                    .iter()
                    .enumerate()
                    .map(|(idx, a)| {
                        let (i, o) = (a.control_in(), a.control_out());
                        serde_json::json!([
                            a.pos.x,
                            a.pos.y,
                            i.x,
                            i.y,
                            o.x,
                            o.y,
                            np.is_smooth(NodeRef { sub, idx })
                        ])
                    })
                    .collect();
                serde_json::json!({ "closed": sp.closed, "a": anchors })
            })
            .collect();
        let json = serde_json::json!({
            "subs": subs,
            "sel": sel.map(|n| [n.sub, n.idx]),
        });
        (
            json.to_string(),
            sel.is_some(),
            sel.is_some_and(|n| np.is_smooth(n)),
        )
    }

    /// Handle a press under the node tool; see `node_press` for the return value.
    /// Split the edited path's nearest segment (within `tol` of `p`) with a new smooth anchor that
    /// leaves the shape unchanged. One undo step. Returns the new anchor.
    fn insert_node_at(&mut self, p: Point, tol: f64) -> Option<NodeRef> {
        let (np, _) = self.node_obj.and_then(|id| self.node_world(id))?;
        let h = np.nearest_segment(p).filter(|h| h.distance <= tol)?;
        let mut added = None;
        self.edit_nodes(false, |np| {
            added = np.insert_at(h.sub, h.seg, h.t);
            // A node on a straight edge starts smooth: handles on both sides, along the edge, so
            // the shape does not change but there is something to drag out. (On a curve the new
            // node is smooth already.)
            if let Some(n) = added {
                if !np.is_smooth(n) {
                    np.set_smooth(n, true);
                }
            }
            added.is_some()
        });
        added
    }

    /// Cut the edited path at the selected anchor. 0 done, 1 nothing to cut there, 3 failed.
    fn break_selected(&mut self) -> i32 {
        let (Some(id), Some(n)) = (self.node_obj, self.node_sel) else {
            return 1;
        };
        let Some(ed) = self.editor.as_mut() else {
            return 3;
        };
        ed.seal();
        match ed.break_path(id, n) {
            Ok((_, dirty)) => {
                // Anchor numbering changed (a closed path is rotated), so drop the anchor.
                self.node_sel = None;
                self.node_grab = None;
                self.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
                0
            }
            Err(zara_doc::DocError::NothingToDo) => 1,
            Err(_) => 3,
        }
    }

    fn node_press_at(&mut self, p: Point, tol: f64, flags: i32) -> i32 {
        if let Some((np, _)) = self.node_obj.and_then(|id| self.node_world(id)) {
            match np.hit(p, tol) {
                Some(NodeHit::Handle(n, side)) => {
                    self.node_sel = Some(n);
                    self.node_grab = Some(NodeGrab::Handle(n, side));
                    return 2;
                }
                Some(NodeHit::Anchor(n)) => {
                    self.node_sel = Some(n);
                    self.node_grab = Some(NodeGrab::Anchor(n));
                    self.node_last = p;
                    return 1;
                }
                None => {}
            }
            // Alt on a segment splits it and grabs the new anchor.
            if flags & FLAG_FROM_CENTER != 0 {
                if let Some(n) = self.insert_node_at(p, tol) {
                    self.node_sel = Some(n);
                    self.node_grab = Some(NodeGrab::Anchor(n));
                    self.node_last = p;
                    return 3;
                }
            }
        }
        // Otherwise pick the object under the cursor.
        let hit = self
            .editor
            .as_ref()
            .and_then(|e| e.doc.hit_test(p, tol).map(|id| (id, e.doc.node(id))))
            .map(|(id, n)| (id, n.is_some_and(|n| matches!(n.kind, Kind::Path(_)))));
        self.node_sel = None;
        match hit {
            Some((id, is_path)) => {
                self.selection.set(&[id]);
                self.node_obj = is_path.then_some(id);
                if is_path {
                    4
                } else {
                    0
                }
            }
            None => {
                self.node_obj = None;
                self.selection.clear();
                0
            }
        }
    }

    /// The layer new shapes go on: the chosen one if it still exists, else the top layer.
    /// Put `clip` on top of `parent`, select it and repaint. Returns an error message or "".
    fn place_clip(
        &mut self,
        clip: &zara_doc::Clip,
        parent: zara_doc::ObjId,
        offset: f64,
    ) -> Result<usize, String> {
        let Some(ed) = self.editor.as_mut() else {
            return Err("Nothing to paste into".into());
        };
        ed.seal();
        let (roots, dirty) = ed
            .paste_clip(clip, parent, zara_doc::kurbo::Vec2::new(offset, offset))
            .map_err(|e| format!("Could not paste: {e:?}"))?;
        self.node_obj = None;
        self.node_sel = None;
        self.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
        self.rebuild_scene();
        self.selection.set(&roots);
        self.request_tiles();
        Ok(roots.len())
    }

    /// The centre of what is on screen, in document units.
    fn view_centre(&self) -> Point {
        let v = self.view;
        let k = f64::from(level_scale(v.zoom_index)) * v.dpr.max(1e-9);
        Point::new(
            (v.pan_x + v.width * 0.5) / k,
            (v.pan_y + v.height * 0.5) / k,
        )
    }

    fn target_layer(&self) -> Option<zara_doc::ObjId> {
        let ed = self.editor.as_ref()?;
        self.active_layer
            .filter(|l| ed.doc.roots().contains(l))
            .or_else(|| ed.doc.roots().last().copied())
    }

    /// The layers panel's data, topmost layer first.
    fn layers_json_for(&self, ed: &Editor) -> String {
        let active = self.target_layer();
        let rows: Vec<_> = ed
            .doc
            .layers()
            .into_iter()
            .rev()
            .map(|l| {
                serde_json::json!({
                    "id": l.id.0,
                    "name": l.name,
                    "visible": l.visible,
                    "count": l.count,
                    "active": Some(l.id) == active,
                })
            })
            .collect();
        serde_json::Value::Array(rows).to_string()
    }

    /// Run a layer edit. The paint order or visibility of whole layers can change, so the
    /// render scene is rebuilt rather than patched, and the selection is dropped.
    fn layer_edit(&mut self, f: impl FnOnce(&mut Editor) -> Option<Option<KRect>>) {
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        let Some(dirty) = f(ed) else { return };
        self.selection.clear();
        self.rebuild_scene();
        if let Some(d) = dirty {
            self.invalidate(d.inflate(2.0, 2.0));
        }
        self.request_tiles();
    }

    /// End any run of merged edits (the selection is changing, so the next style edit
    /// is a new undo step).
    fn seal_history(&mut self) {
        if let Some(ed) = self.editor.as_mut() {
            ed.seal();
        }
    }

    /// The style the text panel shows: of the text being edited, else of the first selected
    /// text, else the one new text starts with.
    fn current_text_style(&self) -> TextStyle {
        let Some(ed) = &self.editor else {
            return self.text_default.clone();
        };
        if let Some(s) = &self.text {
            return s.style(ed);
        }
        for id in self.selection.ids() {
            if let Some(Kind::Text { style, .. }) = ed.doc.node(*id).map(|n| &n.kind) {
                return style.clone();
            }
        }
        self.text_default.clone()
    }

    /// End the text session, if any. Text left with nothing in it is removed (see
    /// `TextSession::finish`), and the canvas and selection follow.
    fn end_text(&mut self) {
        let Some(mut session) = self.text.take() else {
            return;
        };
        self.text_click = None;
        self.text_clicks = 0;
        if let Some(ed) = self.editor.as_mut() {
            if let Some(d) = session.finish(ed) {
                self.after_edit(Some(d.inflate(4.0, 4.0)));
            }
        }
    }

    /// Count a press on the text being edited: 1 for a single click, 2 for a double, 3 for a
    /// triple (and it stays 3 after that). A press counts as part of the run when it comes soon
    /// after the last one and lands about where it did.
    fn count_text_click(&mut self, p: Point, tol: f64) -> u32 {
        let now = Instant::now();
        let again = matches!(self.text_click,
            Some((t, q)) if now.duration_since(t).as_millis() < 450 && (p - q).hypot() <= tol.max(1.0) * 2.0);
        self.text_clicks = if again {
            (self.text_clicks + 1).min(3)
        } else {
            1
        };
        self.text_click = Some((now, p));
        self.text_clicks
    }

    /// Start editing the text object `id`, caret at `at` (or the end), and select it.
    fn begin_text_edit(&mut self, id: ObjId, at: Option<Point>) -> bool {
        let Some(ed) = self.editor.as_mut() else {
            return false;
        };
        let Some(mut session) = TextSession::edit(ed, id) else {
            return false;
        };
        if let Some(p) = at {
            session.place_caret(ed, p, false);
        }
        self.end_text();
        self.text = Some(session);
        self.selection.set(&[id]);
        true
    }

    /// The one selected rectangle whose radius the on-canvas handle edits.
    fn radius_target(&self) -> Option<ObjId> {
        let ed = self.editor.as_ref()?;
        match self.selection.ids() {
            [id] if matches!(ed.doc.node(*id)?.kind, Kind::Rect { .. }) => Some(*id),
            _ => None,
        }
    }

    /// Is everything selected a rectangle or an ellipse (so a scale drag can resize it live)?
    fn live_eligible(&self) -> bool {
        let Some(ed) = &self.editor else {
            return false;
        };
        !self.selection.is_empty()
            && self.selection.ids().iter().all(|id| {
                matches!(
                    ed.doc.node(*id).map(|n| &n.kind),
                    Some(Kind::Rect { .. } | Kind::Ellipse { .. })
                )
            })
    }

    /// Switch a scale drag from the stretched overlay to editing the shapes themselves: show
    /// them again in the tiles, and remember what they looked like to start from each frame.
    fn start_live(&mut self) {
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        ed.seal();
        let originals = self
            .selection
            .ids()
            .iter()
            .filter_map(|id| ed.doc.node(*id).cloned())
            .collect();
        self.live = Some(originals);
        self.live_edited = false;
        self.move_active = false;
        self.overlay_scene = None;
        self.scene = self.full_scene.clone();
    }

    /// Apply the drag's current transform to the original shapes. Absolute, so frames do not
    /// pile up, and all of them are one undo step.
    fn apply_live(&mut self) {
        let xf = self.xform;
        if xf == Affine::IDENTITY && !self.live_edited {
            return;
        }
        let dirty = {
            let (Some(ed), Some(originals)) = (self.editor.as_mut(), self.live.as_ref()) else {
                return;
            };
            let cmd = ed.doc.transform_command_from(originals, xf);
            ed.exec_merging(cmd, LIVE_RUN).ok().flatten()
        };
        self.live_edited = true;
        if dirty.is_some() {
            self.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
        }
    }

    /// The text object under `p`, if the topmost thing there is text.
    fn text_at(&self, p: Point, tol: f64) -> Option<ObjId> {
        let ed = self.editor.as_ref()?;
        let id = ed.doc.hit_test(p, tol)?;
        matches!(ed.doc.node(id)?.kind, Kind::Text { .. }).then_some(id)
    }

    /// Rebuild the whole render scene from the document.
    fn rebuild_scene(&mut self) {
        let Some(ed) = &self.editor else { return };
        let t0 = Instant::now();
        let scene = build_scene(&ed.doc);
        self.full_index = scene
            .objects
            .iter()
            .enumerate()
            .map(|(i, o)| (o.id, i))
            .collect();
        self.scene_epoch = ed.doc.structure_epoch();
        MAX_SCENE_BUILD_NS.fetch_max(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
        self.set_full_scene(scene);
    }

    fn set_full_scene(&mut self, scene: Scene) {
        let scene = Arc::new(scene);
        self.full_scene = Some(scene.clone());
        if !self.move_active {
            self.scene = Some(scene);
        }
    }

    /// A new object was added on top of the last layer: append it to the render scene
    /// instead of rebuilding everything. Returns false if the scene needs a rebuild.
    fn append_to_scene(&mut self, id: zara_doc::ObjId) -> bool {
        let (Some(ed), Some(full)) = (&self.editor, self.full_scene.clone()) else {
            return false;
        };
        let on_top_layer = ed.doc.roots().last().is_some_and(|l| {
            ed.doc
                .node(*l)
                .is_some_and(|n| n.kind.children().last() == Some(&id))
        }) && ed.doc.node(id).and_then(|n| n.parent)
            == ed.doc.roots().last().copied();
        if !on_top_layer || ed.doc.structure_epoch() != self.scene_epoch + 1 {
            return false;
        }
        let mut objects = full.objects.clone();
        let list = Arc::make_mut(&mut objects);
        if let Some(o) = scene_object(&ed.doc, id) {
            self.full_index.insert(o.id, list.len());
            list.push(Arc::new(o));
        }
        self.scene_epoch = ed.doc.structure_epoch();
        self.set_full_scene(Scene {
            objects,
            hidden: Arc::default(),
        });
        true
    }

    /// Bring the render scene up to date after an edit. Edits that only change
    /// existing objects (move, restyle) patch just the shapes inside the dirty
    /// rectangle; adding or removing objects rebuilds everything.
    fn update_scene(&mut self, dirty: Option<KRect>) {
        let Some(ed) = &self.editor else { return };
        let (Some(full), Some(dirty)) = (self.full_scene.clone(), dirty) else {
            return self.rebuild_scene();
        };
        if ed.doc.structure_epoch() != self.scene_epoch {
            return self.rebuild_scene();
        }
        let t0 = Instant::now();
        let mut objects = full.objects.clone();
        let list = Arc::make_mut(&mut objects); // copies pointers only, never geometry
        for id in ed.doc.query_rect(dirty) {
            if let (Some(&i), Some(o)) = (self.full_index.get(&id.0), scene_object(&ed.doc, id)) {
                list[i] = Arc::new(o);
            }
        }
        MAX_SCENE_BUILD_NS.fetch_max(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
        self.set_full_scene(Scene {
            objects,
            hidden: Arc::default(),
        });
    }

    /// Forget every cached or in-flight tile that touches `rect` (world space), so it
    /// is rendered again from the current scene. The canvas keeps showing the old
    /// image until the replacement arrives, so nothing flashes.
    fn invalidate(&mut self, rect: KRect) {
        let hits = |k: &TileKey| {
            let t = tile_world_rect(k);
            t.x0 < rect.x1 && rect.x0 < t.x1 && t.y0 < rect.y1 && rect.y0 < t.y1
        };
        self.cache.retain(|k| !hits(k));
        self.delivered.retain(|k| !hits(k));
        // Anything still rendering may carry the old content.
        self.gen.bump();
        self.inflight.clear();
    }

    /// Request (or redeliver from cache) every tile the current view needs.
    fn request_tiles(&mut self) {
        let View {
            width,
            height,
            pan_x,
            pan_y,
            zoom_index,
            dpr,
        } = self.view;
        let (Some(scene), Some(pool)) = (self.scene.clone(), self.pool.as_ref()) else {
            return;
        };
        if width < 1.0 || height < 1.0 || self.canvas.is_null() {
            return;
        }
        let zoom_key = zoom_index * 1000 + (dpr * 100.0).round() as i32;
        if zoom_key != self.zoom_key {
            // New zoom or DPR: everything in flight is stale, and the canvas dropped its tiles.
            self.gen.bump();
            self.zoom_key = zoom_key;
            self.delivered.clear();
            self.inflight.clear();
        }
        let scale = level_scale(zoom_index) * dpr as f32;
        let ts = TILE_SIZE as f64;
        let tx0 = (pan_x / ts).floor() as i32;
        let tx1 = ((pan_x + width) / ts).floor() as i32;
        let ty0 = (pan_y / ts).floor() as i32;
        let ty1 = ((pan_y + height) / ts).floor() as i32;
        // Forget bookkeeping for tiles the canvas pruned (outside the view +-2 tiles).
        self.delivered
            .retain(|k| k.x >= tx0 - 2 && k.x <= tx1 + 2 && k.y >= ty0 - 2 && k.y <= ty1 + 2);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let key = TileKey {
                    zoom_level: zoom_key,
                    x: tx,
                    y: ty,
                };
                if self.delivered.contains(&key) || self.inflight.contains(&key) {
                    continue;
                }
                if let Some(tile) = self.cache.get(&key) {
                    unsafe { give_tile(self.canvas, key, &tile) };
                    self.delivered.insert(key);
                } else {
                    pool.submit(
                        scene.clone(),
                        TileRequest::new(key, scale),
                        self.gen.token(),
                    );
                    self.inflight.insert(key);
                }
            }
        }
    }

    /// Render the selection into the overlay layer, for the tiles that cover it. The
    /// range extends one view-size beyond the window so a drag can slide it into view.
    fn request_overlay(&mut self, bounds: KRect) {
        let View {
            width,
            height,
            pan_x,
            pan_y,
            zoom_index,
            dpr,
        } = self.view;
        let (Some(scene), Some(pool)) = (self.overlay_scene.clone(), self.pool.as_ref()) else {
            return;
        };
        let scale = level_scale(zoom_index) * dpr as f32;
        let ts = TILE_SIZE as f64;
        let s = scale as f64;
        let range = |lo: f64, hi: f64| ((lo / ts).floor() as i32, (hi / ts).floor() as i32);
        let (sx0, sx1) = range(bounds.x0 * s, bounds.x1 * s);
        let (sy0, sy1) = range(bounds.y0 * s, bounds.y1 * s);
        let (vx0, vx1) = range(pan_x - width, pan_x + 2.0 * width);
        let (vy0, vy1) = range(pan_y - height, pan_y + 2.0 * height);
        let (x0, x1, y0, y1) = (sx0.max(vx0), sx1.min(vx1), sy0.max(vy0), sy1.min(vy1));
        let zoom_key = zoom_index * 1000 + (dpr * 100.0).round() as i32;
        let mut n = 0;
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                if n >= 600 {
                    return;
                }
                n += 1;
                let key = TileKey {
                    zoom_level: zoom_key + OVERLAY_KEY_OFFSET,
                    x: tx,
                    y: ty,
                };
                pool.submit(
                    scene.clone(),
                    TileRequest::new(key, scale).as_layer(),
                    self.gen.token(),
                );
                self.inflight.insert(key);
            }
        }
    }

    /// Leave drag mode: background tiles render the full scene again.
    fn end_move(&mut self) {
        self.move_active = false;
        self.overlay_scene = None;
        self.scene = self.full_scene.clone();
    }

    /// After an edit: new scene, re-render what changed, refresh the selection.
    /// Run a path-rewriting edit on the selection and report the result code shared by the
    /// path commands: 0 done, 1 not applicable, 3 anything else. An edit may name a new
    /// object, which then becomes the selection. Node editing is left because the path
    /// being edited may be gone.
    fn rewrite_selection_impl(
        &mut self,
        edit: impl FnOnce(&mut Editor, &[ObjId]) -> Result<(Option<KRect>, Option<ObjId>), DocError>,
    ) -> i32 {
        let ids = self.selection.ids().to_vec();
        let Some(ed) = self.editor.as_mut() else {
            return 3;
        };
        ed.seal();
        match edit(ed, &ids) {
            Ok((dirty, new)) => {
                self.node_obj = None;
                self.node_sel = None;
                self.node_grab = None;
                self.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
                if let Some(id) = new {
                    self.selection.set(&[id]);
                }
                0
            }
            Err(DocError::NothingToDo | DocError::WrongKind(_)) => 1,
            Err(_) => 3,
        }
    }

    fn after_edit(&mut self, dirty: Option<KRect>) {
        self.update_scene(dirty);
        if let Some(d) = dirty {
            self.invalidate(d);
        }
        if let Some(ed) = &self.editor {
            self.selection.retain_existing(&ed.doc);
        }
        self.request_tiles();
    }
}

impl qobject::Backend {
    fn rewrite_selection(
        mut self: Pin<&mut Self>,
        edit: impl FnOnce(&mut Editor, &[ObjId]) -> Result<(Option<KRect>, Option<ObjId>), DocError>,
    ) -> i32 {
        let status = self
            .as_mut()
            .rust_mut()
            .get_mut()
            .rewrite_selection_impl(edit);
        self.sync();
        status
    }

    /// # Safety
    /// `canvas` must be a live `TileCanvas` (or null) that outlives this backend's use of it.
    pub unsafe fn attach_canvas(mut self: Pin<&mut Self>, canvas: *mut QObject) {
        self.as_mut().rust_mut().canvas = canvas;
        if self.pool.is_some() {
            return;
        }
        // Wake the GUI thread when a worker finishes a tile (coalesced).
        let qt: CxxQtThread<qobject::Backend> = self.qt_thread();
        let pending = Arc::new(AtomicBool::new(false));
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if !pending.swap(true, Ordering::AcqRel) {
                let pending = pending.clone();
                let _ = qt.queue(move |backend| {
                    pending.store(false, Ordering::Release);
                    backend.pump();
                });
            }
        });
        // Leave headroom for the GUI thread: workers that saturate every core starve it.
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        let threads = std::env::var("ZARA_THREADS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| cores.saturating_sub(1).max(1));
        // Debug knob: slow every tile down to make the zoom preview easy to see.
        let delay = std::env::var("ZARA_DELAY_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .map(std::time::Duration::from_millis);
        let make = move || -> Box<dyn Renderer> {
            match delay {
                Some(d) => Box::new(SlowRenderer(VelloCpuRenderer::new(), d)),
                None => Box::new(VelloCpuRenderer::new()),
            }
        };
        let pool = TilePool::with_notifier(threads, make, notify);
        self.as_mut().rust_mut().pool = Some(pool);
    }

    pub fn load_demo(mut self: Pin<&mut Self>, objects: i32) {
        let ed = demo_document(objects.max(0) as usize);
        self.as_mut().rust_mut().get_mut().install_editor(ed);
        self.sync();
    }

    /// Apply a style change to the selection as a merging edit: a run of changes of the
    /// same `kind` on the same objects (a slider drag) is one undo step.
    fn restyle(mut self: Pin<&mut Self>, kind: u64, f: impl Fn(&mut Style)) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            if this.selection.is_empty() || this.move_active {
                return;
            }
            let Some(ed) = this.editor.as_mut() else {
                return;
            };
            let cmd = ed.doc.restyle_command(this.selection.ids(), f);
            if matches!(&cmd, Command::Batch(c) if c.is_empty()) {
                return;
            }
            // Same kind on the same objects: same run.
            let key = this
                .selection
                .ids()
                .iter()
                .fold(0xcbf2_9ce4_8422_2325 ^ kind, |h, id| {
                    (h ^ id.0).wrapping_mul(0x0100_0000_01b3)
                });
            let dirty = ed.exec_merging(cmd, key).ok().flatten();
            this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
        }
        self.sync();
    }

    pub fn set_fill(self: Pin<&mut Self>, color: &QString, on: bool) {
        let Some(c) = parse_color(&String::from(color)) else {
            return;
        };
        self.restyle(1, move |s| {
            s.fill = on.then_some(Paint::Solid(c));
        });
    }

    pub fn set_stroke(self: Pin<&mut Self>, color: &QString, on: bool) {
        let Some(c) = parse_color(&String::from(color)) else {
            return;
        };
        self.restyle(2, move |s| {
            if !on {
                s.stroke = None;
            } else if let Some(k) = s.stroke.as_mut() {
                k.paint = Paint::Solid(c);
            } else {
                s.stroke = Some(Stroke::solid(c, 1.0));
            }
        });
    }

    /// A discrete transparency change (a different kind, a swap): sealed off from what came
    /// before so it is an undo step of its own, then applied as a merging edit under `kind`.
    fn restyle_transparency(
        mut self: Pin<&mut Self>,
        kind: u64,
        f: impl Fn(Transparency) -> Transparency,
    ) {
        self.as_mut().rust_mut().get_mut().seal_history();
        self.restyle(kind, move |s| s.transparency = f(s.transparency));
    }

    pub fn set_transparency_mode_to(self: Pin<&mut Self>, mode: i32) {
        let mode = match mode {
            0 => TransparencyMode::None,
            1 => TransparencyMode::Flat,
            2 => TransparencyMode::Linear,
            3 => TransparencyMode::Radial,
            _ => return,
        };
        self.restyle_transparency(10, move |t| t.to_mode(mode));
    }

    pub fn set_transparency_start_to(self: Pin<&mut Self>, percent: f64) {
        self.restyle(11, move |s| {
            s.transparency = s.transparency.with_start(percent / 100.0);
        });
    }

    pub fn set_transparency_end_to(self: Pin<&mut Self>, percent: f64) {
        self.restyle(12, move |s| {
            s.transparency = s.transparency.with_end(percent / 100.0);
        });
    }

    pub fn set_transparency_angle_to(self: Pin<&mut Self>, degrees: f64) {
        self.restyle(13, move |s| {
            s.transparency = s.transparency.with_angle(degrees);
        });
    }

    pub fn swap_transparency(self: Pin<&mut Self>) {
        self.restyle_transparency(14, Transparency::swapped);
    }

    pub fn set_stroke_width(self: Pin<&mut Self>, width: f64) {
        let w = width.clamp(0.0, 10_000.0);
        self.restyle(3, move |s| {
            if let Some(k) = s.stroke.as_mut() {
                k.width = w;
            }
        });
    }

    /// Publish the pen path (with a rubber band to `cursor`, if given) to the UI.
    fn pen_refresh(mut self: Pin<&mut Self>, cursor: Option<Point>, tol: f64) {
        let (svg, anchors, closable) = {
            let pen = &self.pen;
            let svg = match cursor {
                Some(c) if !pen.is_empty() && !pen.closed => pen.preview(c).to_svg(),
                _ => pen.to_bezpath().to_svg(),
            };
            let anchors: Vec<[f64; 6]> = pen
                .anchors
                .iter()
                .map(|a| {
                    let (i, o) = (a.control_in(), a.control_out());
                    [a.pos.x, a.pos.y, i.x, i.y, o.x, o.y]
                })
                .collect();
            let closable = cursor.is_some_and(|c| pen.hits_start(c, tol));
            (
                svg,
                serde_json::to_string(&anchors).unwrap_or_default(),
                closable,
            )
        };
        self.as_mut().set_pen_svg(QString::from(svg.as_str()));
        self.as_mut()
            .set_pen_anchors(QString::from(anchors.as_str()));
        self.as_mut().set_pen_closable(closable);
    }

    /// Add the finished pen path to the document and select it.
    fn pen_commit(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let path = std::mem::take(&mut this.pen);
            this.pen_dragging = None;
            let (Some(shape), Some(layer)) = (tools::shape_from_pen(&path), this.target_layer())
            else {
                return;
            };
            let Some(ed) = this.editor.as_mut() else {
                return;
            };
            let Ok((id, dirty)) = ed.add_shape(layer, shape) else {
                return;
            };
            this.selection.set(&[id]);
            if !this.append_to_scene(id) {
                this.rebuild_scene();
            }
            if let Some(d) = dirty {
                this.invalidate(d.inflate(2.0, 2.0));
            }
            this.request_tiles();
        }
        self.as_mut().pen_refresh(None, 0.0);
        self.sync();
    }

    pub fn pen_press(mut self: Pin<&mut Self>, x: f64, y: f64, tol: f64) -> bool {
        let p = Point::new(x, y);
        let closes = self.pen.hits_start(p, tol);
        if closes {
            self.as_mut().rust_mut().get_mut().pen.close();
            self.as_mut().pen_commit();
            return true;
        }
        {
            let this = self.as_mut().rust_mut().get_mut();
            let i = this.pen.push(p);
            this.pen_dragging = Some(i);
        }
        self.pen_refresh(Some(p), tol);
        false
    }

    pub fn pen_drag(mut self: Pin<&mut Self>, x: f64, y: f64) {
        let cursor = Point::new(x, y);
        {
            let this = self.as_mut().rust_mut().get_mut();
            let Some(i) = this.pen_dragging else { return };
            let drag = cursor - this.pen.anchors[i].pos;
            this.pen.set_drag(i, drag);
        }
        self.pen_refresh(Some(cursor), 0.0);
    }

    pub fn pen_release(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().get_mut().pen_dragging = None;
    }

    pub fn pen_hover(self: Pin<&mut Self>, x: f64, y: f64, tol: f64) {
        if !self.pen.is_empty() {
            self.pen_refresh(Some(Point::new(x, y)), tol);
        }
    }

    pub fn pen_finish(self: Pin<&mut Self>) {
        if self.pen.is_valid() {
            self.pen_commit();
        } else {
            self.pen_cancel();
        }
    }

    pub fn pen_cancel(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            this.pen = zara_doc::pen::PenPath::new();
            this.pen_dragging = None;
        }
        self.pen_refresh(None, 0.0);
    }

    pub fn pen_backspace(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().get_mut().pen.pop();
        self.pen_refresh(None, 0.0);
    }

    pub fn boolean_op(mut self: Pin<&mut Self>, op: i32) -> i32 {
        let Some(op) = BoolOp::from_index(op) else {
            return 3;
        };
        let status = {
            let this = self.as_mut().rust_mut().get_mut();
            let ids = this.selection.ids().to_vec();
            let Some(ed) = this.editor.as_mut() else {
                return 3;
            };
            ed.seal();
            match ed.boolean_op(&ids, op) {
                Ok((id, dirty)) => {
                    // The operands are gone: leave node editing and select the result.
                    this.node_obj = None;
                    this.node_sel = None;
                    this.node_grab = None;
                    this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
                    this.selection.set(&[id]);
                    0
                }
                Err(zara_doc::DocError::TooFewShapes) => 1,
                Err(zara_doc::DocError::EmptyResult) => 2,
                Err(_) => 3,
            }
        };
        self.sync();
        status
    }

    pub fn group_selection(self: Pin<&mut Self>) -> i32 {
        self.rewrite_selection(|ed, ids| ed.group(ids).map(|(g, d)| (d, Some(g))))
    }

    pub fn ungroup_selection(mut self: Pin<&mut Self>) -> i32 {
        let mut freed = Vec::new();
        let status = self.as_mut().rewrite_selection(|ed, ids| {
            ed.ungroup(ids).map(|(sel, d)| {
                freed = sel;
                (d, None)
            })
        });
        if status == 0 {
            self.as_mut().rust_mut().get_mut().selection.set(&freed);
            self.sync();
        }
        status
    }

    pub fn arrange(self: Pin<&mut Self>, how: i32) -> i32 {
        let Some(how) = zara_doc::arrange::Arrange::from_index(how) else {
            return 3;
        };
        self.rewrite_selection(|ed, ids| ed.arrange(ids, how).map(|d| (d, None)))
    }

    pub fn reverse_paths(self: Pin<&mut Self>) -> i32 {
        self.rewrite_selection(|ed, ids| ed.reverse_paths(ids).map(|d| (d, None)))
    }

    pub fn objects_to_paths(self: Pin<&mut Self>) -> i32 {
        self.rewrite_selection(|ed, ids| ed.objects_to_paths(ids).map(|d| (d, None)))
    }

    pub fn join_paths(self: Pin<&mut Self>) -> i32 {
        self.rewrite_selection(|ed, ids| ed.join_paths(ids).map(|(id, d)| (d, Some(id))))
    }

    pub fn break_at_node(mut self: Pin<&mut Self>) -> i32 {
        let status = self.as_mut().rust_mut().get_mut().break_selected();
        self.sync();
        status
    }

    pub fn node_enter(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let one_path = match (this.selection.ids(), this.editor.as_ref()) {
                ([id], Some(ed))
                    if matches!(ed.doc.node(*id).map(|n| &n.kind), Some(Kind::Path(_))) =>
                {
                    Some(*id)
                }
                _ => None,
            };
            if one_path.is_some() {
                this.node_obj = one_path;
                this.node_sel = None;
                this.node_grab = None;
            }
        }
        self.sync();
    }

    pub fn node_add_at(mut self: Pin<&mut Self>, x: f64, y: f64, tol: f64) -> i32 {
        let added = {
            let this = self.as_mut().rust_mut().get_mut();
            let p = Point::new(x, y);
            let on_existing = this
                .node_obj
                .and_then(|id| this.node_world(id))
                .is_none_or(|(np, _)| np.hit(p, tol).is_some());
            if on_existing {
                false
            } else if let Some(n) = this.insert_node_at(p, tol) {
                this.node_sel = Some(n);
                this.node_grab = None;
                true
            } else {
                false
            }
        };
        self.sync();
        i32::from(added)
    }

    pub fn node_context(mut self: Pin<&mut Self>, x: f64, y: f64, tol: f64) -> i32 {
        let r = {
            let this = self.as_mut().rust_mut().get_mut();
            let p = Point::new(x, y);
            match this.node_obj.and_then(|id| this.node_world(id)) {
                None => {
                    // Nothing being edited: a right-click picks the path under it, as a click does.
                    this.node_grab = None;
                    this.node_press_at(p, tol, 0);
                    0
                }
                Some((np, _)) => match np.hit(p, tol) {
                    Some(NodeHit::Anchor(n)) => {
                        this.node_sel = Some(n);
                        1
                    }
                    Some(NodeHit::Handle(..)) => 0,
                    None if np.nearest_segment(p).is_some_and(|h| h.distance <= tol) => 2,
                    None => 0,
                },
            }
        };
        self.sync();
        r
    }

    pub fn node_break_at(mut self: Pin<&mut Self>, x: f64, y: f64, tol: f64) -> i32 {
        let status = {
            let this = self.as_mut().rust_mut().get_mut();
            match this.insert_node_at(Point::new(x, y), tol) {
                Some(n) => {
                    this.node_sel = Some(n);
                    this.break_selected()
                }
                None => 1,
            }
        };
        self.sync();
        status
    }

    pub fn node_press(mut self: Pin<&mut Self>, x: f64, y: f64, tol: f64, flags: i32) -> i32 {
        let r = {
            let this = self.as_mut().rust_mut().get_mut();
            this.node_grab = None;
            this.seal_history();
            this.node_press_at(Point::new(x, y), tol, flags)
        };
        self.sync();
        r
    }

    pub fn node_drag(mut self: Pin<&mut Self>, x: f64, y: f64, flags: i32) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let p = Point::new(x, y);
            match this.node_grab {
                Some(NodeGrab::Anchor(n)) => {
                    let d = p - this.node_last;
                    this.node_last = p;
                    this.edit_nodes(true, |np| {
                        np.move_anchor(n, d);
                        true
                    });
                }
                Some(NodeGrab::Handle(n, side)) => {
                    let independent = flags & FLAG_FROM_CENTER != 0;
                    this.edit_nodes(true, |np| {
                        np.set_handle(n, side, p, independent);
                        true
                    });
                }
                None => {}
            }
        }
        self.sync();
    }

    pub fn node_release(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            this.node_grab = None;
            this.seal_history();
        }
        self.sync();
    }

    pub fn node_delete(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            if let Some(n) = this.node_sel {
                if this.edit_nodes(false, |np| np.delete_anchor(n)) {
                    this.node_sel = None;
                }
            }
        }
        self.sync();
    }

    pub fn node_toggle_smooth(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            if let Some(n) = this.node_sel {
                this.edit_nodes(false, |np| {
                    let smooth = np.is_smooth(n);
                    np.set_smooth(n, !smooth);
                    true
                });
            }
        }
        self.sync();
    }

    pub fn node_exit(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            this.node_obj = None;
            this.node_sel = None;
            this.node_grab = None;
        }
        self.sync();
    }

    /// Bring the text properties up to date: end a session whose object is gone (an undo took
    /// it away), and publish the frame, selection, caret and style.
    fn text_refresh(mut self: Pin<&mut Self>) {
        let (editing, frame, selection, caret, style) = {
            let this = self.as_mut().rust_mut().get_mut();
            let alive = match (this.text.as_mut(), this.editor.as_ref()) {
                (Some(s), Some(ed)) => s.refresh(ed),
                _ => false,
            };
            if !alive {
                this.text = None;
            }
            let overlay = match (&this.text, &this.editor) {
                (Some(s), Some(ed)) => s.overlay(ed),
                _ => Default::default(),
            };
            let style = text_style_json(&this.current_text_style());
            (
                this.text.is_some(),
                overlay.frame,
                overlay.selection,
                overlay.caret,
                style,
            )
        };
        if self.text_editing != editing {
            self.as_mut().set_text_editing(editing);
        }
        for (current, new, set) in [
            (
                self.text_frame.to_string(),
                &frame,
                Self::set_text_frame as fn(Pin<&mut Self>, QString),
            ),
            (
                self.text_selection.to_string(),
                &selection,
                Self::set_text_selection,
            ),
            (self.text_caret.to_string(), &caret, Self::set_text_caret),
            (self.text_style.to_string(), &style, Self::set_text_style),
        ] {
            if &current != new {
                set(self.as_mut(), QString::from(new.as_str()));
            }
        }
    }

    /// Publish the corner radius of the first selected rectangle (the panel shows it), or the
    /// radius new rectangles get when none is selected. Looks at the first few selected
    /// objects only, so a huge selection costs nothing.
    fn corner_refresh(mut self: Pin<&mut Self>) {
        let found = self.editor.as_ref().and_then(|ed| {
            self.selection
                .ids()
                .iter()
                .take(64)
                .find_map(|id| match ed.doc.node(*id)?.kind {
                    Kind::Rect { radius, .. } => Some(radius),
                    _ => None,
                })
        });
        let shown = found.unwrap_or(self.new_corner_radius);
        if (self.corner_radius - shown).abs() > 1e-9 {
            self.as_mut().set_corner_radius(shown);
        }
        if self.rect_selected != found.is_some() {
            self.as_mut().set_rect_selected(found.is_some());
        }
    }

    pub fn radius_handle(&self, scale: f64) -> QString {
        let handle = self
            .radius_target()
            .zip(self.editor.as_ref())
            .and_then(|(id, ed)| handles::radius_handle(&ed.doc, id, RADIUS_GAP_PX, scale));
        match handle {
            Some(h) => QString::from(format!("[{}, {}]", h.pos.x, h.pos.y).as_str()),
            None => QString::default(),
        }
    }

    pub fn radius_handle_hit(&self, x: f64, y: f64, scale: f64) -> bool {
        let handle = self
            .radius_target()
            .zip(self.editor.as_ref())
            .and_then(|(id, ed)| handles::radius_handle(&ed.doc, id, RADIUS_GAP_PX, scale));
        let p = Point::new(x, y);
        let Some(h) = handle else {
            return false;
        };
        let d = (h.pos - p).hypot();
        if d * scale > RADIUS_TOL_PX {
            return false;
        }
        // Where the two handles are close (a large radius on a near-square rectangle puts this
        // one beside the top-middle scale handle), the click belongs to whichever centre is nearer.
        let nearest_scale = self
            .editor
            .as_ref()
            .and_then(|ed| self.selection.bounds(&ed.doc))
            .map(|b| {
                (0..8u8)
                    .map(|i| (handles::handle_point(b, Handle::Scale(i), 0.0) - p).hypot())
                    .fold(f64::INFINITY, f64::min)
            })
            .unwrap_or(f64::INFINITY);
        d <= nearest_scale
    }

    pub fn radius_begin(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().get_mut().seal_history();
    }

    pub fn radius_drag(mut self: Pin<&mut Self>, x: f64, y: f64, scale: f64) {
        let radius = {
            let this = self.as_mut().rust_mut().get_mut();
            let Some(id) = this.radius_target() else {
                return;
            };
            let Some(ed) = this.editor.as_mut() else {
                return;
            };
            let Some(r) =
                handles::radius_from_point(&ed.doc, id, Point::new(x, y), RADIUS_GAP_PX, scale)
            else {
                return;
            };
            let dirty = ed.set_corner_radius(&[id], r).ok().flatten();
            this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
            r
        };
        // Rectangles drawn next start with the radius just set, as with the panel box.
        if (self.new_corner_radius - radius).abs() > 1e-9 {
            self.as_mut().set_new_corner_radius(radius);
        }
        self.sync();
    }

    pub fn radius_end(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().get_mut().seal_history();
    }

    pub fn apply_selection_size(mut self: Pin<&mut Self>, w: f64, h: f64) -> bool {
        let changed = {
            let this = self.as_mut().rust_mut().get_mut();
            let ids = this.selection.ids().to_vec();
            let Some(ed) = this.editor.as_mut() else {
                return false;
            };
            match ed.doc.resize_command(&ids, w, h) {
                Some(cmd) => {
                    let dirty = ed.exec(cmd).ok().flatten();
                    ed.seal();
                    this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
                    true
                }
                None => false,
            }
        };
        self.sync();
        changed
    }

    pub fn apply_selection_angle(mut self: Pin<&mut Self>, degrees: f64) -> bool {
        let changed = {
            let this = self.as_mut().rust_mut().get_mut();
            let ids = this.selection.ids().to_vec();
            let Some(ed) = this.editor.as_mut() else {
                return false;
            };
            match ed.doc.rotate_to_command(&ids, degrees) {
                Some(cmd) => {
                    let dirty = ed.exec(cmd).ok().flatten();
                    ed.seal();
                    this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
                    true
                }
                None => false,
            }
        };
        self.sync();
        changed
    }

    pub fn apply_corner_radius(mut self: Pin<&mut Self>, radius: f64) {
        let radius = if radius.is_finite() {
            radius.max(0.0)
        } else {
            0.0
        };
        if (self.new_corner_radius - radius).abs() > 1e-9 {
            self.as_mut().set_new_corner_radius(radius);
        }
        {
            let this = self.as_mut().rust_mut().get_mut();
            if let Some(ed) = this.editor.as_mut() {
                if let Ok(dirty) = ed.set_corner_radius(this.selection.ids(), radius) {
                    this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
                }
            }
        }
        self.sync();
    }

    pub fn text_press(mut self: Pin<&mut Self>, x: f64, y: f64, tol: f64, flags: i32) -> i32 {
        let mode = {
            let this = self.as_mut().rust_mut().get_mut();
            let p = Point::new(x, y);
            this.text_press = p;
            let extend = flags & FLAG_CONSTRAIN != 0;
            let hit = this.text_at(p, tol);
            let editing_it = hit.is_some() && hit == this.text.as_ref().and_then(|s| s.object());
            if editing_it {
                let clicks = if extend {
                    1
                } else {
                    this.count_text_click(p, tol)
                };
                if let (Some(s), Some(ed)) = (this.text.as_mut(), this.editor.as_mut()) {
                    match clicks {
                        1 => s.place_caret(ed, p, extend),
                        2 => s.select_word_at(ed, p),
                        _ => s.select_all(ed),
                    }
                }
                1
            } else if let Some(id) = hit {
                if this.begin_text_edit(id, Some(p)) {
                    this.count_text_click(p, tol);
                    1
                } else {
                    2
                }
            } else {
                this.end_text();
                2
            }
        };
        self.as_mut().rust_mut().get_mut().text_mode = mode;
        self.sync();
        mode
    }

    pub fn text_drag(mut self: Pin<&mut Self>, x: f64, y: f64) {
        let (mode, press) = {
            let this = self.as_ref();
            (this.text_mode, this.text_press)
        };
        if mode == 1 {
            let this = self.as_mut().rust_mut().get_mut();
            // A drag that follows a double or triple click would only shrink the selection it made.
            if this.text_clicks < 2 {
                if let (Some(s), Some(ed)) = (this.text.as_mut(), this.editor.as_mut()) {
                    s.place_caret(ed, Point::new(x, y), true);
                }
            }
        } else if mode == 2 {
            self.as_mut().set_pv_x0(press.x.min(x));
            self.as_mut().set_pv_y0(press.y.min(y));
            self.as_mut().set_pv_x1(press.x.max(x));
            self.as_mut().set_pv_y1(press.y.max(y));
        }
        self.sync();
    }

    pub fn text_end(mut self: Pin<&mut Self>, x: f64, y: f64, dragged: bool) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            if this.text_mode == 2 {
                let a = this.text_press;
                let style = this.text_default.clone();
                let width = (x - a.x).abs();
                let (at, wrap) = if dragged && width >= 8.0 {
                    (Point::new(a.x.min(x), a.y.min(y)), Some(width))
                } else {
                    // A click: the baseline of the first line sits at the click.
                    let ascent = zara_text::layout("", &style, None)
                        .line_infos()
                        .first()
                        .map_or(0.0, |l| l.baseline);
                    (Point::new(a.x, a.y - ascent), None)
                };
                if let Some(ed) = this.editor.as_mut() {
                    this.text = Some(TextSession::start_new(ed, at, wrap, style));
                }
            }
            this.text_mode = 0;
        }
        self.sync();
    }

    pub fn text_begin_at(mut self: Pin<&mut Self>, x: f64, y: f64, tol: f64) -> bool {
        let ok = {
            let this = self.as_mut().rust_mut().get_mut();
            let p = Point::new(x, y);
            match this.text_at(p, tol) {
                Some(id) => {
                    let same = this.text.as_ref().and_then(|s| s.object()) == Some(id);
                    // The press that started this double click may already have selected the word
                    // (Text tool); do not start the session over, which would collapse it.
                    let ok = if same {
                        if this.text_clicks < 2 {
                            if let (Some(s), Some(ed)) = (this.text.as_mut(), this.editor.as_mut())
                            {
                                s.select_word_at(ed, p);
                            }
                        }
                        true
                    } else {
                        this.begin_text_edit(id, Some(p))
                    };
                    if ok {
                        // Entering with a double click: the word is selected, and one more quick
                        // click selects all.
                        if !same {
                            if let (Some(s), Some(ed)) = (this.text.as_mut(), this.editor.as_mut())
                            {
                                s.select_word_at(ed, p);
                            }
                        }
                        this.text_clicks = 2;
                        this.text_click = Some((Instant::now(), p));
                    }
                    ok
                }
                None => false,
            }
        };
        self.sync();
        ok
    }

    pub fn text_key(mut self: Pin<&mut Self>, kind: i32, text: &QString, flags: i32) -> bool {
        if kind == 15 {
            self.text_exit();
            return true;
        }
        let Some(key) = text_key_of(kind, &text.to_string()) else {
            return false;
        };
        let handled = {
            let this = self.as_mut().rust_mut().get_mut();
            let layer = this.target_layer();
            let result = match (this.text.as_mut(), this.editor.as_mut(), layer) {
                (Some(s), Some(ed), Some(layer)) => {
                    Some(s.key(ed, layer, key, flags & FLAG_CONSTRAIN != 0))
                }
                _ => None,
            };
            match result {
                Some(Ok(r)) => {
                    if let Some(id) = r.created {
                        this.selection.set(&[id]);
                        if !this.append_to_scene(id) {
                            this.rebuild_scene();
                        }
                        if let Some(d) = r.dirty {
                            this.invalidate(d.inflate(4.0, 4.0));
                        }
                        this.request_tiles();
                    } else if r.changed {
                        this.after_edit(r.dirty.map(|d| d.inflate(4.0, 4.0)));
                    }
                    true
                }
                _ => false,
            }
        };
        self.sync();
        handled
    }

    pub fn text_selected_text(&self) -> QString {
        let s = match (&self.text, &self.editor) {
            (Some(s), Some(ed)) => s.selected_text(ed),
            _ => String::new(),
        };
        QString::from(s.as_str())
    }

    pub fn text_exit(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            this.end_text();
            this.text_mode = 0;
            this.seal_history();
        }
        self.sync();
    }

    pub fn text_set_style(mut self: Pin<&mut Self>, json: &QString) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&json.to_string()) else {
                return;
            };
            let change = |s: &mut TextStyle| apply_style_change(s, &v);
            change(&mut this.text_default);
            let dirty = if let (Some(sess), Some(ed)) = (this.text.as_mut(), this.editor.as_mut()) {
                sess.set_style(ed, change).ok().flatten()
            } else if let Some(ed) = this.editor.as_mut() {
                ed.restyle_text(this.selection.ids(), change).ok().flatten()
            } else {
                None
            };
            if dirty.is_some() {
                this.after_edit(dirty.map(|d| d.inflate(4.0, 4.0)));
            }
        }
        self.sync();
    }

    pub fn font_families(&self) -> QString {
        let names = zara_text::font_families();
        QString::from(serde_json::to_string(&names).unwrap_or_default().as_str())
    }

    pub fn add_layer(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let mut added = None;
            this.layer_edit(|ed| {
                let id = ed.add_layer().ok()?;
                added = Some(id);
                Some(None)
            });
            if added.is_some() {
                this.active_layer = added;
            }
        }
        self.sync();
    }

    pub fn delete_layer(mut self: Pin<&mut Self>, id: i64) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let id = zara_doc::ObjId(id as u64);
            this.layer_edit(|ed| {
                let cmd = ed.doc.remove_layer_command(id)?;
                Some(ed.exec(cmd).ok().flatten())
            });
        }
        self.sync();
    }

    pub fn set_layer_visible(mut self: Pin<&mut Self>, id: i64, visible: bool) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let id = zara_doc::ObjId(id as u64);
            this.layer_edit(|ed| {
                if ed.doc.node(id)?.visible == visible {
                    return None;
                }
                Some(ed.exec(Command::SetVisible { id, visible }).ok().flatten())
            });
        }
        self.sync();
    }

    pub fn rename_layer(mut self: Pin<&mut Self>, id: i64, name: &QString) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let id = zara_doc::ObjId(id as u64);
            let trimmed = String::from(name).trim().to_string();
            let name = (!trimmed.is_empty()).then_some(trimmed);
            // Renaming repaints nothing, so leave the scene and the selection alone.
            if let Some(ed) = this.editor.as_mut() {
                if ed.doc.node(id).is_some_and(|n| n.name != name) {
                    let _ = ed.exec(Command::SetName { id, name });
                }
            }
        }
        self.sync();
    }

    pub fn move_layer(mut self: Pin<&mut Self>, id: i64, delta: i32) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let id = zara_doc::ObjId(id as u64);
            this.layer_edit(|ed| {
                let cmd = ed.doc.move_layer_command(id, delta)?;
                Some(ed.exec(cmd).ok().flatten())
            });
        }
        self.sync();
    }

    pub fn set_active_layer(mut self: Pin<&mut Self>, id: i64) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let id = zara_doc::ObjId(id as u64);
            if this
                .editor
                .as_ref()
                .is_some_and(|e| e.doc.roots().contains(&id))
            {
                this.active_layer = Some(id);
            }
        }
        self.sync();
    }

    pub fn new_document(mut self: Pin<&mut Self>) {
        self.as_mut()
            .rust_mut()
            .get_mut()
            .install_editor(Editor::new());
        self.as_mut().set_file_path(QString::default());
        self.sync();
    }

    pub fn open_file(mut self: Pin<&mut Self>, path: &QString) -> QString {
        let p = String::from(path);
        let loaded = std::fs::File::open(&p)
            .map_err(zara_doc::FileError::Io)
            .and_then(|f| zara_doc::Document::load(std::io::BufReader::new(f)));
        match loaded {
            Ok(doc) => {
                self.as_mut()
                    .rust_mut()
                    .get_mut()
                    .install_editor(Editor::from_document(doc));
                self.as_mut().set_file_path(path.clone());
                self.sync();
                QString::default()
            }
            Err(e) => QString::from(format!("Could not open {p}: {e}").as_str()),
        }
    }

    pub fn import_svg(self: Pin<&mut Self>, path: &QString) -> QString {
        let p = String::from(path);
        let data = match std::fs::read(&p) {
            Ok(d) => d,
            Err(e) => return QString::from(format!("Could not read the file: {e}")),
        };
        let name = std::path::Path::new(&p)
            .file_name()
            .map_or_else(|| "SVG".to_string(), |n| n.to_string_lossy().into_owned());
        self.import_svg_data(&data, name)
    }

    /// Place an SVG at the centre of the view as one group, selected, in one undo step.
    fn import_svg_data(mut self: Pin<&mut Self>, data: &[u8], name: String) -> QString {
        let result = {
            let this = self.as_mut().rust_mut().get_mut();
            let centre = this.view_centre();
            let (Some(layer), Some(ed)) = (this.target_layer(), this.editor.as_mut()) else {
                return QString::from("Nothing to import into");
            };
            ed.seal();
            let opts = zara_interop::ImportOptions {
                name,
                origin: Point::ZERO,
                center: Some(centre),
                system_fonts: true,
            };
            zara_interop::import_svg(ed, layer, data, &opts)
                .map(|imp| (imp.root, imp.dirty, imp.report))
                .map_err(|e| e.to_string())
        };
        self.finish_import(result)
    }

    pub fn pdf_page_info(self: Pin<&mut Self>, path: &QString) -> QString {
        let data = match std::fs::read(String::from(path)) {
            Ok(d) => d,
            Err(e) => return QString::from(format!("error: Could not read the file: {e}")),
        };
        match zara_interop::pdf_info(&data) {
            Ok(info) => {
                let lines: Vec<String> = info
                    .pages
                    .iter()
                    .map(|(w, h)| format!("{:.0} x {:.0}", w, h))
                    .collect();
                QString::from(lines.join("\n"))
            }
            Err(e) => QString::from(format!("error: {e}")),
        }
    }

    pub fn import_pdf(mut self: Pin<&mut Self>, path: &QString, pages: &QString) -> QString {
        let p = String::from(path);
        let data = match std::fs::read(&p) {
            Ok(d) => d,
            Err(e) => return QString::from(format!("Could not read the file: {e}")),
        };
        let name = std::path::Path::new(&p)
            .file_name()
            .map_or_else(|| "PDF".to_string(), |n| n.to_string_lossy().into_owned());
        let chosen: Vec<usize> = String::from(pages)
            .split(',')
            .filter_map(|t| t.trim().parse::<usize>().ok())
            .filter(|n| *n >= 1)
            .map(|n| n - 1)
            .collect();
        let result = {
            let this = self.as_mut().rust_mut().get_mut();
            let centre = this.view_centre();
            let (Some(layer), Some(ed)) = (this.target_layer(), this.editor.as_mut()) else {
                return QString::from("Nothing to import into");
            };
            ed.seal();
            let opts = zara_interop::PdfImportOptions {
                name,
                pages: chosen,
                center: Some(centre),
                origin: Point::ZERO,
            };
            zara_interop::import_pdf(ed, layer, &data, &opts)
                .map(|imp| (imp.root, imp.dirty, imp.report))
                .map_err(|e| e.to_string())
        };
        self.finish_import(result)
    }

    /// After an import: refresh, select the new group and publish what was not reproduced.
    fn finish_import(
        mut self: Pin<&mut Self>,
        result: Result<(ObjId, Option<KRect>, zara_interop::ImportReport), String>,
    ) -> QString {
        match result {
            Ok((root, dirty, report)) => {
                let this = self.as_mut().rust_mut().get_mut();
                this.node_obj = None;
                this.node_sel = None;
                this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
                this.rebuild_scene();
                this.selection.set(&[root]);
                this.request_tiles();
                let mut text = String::new();
                for n in &report.notes {
                    text.push_str(n);
                    text.push('\n');
                }
                self.as_mut()
                    .set_import_notes(QString::from(text.trim_end()));
                self.sync();
                QString::default()
            }
            Err(e) => QString::from(e),
        }
    }

    pub fn prepare_copy(mut self: Pin<&mut Self>, cut: bool) -> i32 {
        let this = self.as_mut().rust_mut().get_mut();
        let clip = this
            .editor
            .as_ref()
            .and_then(|ed| zara_doc::Clip::copy(&ed.doc, this.selection.ids()));
        let n = clip.as_ref().map_or(0, zara_doc::Clip::len);
        if clip.is_some() {
            this.clip = clip;
            this.paste_step = if cut { -1 } else { 0 };
        }
        n as i32
    }

    /// The prepared clip as a throwaway document, laid out as it was copied.
    fn clip_document(&self) -> Option<Editor> {
        let clip = self.clip.as_ref()?;
        let mut ed = Editor::new();
        let layer = *ed.doc.roots().first()?;
        ed.paste_clip(clip, layer, zara_doc::kurbo::Vec2::ZERO)
            .ok()?;
        Some(ed)
    }

    pub fn clip_zara(&self) -> QString {
        self.clip
            .as_ref()
            .map_or_else(QString::default, |c| QString::from(c.to_json()))
    }

    pub fn clip_svg(&self) -> QString {
        // Writing a huge selection as SVG would stall the copy for no practical gain.
        match self.clip.as_ref() {
            Some(c) if c.node_count() <= CLIP_SVG_LIMIT => {}
            _ => return QString::default(),
        }
        self.clip_document().map_or_else(QString::default, |ed| {
            QString::from(zara_doc::svg::to_svg(&ed.doc))
        })
    }

    pub fn clip_png(&self) -> QString {
        match self.clip.as_ref() {
            Some(c) if c.node_count() <= CLIP_PNG_LIMIT => {}
            _ => return QString::default(),
        }
        let Some(ed) = self.clip_document() else {
            return QString::default();
        };
        let Some(area) = zara_interop::content_area(&ed.doc) else {
            return QString::default();
        };
        // 2x for sharp pasting into other programs, but never beyond 4096 px on a side.
        let side = area.width().max(area.height()).max(1.0);
        let dpi = (4096.0 * 96.0 / side).clamp(1.0, 192.0);
        let opts = zara_interop::PngOptions {
            dpi,
            background: zara_interop::Background::Transparent,
            area: Some(area),
        };
        let mut out = Vec::new();
        match zara_interop::export_png(&ed.doc, &opts, &mut out) {
            Ok(_) => QString::from(base64(&out)),
            Err(_) => QString::default(),
        }
    }

    pub fn paste(mut self: Pin<&mut Self>, zara: &QString, in_place: bool) -> QString {
        let clip = match zara_doc::Clip::from_json(&String::from(zara)) {
            Ok(c) => c,
            Err(e) => return QString::from(e.to_string()),
        };
        let result = {
            let this = self.as_mut().rust_mut().get_mut();
            let Some(layer) = this.target_layer() else {
                return QString::from("Nothing to paste into");
            };
            let offset = if in_place {
                0.0
            } else {
                10.0 * f64::from(this.paste_step + 1)
            };
            let r = this.place_clip(&clip, layer, offset);
            if r.is_ok() && !in_place {
                this.paste_step += 1;
            }
            r
        };
        self.sync();
        match result {
            Ok(_) => QString::default(),
            Err(e) => QString::from(e),
        }
    }

    pub fn paste_svg(self: Pin<&mut Self>, svg: &QString) -> QString {
        let text = String::from(svg);
        if !text.contains("<svg") {
            return QString::from("The clipboard text is not an SVG image");
        }
        self.import_svg_data(text.as_bytes(), "Pasted SVG".to_string())
    }

    pub fn duplicate(mut self: Pin<&mut Self>) -> i32 {
        let n = {
            let this = self.as_mut().rust_mut().get_mut();
            let Some(ed) = this.editor.as_ref() else {
                return 0;
            };
            let Some(clip) = zara_doc::Clip::copy(&ed.doc, this.selection.ids()) else {
                return 0;
            };
            // Next to the original: in the first object's parent, on top.
            let parent = this
                .selection
                .ids()
                .iter()
                .find_map(|id| ed.doc.node(*id).and_then(|n| n.parent))
                .filter(|p| ed.doc.node(*p).is_some_and(|n| n.kind.is_container()))
                .or_else(|| this.target_layer());
            let Some(parent) = parent else {
                return 0;
            };
            this.place_clip(&clip, parent, 10.0).unwrap_or(0)
        };
        self.sync();
        n as i32
    }

    /// The area a PNG export covers: the selection's bounds or everything visible.
    fn png_area(&self, selection_only: bool) -> Option<zara_doc::kurbo::Rect> {
        let ed = self.editor.as_ref()?;
        if selection_only && !self.selection.is_empty() {
            self.selection
                .ids()
                .iter()
                .filter_map(|id| ed.doc.subtree_bounds(*id))
                .reduce(|a, b| a.union(b))
                .map(|b| {
                    zara_doc::kurbo::Rect::new(b.x0.floor(), b.y0.floor(), b.x1.ceil(), b.y1.ceil())
                })
        } else {
            zara_interop::content_area(&ed.doc)
        }
    }

    pub fn png_size(&self, dpi: f64, selection_only: bool) -> QString {
        let Some(area) = self.png_area(selection_only) else {
            return QString::from("Nothing to export");
        };
        match zara_interop::pixel_size(area, dpi) {
            Ok((w, h)) => QString::from(format!("{w} × {h} px")),
            Err(e) => QString::from(e.to_string()),
        }
    }

    pub fn export_png(
        self: Pin<&mut Self>,
        path: &QString,
        dpi: f64,
        transparent: bool,
        selection_only: bool,
    ) -> QString {
        let Some(ed) = self.editor.as_ref() else {
            return QString::from("Nothing to export");
        };
        let Some(area) = self.png_area(selection_only) else {
            return QString::from("There is nothing visible to export");
        };
        let opts = zara_interop::PngOptions {
            dpi,
            background: if transparent {
                zara_interop::Background::Transparent
            } else {
                zara_interop::Background::White
            },
            area: Some(area),
        };
        let p = String::from(path);
        // Beside the target, then renamed: a failure never leaves half a file behind.
        let tmp = format!("{p}.tmp");
        let result = std::fs::File::create(&tmp)
            .map_err(|e| e.to_string())
            .and_then(|f| {
                zara_interop::export_png(&ed.doc, &opts, std::io::BufWriter::new(f))
                    .map_err(|e| e.to_string())
            })
            .and_then(|_| std::fs::rename(&tmp, &p).map_err(|e| e.to_string()));
        match result {
            Ok(()) => QString::default(),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                QString::from(e)
            }
        }
    }

    pub fn export_pdf(self: Pin<&mut Self>, path: &QString) -> QString {
        let Some(ed) = self.editor.as_ref() else {
            return QString::from("Nothing to export");
        };
        let p = String::from(path);
        let title = std::path::Path::new(&p)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned());
        let opts = zara_interop::PdfOptions {
            title,
            ..Default::default()
        };
        let pdf = match zara_interop::export_pdf(&ed.doc, &opts) {
            Ok(b) => b,
            Err(e) => return QString::from(e.to_string()),
        };
        // Beside the target, then renamed: a failure never leaves half a file behind.
        let tmp = format!("{p}.tmp");
        let result = std::fs::write(&tmp, pdf)
            .and_then(|()| std::fs::rename(&tmp, &p))
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                e.to_string()
            });
        match result {
            Ok(()) => QString::default(),
            Err(e) => QString::from(e),
        }
    }

    pub fn export_svg(self: Pin<&mut Self>, path: &QString) -> QString {
        let Some(ed) = self.editor.as_ref() else {
            return QString::from("Nothing to export");
        };
        let svg = zara_doc::svg::to_svg(&ed.doc);
        let p = String::from(path);
        // Beside the target, then renamed: a failure never leaves half a file behind.
        let tmp = format!("{p}.tmp");
        let result = std::fs::write(&tmp, svg)
            .and_then(|()| std::fs::rename(&tmp, &p))
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                e.to_string()
            });
        match result {
            Ok(()) => QString::default(),
            Err(e) => QString::from(e),
        }
    }

    pub fn save_file(mut self: Pin<&mut Self>, path: &QString) -> QString {
        let p = String::from(path);
        let Some(ed) = self.editor.as_ref() else {
            return QString::from("Nothing to save");
        };
        // Write beside the target and rename, so a failure never leaves a half-written file.
        let tmp = format!("{p}.tmp");
        let result = (|| -> Result<(), String> {
            let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
            let mut w = std::io::BufWriter::new(f);
            ed.doc.save(&mut w).map_err(|e| e.to_string())?;
            std::io::Write::flush(&mut w).map_err(|e| e.to_string())?;
            w.into_inner()
                .map_err(|e| e.to_string())?
                .sync_all()
                .map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
        })();
        match result {
            Ok(()) => {
                let state = ed.state_id();
                let this = self.as_mut().rust_mut().get_mut();
                this.saved_state = state;
                self.as_mut().set_file_path(path.clone());
                self.sync();
                QString::default()
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                QString::from(format!("Could not save {p}: {e}").as_str())
            }
        }
    }

    /// Push the backend state into the QML-visible properties.
    fn sync(mut self: Pin<&mut Self>) {
        self.as_mut().text_refresh();
        self.as_mut().corner_refresh();
        let snap = self.snapshot();
        self.as_mut().set_object_count(snap.objects);
        self.as_mut().set_selection_count(snap.selected);
        let (x, y, w, h) = snap.bounds.map_or((0.0, 0.0, 0.0, 0.0), |b| {
            (b.x0, b.y0, b.width(), b.height())
        });
        self.as_mut().set_sel_x(x);
        self.as_mut().set_sel_y(y);
        self.as_mut().set_sel_w(w);
        self.as_mut().set_sel_h(h);
        let (gw, gh) = snap.geom.map_or((0.0, 0.0), |g| (g.width(), g.height()));
        self.as_mut().set_geom_w(gw);
        self.as_mut().set_geom_h(gh);
        self.as_mut().set_geom_angle(snap.angle.unwrap_or(0.0));
        self.as_mut().set_angle_ok(snap.angle.is_some());
        self.as_mut().set_can_undo(snap.can_undo);
        self.as_mut().set_can_redo(snap.can_redo);
        self.as_mut().set_modified(snap.modified);
        self.as_mut()
            .set_layers_json(QString::from(snap.layers.as_str()));
        self.as_mut()
            .set_nodes_json(QString::from(snap.nodes.0.as_str()));
        self.as_mut().set_node_selected(snap.nodes.1);
        self.as_mut().set_node_smooth(snap.nodes.2);
        // The panel shows the first shape's style; with nothing selected it keeps the last.
        if let Some(st) = &snap.style {
            let (fill, fill_on) = match &st.fill {
                Some(p) => (
                    color_string(p.primary_color().unwrap_or([0, 0, 0, 255])),
                    true,
                ),
                None => (self.style_fill.to_string(), false),
            };
            let (stroke, stroke_on, width) = match &st.stroke {
                Some(k) => (
                    color_string(k.paint.primary_color().unwrap_or([0, 0, 0, 255])),
                    true,
                    k.width,
                ),
                None => (
                    self.style_stroke.to_string(),
                    false,
                    self.style_stroke_width,
                ),
            };
            self.as_mut().set_style_fill(QString::from(fill.as_str()));
            self.as_mut().set_style_fill_on(fill_on);
            self.as_mut()
                .set_style_stroke(QString::from(stroke.as_str()));
            self.as_mut().set_style_stroke_on(stroke_on);
            self.as_mut().set_style_stroke_width(width);
            let t = st.transparency;
            self.as_mut().set_transparency_mode(match t.mode() {
                TransparencyMode::None => 0,
                TransparencyMode::Flat => 1,
                TransparencyMode::Linear => 2,
                TransparencyMode::Radial => 3,
            });
            self.as_mut().set_transparency_start(t.start() * 100.0);
            self.as_mut().set_transparency_end(t.end() * 100.0);
            self.as_mut().set_transparency_angle(t.angle());
        }
        self.as_mut().set_busy(snap.busy);
    }

    pub fn press(mut self: Pin<&mut Self>, x: f64, y: f64, tol: f64, shift: bool) -> i32 {
        let this = self.as_mut().rust_mut().get_mut();
        this.seal_history();
        let Some(ed) = this.editor.as_ref() else {
            return 0;
        };
        let action = this.selection.press(&ed.doc, Point::new(x, y), tol, shift);
        self.as_mut().sync();
        match action {
            PressAction::Marquee => 0,
            PressAction::Move => 1,
            PressAction::Deselected => 2,
        }
    }

    pub fn marquee(
        mut self: Pin<&mut Self>,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        touch: bool,
        additive: bool,
    ) {
        let this = self.as_mut().rust_mut().get_mut();
        this.seal_history();
        let Some(ed) = this.editor.as_ref() else {
            return;
        };
        let r = KRect::new(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
        let mode = if touch {
            RectMode::Touch
        } else {
            RectMode::Contain
        };
        this.selection.select_rect(&ed.doc, r, mode, additive);
        self.sync();
    }

    pub fn select_all(mut self: Pin<&mut Self>) {
        let this = self.as_mut().rust_mut().get_mut();
        this.seal_history();
        if let Some(ed) = this.editor.as_ref() {
            this.selection.select_all(&ed.doc);
        }
        self.sync();
    }

    pub fn clear_selection(mut self: Pin<&mut Self>) {
        let this = self.as_mut().rust_mut().get_mut();
        this.seal_history();
        this.selection.clear();
        self.sync();
    }

    pub fn begin_move(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let (Some(ed), Some(full)) = (this.editor.as_ref(), this.full_scene.clone()) else {
                return;
            };
            if this.selection.is_empty() || this.move_active {
                return;
            }
            let Some(bounds) = this.selection.bounds(&ed.doc) else {
                return;
            };
            let ids: HashSet<u64> = this
                .selection
                .shape_ids(&ed.doc)
                .into_iter()
                .map(|i| i.0)
                .collect();
            // Overlay = the selected objects, in paint order; background = everything but them.
            let mut at: Vec<usize> = ids
                .iter()
                .filter_map(|i| this.full_index.get(i).copied())
                .collect();
            at.sort_unstable();
            let moving: Vec<_> = at.iter().map(|&i| full.objects[i].clone()).collect();
            this.overlay_scene = Some(Arc::new(Scene {
                objects: Arc::new(moving),
                hidden: Arc::default(),
            }));
            this.scene = Some(Arc::new(full.with_hidden(ids)));
            this.move_active = true;
            this.move_box = Some(bounds);
            this.xform = Affine::IDENTITY;
            // Re-render the tiles under the selection without it, then draw it on its own layer.
            this.invalidate(bounds.inflate(2.0, 2.0));
            this.request_overlay(bounds.inflate(2.0, 2.0));
            this.request_tiles();
        }
        self.sync();
    }

    pub fn commit_move(mut self: Pin<&mut Self>, dx: f64, dy: f64) {
        self.as_mut()
            .finish_drag(Affine::translate((dx, dy)), dx.hypot(dy) < 1e-9);
    }

    pub fn commit_transform(mut self: Pin<&mut Self>) {
        let xf = self.xform;
        self.as_mut().finish_drag(xf, xf == Affine::IDENTITY);
    }

    /// End a drag: apply `xf` to the selection as one undo step, or, if nothing
    /// changed, restore the tiles hidden while it was dragged.
    fn finish_drag(mut self: Pin<&mut Self>, xf: Affine, unchanged: bool) {
        let was_live = {
            let this = self.as_mut().rust_mut().get_mut();
            if !this.move_active && this.live.is_none() {
                return;
            }
            let live = this.live.take().is_some();
            let bounds = this
                .editor
                .as_ref()
                .and_then(|e| this.selection.bounds(&e.doc));
            this.end_move();
            this.move_box = None;
            this.xform = Affine::IDENTITY;
            if live {
                // The shapes were edited as the drag went; an unchanged or aborted drag takes
                // the whole run back, anything else just ends it.
                let mut dirty = None;
                if let Some(ed) = this.editor.as_mut() {
                    if (unchanged || !xf.is_finite()) && this.live_edited {
                        dirty = ed.undo().ok().flatten();
                    }
                    ed.seal();
                }
                this.live_edited = false;
                if dirty.is_some() {
                    this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
                }
            } else if unchanged || !xf.is_finite() {
                if let Some(b) = bounds {
                    this.after_edit(Some(b.inflate(2.0, 2.0)));
                }
            } else if let Some(ed) = this.editor.as_mut() {
                let cmd = ed.doc.transform_command(this.selection.ids(), xf);
                let dirty = ed.exec(cmd).ok().flatten();
                this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
            }
            live
        };
        if was_live {
            self.as_mut().set_live_resize(false);
        }
        self.as_mut().publish_transform();
        self.as_mut().clear_guides();
        self.sync();
    }

    fn set_guides(mut self: Pin<&mut Self>, s: &Snapped) {
        self.as_mut().set_has_guide_x(s.guide_x.is_some());
        self.as_mut().set_has_guide_y(s.guide_y.is_some());
        if let Some(x) = s.guide_x {
            self.as_mut().set_guide_x(x);
        }
        if let Some(y) = s.guide_y {
            self.as_mut().set_guide_y(y);
        }
    }

    pub fn clear_guides(self: Pin<&mut Self>) {
        self.set_guides(&Snapped::default());
    }

    pub fn update_move(mut self: Pin<&mut Self>, dx: f64, dy: f64, bypass: bool) {
        let snapped = {
            let this = self.as_ref();
            match (&this.editor, this.move_box) {
                (Some(ed), Some(b)) if this.move_active => snap::snap_box(
                    &ed.doc,
                    b + zara_doc::kurbo::Vec2::new(dx, dy),
                    &this.snap_config(bypass),
                    &this.dragged_ids(),
                ),
                _ => Snapped::default(),
            }
        };
        self.as_mut().set_mv_dx(dx + snapped.dx);
        self.as_mut().set_mv_dy(dy + snapped.dy);
        self.set_guides(&snapped);
    }

    /// Mirror `xform` into the `xfA`..`xfF` properties for the QML overlay.
    fn publish_transform(mut self: Pin<&mut Self>) {
        let [a, b, c, d, e, f] = self.xform.as_coeffs();
        self.as_mut().set_xf_a(a);
        self.as_mut().set_xf_b(b);
        self.as_mut().set_xf_c(c);
        self.as_mut().set_xf_d(d);
        self.as_mut().set_xf_e(e);
        self.as_mut().set_xf_f(f);
    }

    pub fn hit_handle(&self, x: f64, y: f64, tol: f64, gap: f64) -> i32 {
        let Some(ed) = self.editor.as_ref() else {
            return -1;
        };
        let Some(b) = self.selection.bounds(&ed.doc) else {
            return -1;
        };
        handles::hit_handle(b, Point::new(x, y), tol, gap).map_or(-1, Handle::index)
    }

    pub fn update_transform(
        mut self: Pin<&mut Self>,
        handle: i32,
        from_x: f64,
        from_y: f64,
        to_x: f64,
        to_y: f64,
        flags: i32,
    ) {
        let mut guides = Snapped::default();
        let mut started_live = false;
        {
            let this = self.as_mut().rust_mut().get_mut();
            let (Some(b), Some(h)) = (this.move_box, Handle::from_index(handle)) else {
                return;
            };
            if !this.move_active && this.live.is_none() {
                return;
            }
            let opts = DragOpts {
                constrain: flags & FLAG_CONSTRAIN != 0,
                from_center: flags & FLAG_FROM_CENTER != 0,
            };
            let (from, mut to) = (Point::new(from_x, from_y), Point::new(to_x, to_y));
            // Scaling: snap where the dragged handle itself ends up, on the axes it moves.
            if let (Handle::Scale(i), Some(ed)) = (h, this.editor.as_ref()) {
                let target = handles::handle_point(b, h, 0.0) + (to - from);
                let cfg = this.snap_config(flags & FLAG_BYPASS != 0);
                let s = snap::snap_point(&ed.doc, target, &cfg, &this.dragged_ids());
                let (moves_x, moves_y) = (i % 4 != 1, i % 4 != 3);
                if moves_x {
                    to.x += s.dx;
                    guides.guide_x = s.guide_x;
                }
                if moves_y {
                    to.y += s.dy;
                    guides.guide_y = s.guide_y;
                }
            }
            this.xform = handles::drag_transform(b, h, from, to, opts);
            if matches!(h, Handle::Scale(_))
                && this.live.is_none()
                && this.move_active
                && this.live_eligible()
            {
                this.start_live();
                started_live = true;
            }
            this.apply_live();
        }
        if started_live {
            self.as_mut().set_live_resize(true);
        }
        self.as_mut().set_guides(&guides);
        self.as_mut().publish_transform();
        if self.live.is_some() {
            self.sync(); // the shapes themselves changed: refresh the selection's size and style
        }
    }

    pub fn update_preview(
        mut self: Pin<&mut Self>,
        tool: i32,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        flags: i32,
    ) {
        let Some(tool) = ShapeTool::from_index(tool) else {
            return;
        };
        let opts = ShapeOpts {
            constrain: flags & FLAG_CONSTRAIN != 0,
            from_center: flags & FLAG_FROM_CENTER != 0,
        };
        let (a, b, snapped) = self.snapped_drag(x0, y0, x1, y1, flags & FLAG_BYPASS != 0);
        let (p, q) = if tool == ShapeTool::Line {
            tools::drag_line(a, b, opts)
        } else {
            let r = tools::drag_rect(a, b, opts);
            (Point::new(r.x0, r.y0), Point::new(r.x1, r.y1))
        };
        self.as_mut().set_pv_x0(p.x);
        self.as_mut().set_pv_y0(p.y);
        self.as_mut().set_pv_x1(q.x);
        self.as_mut().set_pv_y1(q.y);
        self.set_guides(&snapped);
    }

    pub fn create_shape(
        mut self: Pin<&mut Self>,
        tool: i32,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        flags: i32,
    ) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            let Some(tool) = ShapeTool::from_index(tool) else {
                return;
            };
            let opts = ShapeOpts {
                constrain: flags & FLAG_CONSTRAIN != 0,
                from_center: flags & FLAG_FROM_CENTER != 0,
            };
            let Some(shape) =
                tools::shape_from_drag(tool, Point::new(x0, y0), Point::new(x1, y1), opts)
            else {
                return;
            };
            let shape = tools::with_corner_radius(shape, this.new_corner_radius);
            let Some(layer) = this.target_layer() else {
                return;
            };
            let Some(ed) = this.editor.as_mut() else {
                return;
            };
            let Ok((id, dirty)) = ed.add_shape(layer, shape) else {
                return;
            };
            this.selection.set(&[id]);
            if !this.append_to_scene(id) {
                this.rebuild_scene();
            }
            if let Some(d) = dirty {
                this.invalidate(d.inflate(2.0, 2.0));
            }
            this.request_tiles();
        }
        self.as_mut().clear_guides();
        self.sync();
    }

    pub fn nudge(mut self: Pin<&mut Self>, dx: f64, dy: f64) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            if this.move_active || this.selection.is_empty() {
                return;
            }
            if let Some(ed) = this.editor.as_mut() {
                let cmd = ed.doc.move_command(this.selection.ids(), dx, dy);
                let dirty = ed.exec(cmd).ok().flatten();
                this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
            }
        }
        self.sync();
    }

    pub fn content_bounds(&self) -> QRectF {
        let all = self.editor.as_ref().and_then(|ed| {
            ed.doc
                .roots()
                .iter()
                .filter_map(|l| ed.doc.subtree_bounds(*l))
                .reduce(|a, b| a.union(b))
        });
        all.map_or(QRectF::default(), |b| {
            QRectF::new(b.x0, b.y0, b.width(), b.height())
        })
    }

    pub fn delete_selection(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            if let Some(ed) = this.editor.as_mut() {
                if !this.selection.is_empty() {
                    let cmd = ed.doc.delete_command(this.selection.ids());
                    let dirty = ed.exec(cmd).ok().flatten();
                    this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
                }
            }
        }
        self.sync();
    }

    pub fn undo(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            if let Some(ed) = this.editor.as_mut() {
                let dirty = ed.undo().ok().flatten();
                this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
            }
        }
        self.sync();
    }

    pub fn redo(mut self: Pin<&mut Self>) {
        {
            let this = self.as_mut().rust_mut().get_mut();
            if let Some(ed) = this.editor.as_mut() {
                let dirty = ed.redo().ok().flatten();
                this.after_edit(dirty.map(|d| d.inflate(2.0, 2.0)));
            }
        }
        self.sync();
    }

    pub fn update_view(
        mut self: Pin<&mut Self>,
        width: f64,
        height: f64,
        pan_x: f64,
        pan_y: f64,
        zoom_index: i32,
        dpr: f64,
    ) {
        let t0 = Instant::now();
        let busy = {
            let this = self.as_mut().rust_mut().get_mut();
            this.view = View {
                width,
                height,
                pan_x,
                pan_y,
                zoom_index,
                dpr,
            };
            this.request_tiles();
            !this.inflight.is_empty()
        };
        let step = snap::effective_grid(GRID_SIZE, level_scale(zoom_index) as f64, GRID_MIN_PX);
        self.as_mut().set_grid_step(step);
        self.as_mut().set_busy(busy);
        MAX_UPDATE_VIEW_NS.fetch_max(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }

    pub fn pump(mut self: Pin<&mut Self>) {
        let t0 = Instant::now();
        let busy = {
            let this = self.as_mut().rust_mut().get_mut();
            let Some(pool) = this.pool.as_ref() else {
                return;
            };
            let mut n = 0u64;
            while let Some(r) = pool.try_recv() {
                n += 1;
                let key = r.req.key;
                this.inflight.remove(&key);
                let Ok(buf) = r.tile else { continue };
                let buf = Arc::new(buf);
                if is_overlay(&key) {
                    // Overlay tiles are never cached; they only matter for the current drag.
                    if this.move_active
                        && key.zoom_level - OVERLAY_KEY_OFFSET == this.zoom_key
                        && !this.canvas.is_null()
                    {
                        unsafe { give_overlay_tile(this.canvas, key, &buf) };
                    }
                    continue;
                }
                this.cache.insert(key, buf.clone());
                if key.zoom_level == this.zoom_key && !this.canvas.is_null() {
                    unsafe { give_tile(this.canvas, key, &buf) };
                    this.delivered.insert(key);
                }
            }
            MAX_TILES_PER_PUMP.fetch_max(n, Ordering::Relaxed);
            !this.inflight.is_empty()
        };
        self.as_mut().set_busy(busy);
        MAX_PUMP_NS.fetch_max(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }

    pub fn screenshot_path(&self) -> QString {
        QString::from(
            std::env::var("ZARA_SCREENSHOT")
                .unwrap_or_default()
                .as_str(),
        )
    }

    pub fn screenshot_drag(&self) -> QString {
        QString::from(std::env::var("ZARA_SHOT_DRAG").unwrap_or_default().as_str())
    }

    pub fn screenshot_zoom(&self) -> i32 {
        std::env::var("ZARA_SHOT_ZOOM")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    pub fn self_test(&self) -> bool {
        std::env::var_os("ZARA_SELFTEST").is_some()
    }

    pub fn stats(&self) -> QString {
        let ms = |a: &AtomicU64| a.load(Ordering::Relaxed) as f64 / 1e6;
        QString::from(
            format!(
                "backend GUI-thread max: updateView {:.2} ms, pump {:.2} ms ({} tiles/pump), scene rebuild {:.2} ms",
                ms(&MAX_UPDATE_VIEW_NS),
                ms(&MAX_PUMP_NS),
                MAX_TILES_PER_PUMP.load(Ordering::Relaxed),
                ms(&MAX_SCENE_BUILD_NS)
            )
            .as_str(),
        )
    }
}
