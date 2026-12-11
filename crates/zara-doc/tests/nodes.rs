use kurbo::{Affine, BezPath, ParamCurve, PathEl, PathSeg, Point, Vec2};
use zara_doc::nodes::*;
use zara_doc::pen::Anchor;

fn pt(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

fn n(sub: usize, idx: usize) -> NodeRef {
    NodeRef { sub, idx }
}

/// Square-ish closed path: corners at the first, third and fourth anchors, a smooth top.
fn arch() -> NodePath {
    let mut p = BezPath::new();
    p.move_to((0.0, 100.0));
    p.curve_to((0.0, 40.0), (40.0, 0.0), (100.0, 0.0));
    p.curve_to((160.0, 0.0), (200.0, 40.0), (200.0, 100.0));
    p.close_path();
    NodePath::from_bezpath(&p)
}

fn sample(p: &BezPath, k: usize) -> Vec<Point> {
    let mut out = Vec::new();
    for seg in p.segments() {
        for i in 0..k {
            out.push(seg.eval(i as f64 / k as f64));
        }
    }
    out
}

fn max_gap(a: &[Point], b: &[Point]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (*x - *y).hypot())
        .fold(0.0, f64::max)
}

#[test]
fn a_path_round_trips_through_nodes() {
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((50.0, 0.0));
    p.curve_to((70.0, 0.0), (90.0, 20.0), (90.0, 40.0));
    p.line_to((0.0, 40.0));
    p.close_path();
    let np = NodePath::from_bezpath(&p);
    assert_eq!(np.node_count(), 4);
    assert!(np.subpaths[0].closed);
    assert_eq!(np.to_bezpath().elements(), p.elements());
}

#[test]
fn quadratics_become_cubics_that_trace_the_same_curve() {
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.quad_to((50.0, 80.0), (100.0, 0.0));
    let np = NodePath::from_bezpath(&p);
    assert_eq!(np.node_count(), 2);
    assert!(max_gap(&sample(&p, 20), &sample(&np.to_bezpath(), 20)) < 1e-9);
}

#[test]
fn a_closing_segment_that_returns_to_the_start_is_folded_in() {
    // As written by SVG: the last curve ends on the first point, then Z.
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((100.0, 0.0));
    p.curve_to((100.0, 60.0), (40.0, 60.0), (0.0, 0.0));
    p.close_path();
    let np = NodePath::from_bezpath(&p);
    assert_eq!(np.node_count(), 2, "no duplicate of the start point");
    assert_eq!(np.subpaths[0].anchors[0].handle_in, Vec2::new(40.0, 60.0));
    assert!(max_gap(&sample(&p, 20), &sample(&np.to_bezpath(), 20)) < 1e-9);
}

#[test]
fn several_subpaths_stay_separate() {
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((10.0, 0.0));
    p.move_to((50.0, 50.0));
    p.line_to((60.0, 50.0));
    p.line_to((60.0, 60.0));
    p.close_path();
    let np = NodePath::from_bezpath(&p);
    assert_eq!(np.subpaths.len(), 2);
    assert_eq!(
        (np.subpaths[0].closed, np.subpaths[1].closed),
        (false, true)
    );
    assert_eq!(np.to_bezpath().elements(), p.elements());
}

#[test]
fn moving_an_anchor_carries_its_handles() {
    let mut np = arch();
    let before = np.anchor(n(0, 1)).copied().unwrap();
    np.move_anchor(n(0, 1), Vec2::new(5.0, -7.0));
    let a = np.anchor(n(0, 1)).unwrap();
    assert_eq!(a.pos, before.pos + Vec2::new(5.0, -7.0));
    assert_eq!(
        (a.handle_in, a.handle_out),
        (before.handle_in, before.handle_out)
    );
}

#[test]
fn dragging_a_smooth_handle_turns_the_opposite_one_and_keeps_its_length() {
    let mut np = arch();
    let top = n(0, 1);
    assert!(np.is_smooth(top), "the arch's top is smooth");
    let in_len = np.anchor(top).unwrap().handle_in.hypot();
    np.set_handle(top, Side::Out, pt(100.0, 50.0), false); // swing it straight down
    let a = np.anchor(top).unwrap();
    assert_eq!(a.handle_out, Vec2::new(0.0, 50.0));
    assert!((a.handle_in.hypot() - in_len).abs() < 1e-9, "length kept");
    assert!(
        a.handle_in.x.abs() < 1e-9 && a.handle_in.y < 0.0,
        "now points straight up"
    );
    assert!(np.is_smooth(top), "still smooth");
}

#[test]
fn independent_dragging_breaks_the_pair() {
    let mut np = arch();
    let top = n(0, 1);
    let before_in = np.anchor(top).unwrap().handle_in;
    np.set_handle(top, Side::Out, pt(100.0, 50.0), true);
    let a = np.anchor(top).unwrap();
    assert_eq!(a.handle_in, before_in, "the other side is untouched");
    assert!(!np.is_smooth(top), "no longer collinear");
}

#[test]
fn dragging_a_corners_handle_does_not_move_the_other_side() {
    let mut np = arch();
    let corner = n(0, 0);
    assert!(!np.is_smooth(corner));
    let before = np.anchor(corner).unwrap().handle_in;
    np.set_handle(corner, Side::Out, pt(0.0, 60.0), false);
    assert_eq!(np.anchor(corner).unwrap().handle_in, before);
}

#[test]
fn inserting_a_node_keeps_the_curve_exactly() {
    for t in [0.1, 0.5, 0.85] {
        let np = arch();
        let before = np.to_bezpath();
        let mut np2 = np.clone();
        let new = np2.insert_at(0, 0, t).expect("segment 0 exists");
        assert_eq!(new, n(0, 1));
        assert_eq!(np2.node_count(), np.node_count() + 1);
        assert!(np2.is_smooth(new), "a point on a curve is smooth");
        // Same outline: compare dense samples of both outlines by distance to the old curve.
        let after = np2.to_bezpath();
        for p in sample(&after, 40) {
            let d = before
                .segments()
                .map(|s: PathSeg| {
                    kurbo::ParamCurveNearest::nearest(&s, p, 1e-9)
                        .distance_sq
                        .sqrt()
                })
                .fold(f64::MAX, f64::min);
            assert!(d < 1e-6, "t={t}: point {p:?} is {d} off the original");
        }
    }
}

#[test]
fn inserting_on_a_straight_segment_makes_a_corner_on_the_line() {
    let mut np = NodePath::from_bezpath(&{
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((100.0, 0.0));
        p
    });
    let new = np.insert_at(0, 0, 0.25).unwrap();
    let a = np.anchor(new).unwrap();
    assert_eq!(*a, Anchor::corner(pt(25.0, 0.0)));
    assert!(
        np.insert_at(0, 2, 0.5).is_none(),
        "an open path has no closing segment"
    );
    assert!(np.insert_at(0, 0, 1.5).is_none(), "t out of range");
}

#[test]
fn the_closing_segment_of_a_closed_path_can_be_split() {
    let mut np = arch(); // 3 anchors, closed: segment 2 runs from the last back to the first
    let new = np.insert_at(0, 2, 0.5).unwrap();
    assert_eq!(new, n(0, 3));
    assert_eq!(np.node_count(), 4);
    assert_eq!(np.anchor(new).unwrap().pos, pt(100.0, 100.0));
}

#[test]
fn deleting_joins_neighbours_and_keeps_a_minimum() {
    let mut np = NodePath::from_bezpath(&{
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((10.0, 0.0));
        p.line_to((20.0, 5.0));
        p.line_to((30.0, 0.0));
        p
    });
    assert!(np.delete_anchor(n(0, 1)));
    assert_eq!(np.node_count(), 3);
    assert!(np.delete_anchor(n(0, 1)));
    assert!(!np.delete_anchor(n(0, 0)), "an open path keeps two anchors");
    assert_eq!(np.node_count(), 2);

    let mut tri = arch();
    assert!(!tri.delete_anchor(n(0, 0)), "a closed path keeps three");
    assert!(!tri.delete_anchor(n(5, 0)), "no such subpath");
}

#[test]
fn smoothing_a_corner_aims_the_handles_along_its_neighbours() {
    let mut np = arch();
    let corner = n(0, 2); // right-hand foot: neighbours are the top and the left foot
    np.set_smooth(corner, true);
    assert!(np.is_smooth(corner));
    let a = np.anchor(corner).unwrap();
    // Collinear with (first - top) and a third of each neighbour distance.
    let dir = (pt(0.0, 100.0) - pt(100.0, 0.0)).normalize();
    assert!((a.handle_out.normalize() - dir).hypot() < 1e-9);
    assert!(
        (a.handle_out.hypot() - (pt(0.0, 100.0) - pt(200.0, 100.0)).hypot() / 3.0).abs() < 1e-9
    );
    assert!((a.handle_in.hypot() - (pt(200.0, 100.0) - pt(100.0, 0.0)).hypot() / 3.0).abs() < 1e-9);
}

#[test]
fn making_a_node_a_corner_removes_both_handles_and_is_reversible_in_shape_terms() {
    let mut np = arch();
    np.set_smooth(n(0, 1), false);
    assert_eq!(*np.anchor(n(0, 1)).unwrap(), Anchor::corner(pt(100.0, 0.0)));
    assert!(!np.is_smooth(n(0, 1)));
    // Smoothing an end node of an open path uses its single neighbour.
    let mut open = NodePath::from_bezpath(&{
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((30.0, 0.0));
        p
    });
    open.set_smooth(n(0, 0), true);
    let a = open.anchor(n(0, 0)).unwrap();
    assert_eq!(a.handle_out, Vec2::new(10.0, 0.0));
    assert_eq!(a.handle_in, Vec2::ZERO, "an end has nothing to arrive from");
}

#[test]
fn hit_testing_prefers_handles_over_anchors_and_ignores_absent_handles() {
    let np = arch();
    // The top anchor's out handle sits at (160, 0); a click on it is a handle hit.
    assert_eq!(
        np.hit(pt(160.0, 1.0), 4.0),
        Some(NodeHit::Handle(n(0, 1), Side::Out))
    );
    assert_eq!(np.hit(pt(100.0, 1.0), 4.0), Some(NodeHit::Anchor(n(0, 1))));
    assert_eq!(np.hit(pt(50.0, 50.0), 4.0), None);
    // A corner's absent handle at its own position must not shadow the anchor.
    let a = np.hit(pt(0.0, 100.0), 4.0);
    assert_eq!(a, Some(NodeHit::Anchor(n(0, 0))));
    // The nearest wins when two are in range.
    let mut close = NodePath::default();
    close.subpaths.push(Subpath {
        anchors: vec![Anchor::corner(pt(0.0, 0.0)), Anchor::corner(pt(3.0, 0.0))],
        closed: false,
    });
    assert_eq!(close.hit(pt(2.0, 0.0), 5.0), Some(NodeHit::Anchor(n(0, 1))));
}

#[test]
fn nearest_segment_reports_where_a_click_would_split() {
    let np = arch();
    // Just under the top anchor, which ends segment 0 and starts segment 1: either is right.
    let h = np.nearest_segment(pt(100.0, 2.0)).unwrap();
    assert!(h.seg <= 1, "one of the two curves meeting at the top");
    assert!(h.distance < 3.0);
    // Closing segment: the flat base between the feet.
    let base = np.nearest_segment(pt(100.0, 104.0)).unwrap();
    assert_eq!(base.seg, 2);
    assert!((base.t - 0.5).abs() < 1e-6 && (base.distance - 4.0).abs() < 1e-6);
}

#[test]
fn transforming_maps_anchors_and_handles() {
    let np = arch();
    let m = Affine::translate((10.0, 20.0)) * Affine::scale(2.0);
    let w = np.transformed(m);
    let (a, b) = (np.anchor(n(0, 1)).unwrap(), w.anchor(n(0, 1)).unwrap());
    assert_eq!(b.pos, m * a.pos);
    assert_eq!(b.handle_out, a.handle_out * 2.0);
    // Round trip through the inverse.
    let back = w.transformed(m.inverse());
    for (x, y) in np.subpaths[0].anchors.iter().zip(&back.subpaths[0].anchors) {
        assert!((x.pos - y.pos).hypot() < 1e-9 && (x.handle_in - y.handle_in).hypot() < 1e-9);
    }
    let _ = PathEl::ClosePath;
}

/// A node added on a straight edge can start out smooth (handles on both sides, along the edge)
/// without changing the shape: every point of the new outline still lies on the old one.
#[test]
fn a_new_node_on_a_straight_edge_can_be_smooth_without_changing_the_shape() {
    use kurbo::{ParamCurve, ParamCurveNearest, Shape};
    let mut square = BezPath::new();
    square.move_to((0.0, 0.0));
    square.line_to((100.0, 0.0));
    square.line_to((100.0, 60.0));
    square.line_to((0.0, 60.0));
    square.close_path();
    for (seg, t) in [(0usize, 0.5), (0, 0.13), (1, 0.8), (2, 0.4), (3, 0.5)] {
        let mut np = NodePath::from_bezpath(&square);
        let n = np.insert_at(0, seg, t).unwrap();
        assert!(!np.is_smooth(n), "a straight-edge node starts as a corner");
        np.set_smooth(n, true);
        assert!(np.is_smooth(n), "seg {seg} t {t}: handles on both sides");
        let a = np.anchor(n).unwrap();
        assert!(a.handle_in.hypot() > 1e-6 && a.handle_out.hypot() > 1e-6);
        let out = np.to_bezpath();
        let on_old = |p: Point| {
            square
                .segments()
                .map(|s| s.nearest(p, 1e-9).distance_sq)
                .fold(f64::INFINITY, f64::min)
        };
        for s in out.segments() {
            for k in 0..=20 {
                let p = s.eval(k as f64 / 20.0);
                assert!(on_old(p) < 1e-12, "seg {seg} t {t}: {p:?} left the outline");
            }
        }
        assert!((out.area() - square.area()).abs() < 1e-6);
    }
}
