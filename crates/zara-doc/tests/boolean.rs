use kurbo::{
    Affine, BezPath, Circle, Ellipse, ParamCurve, ParamCurveNearest, PathEl, Point, Rect, Shape,
};
use zara_doc::boolean::*;
use zara_doc::*;

fn rect_path(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
    Rect::new(x0, y0, x1, y1).to_path(0.01)
}

fn area(p: &BezPath) -> f64 {
    // Holes are wound opposite to their outlines, so the signed area nets them out.
    p.area().abs()
}

fn subpaths(p: &BezPath) -> usize {
    p.elements()
        .iter()
        .filter(|e| matches!(e, PathEl::MoveTo(_)))
        .count()
}

fn only_lines(p: &BezPath) -> bool {
    p.elements()
        .iter()
        .all(|e| !matches!(e, PathEl::CurveTo(..) | PathEl::QuadTo(..)))
}

/// Distance from `p` to the nearest edge of `path`.
fn boundary_distance(path: &BezPath, p: Point) -> f64 {
    path.segments()
        .map(|s| s.nearest(p, 1e-6).distance_sq.sqrt())
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn rectangles_have_the_expected_areas_for_every_operation() {
    let a = rect_path(0.0, 0.0, 100.0, 100.0);
    let b = rect_path(50.0, 50.0, 150.0, 150.0);
    let ops = [a.clone(), b.clone()];
    let tol = 0.01;
    for (op, want) in [
        (BoolOp::Union, 17500.0),
        (BoolOp::Subtract, 7500.0),
        (BoolOp::Intersect, 2500.0),
        (BoolOp::Exclude, 15000.0),
    ] {
        let r = combine(&ops, op, tol);
        assert!(
            (area(&r) - want).abs() < 0.5,
            "{op:?}: area {} want {want}",
            area(&r)
        );
        assert!(only_lines(&r), "{op:?}: straight edges stay straight");
    }
    // Subtraction is not commutative: the bottom operand is the one cut.
    let rev = combine(&[b, a], BoolOp::Subtract, tol);
    assert!((area(&rev) - 7500.0).abs() < 0.5);
    assert!(rev.contains(Point::new(140.0, 140.0)) && !rev.contains(Point::new(10.0, 10.0)));
}

#[test]
fn a_hole_stays_a_hole() {
    let outer = rect_path(0.0, 0.0, 100.0, 100.0);
    let inner = rect_path(30.0, 30.0, 70.0, 70.0);
    let r = combine(&[outer, inner], BoolOp::Subtract, 0.01);
    assert_eq!(subpaths(&r), 2, "an outline and a hole");
    assert!((area(&r) - (10000.0 - 1600.0)).abs() < 0.5);
    assert!(r.contains(Point::new(10.0, 10.0)), "the frame is filled");
    assert!(!r.contains(Point::new(50.0, 50.0)), "the hole is empty");
}

#[test]
fn circle_arithmetic_stays_curved_and_small() {
    let a = Circle::new((0.0, 0.0), 50.0).to_path(0.001);
    let b = Circle::new((40.0, 0.0), 50.0).to_path(0.001);
    let ops = [a, b];
    let lens = combine(&ops, BoolOp::Intersect, 0.005);
    // Lens area of two r=50 circles 40 apart: 2 r^2 acos(d/2r) - (d/2) sqrt(4r^2 - d^2).
    let (r, d) = (50.0_f64, 40.0_f64);
    let exact = 2.0 * r * r * (d / (2.0 * r)).acos() - (d / 2.0) * (4.0 * r * r - d * d).sqrt();
    assert!(
        (area(&lens) - exact).abs() / exact < 2e-3,
        "area {} vs {exact}",
        area(&lens)
    );
    let curves = lens
        .elements()
        .iter()
        .filter(|e| matches!(e, PathEl::CurveTo(..)))
        .count();
    assert!(curves >= 2, "refitted to curves");
    assert!(
        lens.elements().len() < 40,
        "not thousands of segments: {}",
        lens.elements().len()
    );
    // Two corners where the arcs meet: the outline must not be smoothed into a blob.
    assert!(lens.contains(Point::new(20.0, 0.0)) && lens.contains(Point::new(20.0, 35.0)));
    assert!(!lens.contains(Point::new(20.0, 50.0)) && !lens.contains(Point::new(-20.0, 0.0)));
}

#[test]
fn nothing_left_gives_an_empty_path() {
    let a = rect_path(0.0, 0.0, 10.0, 10.0);
    let b = rect_path(20.0, 20.0, 30.0, 30.0);
    assert!(combine(&[a.clone(), b.clone()], BoolOp::Intersect, 0.01)
        .elements()
        .is_empty());
    let big = rect_path(-5.0, -5.0, 15.0, 15.0);
    assert!(combine(&[a, big], BoolOp::Subtract, 0.01)
        .elements()
        .is_empty());
    assert!(combine(&[], BoolOp::Union, 0.01).elements().is_empty());
}

#[test]
fn several_operands_combine_in_order() {
    let a = rect_path(0.0, 0.0, 100.0, 100.0);
    let b = rect_path(10.0, 10.0, 40.0, 40.0);
    let c = rect_path(60.0, 60.0, 90.0, 90.0);
    let sub = combine(&[a.clone(), b.clone(), c.clone()], BoolOp::Subtract, 0.01);
    assert!((area(&sub) - (10000.0 - 900.0 - 900.0)).abs() < 0.5);
    assert_eq!(subpaths(&sub), 3);
    let uni = combine(&[b.clone(), c.clone(), a.clone()], BoolOp::Union, 0.01);
    assert!((area(&uni) - 10000.0).abs() < 0.5);
    // Exclude is parity: a point inside two operands is out.
    let x = combine(&[a, b, c], BoolOp::Exclude, 0.01);
    assert!(x.contains(Point::new(80.0, 20.0)));
    assert!(!x.contains(Point::new(20.0, 20.0)), "in a and b: even");
}

#[test]
fn self_overlapping_operands_are_handled() {
    // A bow-tie: a self-intersecting path with two lobes. Unioned with nothing else it
    // is the two filled triangles.
    let mut bow = BezPath::new();
    bow.move_to((0.0, 0.0));
    bow.line_to((100.0, 100.0));
    bow.line_to((100.0, 0.0));
    bow.line_to((0.0, 100.0));
    bow.close_path();
    let probe = rect_path(-10.0, 200.0, -5.0, 205.0);
    let r = combine(&[bow, probe], BoolOp::Union, 0.01);
    assert!(
        r.contains(Point::new(10.0, 50.0)) && r.contains(Point::new(90.0, 50.0)),
        "the two lobes"
    );
    assert!(
        !r.contains(Point::new(50.0, 10.0)) && !r.contains(Point::new(50.0, 90.0)),
        "the pinched top and bottom are outside"
    );
}

/// Reference membership for the corpus: crossing count over a very fine flattening. This is
/// deliberately not `kurbo`'s `winding` (which gets some smooth shapes wrong, see
/// `kurbo_winding_miss_is_handled`) and not the library's own `geom::winding`.
fn ref_polys(path: &BezPath) -> Vec<Vec<Point>> {
    let mut polys: Vec<Vec<Point>> = Vec::new();
    let mut cur: Vec<Point> = Vec::new();
    kurbo::flatten(path.elements().iter().copied(), 1e-4, |el| match el {
        PathEl::MoveTo(a) => {
            if cur.len() > 2 {
                polys.push(std::mem::take(&mut cur));
            }
            cur.clear();
            cur.push(a);
        }
        PathEl::LineTo(a) => cur.push(a),
        PathEl::ClosePath => {
            if cur.len() > 2 {
                polys.push(std::mem::take(&mut cur));
            }
            cur.clear();
        }
        _ => {}
    });
    if cur.len() > 2 {
        polys.push(cur);
    }
    polys
}

fn polys_winding(polys: &[Vec<Point>], p: Point) -> i32 {
    let mut w = 0;
    for poly in polys {
        let n = poly.len();
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            if (a.y <= p.y) != (b.y <= p.y) {
                let t = (p.y - a.y) / (b.y - a.y);
                if a.x + t * (b.x - a.x) < p.x {
                    w += if b.y > a.y { 1 } else { -1 };
                }
            }
        }
    }
    w
}

fn ref_winding(path: &BezPath, p: Point) -> i32 {
    polys_winding(&ref_polys(path), p)
}

/// Polygon edges of a shape, for a cheap "is this point near the outline?" test.
struct EdgeSet(Vec<(Point, Point)>);

impl EdgeSet {
    fn new(path: &BezPath) -> Self {
        let mut edges = Vec::new();
        let (mut start, mut last) = (Point::ZERO, Point::ZERO);
        kurbo::flatten(path.elements().iter().copied(), 1e-3, |el| match el {
            PathEl::MoveTo(p) => (start, last) = (p, p),
            PathEl::LineTo(p) => {
                edges.push((last, p));
                last = p;
            }
            PathEl::ClosePath => {
                edges.push((last, start));
                last = start;
            }
            _ => {}
        });
        EdgeSet(edges)
    }

    /// Distance from `p` to the nearest edge, or a value above `cap` as soon as that is certain.
    fn near(&self, p: Point, cap: f64) -> f64 {
        let mut best = f64::INFINITY;
        for &(a, b) in &self.0 {
            if p.x < a.x.min(b.x) - cap || p.x > a.x.max(b.x) + cap {
                continue;
            }
            if p.y < a.y.min(b.y) - cap || p.y > a.y.max(b.y) + cap {
                continue;
            }
            let d = b - a;
            let len2 = d.hypot2();
            let t = if len2 > 0.0 {
                ((p - a).dot(d) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            best = best.min((p - (a + d * t)).hypot());
        }
        best
    }
}

/// Net filled area of polygon contours (outlines positive, holes negative).
fn poly_area(contours: &[Vec<[f64; 2]>]) -> f64 {
    contours
        .iter()
        .map(|c| {
            let n = c.len();
            (0..n)
                .map(|i| {
                    let (a, b) = (c[i], c[(i + 1) % n]);
                    a[0] * b[1] - b[0] * a[1]
                })
                .sum::<f64>()
                * 0.5
        })
        .sum::<f64>()
        .abs()
}

/// A smooth blob from a corpus case on which `kurbo::BezPath::winding` is wrong: it says the
/// point below is inside, but the point is 0.96 units outside the top-right shoulder.
fn miss_blob() -> BezPath {
    let mut p = BezPath::new();
    p.move_to((140.63923458919356, 123.1283629868099));
    p.curve_to(
        (123.19432296925031, 123.1283629868099),
        (107.73339946436434, 109.82920796020913),
        (102.34262530843287, 90.18644049058636),
    );
    p.curve_to(
        (96.9518511525014, 70.54367302096358),
        (102.8573984339057, 49.025188166269515),
        (116.97062839980879, 36.88529023693187),
    );
    p.curve_to(
        (131.08385836571188, 24.74539230759423),
        (150.19461081267522, 24.74539230759423),
        (164.30784077857834, 36.885290236931866),
    );
    p.curve_to(
        (178.42107074448143, 49.0251881662695),
        (184.3266180258857, 70.54367302096357),
        (178.93584386995425, 90.18644049058634),
    );
    p.curve_to(
        (173.5450697140228, 109.82920796020912),
        (158.08414620913683, 123.12836298680989),
        (140.63923458919356, 123.1283629868099),
    );
    p
}

#[test]
fn kurbo_winding_miss_is_handled() {
    let blob = miss_blob();
    let q = Point::new(153.886766762371, 29.395985614375796);
    assert_eq!(ref_winding(&blob, q), 0, "the point is outside");
    assert_eq!(zara_doc::geom::winding(&blob, q), 0, "our winding agrees");
    // And the document's hit test, which uses ours, does not report a hit on that shoulder.
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let id = ed.doc.alloc_id();
    ed.exec(Command::Add {
        parent: Some(layer),
        index: 0,
        subtree: SubTree::single(
            Node::new(id, Kind::Path(blob)).with_style(Style::fill([1, 2, 3, 255])),
        ),
    })
    .unwrap();
    assert_eq!(ed.doc.hit_test(q, 0.0), None);
    assert_eq!(ed.doc.hit_test(Point::new(140.0, 80.0), 0.0), Some(id));
}

#[test]
fn geom_winding_agrees_with_the_reference_everywhere_on_the_blob() {
    let blob = miss_blob();
    let (mut x, mut bad) = (0x9e37_79b9_u64, 0);
    for _ in 0..20_000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let (u, v) = (
            (x >> 11) as f64 / (1u64 << 53) as f64,
            (x >> 3 & 0xffff) as f64 / 65536.0,
        );
        let p = Point::new(95.0 + u * 95.0, 20.0 + v * 110.0);
        if boundary_distance(&blob, p) < 0.01 {
            continue;
        }
        if (zara_doc::geom::winding(&blob, p) != 0) != (ref_winding(&blob, p) != 0) {
            bad += 1;
        }
    }
    assert_eq!(bad, 0);
}

// ---- the 200-case corpus ------------------------------------------------------------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
}

/// A random shape in a 0..200 box: rectangle, rounded rectangle, ellipse, a blob made of
/// curves, a star with a hole, or any of those rotated.
fn random_shape(r: &mut Rng) -> BezPath {
    let (cx, cy) = (r.range(40.0, 160.0), r.range(40.0, 160.0));
    let (w, h) = (r.range(20.0, 70.0), r.range(20.0, 70.0));
    let base = match (r.next() * 6.0) as u32 {
        0 => Rect::new(cx - w, cy - h, cx + w, cy + h).to_path(0.01),
        1 => kurbo::RoundedRect::new(cx - w, cy - h, cx + w, cy + h, r.range(2.0, 15.0))
            .to_path(0.01),
        2 => Ellipse::new((cx, cy), (w, h), 0.0).to_path(0.01),
        3 => {
            // A blob: five anchors around the centre with smooth handles.
            let n = 5;
            let pts: Vec<(Point, f64)> = (0..n)
                .map(|i| {
                    let a = i as f64 / n as f64 * std::f64::consts::TAU;
                    let rad = r.range(0.6, 1.0);
                    (
                        Point::new(cx + w * rad * a.cos(), cy + h * rad * a.sin()),
                        a,
                    )
                })
                .collect();
            let mut p = BezPath::new();
            p.move_to(pts[0].0);
            for i in 0..n {
                let (p0, a0) = pts[i];
                let (p1, a1) = pts[(i + 1) % n];
                let k = 0.55 * (p1 - p0).hypot() / 1.2;
                let t0 = kurbo::Vec2::new(-a0.sin(), a0.cos()) * k;
                let t1 = kurbo::Vec2::new(-a1.sin(), a1.cos()) * k;
                p.curve_to(p0 + t0, p1 - t1, p1);
            }
            p.close_path();
            p
        }
        4 => {
            // A star outline plus a counter-wound circular hole.
            let mut p = BezPath::new();
            let spikes = 5 + (r.next() * 3.0) as usize;
            for i in 0..spikes * 2 {
                let a = i as f64 / (spikes * 2) as f64 * std::f64::consts::TAU;
                let rad = if i % 2 == 0 { 1.0 } else { 0.5 };
                let pt = Point::new(cx + w * rad * a.cos(), cy + w * rad * a.sin());
                if i == 0 {
                    p.move_to(pt);
                } else {
                    p.line_to(pt);
                }
            }
            p.close_path();
            let hole = Circle::new((cx, cy), w * 0.2).to_path(0.01);
            // Reverse the hole's winding.
            let rev: Vec<PathEl> = hole.reverse_subpaths().elements().to_vec();
            for e in rev {
                p.push(e);
            }
            p
        }
        _ => Rect::new(cx - w, cy - h * 0.4, cx + w, cy + h * 0.4).to_path(0.01),
    };
    if r.next() < 0.5 {
        Affine::rotate_about(r.range(0.0, 3.1), Point::new(cx, cy)) * base
    } else {
        base
    }
}

#[test]
fn corpus_matches_exact_point_membership() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let eps = 0.1; // flattening <= 0.005 plus refit <= 0.025, with margin
    let (mut checked, mut skipped_near_edge, mut shapes) = (0u64, 0u64, 0u32);
    let ops = [
        BoolOp::Union,
        BoolOp::Subtract,
        BoolOp::Intersect,
        BoolOp::Exclude,
    ];
    for case in 0..50 {
        let n = 2 + (case % 3); // 2, 3 or 4 operands
        let operands: Vec<BezPath> = (0..n).map(|_| random_shape(&mut rng)).collect();
        shapes += n as u32;
        let bounds = operands
            .iter()
            .map(|p| p.bounding_box())
            .reduce(|a, b| a.union(b))
            .unwrap();
        let tol = tolerance_for(bounds);
        let operand_refs: Vec<Vec<Vec<Point>>> = operands.iter().map(ref_polys).collect();
        let operand_edges: Vec<EdgeSet> = operands.iter().map(EdgeSet::new).collect();
        for op in ops {
            let result = combine(&operands, op, tol);
            let result_ref = ref_polys(&result);
            // 1. Membership agrees with the exact operation away from every operand edge.
            let steps = 36;
            for i in 0..steps {
                for j in 0..steps {
                    let p = Point::new(
                        bounds.x0 + (i as f64 + 0.37) / steps as f64 * bounds.width(),
                        bounds.y0 + (j as f64 + 0.61) / steps as f64 * bounds.height(),
                    );
                    if operand_edges.iter().any(|o| o.near(p, eps) < eps) {
                        skipped_near_edge += 1;
                        continue;
                    }
                    let inside: Vec<bool> = operand_refs
                        .iter()
                        .map(|o| polys_winding(o, p) != 0)
                        .collect();
                    let expect = match op {
                        BoolOp::Union => inside.iter().any(|b| *b),
                        BoolOp::Subtract => inside[0] && !inside[1..].iter().any(|b| *b),
                        BoolOp::Intersect => inside.iter().all(|b| *b),
                        BoolOp::Exclude => inside.iter().filter(|b| **b).count() % 2 == 1,
                    };
                    if (polys_winding(&result_ref, p) != 0) != expect {
                        // Is it the overlay or the refit? Check the unfitted polygon too.
                        let mut poly = BezPath::new();
                        for c in combine_polygons(&operands, op, tol) {
                            poly.move_to(Point::new(c[0][0], c[0][1]));
                            for q in &c[1..] {
                                poly.line_to(Point::new(q[0], q[1]));
                            }
                            poly.close_path();
                        }
                        let msg = format!(
                            "case {case} {op:?} at {p:?}: expected {expect} (operands inside: {inside:?}); \
                             refitted result says {}, the polygon result says {}; {} subpaths, {} elements",
                            ref_winding(&result, p) != 0,
                            ref_winding(&poly, p) != 0,
                            subpaths(&result),
                            result.elements().len()
                        ) + &format!(
                            "\nwindings at p: {:?}\noperand 0: {} subpaths, {} elements, bbox {:?}\nflattened op0 contains p: {}",
                            operands.iter().map(|o| ref_winding(o, p)).collect::<Vec<_>>(),
                            subpaths(&operands[0]),
                            operands[0].elements().len(),
                            operands[0].bounding_box(),
                            {
                                let mut fp = BezPath::new();
                                for c in flatten_contours(&operands[0], tol) {
                                    fp.move_to(Point::new(c[0][0], c[0][1]));
                                    for q in &c[1..] {
                                        fp.line_to(Point::new(q[0], q[1]));
                                    }
                                    fp.close_path();
                                }
                                ref_winding(&fp, p) != 0
                            }
                        );
                        let fl = flatten_contours(&operands[0], tol);
                        let n0 = fl[0].len();
                        let poly_d = (0..n0)
                            .map(|i| {
                                let (a, b) = (fl[0][i], fl[0][(i + 1) % n0]);
                                let l = kurbo::Line::new(
                                    Point::new(a[0], a[1]),
                                    Point::new(b[0], b[1]),
                                );
                                l.nearest(p, 1e-9).distance_sq.sqrt()
                            })
                            .fold(f64::INFINITY, f64::min);
                        panic!(
                            "{msg}\ndist to op0 curve: {}, to its flattened polygon: {}; {} polygon points; tol {tol}\nop0 elements: {:?}",
                            boundary_distance(&operands[0], p),
                            poly_d,
                            n0,
                            operands[0].elements()
                        );
                    }
                    checked += 1;
                }
            }
            // 2. The result's outline lies on the operands' outlines.
            for seg in result.segments() {
                for k in 0..=4 {
                    let p = seg.eval(k as f64 / 4.0);
                    let d = operand_edges
                        .iter()
                        .map(|o| o.near(p, eps))
                        .fold(f64::INFINITY, f64::min);
                    assert!(
                        d < eps,
                        "case {case} {op:?}: result edge point {p:?} is {d} from every operand edge\nsegment {seg:?}\ntol {tol}"
                    );
                }
            }
        }
    }
    assert!(shapes >= 100, "{shapes} shapes");
    assert!(
        checked > 100_000,
        "{checked} membership checks ({skipped_near_edge} skipped near edges)"
    );
}

#[test]
fn corpus_areas_satisfy_inclusion_exclusion() {
    // A second pass with other shapes, checking areas instead of points: the areas of the
    // four operations of a pair must satisfy inclusion-exclusion.
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for case in 0..100 {
        let (a, b) = (random_shape(&mut rng), random_shape(&mut rng));
        let bounds = a.bounding_box().union(b.bounding_box());
        let tol = tolerance_for(bounds);
        let ab = [a.clone(), b.clone()];
        let ba = [b.clone(), a.clone()];
        let u = poly_area(&combine_polygons(&ab, BoolOp::Union, tol));
        let i = poly_area(&combine_polygons(&ab, BoolOp::Intersect, tol));
        let x = poly_area(&combine_polygons(&ab, BoolOp::Exclude, tol));
        let d1 = poly_area(&combine_polygons(&ab, BoolOp::Subtract, tol));
        let d2 = poly_area(&combine_polygons(&ba, BoolOp::Subtract, tol));
        let (aa, bb) = (union_area(&a, tol), union_area(&b, tol));
        let slack = 0.01 * (aa + bb) + 1.0;
        assert!(
            (u - (aa + bb - i)).abs() < slack,
            "case {case}: |A∪B| = |A|+|B|-|A∩B|: {u} vs {}",
            aa + bb - i
        );
        assert!(
            (x - (u - i)).abs() < slack,
            "case {case}: xor = union - intersection"
        );
        assert!((d1 - (aa - i)).abs() < slack, "case {case}: A-B");
        assert!((d2 - (bb - i)).abs() < slack, "case {case}: B-A");
    }
}

/// A shape's own filled area (self-overlaps counted once), via a union with itself.
fn union_area(p: &BezPath, tol: f64) -> f64 {
    poly_area(&combine_polygons(
        &[p.clone(), p.clone()],
        BoolOp::Union,
        tol,
    ))
}

// ---- document operations ---------------------------------------------------------------

fn add(ed: &mut Editor, parent: ObjId, kind: Kind, t: Affine, fill: [u8; 4]) -> ObjId {
    let id = ed.doc.alloc_id();
    let node = Node::new(id, kind)
        .with_transform(t)
        .with_style(Style::fill(fill));
    let index = ed.doc.node(parent).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(parent),
        index,
        subtree: SubTree::single(node),
    })
    .unwrap();
    id
}

fn rect_kind(w: f64, h: f64) -> Kind {
    Kind::Rect { w, h, radius: 0.0 }
}

#[test]
fn the_operation_replaces_operands_with_one_object_in_one_undo_step() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let below = add(
        &mut ed,
        layer,
        rect_kind(10.0, 10.0),
        Affine::translate((0.0, 200.0)),
        [9, 9, 9, 255],
    );
    let a = add(
        &mut ed,
        layer,
        rect_kind(100.0, 100.0),
        Affine::IDENTITY,
        [200, 0, 0, 255],
    );
    let b = add(
        &mut ed,
        layer,
        rect_kind(100.0, 100.0),
        Affine::translate((50.0, 50.0)),
        [0, 0, 200, 255],
    );
    let above = add(
        &mut ed,
        layer,
        rect_kind(10.0, 10.0),
        Affine::translate((300.0, 0.0)),
        [1, 1, 1, 255],
    );
    let before = ed.doc.layers();

    let (id, dirty) = ed.boolean_op(&[b, a], BoolOp::Subtract).unwrap();
    assert!(dirty.is_some());
    assert_eq!(ed.doc.roots().len(), 1);
    let order = ed.doc.node(layer).unwrap().kind.children().to_vec();
    assert_eq!(
        order,
        vec![below, id, above],
        "the result sits where the bottom operand was"
    );
    assert!(ed.doc.node(a).is_none() && ed.doc.node(b).is_none());
    let n = ed.doc.node(id).unwrap();
    assert!(matches!(n.kind, Kind::Path(_)));
    assert_eq!(
        n.style.fill,
        Style::fill([200, 0, 0, 255]).fill,
        "bottom operand's style"
    );
    let bounds = ed.doc.bounds_of(id).unwrap();
    assert!(
        (bounds.x0, bounds.y0, bounds.x1, bounds.y1) == (0.0, 0.0, 100.0, 100.0),
        "{bounds:?}"
    );
    // The cut-out corner is empty, the rest is hit.
    assert_eq!(ed.doc.hit_test(Point::new(10.0, 10.0), 0.0), Some(id));
    assert_eq!(ed.doc.hit_test(Point::new(90.0, 90.0), 0.0), None);

    ed.undo().unwrap();
    let kids = ed.doc.node(layer).unwrap().kind.children().to_vec();
    assert_eq!(
        kids,
        vec![below, a, b, above],
        "undo restores the operands in their places"
    );
    assert_eq!(ed.doc.layers(), before);
    ed.redo().unwrap();
    assert!(ed.doc.node(id).is_some());
    ed.doc.check_invariants().unwrap();
}

#[test]
fn groups_and_transformed_parents_work() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    // A group rotated and scaled, with two rectangles inside.
    let g = ed.doc.alloc_id();
    let gt = Affine::translate((100.0, 50.0)) * Affine::rotate(0.5) * Affine::scale(2.0);
    ed.exec(Command::Add {
        parent: Some(layer),
        index: 0,
        subtree: SubTree::single(Node::new(g, Kind::Group { children: vec![] }).with_transform(gt)),
    })
    .unwrap();
    let a = add(
        &mut ed,
        g,
        rect_kind(40.0, 40.0),
        Affine::IDENTITY,
        [10, 10, 10, 255],
    );
    let b = add(
        &mut ed,
        g,
        rect_kind(40.0, 40.0),
        Affine::translate((20.0, 20.0)),
        [20, 20, 20, 255],
    );
    let (id, _) = ed.boolean_op(&[a, b], BoolOp::Union).unwrap();
    assert_eq!(
        ed.doc.node(id).unwrap().parent,
        Some(g),
        "stays inside the transformed group"
    );
    // The result occupies the same place in the world: probe points (given in the group's
    // own coordinates) of both squares and their overlap hit it, points outside do not.
    for (lx, ly, inside) in [
        (5.0, 5.0, true),
        (55.0, 55.0, true),
        (30.0, 30.0, true),
        (5.0, 55.0, false),
        (58.0, 2.0, false),
    ] {
        let w = gt * Point::new(lx, ly);
        assert_eq!(
            ed.doc.hit_test(w, 0.0) == Some(id),
            inside,
            "local ({lx}, {ly})"
        );
    }
    // Selecting the whole group as an operand pulls in its children.
    let c = add(
        &mut ed,
        layer,
        rect_kind(30.0, 30.0),
        Affine::translate((90.0, 40.0)),
        [30, 30, 30, 255],
    );
    let (res, _) = ed.boolean_op(&[g, c], BoolOp::Union).unwrap();
    assert!(ed.doc.node(g).is_none() && ed.doc.node(c).is_none());
    assert_eq!(ed.doc.node(res).unwrap().parent, Some(layer));
    ed.doc.check_invariants().unwrap();
}

#[test]
fn failures_leave_the_document_and_history_alone() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let a = add(
        &mut ed,
        layer,
        rect_kind(10.0, 10.0),
        Affine::IDENTITY,
        [1, 1, 1, 255],
    );
    let far = add(
        &mut ed,
        layer,
        rect_kind(10.0, 10.0),
        Affine::translate((100.0, 0.0)),
        [2, 2, 2, 255],
    );
    let covering = add(
        &mut ed,
        layer,
        rect_kind(50.0, 50.0),
        Affine::translate((-10.0, -10.0)),
        [3, 3, 3, 255],
    );
    let state = ed.state_id();

    assert_eq!(
        ed.boolean_op(&[a], BoolOp::Union).unwrap_err(),
        DocError::TooFewShapes
    );
    assert_eq!(
        ed.boolean_op(&[], BoolOp::Union).unwrap_err(),
        DocError::TooFewShapes
    );
    assert_eq!(
        ed.boolean_op(&[a, far], BoolOp::Intersect).unwrap_err(),
        DocError::EmptyResult
    );
    // Subtracting a shape that covers the bottom one leaves nothing.
    assert_eq!(
        ed.boolean_op(&[a, covering], BoolOp::Subtract).unwrap_err(),
        DocError::EmptyResult
    );
    assert_eq!(
        ed.boolean_op(&[layer, a], BoolOp::Union).unwrap_err(),
        DocError::WrongKind(layer)
    );
    assert_eq!(
        ed.boolean_op(&[a, ObjId(9999)], BoolOp::Union).unwrap_err(),
        DocError::NoSuchNode(ObjId(9999))
    );
    assert_eq!(ed.state_id(), state, "nothing was recorded");
    assert!(
        ed.doc.node(a).is_some() && ed.doc.node(far).is_some() && ed.doc.node(covering).is_some()
    );
}

#[test]
fn hidden_shapes_are_not_operands() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let a = add(
        &mut ed,
        layer,
        rect_kind(10.0, 10.0),
        Affine::IDENTITY,
        [1, 1, 1, 255],
    );
    let b = add(
        &mut ed,
        layer,
        rect_kind(10.0, 10.0),
        Affine::translate((5.0, 5.0)),
        [2, 2, 2, 255],
    );
    ed.exec(Command::SetVisible {
        id: b,
        visible: false,
    })
    .unwrap();
    assert_eq!(
        ed.boolean_op(&[a, b], BoolOp::Union).unwrap_err(),
        DocError::TooFewShapes
    );
}

#[test]
fn the_result_survives_a_save_and_load() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let a = add(
        &mut ed,
        layer,
        Kind::Ellipse { rx: 40.0, ry: 40.0 },
        Affine::translate((50.0, 50.0)),
        [5, 5, 5, 255],
    );
    let b = add(
        &mut ed,
        layer,
        Kind::Ellipse { rx: 40.0, ry: 40.0 },
        Affine::translate((90.0, 50.0)),
        [6, 6, 6, 255],
    );
    let (id, _) = ed.boolean_op(&[a, b], BoolOp::Exclude).unwrap();
    let mut bytes = Vec::new();
    ed.doc.save(&mut bytes).unwrap();
    let loaded = Document::load(&bytes[..]).unwrap();
    let (lb, eb) = (loaded.bounds_of(id).unwrap(), ed.doc.bounds_of(id).unwrap());
    assert!(
        (lb.x0 - eb.x0).abs()
            + (lb.y0 - eb.y0).abs()
            + (lb.x1 - eb.x1).abs()
            + (lb.y1 - eb.y1).abs()
            < 1e-9
    );
    assert_eq!(loaded.hit_test(Point::new(30.0, 50.0), 0.0), Some(id));
    assert_eq!(
        loaded.hit_test(Point::new(70.0, 50.0), 0.0),
        None,
        "the overlap was excluded"
    );
}
