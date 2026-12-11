use kurbo::{Affine, Point, Vec2};
use zara_doc::tools::text_shape;
use zara_doc::*;
use zara_text::{Align, TextStyle};

fn add_text(ed: &mut Editor, at: Point, text: &str, width: Option<f64>) -> ObjId {
    let layer = ed.doc.roots()[0];
    ed.add_shape(layer, text_shape(at, text, TextStyle::default(), width))
        .unwrap()
        .0
}

fn text_of(ed: &Editor, id: ObjId) -> String {
    match &ed.doc.node(id).unwrap().kind {
        Kind::Text { text, .. } => text.clone(),
        k => panic!("{k:?}"),
    }
}

#[test]
fn text_has_bounds_and_is_picked_anywhere_in_its_box() {
    let mut ed = Editor::new();
    let id = add_text(&mut ed, Point::new(100.0, 50.0), "Hello world", None);
    let b = ed.doc.bounds_of(id).unwrap();
    assert_eq!((b.x0, b.y0), (100.0, 50.0));
    assert!(b.width() > 80.0 && b.height() > 20.0, "{b:?}");
    // A point between letters (where no ink is) still hits; outside the box does not.
    let inside = Point::new(b.x0 + 2.0, b.y1 - 2.0);
    assert_eq!(ed.doc.hit_test(inside, 0.5), Some(id));
    assert_eq!(
        ed.doc.hit_test(Point::new(b.x1 + 10.0, b.y0 + 5.0), 0.5),
        None
    );
    ed.doc.check_invariants().unwrap();
}

#[test]
fn area_text_wraps_inside_its_width() {
    let mut ed = Editor::new();
    let long = "the quick brown fox jumps over the lazy dog and keeps running";
    let point = add_text(&mut ed, Point::ZERO, long, None);
    let area = add_text(&mut ed, Point::new(0.0, 100.0), long, Some(160.0));
    let (p, a) = (
        ed.doc.bounds_of(point).unwrap(),
        ed.doc.bounds_of(area).unwrap(),
    );
    assert!(p.width() > 400.0 && a.width() == 160.0, "{p:?} {a:?}");
    assert!(a.height() > p.height() * 2.5);
}

#[test]
fn text_reaches_the_renderer_as_filled_outlines() {
    let mut ed = Editor::new();
    let id = add_text(&mut ed, Point::new(10.0, 10.0), "Hi", None);
    let scene = build_scene(&ed.doc);
    assert_eq!(scene.objects.len(), 1);
    let o = &scene.objects[0];
    assert!(o.fill.is_some() && o.path.is_some());
    assert!(o.path.as_ref().unwrap().elements().len() > 10);
    // Recolouring works like any shape.
    let mut style = ed.doc.node(id).unwrap().style.clone();
    style.fill = Some(Paint::Solid([200, 0, 0, 255]));
    ed.exec(Command::SetStyle {
        id,
        style: Box::new(style),
    })
    .unwrap();
    let scene = build_scene(&ed.doc);
    assert!(matches!(
        scene.objects[0].fill,
        Some(zara_render::Paint::Solid([200, 0, 0, 255]))
    ));
}

#[test]
fn text_survives_save_load_and_copy_paste() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let style = TextStyle {
        family: "DejaVu Serif".into(),
        size: 31.5,
        weight: 700.0,
        italic: true,
        line_height: 1.5,
        letter_spacing: 0.5,
        align: Align::Center,
    };
    let id = ed
        .add_shape(
            layer,
            text_shape(
                Point::new(5.0, 6.0),
                "a\nb ü 日本",
                style.clone(),
                Some(220.0),
            ),
        )
        .unwrap()
        .0;
    let mut bytes = Vec::new();
    ed.doc.save(&mut bytes).unwrap();
    let back = Document::load(&bytes[..]).unwrap();
    assert_eq!(back.node(id).unwrap().kind, ed.doc.node(id).unwrap().kind);

    let clip = Clip::from_json(&Clip::copy(&ed.doc, &[id]).unwrap().to_json()).unwrap();
    let (pasted, _) = ed.paste_clip(&clip, layer, Vec2::new(40.0, 0.0)).unwrap();
    match &ed.doc.node(pasted[0]).unwrap().kind {
        Kind::Text {
            text,
            style: s,
            width,
        } => {
            assert_eq!(text, "a\nb ü 日本");
            assert_eq!(s, &style);
            assert_eq!(*width, Some(220.0));
        }
        k => panic!("{k:?}"),
    }
}

#[test]
fn typing_is_one_undo_step_per_run() {
    let mut ed = Editor::new();
    let id = add_text(&mut ed, Point::ZERO, "H", None);
    ed.seal();
    let style = TextStyle::default();
    // Three keystrokes merge into one undo step, as the canvas editor will do.
    for t in ["He", "Hel", "Hell"] {
        ed.exec_merging(
            Command::SetKind {
                id,
                kind: Kind::Text {
                    text: t.into(),
                    style: style.clone(),
                    width: None,
                },
            },
            42,
        )
        .unwrap();
    }
    assert_eq!(text_of(&ed, id), "Hell");
    ed.undo().unwrap();
    assert_eq!(text_of(&ed, id), "H");
    ed.redo().unwrap();
    assert_eq!(text_of(&ed, id), "Hell");
    // The box follows the text.
    let w = ed.doc.bounds_of(id).unwrap().width();
    ed.undo().unwrap();
    assert!(ed.doc.bounds_of(id).unwrap().width() < w);
}

#[test]
fn text_converts_to_outlines_that_look_the_same() {
    let mut ed = Editor::new();
    let id = add_text(&mut ed, Point::new(30.0, 40.0), "Outline me", None);
    let before = build_scene(&ed.doc).objects[0].clone();
    let b0 = ed.doc.bounds_of(id).unwrap();
    ed.objects_to_paths(&[id]).unwrap();
    assert!(matches!(ed.doc.node(id).unwrap().kind, Kind::Path(_)));
    let after = build_scene(&ed.doc).objects[0].clone();
    assert_eq!(
        before.path.as_ref().unwrap().to_svg(),
        after.path.as_ref().unwrap().to_svg()
    );
    assert_eq!(before.transform, after.transform);
    // The box shrinks to the ink (the layout box had line-height padding).
    let b1 = ed.doc.bounds_of(id).unwrap();
    assert!(
        b1.x0 >= b0.x0 - 1.0 && b1.y1 <= b0.y1 + 1.0 && b1.width() > 50.0,
        "{b0:?} {b1:?}"
    );
    ed.undo().unwrap();
    assert!(matches!(ed.doc.node(id).unwrap().kind, Kind::Text { .. }));
}

#[test]
fn text_moves_and_scales_like_a_shape() {
    let mut ed = Editor::new();
    let id = add_text(&mut ed, Point::ZERO, "Move", None);
    let w = ed.doc.bounds_of(id).unwrap().width();
    ed.exec(Command::SetTransform {
        id,
        transform: Affine::translate((100.0, 0.0)) * Affine::scale(2.0),
    })
    .unwrap();
    let b = ed.doc.bounds_of(id).unwrap();
    assert!((b.width() - 2.0 * w).abs() < 1e-6 && (b.x0 - 100.0).abs() < 1e-9);
}

#[test]
fn svg_export_writes_live_text_with_escaping() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let style = TextStyle {
        family: "DejaVu Sans".into(),
        size: 20.0,
        weight: 700.0,
        italic: true,
        letter_spacing: 1.0,
        ..Default::default()
    };
    ed.add_shape(
        layer,
        text_shape(
            Point::new(10.0, 10.0),
            "A & B <ok>\nsecond \"line\"",
            style,
            None,
        ),
    )
    .unwrap();
    let svg = svg::to_svg(&ed.doc);
    assert!(svg.contains("<text "), "{svg}");
    assert!(svg.contains("A &amp; B &lt;ok&gt;"), "{svg}");
    assert!(svg.contains("second &quot;line&quot;"));
    for want in [
        "font-family=\"DejaVu Sans, sans-serif\"",
        "font-size=\"20\"",
        "font-weight=\"700\"",
        "font-style=\"italic\"",
        "letter-spacing=\"1\"",
        "xml:space=\"preserve\"",
    ] {
        assert!(svg.contains(want), "missing {want} in {svg}");
    }
    assert_eq!(svg.matches("<text ").count(), 2, "one per line");
}
