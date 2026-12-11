use kurbo::Point;
use zara_doc::arrange::Arrange;
use zara_doc::tools::{shape_from_drag, ShapeOpts, ShapeTool};
use zara_doc::*;

fn shapes(ed: &mut Editor, parent: ObjId, n: usize) -> Vec<ObjId> {
    (0..n)
        .map(|i| {
            let s = shape_from_drag(
                ShapeTool::Rect,
                Point::new(i as f64 * 10.0, 0.0),
                Point::new(i as f64 * 10.0 + 8.0, 8.0),
                ShapeOpts::default(),
            )
            .unwrap();
            ed.add_shape(parent, s).unwrap().0
        })
        .collect()
}

fn order(ed: &Editor, parent: ObjId) -> Vec<ObjId> {
    ed.doc.node(parent).unwrap().kind.children().to_vec()
}

fn pick(all: &[ObjId], at: &[usize]) -> Vec<ObjId> {
    at.iter().map(|&i| all[i]).collect()
}

fn layer(ed: &Editor) -> ObjId {
    ed.doc.roots()[0]
}

#[test]
fn front_and_back_move_one_object_past_everything() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 4);
    ed.arrange(&pick(&v, &[1]), Arrange::ToFront).unwrap();
    assert_eq!(order(&ed, l), pick(&v, &[0, 2, 3, 1]));
    ed.arrange(&pick(&v, &[2]), Arrange::ToBack).unwrap();
    assert_eq!(order(&ed, l), pick(&v, &[2, 0, 3, 1]));
    ed.doc.check_invariants().unwrap();
}

#[test]
fn forward_and_backward_move_one_step() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 4);
    ed.arrange(&pick(&v, &[0]), Arrange::Forward).unwrap();
    assert_eq!(order(&ed, l), pick(&v, &[1, 0, 2, 3]));
    ed.arrange(&pick(&v, &[3]), Arrange::Backward).unwrap();
    assert_eq!(order(&ed, l), pick(&v, &[1, 0, 3, 2]));
    // Several presses walk it up one at a time.
    ed.arrange(&pick(&v, &[1]), Arrange::Forward).unwrap();
    ed.arrange(&pick(&v, &[1]), Arrange::Forward).unwrap();
    assert_eq!(order(&ed, l), pick(&v, &[0, 3, 1, 2]));
}

#[test]
fn already_there_is_nothing_to_do_and_leaves_no_undo_step() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 4);
    ed.seal();
    let before = order(&ed, l);
    for (sel, how) in [
        (vec![3], Arrange::ToFront),
        (vec![3], Arrange::Forward),
        (vec![0], Arrange::ToBack),
        (vec![0], Arrange::Backward),
        (vec![2, 3], Arrange::ToFront),
        (vec![2, 3], Arrange::Forward),
        (vec![0, 1, 2, 3], Arrange::Forward),
    ] {
        let r = ed.arrange(&pick(&v, &sel), how);
        assert!(matches!(r, Err(DocError::NothingToDo)), "{sel:?} {how:?}");
    }
    assert_eq!(order(&ed, l), before);
    ed.undo().unwrap(); // undoes the shape creation, not a phantom arrange step
    assert_eq!(order(&ed, l).len(), 3);
}

#[test]
fn a_selection_keeps_its_internal_order_and_blocks_move_together() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 5); // A B C D E = 0..4
    let go = |ed: &mut Editor, sel: &[usize], how| {
        ed.arrange(&pick(&v, sel), how).unwrap();
        let o = order(ed, l);
        ed.undo().unwrap();
        o
    };
    // Apart: B and D.
    assert_eq!(
        go(&mut ed, &[1, 3], Arrange::ToFront),
        pick(&v, &[0, 2, 4, 1, 3])
    );
    assert_eq!(
        go(&mut ed, &[1, 3], Arrange::ToBack),
        pick(&v, &[1, 3, 0, 2, 4])
    );
    assert_eq!(
        go(&mut ed, &[1, 3], Arrange::Forward),
        pick(&v, &[0, 2, 1, 4, 3])
    );
    assert_eq!(
        go(&mut ed, &[1, 3], Arrange::Backward),
        pick(&v, &[1, 0, 3, 2, 4])
    );
    // Together: B and C move as one block.
    assert_eq!(
        go(&mut ed, &[1, 2], Arrange::Forward),
        pick(&v, &[0, 3, 1, 2, 4])
    );
    assert_eq!(
        go(&mut ed, &[1, 2], Arrange::Backward),
        pick(&v, &[1, 2, 0, 3, 4])
    );
    // The top one cannot go up but the other still can.
    assert_eq!(
        go(&mut ed, &[2, 4], Arrange::Forward),
        pick(&v, &[0, 1, 3, 2, 4])
    );
}

#[test]
fn objects_only_move_among_their_own_siblings() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let gid = ed.doc.alloc_id();
    ed.exec(Command::Add {
        parent: Some(l),
        index: 0,
        subtree: SubTree::single(Node::new(gid, Kind::Group { children: vec![] })),
    })
    .unwrap();
    let inner = shapes(&mut ed, gid, 3);
    let outer = shapes(&mut ed, l, 2);
    // Front for a shape in the group stays inside the group, below the loose shapes.
    ed.arrange(&pick(&inner, &[0]), Arrange::ToFront).unwrap();
    assert_eq!(order(&ed, gid), pick(&inner, &[1, 2, 0]));
    assert_eq!(order(&ed, l), vec![gid, outer[0], outer[1]]);
    // One selection spanning two parents: each is restacked in its own.
    ed.arrange(&[inner[1], outer[0]], Arrange::ToFront).unwrap();
    assert_eq!(order(&ed, gid), pick(&inner, &[2, 0, 1]));
    assert_eq!(order(&ed, l), vec![gid, outer[1], outer[0]]);
    // The group itself is a sibling of the loose shapes and goes to the front as a unit.
    ed.arrange(&[gid], Arrange::ToFront).unwrap();
    assert_eq!(order(&ed, l), vec![outer[1], outer[0], gid]);
    ed.doc.check_invariants().unwrap();
}

#[test]
fn undo_and_redo_are_one_step_and_the_scene_paints_in_the_new_order() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 5);
    ed.seal();
    let top = |ed: &Editor| build_scene(&ed.doc).objects.last().unwrap().id;
    assert_eq!(top(&ed), v[4].0);
    ed.arrange(&pick(&v, &[1, 3]), Arrange::ToFront).unwrap();
    assert_eq!(order(&ed, l), pick(&v, &[0, 2, 4, 1, 3]));
    assert_eq!(top(&ed), v[3].0, "painted last = on top");
    let ids: Vec<u64> = build_scene(&ed.doc).objects.iter().map(|o| o.id).collect();
    assert_eq!(
        ids,
        pick(&v, &[0, 2, 4, 1, 3])
            .iter()
            .map(|i| i.0)
            .collect::<Vec<_>>()
    );
    ed.undo().unwrap();
    assert_eq!(order(&ed, l), v, "one undo restores the whole move");
    ed.redo().unwrap();
    assert_eq!(order(&ed, l), pick(&v, &[0, 2, 4, 1, 3]));
}

#[test]
fn layers_and_unknown_objects_are_refused_and_nothing_changes() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 3);
    assert!(matches!(
        ed.arrange(&[l], Arrange::ToFront),
        Err(DocError::WrongKind(_))
    ));
    assert!(matches!(
        ed.arrange(&[v[0], ObjId(9999)], Arrange::ToFront),
        Err(DocError::NoSuchNode(_))
    ));
    assert!(matches!(
        ed.arrange(&[v[0], l], Arrange::ToBack),
        Err(DocError::WrongKind(_))
    ));
    assert_eq!(order(&ed, l), v);
    assert!(matches!(
        ed.arrange(&[], Arrange::ToFront),
        Err(DocError::NothingToDo)
    ));
    assert_eq!(Arrange::from_index(0), Some(Arrange::ToFront));
    assert_eq!(Arrange::from_index(3), Some(Arrange::ToBack));
    assert_eq!(Arrange::from_index(4), None);
}

/// Random selections and moves: the result is always a permutation that keeps the selected
/// objects in their order relative to each other and the unselected ones in theirs, and one
/// undo puts everything back.
#[test]
fn random_arrangements_are_stable_permutations_and_undo_exactly() {
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for round in 0..300 {
        let mut ed = Editor::new();
        let l = layer(&ed);
        let n = 2 + next(9);
        let v = shapes(&mut ed, l, n);
        ed.seal();
        let sel: Vec<usize> = (0..n).filter(|_| next(3) == 0).collect();
        let sel_ids = pick(&v, &sel);
        let how = [
            Arrange::ToFront,
            Arrange::ToBack,
            Arrange::Forward,
            Arrange::Backward,
        ][next(4)];
        match ed.arrange(&sel_ids, how) {
            Err(DocError::NothingToDo) => assert_eq!(order(&ed, l), v, "round {round}"),
            Err(e) => panic!("round {round}: {e:?}"),
            Ok(_) => {
                let now = order(&ed, l);
                let mut sorted = now.clone();
                sorted.sort_by_key(|i| i.0);
                let mut want = v.clone();
                want.sort_by_key(|i| i.0);
                assert_eq!(sorted, want, "a permutation, round {round}");
                let sub = |list: &[ObjId], keep: bool| {
                    list.iter()
                        .copied()
                        .filter(|i| sel_ids.contains(i) == keep)
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    sub(&now, true),
                    sub(&v, true),
                    "selected order kept, round {round}"
                );
                assert_eq!(
                    sub(&now, false),
                    sub(&v, false),
                    "others' order kept, round {round}"
                );
                match how {
                    Arrange::ToFront => assert!(
                        now[n - sel.len()..].iter().all(|i| sel_ids.contains(i)),
                        "round {round}"
                    ),
                    Arrange::ToBack => assert!(
                        now[..sel.len()].iter().all(|i| sel_ids.contains(i)),
                        "round {round}"
                    ),
                    _ => {}
                }
                ed.undo().unwrap();
                assert_eq!(order(&ed, l), v, "round {round}");
            }
        }
        ed.doc.check_invariants().unwrap();
    }
}
