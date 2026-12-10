use kurbo::{PathEl, Point, Vec2};
use zara_doc::pen::*;

fn pt(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

#[test]
fn corner_anchors_make_straight_lines() {
    let mut p = PenPath::new();
    p.push(pt(0.0, 0.0));
    p.push(pt(10.0, 0.0));
    p.push(pt(10.0, 10.0));
    let els = p.to_bezpath().elements().to_vec();
    assert_eq!(
        els,
        [
            PathEl::MoveTo(pt(0.0, 0.0)),
            PathEl::LineTo(pt(10.0, 0.0)),
            PathEl::LineTo(pt(10.0, 10.0)),
        ]
    );
}

#[test]
fn dragging_makes_a_smooth_anchor_with_mirrored_handles() {
    let mut p = PenPath::new();
    p.push(pt(0.0, 0.0));
    let i = p.push(pt(100.0, 0.0));
    p.set_drag(i, Vec2::new(30.0, 40.0));
    let a = p.anchors[i];
    assert_eq!(a.handle_out, Vec2::new(30.0, 40.0));
    assert_eq!(a.handle_in, Vec2::new(-30.0, -40.0));
    assert_eq!(
        (a.control_in(), a.control_out()),
        (pt(70.0, -40.0), pt(130.0, 40.0))
    );
    // The segment arriving at the smooth anchor is a cubic using its incoming handle.
    let els = p.to_bezpath().elements().to_vec();
    assert_eq!(
        els[1],
        PathEl::CurveTo(pt(0.0, 0.0), pt(70.0, -40.0), pt(100.0, 0.0)),
        "the first anchor is a corner, so its outgoing control sits on it"
    );
}

#[test]
fn a_tiny_drag_stays_a_corner() {
    let mut p = PenPath::new();
    let i = p.push(pt(5.0, 5.0));
    p.set_drag(i, Vec2::new(0.0, 0.0));
    assert_eq!(p.anchors[i], Anchor::corner(pt(5.0, 5.0)));
    // Dragging and then returning to the start removes the handles again.
    p.set_drag(i, Vec2::new(10.0, 0.0));
    p.set_drag(i, Vec2::ZERO);
    assert_eq!(p.anchors[i], Anchor::corner(pt(5.0, 5.0)));
}

#[test]
fn outgoing_handle_shapes_the_next_segment() {
    let mut p = PenPath::new();
    let a = p.push(pt(0.0, 0.0));
    p.set_drag(a, Vec2::new(20.0, 0.0));
    p.push(pt(100.0, 0.0));
    let els = p.to_bezpath().elements().to_vec();
    assert_eq!(
        els[1],
        PathEl::CurveTo(pt(20.0, 0.0), pt(100.0, 0.0), pt(100.0, 0.0))
    );
}

#[test]
fn closing_needs_three_anchors_and_adds_the_closing_segment() {
    let mut p = PenPath::new();
    p.push(pt(0.0, 0.0));
    p.push(pt(10.0, 0.0));
    assert!(!p.close(), "two points cannot be closed");
    assert!(!p.closed);
    p.push(pt(10.0, 10.0));
    assert!(p.close());
    let els = p.to_bezpath().elements().to_vec();
    assert_eq!(els.last(), Some(&PathEl::ClosePath));
    assert!(p.is_valid());
    // A smooth first anchor shapes the closing segment through its incoming handle.
    p.set_drag(0, Vec2::new(0.0, -5.0));
    let els = p.to_bezpath().elements().to_vec();
    let closing = els[els.len() - 2];
    assert_eq!(
        closing,
        PathEl::CurveTo(pt(10.0, 10.0), pt(0.0, 5.0), pt(0.0, 0.0))
    );
}

#[test]
fn hits_start_only_for_a_closable_open_path() {
    let mut p = PenPath::new();
    p.push(pt(0.0, 0.0));
    p.push(pt(50.0, 0.0));
    assert!(!p.hits_start(pt(1.0, 1.0), 5.0), "too short to close");
    p.push(pt(50.0, 50.0));
    assert!(p.hits_start(pt(3.0, 3.0), 5.0));
    assert!(!p.hits_start(pt(8.0, 8.0), 5.0), "outside the tolerance");
    assert!(
        !p.hits_start(pt(50.0, 0.0), 5.0),
        "only the first anchor closes"
    );
    p.close();
    assert!(!p.hits_start(pt(0.0, 0.0), 5.0), "already closed");
}

#[test]
fn preview_adds_a_rubber_band_segment_to_the_cursor() {
    let mut p = PenPath::new();
    assert!(
        p.preview(pt(1.0, 1.0)).elements().is_empty(),
        "no anchors, nothing to preview"
    );
    p.push(pt(0.0, 0.0));
    let els = p.preview(pt(30.0, 40.0)).elements().to_vec();
    assert_eq!(
        els,
        [PathEl::MoveTo(pt(0.0, 0.0)), PathEl::LineTo(pt(30.0, 40.0))]
    );
    // After a drag the rubber band leaves along the outgoing handle.
    p.set_drag(0, Vec2::new(10.0, 0.0));
    let els = p.preview(pt(30.0, 40.0)).elements().to_vec();
    assert_eq!(
        els[1],
        PathEl::CurveTo(pt(10.0, 0.0), pt(30.0, 40.0), pt(30.0, 40.0))
    );
    // The real path ignores the cursor.
    assert_eq!(p.to_bezpath().elements().len(), 1);
}

#[test]
fn pop_removes_the_last_anchor_and_reopens_a_closed_path() {
    let mut p = PenPath::new();
    for (x, y) in [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)] {
        p.push(pt(x, y));
    }
    p.close();
    assert_eq!(p.pop().unwrap().pos, pt(10.0, 10.0));
    assert!(!p.closed);
    assert!(p.is_valid());
    p.pop();
    assert!(!p.is_valid(), "one anchor is not a path");
    p.pop();
    assert!(p.is_empty() && p.pop().is_none());
}

#[test]
fn control_bounds_include_the_handles() {
    let mut p = PenPath::new();
    assert!(p.control_bounds().is_none());
    let i = p.push(pt(50.0, 50.0));
    p.set_drag(i, Vec2::new(30.0, -20.0));
    let b = p.control_bounds().unwrap();
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (20.0, 30.0, 80.0, 70.0));
}

#[test]
fn a_finished_path_becomes_an_object_placed_at_its_first_anchor() {
    use zara_doc::tools::shape_from_pen;
    use zara_doc::{Editor, Kind, Paint};
    let mut p = PenPath::new();
    assert!(shape_from_pen(&p).is_none());
    p.push(pt(100.0, 50.0));
    assert!(shape_from_pen(&p).is_none(), "one anchor is not a path");
    p.push(pt(140.0, 50.0));
    let open = shape_from_pen(&p).unwrap();
    assert!(
        open.style.fill.is_none() && open.style.stroke.is_some(),
        "open paths are stroked only"
    );
    p.push(pt(140.0, 90.0));
    p.close();
    let closed = shape_from_pen(&p).unwrap();
    assert!(matches!(closed.style.fill, Some(Paint::Solid(_))));

    // Added to a document, the world-space outline is where it was drawn.
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let (id, _) = ed.add_shape(layer, closed).unwrap();
    assert!(matches!(ed.doc.node(id).unwrap().kind, Kind::Path(_)));
    let b = ed.doc.bounds_of(id).unwrap();
    assert!(
        (b.x0 - 99.5).abs() < 1e-6 && (b.x1 - 140.5).abs() < 1e-6,
        "{b:?}"
    );
    assert_eq!(
        ed.doc.hit_test(pt(135.0, 60.0), 0.0),
        Some(id),
        "the interior is filled"
    );
    assert_eq!(
        ed.doc.hit_test(pt(100.0, 90.0), 0.0),
        None,
        "outside the triangle"
    );
}
