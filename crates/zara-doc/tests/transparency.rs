use kurbo::{BezPath, Vec2};
use zara_doc::boolean::BoolOp;
use zara_doc::nodes::NodeRef;
use zara_doc::*;

fn add(ed: &mut Editor, kind: Kind, t: Transparency) -> ObjId {
    let layer = ed.doc.roots()[0];
    let id = ed.doc.alloc_id();
    let style = Style {
        transparency: t,
        ..Style::fill([200, 30, 30, 255])
    };
    let n = Node::new(id, kind).with_style(style);
    let index = ed.doc.node(layer).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(layer),
        index,
        subtree: SubTree::single(n),
    })
    .unwrap();
    id
}

fn rect(w: f64) -> Kind {
    Kind::Rect {
        w,
        h: w,
        radius: 0.0,
    }
}

fn tr(ed: &Editor, id: ObjId) -> Transparency {
    ed.doc.node(id).unwrap().style.transparency
}

const ALL: [Transparency; 4] = [
    Transparency::None,
    Transparency::Flat { value: 0.25 },
    Transparency::Linear {
        start: 0.1,
        end: 0.9,
        angle: 45.0,
    },
    Transparency::Radial {
        start: 0.0,
        end: 1.0,
    },
];

#[test]
fn a_style_without_transparency_writes_nothing_and_old_files_still_load() {
    let plain = serde_json::to_string(&Style::fill([1, 2, 3, 255])).unwrap();
    assert!(!plain.contains("transparency"), "{plain}");
    // A style as older versions wrote it.
    let old: Style = serde_json::from_str(&plain).unwrap();
    assert_eq!(old.transparency, Transparency::None);
    let old: Style = serde_json::from_str(r#"{"fill":null,"stroke":null}"#).unwrap();
    assert_eq!(old, Style::default());
    for t in ALL {
        let s = Style {
            transparency: t,
            ..Style::fill([1, 2, 3, 255])
        };
        let back: Style = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s, "{t:?}");
    }
}

#[test]
fn values_are_forced_into_range_and_junk_counts_as_solid() {
    let s = Transparency::Linear {
        start: -2.0,
        end: 7.0,
        angle: f64::NAN,
    }
    .sanitized();
    assert_eq!(
        s,
        Transparency::Linear {
            start: 0.0,
            end: 1.0,
            angle: 0.0
        }
    );
    let s = Transparency::Flat { value: f64::NAN }.sanitized();
    assert_eq!(s, Transparency::Flat { value: 0.0 });
    assert_eq!(
        Transparency::Radial {
            start: 0.3,
            end: 0.6
        }
        .sanitized(),
        Transparency::Radial {
            start: 0.3,
            end: 0.6
        }
    );
}

#[test]
fn swapping_exchanges_start_and_end_and_leaves_the_rest_alone() {
    assert_eq!(
        Transparency::Linear {
            start: 0.1,
            end: 0.8,
            angle: 30.0
        }
        .swapped(),
        Transparency::Linear {
            start: 0.8,
            end: 0.1,
            angle: 30.0
        }
    );
    assert_eq!(
        Transparency::Radial {
            start: 0.0,
            end: 1.0
        }
        .swapped(),
        Transparency::Radial {
            start: 1.0,
            end: 0.0
        }
    );
    assert_eq!(
        Transparency::Flat { value: 0.4 }.swapped(),
        Transparency::Flat { value: 0.4 }
    );
    assert_eq!(Transparency::None.swapped(), Transparency::None);
    for t in ALL {
        assert_eq!(t.swapped().swapped(), t);
    }
}

#[test]
fn solid_means_it_would_look_the_same_as_none() {
    assert!(Transparency::None.is_solid());
    assert!(Transparency::Flat { value: 0.0 }.is_solid());
    assert!(!Transparency::Flat { value: 0.01 }.is_solid());
    assert!(Transparency::Linear {
        start: 0.0,
        end: 0.0,
        angle: 10.0
    }
    .is_solid());
    assert!(!Transparency::Linear {
        start: 0.0,
        end: 0.2,
        angle: 10.0
    }
    .is_solid());
    assert!(!Transparency::Radial {
        start: 0.5,
        end: 0.0
    }
    .is_solid());
}

#[test]
fn setting_it_on_a_selection_is_one_undo_step_even_as_a_slider_moves() {
    let mut ed = Editor::new();
    let a = add(&mut ed, rect(10.0), Transparency::None);
    let b = add(&mut ed, rect(20.0), Transparency::Flat { value: 0.5 });
    ed.seal();
    let key = 0x7472_616e;
    for v in [0.1, 0.2, 0.35, 0.6] {
        let cmd = ed.doc.restyle_command(&[a, b], |s| {
            s.transparency = Transparency::Flat { value: v }
        });
        ed.exec_merging(cmd, key).unwrap();
    }
    assert_eq!(tr(&ed, a), Transparency::Flat { value: 0.6 });
    assert_eq!(tr(&ed, b), Transparency::Flat { value: 0.6 });
    ed.undo().unwrap();
    assert_eq!(
        tr(&ed, a),
        Transparency::None,
        "the whole drag undoes at once"
    );
    assert_eq!(tr(&ed, b), Transparency::Flat { value: 0.5 });
    ed.redo().unwrap();
    assert_eq!(tr(&ed, a), Transparency::Flat { value: 0.6 });
}

#[test]
fn it_survives_saving_and_loading() {
    let mut ed = Editor::new();
    let ids: Vec<_> = ALL.iter().map(|t| add(&mut ed, rect(10.0), *t)).collect();
    let mut bytes = Vec::new();
    ed.doc.save(&mut bytes).unwrap();
    let doc = Document::load(&bytes[..]).unwrap();
    for (id, t) in ids.iter().zip(ALL) {
        assert_eq!(doc.node(*id).unwrap().style.transparency, t);
    }
}

#[test]
fn it_follows_a_shape_through_break_boolean_and_copy_paste() {
    let t = Transparency::Linear {
        start: 0.0,
        end: 0.7,
        angle: 0.0,
    };
    // Break: both pieces keep it.
    let mut ed = Editor::new();
    let mut open = BezPath::new();
    open.move_to((0.0, 0.0));
    open.line_to((10.0, 0.0));
    open.line_to((20.0, 5.0));
    open.line_to((30.0, 0.0));
    let id = add(&mut ed, Kind::Path(open), t);
    let (second, _) = ed.break_path(id, NodeRef { sub: 0, idx: 2 }).unwrap();
    assert_eq!(tr(&ed, id), t);
    assert_eq!(tr(&ed, second.unwrap()), t);
    // Boolean: the result takes the bottom shape's style, transparency included.
    let mut ed = Editor::new();
    let bottom = add(&mut ed, rect(50.0), t);
    let top = add(&mut ed, rect(30.0), Transparency::Flat { value: 0.9 });
    let (result, _) = ed.boolean_op(&[bottom, top], BoolOp::Union).unwrap();
    assert_eq!(tr(&ed, result), t);
    // Copy and paste.
    let mut ed = Editor::new();
    let src = add(&mut ed, rect(10.0), t);
    let clip = Clip::copy(&ed.doc, &[src]).unwrap();
    let clip = Clip::from_json(&clip.to_json()).unwrap();
    let layer = ed.doc.roots()[0];
    let (pasted, _) = ed.paste_clip(&clip, layer, Vec2::new(5.0, 5.0)).unwrap();
    assert_eq!(tr(&ed, pasted[0]), t);
}
