//! Even-odd fills. The document fills non-zero only, but SVG icons use even-odd for holes all
//! the time. For the common case, contours that nest without crossing, the two rules agree
//! once every other level is wound the opposite way, so converting is just reversing some
//! subpaths and every curve stays exact. Only when contours cross (or a contour crosses
//! itself) is the outline resolved as polygons and refitted to curves.

use kurbo::{BezPath, PathEl, Point};
use rstar::{RTree, RTreeObject, AABB};

use crate::boolean::{resolve_even_odd, tolerance_for};
use crate::nodes::NodePath;

/// A filled region and how it was obtained.
#[derive(Clone, Debug)]
pub struct Converted {
    /// A path the non-zero rule fills exactly like the original under even-odd.
    pub path: BezPath,
    /// True if only subpaths were reversed (curves untouched); false if the outline had to
    /// be resolved as polygons and refitted.
    pub exact: bool,
}

struct Seg {
    a: [f64; 2],
    b: [f64; 2],
    sub: usize,
    idx: usize,
    n: usize,
}

impl RTreeObject for Seg {
    type Envelope = AABB<[f64; 2]>;
    fn envelope(&self) -> Self::Envelope {
        AABB::from_corners(self.a, self.b)
    }
}

/// Convert an even-odd filled `path` to one the non-zero rule fills identically.
pub fn even_odd_to_non_zero(path: &BezPath) -> Converted {
    let bounds = path.control_box();
    let tol = tolerance_for(bounds);
    let np = NodePath::from_bezpath(path);
    let polys: Vec<Vec<Point>> = np
        .subpaths
        .iter()
        .map(|sp| {
            flatten(
                &NodePath {
                    subpaths: vec![sp.clone()],
                }
                .to_bezpath(),
                tol,
            )
        })
        .collect();
    if polys.is_empty() || polys.iter().all(|p| p.len() < 3) {
        return Converted {
            path: path.clone(),
            exact: true,
        };
    }
    if crosses(&polys) {
        return Converted {
            path: resolve_even_odd(path, tol),
            exact: false,
        };
    }
    // No crossings: a contour's depth is how many others contain it.
    let mut out = NodePath {
        subpaths: Vec::new(),
    };
    for (i, sp) in np.subpaths.iter().enumerate() {
        if polys[i].len() < 3 {
            continue;
        }
        let probe = polys[i][0];
        let depth = polys
            .iter()
            .enumerate()
            .filter(|(j, q)| *j != i && q.len() >= 3 && contains(q, probe))
            .count();
        let area = signed_area(&polys[i]);
        // Even depths wind one way, odd depths the other, so holes cancel their parent.
        let want_positive = depth % 2 == 0;
        let mut sp = sp.clone();
        if (area > 0.0) != want_positive {
            sp = sp.reversed();
        }
        out.subpaths.push(sp);
    }
    Converted {
        path: out.to_bezpath(),
        exact: true,
    }
}

fn flatten(path: &BezPath, tol: f64) -> Vec<Point> {
    let mut pts: Vec<Point> = Vec::new();
    kurbo::flatten(path.elements().iter().copied(), tol, |el| match el {
        PathEl::MoveTo(p) | PathEl::LineTo(p) => pts.push(p),
        _ => {}
    });
    if pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    pts
}

fn signed_area(p: &[Point]) -> f64 {
    let mut a = 0.0;
    for i in 0..p.len() {
        let (u, v) = (p[i], p[(i + 1) % p.len()]);
        a += u.x * v.y - v.x * u.y;
    }
    a * 0.5
}

/// Even-odd point in polygon.
fn contains(poly: &[Point], p: Point) -> bool {
    let mut inside = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if p.x < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Do any two edges of the polygons touch or cross, other than neighbours in one polygon?
fn crosses(polys: &[Vec<Point>]) -> bool {
    let mut segs: Vec<Seg> = Vec::new();
    for (sub, p) in polys.iter().enumerate() {
        let n = p.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let (a, b) = (p[i], p[(i + 1) % n]);
            segs.push(Seg {
                a: [a.x, a.y],
                b: [b.x, b.y],
                sub,
                idx: i,
                n,
            });
        }
    }
    let tree = RTree::bulk_load(segs);
    for s in tree.iter() {
        for t in tree.locate_in_envelope_intersecting(s.envelope()) {
            if std::ptr::eq(s, t) {
                continue;
            }
            if s.sub == t.sub {
                let d = s.idx.abs_diff(t.idx);
                if d == 1 || d == s.n - 1 {
                    continue; // neighbours share an endpoint by construction
                }
            }
            if segments_meet(s.a, s.b, t.a, t.b) {
                return true;
            }
        }
    }
    false
}

fn orient(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Do the closed segments `ab` and `cd` share a point?
fn segments_meet(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let (o1, o2, o3, o4) = (
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    );
    if ((o1 > 0.0) != (o2 > 0.0))
        && ((o3 > 0.0) != (o4 > 0.0))
        && o1 != 0.0
        && o2 != 0.0
        && o3 != 0.0
        && o4 != 0.0
    {
        return true;
    }
    let on = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        orient(p, q, r) == 0.0
            && r[0] >= p[0].min(q[0])
            && r[0] <= p[0].max(q[0])
            && r[1] >= p[1].min(q[1])
            && r[1] <= p[1].max(q[1])
    };
    on(a, b, c) || on(a, b, d) || on(c, d, a) || on(c, d, b)
}
