//! Node editing: a path as subpaths of anchors with Bézier handles, and the operations
//! the node tool needs (move, drag a handle, add, delete, smooth/corner).

use kurbo::{BezPath, CubicBez, Line, ParamCurveNearest, PathEl, PathSeg, Point, QuadBez, Vec2};

use crate::pen::{segment, Anchor};

/// Which handle of an anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    In,
    Out,
}

/// One connected run of anchors.
#[derive(Clone, Debug, PartialEq)]
pub struct Subpath {
    pub anchors: Vec<Anchor>,
    pub closed: bool,
}

impl Subpath {
    /// The same outline traversed the other way. A closed subpath keeps its first anchor.
    pub fn reversed(&self) -> Subpath {
        let n = self.anchors.len();
        let order: Vec<usize> = if self.closed && n > 0 {
            std::iter::once(0).chain((1..n).rev()).collect()
        } else {
            (0..n).rev().collect()
        };
        Subpath {
            closed: self.closed,
            anchors: order
                .into_iter()
                .map(|i| {
                    let a = self.anchors[i];
                    Anchor {
                        pos: a.pos,
                        handle_in: a.handle_out,
                        handle_out: a.handle_in,
                    }
                })
                .collect(),
        }
    }
}

/// A whole path: one or more subpaths.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodePath {
    pub subpaths: Vec<Subpath>,
}

/// Handles shorter than this count as absent (a corner on that side).
const EPS: f64 = 1e-9;

/// A reference to one anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeRef {
    pub sub: usize,
    pub idx: usize,
}

/// What a point hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeHit {
    Anchor(NodeRef),
    Handle(NodeRef, Side),
}

/// The closest point on the path to a position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentHit {
    pub sub: usize,
    /// The segment runs from anchor `seg` to the next one.
    pub seg: usize,
    pub t: f64,
    pub distance: f64,
}

impl NodePath {
    /// Read a Bézier path. Quadratics are raised to cubics. A closing line (or curve)
    /// that ends exactly on the start is folded into the first anchor, so closed paths
    /// from other programs don't carry a duplicate point.
    pub fn from_bezpath(path: &BezPath) -> NodePath {
        let mut out = NodePath::default();
        let mut cur: Option<Subpath> = None;
        let finish = |out: &mut NodePath, mut sp: Subpath| {
            if sp.closed && sp.anchors.len() > 1 {
                let (first, last) = (sp.anchors[0], *sp.anchors.last().unwrap());
                if (first.pos - last.pos).hypot() < EPS {
                    sp.anchors[0].handle_in = last.handle_in;
                    sp.anchors.pop();
                }
            }
            if !sp.anchors.is_empty() {
                out.subpaths.push(sp);
            }
        };
        for el in path.elements() {
            match *el {
                PathEl::MoveTo(p) => {
                    if let Some(sp) = cur.take() {
                        finish(&mut out, sp);
                    }
                    cur = Some(Subpath {
                        anchors: vec![Anchor::corner(p)],
                        closed: false,
                    });
                }
                PathEl::LineTo(p) => {
                    if let Some(sp) = cur.as_mut() {
                        sp.anchors.push(Anchor::corner(p));
                    }
                }
                PathEl::QuadTo(c, p) => {
                    if let Some(sp) = cur.as_mut() {
                        let p0 = sp.anchors.last().unwrap().pos;
                        let q = QuadBez::new(p0, c, p).raise();
                        push_cubic(sp, q.p1, q.p2, p);
                    }
                }
                PathEl::CurveTo(c1, c2, p) => {
                    if let Some(sp) = cur.as_mut() {
                        push_cubic(sp, c1, c2, p);
                    }
                }
                PathEl::ClosePath => {
                    if let Some(mut sp) = cur.take() {
                        sp.closed = true;
                        finish(&mut out, sp);
                    }
                }
            }
        }
        if let Some(sp) = cur.take() {
            finish(&mut out, sp);
        }
        out
    }

    /// The path these anchors describe.
    pub fn to_bezpath(&self) -> BezPath {
        let mut p = BezPath::new();
        for sp in &self.subpaths {
            let Some(first) = sp.anchors.first() else {
                continue;
            };
            p.move_to(first.pos);
            for w in sp.anchors.windows(2) {
                segment(&mut p, &w[0], w[1].control_in(), w[1].pos);
            }
            if sp.closed {
                let last = sp.anchors.last().unwrap();
                // A straight closing segment is what ClosePath already draws.
                if sp.anchors.len() > 1
                    && (last.handle_out != Vec2::ZERO || first.handle_in != Vec2::ZERO)
                {
                    segment(&mut p, last, first.control_in(), first.pos);
                }
                p.close_path();
            }
        }
        p
    }

    pub fn node_count(&self) -> usize {
        self.subpaths.iter().map(|s| s.anchors.len()).sum()
    }

    pub fn anchor(&self, n: NodeRef) -> Option<&Anchor> {
        self.subpaths.get(n.sub)?.anchors.get(n.idx)
    }

    fn anchor_mut(&mut self, n: NodeRef) -> Option<&mut Anchor> {
        self.subpaths.get_mut(n.sub)?.anchors.get_mut(n.idx)
    }

    /// Is the anchor smooth: both handles present and pointing in opposite directions?
    pub fn is_smooth(&self, n: NodeRef) -> bool {
        self.anchor(n).is_some_and(|a| {
            let (i, o) = (a.handle_in, a.handle_out);
            i.hypot() > EPS
                && o.hypot() > EPS
                && (i.cross(o)).abs() <= 1e-6 * i.hypot() * o.hypot()
                && i.dot(o) < 0.0
        })
    }

    /// Move an anchor and both its handles by `delta`.
    pub fn move_anchor(&mut self, n: NodeRef, delta: Vec2) {
        if let Some(a) = self.anchor_mut(n) {
            a.pos += delta;
        }
    }

    /// Put a handle at the absolute position `to`. On a smooth anchor the opposite
    /// handle turns to stay in line (keeping its own length), unless `independent`.
    pub fn set_handle(&mut self, n: NodeRef, side: Side, to: Point, independent: bool) {
        let smooth = self.is_smooth(n);
        let Some(a) = self.anchor_mut(n) else { return };
        let v = to - a.pos;
        match side {
            Side::Out => {
                a.handle_out = v;
                if smooth && !independent && v.hypot() > EPS {
                    a.handle_in = -v.normalize() * a.handle_in.hypot();
                }
            }
            Side::In => {
                a.handle_in = v;
                if smooth && !independent && v.hypot() > EPS {
                    a.handle_out = -v.normalize() * a.handle_out.hypot();
                }
            }
        }
    }

    /// Remove an anchor, joining its neighbours. Refuses (returning false) if the path
    /// would fall below two anchors (open) or three (closed).
    pub fn delete_anchor(&mut self, n: NodeRef) -> bool {
        let Some(sp) = self.subpaths.get_mut(n.sub) else {
            return false;
        };
        let min = if sp.closed { 3 } else { 2 };
        if n.idx >= sp.anchors.len() || sp.anchors.len() <= min {
            return false;
        }
        sp.anchors.remove(n.idx);
        true
    }

    /// Make an anchor smooth or a corner. Smoothing aims the handles along the line
    /// between its neighbours, at a third of the distance to each (an end anchor with
    /// one neighbour gets handles along the segment). A corner loses both handles.
    pub fn set_smooth(&mut self, n: NodeRef, smooth: bool) {
        if !smooth {
            if let Some(a) = self.anchor_mut(n) {
                a.handle_in = Vec2::ZERO;
                a.handle_out = Vec2::ZERO;
            }
            return;
        }
        let Some(sp) = self.subpaths.get(n.sub) else {
            return;
        };
        let len = sp.anchors.len();
        if n.idx >= len || len < 2 {
            return;
        }
        let pos = sp.anchors[n.idx].pos;
        let prev = if n.idx > 0 {
            Some(sp.anchors[n.idx - 1].pos)
        } else if sp.closed {
            Some(sp.anchors[len - 1].pos)
        } else {
            None
        };
        let next = if n.idx + 1 < len {
            Some(sp.anchors[n.idx + 1].pos)
        } else if sp.closed {
            Some(sp.anchors[0].pos)
        } else {
            None
        };
        let (dir, d_in, d_out) = match (prev, next) {
            (Some(p), Some(q)) => ((q - p), (pos - p).hypot(), (q - pos).hypot()),
            (None, Some(q)) => ((q - pos), 0.0, (q - pos).hypot()),
            (Some(p), None) => ((pos - p), (pos - p).hypot(), 0.0),
            (None, None) => return,
        };
        if dir.hypot() < EPS {
            return;
        }
        let u = dir.normalize();
        let a = &mut self.subpaths[n.sub].anchors[n.idx];
        a.handle_in = -u * d_in / 3.0;
        a.handle_out = u * d_out / 3.0;
    }

    /// Split the segment from anchor `seg` to the next at parameter `t`, adding an
    /// anchor that leaves the curve's shape unchanged. Returns the new anchor.
    pub fn insert_at(&mut self, sub: usize, seg: usize, t: f64) -> Option<NodeRef> {
        let sp = self.subpaths.get_mut(sub)?;
        let len = sp.anchors.len();
        let last_seg = if sp.closed {
            len
        } else {
            len.saturating_sub(1)
        };
        if seg >= last_seg || !(0.0..=1.0).contains(&t) {
            return None;
        }
        let j = (seg + 1) % len;
        let (a, b) = (sp.anchors[seg], sp.anchors[j]);
        let straight = a.handle_out == Vec2::ZERO && b.handle_in == Vec2::ZERO;
        let new = if straight {
            Anchor::corner(a.pos.lerp(b.pos, t))
        } else {
            let (p0, p1, p2, p3) = (a.pos, a.control_out(), b.control_in(), b.pos);
            let (q0, q1, q2) = (p0.lerp(p1, t), p1.lerp(p2, t), p2.lerp(p3, t));
            let (r0, r1) = (q0.lerp(q1, t), q1.lerp(q2, t));
            let s = r0.lerp(r1, t);
            sp.anchors[seg].handle_out = q0 - p0;
            sp.anchors[j].handle_in = q2 - p3;
            Anchor {
                pos: s,
                handle_in: r0 - s,
                handle_out: r1 - s,
            }
        };
        // A closing segment's new anchor goes at the end of the list.
        let at = seg + 1;
        sp.anchors.insert(at, new);
        Some(NodeRef { sub, idx: at })
    }

    /// The anchor or handle under `p`, within `tol`. Handles win over anchors (they sit
    /// on top of the curve), and a handle only counts if it is actually present.
    pub fn hit(&self, p: Point, tol: f64) -> Option<NodeHit> {
        let mut best: Option<(f64, NodeHit)> = None;
        for (s, sp) in self.subpaths.iter().enumerate() {
            for (i, a) in sp.anchors.iter().enumerate() {
                let n = NodeRef { sub: s, idx: i };
                for (side, h) in [(Side::In, a.handle_in), (Side::Out, a.handle_out)] {
                    if h.hypot() <= EPS {
                        continue;
                    }
                    let d = (a.pos + h - p).hypot();
                    if d <= tol && best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, NodeHit::Handle(n, side)));
                    }
                }
            }
        }
        if best.is_some() {
            return best.map(|b| b.1);
        }
        for (s, sp) in self.subpaths.iter().enumerate() {
            for (i, a) in sp.anchors.iter().enumerate() {
                let d = (a.pos - p).hypot();
                if d <= tol && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, NodeHit::Anchor(NodeRef { sub: s, idx: i })));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// The closest point on any segment.
    pub fn nearest_segment(&self, p: Point) -> Option<SegmentHit> {
        let mut best: Option<SegmentHit> = None;
        for (s, sp) in self.subpaths.iter().enumerate() {
            let len = sp.anchors.len();
            let segs = if sp.closed {
                len
            } else {
                len.saturating_sub(1)
            };
            for i in 0..segs {
                let (a, b) = (&sp.anchors[i], &sp.anchors[(i + 1) % len]);
                let seg: PathSeg = if a.handle_out == Vec2::ZERO && b.handle_in == Vec2::ZERO {
                    PathSeg::Line(Line::new(a.pos, b.pos))
                } else {
                    PathSeg::Cubic(CubicBez::new(a.pos, a.control_out(), b.control_in(), b.pos))
                };
                let n = seg.nearest(p, 1e-6);
                if best.is_none_or(|h| n.distance_sq.sqrt() < h.distance) {
                    best = Some(SegmentHit {
                        sub: s,
                        seg: i,
                        t: n.t,
                        distance: n.distance_sq.sqrt(),
                    });
                }
            }
        }
        best
    }

    /// Cut the path at anchor `n`.
    ///
    /// Returns the path with that subpath changed, and, for an interior anchor of an open
    /// subpath, the second half as a subpath of its own (the caller decides where it
    /// goes). On a closed subpath the cut opens it: it now starts and ends at `n`'s
    /// position, with the arriving handle on the last copy and the leaving one on the
    /// first. `None` for an end anchor of an open subpath (nothing to cut).
    pub fn break_at(&self, n: NodeRef) -> Option<(NodePath, Option<Subpath>)> {
        let sp = self.subpaths.get(n.sub)?;
        let len = sp.anchors.len();
        if n.idx >= len {
            return None;
        }
        let mut out = self.clone();
        if sp.closed {
            let mut anchors: Vec<Anchor> =
                (0..len).map(|k| sp.anchors[(n.idx + k) % len]).collect();
            let cut = sp.anchors[n.idx];
            anchors[0].handle_in = Vec2::ZERO;
            anchors.push(Anchor {
                pos: cut.pos,
                handle_in: cut.handle_in,
                handle_out: Vec2::ZERO,
            });
            out.subpaths[n.sub] = Subpath {
                anchors,
                closed: false,
            };
            Some((out, None))
        } else {
            if n.idx == 0 || n.idx + 1 >= len {
                return None;
            }
            let mut first: Vec<Anchor> = sp.anchors[..=n.idx].to_vec();
            first[n.idx].handle_out = Vec2::ZERO;
            let mut second: Vec<Anchor> = sp.anchors[n.idx..].to_vec();
            second[0].handle_in = Vec2::ZERO;
            out.subpaths[n.sub] = Subpath {
                anchors: first,
                closed: false,
            };
            Some((
                out,
                Some(Subpath {
                    anchors: second,
                    closed: false,
                }),
            ))
        }
    }

    /// Apply an affine map to every anchor and handle (e.g. into world space).
    pub fn transformed(&self, m: kurbo::Affine) -> NodePath {
        let mut out = self.clone();
        for sp in &mut out.subpaths {
            for a in &mut sp.anchors {
                let (i, o) = (m * a.control_in(), m * a.control_out());
                a.pos = m * a.pos;
                a.handle_in = i - a.pos;
                a.handle_out = o - a.pos;
            }
        }
        out
    }
}

fn push_cubic(sp: &mut Subpath, c1: Point, c2: Point, p: Point) {
    let last = sp
        .anchors
        .last_mut()
        .expect("a subpath starts with a MoveTo");
    last.handle_out = c1 - last.pos;
    sp.anchors.push(Anchor {
        pos: p,
        handle_in: c2 - p,
        handle_out: Vec2::ZERO,
    });
}
