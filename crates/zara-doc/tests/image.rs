use kurbo::{Affine, Point, Vec2};
use zara_doc::*;

/// 2x2 picture: red, green / blue, white.
fn tiny() -> ImageData {
    ImageData::from_rgba(
        2,
        2,
        &[
            255, 0, 0, 255, 0, 255, 0, 255, //
            0, 0, 255, 255, 255, 255, 255, 255,
        ],
    )
    .unwrap()
}

fn add_image(ed: &mut Editor, w: f64, h: f64, t: Affine) -> ObjId {
    let layer = ed.doc.roots()[0];
    let id = ed.doc.alloc_id();
    let n = Node::new(
        id,
        Kind::Image {
            w,
            h,
            image: tiny(),
        },
    )
    .with_transform(t);
    let index = ed.doc.node(layer).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(layer),
        index,
        subtree: SubTree::single(n),
    })
    .unwrap();
    id
}

#[test]
fn images_have_bounds_and_are_hit_inside_their_rectangle() {
    let mut ed = Editor::new();
    let id = add_image(&mut ed, 100.0, 50.0, Affine::translate((10.0, 20.0)));
    let b = ed.doc.bounds_of(id).unwrap();
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (10.0, 20.0, 110.0, 70.0));
    // No fill is set, yet the whole rectangle is solid for clicks.
    assert_eq!(ed.doc.hit_test(Point::new(60.0, 45.0), 0.5), Some(id));
    assert_eq!(ed.doc.hit_test(Point::new(5.0, 45.0), 0.5), None);
    ed.doc.check_invariants().unwrap();
}

#[test]
fn an_image_reaches_the_renderer_even_without_fill_or_stroke() {
    let mut ed = Editor::new();
    add_image(&mut ed, 40.0, 40.0, Affine::IDENTITY);
    let scene = build_scene(&ed.doc);
    assert_eq!(scene.objects.len(), 1);
    let img = scene.objects[0].image.as_ref().expect("image carried over");
    assert_eq!((img.width, img.height), (2, 2));
}

#[test]
fn images_survive_save_and_load_byte_for_byte() {
    let mut ed = Editor::new();
    let id = add_image(&mut ed, 64.0, 32.0, Affine::rotate(0.3));
    let mut bytes = Vec::new();
    ed.doc.save(&mut bytes).unwrap();
    let back = Document::load(&bytes[..]).unwrap();
    let (a, b) = (ed.doc.node(id).unwrap(), back.node(id).unwrap());
    assert_eq!(a.kind, b.kind);
    match &b.kind {
        Kind::Image { image, .. } => assert_eq!(image.png_bytes(), tiny().png_bytes()),
        k => panic!("{k:?}"),
    }
}

#[test]
fn a_damaged_image_in_a_file_is_refused_not_trusted() {
    let mut ed = Editor::new();
    add_image(&mut ed, 10.0, 10.0, Affine::IDENTITY);
    let mut bytes = Vec::new();
    ed.doc.save(&mut bytes).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    // Corrupt the base64 payload, and separately lie about the size.
    let broken = text.replacen("\"png\":\"", "\"png\":\"!!", 1);
    assert!(Document::load(broken.as_bytes()).is_err());
    let lying = text.replacen("\"width\":2", "\"width\":3", 1);
    assert!(Document::load(lying.as_bytes()).is_err());
}

#[test]
fn image_data_validates_its_input() {
    assert!(ImageData::from_png(b"not a png".to_vec()).is_err());
    assert!(ImageData::from_rgba(0, 4, &[]).is_err());
    assert!(ImageData::from_rgba(2, 2, &[0; 15]).is_err());
    assert!(ImageData::from_rgba(70_000, 1, &[]).is_err());
    let img = ImageData::from_png(tiny().png_bytes().to_vec()).unwrap();
    assert_eq!((img.width(), img.height()), (2, 2));
}

#[test]
fn images_copy_paste_move_and_undo_like_other_shapes() {
    let mut ed = Editor::new();
    let id = add_image(&mut ed, 20.0, 20.0, Affine::IDENTITY);
    let clip = Clip::copy(&ed.doc, &[id]).unwrap();
    let json = clip.to_json();
    let layer = ed.doc.roots()[0];
    let clip = Clip::from_json(&json).unwrap();
    let (pasted, _) = ed.paste_clip(&clip, layer, Vec2::new(30.0, 0.0)).unwrap();
    assert_eq!(pasted.len(), 1);
    assert!(matches!(
        ed.doc.node(pasted[0]).unwrap().kind,
        Kind::Image { .. }
    ));
    ed.undo().unwrap();
    assert_eq!(ed.doc.len(), 2); // layer + original image
    ed.doc.check_invariants().unwrap();
}

#[test]
fn svg_export_embeds_the_picture() {
    let mut ed = Editor::new();
    add_image(&mut ed, 40.0, 30.0, Affine::translate((5.0, 5.0)));
    let svg = svg::to_svg(&ed.doc);
    assert!(svg.contains("<image"), "{svg}");
    assert!(svg.contains("href=\"data:image/png;base64,"));
    assert!(svg.contains("preserveAspectRatio=\"none\""));
}
