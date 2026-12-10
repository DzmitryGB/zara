use std::collections::HashSet;

use kurbo::{Affine, Point, Rect};
use zara_doc::snap::*;
use zara_doc::*;

fn pt(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

fn square(ed: &mut Editor, x: f64, y: f64, size: f64) -> ObjId {
    let layer = ed.doc.roots()[0];
    let id = ed.doc.alloc_id();
    let node = Node::new(
        id,
        Kind::Rect {
            w: size,
            h: size,
            radius: 0.0,
        },
    )
    .with_transform(Affine::translate((x, y)))
    .with_style(Style::fill([1, 2, 3, 255]));
    let index = ed.doc.node(layer).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(layer),
        index,
        subtree: SubTree::single(node),
    })
    .unwrap();
    id
}

const GRID: SnapConfig = SnapConfig {
    grid: Some(10.0),
    objects: false,
    tol: 4.0,
    region: None,
};
const OBJ: SnapConfig = SnapConfig {
    grid: None,
    objects: true,
    tol: 4.0,
    region: None,
};
fn none() -> HashSet<ObjId> {
    HashSet::new()
}

#[test]
fn off_config_never_moves_anything() {
    let ed = Editor::new();
    assert!(SnapConfig::OFF.is_off());
    assert_eq!(
        snap_point(&ed.doc, pt(3.3, 4.4), &SnapConfig::OFF, &none()),
        Snapped::default()
    );
}

#[test]
fn point_snaps_to_grid_lines_per_axis_within_tolerance() {
    let ed = Editor::new();
    let s = snap_point(&ed.doc, pt(52.0, 99.0), &GRID, &none());
    assert_eq!((s.dx, s.dy), (-2.0, 1.0));
    assert_eq!((s.guide_x, s.guide_y), (Some(50.0), Some(100.0)));
    // Beyond the tolerance on x only: y still snaps, x stays free.
    let s = snap_point(&ed.doc, pt(55.0, 99.0), &GRID, &none());
    assert_eq!((s.dx, s.dy), (0.0, 1.0));
    assert_eq!((s.guide_x, s.guide_y), (None, Some(100.0)));
    // Negative coordinates round the right way.
    let s = snap_point(&ed.doc, pt(-18.0, -1.0), &GRID, &none());
    assert_eq!((s.dx, s.dy), (-2.0, 1.0));
}

#[test]
fn point_snaps_to_object_edges_and_centres() {
    let mut ed = Editor::new();
    square(&mut ed, 100.0, 200.0, 50.0); // x 100..150 (centre 125), y 200..250 (centre 225)
    let s = snap_point(&ed.doc, pt(102.0, 400.0), &OBJ, &none());
    assert_eq!((s.dx, s.guide_x), (-2.0, Some(100.0)), "left edge");
    // Far away in y: the slab at y=400 holds nothing, so y does not snap.
    assert_eq!((s.dy, s.guide_y), (0.0, None));
    let s = snap_point(&ed.doc, pt(127.0, 0.0), &OBJ, &none());
    assert_eq!((s.dx, s.guide_x), (-2.0, Some(125.0)), "centre");
    let s = snap_point(&ed.doc, pt(0.0, 248.0), &OBJ, &none());
    assert_eq!(
        (s.dy, s.guide_y),
        (2.0, Some(250.0)),
        "bottom edge, found from far to the left"
    );
}

#[test]
fn nearest_target_wins_between_grid_and_objects() {
    let mut ed = Editor::new();
    square(&mut ed, 53.0, 0.0, 10.0); // left edge at 53
    let cfg = SnapConfig {
        grid: Some(10.0),
        objects: true,
        tol: 4.0,
        region: None,
    };
    // 52 is 1 from the object edge at 53 and 2 from the grid line at 50.
    let s = snap_point(&ed.doc, pt(52.0, 1000.0), &cfg, &none());
    assert_eq!((s.dx, s.guide_x), (1.0, Some(53.0)));
    // 49.5 is nearer the grid line.
    let s = snap_point(&ed.doc, pt(49.5, 1000.0), &cfg, &none());
    assert_eq!((s.dx, s.guide_x), (0.5, Some(50.0)));
}

#[test]
fn excluded_and_hidden_objects_do_not_attract() {
    let mut ed = Editor::new();
    let a = square(&mut ed, 100.0, 0.0, 50.0);
    let b = square(&mut ed, 300.0, 0.0, 50.0);
    let ex: HashSet<ObjId> = [a].into_iter().collect();
    let s = snap_point(&ed.doc, pt(102.0, 500.0), &OBJ, &ex);
    assert_eq!(s.guide_x, None, "a is excluded (it is being moved)");
    ed.exec(Command::SetVisible {
        id: b,
        visible: false,
    })
    .unwrap();
    let s = snap_point(&ed.doc, pt(302.0, 500.0), &OBJ, &none());
    assert_eq!(s.guide_x, None, "hidden objects never attract");
}

#[test]
fn box_snaps_by_whichever_edge_or_centre_is_closest() {
    let mut ed = Editor::new();
    square(&mut ed, 200.0, 200.0, 100.0); // x 200..300, centre 250
                                          // A 40x40 box whose right edge is 1 left of 200 and whose centre is far from anything.
    let b = Rect::new(159.0, 0.0, 199.0, 40.0);
    let s = snap_box(&ed.doc, b, &OBJ, &none());
    assert_eq!((s.dx, s.guide_x), (1.0, Some(200.0)));
    // Centre snap: the box centre (249) is 1 from the object's centre line (250).
    let b = Rect::new(229.0, 0.0, 269.0, 40.0);
    let s = snap_box(&ed.doc, b, &OBJ, &none());
    assert_eq!((s.dx, s.guide_x), (1.0, Some(250.0)));
    // Applying the adjustment lands exactly on the guide.
    let moved = b + kurbo::Vec2::new(s.dx, s.dy);
    assert_eq!((moved.x0 + moved.x1) * 0.5, 250.0);
}

#[test]
fn box_snaps_both_axes_independently() {
    let mut ed = Editor::new();
    square(&mut ed, 0.0, 0.0, 100.0);
    let cfg = SnapConfig {
        grid: Some(50.0),
        objects: true,
        tol: 3.0,
        region: None,
    };
    let b = Rect::new(101.0, 48.0, 141.0, 88.0); // left edge 1 right of 100, top 2 above... y0=48 -> 50
    let s = snap_box(&ed.doc, b, &cfg, &none());
    assert_eq!((s.dx, s.dy), (-1.0, 2.0));
    assert_eq!((s.guide_x, s.guide_y), (Some(100.0), Some(50.0)));
}

#[test]
fn effective_grid_doubles_until_lines_are_far_enough_apart() {
    assert_eq!(effective_grid(10.0, 1.0, 8.0), 10.0);
    assert_eq!(
        effective_grid(10.0, 0.5, 8.0),
        20.0,
        "5 px apart is too tight"
    );
    assert_eq!(effective_grid(10.0, 0.1, 8.0), 80.0);
    assert_eq!(
        effective_grid(10.0, 0.0, 8.0),
        10.0,
        "no scale: leave it alone"
    );
    assert!(
        effective_grid(0.0, 1.0, 8.0) > 0.0,
        "a zero size never loops forever"
    );
}

#[test]
fn many_objects_only_the_nearby_ones_matter() {
    let mut ed = Editor::new();
    for i in 0..500 {
        square(
            &mut ed,
            (i % 25) as f64 * 40.0,
            (i / 25) as f64 * 40.0,
            30.0,
        );
    }
    // x = 400 is the left edge of column 10 (and of every object in it).
    let s = snap_point(&ed.doc, pt(402.0, 5000.0), &OBJ, &none());
    assert_eq!((s.dx, s.guide_x), (-2.0, Some(400.0)));
    // Between columns (right edge of one at 390, left edge of the next at 400): nothing in range.
    let s = snap_point(&ed.doc, pt(395.0, 5000.0), &OBJ, &none());
    assert_eq!(s.guide_x, None);
}

#[test]
fn region_limits_which_objects_attract() {
    let mut ed = Editor::new();
    square(&mut ed, 100.0, 100.0, 50.0); // inside the region below
    square(&mut ed, 300.0, 900.0, 50.0); // its own column, but off screen
    let near = SnapConfig {
        grid: None,
        objects: true,
        tol: 4.0,
        region: Some(Rect::new(0.0, 0.0, 500.0, 500.0)),
    };
    // The visible square attracts, wherever on screen the point is.
    let s = snap_point(&ed.doc, pt(102.0, 400.0), &near, &none());
    assert_eq!((s.dx, s.guide_x), (-2.0, Some(100.0)));
    // The off-screen square (x = 300) does not.
    let s = snap_point(&ed.doc, pt(302.0, 400.0), &near, &none());
    assert_eq!(
        s.guide_x, None,
        "the square at y = 900 is outside the region"
    );
    // A point below the region cannot snap vertically to anything either.
    let s = snap_point(&ed.doc, pt(0.0, 905.0), &near, &none());
    assert_eq!(s.guide_y, None);
    // Without a region the off-screen square attracts.
    let all = SnapConfig {
        region: None,
        ..near
    };
    assert_eq!(
        snap_point(&ed.doc, pt(302.0, 400.0), &all, &none()).guide_x,
        Some(300.0)
    );
    assert_eq!(
        snap_point(&ed.doc, pt(0.0, 902.0), &all, &none()).guide_y,
        Some(900.0)
    );
}
