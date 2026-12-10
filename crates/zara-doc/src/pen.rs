//! The pen tool's path builder: anchors with optional Bézier handles, built up one
//! click at a time, turned into a `BezPath` when finished.

use kurbo::{BezPath, Point, Rect, Vec2};

/// One point on a path. Handles are offsets from `pos`; a zero handle means the path
/// leaves or arrives in a straight line on that side (a corner).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub pos: Point,
    pub handle_in: Vec2,
    pub handle_out: Vec2,
}

impl Anchor {
    pub fn corner(pos: Point) -> Self {
        Self {
            pos,
            handle_in: Vec2::ZERO,
            handle_out: Vec2::ZERO,
        }
    }

    /// Absolute position of the incoming and outgoing control points.
    pub fn control_in(&self) -> Point {
        self.pos + self.handle_in
    }

    pub fn control_out(&self) -> Point {
        self.pos + self.handle_out
    }
}

/// A path under construction.
#[derive(Clone, Debug, Default)]
pub struct PenPath {
    pub anchors: Vec<Anchor>,
    pub closed: bool,
}

/// The fewest anchors a closed path may have: two would be a flat sliver.
const MIN_CLOSED: usize = 3;

impl PenPath {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.anchors.is_empty()
    }

    /// Add a corner anchor at `pos` and return its index.
    pub fn push(&mut self, pos: Point) -> usize {
        self.anchors.push(Anchor::corner(pos));
        self.anchors.len() - 1
    }

    /// Make anchor `i` smooth by dragging out its handle: the outgoing handle follows the
    /// drag and the incoming one mirrors it. A drag of (almost) nothing leaves a corner.
    pub fn set_drag(&mut self, i: usize, drag: Vec2) {
        if let Some(a) = self.anchors.get_mut(i) {
            if drag.hypot2() < 1e-12 {
                a.handle_in = Vec2::ZERO;
                a.handle_out = Vec2::ZERO;
            } else {
                a.handle_out = drag;
                a.handle_in = -drag;
            }
        }
    }

    /// Remove the last anchor (the pen tool's backspace).
    pub fn pop(&mut self) -> Option<Anchor> {
        self.closed = false;
        self.anchors.pop()
    }

    /// Is `p` on the first anchor, so that clicking there would close the path?
    pub fn hits_start(&self, p: Point, tol: f64) -> bool {
        self.anchors.len() >= MIN_CLOSED && !self.closed && (p - self.anchors[0].pos).hypot() <= tol
    }

    /// Close the path. Returns false (and does nothing) if it is too short.
    pub fn close(&mut self) -> bool {
        if self.anchors.len() >= MIN_CLOSED {
            self.closed = true;
        }
        self.closed
    }

    /// Enough anchors to make a path: two for an open one, three for a closed one.
    pub fn is_valid(&self) -> bool {
        self.anchors.len() >= if self.closed { MIN_CLOSED } else { 2 }
    }

    /// The finished path.
    pub fn to_bezpath(&self) -> BezPath {
        self.build(None)
    }

    /// The path so far plus a rubber-band segment from the last anchor to `cursor`, for
    /// the live preview while the pen hovers.
    pub fn preview(&self, cursor: Point) -> BezPath {
        self.build(Some(cursor))
    }

    fn build(&self, cursor: Option<Point>) -> BezPath {
        let mut p = BezPath::new();
        let Some(first) = self.anchors.first() else {
            return p;
        };
        p.move_to(first.pos);
        for w in self.anchors.windows(2) {
            segment(&mut p, &w[0], w[1].control_in(), w[1].pos);
        }
        if self.closed {
            let (last, first) = (self.anchors.last().unwrap(), &self.anchors[0]);
            // A straight closing segment is what ClosePath already draws.
            if last.handle_out != Vec2::ZERO || first.handle_in != Vec2::ZERO {
                segment(&mut p, last, first.control_in(), first.pos);
            }
            p.close_path();
        } else if let (Some(c), Some(last)) = (cursor, self.anchors.last()) {
            segment(&mut p, last, c, c);
        }
        p
    }

    /// World bounds of the anchors and their handles (for dirty rectangles).
    pub fn control_bounds(&self) -> Option<Rect> {
        self.anchors
            .iter()
            .flat_map(|a| [a.pos, a.control_in(), a.control_out()])
            .map(|p| Rect::from_points(p, p))
            .reduce(|a, b| a.union(b))
    }
}

/// A line if the start has no outgoing handle and the end's incoming control sits on
/// the end point; otherwise a cubic.
pub(crate) fn segment(p: &mut BezPath, from: &Anchor, control_in: Point, to: Point) {
    if from.handle_out == Vec2::ZERO && control_in == to {
        p.line_to(to);
    } else {
        p.curve_to(from.control_out(), control_in, to);
    }
}
