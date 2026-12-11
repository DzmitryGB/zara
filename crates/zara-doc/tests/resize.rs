//! Scaling a rectangle or ellipse with the handles resizes it: corner radius and stroke width
//! keep their size instead of stretching.

use kurbo::{Affine, Point, Rect, Shape};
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

/// Scale by (kx, ky) about the world point `a`, the way a handle drag does.
fn scale_about(a: Point, kx: f64, ky: f64) -> Affine {
    Affine::translate(a.to_vec2())
        * Affine::scale_non_uniform(kx, ky)
        * Affine::translate(-a.to_vec2())
}

fn apply(ed: &mut Editor, id: ObjId, xf: Affine) {
    let cmd = ed.doc.transform_command(&[id], xf);
    ed.exec(cmd).unwrap();
}

fn rect_of(ed: &Editor, id: ObjId) -> (f64, f64, f64) {
    match ed.doc.node(id).unwrap().kind {
        Kind::Rect { w, h, radius } => (w, h, radius),
        ref k => panic!("{k:?}"),
    }
}

fn stroke_width(ed: &Editor, id: ObjId) -> f64 {
    ed.doc
        .node(id)
        .unwrap()
        .style
        .stroke
        .as_ref()
        .unwrap()
        .width
}

/// The filled region in world space.
fn region(ed: &Editor, id: ObjId) -> Rect {
    let n = ed.doc.node(id).unwrap();
    (ed.doc.world_transform(id).unwrap() * n.kind.local_path().unwrap()).bounding_box()
}

fn close(a: Rect, b: Rect) -> bool {
    (a.x0 - b.x0).abs() < EPS
        && (a.y0 - b.y0).abs() < EPS
        && (a.x1 - b.x1).abs() < EPS
        && (a.y1 - b.y1).abs() < EPS
}

#[test]
fn resizing_keeps_the_radius_and_the_border_but_the_shape_lands_where_a_scale_puts_it() {
    let mut ed = Editor::new();
    let id = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(50.0, 50.0),
        100.0,
        60.0,
        10.0,
        4.0,
    );
    let before = region(&ed, id);
    let xf = scale_about(Point::new(50.0, 50.0), 2.0, 0.5); // the top left corner stays
    apply(&mut ed, id, xf);
    let (w, h, r) = rect_of(&ed, id);
    assert_eq!((w, h), (200.0, 30.0));
    assert_eq!(r, 10.0, "radius is the same");
    assert_eq!(stroke_width(&ed, id), 4.0, "border is the same");
    assert!(
        close(region(&ed, id), xf.transform_rect_bbox(before)),
        "{:?}",
        region(&ed, id)
    );
    // The transform's own scale is untouched (that is what keeps the stroke the same size).
    let c = ed.doc.node(id).unwrap().transform.as_coeffs();
    assert_eq!((c[0], c[1], c[2], c[3]), (1.0, 0.0, 0.0, 1.0));
    ed.doc.check_invariants().unwrap();
}

#[test]
fn any_anchor_works_and_the_origin_follows() {
    let mut ed = Editor::new();
    let id = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(50.0, 50.0),
        100.0,
        60.0,
        8.0,
        2.0,
    );
    let before = region(&ed, id);
    // Squeeze x about the right edge, stretch y about the centre.
    let xf = scale_about(Point::new(150.0, 80.0), 0.5, 1.5);
    apply(&mut ed, id, xf);
    assert!(
        close(region(&ed, id), xf.transform_rect_bbox(before)),
        "{:?}",
        region(&ed, id)
    );
    assert_eq!(rect_of(&ed, id), (50.0, 90.0, 8.0));
}

#[test]
fn the_radius_only_gives_way_when_the_shape_gets_too_small_for_it() {
    let mut ed = Editor::new();
    let id = add(
        &mut ed,
        ShapeTool::Rect,
        Point::ZERO,
        100.0,
        100.0,
        40.0,
        1.0,
    );
    apply(&mut ed, id, scale_about(Point::ZERO, 1.0, 0.5)); // 100 x 50: half the shorter side is 25
    assert_eq!(rect_of(&ed, id), (100.0, 50.0, 25.0));
    // Growing again does not bring the old radius back by itself, but never exceeds the limit.
    apply(&mut ed, id, scale_about(Point::ZERO, 1.0, 2.0));
    let (_, _, r) = rect_of(&ed, id);
    assert!((25.0..=50.0).contains(&r));
}

#[test]
fn dragging_past_the_opposite_edge_flips_the_shape_without_changing_its_size_rules() {
    let mut ed = Editor::new();
    let id = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(10.0, 10.0),
        100.0,
        50.0,
        6.0,
        3.0,
    );
    let before = region(&ed, id);
    let xf = scale_about(Point::new(10.0, 10.0), -1.5, 1.0); // through the left edge
    apply(&mut ed, id, xf);
    assert!(
        close(region(&ed, id), xf.transform_rect_bbox(before)),
        "{:?}",
        region(&ed, id)
    );
    assert_eq!(rect_of(&ed, id), (150.0, 50.0, 6.0));
    assert_eq!(stroke_width(&ed, id), 3.0);
}

#[test]
fn ellipses_keep_their_border_too() {
    let mut ed = Editor::new();
    let id = add(
        &mut ed,
        ShapeTool::Ellipse,
        Point::new(0.0, 0.0),
        100.0,
        60.0,
        0.0,
        5.0,
    );
    let before = region(&ed, id);
    let xf = scale_about(Point::new(0.0, 0.0), 1.5, 2.0);
    apply(&mut ed, id, xf);
    assert!(
        matches!(ed.doc.node(id).unwrap().kind, Kind::Ellipse { rx, ry } if (rx - 75.0).abs() < EPS && (ry - 60.0).abs() < EPS)
    );
    assert_eq!(stroke_width(&ed, id), 5.0);
    assert!(close(region(&ed, id), xf.transform_rect_bbox(before)));
}

#[test]
fn gradients_still_stretch_with_the_shape() {
    let mut ed = Editor::new();
    let id = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(20.0, 20.0),
        100.0,
        40.0,
        5.0,
        1.0,
    );
    let stops = vec![
        GradientStop {
            offset: 0.0,
            color: [255, 0, 0, 255],
        },
        GradientStop {
            offset: 1.0,
            color: [0, 0, 255, 255],
        },
    ];
    let mut style = ed.doc.node(id).unwrap().style.clone();
    style.fill = Some(Paint::Linear {
        p0: Point::new(0.0, 0.0),
        p1: Point::new(100.0, 0.0),
        transform: Affine::IDENTITY,
        stops,
    });
    ed.exec(Command::SetStyle {
        id,
        style: Box::new(style),
    })
    .unwrap();
    let end = |ed: &Editor| match &ed.doc.node(id).unwrap().style.fill {
        Some(Paint::Linear { p1, transform, .. }) => {
            ed.doc.world_transform(id).unwrap() * *transform * *p1
        }
        other => panic!("{other:?}"),
    };
    let was = end(&ed);
    let xf = scale_about(Point::new(20.0, 20.0), 3.0, 1.0);
    apply(&mut ed, id, xf);
    let now = end(&ed);
    let want = xf * was;
    assert!((now - want).hypot() < EPS, "{now:?} vs {want:?}");
}

#[test]
fn inside_a_scaled_group_the_shape_still_ends_up_where_the_user_dragged_it() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let gid = ed.doc.alloc_id();
    let group = Node::new(gid, Kind::Group { children: vec![] })
        .with_transform(Affine::translate((100.0, 0.0)) * Affine::scale(2.0));
    ed.exec(Command::Add {
        parent: Some(layer),
        index: 0,
        subtree: SubTree::single(group),
    })
    .unwrap();
    let id = ed.doc.alloc_id();
    let node = Node::new(
        id,
        Kind::Rect {
            w: 50.0,
            h: 30.0,
            radius: 4.0,
        },
    )
    .with_style(Style {
        fill: Some(Paint::Solid([1, 2, 3, 255])),
        stroke: Some(Stroke::solid([0, 0, 0, 255], 2.0)),
        ..Default::default()
    });
    ed.exec(Command::Add {
        parent: Some(gid),
        index: 0,
        subtree: SubTree::single(node),
    })
    .unwrap();
    let before = region(&ed, id);
    let xf = scale_about(Point::new(100.0, 0.0), 1.5, 3.0);
    apply(&mut ed, id, xf);
    assert!(
        close(region(&ed, id), xf.transform_rect_bbox(before)),
        "{:?}",
        region(&ed, id)
    );
    // The numbers are in the shape's own (group) units: its radius and stroke are unchanged.
    let (_, _, r) = rect_of(&ed, id);
    assert_eq!((r, stroke_width(&ed, id)), (4.0, 2.0));
}

#[test]
fn rotated_sheared_moved_and_collapsed_changes_still_use_the_transform() {
    let mut ed = Editor::new();
    let id = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(50.0, 50.0),
        100.0,
        60.0,
        10.0,
        4.0,
    );
    let kind = ed.doc.node(id).unwrap().kind.clone();
    // Rotation.
    apply(
        &mut ed,
        id,
        Affine::rotate_about(0.5, Point::new(100.0, 80.0)),
    );
    assert_eq!(ed.doc.node(id).unwrap().kind, kind);
    assert_ne!(
        ed.doc.node(id).unwrap().transform,
        Affine::translate((50.0, 50.0))
    );
    // A move.
    let t = ed.doc.node(id).unwrap().transform;
    apply(&mut ed, id, Affine::translate((7.0, 9.0)));
    assert_eq!(ed.doc.node(id).unwrap().kind, kind);
    assert_eq!(
        ed.doc.node(id).unwrap().transform,
        Affine::translate((7.0, 9.0)) * t
    );
    // A world-axis scale of a turned rectangle shears it in its own frame: transform again.
    apply(&mut ed, id, scale_about(Point::ZERO, 2.0, 1.0));
    assert_eq!(ed.doc.node(id).unwrap().kind, kind);
    // Collapsing to nothing.
    let mut ed = Editor::new();
    let id = add(
        &mut ed,
        ShapeTool::Rect,
        Point::ZERO,
        100.0,
        60.0,
        10.0,
        4.0,
    );
    apply(&mut ed, id, scale_about(Point::ZERO, 0.0, 1.0));
    assert!(
        matches!(ed.doc.node(id).unwrap().kind, Kind::Rect { w, .. } if w == 100.0),
        "kind kept"
    );
}

#[test]
fn other_shapes_scale_by_transform_as_before() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let (line, _) = ed
        .add_shape(
            layer,
            shape_from_drag(
                ShapeTool::Line,
                Point::ZERO,
                Point::new(80.0, 0.0),
                ShapeOpts::default(),
            )
            .unwrap(),
        )
        .unwrap();
    let before = ed.doc.node(line).unwrap().kind.clone();
    apply(&mut ed, line, scale_about(Point::ZERO, 2.0, 2.0));
    assert_eq!(ed.doc.node(line).unwrap().kind, before);
    assert_eq!(ed.doc.node(line).unwrap().transform.as_coeffs()[0], 2.0);
}

#[test]
fn a_resize_is_one_undo_step_and_undoes_everything() {
    let mut ed = Editor::new();
    let id = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(5.0, 5.0),
        100.0,
        60.0,
        10.0,
        4.0,
    );
    ed.seal();
    let (kind, tf, style) = {
        let n = ed.doc.node(id).unwrap();
        (n.kind.clone(), n.transform, n.style.clone())
    };
    apply(&mut ed, id, scale_about(Point::new(5.0, 5.0), 2.0, 2.0));
    assert_ne!(ed.doc.node(id).unwrap().kind, kind);
    ed.undo().unwrap();
    let n = ed.doc.node(id).unwrap();
    assert_eq!((&n.kind, n.transform, &n.style), (&kind, tf, &style));
    ed.redo().unwrap();
    assert_eq!(rect_of(&ed, id), (200.0, 120.0, 10.0));
}

#[test]
fn a_drag_applied_frame_by_frame_from_the_originals_is_one_step_and_ends_exact() {
    let mut ed = Editor::new();
    let a = add(
        &mut ed,
        ShapeTool::Rect,
        Point::new(10.0, 10.0),
        100.0,
        60.0,
        12.0,
        3.0,
    );
    let b = add(
        &mut ed,
        ShapeTool::Ellipse,
        Point::new(200.0, 10.0),
        80.0,
        40.0,
        0.0,
        2.0,
    );
    ed.seal();
    let originals: Vec<Node> = [a, b]
        .iter()
        .map(|id| ed.doc.node(*id).unwrap().clone())
        .collect();
    let steps = ed.can_undo();
    assert!(steps);
    // Each frame asks for a different scale of the originals; the document holds the last frame.
    for k in [1.2, 1.5, 0.8, 2.0, 1.7] {
        let cmd = ed
            .doc
            .transform_command_from(&originals, scale_about(Point::new(10.0, 10.0), k, k));
        ed.exec_merging(cmd, 0xABCD).unwrap();
    }
    // The same result as one scale by the last factor applied to the originals in one go.
    let mut once = Editor::new();
    let a2 = add(
        &mut once,
        ShapeTool::Rect,
        Point::new(10.0, 10.0),
        100.0,
        60.0,
        12.0,
        3.0,
    );
    let b2 = add(
        &mut once,
        ShapeTool::Ellipse,
        Point::new(200.0, 10.0),
        80.0,
        40.0,
        0.0,
        2.0,
    );
    apply(&mut once, a2, scale_about(Point::new(10.0, 10.0), 1.7, 1.7));
    apply(&mut once, b2, scale_about(Point::new(10.0, 10.0), 1.7, 1.7));
    for (x, y) in [(a, a2), (b, b2)] {
        let (n1, n2) = (ed.doc.node(x).unwrap(), once.doc.node(y).unwrap());
        assert_eq!(n1.kind, n2.kind);
        assert_eq!(n1.transform, n2.transform);
        assert_eq!(n1.style, n2.style);
    }
    assert_eq!(rect_of(&ed, a), (170.0, 102.0, 12.0));
    // One undo step puts both shapes back exactly.
    ed.undo().unwrap();
    for o in &originals {
        let n = ed.doc.node(o.id).unwrap();
        assert_eq!(
            (&n.kind, n.transform, &n.style),
            (&o.kind, o.transform, &o.style)
        );
    }
    ed.doc.check_invariants().unwrap();
}
