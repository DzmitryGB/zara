//! Boolean path operations: union, subtract, intersect, exclude.
//!
//! The operands are flattened to polygons, combined with `i_overlay`, and the result is
//! refitted to Bézier curves so a circle minus a circle is still made of curves rather
//! than thousands of line segments.

use std::collections::HashSet;

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use kurbo::simplify::{simplify_bezpath, SimplifyOptLevel, SimplifyOptions};
use kurbo::{Affine, BezPath, Ellipse, PathEl, Point, Rect, RoundedRect, Shape as _};

use crate::{Command, DocError, Document, Editor, Kind, Node, ObjId, SubTree};

/// The four operations. With several operands, `Subtract` removes every other operand
/// from the bottom-most one; the rest combine all operands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolOp {
    Union,
    Subtract,
    Intersect,
    Exclude,
}

impl BoolOp {
    /// 0 union, 1 subtract, 2 intersect, 3 exclude (the numbering the UI uses).
    pub fn from_index(i: i32) -> Option<BoolOp> {
        match i {
            0 => Some(BoolOp::Union),
            1 => Some(BoolOp::Subtract),
            2 => Some(BoolOp::Intersect),
            3 => Some(BoolOp::Exclude),
            _ => None,
        }
    }

    fn rule(self) -> OverlayRule {
        match self {
            BoolOp::Union => OverlayRule::Union,
            BoolOp::Subtract => OverlayRule::Difference,
            BoolOp::Intersect => OverlayRule::Intersect,
            BoolOp::Exclude => OverlayRule::Xor,
        }
    }
}

type Contour = Vec<[f64; 2]>;

/// How much looser the curve refit is than the flattening. It has to be well above it:
/// the curve is fitted to the polygon's edges, not to the original curve, and a tighter
/// fit just chases the facets (a circle comes out as a hundred curves instead of a few).
const REFIT_FACTOR: f64 = 5.0;

/// Corners sharper than this (as a tangent) stay corners when refitting; anything
/// smoother is fitted with a curve. About 15 degrees of turn.
const CORNER_TANGENT: f64 = 0.27;

/// How far a fitted curve may stray from its polygon, as a multiple of the refit
/// accuracy, before the fit is rejected. The fitter's own bound is the accuracy itself;
/// this leaves room for its estimate being loose but catches overshooting handles.
const VERIFY_FACTOR: f64 = 3.0;

/// How many outlines of a result get the slow, compact curve fitter.
const OPTIMIZED_CONTOURS: usize = 8;

/// Flatten each subpath of `path` to a polygon. Open subpaths close implicitly (they are
/// filled that way). Degenerate subpaths with fewer than three points are dropped.
pub fn flatten_contours(path: &BezPath, tol: f64) -> Vec<Contour> {
    let mut out: Vec<Contour> = Vec::new();
    let mut cur: Contour = Vec::new();
    kurbo::flatten(path.elements().iter().copied(), tol, |el| match el {
        PathEl::MoveTo(p) => {
            finish(&mut out, std::mem::take(&mut cur));
            cur.push([p.x, p.y]);
        }
        PathEl::LineTo(p) => cur.push([p.x, p.y]),
        PathEl::ClosePath => finish(&mut out, std::mem::take(&mut cur)),
        _ => {}
    });
    finish(&mut out, cur);
    out
}

fn finish(out: &mut Vec<Contour>, mut c: Contour) {
    if c.len() > 1 && c.first() == c.last() {
        c.pop();
    }
    if c.len() >= 3 {
        out.push(c);
    }
}

/// Combine `operands` (bottom to top, in one coordinate space). The result may have
/// several subpaths, including holes (wound opposite to their outlines). It is empty if
/// nothing is left. `tol` is the flattening tolerance; the curve refit may deviate by up
/// to `REFIT_FACTOR` times that.
pub fn combine(operands: &[BezPath], op: BoolOp, tol: f64) -> BezPath {
    refit(&combine_polygons(operands, op, tol), tol * REFIT_FACTOR)
}

/// The same operation, but returning the exact polygon result of the overlay (outlines
/// counterclockwise, holes clockwise) before it is refitted to curves.
pub fn combine_polygons(operands: &[BezPath], op: BoolOp, tol: f64) -> Vec<Vec<[f64; 2]>> {
    let mut it = operands.iter();
    let Some(first) = it.next() else {
        return Vec::new();
    };
    let mut acc: Vec<Contour> = flatten_contours(first, tol);
    for next in it {
        let clip = flatten_contours(next, tol);
        let shapes = acc.overlay(&clip, op.rule(), FillRule::NonZero);
        // Outlines come out counterclockwise and holes clockwise, which is what the
        // non-zero fill rule needs to keep holes empty.
        acc = shapes.into_iter().flatten().collect();
    }
    acc
}

/// One edge of a polygon, for nearest-edge queries.
struct Edge {
    a: [f64; 2],
    b: [f64; 2],
}

impl rstar::RTreeObject for Edge {
    type Envelope = rstar::AABB<[f64; 2]>;
    fn envelope(&self) -> Self::Envelope {
        rstar::AABB::from_corners(self.a, self.b)
    }
}

impl rstar::PointDistance for Edge {
    fn distance_2(&self, p: &[f64; 2]) -> f64 {
        let line = kurbo::Line::new(
            Point::new(self.a[0], self.a[1]),
            Point::new(self.b[0], self.b[1]),
        );
        kurbo::ParamCurveNearest::nearest(&line, Point::new(p[0], p[1]), 1e-9).distance_sq
    }
}

/// Is every sampled point of `fitted` within `limit` of some edge of the polygon?
fn stays_near(fitted: &BezPath, tree: &rstar::RTree<Edge>, limit: f64) -> bool {
    use kurbo::ParamCurve;
    use rstar::PointDistance;
    fitted.segments().all(|seg| {
        (0..=8).all(|k| {
            let p = seg.eval(k as f64 / 8.0);
            tree.nearest_neighbor([p.x, p.y])
                .is_some_and(|e| e.distance_2(&[p.x, p.y]) <= limit * limit)
        })
    })
}

/// Turn polygons into a path of lines and curves within `accuracy` of them.
///
/// Each outline is fitted on its own and the fit is checked against the polygon. If it
/// strays (curve fitting can overshoot on long nearly straight runs), other settings are
/// tried, and in the worst case the polygon itself is kept: bigger, but always right.
fn refit(contours: &[Contour], accuracy: f64) -> BezPath {
    let mut out = BezPath::new();
    for (n, c) in contours.iter().enumerate() {
        let mut poly = BezPath::new();
        poly.move_to(Point::new(c[0][0], c[0][1]));
        for p in &c[1..] {
            poly.line_to(Point::new(p[0], p[1]));
        }
        // The closing edge is explicit so the fit sees it like any other.
        poly.line_to(Point::new(c[0][0], c[0][1]));
        poly.close_path();

        let tree = rstar::RTree::bulk_load(
            (0..c.len())
                .map(|i| Edge {
                    a: c[i],
                    b: c[(i + 1) % c.len()],
                })
                .collect(),
        );
        // The optimising fitter makes much more compact results but costs tens of
        // milliseconds per outline, so only the first few outlines get it; a union of
        // hundreds of shapes must not stall the UI.
        let attempts = if n < OPTIMIZED_CONTOURS {
            vec![
                (SimplifyOptLevel::Optimize, CORNER_TANGENT),
                (SimplifyOptLevel::Subdivide, CORNER_TANGENT),
                (SimplifyOptLevel::Optimize, CORNER_TANGENT * 0.4),
            ]
        } else {
            vec![
                (SimplifyOptLevel::Subdivide, CORNER_TANGENT),
                (SimplifyOptLevel::Subdivide, CORNER_TANGENT * 0.4),
            ]
        };
        let fitted = attempts.into_iter().find_map(|(level, thresh)| {
            let opts = SimplifyOptions::default()
                .angle_thresh(thresh)
                .opt_level(level);
            let f = straighten(
                &simplify_bezpath(poly.elements().iter().copied(), accuracy, &opts),
                accuracy,
            );
            stays_near(&f, &tree, accuracy * VERIFY_FACTOR).then_some(f)
        });
        out.extend(fitted.unwrap_or(poly).elements().iter().copied());
    }
    out
}

/// Replace cubics whose control points hug the chord by lines, so straight edges stay
/// straight.
fn straighten(path: &BezPath, tol: f64) -> BezPath {
    let mut out = BezPath::new();
    let mut last = Point::ZERO;
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                out.move_to(p);
                last = p;
            }
            PathEl::LineTo(p) => {
                out.line_to(p);
                last = p;
            }
            PathEl::CurveTo(a, b, p) => {
                // Perpendicular distance to the chord's *line*: a nearly straight run can
                // be fitted with a control point that overshoots the end along the line,
                // which would poke past the corner if kept as a curve.
                let d = p - last;
                let len = d.hypot();
                let off = |q: Point| ((q - last).cross(d) / len).abs();
                if len > 0.0 && off(a) <= tol * 0.5 && off(b) <= tol * 0.5 {
                    out.line_to(p);
                } else {
                    out.curve_to(a, b, p);
                }
                last = p;
            }
            PathEl::QuadTo(a, p) => {
                out.quad_to(a, p);
                last = p;
            }
            PathEl::ClosePath => out.close_path(),
        }
    }
    out
}

/// A flattening tolerance suited to shapes of this size: fine enough that the result is
/// indistinguishable at high zoom (the refit adds up to `REFIT_FACTOR` times as much),
/// loose enough to stay fast.
pub fn tolerance_for(bounds: Rect) -> f64 {
    let diag = bounds.width().hypot(bounds.height());
    (diag * 5e-6).clamp(1e-5, 0.005)
}

/// An operand's outline in world space.
fn world_outline(doc: &Document, id: ObjId, tol: f64) -> Option<BezPath> {
    let n = doc.node(id)?;
    let local = match &n.kind {
        Kind::Path(p) => p.clone(),
        Kind::Rect { w, h, radius } if *radius > 0.0 => {
            RoundedRect::new(0.0, 0.0, *w, *h, *radius).to_path(tol)
        }
        Kind::Rect { w, h, .. } => Rect::new(0.0, 0.0, *w, *h).to_path(tol),
        Kind::Ellipse { rx, ry } => Ellipse::new((0.0, 0.0), (*rx, *ry), 0.0).to_path(tol),
        _ => return None,
    };
    Some(doc.world_transform(id)? * local)
}

impl Editor {
    /// Combine the selected shapes (and everything inside selected groups) into one path
    /// that replaces them, as a single undo step. The result takes the style of the
    /// bottom-most operand and sits where that operand was.
    ///
    /// Errors, leaving the document untouched: fewer than two shapes, or an empty result
    /// (for example subtracting something that covers the whole shape).
    pub fn boolean_op(
        &mut self,
        ids: &[ObjId],
        op: BoolOp,
    ) -> Result<(ObjId, Option<Rect>), DocError> {
        let want: HashSet<ObjId> = ids.iter().copied().collect();
        for id in ids {
            let n = self.doc.node(*id).ok_or(DocError::NoSuchNode(*id))?;
            if n.parent.is_none() {
                return Err(DocError::WrongKind(*id)); // a layer is not an operand
            }
        }
        // Walk the document in paint order, collecting the selected roots (selected
        // nodes with no selected ancestor) and the leaf shapes under them.
        let (mut roots, mut leaves) = (Vec::new(), Vec::new());
        let mut stack: Vec<(ObjId, bool)> =
            self.doc.roots().iter().rev().map(|r| (*r, false)).collect();
        while let Some((id, inside)) = stack.pop() {
            let Some(n) = self.doc.node(id) else { continue };
            let selected = want.contains(&id);
            if selected && !inside {
                roots.push(id);
            }
            let inside = inside || selected;
            if n.kind.is_container() {
                stack.extend(n.kind.children().iter().rev().map(|c| (*c, inside)));
            } else if inside && self.doc.is_visible(id) {
                leaves.push(id);
            }
        }
        if leaves.len() < 2 {
            return Err(DocError::TooFewShapes);
        }

        let bounds = leaves
            .iter()
            .filter_map(|l| self.doc.bounds_of(*l))
            .reduce(|a, b| a.union(b))
            .ok_or(DocError::TooFewShapes)?;
        let tol = tolerance_for(bounds);
        let outlines: Vec<BezPath> = leaves
            .iter()
            .filter_map(|l| world_outline(&self.doc, *l, tol))
            .collect();
        let world = combine(&outlines, op, tol);
        if world.elements().is_empty() {
            return Err(DocError::EmptyResult);
        }

        // The result goes where the bottom-most operand was.
        let lowest = roots[0];
        let parent = self
            .doc
            .node(lowest)
            .and_then(|n| n.parent)
            .ok_or(DocError::BadIndex)?;
        let index = self
            .doc
            .node(parent)
            .and_then(|p| p.kind.children().iter().position(|c| *c == lowest))
            .ok_or(DocError::BadIndex)?;
        let inv = self
            .doc
            .world_transform(parent)
            .map(|t| t.inverse())
            .filter(|t| t.determinant().is_finite())
            .unwrap_or(Affine::IDENTITY);

        // Style from the bottom-most operand; borrow a fill from another if it has none.
        let mut style = self
            .doc
            .node(leaves[0])
            .map(|n| n.style.clone())
            .unwrap_or_default();
        if style.fill.is_none() {
            style.fill = leaves
                .iter()
                .filter_map(|l| self.doc.node(*l))
                .find_map(|n| n.style.fill.clone());
        }
        let id = self.doc.alloc_id();
        let node = Node::new(id, Kind::Path(inv * world)).with_style(style);

        let mut cmds: Vec<Command> = roots.iter().map(|r| Command::Remove { id: *r }).collect();
        cmds.push(Command::Add {
            parent: Some(parent),
            index,
            subtree: SubTree::single(node),
        });
        let dirty = self.exec(Command::Batch(cmds))?;
        Ok((id, dirty))
    }
}
