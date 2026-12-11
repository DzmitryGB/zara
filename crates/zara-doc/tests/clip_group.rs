use std::sync::Arc;

use kurbo::{Affine, BezPath, Circle, Point, Rect, Shape};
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

fn square(ed: &mut Editor, parent: ObjId, x: f64, y: f64, size: f64) -> ObjId {
    let id = ed.doc.alloc_id();
    add(
        ed,
        parent,
        Node::new(
            id,
            Kind::Rect {
                w: size,
                h: size,
                radius: 0.0,
            },
        )
        .with_transform(Affine::translate((x, y)))
        .with_style(Style::fill([200, 0, 0, 255])),
    )
}

fn group(ed: &mut Editor, parent: ObjId, t: Affine) -> ObjId {
    let id = ed.doc.alloc_id();
    add(
        ed,
        parent,
        Node::new(id, Kind::Group { children: vec![] }).with_transform(t),
    )
}

fn circle(cx: f64, cy: f64, r: f64) -> BezPath {
    Circle::new((cx, cy), r).to_path(0.1)
}

fn base() -> (Editor, ObjId) {
    let ed = Editor::new();
    let l = ed.doc.roots()[0];
    (ed, l)
}

fn set_clip(ed: &mut Editor, id: ObjId, clip: Option<BezPath>) -> Option<Rect> {
    ed.exec(Command::SetClip { id, clip }).unwrap()
}

#[test]
fn a_clip_limits_the_bounds_and_undo_restores_them() {
    let (mut ed, l) = base();
    let g = group(&mut ed, l, Affine::IDENTITY);
    let s = square(&mut ed, g, 0.0, 0.0, 100.0);
    assert_eq!(ed.doc.bounds_of(s), Some(Rect::new(0.0, 0.0, 100.0, 100.0)));
    let dirty = set_clip(&mut ed, g, Some(circle(50.0, 50.0, 20.0))).unwrap();
    assert_eq!(
        ed.doc.bounds_of(s),
        Some(Rect::new(30.0, 30.0, 70.0, 70.0)),
        "the visible part is the clip's box"
    );
    assert!(
        dirty.contains_rect(Rect::new(0.0, 0.0, 100.0, 100.0)),
        "repaint covers what was visible before: {dirty:?}"
    );
    ed.doc.check_invariants().unwrap();
    ed.undo().unwrap();
    assert_eq!(ed.doc.bounds_of(s), Some(Rect::new(0.0, 0.0, 100.0, 100.0)));
    ed.redo().unwrap();
    assert_eq!(ed.doc.bounds_of(s).unwrap().width(), 40.0);
    // Removing the clip is an edit too.
    set_clip(&mut ed, g, None);
    assert_eq!(ed.doc.bounds_of(s).unwrap().width(), 100.0);
    ed.doc.check_invariants().unwrap();
}

#[test]
fn something_clipped_away_completely_is_not_there() {
    let (mut ed, l) = base();
    let g = group(&mut ed, l, Affine::IDENTITY);
    let inside = square(&mut ed, g, 40.0, 40.0, 20.0);
    let outside = square(&mut ed, g, 300.0, 300.0, 20.0);
    set_clip(
        &mut ed,
        g,
        Some(Rect::new(0.0, 0.0, 100.0, 100.0).to_path(0.1)),
    );
    assert!(ed.doc.bounds_of(inside).is_some());
    assert_eq!(ed.doc.bounds_of(outside), None);
    assert_eq!(ed.doc.hit_test(Point::new(310.0, 310.0), 1.0), None);
    let scene = build_scene(&ed.doc);
    assert_eq!(
        scene.objects.len(),
        1,
        "the hidden one is not even rendered"
    );
    ed.doc.check_invariants().unwrap();
}

#[test]
fn clicks_respect_the_exact_clip_shape_not_just_its_box() {
    let (mut ed, l) = base();
    let g = group(&mut ed, l, Affine::IDENTITY);
    let s = square(&mut ed, g, 0.0, 0.0, 100.0);
    set_clip(&mut ed, g, Some(circle(50.0, 50.0, 30.0)));
    assert_eq!(ed.doc.hit_test(Point::new(50.0, 50.0), 0.5), Some(s));
    // Inside the clip's bounding box (20..80) but outside the circle.
    assert_eq!(ed.doc.hit_test(Point::new(25.0, 25.0), 0.5), None);
    // Inside the shape but far outside the clip.
    assert_eq!(ed.doc.hit_test(Point::new(95.0, 95.0), 0.5), None);
}

#[test]
fn the_clip_follows_its_group_and_nested_clips_intersect() {
    let (mut ed, l) = base();
    let outer = group(&mut ed, l, Affine::translate((100.0, 0.0)));
    let inner = group(&mut ed, outer, Affine::IDENTITY);
    let s = square(&mut ed, inner, 0.0, 0.0, 100.0);
    set_clip(
        &mut ed,
        outer,
        Some(Rect::new(0.0, 0.0, 60.0, 100.0).to_path(0.1)),
    );
    set_clip(
        &mut ed,
        inner,
        Some(Rect::new(30.0, 20.0, 100.0, 80.0).to_path(0.1)),
    );
    // In world space: outer's clip is x 100..160, inner's is x 130..200 (shifted by 100).
    assert_eq!(
        ed.doc.bounds_of(s),
        Some(Rect::new(130.0, 20.0, 160.0, 80.0))
    );
    // Move the outer group: both clips and the shape go with it.
    ed.exec(Command::SetTransform {
        id: outer,
        transform: Affine::translate((0.0, 50.0)),
    })
    .unwrap();
    assert_eq!(
        ed.doc.bounds_of(s),
        Some(Rect::new(30.0, 70.0, 60.0, 130.0))
    );
    ed.doc.check_invariants().unwrap();
}

#[test]
fn only_containers_can_be_clipped_and_a_refusal_changes_nothing() {
    let (mut ed, l) = base();
    let s = square(&mut ed, l, 0.0, 0.0, 10.0);
    let state = ed.state_id();
    let e = ed.exec(Command::SetClip {
        id: s,
        clip: Some(circle(5.0, 5.0, 3.0)),
    });
    assert!(matches!(e, Err(DocError::NotAContainer(_))), "{e:?}");
    assert!(ed
        .exec(Command::SetClip {
            id: ObjId(999),
            clip: None
        })
        .is_err());
    assert_eq!(ed.state_id(), state);
}

#[test]
fn the_scene_shares_clips_between_siblings_and_uses_world_space() {
    let (mut ed, l) = base();
    let g = group(&mut ed, l, Affine::translate((10.0, 20.0)));
    square(&mut ed, g, 0.0, 0.0, 50.0);
    square(&mut ed, g, 5.0, 5.0, 10.0);
    let free = square(&mut ed, l, 200.0, 0.0, 10.0);
    set_clip(
        &mut ed,
        g,
        Some(Rect::new(0.0, 0.0, 30.0, 30.0).to_path(0.1)),
    );
    let scene = build_scene(&ed.doc);
    assert_eq!(scene.objects.len(), 3);
    let (a, b) = (&scene.objects[0], &scene.objects[1]);
    let (ca, cb) = (a.clips.as_ref().unwrap(), b.clips.as_ref().unwrap());
    assert!(Arc::ptr_eq(ca, cb), "siblings share one list");
    assert_eq!(ca.len(), 1);
    // The clip is in world space: the group's translation is applied.
    let bb = ca[0].bounding_box();
    assert_eq!(bb, Rect::new(10.0, 20.0, 40.0, 50.0));
    let free_obj = scene.objects.iter().find(|o| o.id == free.0).unwrap();
    assert!(free_obj.clips.is_none());
    // Patching one object gives the same clips as a full build.
    let one = scene_object(&ed.doc, ObjId(a.id)).unwrap();
    assert_eq!(one.clips.as_ref().unwrap()[0].bounding_box(), bb);
}

#[test]
fn clips_survive_save_and_load_and_old_files_still_open() {
    let (mut ed, l) = base();
    let g = group(&mut ed, l, Affine::translate((5.0, 5.0)));
    square(&mut ed, g, 0.0, 0.0, 40.0);
    set_clip(&mut ed, g, Some(circle(20.0, 20.0, 10.0)));
    let mut bytes = Vec::new();
    ed.doc.save(&mut bytes).unwrap();
    let back = Document::load(&bytes[..]).unwrap();
    // Files keep about 14 significant digits, so compare the outline to within a billionth.
    let (a, b) = (
        back.node(g).unwrap().clip.clone().unwrap(),
        ed.doc.node(g).unwrap().clip.clone().unwrap(),
    );
    assert_eq!(a.elements().len(), b.elements().len());
    let (ba, bb) = (a.bounding_box(), b.bounding_box());
    assert!((ba.x0 - bb.x0).abs() < 1e-9 && (ba.y1 - bb.y1).abs() < 1e-9);
    back.check_invariants().unwrap();
    let text = String::from_utf8_lossy(&bytes);
    // A document without clips does not mention the field, so older files and older
    // readers see nothing new.
    let (plain, _) = base();
    let mut b2 = Vec::new();
    plain.doc.save(&mut b2).unwrap();
    assert!(!String::from_utf8_lossy(&b2).contains("clip"));
    assert!(text.contains("clip"));
}

#[test]
fn copying_a_clipped_group_keeps_its_clip() {
    let (mut ed, l) = base();
    let g = group(&mut ed, l, Affine::IDENTITY);
    square(&mut ed, g, 0.0, 0.0, 100.0);
    set_clip(&mut ed, g, Some(circle(50.0, 50.0, 20.0)));
    let clip = Clip::copy(&ed.doc, &[g]).unwrap();
    let (new, _) = ed
        .paste_clip(&clip, l, kurbo::Vec2::new(200.0, 0.0))
        .unwrap();
    let kid = ed.doc.node(new[0]).unwrap().kind.children()[0];
    assert_eq!(
        ed.doc.bounds_of(kid),
        Some(Rect::new(230.0, 30.0, 270.0, 70.0))
    );
    ed.doc.check_invariants().unwrap();
}

#[test]
fn svg_export_writes_one_clip_path_per_distinct_outline() {
    let (mut ed, l) = base();
    let clip = circle(50.0, 50.0, 20.0);
    for x in [0.0, 200.0] {
        let g = group(&mut ed, l, Affine::translate((x, 0.0)));
        square(&mut ed, g, 0.0, 0.0, 100.0);
        set_clip(&mut ed, g, Some(clip.clone()));
    }
    let g3 = group(&mut ed, l, Affine::IDENTITY);
    square(&mut ed, g3, 0.0, 0.0, 10.0);
    set_clip(
        &mut ed,
        g3,
        Some(Rect::new(0.0, 0.0, 5.0, 5.0).to_path(0.1)),
    );
    let svg = zara_doc::svg::to_svg(&ed.doc);
    assert_eq!(svg.matches("<clipPath").count(), 2, "{svg}");
    assert_eq!(svg.matches("clip-path=\"url(#").count(), 3, "{svg}");
}
