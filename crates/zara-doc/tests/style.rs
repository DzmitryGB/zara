use kurbo::Affine;
use zara_doc::*;

fn shape(ed: &mut Editor, parent: ObjId, x: f64, style: Style) -> ObjId {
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

fn group(ed: &mut Editor, parent: ObjId) -> ObjId {
    let id = ed.doc.alloc_id();
    let index = ed.doc.node(parent).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(parent),
        index,
        subtree: SubTree::single(Node::new(id, Kind::Group { children: vec![] })),
    })
    .unwrap();
    id
}

fn fill_of(ed: &Editor, id: ObjId) -> Option<Paint> {
    ed.doc.node(id).unwrap().style.fill.clone()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
fn restyle_changes_only_shapes_whose_style_changes_and_reaches_into_groups() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let a = shape(&mut ed, l, 0.0, Style::fill(RED));
    let g = group(&mut ed, l);
    let b = shape(&mut ed, g, 20.0, Style::fill(RED));
    let c = shape(&mut ed, g, 40.0, Style::fill(BLUE));
    let cmd = ed
        .doc
        .restyle_command(&[a, g], |s| s.fill = Some(Paint::Solid(BLUE)));
    let Command::Batch(cmds) = &cmd else { panic!() };
    assert_eq!(
        cmds.len(),
        2,
        "c is already blue, the group itself has no style: {cmds:?}"
    );
    ed.exec(cmd).unwrap();
    for id in [a, b, c] {
        assert_eq!(fill_of(&ed, id), Some(Paint::Solid(BLUE)));
    }
    ed.undo().unwrap();
    assert_eq!(fill_of(&ed, a), Some(Paint::Solid(RED)));
    assert_eq!(fill_of(&ed, b), Some(Paint::Solid(RED)));
    assert_eq!(fill_of(&ed, c), Some(Paint::Solid(BLUE)));
}

#[test]
fn first_style_looks_inside_groups_and_skips_empty_ones() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let g = group(&mut ed, l);
    assert_eq!(
        ed.doc.first_style(&[g]),
        None,
        "an empty group has no style"
    );
    shape(&mut ed, g, 0.0, Style::fill(BLUE));
    assert_eq!(
        ed.doc.first_style(&[g]).unwrap().fill,
        Some(Paint::Solid(BLUE))
    );
    assert_eq!(ed.doc.first_style(&[]), None);
}

#[test]
fn a_merged_run_is_one_undo_step_that_restores_the_original() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let a = shape(&mut ed, l, 0.0, Style::fill(RED));
    let depth = ed.undo_depth();
    let before = ed.state_id();
    // A slider drag: many small edits with the same key.
    for g in 0..=10u8 {
        let c = [255 - g * 20, g * 20, 0, 255];
        let cmd = ed
            .doc
            .restyle_command(&[a], move |s| s.fill = Some(Paint::Solid(c)));
        ed.exec_merging(cmd, 7).unwrap();
    }
    assert_eq!(ed.undo_depth(), depth + 1, "the whole run is one step");
    assert_eq!(fill_of(&ed, a), Some(Paint::Solid([55, 200, 0, 255])));
    assert_ne!(ed.state_id(), before);
    ed.undo().unwrap();
    assert_eq!(
        fill_of(&ed, a),
        Some(Paint::Solid(RED)),
        "undo returns to before the first edit"
    );
    assert_eq!(ed.state_id(), before);
    ed.redo().unwrap();
    assert_eq!(
        fill_of(&ed, a),
        Some(Paint::Solid([55, 200, 0, 255])),
        "redo reapplies the final state"
    );
}

#[test]
fn each_merged_edit_is_a_new_document_state() {
    // The "modified" flag compares state ids, so a merged edit must change the id even
    // though it adds no undo entry.
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let a = shape(&mut ed, l, 0.0, Style::fill(RED));
    let cmd = ed
        .doc
        .restyle_command(&[a], |s| s.fill = Some(Paint::Solid(BLUE)));
    ed.exec_merging(cmd, 1).unwrap();
    let after_first = ed.state_id();
    let cmd = ed
        .doc
        .restyle_command(&[a], |s| s.fill = Some(Paint::Solid([1, 2, 3, 255])));
    ed.exec_merging(cmd, 1).unwrap();
    assert_ne!(ed.state_id(), after_first);
}

#[test]
fn seal_a_different_key_or_another_edit_ends_the_run() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let a = shape(&mut ed, l, 0.0, Style::fill(RED));
    let recolor = |ed: &mut Editor, c: [u8; 4], key: u64| {
        let cmd = ed
            .doc
            .restyle_command(&[a], move |s| s.fill = Some(Paint::Solid(c)));
        ed.exec_merging(cmd, key).unwrap();
    };
    let d0 = ed.undo_depth();
    recolor(&mut ed, BLUE, 1);
    recolor(&mut ed, [9, 9, 9, 255], 1);
    assert_eq!(ed.undo_depth(), d0 + 1);
    // A different key starts a new step.
    recolor(&mut ed, [8, 8, 8, 255], 2);
    assert_eq!(ed.undo_depth(), d0 + 2);
    // Sealing starts a new step even with the same key.
    ed.seal();
    recolor(&mut ed, [7, 7, 7, 255], 2);
    assert_eq!(ed.undo_depth(), d0 + 3);
    // So does any other edit in between.
    recolor(&mut ed, [6, 6, 6, 255], 2);
    assert_eq!(ed.undo_depth(), d0 + 3, "still merging with the previous");
    shape(&mut ed, l, 50.0, Style::fill(RED));
    recolor(&mut ed, [5, 5, 5, 255], 2);
    assert_eq!(ed.undo_depth(), d0 + 5);
    // Undo and redo end a run too.
    ed.undo().unwrap();
    ed.redo().unwrap();
    let d = ed.undo_depth();
    recolor(&mut ed, [4, 4, 4, 255], 2);
    assert_eq!(ed.undo_depth(), d + 1, "redo sealed the run");
}

#[test]
fn stroke_width_and_toggles_restyle_like_any_property() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let a = shape(
        &mut ed,
        l,
        0.0,
        Style {
            fill: Some(Paint::Solid(RED)),
            stroke: Some(Stroke::solid(BLUE, 1.0)),
            ..Default::default()
        },
    );
    let cmd = ed.doc.restyle_command(&[a], |s| {
        if let Some(st) = s.stroke.as_mut() {
            st.width = 6.0;
        }
    });
    ed.exec(cmd).unwrap();
    assert_eq!(
        ed.doc.node(a).unwrap().style.stroke.as_ref().unwrap().width,
        6.0
    );
    // Bounds grow with the stroke, so the dirty rect and hit testing follow.
    let b = ed.doc.bounds_of(a).unwrap();
    assert_eq!((b.x0, b.x1), (-3.0, 13.0));
    let cmd = ed.doc.restyle_command(&[a], |s| s.stroke = None);
    ed.exec(cmd).unwrap();
    assert_eq!(ed.doc.bounds_of(a).unwrap().x1, 10.0);
    ed.undo().unwrap();
    ed.undo().unwrap();
    assert_eq!(
        ed.doc.node(a).unwrap().style.stroke.as_ref().unwrap().width,
        1.0
    );
}
