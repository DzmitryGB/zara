//! A typed rotation angle: `rotation_degrees` and `rotate_to_command`.

use kurbo::{Affine, BezPath, Point};
use zara_doc::tools::{self, shape_from_drag, ShapeOpts, ShapeTool};
use zara_doc::*;

fn add(ed: &mut Editor, tool: ShapeTool, at: Point, w: f64, h: f64) -> ObjId {
    let layer = ed.doc.roots()[0];
    let mut shape =
        shape_from_drag(tool, Point::ZERO, Point::new(w, h), ShapeOpts::default()).unwrap();
    shape = tools::with_corner_radius(shape, 0.0);
    shape.transform = if tool == ShapeTool::Rect {
        Affine::translate(at.to_vec2())
    } else {
        Affine::translate((at.x + w / 2.0, at.y + h / 2.0))
    };
    ed.add_shape(layer, shape).unwrap().0
}

fn turn(ed: &mut Editor, ids: &[ObjId], deg: f64) -> bool {
    match ed.doc.rotate_to_command(ids, deg) {
        Some(c) => {
            ed.exec(c).unwrap();
            true
        }
        None => false,
    }
}

fn angle(ed: &Editor, id: ObjId) -> f64 {
    ed.doc.rotation_degrees(&[id]).unwrap()
}

/// Where the middle of a rectangle's own box is in the world.
fn middle(ed: &Editor, id: ObjId, w: f64, h: f64) -> Point {
    ed.doc.world_transform(id).unwrap() * Point::new(w / 2.0, h / 2.0)
}

#[test]
fn a_new_shape_is_at_zero_and_a_typed_angle_turns_it_about_its_middle() {
    let mut ed = Editor::new();
    let r = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(40.0, 30.0),
        100.0,
        50.0,
    );
    assert_eq!(angle(&ed, r), 0.0);
    let before = middle(&ed, r, 100.0, 50.0);
    assert!(turn(&mut ed, &[r], 30.0));
    assert!((angle(&ed, r) - 30.0).abs() < 1e-9);
    let after = middle(&ed, r, 100.0, 50.0);
    assert!(
        (after - before).hypot() < 1e-9,
        "the middle moved from {before:?} to {after:?}"
    );
    // Still a rectangle of the same size: only its transform changed.
    assert!(matches!(
        ed.doc.node(r).unwrap().kind,
        Kind::Rect { w, h, .. } if (w - 100.0).abs() < 1e-9 && (h - 50.0).abs() < 1e-9
    ));
}

#[test]
fn a_half_turn_reads_180_and_not_zero() {
    // A half-turn of a rectangle looks the same, so it must not be stored as a "resize".
    let mut ed = Editor::new();
    let r = add(&mut ed, ShapeTool::Rect, Point::new(10.0, 10.0), 80.0, 40.0);
    assert!(turn(&mut ed, &[r], 180.0));
    assert!(
        (angle(&ed, r) - 180.0).abs() < 1e-9,
        "reads {}",
        angle(&ed, r)
    );
    let e = add(
        &mut ed,
        ShapeTool::Ellipse,
        Point::new(200.0, 10.0),
        80.0,
        40.0,
    );
    assert!(turn(&mut ed, &[e], 180.0));
    assert!((angle(&ed, e) - 180.0).abs() < 1e-9);
}

#[test]
fn angles_are_reported_between_minus_180_and_180() {
    let mut ed = Editor::new();
    let r = add(&mut ed, ShapeTool::Rect, Point::new(0.0, 0.0), 60.0, 30.0);
    assert!(turn(&mut ed, &[r], 270.0));
    assert!(
        (angle(&ed, r) + 90.0).abs() < 1e-9,
        "270 reads {}",
        angle(&ed, r)
    );
    assert!(turn(&mut ed, &[r], 90.0));
    assert!((angle(&ed, r) - 90.0).abs() < 1e-9);
    assert!(turn(&mut ed, &[r], -45.0));
    assert!((angle(&ed, r) + 45.0).abs() < 1e-9);
    assert!(turn(&mut ed, &[r], 360.0));
    assert_eq!(angle(&ed, r), 0.0);
}

#[test]
fn the_same_angle_again_does_nothing_and_non_numbers_are_refused() {
    let mut ed = Editor::new();
    let r = add(&mut ed, ShapeTool::Rect, Point::new(0.0, 0.0), 60.0, 30.0);
    assert!(!turn(&mut ed, &[r], 0.0), "already at 0");
    assert!(turn(&mut ed, &[r], 25.0));
    assert!(!turn(&mut ed, &[r], 25.0));
    assert!(
        !turn(&mut ed, &[r], 25.0 + 360.0),
        "a full turn more is the same angle"
    );
    assert!(ed.doc.rotate_to_command(&[r], f64::NAN).is_none());
    assert!(ed.doc.rotate_to_command(&[r], f64::INFINITY).is_none());
}

#[test]
fn going_back_and_forth_does_not_drift_even_for_an_off_centre_path() {
    // The pivot is the centre of the shape's own box, so it cannot wander with the turned box.
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((100.0, 0.0));
    p.line_to((10.0, 70.0));
    p.close_path();
    let shape = tools::NewShape {
        kind: Kind::Path(p),
        transform: Affine::translate((30.0, 20.0)),
        style: Style::default(),
    };
    let id = ed.add_shape(layer, shape).unwrap().0;
    let start = ed.doc.node(id).unwrap().transform;
    for _ in 0..5 {
        assert!(turn(&mut ed, &[id], 37.0));
        assert!(turn(&mut ed, &[id], 0.0));
    }
    let end = ed.doc.node(id).unwrap().transform;
    for (a, b) in start.as_coeffs().iter().zip(end.as_coeffs().iter()) {
        assert!((a - b).abs() < 1e-9, "{start:?} became {end:?}");
    }
}

#[test]
fn only_one_object_has_an_angle() {
    let mut ed = Editor::new();
    let a = add(&mut ed, ShapeTool::Rect, Point::new(0.0, 0.0), 40.0, 40.0);
    let b = add(&mut ed, ShapeTool::Rect, Point::new(100.0, 0.0), 40.0, 40.0);
    assert!(ed.doc.rotation_degrees(&[a, b]).is_none());
    assert!(ed.doc.rotation_degrees(&[]).is_none());
    assert!(ed.doc.rotate_to_command(&[a, b], 10.0).is_none());
}

#[test]
fn a_group_turns_as_one_and_reads_its_own_angle() {
    let mut ed = Editor::new();
    let a = add(&mut ed, ShapeTool::Rect, Point::new(0.0, 0.0), 40.0, 40.0);
    let b = add(&mut ed, ShapeTool::Rect, Point::new(100.0, 0.0), 40.0, 40.0);
    let (g, _) = ed.group(&[a, b]).unwrap();
    let centre_before = ed.doc.world_transform(g).unwrap() * Point::new(70.0, 20.0);
    assert!(turn(&mut ed, &[g], 90.0));
    assert!((ed.doc.rotation_degrees(&[g]).unwrap() - 90.0).abs() < 1e-9);
    // The members are carried with it.
    assert!((angle(&ed, a) - 90.0).abs() < 1e-9);
    assert!((angle(&ed, b) - 90.0).abs() < 1e-9);
    // The middle of the group's content stays where it was.
    let centre_after = ed.doc.world_transform(g).unwrap() * Point::new(70.0, 20.0);
    assert!(
        (centre_after - centre_before).hypot() < 1e-9,
        "{centre_before:?} -> {centre_after:?}"
    );
}

#[test]
fn inside_a_turned_group_the_angle_is_the_one_you_see() {
    let mut ed = Editor::new();
    let a = add(&mut ed, ShapeTool::Rect, Point::new(0.0, 0.0), 40.0, 40.0);
    let b = add(&mut ed, ShapeTool::Rect, Point::new(100.0, 0.0), 40.0, 40.0);
    let (g, _) = ed.group(&[a, b]).unwrap();
    assert!(turn(&mut ed, &[g], 30.0));
    // The child itself is not turned relative to its group, but it looks 30 degrees turned.
    assert!((angle(&ed, a) - 30.0).abs() < 1e-9);
    assert!(turn(&mut ed, &[a], 75.0));
    assert!(
        (angle(&ed, a) - 75.0).abs() < 1e-9,
        "reads {}",
        angle(&ed, a)
    );
    // And the group's own angle is untouched.
    assert!((ed.doc.rotation_degrees(&[g]).unwrap() - 30.0).abs() < 1e-9);
}

#[test]
fn a_typed_angle_is_one_undo_step_that_restores_the_transform_exactly() {
    let mut ed = Editor::new();
    let r = add(&mut ed, ShapeTool::Rect, Point::new(15.0, 25.0), 90.0, 45.0);
    let before = ed.doc.node(r).unwrap().transform;
    ed.seal();
    let depth = ed.undo_depth();
    assert!(turn(&mut ed, &[r], 52.5));
    ed.seal();
    assert_eq!(ed.undo_depth(), depth + 1);
    ed.undo().unwrap();
    assert_eq!(ed.doc.node(r).unwrap().transform, before);
    ed.redo().unwrap();
    assert!((angle(&ed, r) - 52.5).abs() < 1e-9);
}
