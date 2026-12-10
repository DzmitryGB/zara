//! Geometry helpers that need to be right where kurbo's are only usually right.

use kurbo::{BezPath, PathEl, Point};

/// Winding number of `path` around `p`, counting open subpaths as closed (the way they are
/// filled).
///
/// kurbo's own `winding` solves cubics analytically and occasionally gets a point well
/// inside a smooth blob wrong (measured: a few in a thousand for some shapes), which for
/// hit testing means a click that misses a shape selecting it. This flattens the outline
/// finely (the error is far below a pixel at any usable zoom) and counts crossings of a
/// ray towards negative x, which has no such failure mode.
pub fn winding(path: &BezPath, p: Point) -> i32 {
    // Cheap size estimate for the tolerance: the control box contains the curve.
    let tol = {
        let mut b: Option<kurbo::Rect> = None;
        for el in path.elements() {
            let pts: &[Point] = match el {
                PathEl::MoveTo(a) | PathEl::LineTo(a) => std::slice::from_ref(a),
                PathEl::QuadTo(a, b2) => &[*a, *b2],
                PathEl::CurveTo(a, b2, c) => &[*a, *b2, *c],
                PathEl::ClosePath => &[],
            };
            for q in pts {
                let r = kurbo::Rect::from_points(*q, *q);
                b = Some(b.map_or(r, |x| x.union(r)));
            }
        }
        b.map_or(1e-3, |r| {
            (r.width().hypot(r.height()) * 1e-5).clamp(1e-4, 0.01)
        })
    };
    let mut w = 0;
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    let mut open = false;
    let mut edge = |a: Point, b: Point| {
        if (a.y <= p.y) != (b.y <= p.y) {
            let t = (p.y - a.y) / (b.y - a.y);
            if a.x + t * (b.x - a.x) < p.x {
                w += if b.y > a.y { 1 } else { -1 };
            }
        }
    };
    kurbo::flatten(path.elements().iter().copied(), tol, |el| match el {
        PathEl::MoveTo(a) => {
            if open {
                edge(last, start);
            }
            (start, last, open) = (a, a, true);
        }
        PathEl::LineTo(a) => {
            edge(last, a);
            last = a;
        }
        PathEl::ClosePath => {
            edge(last, start);
            last = start;
            open = false;
        }
        _ => {}
    });
    if open {
        edge(last, start);
    }
    w
}
