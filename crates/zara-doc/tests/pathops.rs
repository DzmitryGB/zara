use kurbo::{Affine, BezPath, ParamCurve, PathEl, PathSeg, Point, Shape, Vec2};
use zara_doc::nodes::{NodePath, NodeRef};
use zara_doc::*;

fn pt(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

fn add(ed: &mut Editor, parent: ObjId, kind: Kind, t: Affine, fill: Option<[u8; 4]>) -> ObjId {
    let id = ed.doc.alloc_id();
    let style = Style {
        fill: fill.map(Paint::Solid),
        stroke: Some(Stroke::solid([0, 0, 0, 255], 2.0)),
        ..Default::default()
    };
    let node = Node::new(id, kind).with_transform(t).with_style(style);
    let index = ed.doc.node(parent).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(parent),
        index,
        subtree: SubTree::single(node),
    })
    .unwrap();
    id
}

fn open_path(points: &[(f64, f64)]) -> BezPath {
    let mut p = BezPath::new();
    p.move_to(pts(points[0]));
    for q in &points[1..] {
        p.line_to(pts(*q));
    }
    p
}

fn pts(p: (f64, f64)) -> Point {
    pt(p.0, p.1)
}

fn path_of(ed: &Editor, id: ObjId) -> BezPath {
    match &ed.doc.node(id).unwrap().kind {
        Kind::Path(p) => p.clone(),
        k => panic!("not a path: {k:?}"),
    }
}

fn anchors(ed: &Editor, id: ObjId) -> Vec<Point> {
    NodePath::from_bezpath(&path_of(ed, id)).subpaths[0]
        .anchors
        .iter()
        .map(|a| a.pos)
        .collect()
}

fn count_kind(ed: &Editor, f: impl Fn(&Kind) -> bool) -> usize {
    let mut n = 0;
    let mut stack: Vec<ObjId> = ed.doc.roots().to_vec();
    while let Some(id) = stack.pop() {
        let node = ed.doc.node(id).unwrap();
        stack.extend(node.kind.children().iter().copied());
        if f(&node.kind) {
            n += 1;
        }
    }
    n
}

// ---- reverse ------------------------------------------------------------------------------

#[test]
fn reversing_an_open_path_swaps_its_ends_and_curve_direction() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.curve_to((10.0, 40.0), (50.0, 40.0), (60.0, 0.0));
    p.line_to((100.0, 30.0));
    let id = add(
        &mut ed,
        layer,
        Kind::Path(p.clone()),
        Affine::IDENTITY,
        None,
    );
    ed.reverse_paths(&[id]).unwrap();
    let r = path_of(&ed, id);
    assert_eq!(
        anchors(&ed, id),
        vec![pt(100.0, 30.0), pt(60.0, 0.0), pt(0.0, 0.0)]
    );
    // The curve is the same set of points, traversed backwards.
    let orig: Vec<Point> = p
        .segments()
        .flat_map(|s| (0..=4).map(move |k| s.eval(k as f64 / 4.0)))
        .collect();
    let mut back: Vec<Point> = r
        .segments()
        .flat_map(|s| (0..=4).map(move |k| s.eval(k as f64 / 4.0)))
        .collect();
    back.reverse();
    // Compare as point sets along the curve: every original sample has a reversed one close by.
    for o in &orig {
        let d = back
            .iter()
            .map(|b| (*b - *o).hypot())
            .fold(f64::INFINITY, f64::min);
        assert!(d < 1e-9, "sample {o:?} lost");
    }
    ed.undo().unwrap();
    assert_eq!(
        path_of(&ed, id).elements(),
        p.elements(),
        "undo restores it exactly"
    );
}

#[test]
fn reversing_a_closed_path_flips_its_winding_but_not_its_shape() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((100.0, 0.0));
    p.curve_to((130.0, 30.0), (130.0, 70.0), (100.0, 100.0));
    p.line_to((0.0, 100.0));
    p.close_path();
    let id = add(
        &mut ed,
        layer,
        Kind::Path(p.clone()),
        Affine::IDENTITY,
        Some([1, 2, 3, 255]),
    );
    let before = p.area();
    ed.reverse_paths(&[id]).unwrap();
    let r = path_of(&ed, id);
    assert!(
        (r.area() + before).abs() < 1e-6,
        "area sign flips: {} vs {}",
        r.area(),
        before
    );
    assert_eq!(
        anchors(&ed, id)[0],
        pt(0.0, 0.0),
        "a closed path keeps its first anchor"
    );
    for q in [
        pt(50.0, 50.0),
        pt(120.0, 50.0),
        pt(-5.0, 50.0),
        pt(50.0, 120.0),
    ] {
        assert_eq!(
            ed.doc.hit_test(q, 0.0).is_some(),
            q.x >= 0.0 && q.x <= 100.0 && q.y >= 0.0 && q.y <= 100.0
                || (q.x > 100.0 && q.x < 128.0 && q.y == 50.0),
            "hit test at {q:?} is unchanged"
        );
    }
    ed.reverse_paths(&[id]).unwrap();
    assert!(
        (path_of(&ed, id).area() - before).abs() < 1e-6,
        "twice is the identity"
    );
}

#[test]
fn reverse_reaches_into_groups_ignores_other_shapes_and_complains_if_nothing_applies() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let g = ed.doc.alloc_id();
    ed.exec(Command::Add {
        parent: Some(layer),
        index: 0,
        subtree: SubTree::single(Node::new(g, Kind::Group { children: vec![] })),
    })
    .unwrap();
    let p = add(
        &mut ed,
        g,
        Kind::Path(open_path(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)])),
        Affine::IDENTITY,
        None,
    );
    let r = add(
        &mut ed,
        g,
        Kind::Rect {
            w: 5.0,
            h: 5.0,
            radius: 0.0,
        },
        Affine::IDENTITY,
        Some([9, 9, 9, 255]),
    );
    ed.reverse_paths(&[g]).unwrap();
    assert_eq!(
        anchors(&ed, p),
        vec![pt(10.0, 10.0), pt(10.0, 0.0), pt(0.0, 0.0)]
    );
    assert!(
        matches!(ed.doc.node(r).unwrap().kind, Kind::Rect { .. }),
        "the rectangle is untouched"
    );
    let state = ed.state_id();
    assert_eq!(ed.reverse_paths(&[r]).unwrap_err(), DocError::NothingToDo);
    assert_eq!(ed.state_id(), state, "a refusal records nothing");
}

// ---- object to path -----------------------------------------------------------------------

#[test]
fn shapes_become_paths_that_look_and_hit_the_same() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let t = Affine::translate((40.0, 30.0)) * Affine::rotate(0.4);
    let rect = add(
        &mut ed,
        layer,
        Kind::Rect {
            w: 80.0,
            h: 50.0,
            radius: 0.0,
        },
        t,
        Some([10, 20, 30, 255]),
    );
    let round = add(
        &mut ed,
        layer,
        Kind::Rect {
            w: 80.0,
            h: 50.0,
            radius: 12.0,
        },
        Affine::translate((200.0, 0.0)),
        Some([1, 1, 1, 255]),
    );
    let ell = add(
        &mut ed,
        layer,
        Kind::Ellipse { rx: 40.0, ry: 25.0 },
        Affine::translate((400.0, 60.0)),
        Some([2, 2, 2, 255]),
    );
    let existing = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 300.0), (50.0, 300.0)])),
        Affine::IDENTITY,
        None,
    );
    let probes = [
        pt(60.0, 40.0),
        pt(50.0, 20.0),
        pt(240.0, 25.0),
        pt(205.0, 3.0),
        pt(400.0, 60.0),
        pt(436.0, 60.0),
        pt(442.0, 60.0),
    ];
    let before: Vec<_> = probes.iter().map(|p| ed.doc.hit_test(*p, 0.0)).collect();
    let bounds_before: Vec<_> = [rect, round, ell]
        .iter()
        .map(|i| ed.doc.bounds_of(*i).unwrap())
        .collect();
    let (style_before, transform_before) = {
        let n = ed.doc.node(rect).unwrap();
        (n.style.clone(), n.transform)
    };

    ed.objects_to_paths(&[rect, round, ell, existing]).unwrap();
    for id in [rect, round, ell] {
        assert!(
            matches!(ed.doc.node(id).unwrap().kind, Kind::Path(_)),
            "{id:?} is a path now"
        );
    }
    let after: Vec<_> = probes.iter().map(|p| ed.doc.hit_test(*p, 0.0)).collect();
    assert_eq!(before, after, "hit testing is unchanged");
    // Path bounds are the control box (a safe superset for culling), so they may overshoot
    // a curved shape slightly but must never cut into it.
    for (id, b) in [rect, round, ell].iter().zip(&bounds_before) {
        let a = ed.doc.bounds_of(*id).unwrap();
        let (lo, hi) = (0.05, 2.0);
        assert!(
            a.x0 <= b.x0 + lo && a.y0 <= b.y0 + lo && a.x1 >= b.x1 - lo && a.y1 >= b.y1 - lo,
            "bounds {a:?} cut into {b:?}"
        );
        assert!(
            a.x0 >= b.x0 - hi && a.y0 >= b.y0 - hi && a.x1 <= b.x1 + hi && a.y1 <= b.y1 + hi,
            "bounds {a:?} far outside {b:?}"
        );
    }
    let n = ed.doc.node(rect).unwrap();
    assert_eq!(
        (n.style.clone(), n.transform),
        (style_before, transform_before),
        "style and transform kept"
    );
    // The rectangle is exact (four straight edges), the ellipse's area is right to a thousandth.
    assert!(path_of(&ed, rect)
        .elements()
        .iter()
        .all(|e| !matches!(e, PathEl::CurveTo(..))));
    let e_area = path_of(&ed, ell).area().abs();
    let exact = std::f64::consts::PI * 40.0 * 25.0;
    assert!((e_area - exact).abs() / exact < 1e-3, "{e_area} vs {exact}");

    ed.undo().unwrap();
    assert!(matches!(ed.doc.node(rect).unwrap().kind, Kind::Rect { .. }));
    assert!(
        matches!(ed.doc.node(ell).unwrap().kind, Kind::Ellipse { .. }),
        "one undo step restores all three"
    );
}

#[test]
fn converting_needs_something_to_convert() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let p = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 0.0), (5.0, 5.0)])),
        Affine::IDENTITY,
        None,
    );
    assert_eq!(
        ed.objects_to_paths(&[p]).unwrap_err(),
        DocError::NothingToDo
    );
    assert_eq!(
        ed.objects_to_paths(&[layer]).unwrap_err(),
        DocError::WrongKind(layer)
    );
}

// ---- join -----------------------------------------------------------------------------------

#[test]
fn two_paths_with_a_gap_are_bridged_by_a_straight_segment() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let a = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 0.0), (50.0, 0.0)])),
        Affine::IDENTITY,
        None,
    );
    let b = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(80.0, 0.0), (130.0, 20.0)])),
        Affine::IDENTITY,
        None,
    );
    let (id, dirty) = ed.join_paths(&[a, b]).unwrap();
    assert!(dirty.is_some());
    assert_eq!(
        anchors(&ed, id),
        vec![pt(0.0, 0.0), pt(50.0, 0.0), pt(80.0, 0.0), pt(130.0, 20.0)]
    );
    assert_eq!(count_kind(&ed, |k| matches!(k, Kind::Path(_))), 1);
    ed.undo().unwrap();
    assert!(
        ed.doc.node(a).is_some() && ed.doc.node(b).is_some() && ed.doc.node(id).is_none(),
        "one undo step"
    );
}

#[test]
fn paths_are_reversed_as_needed_to_meet_at_the_nearest_ends() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let a = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 0.0), (50.0, 0.0)])),
        Affine::IDENTITY,
        None,
    );
    // Drawn the other way round: its end (60, 0) is the one near a's end.
    let b = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(110.0, 0.0), (60.0, 0.0)])),
        Affine::IDENTITY,
        None,
    );
    let (id, _) = ed.join_paths(&[a, b]).unwrap();
    assert_eq!(
        anchors(&ed, id),
        vec![pt(0.0, 0.0), pt(50.0, 0.0), pt(60.0, 0.0), pt(110.0, 0.0)]
    );
    // And one that attaches at the *start* of the chain.
    let c = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(-40.0, 0.0), (-10.0, 0.0)])),
        Affine::IDENTITY,
        None,
    );
    let (id2, _) = ed.join_paths(&[id, c]).unwrap();
    assert_eq!(
        anchors(&ed, id2),
        vec![
            pt(-40.0, 0.0),
            pt(-10.0, 0.0),
            pt(0.0, 0.0),
            pt(50.0, 0.0),
            pt(60.0, 0.0),
            pt(110.0, 0.0)
        ]
    );
}

#[test]
fn ends_at_the_same_point_merge_and_keep_the_outer_handles() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let mut pa = BezPath::new();
    pa.move_to((0.0, 0.0));
    pa.curve_to((10.0, 30.0), (30.0, 30.0), (40.0, 0.0)); // arrives at (40,0) with handle_in = (-10, 30)
    let mut pb = BezPath::new();
    pb.move_to((40.0, 0.0));
    pb.curve_to((50.0, -30.0), (70.0, -30.0), (80.0, 0.0)); // leaves (40,0) with handle_out = (10, -30)
    let a = add(&mut ed, layer, Kind::Path(pa), Affine::IDENTITY, None);
    let b = add(&mut ed, layer, Kind::Path(pb), Affine::IDENTITY, None);
    let (id, _) = ed.join_paths(&[a, b]).unwrap();
    let np = NodePath::from_bezpath(&path_of(&ed, id));
    assert_eq!(np.node_count(), 3, "the shared point is one anchor");
    let mid = np.subpaths[0].anchors[1];
    assert_eq!(mid.pos, pt(40.0, 0.0));
    assert_eq!(
        mid.handle_in,
        Vec2::new(-10.0, 30.0),
        "arriving handle from the first path"
    );
    assert_eq!(
        mid.handle_out,
        Vec2::new(10.0, -30.0),
        "leaving handle from the second"
    );
    assert!(np.is_smooth(NodeRef { sub: 0, idx: 1 }));
}

#[test]
fn three_paths_chain_and_the_result_takes_the_bottom_ones_style_and_place() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let below = add(
        &mut ed,
        layer,
        Kind::Rect {
            w: 5.0,
            h: 5.0,
            radius: 0.0,
        },
        Affine::translate((0.0, 500.0)),
        Some([7, 7, 7, 255]),
    );
    let a = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 0.0), (10.0, 0.0)])),
        Affine::IDENTITY,
        Some([200, 0, 0, 255]),
    );
    let c = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(30.0, 0.0), (40.0, 0.0)])),
        Affine::IDENTITY,
        None,
    );
    let b = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(15.0, 0.0), (25.0, 0.0)])),
        Affine::IDENTITY,
        None,
    );
    let above = add(
        &mut ed,
        layer,
        Kind::Rect {
            w: 5.0,
            h: 5.0,
            radius: 0.0,
        },
        Affine::translate((0.0, 600.0)),
        Some([8, 8, 8, 255]),
    );
    let (id, _) = ed.join_paths(&[c, b, a]).unwrap(); // selection order doesn't matter
    assert_eq!(anchors(&ed, id).len(), 6);
    assert_eq!(
        anchors(&ed, id)[0],
        pt(0.0, 0.0),
        "the chain starts with the bottom path"
    );
    assert_eq!(anchors(&ed, id)[5], pt(40.0, 0.0));
    assert_eq!(
        ed.doc.node(id).unwrap().style.fill,
        Some(Paint::Solid([200, 0, 0, 255]))
    );
    let kids = ed.doc.node(layer).unwrap().kind.children().to_vec();
    assert_eq!(kids, vec![below, id, above]);
}

#[test]
fn joining_one_open_path_closes_it() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    // Ends apart: a straight closing segment is implied.
    let a = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)])),
        Affine::IDENTITY,
        Some([1, 1, 1, 255]),
    );
    let (id, _) = ed.join_paths(&[a]).unwrap();
    let np = NodePath::from_bezpath(&path_of(&ed, id));
    assert!(np.subpaths[0].closed);
    assert_eq!(np.node_count(), 3);
    assert_eq!(
        ed.doc.hit_test(pt(70.0, 30.0), 0.0),
        Some(id),
        "the triangle is filled"
    );
    // Ends on the same point: the duplicate is folded away.
    let b = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[
            (0.0, 300.0),
            (50.0, 300.0),
            (50.0, 350.0),
            (0.0, 300.0),
        ])),
        Affine::IDENTITY,
        None,
    );
    let (id2, _) = ed.join_paths(&[b]).unwrap();
    let np2 = NodePath::from_bezpath(&path_of(&ed, id2));
    assert!(np2.subpaths[0].closed);
    assert_eq!(np2.node_count(), 3, "no doubled anchor");
}

#[test]
fn joins_that_make_no_sense_are_refused_without_a_trace() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let two_points = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 0.0), (5.0, 5.0)])),
        Affine::IDENTITY,
        None,
    );
    let mut closed = open_path(&[(0.0, 50.0), (10.0, 50.0), (10.0, 60.0)]);
    closed.close_path();
    let closed_id = add(&mut ed, layer, Kind::Path(closed), Affine::IDENTITY, None);
    let rect = add(
        &mut ed,
        layer,
        Kind::Rect {
            w: 5.0,
            h: 5.0,
            radius: 0.0,
        },
        Affine::IDENTITY,
        Some([1, 1, 1, 255]),
    );
    let open = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 100.0), (5.0, 105.0)])),
        Affine::IDENTITY,
        None,
    );
    let state = ed.state_id();
    assert_eq!(
        ed.join_paths(&[two_points]).unwrap_err(),
        DocError::WrongKind(two_points),
        "two anchors can't close"
    );
    assert_eq!(
        ed.join_paths(&[closed_id]).unwrap_err(),
        DocError::WrongKind(closed_id),
        "already closed"
    );
    assert_eq!(
        ed.join_paths(&[open, closed_id]).unwrap_err(),
        DocError::WrongKind(closed_id)
    );
    assert_eq!(
        ed.join_paths(&[open, rect]).unwrap_err(),
        DocError::WrongKind(rect)
    );
    assert_eq!(ed.state_id(), state);
    assert!(ed.doc.node(open).is_some() && ed.doc.node(rect).is_some());
}

#[test]
fn joining_works_in_world_space_across_transforms() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    // Same local geometry, different placement: they meet only in the world.
    let a = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 0.0), (10.0, 0.0)])),
        Affine::translate((0.0, 0.0)),
        None,
    );
    let b = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 0.0), (10.0, 0.0)])),
        Affine::translate((10.0, 0.0)),
        None,
    );
    let (id, _) = ed.join_paths(&[a, b]).unwrap();
    assert_eq!(
        anchors(&ed, id),
        vec![pt(0.0, 0.0), pt(10.0, 0.0), pt(20.0, 0.0)]
    );
}

// ---- break ----------------------------------------------------------------------------------

#[test]
fn breaking_an_open_path_at_an_interior_anchor_makes_two_paths() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let t = Affine::translate((5.0, 5.0));
    let id = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (20.0, 5.0),
            (30.0, 0.0),
        ])),
        t,
        Some([4, 4, 4, 255]),
    );
    let top = add(
        &mut ed,
        layer,
        Kind::Rect {
            w: 1.0,
            h: 1.0,
            radius: 0.0,
        },
        Affine::IDENTITY,
        Some([5, 5, 5, 255]),
    );
    let (new, dirty) = ed.break_path(id, NodeRef { sub: 0, idx: 2 }).unwrap();
    let new = new.expect("a second path");
    assert!(dirty.is_some());
    assert_eq!(
        anchors(&ed, id),
        vec![pt(0.0, 0.0), pt(10.0, 0.0), pt(20.0, 5.0)]
    );
    assert_eq!(anchors(&ed, new), vec![pt(20.0, 5.0), pt(30.0, 0.0)]);
    let (a, b) = (ed.doc.node(id).unwrap(), ed.doc.node(new).unwrap());
    assert_eq!(
        (a.transform, a.style.clone()),
        (b.transform, b.style.clone()),
        "same transform and style"
    );
    assert_eq!(
        ed.doc.node(layer).unwrap().kind.children().to_vec(),
        vec![id, new, top],
        "just above the original"
    );
    ed.undo().unwrap();
    assert!(ed.doc.node(new).is_none());
    assert_eq!(
        anchors(&ed, id).len(),
        4,
        "one undo step puts it back together"
    );
}

#[test]
fn breaking_keeps_curves_and_drops_the_handle_across_the_cut() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.curve_to((10.0, 20.0), (30.0, 20.0), (40.0, 0.0));
    p.curve_to((50.0, -20.0), (70.0, -20.0), (80.0, 0.0));
    let id = add(&mut ed, layer, Kind::Path(p), Affine::IDENTITY, None);
    let (new, _) = ed.break_path(id, NodeRef { sub: 0, idx: 1 }).unwrap();
    let first = NodePath::from_bezpath(&path_of(&ed, id));
    let second = NodePath::from_bezpath(&path_of(&ed, new.unwrap()));
    let end_of_first = first.subpaths[0].anchors.last().unwrap();
    let start_of_second = second.subpaths[0].anchors[0];
    assert_eq!(
        end_of_first.handle_in,
        Vec2::new(-10.0, 20.0),
        "the arriving handle stays"
    );
    assert_eq!(
        end_of_first.handle_out,
        Vec2::ZERO,
        "the leaving one would point at nothing"
    );
    assert_eq!(start_of_second.handle_out, Vec2::new(10.0, -20.0));
    assert_eq!(start_of_second.handle_in, Vec2::ZERO);
}

#[test]
fn breaking_a_closed_path_opens_it_at_that_anchor() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let mut p = open_path(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
    p.close_path();
    let id = add(
        &mut ed,
        layer,
        Kind::Path(p),
        Affine::IDENTITY,
        Some([1, 1, 1, 255]),
    );
    let (new, _) = ed.break_path(id, NodeRef { sub: 0, idx: 2 }).unwrap();
    assert!(new.is_none(), "no second object: the path is just opened");
    let np = NodePath::from_bezpath(&path_of(&ed, id));
    assert!(!np.subpaths[0].closed);
    let pos: Vec<Point> = np.subpaths[0].anchors.iter().map(|a| a.pos).collect();
    assert_eq!(
        pos,
        vec![
            pt(10.0, 10.0),
            pt(0.0, 10.0),
            pt(0.0, 0.0),
            pt(10.0, 0.0),
            pt(10.0, 10.0)
        ]
    );
    ed.undo().unwrap();
    assert!(NodePath::from_bezpath(&path_of(&ed, id)).subpaths[0].closed);
}

#[test]
fn breaking_at_an_end_or_a_non_path_is_refused() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let id = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 0.0), (10.0, 0.0), (20.0, 0.0)])),
        Affine::IDENTITY,
        None,
    );
    let rect = add(
        &mut ed,
        layer,
        Kind::Rect {
            w: 5.0,
            h: 5.0,
            radius: 0.0,
        },
        Affine::IDENTITY,
        Some([1, 1, 1, 255]),
    );
    let state = ed.state_id();
    assert_eq!(
        ed.break_path(id, NodeRef { sub: 0, idx: 0 }).unwrap_err(),
        DocError::NothingToDo
    );
    assert_eq!(
        ed.break_path(id, NodeRef { sub: 0, idx: 2 }).unwrap_err(),
        DocError::NothingToDo
    );
    assert_eq!(
        ed.break_path(id, NodeRef { sub: 3, idx: 0 }).unwrap_err(),
        DocError::NothingToDo,
        "no such subpath"
    );
    assert_eq!(
        ed.break_path(rect, NodeRef { sub: 0, idx: 0 }).unwrap_err(),
        DocError::WrongKind(rect)
    );
    assert_eq!(ed.state_id(), state);
}

#[test]
fn join_then_break_round_trips_the_anchors() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let a = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(0.0, 0.0), (10.0, 5.0)])),
        Affine::IDENTITY,
        None,
    );
    let b = add(
        &mut ed,
        layer,
        Kind::Path(open_path(&[(10.0, 5.0), (20.0, 0.0)])),
        Affine::IDENTITY,
        None,
    );
    let (joined, _) = ed.join_paths(&[a, b]).unwrap();
    assert_eq!(anchors(&ed, joined).len(), 3);
    let (second, _) = ed.break_path(joined, NodeRef { sub: 0, idx: 1 }).unwrap();
    assert_eq!(anchors(&ed, joined), vec![pt(0.0, 0.0), pt(10.0, 5.0)]);
    assert_eq!(
        anchors(&ed, second.unwrap()),
        vec![pt(10.0, 5.0), pt(20.0, 0.0)]
    );
    ed.doc.check_invariants().unwrap();
    let _ = PathSeg::Line(kurbo::Line::new(pt(0.0, 0.0), pt(1.0, 1.0)));
}
