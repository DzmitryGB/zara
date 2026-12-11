//! Shape creation: turns a drag from one world point to another into the node to add.

use kurbo::{Affine, BezPath, Point, Rect};

use crate::{Command, DocError, Editor, Kind, Node, ObjId, Paint, Stroke, Style, SubTree};

/// The shape tools.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShapeTool {
    Rect,
    Ellipse,
    Line,
}

impl ShapeTool {
    /// 0 rectangle, 1 ellipse, 2 line (the numbering the UI uses).
    pub fn from_index(i: i32) -> Option<ShapeTool> {
        match i {
            0 => Some(ShapeTool::Rect),
            1 => Some(ShapeTool::Ellipse),
            2 => Some(ShapeTool::Line),
            _ => None,
        }
    }
}

/// Modifier behaviour while dragging a new shape.
#[derive(Clone, Copy, Default, Debug)]
pub struct ShapeOpts {
    /// Rectangle and ellipse: make a square or circle. Line: snap to 45 degree steps.
    pub constrain: bool,
    /// Start the drag at the centre instead of a corner or end point.
    pub from_center: bool,
}

/// A shape ready to be added to the document.
#[derive(Clone, Debug)]
pub struct NewShape {
    pub kind: Kind,
    /// Placement in the parent's coordinates (the layer's, which is world space).
    pub transform: Affine,
    pub style: Style,
}

/// Default fill and outline for new closed shapes, and the stroke of new lines.
pub const DEFAULT_FILL: [u8; 4] = [74, 144, 217, 255];
pub const DEFAULT_STROKE: [u8; 4] = [30, 50, 80, 255];

/// Drags shorter than this (world units) in every direction create nothing.
const MIN_EXTENT: f64 = 1e-6;

/// The shape for dragging `tool` from `a` to `b`, or `None` for an empty drag.
pub fn shape_from_drag(tool: ShapeTool, a: Point, b: Point, o: ShapeOpts) -> Option<NewShape> {
    match tool {
        ShapeTool::Rect | ShapeTool::Ellipse => {
            let r = drag_rect(a, b, o);
            if r.width() < MIN_EXTENT || r.height() < MIN_EXTENT {
                return None;
            }
            let style = Style {
                fill: Some(Paint::Solid(DEFAULT_FILL)),
                stroke: Some(Stroke::solid(DEFAULT_STROKE, 1.0)),
                ..Default::default()
            };
            Some(if tool == ShapeTool::Rect {
                NewShape {
                    kind: Kind::Rect {
                        w: r.width(),
                        h: r.height(),
                        radius: 0.0,
                    },
                    transform: Affine::translate((r.x0, r.y0)),
                    style,
                }
            } else {
                NewShape {
                    kind: Kind::Ellipse {
                        rx: r.width() * 0.5,
                        ry: r.height() * 0.5,
                    },
                    transform: Affine::translate(r.center().to_vec2()),
                    style,
                }
            })
        }
        ShapeTool::Line => {
            let (p0, p1) = drag_line(a, b, o);
            if (p1 - p0).hypot() < MIN_EXTENT {
                return None;
            }
            let mut path = BezPath::new();
            path.move_to((0.0, 0.0));
            path.line_to((p1 - p0).to_point());
            Some(NewShape {
                kind: Kind::Path(path),
                transform: Affine::translate(p0.to_vec2()),
                style: Style {
                    fill: None,
                    stroke: Some(Stroke::solid(DEFAULT_STROKE, 2.0)),
                    ..Default::default()
                },
            })
        }
    }
}

/// The object for a finished pen path: closed paths get the default fill and outline,
/// open ones only a stroke. `None` if the path is too short to draw.
pub fn shape_from_pen(path: &crate::pen::PenPath) -> Option<NewShape> {
    if !path.is_valid() {
        return None;
    }
    let bez = path.to_bezpath();
    let origin = path.anchors[0].pos;
    // Store the path relative to its first anchor so moving the object is a pure translate.
    let local = Affine::translate(-origin.to_vec2()) * bez;
    Some(NewShape {
        kind: Kind::Path(local),
        transform: Affine::translate(origin.to_vec2()),
        style: Style {
            fill: path.closed.then_some(Paint::Solid(DEFAULT_FILL)),
            stroke: Some(Stroke::solid(
                DEFAULT_STROKE,
                if path.closed { 1.0 } else { 2.0 },
            )),
            ..Default::default()
        },
    })
}

/// The rectangle a drag from `a` to `b` describes.
pub fn drag_rect(a: Point, b: Point, o: ShapeOpts) -> Rect {
    let mut d = b - a;
    if o.constrain {
        // A square: both sides take the longer one, each keeping the drag's direction.
        let side = d.x.abs().max(d.y.abs());
        d.x = side.copysign(if d.x == 0.0 { 1.0 } else { d.x });
        d.y = side.copysign(if d.y == 0.0 { 1.0 } else { d.y });
    }
    if o.from_center {
        Rect::new(
            a.x - d.x.abs(),
            a.y - d.y.abs(),
            a.x + d.x.abs(),
            a.y + d.y.abs(),
        )
    } else {
        Rect::from_points(a, a + d)
    }
}

/// The end points of a line dragged from `a` to `b`.
pub fn drag_line(a: Point, b: Point, o: ShapeOpts) -> (Point, Point) {
    let mut d = b - a;
    if o.constrain && d.hypot2() > 0.0 {
        let step = std::f64::consts::FRAC_PI_4;
        let angle = (d.atan2() / step).round() * step;
        d = kurbo::Vec2::from_angle(angle) * d.hypot();
    }
    if o.from_center {
        (a - d, a + d)
    } else {
        (a, a + d)
    }
}

/// The largest corner radius a `w` x `h` rectangle can have: half its shorter side, so the
/// corners never overlap. Negative or non-finite requests become 0.
pub fn clamp_radius(radius: f64, w: f64, h: f64) -> f64 {
    if !radius.is_finite() || radius <= 0.0 {
        return 0.0;
    }
    radius.min(w.min(h) * 0.5)
}

/// Round the corners of a new rectangle (clamped, see `clamp_radius`). Other shapes pass
/// through unchanged.
pub fn with_corner_radius(mut shape: NewShape, radius: f64) -> NewShape {
    if let Kind::Rect {
        w, h, radius: r, ..
    } = &mut shape.kind
    {
        *r = clamp_radius(radius, *w, *h);
    }
    shape
}

/// New text with its top-left corner at `at`, filled with the default text colour. `width`
/// makes it area text that wraps there; `None` makes point text.
pub fn text_shape(
    at: Point,
    text: &str,
    style: zara_text::TextStyle,
    width: Option<f64>,
) -> NewShape {
    NewShape {
        kind: Kind::Text {
            text: text.to_string(),
            style,
            width,
        },
        transform: Affine::translate(at.to_vec2()),
        style: Style {
            fill: Some(Paint::Solid(DEFAULT_TEXT)),
            stroke: None,
            ..Default::default()
        },
    }
}

/// The colour new text is filled with.
pub const DEFAULT_TEXT: [u8; 4] = [34, 34, 34, 255];

/// Merge key of the run of edits made by dragging a corner-radius control.
const RADIUS_RUN: u64 = 0x5241_4449;

impl Editor {
    /// Set the corner radius of every rectangle among the selected shapes (clamped per
    /// rectangle to half its shorter side). Others are skipped. A run of calls is one undo
    /// step, so dragging a spin box undoes in one go. Returns the area to repaint, `None` if
    /// nothing changed, and `NothingToDo` if no rectangle was selected.
    pub fn set_corner_radius(
        &mut self,
        ids: &[ObjId],
        radius: f64,
    ) -> Result<Option<Rect>, DocError> {
        let (_, leaves) = crate::pathops::selected_shapes(&self.doc, ids)?;
        let mut any = false;
        let mut cmds = Vec::new();
        for id in leaves {
            if let Some(Node {
                kind: Kind::Rect { w, h, radius: old },
                ..
            }) = self.doc.node(id)
            {
                any = true;
                let new = clamp_radius(radius, *w, *h);
                if (new - old).abs() > 1e-9 {
                    cmds.push(Command::SetKind {
                        id,
                        kind: Kind::Rect {
                            w: *w,
                            h: *h,
                            radius: new,
                        },
                    });
                }
            }
        }
        if !any {
            return Err(DocError::NothingToDo);
        }
        match cmds.len() {
            0 => Ok(None),
            1 => self.exec_merging(cmds.pop().expect("one command"), RADIUS_RUN),
            _ => self.exec_merging(Command::Batch(cmds), RADIUS_RUN),
        }
    }

    /// Add `shape` on top of `parent` as one undo step. Returns the new object's id and
    /// the area to repaint.
    pub fn add_shape(
        &mut self,
        parent: ObjId,
        shape: NewShape,
    ) -> Result<(ObjId, Option<Rect>), DocError> {
        let id = self.doc.alloc_id();
        let index = self.doc.node(parent).map_or(0, |n| n.kind.children().len());
        let node = Node::new(id, shape.kind)
            .with_transform(shape.transform)
            .with_style(shape.style);
        let dirty = self.exec(Command::Add {
            parent: Some(parent),
            index,
            subtree: SubTree::single(node),
        })?;
        Ok((id, dirty))
    }
}
