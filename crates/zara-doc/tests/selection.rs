use kurbo::{Affine, Point, Rect};
use zara_doc::*;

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
    .with_style(Style::fill([10, 20, 30, 255]));
    let index = ed.doc.node(parent).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(parent),
        index,
        subtree: SubTree::single(node),
    })
    .unwrap();
    id
}

fn group(ed: &mut Editor, parent: ObjId, t: Affine) -> ObjId {
    let id = ed.doc.alloc_id();
    let node = Node::new(id, Kind::Group { children: vec![] }).with_transform(t);
    let index = ed.doc.node(parent).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(parent),
        index,
        subtree: SubTree::single(node),
    })
    .unwrap();
    id
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

/// Layer with three squares at x = 0, 100, 200 (size 50, y = 0).
fn three() -> (Editor, ObjId, [ObjId; 3]) {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let a = square(&mut ed, l, 0.0, 0.0, 50.0);
    let b = square(&mut ed, l, 100.0, 0.0, 50.0);
    let c = square(&mut ed, l, 200.0, 0.0, 50.0);
    (ed, l, [a, b, c])
}

#[test]
fn click_selects_replaces_and_empty_click_clears() {
    let (ed, _, [a, b, _]) = three();
    let mut sel = Selection::new();
    assert_eq!(
        sel.press(&ed.doc, pt(25.0, 25.0), 0.0, false),
        PressAction::Move
    );
    assert_eq!(sel.ids(), &[a]);
    // Clicking another object replaces the selection.
    assert_eq!(
        sel.press(&ed.doc, pt(125.0, 25.0), 0.0, false),
        PressAction::Move
    );
    assert_eq!(sel.ids(), &[b]);
    // Clicking empty space starts a marquee and clears.
    assert_eq!(
        sel.press(&ed.doc, pt(75.0, 25.0), 0.0, false),
        PressAction::Marquee
    );
    assert!(sel.is_empty());
}

#[test]
fn pressing_a_selected_object_keeps_the_whole_selection_for_moving() {
    let (ed, _, [a, b, _]) = three();
    let mut sel = Selection::new();
    sel.select_rect(
        &ed.doc,
        Rect::new(-10.0, -10.0, 160.0, 60.0),
        RectMode::Contain,
        false,
    );
    assert_eq!(sel.ids(), &[a, b]);
    // Grabbing one of the selected objects must not collapse the selection.
    assert_eq!(
        sel.press(&ed.doc, pt(25.0, 25.0), 0.0, false),
        PressAction::Move
    );
    assert_eq!(sel.ids(), &[a, b]);
}

#[test]
fn shift_click_adds_and_toggles() {
    let (ed, _, [a, b, _]) = three();
    let mut sel = Selection::new();
    sel.press(&ed.doc, pt(25.0, 25.0), 0.0, false);
    assert_eq!(
        sel.press(&ed.doc, pt(125.0, 25.0), 0.0, true),
        PressAction::Move
    );
    assert_eq!(sel.ids(), &[a, b]);
    assert_eq!(
        sel.press(&ed.doc, pt(25.0, 25.0), 0.0, true),
        PressAction::Deselected
    );
    assert_eq!(sel.ids(), &[b]);
    // Shift on empty space keeps the selection.
    assert_eq!(
        sel.press(&ed.doc, pt(75.0, 25.0), 0.0, true),
        PressAction::Marquee
    );
    assert_eq!(sel.ids(), &[b]);
}

#[test]
fn clicking_inside_a_group_selects_the_group() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let g = group(&mut ed, l, Affine::translate((300.0, 0.0)));
    square(&mut ed, g, 0.0, 0.0, 40.0);
    square(&mut ed, g, 60.0, 0.0, 40.0);
    let mut sel = Selection::new();
    sel.press(&ed.doc, pt(320.0, 20.0), 0.0, false);
    assert_eq!(sel.ids(), &[g]);
    assert_eq!(
        sel.bounds(&ed.doc),
        Some(Rect::new(300.0, 0.0, 400.0, 40.0))
    );
    assert_eq!(sel.shape_ids(&ed.doc).len(), 3); // the group and its two squares
}

#[test]
fn rubber_band_needs_full_enclosure_and_skips_hidden() {
    let (mut ed, _, [a, b, c]) = three();
    let mut sel = Selection::new();
    // Covers a fully, b only partly.
    sel.select_rect(
        &ed.doc,
        Rect::new(-5.0, -5.0, 120.0, 55.0),
        RectMode::Contain,
        false,
    );
    assert_eq!(sel.ids(), &[a]);
    // Additive keeps what was selected.
    sel.select_rect(
        &ed.doc,
        Rect::new(195.0, -5.0, 255.0, 55.0),
        RectMode::Contain,
        true,
    );
    assert_eq!(sel.ids(), &[a, c]);
    // Hidden objects are not picked.
    ed.exec(Command::SetVisible {
        id: b,
        visible: false,
    })
    .unwrap();
    sel.select_rect(
        &ed.doc,
        Rect::new(-5.0, -5.0, 300.0, 55.0),
        RectMode::Contain,
        false,
    );
    assert_eq!(sel.ids(), &[a, c]);
}

#[test]
fn rubber_band_selects_a_group_only_when_all_of_it_is_inside() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let g = group(&mut ed, l, Affine::IDENTITY);
    square(&mut ed, g, 0.0, 0.0, 40.0);
    square(&mut ed, g, 200.0, 0.0, 40.0);
    let mut sel = Selection::new();
    sel.select_rect(
        &ed.doc,
        Rect::new(-5.0, -5.0, 100.0, 50.0),
        RectMode::Contain,
        false,
    );
    assert!(sel.is_empty(), "half the group is outside");
    sel.select_rect(
        &ed.doc,
        Rect::new(-5.0, -5.0, 300.0, 50.0),
        RectMode::Contain,
        false,
    );
    assert_eq!(sel.ids(), &[g]);
}

#[test]
fn select_all_takes_top_level_objects_on_all_layers() {
    let (mut ed, _, [a, b, c]) = three();
    let l2 = ed.doc.alloc_id();
    ed.exec(Command::Add {
        parent: None,
        index: 1,
        subtree: SubTree::single(Node::new(l2, Kind::Layer { children: vec![] })),
    })
    .unwrap();
    let d = square(&mut ed, l2, 0.0, 100.0, 10.0);
    let mut sel = Selection::new();
    sel.select_all(&ed.doc);
    assert_eq!(sel.ids(), &[a, b, c, d]);
}

#[test]
fn move_is_one_undo_step_and_round_trips() {
    let (mut ed, _, [a, b, c]) = three();
    let before = ed.doc.snapshot();
    let depth = ed.undo_depth();
    let cmd = ed.doc.move_command(&[a, b], 10.0, 20.0);
    let dirty = ed.exec(cmd).unwrap().unwrap();
    assert_eq!(ed.undo_depth(), depth + 1);
    assert_eq!(ed.doc.bounds_of(a), Some(Rect::new(10.0, 20.0, 60.0, 70.0)));
    assert_eq!(
        ed.doc.bounds_of(b),
        Some(Rect::new(110.0, 20.0, 160.0, 70.0))
    );
    assert_eq!(
        ed.doc.bounds_of(c),
        Some(Rect::new(200.0, 0.0, 250.0, 50.0)),
        "unselected stays"
    );
    // The dirty rectangle covers where objects were and where they went.
    assert!(dirty.x0 <= 0.0 && dirty.y0 <= 0.0 && dirty.x1 >= 160.0 && dirty.y1 >= 70.0);
    ed.undo().unwrap();
    assert_eq!(ed.doc.snapshot(), before);
}

#[test]
fn move_converts_the_world_delta_through_a_scaled_rotated_parent() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    // Parent scales by 2 and rotates 90 degrees: local +x is world +y.
    let g = group(
        &mut ed,
        l,
        Affine::rotate(std::f64::consts::FRAC_PI_2) * Affine::scale(2.0),
    );
    let s = square(&mut ed, g, 0.0, 0.0, 10.0);
    let before = ed.doc.bounds_of(s).unwrap();
    // Move the child by 30 world units to the right.
    let cmd = ed.doc.move_command(&[s], 30.0, 0.0);
    ed.exec(cmd).unwrap();
    let after = ed.doc.bounds_of(s).unwrap();
    assert!(
        (after.x0 - before.x0 - 30.0).abs() < 1e-9,
        "{before:?} -> {after:?}"
    );
    assert!((after.y0 - before.y0).abs() < 1e-9);
    assert!((after.width() - before.width()).abs() < 1e-9);
}

#[test]
fn delete_is_one_undo_step_and_selection_forgets_deleted_ids() {
    let (mut ed, _, [a, b, c]) = three();
    let before = ed.doc.snapshot();
    let mut sel = Selection::new();
    sel.select_rect(
        &ed.doc,
        Rect::new(-5.0, -5.0, 160.0, 55.0),
        RectMode::Contain,
        false,
    );
    assert_eq!(sel.ids(), &[a, b]);
    let cmd = ed.doc.delete_command(sel.ids());
    ed.exec(cmd).unwrap();
    sel.retain_existing(&ed.doc);
    assert!(sel.is_empty());
    assert!(ed.doc.node(a).is_none() && ed.doc.node(b).is_none() && ed.doc.node(c).is_some());
    ed.undo().unwrap();
    assert_eq!(ed.doc.snapshot(), before);
    ed.doc.check_invariants().unwrap();
}

fn ellipse(ed: &mut Editor, parent: ObjId, t: Affine, rx: f64, ry: f64, style: Style) -> ObjId {
    let id = ed.doc.alloc_id();
    let node = Node::new(id, Kind::Ellipse { rx, ry })
        .with_transform(t)
        .with_style(style);
    let index = ed.doc.node(parent).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(parent),
        index,
        subtree: SubTree::single(node),
    })
    .unwrap();
    id
}

#[test]
fn touch_mode_selects_partly_covered_objects_that_contain_mode_skips() {
    let (ed, _, [a, b, c]) = three();
    let mut sel = Selection::new();
    // Covers all of `a` and the left half of `b`; `c` is far away.
    let r = Rect::new(-5.0, -5.0, 120.0, 55.0);
    sel.select_rect(&ed.doc, r, RectMode::Contain, false);
    assert_eq!(sel.ids(), &[a]);
    sel.select_rect(&ed.doc, r, RectMode::Touch, false);
    assert_eq!(sel.ids(), &[a, b]);
    assert!(!sel.contains(c));
}

#[test]
fn touch_mode_catches_a_shape_that_encloses_the_whole_rectangle() {
    let (ed, _, [a, _, _]) = three();
    let mut sel = Selection::new();
    // A tiny band entirely inside `a`'s fill: no edge crosses it.
    sel.select_rect(
        &ed.doc,
        Rect::new(20.0, 20.0, 30.0, 30.0),
        RectMode::Touch,
        false,
    );
    assert_eq!(sel.ids(), &[a]);
}

#[test]
fn touch_mode_uses_real_outline_not_bounding_box() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    // Circle radius 50 at the origin: its bounding box corner (50, 50) is empty space.
    let circle = ellipse(
        &mut ed,
        l,
        Affine::IDENTITY,
        50.0,
        50.0,
        Style::fill([1, 2, 3, 255]),
    );
    let mut sel = Selection::new();
    let corner = Rect::new(40.0, 40.0, 60.0, 60.0);
    sel.select_rect(&ed.doc, corner, RectMode::Touch, false);
    assert!(sel.is_empty(), "the box corner does not touch the circle");
    sel.select_rect(
        &ed.doc,
        Rect::new(30.0, 30.0, 60.0, 60.0),
        RectMode::Touch,
        false,
    );
    assert_eq!(
        sel.ids(),
        &[circle],
        "(30,30) is inside the circle (distance 42 < 50)"
    );
}

#[test]
fn touch_mode_ignores_the_hole_of_an_unfilled_outline() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let style = Style {
        stroke: Some(Stroke::solid([0, 0, 0, 255], 4.0)),
        ..Style::default()
    };
    let ring = ellipse(&mut ed, l, Affine::IDENTITY, 50.0, 50.0, style);
    let mut sel = Selection::new();
    sel.select_rect(
        &ed.doc,
        Rect::new(-10.0, -10.0, 10.0, 10.0),
        RectMode::Touch,
        false,
    );
    assert!(
        sel.is_empty(),
        "inside an unfilled ring there is nothing to touch"
    );
    sel.select_rect(
        &ed.doc,
        Rect::new(46.0, -5.0, 60.0, 5.0),
        RectMode::Touch,
        false,
    );
    assert_eq!(sel.ids(), &[ring], "the stroke crosses the rectangle");
    // Just outside the geometry but within half the stroke width (2 units).
    sel.clear();
    sel.select_rect(
        &ed.doc,
        Rect::new(51.0, -5.0, 60.0, 5.0),
        RectMode::Touch,
        false,
    );
    assert_eq!(sel.ids(), &[ring], "the outer half of the stroke counts");
    sel.clear();
    sel.select_rect(
        &ed.doc,
        Rect::new(53.0, -5.0, 60.0, 5.0),
        RectMode::Touch,
        false,
    );
    assert!(sel.is_empty());
}

#[test]
fn touch_mode_selects_a_group_when_one_member_touches_and_skips_hidden() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let g = group(&mut ed, l, Affine::IDENTITY);
    square(&mut ed, g, 0.0, 0.0, 40.0);
    square(&mut ed, g, 500.0, 0.0, 40.0);
    let hidden = square(&mut ed, l, 0.0, 200.0, 40.0);
    ed.exec(Command::SetVisible {
        id: hidden,
        visible: false,
    })
    .unwrap();
    let mut sel = Selection::new();
    sel.select_rect(
        &ed.doc,
        Rect::new(30.0, 30.0, 80.0, 80.0),
        RectMode::Touch,
        false,
    );
    assert_eq!(
        sel.ids(),
        &[g],
        "the whole group is selected once, not its members"
    );
    sel.select_rect(
        &ed.doc,
        Rect::new(0.0, 190.0, 80.0, 260.0),
        RectMode::Touch,
        false,
    );
    assert!(sel.is_empty(), "hidden objects are never touched");
}

#[test]
fn touch_mode_respects_object_transforms_and_additive() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    // A thin, rotated, scaled ellipse: bounding box is large, the shape is a diagonal sliver.
    let t = Affine::translate((100.0, 100.0))
        * Affine::rotate(std::f64::consts::FRAC_PI_4)
        * Affine::scale(2.0);
    let sliver = ellipse(&mut ed, l, t, 60.0, 3.0, Style::fill([1, 1, 1, 255]));
    let other = square(&mut ed, l, 400.0, 0.0, 20.0);
    let mut sel = Selection::new();
    // The sliver runs along the (1,1) diagonal from about (15,15) to (185,185). The
    // top-right corner of its bounding box is empty space.
    let bb = ed.doc.bounds_of(sliver).unwrap();
    let miss = Rect::new(160.0, 20.0, 180.0, 40.0);
    assert!(
        bb.x0 < miss.x0 && miss.x1 < bb.x1 && bb.y0 < miss.y0 && miss.y1 < bb.y1,
        "the miss rectangle lies inside the bounding box: {bb:?}"
    );
    sel.select_rect(&ed.doc, miss, RectMode::Touch, false);
    assert!(sel.is_empty());
    // On the diagonal.
    sel.select_rect(
        &ed.doc,
        Rect::new(160.0, 160.0, 170.0, 170.0),
        RectMode::Touch,
        false,
    );
    assert_eq!(sel.ids(), &[sliver]);
    // Additive keeps what was selected.
    sel.select_rect(
        &ed.doc,
        Rect::new(395.0, -5.0, 430.0, 5.0),
        RectMode::Touch,
        true,
    );
    assert_eq!(sel.ids(), &[sliver, other]);
}
