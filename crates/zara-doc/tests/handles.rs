use kurbo::{Affine, Point, Rect};
use zara_doc::handles::*;
use zara_doc::*;

fn close(a: Point, b: Point) -> bool {
    (a - b).hypot() < 1e-9
}

const B: Rect = Rect::new(0.0, 0.0, 100.0, 50.0);

fn pt(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

#[test]
fn handle_positions_and_indices_round_trip() {
    assert!(close(handle_point(B, Handle::Scale(0), 20.0), pt(0.0, 0.0)));
    assert!(close(
        handle_point(B, Handle::Scale(4), 20.0),
        pt(100.0, 50.0)
    ));
    assert!(close(
        handle_point(B, Handle::Scale(1), 20.0),
        pt(50.0, 0.0)
    ));
    assert!(close(
        handle_point(B, Handle::Scale(7), 20.0),
        pt(0.0, 25.0)
    ));
    assert!(close(
        handle_point(B, Handle::Rotate, 20.0),
        pt(50.0, -20.0)
    ));
    for i in 0..=8 {
        assert_eq!(Handle::from_index(i).unwrap().index(), i);
    }
    assert_eq!(Handle::from_index(9), None);
    assert_eq!(Handle::from_index(-1), None);
}

#[test]
fn hit_handle_prefers_rotate_then_corners_and_respects_tolerance() {
    assert_eq!(
        hit_handle(B, pt(101.0, 49.0), 4.0, 20.0),
        Some(Handle::Scale(4))
    );
    assert_eq!(
        hit_handle(B, pt(50.0, -19.0), 4.0, 20.0),
        Some(Handle::Rotate)
    );
    assert_eq!(
        hit_handle(B, pt(50.0, 1.0), 4.0, 20.0),
        Some(Handle::Scale(1))
    );
    assert_eq!(
        hit_handle(B, pt(50.0, 25.0), 4.0, 20.0),
        None,
        "the middle is not a handle"
    );
    assert_eq!(hit_handle(B, pt(110.0, 60.0), 4.0, 20.0), None);
    // A tiny box: corners and edges overlap, a corner must win over an edge.
    let tiny = Rect::new(0.0, 0.0, 4.0, 4.0);
    assert_eq!(
        hit_handle(tiny, pt(2.0, 0.0), 6.0, 30.0),
        Some(Handle::Scale(0))
    );
}

#[test]
fn corner_drag_scales_about_the_opposite_corner() {
    let xf = drag_transform(
        B,
        Handle::Scale(4),
        pt(100.0, 50.0),
        pt(200.0, 100.0),
        DragOpts::default(),
    );
    assert!(
        close(xf * pt(0.0, 0.0), pt(0.0, 0.0)),
        "the anchor stays put"
    );
    assert!(
        close(xf * pt(100.0, 50.0), pt(200.0, 100.0)),
        "the handle follows the cursor"
    );
    assert!(close(xf * pt(50.0, 25.0), pt(100.0, 50.0)));
    // Dragging the NW corner anchors at SE.
    let xf = drag_transform(
        B,
        Handle::Scale(0),
        pt(0.0, 0.0),
        pt(50.0, 25.0),
        DragOpts::default(),
    );
    assert!(close(xf * pt(100.0, 50.0), pt(100.0, 50.0)));
    assert!(close(xf * pt(0.0, 0.0), pt(50.0, 25.0)));
}

#[test]
fn edge_drag_changes_one_axis_only() {
    let xf = drag_transform(
        B,
        Handle::Scale(3),
        pt(100.0, 25.0),
        pt(150.0, 90.0),
        DragOpts::default(),
    );
    assert!(
        close(xf * pt(100.0, 50.0), pt(150.0, 50.0)),
        "x scales 1.5x, y is untouched"
    );
    assert!(close(xf * pt(0.0, 0.0), pt(0.0, 0.0)));
    let xf = drag_transform(
        B,
        Handle::Scale(5),
        pt(50.0, 50.0),
        pt(0.0, 100.0),
        DragOpts::default(),
    );
    assert!(
        close(xf * pt(80.0, 50.0), pt(80.0, 100.0)),
        "y scales 2x, x is untouched"
    );
}

#[test]
fn constrain_keeps_aspect_and_from_center_grows_symmetrically() {
    let opts = DragOpts {
        constrain: true,
        from_center: false,
    };
    // Drag the SE corner mostly horizontally: both axes follow the bigger change.
    let xf = drag_transform(B, Handle::Scale(4), pt(100.0, 50.0), pt(200.0, 55.0), opts);
    assert!(close(xf * pt(100.0, 50.0), pt(200.0, 100.0)));
    // Edge handle with constrain scales the other axis by the same factor about the box.
    let xf = drag_transform(B, Handle::Scale(3), pt(100.0, 25.0), pt(150.0, 25.0), opts);
    let (sx, sy) = (xf.as_coeffs()[0], xf.as_coeffs()[3]);
    assert!(
        (sx - 1.5).abs() < 1e-9 && (sy - 1.5).abs() < 1e-9,
        "{sx} {sy}"
    );

    let opts = DragOpts {
        constrain: false,
        from_center: true,
    };
    let xf = drag_transform(B, Handle::Scale(4), pt(100.0, 50.0), pt(150.0, 75.0), opts);
    assert!(
        close(xf * pt(50.0, 25.0), pt(50.0, 25.0)),
        "the centre stays put"
    );
    assert!(close(xf * pt(100.0, 50.0), pt(150.0, 75.0)));
    assert!(
        close(xf * pt(0.0, 0.0), pt(-50.0, -25.0)),
        "the opposite corner moves symmetrically"
    );
}

#[test]
fn dragging_past_the_anchor_flips_and_never_collapses_to_zero() {
    let xf = drag_transform(
        B,
        Handle::Scale(3),
        pt(100.0, 25.0),
        pt(-100.0, 25.0),
        DragOpts::default(),
    );
    assert!(
        close(xf * pt(100.0, 10.0), pt(-100.0, 10.0)),
        "mirrored across the anchor"
    );
    assert!(xf.determinant() < 0.0);
    // Dragging exactly onto the anchor must not produce a singular matrix.
    let xf = drag_transform(
        B,
        Handle::Scale(3),
        pt(100.0, 25.0),
        pt(0.0, 25.0),
        DragOpts::default(),
    );
    assert!(xf.determinant().abs() > 0.0 && xf.is_finite());
}

#[test]
fn flat_boxes_have_no_scale_along_the_empty_axis() {
    // A horizontal line has no height, so a vertical drag cannot divide by zero.
    let line = Rect::new(0.0, 10.0, 100.0, 10.0);
    let xf = drag_transform(
        line,
        Handle::Scale(4),
        pt(100.0, 10.0),
        pt(200.0, 80.0),
        DragOpts::default(),
    );
    assert!(xf.is_finite());
    assert!(
        close(xf * pt(100.0, 10.0), pt(200.0, 10.0)),
        "x scales, y is left alone"
    );
}

#[test]
fn rotate_turns_about_the_centre_by_the_swept_angle() {
    let c = B.center();
    let from = handle_point(B, Handle::Rotate, 20.0); // straight above the centre
                                                      // Move the cursor to straight right of the centre: a clockwise quarter turn on screen.
    let to = pt(c.x + 40.0, c.y);
    let xf = drag_transform(B, Handle::Rotate, from, to, DragOpts::default());
    assert!(close(xf * c, c), "the centre is fixed");
    assert!(close(xf * pt(c.x, c.y - 10.0), pt(c.x + 10.0, c.y)));
}

#[test]
fn rotate_snaps_to_fifteen_degrees_and_ignores_a_cursor_on_the_centre() {
    let c = B.center();
    let from = pt(c.x, c.y - 100.0);
    let to = pt(
        c.x + 100.0 * 20f64.to_radians().sin(),
        c.y - 100.0 * 20f64.to_radians().cos(),
    );
    let free = drag_transform(B, Handle::Rotate, from, to, DragOpts::default());
    let snapped = drag_transform(
        B,
        Handle::Rotate,
        from,
        to,
        DragOpts {
            constrain: true,
            from_center: false,
        },
    );
    let angle = |a: Affine| a.as_coeffs()[1].atan2(a.as_coeffs()[0]).to_degrees();
    assert!((angle(free) - 20.0).abs() < 1e-6, "{}", angle(free));
    assert!((angle(snapped) - 15.0).abs() < 1e-6, "{}", angle(snapped));
    let degenerate = drag_transform(B, Handle::Rotate, from, c, DragOpts::default());
    assert!(degenerate.is_finite());
    assert!(
        (angle(degenerate)).abs() < 1e-9,
        "no rotation when the cursor is on the centre"
    );
}

fn square(ed: &mut Editor, parent: ObjId, x: f64, y: f64, size: f64) -> ObjId {
    let id = ed.doc.alloc_id();
    let node = Node::new(
        id,
        Kind::Rect {
            w: size,
            h: size,
            radius: 0.0,
        },
    )
    .with_transform(Affine::translate((x, y)))
    .with_style(Style::fill([1, 2, 3, 255]));
    let index = ed.doc.node(parent).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(parent),
        index,
        subtree: SubTree::single(node),
    })
    .unwrap();
    id
}

fn assert_affine_close(a: Affine, b: Affine) {
    for (x, y) in a.as_coeffs().iter().zip(b.as_coeffs()) {
        assert!((x - y).abs() < 1e-9, "{a:?} vs {b:?}");
    }
}

#[test]
fn transform_command_applies_the_world_affine_inside_a_rotated_scaled_group() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let g = ed.doc.alloc_id();
    let gt =
        Affine::translate((30.0, 40.0)) * Affine::rotate(0.5) * Affine::scale_non_uniform(2.0, 3.0);
    ed.exec(Command::Add {
        parent: Some(l),
        index: 0,
        subtree: SubTree::single(Node::new(g, Kind::Group { children: vec![] }).with_transform(gt)),
    })
    .unwrap();
    let a = square(&mut ed, g, 5.0, 7.0, 10.0);
    let b = square(&mut ed, l, 200.0, 0.0, 10.0);

    let before_a = ed.doc.world_transform(a).unwrap();
    let before_b = ed.doc.world_transform(b).unwrap();
    let xf =
        Affine::rotate_about(0.9, Point::new(60.0, 20.0)) * Affine::scale_non_uniform(1.5, 0.5);
    let cmd = ed.doc.transform_command(&[a, b], xf);
    ed.exec(cmd).unwrap();

    assert_affine_close(ed.doc.world_transform(a).unwrap(), xf * before_a);
    assert_affine_close(ed.doc.world_transform(b).unwrap(), xf * before_b);
    // Bounds, the index and hit testing follow.
    let wb = ed.doc.bounds_of(b).unwrap();
    assert!(ed.doc.hit_test(wb.center(), 0.0) == Some(b));

    // One undo step restores both exactly.
    ed.undo().unwrap();
    assert_affine_close(ed.doc.world_transform(a).unwrap(), before_a);
    assert_affine_close(ed.doc.world_transform(b).unwrap(), before_b);
}

#[test]
fn scaling_a_selection_scales_its_bounds_about_the_anchor() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let a = square(&mut ed, l, 0.0, 0.0, 50.0);
    let b = square(&mut ed, l, 100.0, 0.0, 50.0);
    let mut sel = Selection::new();
    sel.select_all(&ed.doc);
    let bounds = sel.bounds(&ed.doc).unwrap();
    assert_eq!(bounds, Rect::new(0.0, 0.0, 150.0, 50.0));
    let xf = drag_transform(
        bounds,
        Handle::Scale(4),
        pt(150.0, 50.0),
        pt(300.0, 100.0),
        DragOpts::default(),
    );
    let cmd = ed.doc.transform_command(sel.ids(), xf);
    ed.exec(cmd).unwrap();
    assert_eq!(
        sel.bounds(&ed.doc).unwrap(),
        Rect::new(0.0, 0.0, 300.0, 100.0)
    );
    assert_eq!(
        ed.doc.bounds_of(a).unwrap(),
        Rect::new(0.0, 0.0, 100.0, 100.0)
    );
    assert_eq!(
        ed.doc.bounds_of(b).unwrap(),
        Rect::new(200.0, 0.0, 300.0, 100.0)
    );
}
