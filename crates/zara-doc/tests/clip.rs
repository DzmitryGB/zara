use kurbo::{Affine, Rect, Vec2};
use zara_doc::*;

fn add(ed: &mut Editor, parent: ObjId, node: Node) -> ObjId {
    let id = node.id;
    let index = ed.doc.node(parent).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(parent),
        index,
        subtree: SubTree::single(node),
    })
    .unwrap();
    id
}

fn square(ed: &mut Editor, parent: ObjId, x: f64, y: f64, size: f64, color: u8) -> ObjId {
    let id = ed.doc.alloc_id();
    let n = Node::new(
        id,
        Kind::Rect {
            w: size,
            h: size,
            radius: 0.0,
        },
    )
    .with_transform(Affine::translate((x, y)))
    .with_style(Style::fill([color, 0, 0, 255]));
    add(ed, parent, n)
}

fn group(ed: &mut Editor, parent: ObjId, t: Affine) -> ObjId {
    let id = ed.doc.alloc_id();
    add(
        ed,
        parent,
        Node::new(id, Kind::Group { children: vec![] }).with_transform(t),
    )
}

fn layer(ed: &mut Editor) -> ObjId {
    let id = ed.doc.alloc_id();
    ed.exec(Command::Add {
        parent: None,
        index: ed.doc.roots().len(),
        subtree: SubTree::single(Node::new(id, Kind::Layer { children: vec![] })),
    })
    .unwrap();
    id
}

/// Colours of a layer's rectangles in paint order, with their world bounds.
fn look(ed: &Editor, parent: ObjId) -> Vec<(u8, Rect)> {
    let mut out = Vec::new();
    let mut stack = vec![parent];
    let mut order = Vec::new();
    while let Some(id) = stack.pop() {
        order.push(id);
        stack.extend(
            ed.doc
                .node(id)
                .unwrap()
                .kind
                .children()
                .iter()
                .rev()
                .copied(),
        );
    }
    for id in order {
        if let (Some(b), Some(Paint::Solid(c))) = (
            ed.doc.bounds_of(id),
            ed.doc.node(id).unwrap().style.fill.clone(),
        ) {
            out.push((c[0], b));
        }
    }
    out
}

fn base() -> (Editor, ObjId) {
    let ed = Editor::new();
    let l = ed.doc.roots()[0];
    (ed, l)
}

#[test]
fn copy_and_paste_make_fresh_objects_at_the_same_place() {
    let (mut ed, l) = base();
    let a = square(&mut ed, l, 10.0, 20.0, 30.0, 1);
    let before = ed.doc.len();
    let clip = Clip::copy(&ed.doc, &[a]).unwrap();
    assert_eq!((clip.len(), clip.node_count()), (1, 1));
    let (new, dirty) = ed.paste_clip(&clip, l, Vec2::ZERO).unwrap();
    assert_eq!(new.len(), 1);
    assert_ne!(new[0], a, "a pasted object has its own id");
    assert_eq!(ed.doc.len(), before + 1);
    assert_eq!(ed.doc.bounds_of(new[0]), ed.doc.bounds_of(a));
    assert!(dirty.is_some());
    // On top of everything.
    assert_eq!(
        ed.doc.node(l).unwrap().kind.children().last(),
        Some(&new[0])
    );
    ed.doc.check_invariants().unwrap();
}

#[test]
fn paste_offsets_and_is_one_undo_step() {
    let (mut ed, l) = base();
    let a = square(&mut ed, l, 0.0, 0.0, 10.0, 1);
    let b = square(&mut ed, l, 50.0, 0.0, 10.0, 2);
    let clip = Clip::copy(&ed.doc, &[a, b]).unwrap();
    let n = ed.doc.len();
    ed.seal();
    let (new, _) = ed.paste_clip(&clip, l, Vec2::new(7.0, 9.0)).unwrap();
    assert_eq!(new.len(), 2);
    assert_eq!(
        ed.doc.bounds_of(new[0]).unwrap(),
        Rect::new(7.0, 9.0, 17.0, 19.0)
    );
    assert_eq!(
        ed.doc.bounds_of(new[1]).unwrap(),
        Rect::new(57.0, 9.0, 67.0, 19.0)
    );
    ed.undo().unwrap();
    assert_eq!(
        ed.doc.len(),
        n,
        "one undo removes everything that was pasted"
    );
    ed.redo().unwrap();
    assert_eq!(ed.doc.len(), n + 2);
    ed.doc.check_invariants().unwrap();
}

#[test]
fn paint_order_follows_the_document_not_the_selection_order() {
    let (mut ed, l) = base();
    let a = square(&mut ed, l, 0.0, 0.0, 10.0, 1);
    let b = square(&mut ed, l, 20.0, 0.0, 10.0, 2);
    let c = square(&mut ed, l, 40.0, 0.0, 10.0, 3);
    let clip = Clip::copy(&ed.doc, &[c, a, b]).unwrap();
    let l2 = layer(&mut ed);
    ed.paste_clip(&clip, l2, Vec2::ZERO).unwrap();
    let colours: Vec<u8> = look(&ed, l2).iter().map(|(c, _)| *c).collect();
    assert_eq!(colours, vec![1, 2, 3]);
}

#[test]
fn groups_come_with_their_contents_and_nothing_is_copied_twice() {
    let (mut ed, l) = base();
    let g = group(&mut ed, l, Affine::translate((100.0, 0.0)));
    let inner = square(&mut ed, g, 5.0, 5.0, 10.0, 7);
    // Selecting a group and something inside it copies the group once.
    let clip = Clip::copy(&ed.doc, &[inner, g, g]).unwrap();
    assert_eq!((clip.len(), clip.node_count()), (1, 2));
    let (new, _) = ed.paste_clip(&clip, l, Vec2::new(0.0, 50.0)).unwrap();
    let kids = ed.doc.node(new[0]).unwrap().kind.children().to_vec();
    assert_eq!(kids.len(), 1);
    assert_ne!(kids[0], inner);
    assert_eq!(ed.doc.node(kids[0]).unwrap().parent, Some(new[0]));
    assert_eq!(
        ed.doc.bounds_of(kids[0]).unwrap(),
        Rect::new(105.0, 55.0, 115.0, 65.0)
    );
    ed.doc.check_invariants().unwrap();
}

#[test]
fn the_world_position_survives_a_different_parent() {
    let (mut ed, l) = base();
    let g = group(
        &mut ed,
        l,
        Affine::translate((100.0, 50.0)) * Affine::scale(2.0),
    );
    let s = square(&mut ed, g, 1.0, 2.0, 5.0, 4);
    let world = ed.doc.bounds_of(s).unwrap();
    let clip = Clip::copy(&ed.doc, &[s]).unwrap();
    // Into a differently transformed group on another layer.
    let l2 = layer(&mut ed);
    let g2 = group(
        &mut ed,
        l2,
        Affine::rotate(0.5) * Affine::translate((-30.0, 10.0)),
    );
    let (new, _) = ed.paste_clip(&clip, g2, Vec2::ZERO).unwrap();
    let b = ed.doc.bounds_of(new[0]).unwrap();
    // A rotated copy has a different box; check the centre instead, which must be unchanged.
    let (c0, c1) = (world.center(), b.center());
    assert!(
        (c0.x - c1.x).abs() < 1e-6 && (c0.y - c1.y).abs() < 1e-6,
        "{c0:?} vs {c1:?}"
    );
    // And back into a plain layer it is exact.
    let (flat, _) = ed.paste_clip(&clip, l2, Vec2::ZERO).unwrap();
    assert_eq!(ed.doc.bounds_of(flat[0]).unwrap(), world);
}

#[test]
fn a_clip_survives_text_and_can_go_into_another_document() {
    let (mut a, la) = base();
    let g = group(&mut a, la, Affine::translate((3.0, 4.0)));
    square(&mut a, g, 0.0, 0.0, 10.0, 5);
    let s = square(&mut a, la, 40.0, 40.0, 8.0, 6);
    let clip = Clip::copy(&a.doc, &[g, s]).unwrap();
    let text = clip.to_json();
    let back = Clip::from_json(&text).unwrap();
    assert_eq!(back, clip);
    // A second document whose ids would collide.
    let (mut b, lb) = base();
    let existing = square(&mut b, lb, 0.0, 0.0, 1.0, 9);
    let (new, _) = b.paste_clip(&back, lb, Vec2::ZERO).unwrap();
    assert_eq!(new.len(), 2);
    assert!(new.iter().all(|n| *n != existing));
    b.doc.check_invariants().unwrap();
    assert_eq!(look(&a, la).len() + 1, look(&b, lb).len());
}

#[test]
fn nothing_to_copy_and_bad_targets_change_nothing() {
    let (mut ed, l) = base();
    assert!(Clip::copy(&ed.doc, &[]).is_none());
    assert!(Clip::copy(&ed.doc, &[l]).is_none(), "layers are not copied");
    assert!(Clip::copy(&ed.doc, &[ObjId(999)]).is_none());
    let s = square(&mut ed, l, 0.0, 0.0, 5.0, 1);
    let clip = Clip::copy(&ed.doc, &[s]).unwrap();
    let n = ed.doc.len();
    let state = ed.state_id();
    assert!(
        ed.paste_clip(&clip, s, Vec2::ZERO).is_err(),
        "not a container"
    );
    assert!(ed.paste_clip(&clip, ObjId(999), Vec2::ZERO).is_err());
    assert_eq!(ed.doc.len(), n);
    assert_eq!(ed.state_id(), state, "a refused paste leaves no undo entry");
}

#[test]
fn foreign_and_damaged_text_is_refused_not_trusted() {
    let (mut ed, l) = base();
    let s = square(&mut ed, l, 0.0, 0.0, 5.0, 1);
    let good = Clip::copy(&ed.doc, &[s]).unwrap().to_json();
    for text in [
        "",
        "hello",
        "<svg/>",
        "{}",
        "[]",
        "null",
        r#"{"format":"other","version":1}"#,
    ] {
        assert!(
            matches!(Clip::from_json(text), Err(ClipError::NotAClip)),
            "{text:?}"
        );
    }
    let newer = good.replace(r#""version":1"#, r#""version":99"#);
    assert!(matches!(
        Clip::from_json(&newer),
        Err(ClipError::TooNew(99))
    ));
    for (what, text) in [
        (
            "empty",
            r#"{"format":"zara-clip","version":1,"objects":[]}"#.to_string(),
        ),
        (
            "no nodes",
            r#"{"format":"zara-clip","version":1,"objects":[[]]}"#.to_string(),
        ),
        ("truncated", good[..good.len() / 2].to_string()),
        ("a layer", good.replace(r#""Rect""#, r#""Layer""#)),
    ] {
        let e = Clip::from_json(&text);
        assert!(
            matches!(e, Err(ClipError::Corrupt(_)) | Err(ClipError::NotAClip)),
            "{what}: {e:?}"
        );
    }
    // A group naming a child that is not in the clip.
    let (mut ed2, l2) = base();
    let g = group(&mut ed2, l2, Affine::IDENTITY);
    square(&mut ed2, g, 0.0, 0.0, 5.0, 1);
    let mut clip = Clip::copy(&ed2.doc, &[g]).unwrap();
    let json = clip.to_json();
    let kid = ed2.doc.node(g).unwrap().kind.children()[0];
    let broken = json.replace(
        &format!("\"children\":[{}]", kid.0),
        "\"children\":[424242]",
    );
    assert_ne!(broken, json, "the test edit applied");
    assert!(matches!(
        Clip::from_json(&broken),
        Err(ClipError::Corrupt(_))
    ));
    clip = Clip::from_json(&json).unwrap();
    assert_eq!(clip.node_count(), 2);
}
