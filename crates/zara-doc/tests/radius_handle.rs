use kurbo::{Affine, Point};
use zara_doc::handles::{radius_from_point, radius_handle};
use zara_doc::tools::{self, shape_from_drag, ShapeOpts, ShapeTool};
use zara_doc::*;

const GAP: f64 = 16.0;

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

fn near(a: Point, b: Point) -> bool {
    (a - b).hypot() < 1e-6
}

#[test]
fn the_handle_sits_just_inside_the_top_edge_a_fixed_screen_gap_past_the_arc() {
    let mut ed = Editor::new();
    let id = rect(&mut ed, 200.0, 100.0, 12.0);
    // At scale 1 the gap is 16 world units; at scale 2 it is 8, so it stays 16 px on screen.
    let h1 = radius_handle(&ed.doc, id, GAP, 1.0).unwrap();
    assert!(near(h1.pos, Point::new(12.0 + 16.0, 10.0)), "{:?}", h1.pos);
    assert_eq!((h1.radius, h1.max), (12.0, 50.0));
    let h2 = radius_handle(&ed.doc, id, GAP, 2.0).unwrap();
    assert!(near(h2.pos, Point::new(12.0 + 8.0, 5.0)), "{:?}", h2.pos);
    // At radius 0 it is off the corner, clear of the corner's scale handle.
    let flat = rect(&mut ed, 200.0, 100.0, 0.0);
    assert!(near(
        radius_handle(&ed.doc, flat, GAP, 1.0).unwrap().pos,
        Point::new(16.0, 10.0)
    ));
}

#[test]
fn it_follows_translation_rotation_and_scale() {
    let mut ed = Editor::new();
    let id = rect(&mut ed, 200.0, 100.0, 10.0);
    // Scaled 2x and moved: the radius is in local units, the gap on screen.
    let t = Affine::translate((50.0, 30.0)) * Affine::scale(2.0);
    ed.exec(Command::SetTransform { id, transform: t }).unwrap();
    let h = radius_handle(&ed.doc, id, GAP, 1.0).unwrap();
    // Local x = 10 + 16/2 = 18, so world x = 50 + 36; local y = 10/2 = 5, so world y = 30 + 10.
    assert!(near(h.pos, Point::new(86.0, 40.0)), "{:?}", h.pos);
    // Turned a quarter: the top edge now runs down the screen.
    let t = Affine::translate((100.0, 0.0)) * Affine::rotate(std::f64::consts::FRAC_PI_2);
    ed.exec(Command::SetTransform { id, transform: t }).unwrap();
    let h = radius_handle(&ed.doc, id, GAP, 1.0).unwrap();
    assert!(
        near(h.pos, Point::new(100.0 - 10.0, 10.0 + 16.0)),
        "{:?}",
        h.pos
    );
}

#[test]
fn dragging_gives_back_the_radius_and_is_clamped() {
    let mut ed = Editor::new();
    let id = rect(&mut ed, 200.0, 100.0, 0.0);
    for scale in [0.5, 1.0, 3.0] {
        for r in [0.0, 7.0, 25.0, 50.0] {
            ed.set_corner_radius(&[id], r).unwrap();
            ed.seal();
            let h = radius_handle(&ed.doc, id, GAP, scale).unwrap();
            let back = radius_from_point(&ed.doc, id, h.pos, GAP, scale).unwrap();
            assert!((back - r).abs() < 1e-6, "scale {scale} radius {r}: {back}");
        }
    }
    // Far left or past the middle: 0 and the largest radius.
    assert_eq!(
        radius_from_point(&ed.doc, id, Point::new(-500.0, 10.0), GAP, 1.0),
        Some(0.0)
    );
    assert_eq!(
        radius_from_point(&ed.doc, id, Point::new(900.0, -40.0), GAP, 1.0),
        Some(50.0)
    );
    // Only the distance along the edge counts, not how far off it the pointer is.
    let a = radius_from_point(&ed.doc, id, Point::new(40.0, 0.0), GAP, 1.0).unwrap();
    let b = radius_from_point(&ed.doc, id, Point::new(40.0, 300.0), GAP, 1.0).unwrap();
    assert_eq!(a, b);
    // And it works through a rotation.
    let t = Affine::translate((100.0, 0.0)) * Affine::rotate(std::f64::consts::FRAC_PI_2);
    ed.exec(Command::SetTransform { id, transform: t }).unwrap();
    let r = radius_from_point(&ed.doc, id, Point::new(100.0, 30.0), GAP, 1.0).unwrap();
    assert!((r - 14.0).abs() < 1e-6, "{r}");
}

#[test]
fn no_handle_for_other_shapes_tiny_rectangles_or_degenerate_transforms() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let (ell, _) = ed
        .add_shape(
            layer,
            shape_from_drag(
                ShapeTool::Ellipse,
                Point::ZERO,
                Point::new(80.0, 80.0),
                ShapeOpts::default(),
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(radius_handle(&ed.doc, ell, GAP, 1.0), None);
    assert_eq!(radius_from_point(&ed.doc, ell, Point::ZERO, GAP, 1.0), None);
    // Too small on screen to tell apart from the scale handles; fine once zoomed in.
    let small = rect(&mut ed, 30.0, 20.0, 2.0);
    assert_eq!(radius_handle(&ed.doc, small, GAP, 1.0), None);
    assert!(radius_handle(&ed.doc, small, GAP, 3.0).is_some());
    // A collapsed rectangle gives nothing rather than dividing by zero.
    ed.exec(Command::SetTransform {
        id: small,
        transform: Affine::scale_non_uniform(0.0, 1.0),
    })
    .unwrap();
    assert_eq!(radius_handle(&ed.doc, small, GAP, 3.0), None);
    assert_eq!(
        radius_from_point(&ed.doc, small, Point::new(3.0, 3.0), GAP, 3.0),
        None
    );
    assert_eq!(radius_handle(&ed.doc, ObjId(9999), GAP, 1.0), None);
}
