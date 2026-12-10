use kurbo::{Affine, BezPath, Circle, Point, Shape};
use zara_doc::fillrule::even_odd_to_non_zero;
use zara_doc::geom::winding;

/// Even-odd membership by crossing count over a fine flattening: the independent reference.
fn even_odd_reference(path: &BezPath, p: Point) -> bool {
    let mut polys: Vec<Vec<Point>> = Vec::new();
    let mut cur: Vec<Point> = Vec::new();
    kurbo::flatten(path.elements().iter().copied(), 1e-4, |el| match el {
        kurbo::PathEl::MoveTo(q) => {
            polys.extend((cur.len() > 2).then(|| std::mem::take(&mut cur)));
            cur.clear();
            cur.push(q);
        }
        kurbo::PathEl::LineTo(q) => cur.push(q),
        kurbo::PathEl::ClosePath => {
            polys.extend((cur.len() > 2).then(|| std::mem::take(&mut cur)));
            cur.clear();
        }
        _ => {}
    });
    if cur.len() > 2 {
        polys.push(cur);
    }
    let mut inside = false;
    for poly in &polys {
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if p.x < x {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

fn circle(cx: f64, cy: f64, r: f64, reversed: bool) -> BezPath {
    let c = Circle::new((cx, cy), r).to_path(1e-3);
    if reversed {
        c.reverse_subpaths()
    } else {
        c
    }
}

fn join(parts: &[BezPath]) -> BezPath {
    let mut p = BezPath::new();
    for q in parts {
        p.extend(q.elements().iter().copied());
    }
    p
}

/// Is `p` within `eps` of the outline of `path`? Such probes are ambiguous between two
/// flattenings, so the comparison skips them.
fn near_outline(path: &BezPath, p: Point, eps: f64) -> bool {
    let mut near = false;
    let mut prev: Option<Point> = None;
    let mut start: Option<Point> = None;
    let mut seg = |a: Point, b: Point| {
        let d = kurbo::ParamCurveNearest::nearest(&kurbo::Line::new(a, b), p, 1e-9).distance_sq;
        near |= d < eps * eps;
    };
    kurbo::flatten(path.elements().iter().copied(), 1e-4, |el| match el {
        kurbo::PathEl::MoveTo(q) => {
            if let (Some(a), Some(s0)) = (prev, start) {
                seg(a, s0);
            }
            prev = Some(q);
            start = Some(q);
        }
        kurbo::PathEl::LineTo(q) => {
            if let Some(a) = prev {
                seg(a, q);
            }
            prev = Some(q);
        }
        kurbo::PathEl::ClosePath => {
            if let (Some(a), Some(s0)) = (prev, start) {
                seg(a, s0);
            }
            prev = start;
        }
        _ => {}
    });
    if let (Some(a), Some(s0)) = (prev, start) {
        seg(a, s0);
    }
    near
}

/// Non-zero membership of the converted path must equal even-odd membership of the original,
/// everywhere on a grid (points within `skip` of an outline are ignored).
fn assert_same_region(orig: &BezPath, conv: &BezPath, label: &str) {
    let b = orig.control_box().inflate(5.0, 5.0);
    let (mut checked, mut wrong) = (0, 0);
    let n = 90;
    for i in 0..n {
        for j in 0..n {
            let p = Point::new(
                b.x0 + (b.width() * (i as f64 + 0.37)) / n as f64,
                b.y0 + (b.height() * (j as f64 + 0.61)) / n as f64,
            );
            if near_outline(orig, p, 0.05) {
                continue;
            }
            let want = even_odd_reference(orig, p);
            let got = winding(conv, p) != 0;
            checked += 1;
            if want != got {
                wrong += 1;
            }
        }
    }
    assert_eq!(wrong, 0, "{label}: {wrong} of {checked} grid points differ");
}

#[test]
fn a_donut_drawn_with_same_direction_contours_only_needs_the_hole_reversed() {
    let orig = join(&[
        circle(100.0, 100.0, 60.0, false),
        circle(100.0, 100.0, 25.0, false),
    ]);
    // Under non-zero the hole would be filled; that is exactly what must change.
    assert_ne!(winding(&orig, Point::new(100.0, 100.0)), 0);
    let c = even_odd_to_non_zero(&orig);
    assert!(c.exact, "nested, non-crossing contours keep their curves");
    assert_eq!(
        winding(&c.path, Point::new(100.0, 100.0)),
        0,
        "the hole is open"
    );
    assert_ne!(
        winding(&c.path, Point::new(100.0 + 40.0, 100.0)),
        0,
        "the ring is filled"
    );
    assert_same_region(&orig, &c.path, "donut");
    // Same number of drawing elements: nothing was flattened.
    assert_eq!(c.path.elements().len(), orig.elements().len());
}

#[test]
fn a_bullseye_alternates_through_every_level() {
    let orig = join(&[
        circle(0.0, 0.0, 90.0, false),
        circle(0.0, 0.0, 70.0, true),
        circle(0.0, 0.0, 50.0, false),
        circle(0.0, 0.0, 30.0, false),
        circle(0.0, 0.0, 10.0, true),
    ]);
    let c = even_odd_to_non_zero(&orig);
    assert!(c.exact);
    for (r, filled) in [
        (80.0, true),
        (60.0, false),
        (40.0, true),
        (20.0, false),
        (3.0, true),
    ] {
        assert_eq!(
            winding(&c.path, Point::new(r, 0.0)) != 0,
            filled,
            "radius {r}"
        );
    }
    assert_same_region(&orig, &c.path, "bullseye");
}

#[test]
fn separate_islands_are_left_alone() {
    let orig = join(&[
        circle(0.0, 0.0, 20.0, false),
        circle(100.0, 0.0, 20.0, true),
    ]);
    let c = even_odd_to_non_zero(&orig);
    assert!(c.exact);
    assert_same_region(&orig, &c.path, "islands");
    assert_eq!(c.path.elements().len(), orig.elements().len());
}

#[test]
fn overlapping_contours_are_resolved_to_the_exclusive_or() {
    let orig = join(&[
        circle(0.0, 0.0, 50.0, false),
        circle(40.0, 0.0, 50.0, false),
    ]);
    let c = even_odd_to_non_zero(&orig);
    assert!(!c.exact, "crossing contours need the polygon resolve");
    assert_eq!(
        winding(&c.path, Point::new(20.0, 0.0)),
        0,
        "the lens is open"
    );
    assert_ne!(winding(&c.path, Point::new(-30.0, 0.0)), 0);
    assert_ne!(winding(&c.path, Point::new(70.0, 0.0)), 0);
    assert_same_region(&orig, &c.path, "xor of two circles");
}

#[test]
fn a_figure_eight_crossing_itself_is_resolved() {
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((100.0, 100.0));
    p.line_to((100.0, 0.0));
    p.line_to((0.0, 100.0));
    p.close_path();
    let c = even_odd_to_non_zero(&p);
    assert!(!c.exact);
    assert_same_region(&p, &c.path, "bow tie");
}

#[test]
fn a_five_pointed_star_keeps_its_pentagon_open_under_even_odd() {
    let mut p = BezPath::new();
    for i in 0..5 {
        let a = std::f64::consts::TAU * (i as f64 * 2.0) / 5.0 - std::f64::consts::FRAC_PI_2;
        let pt = Point::new(100.0 + 80.0 * a.cos(), 100.0 + 80.0 * a.sin());
        if i == 0 {
            p.move_to(pt)
        } else {
            p.line_to(pt)
        }
    }
    p.close_path();
    let c = even_odd_to_non_zero(&p);
    assert_eq!(
        winding(&c.path, Point::new(100.0, 100.0)),
        0,
        "centre pentagon is a hole"
    );
    assert_same_region(&p, &c.path, "star");
}

#[test]
fn transformed_geometry_and_odd_inputs_do_not_panic() {
    let donut = join(&[circle(0.0, 0.0, 40.0, false), circle(0.0, 0.0, 10.0, false)]);
    let moved = Affine::translate((1e4, -2e3)) * Affine::scale(0.01) * donut.clone();
    let c = even_odd_to_non_zero(&moved);
    assert!(c.exact);
    let empty = even_odd_to_non_zero(&BezPath::new());
    assert!(empty.path.elements().is_empty());
    let mut dot = BezPath::new();
    dot.move_to((1.0, 1.0));
    dot.line_to((2.0, 2.0));
    let _ = even_odd_to_non_zero(&dot);
}
