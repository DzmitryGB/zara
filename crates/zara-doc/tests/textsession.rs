use kurbo::Point;
use zara_doc::textsession::TextSession;
use zara_doc::*;
use zara_text::edit::Key;
use zara_text::{Align, TextStyle};

fn setup() -> (Editor, ObjId) {
    let ed = Editor::new();
    let layer = ed.doc.roots()[0];
    (ed, layer)
}

fn type_str(s: &mut TextSession, ed: &mut Editor, layer: ObjId, text: &str) {
    for ch in text.chars() {
        let key = if ch == '\n' {
            Key::Enter
        } else {
            Key::Insert(ch.to_string())
        };
        s.key(ed, layer, key, false).unwrap();
    }
}

fn text_of(ed: &Editor, id: ObjId) -> String {
    match &ed.doc.node(id).unwrap().kind {
        Kind::Text { text, .. } => text.clone(),
        k => panic!("{k:?}"),
    }
}

#[test]
fn clicking_and_leaving_changes_nothing() {
    let (mut ed, layer) = setup();
    let before = ed.doc.len();
    let s = TextSession::start_new(&mut ed, Point::new(50.0, 60.0), None, TextStyle::default());
    assert!(s.is_pending() && s.object().is_none());
    // The pending text already shows a caret where it will be.
    let o = s.overlay(&ed);
    assert!(o.caret.starts_with('M') && o.selection.is_empty() && !o.frame.is_empty());
    drop(s);
    assert_eq!(ed.doc.len(), before);
    assert!(!ed.can_undo());
    let _ = layer;
}

#[test]
fn the_first_character_creates_the_object_and_the_whole_run_is_one_undo_step() {
    let (mut ed, layer) = setup();
    let mut s = TextSession::start_new(&mut ed, Point::new(50.0, 60.0), None, TextStyle::default());
    let r = s
        .key(&mut ed, layer, Key::Insert("H".into()), false)
        .unwrap();
    let id = r.created.expect("created by the first character");
    assert!(r.changed && r.dirty.is_some() && !s.is_pending());
    type_str(&mut s, &mut ed, layer, "ello there");
    assert_eq!(text_of(&ed, id), "Hello there");
    let b = ed.doc.bounds_of(id).unwrap();
    assert_eq!((b.x0, b.y0), (50.0, 60.0));
    // Creation and typing undo together, and redo brings it all back.
    ed.undo().unwrap();
    assert!(ed.doc.node(id).is_none());
    assert!(!ed.can_undo());
    ed.redo().unwrap();
    assert_eq!(text_of(&ed, id), "Hello there");
    ed.doc.check_invariants().unwrap();
}

#[test]
fn moving_the_caret_starts_a_new_undo_step() {
    let (mut ed, layer) = setup();
    let mut s = TextSession::start_new(&mut ed, Point::ZERO, None, TextStyle::default());
    type_str(&mut s, &mut ed, layer, "abc");
    let id = s.object().unwrap();
    s.key(&mut ed, layer, Key::Left, false).unwrap();
    type_str(&mut s, &mut ed, layer, "XY");
    assert_eq!(text_of(&ed, id), "abXYc");
    ed.undo().unwrap();
    assert_eq!(text_of(&ed, id), "abc", "only the second run is undone");
    ed.undo().unwrap();
    assert!(ed.doc.node(id).is_none());
}

#[test]
fn editing_an_existing_object_and_selection_replacement() {
    let (mut ed, layer) = setup();
    let (id, _) = ed
        .add_shape(
            layer,
            tools::text_shape(
                Point::new(10.0, 10.0),
                "hello world",
                TextStyle::default(),
                None,
            ),
        )
        .unwrap();
    let mut s = TextSession::edit(&mut ed, id).unwrap();
    assert_eq!(s.sel.caret, 11, "caret starts at the end");
    // Select "world" with Shift+Left five times, then type over it.
    for _ in 0..5 {
        s.key(&mut ed, layer, Key::Left, true).unwrap();
    }
    assert_eq!(s.sel.range(), (6, 11));
    let o = s.overlay(&ed);
    assert!(!o.selection.is_empty(), "selection is drawn");
    s.key(&mut ed, layer, Key::Insert("there".into()), false)
        .unwrap();
    assert_eq!(text_of(&ed, id), "hello there");
    assert!(s.overlay(&ed).selection.is_empty());
    ed.undo().unwrap();
    assert_eq!(text_of(&ed, id), "hello world");
    // A Text session on something that is not text is refused.
    let (rect, _) = ed
        .add_shape(
            layer,
            tools::shape_from_drag(
                tools::ShapeTool::Rect,
                Point::ZERO,
                Point::new(20.0, 20.0),
                tools::ShapeOpts::default(),
            )
            .unwrap(),
        )
        .unwrap();
    assert!(TextSession::edit(&mut ed, rect).is_none());
}

#[test]
fn clicks_and_drags_place_the_caret_and_selection() {
    let (mut ed, layer) = setup();
    let (id, _) = ed
        .add_shape(
            layer,
            tools::text_shape(
                Point::new(100.0, 100.0),
                "Hello world",
                TextStyle::default(),
                None,
            ),
        )
        .unwrap();
    let mut s = TextSession::edit(&mut ed, id).unwrap();
    let b = ed.doc.bounds_of(id).unwrap();
    // Far left on the line: caret to the start; far right: the end.
    s.place_caret(&mut ed, Point::new(b.x0 - 50.0, b.y0 + 5.0), false);
    assert_eq!(s.sel.caret, 0);
    s.place_caret(&mut ed, Point::new(b.x1 + 50.0, b.y0 + 5.0), true);
    assert_eq!(
        (s.sel.anchor, s.sel.caret),
        (0, 11),
        "dragging extends from the anchor"
    );
    s.place_caret(&mut ed, Point::new((b.x0 + b.x1) / 2.0, b.y0 + 5.0), false);
    assert!((3..=8).contains(&s.sel.caret), "{:?}", s.sel);
    assert!(s.sel.is_empty());
}

#[test]
fn the_overlay_follows_rotation_and_scale() {
    let (mut ed, layer) = setup();
    let (id, _) = ed
        .add_shape(
            layer,
            tools::text_shape(Point::ZERO, "tilt", TextStyle::default(), None),
        )
        .unwrap();
    let s = TextSession::edit(&mut ed, id).unwrap();
    let flat = s.overlay(&ed).caret;
    ed.exec(Command::SetTransform {
        id,
        transform: kurbo::Affine::translate((200.0, 0.0))
            * kurbo::Affine::rotate(std::f64::consts::FRAC_PI_2),
    })
    .unwrap();
    let turned = s.overlay(&ed).caret;
    assert_ne!(flat, turned);
    // Turned a quarter, the caret (a vertical line) becomes horizontal: both points share y.
    let nums: Vec<f64> = turned
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter_map(|t| t.parse().ok())
        .collect();
    assert_eq!(nums.len(), 4, "{turned}");
    assert!((nums[1] - nums[3]).abs() < 1e-6, "{turned}");
}

#[test]
fn style_changes_apply_to_the_text_and_to_text_about_to_be_created() {
    let (mut ed, layer) = setup();
    let mut s = TextSession::start_new(&mut ed, Point::ZERO, None, TextStyle::default());
    s.set_style(&mut ed, |st| {
        st.size = 40.0;
        st.weight = 700.0;
    })
    .unwrap();
    s.key(&mut ed, layer, Key::Insert("Big".into()), false)
        .unwrap();
    let id = s.object().unwrap();
    let Kind::Text { style, .. } = &ed.doc.node(id).unwrap().kind else {
        panic!()
    };
    assert_eq!((style.size, style.weight), (40.0, 700.0));
    // Restyling the live object is its own undo step.
    ed.seal();
    s.set_style(&mut ed, |st| st.align = Align::Center).unwrap();
    assert_eq!(s.style(&ed).align, Align::Center);
    ed.undo().unwrap();
    assert_eq!(s.style(&ed).align, Align::Start);
}

#[test]
fn restyling_several_texts_is_one_step_and_skips_non_text() {
    let (mut ed, layer) = setup();
    let (a, _) = ed
        .add_shape(
            layer,
            tools::text_shape(Point::ZERO, "a", TextStyle::default(), None),
        )
        .unwrap();
    let (b, _) = ed
        .add_shape(
            layer,
            tools::text_shape(Point::new(0.0, 50.0), "b", TextStyle::default(), None),
        )
        .unwrap();
    let (r, _) = ed
        .add_shape(
            layer,
            tools::shape_from_drag(
                tools::ShapeTool::Rect,
                Point::ZERO,
                Point::new(9.0, 9.0),
                tools::ShapeOpts::default(),
            )
            .unwrap(),
        )
        .unwrap();
    let steps_before = ed.can_undo();
    assert!(steps_before);
    let dirty = ed.restyle_text(&[a, b, r], |s| s.size = 50.0).unwrap();
    assert!(dirty.is_some());
    for id in [a, b] {
        let Kind::Text { style, .. } = &ed.doc.node(id).unwrap().kind else {
            panic!()
        };
        assert_eq!(style.size, 50.0);
    }
    ed.undo().unwrap();
    for id in [a, b] {
        let Kind::Text { style, .. } = &ed.doc.node(id).unwrap().kind else {
            panic!()
        };
        assert_eq!(style.size, TextStyle::default().size);
    }
    // Nothing to change: no edit, no undo step.
    assert_eq!(ed.restyle_text(&[r], |s| s.size = 9.0).unwrap(), None);
    assert_eq!(ed.restyle_text(&[a], |_| {}).unwrap(), None);
}

#[test]
fn a_session_notices_when_its_object_is_gone() {
    let (mut ed, layer) = setup();
    let mut s = TextSession::start_new(&mut ed, Point::ZERO, None, TextStyle::default());
    type_str(&mut s, &mut ed, layer, "gone soon");
    assert!(s.refresh(&ed));
    ed.undo().unwrap();
    assert!(!s.refresh(&ed), "creation was undone");
    // Keys on a dead session do nothing.
    let r = s
        .key(&mut ed, layer, Key::Insert("x".into()), false)
        .unwrap();
    assert_eq!(r, Default::default());
    // After an undo that shortens the text, the selection is pulled back inside it.
    let mut s2 = TextSession::start_new(&mut ed, Point::ZERO, None, TextStyle::default());
    type_str(&mut s2, &mut ed, layer, "abcdef");
    ed.seal();
    s2.key(&mut ed, layer, Key::Insert("ghij".into()), false)
        .unwrap();
    ed.undo().unwrap();
    assert!(s2.refresh(&ed));
    assert!(s2.sel.caret <= 6);
}

#[test]
fn area_text_session_wraps_and_keeps_its_width() {
    let (mut ed, layer) = setup();
    let mut s = TextSession::start_new(
        &mut ed,
        Point::new(5.0, 5.0),
        Some(120.0),
        TextStyle::default(),
    );
    for w in ["the quick brown fox ", "jumps over the lazy dog"] {
        s.key(&mut ed, layer, Key::Insert(w.into()), false).unwrap();
    }
    let id = s.object().unwrap();
    let b = ed.doc.bounds_of(id).unwrap();
    assert_eq!(b.width(), 120.0);
    assert!(b.height() > 50.0, "wrapped onto several lines: {b:?}");
    let Kind::Text { width, .. } = &ed.doc.node(id).unwrap().kind else {
        panic!()
    };
    assert_eq!(*width, Some(120.0));
}
