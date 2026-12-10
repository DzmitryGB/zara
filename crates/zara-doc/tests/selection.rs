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
    sel.select_rect(&ed.doc, Rect::new(-10.0, -10.0, 160.0, 60.0), false);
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
    sel.select_rect(&ed.doc, Rect::new(-5.0, -5.0, 120.0, 55.0), false);
    assert_eq!(sel.ids(), &[a]);
    // Additive keeps what was selected.
    sel.select_rect(&ed.doc, Rect::new(195.0, -5.0, 255.0, 55.0), true);
    assert_eq!(sel.ids(), &[a, c]);
    // Hidden objects are not picked.
    ed.exec(Command::SetVisible {
        id: b,
        visible: false,
    })
    .unwrap();
    sel.select_rect(&ed.doc, Rect::new(-5.0, -5.0, 300.0, 55.0), false);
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
    sel.select_rect(&ed.doc, Rect::new(-5.0, -5.0, 100.0, 50.0), false);
    assert!(sel.is_empty(), "half the group is outside");
    sel.select_rect(&ed.doc, Rect::new(-5.0, -5.0, 300.0, 50.0), false);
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
    sel.select_rect(&ed.doc, Rect::new(-5.0, -5.0, 160.0, 55.0), false);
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
