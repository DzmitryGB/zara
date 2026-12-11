use kurbo::{Affine, BezPath, Point};
use resvg::{tiny_skia, usvg};
use zara_doc::svg::to_svg;
use zara_doc::*;
use zara_render::{Generation, Renderer, TileBuf, TileKey, TileRequest, VelloCpuRenderer};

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

fn shape(ed: &mut Editor, parent: ObjId, kind: Kind, t: Affine, style: Style) -> ObjId {
    let id = ed.doc.alloc_id();
    add(
        ed,
        parent,
        Node::new(id, kind).with_transform(t).with_style(style),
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

fn filled(c: [u8; 4]) -> Style {
    Style {
        fill: Some(Paint::Solid(c)),
        stroke: None,
        ..Default::default()
    }
}

fn rect(w: f64, h: f64) -> Kind {
    Kind::Rect { w, h, radius: 0.0 }
}

fn parse(svg: &str) -> usvg::Tree {
    usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default())
        .unwrap_or_else(|e| panic!("exported SVG does not parse: {e}\n{svg}"))
}

#[test]
fn an_empty_document_is_a_valid_blank_canvas() {
    let ed = Editor::new();
    let svg = to_svg(&ed.doc);
    assert!(svg.contains("viewBox=\"0 0 100 100\""), "{svg}");
    let t = parse(&svg);
    assert_eq!((t.size().width(), t.size().height()), (100.0, 100.0));
}

#[test]
fn structure_is_readable_and_keeps_layers_groups_and_transforms() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    shape(
        &mut ed,
        l,
        rect(40.0, 20.0),
        Affine::translate((10.0, 5.0)),
        filled([255, 0, 0, 255]),
    );
    let g = group(
        &mut ed,
        l,
        Affine::rotate(0.5) * Affine::translate((50.0, 50.0)),
    );
    shape(
        &mut ed,
        g,
        Kind::Ellipse { rx: 20.0, ry: 10.0 },
        Affine::IDENTITY,
        filled([0, 128, 0, 255]),
    );
    shape(
        &mut ed,
        g,
        Kind::Ellipse { rx: 7.0, ry: 7.0 },
        Affine::scale_non_uniform(2.0, 3.0),
        filled([0, 0, 255, 255]),
    );
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((30.0, 0.0));
    p.quad_to((40.0, 10.0), (30.0, 20.0));
    p.curve_to((20.0, 30.0), (10.0, 30.0), (0.0, 20.0));
    p.close_path();
    shape(
        &mut ed,
        l,
        Kind::Path(p),
        Affine::IDENTITY,
        filled([9, 9, 9, 255]),
    );

    let svg = to_svg(&ed.doc);
    insta_lines(
        &svg,
        &[
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
            "<g id=\"Layer-1\" inkscape:groupmode=\"layer\" inkscape:label=\"Layer 1\">",
            "<rect width=\"40\" height=\"20\" transform=\"translate(10 5)\" fill=\"#ff0000\"/>",
            "<ellipse rx=\"20\" ry=\"10\" fill=\"#008000\"/>",
            "<path d=\"M0 0 L30 0 Q40 10 30 20 C20 30 10 30 0 20 Z\" fill=\"#090909\"/>",
        ],
    );
    assert!(
        svg.contains("<g transform=\"matrix("),
        "rotation is a matrix: {svg}"
    );
    assert!(
        svg.contains("<ellipse rx=\"7\" ry=\"7\"")
            || svg.contains("<circle r=\"7\" transform=\"scale(2 3)\""),
        "{svg}"
    );
    parse(&svg);
}

/// Every wanted line appears, in order, ignoring indentation.
fn insta_lines(svg: &str, wanted: &[&str]) {
    let lines: Vec<&str> = svg.lines().map(str::trim).collect();
    let mut at = 0;
    for w in wanted {
        let found = lines[at..]
            .iter()
            .position(|l| l.starts_with(w) || l == w)
            .unwrap_or_else(|| panic!("missing or out of order: {w}\n{svg}"));
        at += found + 1;
    }
}

#[test]
fn hidden_things_and_empty_groups_are_left_out() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let shown = shape(
        &mut ed,
        l,
        rect(10.0, 10.0),
        Affine::IDENTITY,
        filled([1, 2, 3, 255]),
    );
    let hidden = shape(
        &mut ed,
        l,
        rect(10.0, 10.0),
        Affine::translate((50.0, 0.0)),
        filled([4, 5, 6, 255]),
    );
    group(&mut ed, l, Affine::IDENTITY);
    let g2 = group(&mut ed, l, Affine::IDENTITY);
    let inner = shape(
        &mut ed,
        g2,
        rect(5.0, 5.0),
        Affine::translate((90.0, 90.0)),
        filled([7, 8, 9, 255]),
    );
    ed.exec(Command::SetVisible {
        id: hidden,
        visible: false,
    })
    .unwrap();
    ed.exec(Command::SetVisible {
        id: inner,
        visible: false,
    })
    .unwrap();
    let _ = shown;
    let svg = to_svg(&ed.doc);
    assert!(svg.contains("#010203"));
    assert!(
        !svg.contains("#040506") && !svg.contains("#070809"),
        "{svg}"
    );
    assert_eq!(svg.matches("<g").count(), 1, "only the layer: {svg}");
    // The canvas covers only what is drawn.
    assert!(svg.contains("viewBox=\"0 0 10 10\""), "{svg}");
}

#[test]
fn style_attributes_cover_strokes_opacity_and_dashes() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let st = Stroke {
        paint: Paint::Solid([10, 20, 30, 128]),
        width: 3.5,
        join: Join::Round,
        cap: Cap::Square,
        miter_limit: 4.0,
        dash: Some(Dash {
            pattern: vec![4.0, 2.0],
            offset: 1.5,
        }),
    };
    shape(
        &mut ed,
        l,
        rect(50.0, 50.0),
        Affine::translate((10.0, 10.0)),
        Style {
            fill: None,
            stroke: Some(st),
            ..Default::default()
        },
    );
    let mut miter = Stroke::solid([0, 0, 0, 255], 2.0);
    miter.miter_limit = 10.0;
    shape(
        &mut ed,
        l,
        rect(5.0, 5.0),
        Affine::translate((100.0, 10.0)),
        Style {
            fill: Some(Paint::Solid([255, 255, 255, 51])),
            stroke: Some(miter),
            ..Default::default()
        },
    );
    let svg = to_svg(&ed.doc);
    for want in [
        "fill=\"none\"",
        "stroke=\"#0a141e\"",
        "stroke-opacity=\"0.502\"",
        "stroke-width=\"3.5\"",
        "stroke-linejoin=\"round\"",
        "stroke-linecap=\"square\"",
        "stroke-dasharray=\"4 2\"",
        "stroke-dashoffset=\"1.5\"",
        "fill-opacity=\"0.2\"",
        "stroke-miterlimit=\"10\"",
    ] {
        assert!(svg.contains(want), "missing {want}\n{svg}");
    }
    assert!(
        !svg.contains("stroke-linejoin=\"miter\"") && !svg.contains("stroke-miterlimit=\"4\""),
        "defaults are omitted"
    );
    parse(&svg);
}

#[test]
fn identical_gradients_are_defined_once() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let lin = |a: [u8; 4]| Paint::Linear {
        transform: Affine::IDENTITY,
        p0: Point::new(0.0, 0.0),
        p1: Point::new(40.0, 0.0),
        stops: vec![
            GradientStop {
                offset: 0.0,
                color: a,
            },
            GradientStop {
                offset: 1.0,
                color: [0, 0, 255, 0],
            },
        ],
    };
    for i in 0..3 {
        shape(
            &mut ed,
            l,
            rect(40.0, 40.0),
            Affine::translate((i as f64 * 50.0, 0.0)),
            Style {
                fill: Some(lin([255, 0, 0, 255])),
                stroke: None,
                ..Default::default()
            },
        );
    }
    shape(
        &mut ed,
        l,
        rect(40.0, 40.0),
        Affine::translate((0.0, 60.0)),
        Style {
            fill: Some(lin([0, 255, 0, 255])),
            stroke: None,
            ..Default::default()
        },
    );
    shape(
        &mut ed,
        l,
        Kind::Ellipse { rx: 20.0, ry: 20.0 },
        Affine::translate((100.0, 80.0)),
        Style {
            fill: Some(Paint::Radial {
                transform: Affine::IDENTITY,
                center: Point::new(0.0, 0.0),
                radius: 20.0,
                stops: vec![
                    GradientStop {
                        offset: 0.0,
                        color: [255, 255, 255, 255],
                    },
                    GradientStop {
                        offset: 1.0,
                        color: [0, 0, 0, 255],
                    },
                ],
            }),
            stroke: None,
            ..Default::default()
        },
    );
    let svg = to_svg(&ed.doc);
    assert_eq!(svg.matches("<linearGradient").count(), 2, "{svg}");
    assert_eq!(svg.matches("<radialGradient").count(), 1, "{svg}");
    assert_eq!(svg.matches("fill=\"url(#gradient-1)\"").count(), 3, "{svg}");
    assert!(svg.contains("stop-opacity=\"0\""), "{svg}");
    parse(&svg);
}

#[test]
fn names_become_safe_unique_ids_and_text_is_escaped() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    ed.exec(Command::SetName {
        id: l,
        name: Some("A & B <1> \"x\"".into()),
    })
    .unwrap();
    for _ in 0..2 {
        let id = ed.doc.alloc_id();
        let mut n = Node::new(id, rect(5.0, 5.0)).with_style(filled([0, 0, 0, 255]));
        n.name = Some("9 lives".into());
        add(&mut ed, l, n);
    }
    let svg = to_svg(&ed.doc);
    assert!(
        svg.contains("inkscape:label=\"A &amp; B &lt;1&gt; &quot;x&quot;\""),
        "{svg}"
    );
    assert!(svg.contains("id=\"A-B-1-x\""), "{svg}");
    assert!(
        svg.contains("id=\"shape-9-lives\"") && svg.contains("id=\"shape-9-lives-2\""),
        "{svg}"
    );
    parse(&svg);
}

#[test]
fn numbers_are_short_and_never_odd() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    shape(
        &mut ed,
        l,
        rect(10.123456789, 1e-9),
        Affine::translate((-1e-9, 2.50000001)),
        filled([0, 0, 0, 255]),
    );
    let svg = to_svg(&ed.doc);
    assert!(
        svg.contains("width=\"10.1235\" height=\"0\"") && svg.contains("translate(0 2.5)"),
        "{svg}"
    );
    for bad in ["-0\"", "-0 ", "e-", "NaN", "inf"] {
        assert!(!svg.contains(bad), "{bad} in {svg}");
    }
}

/// Render the document with our renderer and the exported SVG with resvg, and compare.
fn compare(ed: &Editor, label: &str) {
    compare_svg(ed, &to_svg(&ed.doc), label);
}

/// Assert that `svg` renders like the document does (at most 1% of the drawn pixels differ).
fn compare_svg(ed: &Editor, svg: &str, label: &str) {
    let tree = parse(svg);

    let scene = build_scene(&ed.doc);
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

    // The SVG's viewBox starts at the content corner; put it back where it came from.
    let vb = svg
        .split("viewBox=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap();
    let v: Vec<f32> = vb.split(' ').map(|n| n.parse().unwrap()).collect();
    let mut pix = tiny_skia::Pixmap::new(256, 256).unwrap();
    pix.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_translate(v[0], v[1]),
        &mut pix.as_mut(),
    );

    let (mut differ, mut ink) = (0usize, 0usize);
    let mut worst = 0u8;
    for i in 0..256 * 256 {
        let ours = &buf.rgba[i * 4..i * 4 + 4];
        let theirs = &pix.data()[i * 4..i * 4 + 4];
        let d = (0..3).map(|c| ours[c].abs_diff(theirs[c])).max().unwrap();
        worst = worst.max(d);
        if ours[..3] != [255, 255, 255] || theirs[..3] != [255, 255, 255] {
            ink += 1;
        }
        if d > 48 {
            differ += 1;
        }
    }
    println!("{label}: {differ} of {ink} drawn pixels differ by more than 48 (worst channel diff {worst})");
    assert!(ink > 500, "{label}: the picture should not be empty");
    assert!(
        differ * 100 <= ink,
        "{label}: {differ} of {ink} drawn pixels differ; the exported SVG does not look like the document"
    );
}

#[test]
fn exported_svg_renders_like_the_document() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    // Solid fills with a stroke, a rounded rectangle, an ellipse and a path.
    shape(
        &mut ed,
        l,
        Kind::Rect {
            w: 70.0,
            h: 40.0,
            radius: 8.0,
        },
        Affine::translate((10.0, 10.0)),
        Style {
            fill: Some(Paint::Solid([220, 60, 40, 255])),
            stroke: Some(Stroke::solid([20, 20, 20, 255], 4.0)),
            ..Default::default()
        },
    );
    shape(
        &mut ed,
        l,
        Kind::Ellipse { rx: 35.0, ry: 20.0 },
        Affine::translate((150.0, 35.0)),
        filled([40, 120, 220, 255]),
    );
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.curve_to((30.0, -30.0), (60.0, 30.0), (90.0, 0.0));
    p.line_to((90.0, 40.0));
    p.quad_to((45.0, 70.0), (0.0, 40.0));
    p.close_path();
    shape(
        &mut ed,
        l,
        Kind::Path(p),
        Affine::translate((15.0, 100.0)),
        Style {
            fill: Some(Paint::Solid([30, 160, 80, 255])),
            stroke: Some(Stroke::solid([0, 60, 20, 255], 3.0)),
            ..Default::default()
        },
    );
    compare(&ed, "solid shapes");

    // Gradients, in a rotated, scaled group, with transparency and a dashed stroke.
    let g = group(
        &mut ed,
        l,
        Affine::translate((170.0, 140.0)) * Affine::rotate(0.3) * Affine::scale(0.8),
    );
    shape(
        &mut ed,
        g,
        Kind::Rect {
            w: 60.0,
            h: 60.0,
            radius: 0.0,
        },
        Affine::translate((-30.0, -30.0)),
        Style {
            fill: Some(Paint::Linear {
                transform: Affine::IDENTITY,
                p0: Point::new(0.0, 0.0),
                p1: Point::new(60.0, 60.0),
                stops: vec![
                    GradientStop {
                        offset: 0.0,
                        color: [255, 220, 0, 255],
                    },
                    GradientStop {
                        offset: 1.0,
                        color: [200, 0, 120, 255],
                    },
                ],
            }),
            stroke: Some(Stroke {
                paint: Paint::Solid([0, 0, 0, 200]),
                width: 3.0,
                join: Join::Round,
                cap: Cap::Round,
                miter_limit: 4.0,
                dash: Some(Dash {
                    pattern: vec![8.0, 5.0],
                    offset: 2.0,
                }),
            }),
            ..Default::default()
        },
    );
    shape(
        &mut ed,
        g,
        Kind::Ellipse { rx: 20.0, ry: 20.0 },
        Affine::IDENTITY,
        Style {
            fill: Some(Paint::Radial {
                transform: Affine::IDENTITY,
                center: Point::new(-5.0, -5.0),
                radius: 22.0,
                stops: vec![
                    GradientStop {
                        offset: 0.0,
                        color: [255, 255, 255, 230],
                    },
                    GradientStop {
                        offset: 1.0,
                        color: [0, 0, 120, 120],
                    },
                ],
            }),
            stroke: None,
            ..Default::default()
        },
    );
    compare(&ed, "gradients, transforms, dashes");

    // Gradients carrying their own transform: a skewed, non-uniformly scaled linear gradient
    // and an elliptical radial one (what bounding-box units and gradientTransform become).
    let l2 = ed.doc.roots()[0];
    shape(
        &mut ed,
        l2,
        Kind::Rect {
            w: 90.0,
            h: 40.0,
            radius: 0.0,
        },
        Affine::translate((10.0, 200.0)),
        Style {
            fill: Some(Paint::Linear {
                p0: Point::new(0.0, 0.0),
                p1: Point::new(1.0, 1.0),
                transform: Affine::new([90.0, 0.0, 30.0, 40.0, 0.0, 0.0]),
                stops: vec![
                    GradientStop {
                        offset: 0.0,
                        color: [255, 255, 0, 255],
                    },
                    GradientStop {
                        offset: 0.5,
                        color: [0, 160, 0, 255],
                    },
                    GradientStop {
                        offset: 1.0,
                        color: [0, 0, 160, 255],
                    },
                ],
            }),
            stroke: None,
            ..Default::default()
        },
    );
    shape(
        &mut ed,
        l2,
        Kind::Rect {
            w: 120.0,
            h: 40.0,
            radius: 0.0,
        },
        Affine::translate((120.0, 200.0)),
        Style {
            fill: Some(Paint::Radial {
                center: Point::new(0.5, 0.5),
                radius: 0.5,
                transform: Affine::scale_non_uniform(120.0, 40.0),
                stops: vec![
                    GradientStop {
                        offset: 0.0,
                        color: [255, 255, 255, 255],
                    },
                    GradientStop {
                        offset: 1.0,
                        color: [200, 0, 0, 255],
                    },
                ],
            }),
            stroke: None,
            ..Default::default()
        },
    );
    compare(&ed, "gradients with their own transform");
}

// ---- transparency ----

fn faded(c: [u8; 4], stroke: Option<Stroke>, t: Transparency) -> Style {
    Style {
        fill: Some(Paint::Solid(c)),
        stroke,
        transparency: t,
    }
}

#[test]
fn flat_transparency_is_the_elements_opacity_and_none_writes_nothing() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    shape(
        &mut ed,
        l,
        rect(50.0, 50.0),
        Affine::IDENTITY,
        faded([200, 0, 0, 255], None, Transparency::Flat { value: 0.25 }),
    );
    shape(
        &mut ed,
        l,
        rect(50.0, 50.0),
        Affine::translate((60.0, 0.0)),
        faded([0, 0, 200, 255], None, Transparency::None),
    );
    shape(
        &mut ed,
        l,
        rect(50.0, 50.0),
        Affine::translate((120.0, 0.0)),
        faded([0, 200, 0, 255], None, Transparency::Flat { value: 0.0 }),
    );
    let svg = to_svg(&ed.doc);
    parse(&svg);
    assert_eq!(svg.matches("opacity=\"0.75\"").count(), 1, "{svg}");
    assert_eq!(
        svg.matches(" opacity=").count(),
        1,
        "only the see-through shape has one: {svg}"
    );
    assert!(!svg.contains("<mask"), "{svg}");
}

#[test]
fn a_gradient_becomes_one_shared_mask_with_an_explicit_extent() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    let fade = Transparency::Linear {
        start: 0.0,
        end: 0.8,
        angle: 0.0,
    };
    for i in 0..3 {
        shape(
            &mut ed,
            l,
            rect(50.0, 50.0),
            Affine::translate((i as f64 * 60.0, 0.0)),
            faded(
                [200, 0, 0, 255],
                Some(Stroke::solid([0, 0, 0, 255], 10.0)),
                fade,
            ),
        );
    }
    shape(
        &mut ed,
        l,
        Kind::Ellipse { rx: 25.0, ry: 25.0 },
        Affine::translate((200.0, 25.0)),
        faded(
            [0, 0, 200, 255],
            None,
            Transparency::Radial {
                start: 0.0,
                end: 1.0,
            },
        ),
    );
    let svg = to_svg(&ed.doc);
    parse(&svg);
    assert_eq!(
        svg.matches("<mask").count(),
        2,
        "one for the linear fade, one for the radial: {svg}"
    );
    assert_eq!(svg.matches("mask=\"url(#fade").count(), 4, "{svg}");
    assert!(svg.contains("maskUnits=\"userSpaceOnUse\""), "{svg}");
    // The stroke's reach (10 wide, miter limit 4) is inside the mask's extent: -42 to 92.
    assert!(
        svg.contains("x=\"-42\" y=\"-42\" width=\"134\" height=\"134\""),
        "{svg}"
    );
    // Opacity is the white gradient's own alpha, not a stop colour.
    assert!(svg.contains("stop-color=\"#ffffff\""), "{svg}");
    assert!(
        svg.contains("stop-opacity=\"0.8\"") || svg.contains("stop-opacity=\"0.2\""),
        "{svg}"
    );
}

#[test]
fn exported_transparency_renders_like_the_document() {
    // A stroke over a fill at half transparency (as one thing, so the fill does not show
    // through the stroke), a linear fade on a turned shape inside a scaled group, and a radial
    // one on a box that is not square.
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    shape(
        &mut ed,
        l,
        rect(70.0, 50.0),
        Affine::translate((10.0, 10.0)),
        faded(
            [220, 40, 40, 255],
            Some(Stroke::solid([10, 10, 10, 255], 12.0)),
            Transparency::Flat { value: 0.5 },
        ),
    );
    let g = group(
        &mut ed,
        l,
        Affine::translate((100.0, 10.0)) * Affine::scale(1.5),
    );
    shape(
        &mut ed,
        g,
        rect(60.0, 30.0),
        Affine::translate((30.0, 0.0)) * Affine::rotate(0.5),
        faded(
            [30, 90, 220, 255],
            None,
            Transparency::Linear {
                start: 0.0,
                end: 1.0,
                angle: 20.0,
            },
        ),
    );
    shape(
        &mut ed,
        l,
        Kind::Ellipse { rx: 60.0, ry: 25.0 },
        Affine::translate((70.0, 130.0)),
        faded(
            [40, 170, 60, 255],
            Some(Stroke::solid([0, 60, 0, 255], 6.0)),
            Transparency::Radial {
                start: 0.0,
                end: 0.9,
            },
        ),
    );
    compare(&ed, "transparency");
}

/// The comparison above only means something if it can fail: an export with its transparency
/// taken out must not pass for the document that has it.
#[test]
#[should_panic(expected = "does not look like the document")]
fn the_comparison_notices_when_transparency_is_missing() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    shape(
        &mut ed,
        l,
        rect(120.0, 90.0),
        Affine::translate((20.0, 20.0)),
        faded([200, 20, 20, 255], None, Transparency::Flat { value: 0.6 }),
    );
    shape(
        &mut ed,
        l,
        rect(120.0, 90.0),
        Affine::translate((100.0, 80.0)),
        faded(
            [20, 20, 200, 255],
            None,
            Transparency::Linear {
                start: 0.0,
                end: 1.0,
                angle: 0.0,
            },
        ),
    );
    let svg = to_svg(&ed.doc);
    assert!(
        svg.contains(" opacity=") && svg.contains(" mask="),
        "setup: {svg}"
    );
    let stripped = svg
        .lines()
        .map(|line| {
            let mut l = line.to_string();
            for attr in [" opacity=\"", " mask=\""] {
                // Only the shape elements carry these; the <mask> element does not.
                if !l.contains("<mask") {
                    if let Some(i) = l.find(attr) {
                        let j = l[i + attr.len()..].find('"').unwrap() + i + attr.len() + 1;
                        l.replace_range(i..j, "");
                    }
                }
            }
            l
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !stripped.contains(" opacity=") && !stripped.contains(" mask="),
        "setup: {stripped}"
    );
    compare_svg(&ed, &stripped, "stripped");
}
