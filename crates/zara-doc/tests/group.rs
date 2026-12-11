use kurbo::{Affine, BezPath, Point};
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

fn kids(ed: &Editor, parent: ObjId) -> Vec<ObjId> {
    ed.doc.node(parent).unwrap().kind.children().to_vec()
}

fn pick(all: &[ObjId], at: &[usize]) -> Vec<ObjId> {
    at.iter().map(|&i| all[i]).collect()
}

fn layer(ed: &Editor) -> ObjId {
    ed.doc.roots()[0]
}

fn set_transform(ed: &mut Editor, id: ObjId, t: Affine) {
    ed.exec(Command::SetTransform { id, transform: t }).unwrap();
}

fn add_group(ed: &mut Editor, parent: ObjId, t: Affine) -> ObjId {
    let id = ed.doc.alloc_id();
    let mut n = Node::new(id, Kind::Group { children: vec![] });
    n.transform = t;
    ed.exec(Command::Add {
        parent: Some(parent),
        index: ed.doc.node(parent).unwrap().kind.children().len(),
        subtree: SubTree::single(n),
    })
    .unwrap();
    id
}

/// Every node with its parent, its children and its place on the page, in tree order.
fn snapshot(ed: &Editor) -> Vec<String> {
    fn walk(ed: &Editor, id: ObjId, out: &mut Vec<String>) {
        let n = ed.doc.node(id).unwrap();
        out.push(format!(
            "{id:?} parent={:?} kids={:?} t={:?}",
            n.parent,
            n.kind.children(),
            n.transform
        ));
        for c in n.kind.children() {
            walk(ed, *c, out);
        }
    }
    let mut out = Vec::new();
    for r in ed.doc.roots() {
        walk(ed, *r, &mut out);
    }
    out
}

fn world(ed: &Editor, id: ObjId) -> [f64; 6] {
    ed.doc.world_transform(id).unwrap().as_coeffs()
}

fn same_place(a: [f64; 6], b: [f64; 6]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

#[test]
fn grouping_wraps_the_objects_above_the_topmost_and_keeps_their_order() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 5); // A B C D E
    ed.seal();
    let before = snapshot(&ed);
    let places: Vec<_> = v.iter().map(|i| world(&ed, *i)).collect();
    let (g, _) = ed.group(&pick(&v, &[3, 1, 4])).unwrap(); // given in any order
    assert_eq!(kids(&ed, g), pick(&v, &[1, 3, 4]), "paint order kept");
    assert_eq!(
        kids(&ed, l),
        vec![v[0], v[2], g],
        "the group sits where the topmost one was"
    );
    for (i, id) in v.iter().enumerate() {
        assert!(same_place(world(&ed, *id), places[i]), "no shape moved");
    }
    ed.doc.check_invariants().unwrap();
    ed.undo().unwrap();
    assert_eq!(snapshot(&ed), before, "one undo restores everything");
    ed.redo().unwrap();
    assert_eq!(kids(&ed, g), pick(&v, &[1, 3, 4]));
}

#[test]
fn objects_from_different_parents_stay_where_they_are() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let g1 = add_group(
        &mut ed,
        l,
        Affine::translate((100.0, 50.0)) * Affine::rotate(0.4),
    );
    let g2 = add_group(&mut ed, l, Affine::scale_non_uniform(2.0, 0.5));
    let a = shapes(&mut ed, g1, 2);
    let b = shapes(&mut ed, g2, 2);
    let loose = shapes(&mut ed, l, 1);
    set_transform(
        &mut ed,
        a[0],
        Affine::translate((5.0, 7.0)) * Affine::scale(1.5),
    );
    let all = [a[0], a[1], b[0], b[1], loose[0]];
    let before: Vec<_> = all.iter().map(|i| world(&ed, *i)).collect();
    ed.seal();
    let snap = snapshot(&ed);
    let (g, _) = ed.group(&[a[0], b[1], loose[0]]).unwrap();
    for (i, id) in all.iter().enumerate() {
        assert!(same_place(world(&ed, *id), before[i]), "{id:?} moved");
    }
    assert_eq!(
        ed.doc.node(g).unwrap().parent,
        Some(l),
        "in the topmost object's parent"
    );
    ed.doc.check_invariants().unwrap();
    ed.undo().unwrap();
    assert_eq!(snapshot(&ed), snap);
}

#[test]
fn a_set_of_objects_gets_one_group_never_a_second_around_the_same_set() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 4);
    let (g, _) = ed.group(&pick(&v, &[0, 1])).unwrap();
    ed.seal();
    let snap = snapshot(&ed);
    // The same two objects again: they already are one group's whole contents.
    assert!(matches!(
        ed.group(&pick(&v, &[0, 1])),
        Err(DocError::NothingToDo)
    ));
    // The group on its own, or one object on its own: nothing to group.
    assert!(matches!(ed.group(&[g]), Err(DocError::NothingToDo)));
    assert!(matches!(ed.group(&[v[2]]), Err(DocError::NothingToDo)));
    assert!(matches!(ed.group(&[]), Err(DocError::NothingToDo)));
    // A selection that includes the group and its member counts as just the group.
    assert!(matches!(ed.group(&[g, v[0]]), Err(DocError::NothingToDo)));
    assert_eq!(snapshot(&ed), snap, "refusals change nothing");
    // A different set is fine, including one that contains the group, or part of its contents.
    let (outer, _) = ed.group(&[g, v[2]]).unwrap();
    assert_eq!(kids(&ed, outer), vec![g, v[2]]);
    // v[0] and v[1] are now the whole contents of `g`, so grouping them again is refused...
    assert!(matches!(
        ed.group(&pick(&v, &[0, 1])),
        Err(DocError::NothingToDo)
    ));
    // ...but v[0] with a loose object is a new set.
    let (g3, _) = ed.group(&[v[3], outer]).unwrap();
    assert_eq!(kids(&ed, g3), vec![outer, v[3]]);
    ed.doc.check_invariants().unwrap();
}

#[test]
fn ungrouping_puts_the_members_in_the_groups_place_with_its_transform_folded_in() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 5); // A B C D E
    let (made, _) = ed.group(&pick(&v, &[1, 3])).unwrap();
    set_transform(
        &mut ed,
        made,
        Affine::translate((7.0, 9.0)) * Affine::rotate(-0.2) * Affine::scale(1.5),
    );
    ed.seal();
    let snap = snapshot(&ed);
    let places: Vec<_> = v.iter().map(|i| world(&ed, *i)).collect();
    let (freed, _) = ed.ungroup(&[made]).unwrap();
    assert_eq!(
        freed,
        pick(&v, &[1, 3]),
        "the members are what to select next"
    );
    for (i, id) in v.iter().enumerate() {
        assert!(same_place(world(&ed, *id), places[i]), "{id:?} moved");
    }
    let order = kids(&ed, l);
    assert!(ed.doc.node(made).is_none(), "the group is gone");
    let pos = |id: ObjId| order.iter().position(|c| *c == id).unwrap();
    assert!(pos(v[1]) < pos(v[3]), "members keep their order");
    ed.doc.check_invariants().unwrap();
    ed.undo().unwrap();
    assert_eq!(
        snapshot(&ed),
        snap,
        "one undo brings the group back exactly"
    );
    ed.redo().unwrap();
    assert!(ed.doc.node(made).is_none());
}

#[test]
fn ungrouping_in_the_middle_keeps_the_stacking_around_it() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 6); // A B C D E F
    let (g, _) = ed.group(&pick(&v, &[2, 3])).unwrap();
    assert_eq!(kids(&ed, l), vec![v[0], v[1], g, v[4], v[5]]);
    ed.ungroup(&[g]).unwrap();
    assert_eq!(kids(&ed, l), pick(&v, &[0, 1, 2, 3, 4, 5]));
}

#[test]
fn several_groups_ungroup_together_whatever_their_places() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 8);
    let (g1, _) = ed.group(&pick(&v, &[0, 1])).unwrap();
    let (g2, _) = ed.group(&pick(&v, &[3, 4, 5])).unwrap();
    let (g3, _) = ed.group(&pick(&v, &[7, 6])).unwrap();
    assert_eq!(kids(&ed, l), vec![g1, v[2], g2, g3]);
    let places: Vec<_> = v.iter().map(|i| world(&ed, *i)).collect();
    // A loose shape stays selected and is carried along untouched.
    let (sel, _) = ed.ungroup(&[g1, g2, g3, v[2]]).unwrap();
    assert_eq!(kids(&ed, l), pick(&v, &[0, 1, 2, 3, 4, 5, 6, 7]));
    assert_eq!(sel, pick(&v, &[0, 1, 2, 3, 4, 5, 6, 7]));
    for (i, id) in v.iter().enumerate() {
        assert!(same_place(world(&ed, *id), places[i]));
    }
    ed.doc.check_invariants().unwrap();
}

#[test]
fn nested_groups_ungroup_one_level_at_a_time() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 4);
    let (inner, _) = ed.group(&pick(&v, &[0, 1])).unwrap();
    let (outer, _) = ed.group(&[inner, v[2]]).unwrap();
    // The outer group and its inner group are both "selected": only the outer comes apart.
    let (sel, _) = ed.ungroup(&[outer, inner]).unwrap();
    assert_eq!(sel, vec![inner, v[2]]);
    assert_eq!(kids(&ed, l), vec![inner, v[2], v[3]]);
    assert_eq!(kids(&ed, inner), pick(&v, &[0, 1]));
}

#[test]
fn nothing_to_ungroup_and_clipped_groups_are_left_alone() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let v = shapes(&mut ed, l, 4);
    assert!(matches!(ed.ungroup(&[v[0]]), Err(DocError::NothingToDo)));
    assert!(matches!(ed.ungroup(&[]), Err(DocError::NothingToDo)));
    let (g, _) = ed.group(&pick(&v, &[0, 1])).unwrap();
    let mut clip = BezPath::new();
    clip.move_to((0.0, 0.0));
    clip.line_to((50.0, 0.0));
    clip.line_to((50.0, 50.0));
    clip.close_path();
    ed.exec(Command::SetClip {
        id: g,
        clip: Some(clip),
    })
    .unwrap();
    ed.seal();
    let snap = snapshot(&ed);
    assert!(
        matches!(ed.ungroup(&[g]), Err(DocError::NothingToDo)),
        "ungrouping would change what shows"
    );
    assert_eq!(snapshot(&ed), snap);
    // Next to a plain group, the clipped one is skipped and the plain one comes apart.
    let (plain, _) = ed.group(&[v[2], v[3]]).unwrap();
    let (sel, _) = ed.ungroup(&[g, plain]).unwrap();
    assert!(ed.doc.node(g).is_some() && ed.doc.node(plain).is_none());
    assert_eq!(sel, vec![g, v[2], v[3]]);
}

/// Random trees, random selections: grouping and ungrouping never move anything on the page, and
/// undo restores the tree exactly.
#[test]
fn random_grouping_never_moves_a_shape_and_undoes_exactly() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut grouped = 0;
    for round in 0..200 {
        let mut ed = Editor::new();
        let l0 = layer(&ed);
        let l1 = ed.add_layer().unwrap();
        let mut containers = vec![l0, l1];
        let mut leaves = Vec::new();
        for _ in 0..(3 + next(5)) {
            let parent = containers[next(containers.len())];
            if next(3) == 0 {
                let t = Affine::translate((next(40) as f64, next(40) as f64))
                    * Affine::rotate(next(7) as f64 * 0.2)
                    * Affine::scale(1.0 + next(3) as f64 * 0.5);
                containers.push(add_group(&mut ed, parent, t));
            } else {
                leaves.extend(shapes(&mut ed, parent, 1));
            }
        }
        if leaves.len() < 2 {
            continue;
        }
        ed.seal();
        let snap = snapshot(&ed);
        let places: Vec<_> = leaves.iter().map(|i| world(&ed, *i)).collect();
        let picked: Vec<ObjId> = leaves.iter().copied().filter(|_| next(2) == 0).collect();
        match ed.group(&picked) {
            Ok((g, _)) => {
                grouped += 1;
                for (i, id) in leaves.iter().enumerate() {
                    assert!(
                        same_place(world(&ed, *id), places[i]),
                        "round {round}: grouping moved {id:?}"
                    );
                }
                ed.doc.check_invariants().unwrap();
                ed.ungroup(&[g]).unwrap();
                for (i, id) in leaves.iter().enumerate() {
                    assert!(
                        same_place(world(&ed, *id), places[i]),
                        "round {round}: ungrouping moved {id:?}"
                    );
                }
                ed.doc.check_invariants().unwrap();
                ed.undo().unwrap();
                ed.undo().unwrap();
                assert_eq!(snapshot(&ed), snap, "round {round}");
            }
            Err(DocError::NothingToDo) => assert_eq!(snapshot(&ed), snap, "round {round}"),
            Err(e) => panic!("round {round}: {e:?}"),
        }
    }
    assert!(
        grouped > 50,
        "the random runs should mostly produce groups, got {grouped}"
    );
}
