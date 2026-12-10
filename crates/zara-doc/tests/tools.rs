use kurbo::{Affine, Point, Rect};
use zara_doc::tools::*;
use zara_doc::*;

fn pt(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

const PLAIN: ShapeOpts = ShapeOpts {
    constrain: false,
    from_center: false,
};

fn world_bounds(s: &NewShape) -> Rect {
    match &s.kind {
        Kind::Rect { w, h, .. } => Rect::new(0.0, 0.0, *w, *h),
        Kind::Ellipse { rx, ry } => Rect::new(-rx, -ry, *rx, *ry),
        Kind::Path(p) => kurbo::Shape::bounding_box(p),
        _ => panic!("not a shape"),
    }
    .pipe(|r| s.transform.transform_rect_bbox(r))
}

trait Pipe: Sized {
    fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}
impl Pipe for Rect {}

#[test]
fn rectangle_covers_the_dragged_corners_in_any_direction() {
    for (a, b) in [
        (pt(10.0, 20.0), pt(50.0, 80.0)),
        (pt(50.0, 80.0), pt(10.0, 20.0)),
        (pt(10.0, 80.0), pt(50.0, 20.0)),
        (pt(50.0, 20.0), pt(10.0, 80.0)),
    ] {
        let s = shape_from_drag(ShapeTool::Rect, a, b, PLAIN).unwrap();
        assert_eq!(world_bounds(&s), Rect::new(10.0, 20.0, 50.0, 80.0));
        assert!(matches!(s.kind, Kind::Rect { w, h, .. } if w == 40.0 && h == 60.0));
    }
}

#[test]
fn ellipse_is_centred_in_the_dragged_box() {
    let s = shape_from_drag(ShapeTool::Ellipse, pt(0.0, 0.0), pt(100.0, 40.0), PLAIN).unwrap();
    assert!(matches!(s.kind, Kind::Ellipse { rx, ry } if rx == 50.0 && ry == 20.0));
    assert_eq!(world_bounds(&s), Rect::new(0.0, 0.0, 100.0, 40.0));
}

#[test]
fn constrain_makes_squares_and_circles_that_follow_the_drag_direction() {
    let o = ShapeOpts {
        constrain: true,
        from_center: false,
    };
    let s = shape_from_drag(ShapeTool::Rect, pt(0.0, 0.0), pt(100.0, 30.0), o).unwrap();
    assert_eq!(world_bounds(&s), Rect::new(0.0, 0.0, 100.0, 100.0));
    // Dragging up and to the left keeps the square on that side of the start point.
    let s = shape_from_drag(ShapeTool::Rect, pt(0.0, 0.0), pt(-20.0, -80.0), o).unwrap();
    assert_eq!(world_bounds(&s), Rect::new(-80.0, -80.0, 0.0, 0.0));
    let s = shape_from_drag(ShapeTool::Ellipse, pt(0.0, 0.0), pt(60.0, 10.0), o).unwrap();
    assert!(matches!(s.kind, Kind::Ellipse { rx, ry } if rx == 30.0 && ry == 30.0));
}

#[test]
fn from_center_grows_symmetrically_and_combines_with_constrain() {
    let o = ShapeOpts {
        constrain: false,
        from_center: true,
    };
    let s = shape_from_drag(ShapeTool::Rect, pt(100.0, 100.0), pt(130.0, 90.0), o).unwrap();
    assert_eq!(world_bounds(&s), Rect::new(70.0, 90.0, 130.0, 110.0));
    let both = ShapeOpts {
        constrain: true,
        from_center: true,
    };
    let s = shape_from_drag(ShapeTool::Ellipse, pt(100.0, 100.0), pt(130.0, 90.0), both).unwrap();
    assert_eq!(world_bounds(&s), Rect::new(70.0, 70.0, 130.0, 130.0));
}

#[test]
fn line_runs_from_start_to_end_and_has_no_fill() {
    let s = shape_from_drag(ShapeTool::Line, pt(10.0, 10.0), pt(40.0, 50.0), PLAIN).unwrap();
    assert!(s.style.fill.is_none() && s.style.stroke.is_some());
    let Kind::Path(p) = &s.kind else { panic!() };
    let els = p.elements();
    assert_eq!(els.len(), 2);
    assert_eq!(s.transform * Point::ZERO, pt(10.0, 10.0));
    let end = match els[1] {
        kurbo::PathEl::LineTo(q) => s.transform * q,
        _ => panic!(),
    };
    assert!((end - pt(40.0, 50.0)).hypot() < 1e-9);
}

#[test]
fn line_constrain_snaps_to_forty_five_degree_steps_keeping_length() {
    let o = ShapeOpts {
        constrain: true,
        from_center: false,
    };
    // About 10 degrees off horizontal snaps to horizontal.
    let (a, b) = drag_line(pt(0.0, 0.0), pt(100.0, 17.6), o);
    assert!(b.y.abs() < 1e-9 && (b.x - (100.0f64.hypot(17.6))).abs() < 1e-9);
    assert_eq!(a, pt(0.0, 0.0));
    // 40 degrees snaps to 45.
    let (_, b) = drag_line(pt(0.0, 0.0), pt(76.6, 64.3), o);
    assert!((b.x - b.y).abs() < 1e-9);
    // From the centre the line is symmetric about the start.
    let c = ShapeOpts {
        constrain: false,
        from_center: true,
    };
    let (p0, p1) = drag_line(pt(50.0, 50.0), pt(70.0, 60.0), c);
    assert_eq!((p0, p1), (pt(30.0, 40.0), pt(70.0, 60.0)));
}

#[test]
fn empty_drags_create_nothing() {
    for tool in [ShapeTool::Rect, ShapeTool::Ellipse, ShapeTool::Line] {
        assert!(shape_from_drag(tool, pt(5.0, 5.0), pt(5.0, 5.0), PLAIN).is_none());
    }
    // A zero-height drag has no area either.
    assert!(shape_from_drag(ShapeTool::Rect, pt(0.0, 0.0), pt(50.0, 0.0), PLAIN).is_none());
    // A zero-height drag constrained becomes a square.
    let o = ShapeOpts {
        constrain: true,
        from_center: false,
    };
    assert!(shape_from_drag(ShapeTool::Rect, pt(0.0, 0.0), pt(50.0, 0.0), o).is_some());
    assert_eq!(ShapeTool::from_index(3), None);
}

#[test]
fn add_shape_is_one_undoable_step_on_top_and_is_hit_testable() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let under = shape_from_drag(ShapeTool::Rect, pt(0.0, 0.0), pt(100.0, 100.0), PLAIN).unwrap();
    let over =
        shape_from_drag(ShapeTool::Ellipse, pt(50.0, 50.0), pt(150.0, 150.0), PLAIN).unwrap();
    let (a, dirty) = ed.add_shape(layer, under).unwrap();
    assert!(dirty.is_some());
    let (b, _) = ed.add_shape(layer, over).unwrap();
    assert_eq!(ed.undo_depth(), 2);
    assert_ne!(a, b);
    assert_eq!(ed.doc.node(layer).unwrap().kind.children(), &[a, b]);
    // The ellipse was added last, so it wins where they overlap.
    assert_eq!(ed.doc.hit_test(pt(100.0, 100.0), 0.0), Some(b));
    assert_eq!(ed.doc.hit_test(pt(10.0, 10.0), 0.0), Some(a));

    ed.undo().unwrap();
    assert!(ed.doc.node(b).is_none());
    assert_eq!(ed.doc.hit_test(pt(100.0, 100.0), 0.0), Some(a));
    ed.redo().unwrap();
    assert_eq!(ed.doc.hit_test(pt(100.0, 100.0), 0.0), Some(b));
    // The shape renders: it shows up in the scene with its colour.
    let scene = build_scene(&ed.doc);
    assert_eq!(scene.objects.len(), 2);
    assert!(scene.objects.iter().any(|o| o.id == b.0));
    let _ = Affine::IDENTITY;
}
