use kurbo::{Affine, Point, Shape};
use zara_doc::tools::{self, clamp_radius, shape_from_drag, ShapeOpts, ShapeTool};
use zara_doc::*;

fn rect(ed: &mut Editor, w: f64, h: f64, radius: f64) -> ObjId {
    let layer = ed.doc.roots()[0];
    let shape = shape_from_drag(
        ShapeTool::Rect,
        Point::ZERO,
        Point::new(w, h),
        ShapeOpts::default(),
    )
    .unwrap();
    ed.add_shape(layer, tools::with_corner_radius(shape, radius))
        .unwrap()
        .0
}

fn radius_of(ed: &Editor, id: ObjId) -> f64 {
    match ed.doc.node(id).unwrap().kind {
        Kind::Rect { radius, .. } => radius,
        ref k => panic!("{k:?}"),
    }
}

#[test]
fn radius_is_clamped_to_half_the_shorter_side() {
    assert_eq!(clamp_radius(10.0, 100.0, 40.0), 10.0);
    assert_eq!(clamp_radius(500.0, 100.0, 40.0), 20.0);
    assert_eq!(clamp_radius(500.0, 30.0, 80.0), 15.0);
    for bad in [-5.0, 0.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(clamp_radius(bad, 100.0, 40.0), 0.0, "{bad}");
    }
}

#[test]
fn new_rectangles_get_the_radius_and_other_shapes_are_untouched() {
    let mut ed = Editor::new();
    let id = rect(&mut ed, 100.0, 60.0, 12.0);
    assert_eq!(radius_of(&ed, id), 12.0);
    let id = rect(&mut ed, 100.0, 60.0, 999.0);
    assert_eq!(radius_of(&ed, id), 30.0, "clamped");
    let ell = shape_from_drag(
        ShapeTool::Ellipse,
        Point::ZERO,
        Point::new(50.0, 50.0),
        ShapeOpts::default(),
    )
    .unwrap();
    let before = format!("{:?}", ell.kind);
    assert_eq!(
        format!("{:?}", tools::with_corner_radius(ell, 20.0).kind),
        before
    );
}

#[test]
fn rounded_corners_actually_cut_the_corner_off() {
    let mut ed = Editor::new();
    let id = rect(&mut ed, 100.0, 100.0, 20.0);
    let path = ed.doc.node(id).unwrap().kind.local_path().unwrap();
    // The corner point itself is outside the shape; a point just inside the arc is in.
    assert_eq!(geom::winding(&path, Point::new(1.0, 1.0)), 0);
    assert_ne!(geom::winding(&path, Point::new(8.0, 8.0)), 0);
    assert_ne!(geom::winding(&path, Point::new(50.0, 50.0)), 0);
    // The box is unchanged, and a huge radius stays inside it (a pill, not a blow-up).
    let wide = rect(&mut ed, 100.0, 40.0, 1e6);
    let b = ed
        .doc
        .node(wide)
        .unwrap()
        .kind
        .local_path()
        .unwrap()
        .bounding_box();
    assert!(
        b.x0 >= -1e-6 && b.y0 >= -1e-6 && b.x1 <= 100.0 + 1e-6 && b.y1 <= 40.0 + 1e-6,
        "{b:?}"
    );
    assert_ne!(
        geom::winding(
            &ed.doc.node(wide).unwrap().kind.local_path().unwrap(),
            Point::new(50.0, 20.0)
        ),
        0
    );
}

#[test]
fn setting_the_radius_of_the_selection_is_one_undoable_run() {
    let mut ed = Editor::new();
    let a = rect(&mut ed, 100.0, 60.0, 0.0);
    let b = rect(&mut ed, 40.0, 40.0, 5.0);
    ed.seal();
    // A drag of the control: many calls, one undo step.
    for r in [4.0, 9.0, 15.0, 25.0] {
        let dirty = ed.set_corner_radius(&[a, b], r).unwrap();
        assert!(dirty.is_some());
    }
    assert_eq!(radius_of(&ed, a), 25.0);
    assert_eq!(radius_of(&ed, b), 20.0, "clamped for the smaller square");
    ed.undo().unwrap();
    assert_eq!((radius_of(&ed, a), radius_of(&ed, b)), (0.0, 5.0));
    ed.redo().unwrap();
    assert_eq!(radius_of(&ed, a), 25.0);
    ed.doc.check_invariants().unwrap();
}

#[test]
fn setting_the_same_radius_is_not_an_edit_and_non_rectangles_are_refused() {
    let mut ed = Editor::new();
    let a = rect(&mut ed, 100.0, 60.0, 10.0);
    ed.seal();
    assert_eq!(ed.set_corner_radius(&[a], 10.0).unwrap(), None);
    // Radius 10 on a 100x60 rect, 1000 clamps to 30; asking for 1000 again changes nothing.
    ed.set_corner_radius(&[a], 1000.0).unwrap();
    ed.seal();
    assert_eq!(ed.set_corner_radius(&[a], 1000.0).unwrap(), None);
    let layer = ed.doc.roots()[0];
    let (ell, _) = ed
        .add_shape(
            layer,
            shape_from_drag(
                ShapeTool::Ellipse,
                Point::ZERO,
                Point::new(30.0, 30.0),
                ShapeOpts::default(),
            )
            .unwrap(),
        )
        .unwrap();
    assert!(matches!(
        ed.set_corner_radius(&[ell], 5.0),
        Err(DocError::NothingToDo)
    ));
    // A mixed selection changes just the rectangles.
    ed.set_corner_radius(&[a, ell], 2.0).unwrap();
    assert_eq!(radius_of(&ed, a), 2.0);
}

#[test]
fn radius_applies_to_a_scaled_rectangle_and_survives_conversion_to_a_path() {
    let mut ed = Editor::new();
    let a = rect(&mut ed, 100.0, 60.0, 0.0);
    ed.exec(Command::SetTransform {
        id: a,
        transform: Affine::translate((10.0, 10.0)) * Affine::scale(2.0),
    })
    .unwrap();
    ed.set_corner_radius(&[a], 8.0).unwrap();
    assert_eq!(radius_of(&ed, a), 8.0);
    // Converting to a path keeps the rounded outline.
    ed.objects_to_paths(&[a]).unwrap();
    assert!(matches!(ed.doc.node(a).unwrap().kind, Kind::Path(_)));
    let p = ed.doc.node(a).unwrap().kind.local_path().unwrap();
    assert_eq!(geom::winding(&p, Point::new(0.5, 0.5)), 0, "corner is cut");
}
