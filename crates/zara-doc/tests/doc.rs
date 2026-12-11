use kurbo::{Affine, BezPath, Point, Rect};
use zara_doc::*;

fn rect(doc: &mut Document, x: f64, y: f64, w: f64, h: f64, color: [u8; 4]) -> SubTree {
    let id = doc.alloc_id();
    SubTree::single(
        Node::new(id, Kind::Rect { w, h, radius: 0.0 })
            .with_transform(Affine::translate((x, y)))
            .with_style(Style::fill(color)),
    )
}

fn layer(ed: &Editor) -> ObjId {
    ed.doc.roots()[0]
}

fn add(ed: &mut Editor, parent: ObjId, st: SubTree) -> ObjId {
    let id = st.root();
    let index = ed.doc.node(parent).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(parent),
        index,
        subtree: st,
    })
    .unwrap();
    id
}

/// Document content without the id allocator: `next_id` only ever grows (ids are
/// never reused), so undo is exact for everything else.
fn content(doc: &Document) -> serde_json::Value {
    let mut v: serde_json::Value = serde_json::from_slice(&doc.snapshot()).unwrap();
    v.as_object_mut().unwrap().remove("next_id");
    v
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn f(&mut self) -> f64 {
        (self.next() >> 40) as f64 / (1u64 << 24) as f64
    }
}

#[test]
fn hit_test_picks_topmost_and_respects_visibility() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let bottom = rect(&mut ed.doc, 0.0, 0.0, 100.0, 100.0, [255, 0, 0, 255]);
    let top = rect(&mut ed.doc, 50.0, 50.0, 100.0, 100.0, [0, 255, 0, 255]);
    let (b, t) = (add(&mut ed, l, bottom), add(&mut ed, l, top));
    assert_eq!(ed.doc.hit_test(Point::new(75.0, 75.0), 0.0), Some(t));
    assert_eq!(ed.doc.hit_test(Point::new(10.0, 10.0), 0.0), Some(b));
    assert_eq!(ed.doc.hit_test(Point::new(300.0, 300.0), 0.0), None);

    ed.exec(Command::SetVisible {
        id: t,
        visible: false,
    })
    .unwrap();
    assert_eq!(ed.doc.hit_test(Point::new(75.0, 75.0), 0.0), Some(b));

    // Raising the bottom shape above the top one (which is hidden again anyway).
    ed.exec(Command::SetVisible {
        id: t,
        visible: true,
    })
    .unwrap();
    ed.exec(Command::Move {
        id: b,
        parent: Some(l),
        index: 1,
    })
    .unwrap();
    assert_eq!(ed.doc.hit_test(Point::new(75.0, 75.0), 0.0), Some(b));
}

#[test]
fn hit_test_uses_real_geometry_not_bounds() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let id = ed.doc.alloc_id();
    let circle = Node::new(id, Kind::Ellipse { rx: 50.0, ry: 50.0 })
        .with_transform(Affine::translate((100.0, 100.0)))
        .with_style(Style::fill([0, 0, 0, 255]));
    add(&mut ed, l, SubTree::single(circle));
    assert_eq!(ed.doc.hit_test(Point::new(100.0, 100.0), 0.0), Some(id));
    // Inside the bounding box corner, outside the circle.
    assert_eq!(ed.doc.hit_test(Point::new(60.0, 60.0), 0.0), None);
}

#[test]
fn stroke_only_shape_hits_on_the_line_not_inside() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let id = ed.doc.alloc_id();
    let mut path = BezPath::new();
    path.move_to((0.0, 0.0));
    path.line_to((100.0, 0.0));
    path.line_to((100.0, 100.0));
    path.line_to((0.0, 100.0));
    path.close_path();
    let n = Node::new(id, Kind::Path(path)).with_style(Style {
        fill: None,
        stroke: Some(Stroke::solid([0, 0, 0, 255], 6.0)),
        ..Default::default()
    });
    add(&mut ed, l, SubTree::single(n));
    assert_eq!(ed.doc.hit_test(Point::new(50.0, 2.0), 0.0), Some(id)); // on the edge
    assert_eq!(ed.doc.hit_test(Point::new(50.0, 50.0), 0.0), None); // hollow inside
    assert_eq!(ed.doc.hit_test(Point::new(50.0, 8.0), 0.0), None); // outside stroke
    assert_eq!(ed.doc.hit_test(Point::new(50.0, 8.0), 6.0), Some(id)); // within tolerance
}

#[test]
fn group_transform_applies_to_children_and_selection_climbs_to_group() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let gid = ed.doc.alloc_id();
    let group = Node::new(gid, Kind::Group { children: vec![] })
        .with_transform(Affine::translate((200.0, 0.0)) * Affine::scale(2.0));
    add(&mut ed, l, SubTree::single(group));
    let child = rect(&mut ed.doc, 10.0, 10.0, 10.0, 10.0, [1, 2, 3, 255]);
    let cid = add(&mut ed, gid, child);
    // Child local (10..20) -> scaled x2 -> +200 => x 220..240, y 20..40.
    assert_eq!(
        ed.doc.bounds_of(cid),
        Some(Rect::new(220.0, 20.0, 240.0, 40.0))
    );
    let hit = ed.doc.hit_test(Point::new(230.0, 30.0), 0.0).unwrap();
    assert_eq!(hit, cid);
    assert_eq!(ed.doc.selectable_ancestor(hit), gid);

    // Moving the group moves the child's bounds and index entry.
    ed.exec(Command::SetTransform {
        id: gid,
        transform: Affine::scale(2.0),
    })
    .unwrap();
    assert_eq!(
        ed.doc.bounds_of(cid),
        Some(Rect::new(20.0, 20.0, 40.0, 40.0))
    );
    assert_eq!(ed.doc.hit_test(Point::new(230.0, 30.0), 0.0), None);
    assert_eq!(ed.doc.hit_test(Point::new(30.0, 30.0), 0.0), Some(cid));
    ed.doc.check_invariants().unwrap();
}

#[test]
fn dirty_rect_covers_old_and_new_position() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let st = rect(&mut ed.doc, 0.0, 0.0, 10.0, 10.0, [0, 0, 0, 255]);
    let id = add(&mut ed, l, st);
    let dirty = ed
        .exec(Command::SetTransform {
            id,
            transform: Affine::translate((100.0, 50.0)),
        })
        .unwrap()
        .unwrap();
    assert_eq!(dirty, Rect::new(0.0, 0.0, 110.0, 60.0));
}

#[test]
fn remove_then_undo_restores_ids_order_and_children() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let gid = ed.doc.alloc_id();
    add(
        &mut ed,
        l,
        SubTree::single(Node::new(gid, Kind::Group { children: vec![] })),
    );
    let a = rect(&mut ed.doc, 0.0, 0.0, 5.0, 5.0, [1, 1, 1, 255]);
    let b = rect(&mut ed.doc, 9.0, 9.0, 5.0, 5.0, [2, 2, 2, 255]);
    add(&mut ed, gid, a);
    add(&mut ed, gid, b);
    let c = rect(&mut ed.doc, 20.0, 20.0, 5.0, 5.0, [3, 3, 3, 255]);
    add(&mut ed, l, c);
    let before = ed.doc.snapshot();

    ed.exec(Command::Remove { id: gid }).unwrap();
    assert!(ed.doc.node(gid).is_none());
    assert_eq!(ed.doc.len(), 2); // layer + c
    ed.undo().unwrap();
    assert_eq!(ed.doc.snapshot(), before);
    ed.doc.check_invariants().unwrap();
}

#[test]
fn move_rejects_cycles_and_bad_parents_without_changing_anything() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let g1 = ed.doc.alloc_id();
    let g2 = ed.doc.alloc_id();
    add(
        &mut ed,
        l,
        SubTree::single(Node::new(g1, Kind::Group { children: vec![] })),
    );
    add(
        &mut ed,
        g1,
        SubTree::single(Node::new(g2, Kind::Group { children: vec![] })),
    );
    let leaf = rect(&mut ed.doc, 0.0, 0.0, 1.0, 1.0, [0, 0, 0, 255]);
    let leaf = add(&mut ed, g2, leaf);
    let before = ed.doc.snapshot();

    let into_own_child = Command::Move {
        id: g1,
        parent: Some(g2),
        index: 0,
    };
    assert_eq!(ed.exec(into_own_child), Err(DocError::Cycle(g1)));
    // A shape is not a container.
    assert_eq!(
        ed.exec(Command::Move {
            id: g2,
            parent: Some(leaf),
            index: 0
        }),
        Err(DocError::NotAContainer(leaf))
    );
    // A layer must stay top-level.
    assert_eq!(
        ed.exec(Command::Move {
            id: l,
            parent: Some(g1),
            index: 0
        }),
        Err(DocError::BadParent(l))
    );
    assert_eq!(
        ed.exec(Command::Move {
            id: leaf,
            parent: Some(g1),
            index: 99
        }),
        Err(DocError::BadIndex)
    );
    assert_eq!(ed.doc.snapshot(), before);
    ed.doc.check_invariants().unwrap();
}

#[test]
fn failed_batch_rolls_back_completely() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let st = rect(&mut ed.doc, 0.0, 0.0, 10.0, 10.0, [0, 0, 0, 255]);
    let id = add(&mut ed, l, st);
    let before = ed.doc.snapshot();
    let depth = ed.undo_depth();
    let batch = Command::Batch(vec![
        Command::SetTransform {
            id,
            transform: Affine::translate((5.0, 5.0)),
        },
        Command::SetVisible { id, visible: false },
        Command::Remove { id: ObjId(9999) }, // fails
    ]);
    assert_eq!(ed.exec(batch), Err(DocError::NoSuchNode(ObjId(9999))));
    assert_eq!(ed.doc.snapshot(), before);
    assert_eq!(ed.undo_depth(), depth);
    ed.doc.check_invariants().unwrap();
}

/// Random edits; every step is undone back to the start state and redone to the end.
#[test]
fn thousand_undo_steps_round_trip_exactly() {
    let mut ed = Editor::new();
    let mut rng = Rng(0xC0FFEE);
    let initial = content(&ed.doc);
    let mut containers = vec![layer(&ed)];
    let mut shapes: Vec<ObjId> = vec![];
    let mut steps = 0;
    while steps < 1000 {
        let kind = rng.below(10);
        let cmd = match kind {
            0..=3 => {
                // Add a shape or a group somewhere.
                let id = ed.doc.alloc_id();
                let parent = containers[rng.below(containers.len())];
                let index = ed.doc.node(parent).unwrap().kind.children().len();
                let node = match rng.below(4) {
                    0 => Node::new(id, Kind::Group { children: vec![] }),
                    1 => Node::new(
                        id,
                        Kind::Ellipse {
                            rx: 1.0 + rng.f() * 30.0,
                            ry: 1.0 + rng.f() * 30.0,
                        },
                    ),
                    2 => Node::new(
                        id,
                        Kind::Rect {
                            w: 1.0 + rng.f() * 50.0,
                            h: 1.0 + rng.f() * 50.0,
                            radius: rng.f() * 3.0,
                        },
                    ),
                    _ => {
                        let mut p = BezPath::new();
                        p.move_to((0.0, 0.0));
                        p.curve_to((rng.f() * 50.0, 0.0), (50.0, rng.f() * 50.0), (50.0, 50.0));
                        p.close_path();
                        Node::new(id, Kind::Path(p))
                    }
                }
                .with_transform(Affine::translate((rng.f() * 1000.0, rng.f() * 1000.0)))
                .with_style(Style::fill([rng.next() as u8, 9, 9, 255]));
                Some(Command::Add {
                    parent: Some(parent),
                    index,
                    subtree: SubTree::single(node),
                })
            }
            4 if !shapes.is_empty() => {
                let id = shapes[rng.below(shapes.len())];
                Some(Command::SetTransform {
                    id,
                    transform: Affine::translate((rng.f() * 1000.0, rng.f() * 1000.0))
                        * Affine::rotate(rng.f()),
                })
            }
            5 if !shapes.is_empty() => {
                let id = shapes[rng.below(shapes.len())];
                Some(Command::SetStyle {
                    id,
                    style: Box::new(Style {
                        fill: Some(Paint::Solid([rng.next() as u8, 1, 2, 255])),
                        stroke: Some(Stroke::solid([0, 0, 0, 255], rng.f() * 8.0)),
                        ..Default::default()
                    }),
                })
            }
            6 if !shapes.is_empty() => {
                let id = shapes[rng.below(shapes.len())];
                Some(Command::SetVisible {
                    id,
                    visible: rng.below(2) == 0,
                })
            }
            7 if shapes.len() > 3 => {
                let id = shapes.swap_remove(rng.below(shapes.len()));
                Some(Command::Remove { id })
            }
            8 if !shapes.is_empty() => {
                let id = shapes[rng.below(shapes.len())];
                let parent = containers[rng.below(containers.len())];
                Some(Command::Move {
                    id,
                    parent: Some(parent),
                    index: 0,
                })
            }
            _ => None,
        };
        let Some(cmd) = cmd else { continue };
        let added = if let Command::Add { subtree, .. } = &cmd {
            Some(subtree.nodes[0].clone())
        } else {
            None
        };
        // Some moves are invalid (cycles etc.); those leave the document untouched.
        if ed.exec(cmd).is_ok() {
            steps += 1;
            if let Some(n) = added {
                if n.kind.is_container() {
                    containers.push(n.id)
                } else {
                    shapes.push(n.id)
                }
            }
            if steps % 100 == 0 {
                ed.doc.check_invariants().unwrap();
            }
        }
        // Removed shapes may have been re-picked by later commands; keep only live ones.
        shapes.retain(|s| ed.doc.node(*s).is_some());
        containers.retain(|c| ed.doc.node(*c).is_some());
    }
    let final_state = content(&ed.doc);
    ed.doc.check_invariants().unwrap();

    let mut undone = 0;
    while ed.can_undo() {
        ed.undo().unwrap();
        undone += 1;
    }
    assert_eq!(undone, 1000);
    assert_eq!(content(&ed.doc), initial);
    ed.doc.check_invariants().unwrap();

    while ed.can_redo() {
        ed.redo().unwrap();
    }
    assert_eq!(content(&ed.doc), final_state);
    ed.doc.check_invariants().unwrap();
}

#[test]
fn new_edit_clears_redo() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let st = rect(&mut ed.doc, 0.0, 0.0, 1.0, 1.0, [0, 0, 0, 255]);
    let id = add(&mut ed, l, st);
    ed.undo().unwrap();
    assert!(ed.can_redo());
    ed.exec(Command::Add {
        parent: Some(l),
        index: 0,
        subtree: SubTree::single(Node::new(
            id,
            Kind::Rect {
                w: 1.0,
                h: 1.0,
                radius: 0.0,
            },
        )),
    })
    .unwrap();
    assert!(!ed.can_redo());
}

fn sample_doc() -> Editor {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let gid = ed.doc.alloc_id();
    add(
        &mut ed,
        l,
        SubTree::single(
            Node::new(gid, Kind::Group { children: vec![] }).with_transform(Affine::rotate(0.3)),
        ),
    );
    let id = ed.doc.alloc_id();
    let n = Node::new(id, Kind::Ellipse { rx: 20.0, ry: 10.0 }).with_style(Style {
        fill: Some(Paint::Linear {
            transform: Affine::IDENTITY,
            p0: Point::new(0.0, 0.0),
            p1: Point::new(10.0, 10.0),
            stops: vec![
                GradientStop {
                    offset: 0.0,
                    color: [255, 0, 0, 255],
                },
                GradientStop {
                    offset: 1.0,
                    color: [0, 0, 255, 128],
                },
            ],
        }),
        stroke: Some(Stroke {
            dash: Some(Dash {
                pattern: vec![4.0, 2.0],
                offset: 1.0,
            }),
            join: Join::Round,
            cap: Cap::Round,
            ..Stroke::solid([0, 0, 0, 255], 2.5)
        }),
        ..Default::default()
    });
    add(&mut ed, gid, SubTree::single(n));
    ed
}

#[test]
fn save_load_round_trips_and_rebuilds_the_index() {
    let ed = sample_doc();
    let bytes = ed.doc.snapshot();
    let loaded = Document::load(&bytes[..]).unwrap();
    assert_eq!(loaded.snapshot(), bytes);
    loaded.check_invariants().unwrap();
    // The loaded document is fully usable: hit testing works and ids don't collide.
    let mut loaded = loaded;
    assert!(loaded.alloc_id().0 > ed.doc.len() as u64);
    assert!(loaded.hit_test(Point::new(0.0, 0.0), 0.0).is_some());
}

#[test]
fn load_rejects_foreign_newer_and_corrupt_files() {
    assert!(matches!(
        Document::load(&b"not json"[..]),
        Err(FileError::NotZara)
    ));
    assert!(matches!(
        Document::load(&br#"{"format":"other","version":0}"#[..]),
        Err(FileError::NotZara)
    ));
    let newer = format!(
        r#"{{"format":"zara","version":{},"anything":1}}"#,
        FORMAT_VERSION + 1
    );
    assert!(matches!(
        Document::load(newer.as_bytes()),
        Err(FileError::Unsupported { found, .. }) if found == FORMAT_VERSION + 1
    ));
    // A child pointing at a node that doesn't exist.
    let ed = sample_doc();
    let text = String::from_utf8(ed.doc.snapshot())
        .unwrap()
        .replace("\"children\":[3]", "\"children\":[77]");
    assert!(matches!(
        Document::load(text.as_bytes()),
        Err(FileError::Corrupt(_))
    ));
}

#[test]
fn build_scene_follows_paint_order_and_skips_hidden() {
    let mut ed = Editor::new();
    let l = layer(&ed);
    let a = rect(&mut ed.doc, 0.0, 0.0, 10.0, 10.0, [1, 0, 0, 255]);
    let b = rect(&mut ed.doc, 5.0, 5.0, 10.0, 10.0, [2, 0, 0, 255]);
    let c = rect(&mut ed.doc, 9.0, 9.0, 10.0, 10.0, [3, 0, 0, 255]);
    let (a, _b, c) = (add(&mut ed, l, a), add(&mut ed, l, b), add(&mut ed, l, c));
    ed.exec(Command::SetVisible {
        id: c,
        visible: false,
    })
    .unwrap();
    let scene = build_scene(&ed.doc);
    let colors: Vec<u8> = scene
        .objects
        .iter()
        .map(|o| o.primary_color().unwrap()[0])
        .collect();
    assert_eq!(colors, vec![1, 2]);
    assert_eq!(scene.objects[0].id, a.0);
    assert_eq!(scene.objects[1].bounds.x0, 5.0);
}

#[test]
fn document_styles_render_to_pixels() {
    use zara_render::{Generation, Renderer, TileBuf, TileKey, TileRequest, VelloCpuRenderer};
    let mut ed = Editor::new();
    let l = layer(&ed);
    let id = ed.doc.alloc_id();
    // 100x100 square, rotated 0 but moved to (60, 60), red->blue left to right, thick black stroke.
    let node = Node::new(
        id,
        Kind::Rect {
            w: 100.0,
            h: 100.0,
            radius: 0.0,
        },
    )
    .with_transform(Affine::translate((60.0, 60.0)))
    .with_style(Style {
        fill: Some(Paint::Linear {
            transform: Affine::IDENTITY,
            p0: Point::new(0.0, 0.0),
            p1: Point::new(100.0, 0.0),
            stops: vec![
                GradientStop {
                    offset: 0.0,
                    color: [255, 0, 0, 255],
                },
                GradientStop {
                    offset: 1.0,
                    color: [0, 0, 255, 255],
                },
            ],
        }),
        stroke: Some(Stroke::solid([0, 0, 0, 255], 12.0)),
        ..Default::default()
    });
    add(&mut ed, l, SubTree::single(node));

    // The bounds the renderer culls with include the stroke.
    assert_eq!(
        ed.doc.bounds_of(id),
        Some(Rect::new(54.0, 54.0, 166.0, 166.0))
    );

    let scene = build_scene(&ed.doc);
    assert_eq!(scene.objects.len(), 1);
    let mut buf = TileBuf::new();
    let g = Generation::new();
    let req = TileRequest::new(
        TileKey {
            zoom_level: 0,
            x: 0,
            y: 0,
        },
        1.0,
    );
    VelloCpuRenderer::new()
        .render_tile(&scene, &req, &g.token(), &mut buf)
        .unwrap();
    let px =
        |x: usize, y: usize| -> [u8; 4] { buf.rgba[(y * 256 + x) * 4..][..4].try_into().unwrap() };
    assert_eq!(px(60, 110), [0, 0, 0, 255], "stroke on the left edge");
    let left = px(70, 110);
    let right = px(150, 110);
    assert!(left[0] > 200 && left[2] < 60, "left is red-ish {left:?}");
    assert!(
        right[2] > 200 && right[0] < 60,
        "right is blue-ish {right:?}"
    );
    assert_eq!(px(30, 110), [255, 255, 255, 255], "outside");
}

fn add_square(ed: &mut Editor, layer: ObjId, x: f64) -> ObjId {
    let id = ed.doc.alloc_id();
    let node = Node::new(
        id,
        Kind::Rect {
            w: 10.0,
            h: 10.0,
            radius: 0.0,
        },
    )
    .with_transform(Affine::translate((x, 0.0)));
    let index = ed.doc.node(layer).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(layer),
        index,
        subtree: SubTree::single(node),
    })
    .unwrap();
    id
}

#[test]
fn state_id_tells_whether_content_returned_to_a_saved_point() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let saved = ed.state_id();
    let a = add_square(&mut ed, layer, 0.0);
    assert_ne!(ed.state_id(), saved, "an edit changes the state");
    let after_edit = ed.state_id();
    ed.undo().unwrap();
    assert_eq!(ed.state_id(), saved, "undo back to the saved point");
    ed.redo().unwrap();
    assert_eq!(
        ed.state_id(),
        after_edit,
        "redo returns to the edited state"
    );
    // Undo, then a different edit: same depth, but not the same document.
    ed.undo().unwrap();
    let _b = add_square(&mut ed, layer, 50.0);
    assert_eq!(ed.undo_depth(), 1);
    assert_ne!(
        ed.state_id(),
        after_edit,
        "a new branch is a different state"
    );
    assert!(
        ed.doc.node(a).is_none(),
        "the first rectangle is gone on this branch"
    );
}

#[test]
fn editor_from_a_loaded_document_starts_with_empty_history() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    add_square(&mut ed, layer, 0.0);
    let mut bytes = Vec::new();
    ed.doc.save(&mut bytes).unwrap();
    let loaded = Editor::from_document(Document::load(&bytes[..]).unwrap());
    assert!(!loaded.can_undo() && !loaded.can_redo());
    assert_eq!(loaded.doc.snapshot(), ed.doc.snapshot());
}

#[test]
fn gradients_saved_before_they_had_a_transform_still_load() {
    let paint = Paint::Linear {
        p0: Point::new(1.0, 2.0),
        p1: Point::new(3.0, 4.0),
        transform: Affine::scale_non_uniform(2.0, 3.0),
        stops: vec![GradientStop {
            offset: 0.0,
            color: [1, 2, 3, 255],
        }],
    };
    let mut json = serde_json::to_value(&paint).unwrap();
    assert!(json["Linear"].get("transform").is_some(), "{json}");
    assert_eq!(
        serde_json::from_value::<Paint>(json.clone()).unwrap(),
        paint
    );
    json["Linear"].as_object_mut().unwrap().remove("transform");
    let old: Paint = serde_json::from_value(json).unwrap();
    let Paint::Linear { transform, p1, .. } = old else {
        panic!("still a linear gradient")
    };
    assert_eq!(transform, Affine::IDENTITY);
    assert_eq!(p1, Point::new(3.0, 4.0));
}
