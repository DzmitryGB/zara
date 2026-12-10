use kurbo::Affine;
use zara_doc::*;

fn square(ed: &mut Editor, layer: ObjId, x: f64) -> ObjId {
    let id = ed.doc.alloc_id();
    let node = Node::new(
        id,
        Kind::Rect {
            w: 10.0,
            h: 10.0,
            radius: 0.0,
        },
    )
    .with_transform(Affine::translate((x, 0.0)))
    .with_style(Style::fill([1, 2, 3, 255]));
    let index = ed.doc.node(layer).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(layer),
        index,
        subtree: SubTree::single(node),
    })
    .unwrap();
    id
}

fn names(ed: &Editor) -> Vec<String> {
    ed.doc.layers().into_iter().map(|l| l.name).collect()
}

#[test]
fn a_new_document_has_one_default_named_layer() {
    let ed = Editor::new();
    let l = ed.doc.layers();
    assert_eq!(l.len(), 1);
    assert_eq!(
        (l[0].name.as_str(), l[0].visible, l[0].count),
        ("Layer 1", true, 0)
    );
}

#[test]
fn add_layer_goes_on_top_with_a_unique_name_and_is_one_undo_step() {
    let mut ed = Editor::new();
    let a = ed.doc.roots()[0];
    let b = ed.add_layer().unwrap();
    let c = ed.add_layer().unwrap();
    assert_eq!(ed.doc.roots(), &[a, b, c]);
    assert_eq!(names(&ed), ["Layer 1", "Layer 2", "Layer 3"]);
    // Renaming one to "Layer 4" makes the next new layer skip that name.
    ed.exec(Command::SetName {
        id: a,
        name: Some("Layer 4".into()),
    })
    .unwrap();
    let d = ed.add_layer().unwrap();
    assert_eq!(
        ed.doc.layers().last().unwrap().name,
        "Layer 5",
        "Layer 4 is taken"
    );
    ed.undo().unwrap();
    assert!(ed.doc.node(d).is_none());
}

#[test]
fn layers_report_visibility_and_child_counts() {
    let mut ed = Editor::new();
    let a = ed.doc.roots()[0];
    let b = ed.add_layer().unwrap();
    square(&mut ed, a, 0.0);
    square(&mut ed, a, 20.0);
    square(&mut ed, b, 0.0);
    ed.exec(Command::SetVisible {
        id: b,
        visible: false,
    })
    .unwrap();
    let l = ed.doc.layers();
    assert_eq!((l[0].count, l[0].visible), (2, true));
    assert_eq!((l[1].count, l[1].visible), (1, false));
}

#[test]
fn rename_round_trips_through_undo_and_the_file() {
    let mut ed = Editor::new();
    let a = ed.doc.roots()[0];
    ed.exec(Command::SetName {
        id: a,
        name: Some("Background".into()),
    })
    .unwrap();
    assert_eq!(names(&ed), ["Background"]);
    let mut bytes = Vec::new();
    ed.doc.save(&mut bytes).unwrap();
    let loaded = Document::load(&bytes[..]).unwrap();
    assert_eq!(loaded.layers()[0].name, "Background");
    ed.undo().unwrap();
    assert_eq!(names(&ed), ["Layer 1"], "undo clears the name again");
    ed.redo().unwrap();
    assert_eq!(names(&ed), ["Background"]);
    // Clearing the name brings back the default.
    ed.exec(Command::SetName { id: a, name: None }).unwrap();
    assert_eq!(names(&ed), ["Layer 1"]);
}

#[test]
fn move_layer_reorders_paint_order_and_clamps_at_the_ends() {
    let mut ed = Editor::new();
    let a = ed.doc.roots()[0];
    let b = ed.add_layer().unwrap();
    let c = ed.add_layer().unwrap();
    assert!(ed.doc.move_layer_command(c, 1).is_none(), "already on top");
    assert!(
        ed.doc.move_layer_command(a, -1).is_none(),
        "already at the bottom"
    );
    let cmd = ed.doc.move_layer_command(a, 1).unwrap();
    ed.exec(cmd).unwrap();
    assert_eq!(ed.doc.roots(), &[b, a, c]);
    let cmd = ed.doc.move_layer_command(a, 5).unwrap();
    ed.exec(cmd).unwrap();
    assert_eq!(ed.doc.roots(), &[b, c, a], "a delta past the end clamps");
    ed.undo().unwrap();
    ed.undo().unwrap();
    assert_eq!(ed.doc.roots(), &[a, b, c]);
    ed.doc.check_invariants().unwrap();
}

#[test]
fn reordering_layers_changes_what_is_on_top_in_the_scene_and_hit_tests() {
    let mut ed = Editor::new();
    let bottom = ed.doc.roots()[0];
    let top = ed.add_layer().unwrap();
    let under = square(&mut ed, bottom, 0.0);
    let over = square(&mut ed, top, 0.0); // same place, on the higher layer
    let p = kurbo::Point::new(5.0, 5.0);
    assert_eq!(ed.doc.hit_test(p, 0.0), Some(over));
    let cmd = ed.doc.move_layer_command(bottom, 1).unwrap();
    ed.exec(cmd).unwrap();
    assert_eq!(
        ed.doc.hit_test(p, 0.0),
        Some(under),
        "the lower layer is now on top"
    );
    let scene = build_scene(&ed.doc);
    assert_eq!(scene.objects.last().unwrap().id, under.0);
}

#[test]
fn only_the_last_layer_cannot_be_removed_and_removal_is_undoable() {
    let mut ed = Editor::new();
    let a = ed.doc.roots()[0];
    assert!(
        ed.doc.remove_layer_command(a).is_none(),
        "a document keeps one layer"
    );
    let b = ed.add_layer().unwrap();
    let s = square(&mut ed, b, 0.0);
    let cmd = ed.doc.remove_layer_command(b).unwrap();
    ed.exec(cmd).unwrap();
    assert_eq!(ed.doc.roots(), &[a]);
    assert!(ed.doc.node(s).is_none(), "its contents go with it");
    ed.undo().unwrap();
    assert_eq!(ed.doc.roots(), &[a, b]);
    assert!(ed.doc.node(s).is_some(), "undo brings the contents back");
    assert!(
        ed.doc.remove_layer_command(s).is_none(),
        "a shape is not a layer"
    );
    ed.doc.check_invariants().unwrap();
}

#[test]
fn structure_epoch_changes_only_for_edits_that_alter_what_is_drawn_or_its_order() {
    let mut ed = Editor::new();
    let a = ed.doc.roots()[0];
    let e0 = ed.doc.structure_epoch();
    let s = square(&mut ed, a, 0.0);
    let e1 = ed.doc.structure_epoch();
    assert_ne!(e1, e0, "adding");
    // Moving, restyling and renaming a shape leave the list of drawn objects alone.
    let cmd = ed.doc.move_command(&[s], 5.0, 5.0);
    ed.exec(cmd).unwrap();
    ed.exec(Command::SetStyle {
        id: s,
        style: Box::new(Style::fill([9, 9, 9, 255])),
    })
    .unwrap();
    ed.exec(Command::SetName {
        id: s,
        name: Some("x".into()),
    })
    .unwrap();
    assert_eq!(
        ed.doc.structure_epoch(),
        e1,
        "transform, style and name edits"
    );
    ed.exec(Command::SetVisible {
        id: s,
        visible: false,
    })
    .unwrap();
    let e2 = ed.doc.structure_epoch();
    assert_ne!(e2, e1, "hiding");
    let b = ed.add_layer().unwrap();
    let e3 = ed.doc.structure_epoch();
    let cmd = ed.doc.move_layer_command(b, -1).unwrap();
    ed.exec(cmd).unwrap();
    assert_ne!(ed.doc.structure_epoch(), e3, "reordering");
    // Undo and redo of such edits count too, so a render scene can tell it is stale.
    let before_undo = ed.doc.structure_epoch();
    ed.undo().unwrap();
    assert_ne!(ed.doc.structure_epoch(), before_undo, "undoing a reorder");
    let c = ed.doc.structure_epoch();
    ed.exec(Command::Remove { id: s }).unwrap();
    assert_ne!(ed.doc.structure_epoch(), c, "removing");
}
