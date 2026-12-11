//! Typed width and height: `geometry_bounds` and `resize_command`.

use kurbo::{Affine, BezPath, Point, Rect};
use zara_doc::tools::{self, shape_from_drag, ShapeOpts, ShapeTool};
use zara_doc::*;

const EPS: f64 = 1e-6;

fn add(
    ed: &mut Editor,
    tool: ShapeTool,
    at: Point,
    w: f64,
    h: f64,
    radius: f64,
    stroke: f64,
) -> ObjId {
    let layer = ed.doc.roots()[0];
    let mut shape =
        shape_from_drag(tool, Point::ZERO, Point::new(w, h), ShapeOpts::default()).unwrap();
    shape.style.stroke = Some(Stroke::solid([0, 0, 0, 255], stroke));
    let mut shape = tools::with_corner_radius(shape, radius);
    shape.transform = if tool == ShapeTool::Rect {
        Affine::translate(at.to_vec2())
    } else {
        Affine::translate((at.x + w / 2.0, at.y + h / 2.0))
    };
    ed.add_shape(layer, shape).unwrap().0
}

fn geo(ed: &Editor, ids: &[ObjId]) -> Rect {
    ed.doc.geometry_bounds(ids).unwrap()
}

fn resize(ed: &mut Editor, ids: &[ObjId], w: f64, h: f64) -> bool {
    match ed.doc.resize_command(ids, w, h) {
        Some(c) => {
            ed.exec(c).unwrap();
            true
        }
        None => false,
    }
}

fn near(a: Rect, x: f64, y: f64, w: f64, h: f64) -> bool {
    (a.x0 - x).abs() < EPS
        && (a.y0 - y).abs() < EPS
        && (a.width() - w).abs() < EPS
        && (a.height() - h).abs() < EPS
}

#[test]
fn the_size_ignores_the_stroke_but_the_selection_box_includes_it() {
    let mut ed = Editor::new();
    let r = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(20.0, 30.0),
        100.0,
        50.0,
        0.0,
        8.0,
    );
    assert!(near(geo(&ed, &[r]), 20.0, 30.0, 100.0, 50.0));
    let with_stroke = ed.doc.bounds_of(r).unwrap();
    assert!(
        (with_stroke.width() - 108.0).abs() < EPS,
        "the box with stroke is {with_stroke:?}"
    );
}

#[test]
fn a_stroked_rectangle_lands_on_exactly_the_typed_size_and_keeps_radius_and_stroke() {
    let mut ed = Editor::new();
    let r = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(20.0, 30.0),
        100.0,
        50.0,
        10.0,
        4.0,
    );
    assert!(resize(&mut ed, &[r], 200.0, 80.0));
    assert!(
        near(geo(&ed, &[r]), 20.0, 30.0, 200.0, 80.0),
        "top-left stays put"
    );
    match ed.doc.node(r).unwrap().kind {
        Kind::Rect { w, h, radius } => assert_eq!((w, h, radius), (200.0, 80.0, 10.0)),
        ref k => panic!("{k:?}"),
    }
    assert_eq!(
        ed.doc.node(r).unwrap().style.stroke.as_ref().unwrap().width,
        4.0
    );
}

#[test]
fn an_ellipse_a_curve_path_and_a_group_all_land_on_the_typed_size() {
    let mut ed = Editor::new();
    let e = add(
        &mut ed,
        ShapeTool::Ellipse,
        Point::new(10.0, 10.0),
        60.0,
        40.0,
        0.0,
        2.0,
    );
    assert!(resize(&mut ed, &[e], 90.0, 100.0));
    assert!(near(geo(&ed, &[e]), 10.0, 10.0, 90.0, 100.0));

    // A path whose control points stick out past the curve: the size is the visible curve's.
    let layer = ed.doc.roots()[0];
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.curve_to((0.0, 100.0), (100.0, 100.0), (100.0, 0.0));
    let shape = tools::NewShape {
        kind: Kind::Path(p),
        transform: Affine::IDENTITY,
        style: Style::default(),
    };
    let pid = ed.add_shape(layer, shape).unwrap().0;
    let tight = geo(&ed, &[pid]);
    assert!(
        (tight.height() - 75.0).abs() < 1e-6,
        "the curve peaks at 75, not at the control points' 100: {tight:?}"
    );
    assert!(resize(&mut ed, &[pid], 150.0, 30.0));
    assert!(near(geo(&ed, &[pid]), tight.x0, tight.y0, 150.0, 30.0));

    // Two shapes in a group scale together about the group's top-left.
    let a = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(0.0, 500.0),
        40.0,
        40.0,
        0.0,
        0.0,
    );
    let b = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(100.0, 560.0),
        40.0,
        40.0,
        0.0,
        0.0,
    );
    let (g, _) = ed.group(&[a, b]).unwrap();
    assert!(near(geo(&ed, &[g]), 0.0, 500.0, 140.0, 100.0));
    assert!(resize(&mut ed, &[g], 280.0, 50.0));
    assert!(near(geo(&ed, &[g]), 0.0, 500.0, 280.0, 50.0));
    assert!(
        near(geo(&ed, &[b]), 200.0, 530.0, 80.0, 20.0),
        "the member moved and scaled with the group"
    );
}

#[test]
fn a_rotated_shape_still_gets_the_typed_size_of_its_box() {
    let mut ed = Editor::new();
    let r = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(100.0, 100.0),
        80.0,
        40.0,
        0.0,
        0.0,
    );
    let about = Point::new(140.0, 120.0);
    let xf = Affine::translate(about.to_vec2())
        * Affine::rotate(0.6)
        * Affine::translate(-about.to_vec2());
    ed.exec(ed.doc.transform_command(&[r], xf)).unwrap();
    let before = geo(&ed, &[r]);
    assert!(resize(
        &mut ed,
        &[r],
        before.width() * 2.0,
        before.height() * 0.5
    ));
    assert!(near(
        geo(&ed, &[r]),
        before.x0,
        before.y0,
        before.width() * 2.0,
        before.height() * 0.5
    ));
}

#[test]
fn bad_or_unchanged_sizes_do_nothing_and_a_flat_side_keeps_its_size() {
    let mut ed = Editor::new();
    let r = add(&mut ed, ShapeTool::Rect, Point::ZERO, 100.0, 50.0, 0.0, 0.0);
    let depth = ed.undo_depth();
    for (w, h) in [
        (0.0, 10.0),
        (-5.0, 10.0),
        (10.0, f64::NAN),
        (f64::INFINITY, 10.0),
        (100.0, 50.0),
    ] {
        assert!(!resize(&mut ed, &[r], w, h), "({w}, {h})");
    }
    assert_eq!(ed.undo_depth(), depth, "nothing was recorded");

    // A horizontal line has no height to stretch; its width still can be set.
    let layer = ed.doc.roots()[0];
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((100.0, 0.0));
    let l = ed
        .add_shape(
            layer,
            tools::NewShape {
                kind: Kind::Path(p),
                transform: Affine::IDENTITY,
                style: Style::default(),
            },
        )
        .unwrap()
        .0;
    assert!(resize(&mut ed, &[l], 250.0, 40.0));
    let b = geo(&ed, &[l]);
    assert!(
        (b.width() - 250.0).abs() < EPS && b.height().abs() < EPS,
        "{b:?}"
    );
}

#[test]
fn one_resize_is_one_undo_step_and_undo_restores_the_exact_size() {
    let mut ed = Editor::new();
    let r = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(5.0, 7.0),
        100.0,
        50.0,
        6.0,
        3.0,
    );
    let before = ed.doc.node(r).unwrap().clone();
    let depth = ed.undo_depth();
    assert!(resize(&mut ed, &[r], 123.0, 45.0));
    assert_eq!(ed.undo_depth(), depth + 1);
    ed.undo().unwrap();
    assert_eq!(ed.doc.node(r).unwrap(), &before);
    ed.redo().unwrap();
    assert!(near(geo(&ed, &[r]), 5.0, 7.0, 123.0, 45.0));
}
