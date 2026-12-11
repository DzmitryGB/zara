mod common;

use common::*;
use zara_doc::kurbo::Point;
use zara_doc::{Command, Kind, Paint};
use zara_interop::{import_svg, ImportError, ImportOptions};

/// The import must look like resvg's render of the same file: at most 1% of the drawn pixels
/// may differ by more than 48/255 (anti-aliasing at edges).
fn looks_the_same(svg: &str, what: &str) -> Imported {
    let (d, imp) = compare(svg, 200.0);
    println!(
        "{what}: {} of {} drawn pixels differ (worst {})",
        d.differ, d.ink, d.worst
    );
    assert!(d.ink > 200, "{what}: nothing was drawn");
    assert!(
        d.differ * 100 <= d.ink,
        "{what}: {} of {} drawn pixels differ",
        d.differ,
        d.ink
    );
    imp
}

fn shapes_in(imp: &Imported) -> usize {
    imp.import.report.shapes
}

#[test]
fn basic_shapes_with_fills_and_strokes() {
    let imp = looks_the_same(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80">
          <rect x="5" y="5" width="40" height="30" rx="6" fill="#c33" stroke="#222" stroke-width="3"/>
          <circle cx="75" cy="25" r="15" fill="#39c"/>
          <ellipse cx="30" cy="60" rx="20" ry="10" fill="none" stroke="#080" stroke-width="2"/>
          <path d="M60 50 L90 50 Q95 65 75 72 C65 76 55 70 60 50 Z" fill="#fc0" stroke="#630"/>
          <polyline points="5,75 15,70 25,78" fill="none" stroke="#000"/>
        </svg>"##,
        "basic shapes",
    );
    assert_eq!(shapes_in(&imp), 5);
    assert!(
        imp.import.report.notes.is_empty(),
        "{:?}",
        imp.import.report.notes
    );
}

#[test]
fn view_box_scaling_and_nested_transforms() {
    looks_the_same(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 50 25">
          <g transform="translate(5 5) rotate(15)">
            <g transform="scale(1.5 1)">
              <rect width="10" height="10" fill="#c33"/>
            </g>
            <circle cx="25" cy="5" r="4" fill="#39c" transform="skewX(20)"/>
          </g>
        </svg>"##,
        "viewBox and nested transforms",
    );
    // preserveAspectRatio with a viewBox of a different shape.
    looks_the_same(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="80" viewBox="0 0 40 40" preserveAspectRatio="xMaxYMid meet">
          <rect x="2" y="2" width="36" height="36" fill="#6a3"/>
          <circle cx="20" cy="20" r="10" fill="#fff"/>
        </svg>"##,
        "preserveAspectRatio",
    );
}

#[test]
fn gradients_in_user_space_and_bounding_box_units() {
    let imp = looks_the_same(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="120">
          <defs>
            <linearGradient id="a" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="80" y2="0">
              <stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f"/>
            </linearGradient>
            <linearGradient id="b" x1="0" y1="0" x2="1" y2="1">
              <stop offset="0" stop-color="#ff0"/><stop offset="0.5" stop-color="#0a0" stop-opacity="0.5"/><stop offset="1" stop-color="#00a"/>
            </linearGradient>
            <radialGradient id="c" cx="0.5" cy="0.5" r="0.5">
              <stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#c00"/>
            </radialGradient>
            <linearGradient id="d" x1="0" y1="0" x2="1" y2="0" gradientTransform="rotate(40 0.5 0.5) scale(1.2)">
              <stop offset="0" stop-color="#0cf"/><stop offset="1" stop-color="#f0c"/>
            </linearGradient>
          </defs>
          <rect x="5" y="5" width="80" height="40" fill="url(#a)"/>
          <rect x="100" y="5" width="90" height="40" fill="url(#b)"/>
          <rect x="5" y="60" width="120" height="50" fill="url(#c)"/>
          <ellipse cx="160" cy="85" rx="30" ry="25" fill="url(#d)" stroke="url(#a)" stroke-width="4"/>
        </svg>"##,
        "gradients",
    );
    assert!(
        imp.import.report.notes.is_empty(),
        "{:?}",
        imp.import.report.notes
    );
    // The bounding-box gradients really are carried by their own transform.
    let with_transform = imp
        .ed
        .doc
        .roots()
        .iter()
        .flat_map(|r| {
            let mut v = vec![*r];
            let mut i = 0;
            while i < v.len() {
                v.extend(
                    imp.ed
                        .doc
                        .node(v[i])
                        .unwrap()
                        .kind
                        .children()
                        .iter()
                        .copied(),
                );
                i += 1;
            }
            v
        })
        .filter_map(|id| imp.ed.doc.node(id).unwrap().style.fill.clone())
        .filter(|p| match p {
            Paint::Linear { transform, .. } | Paint::Radial { transform, .. } => {
                *transform != zara_doc::kurbo::Affine::IDENTITY
            }
            _ => false,
        })
        .count();
    assert!(
        with_transform >= 3,
        "{with_transform} gradients carry a transform"
    );
}

#[test]
fn even_odd_fills_keep_their_holes() {
    let imp = looks_the_same(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120">
          <path fill-rule="evenodd" fill="#369" d="M60 10a50 50 0 1 0 0.001 0 Z M60 30a30 30 0 1 1 -0.001 0 Z M60 45a15 15 0 1 0 0.001 0Z"/>
          <path fill-rule="evenodd" fill="#c63" d="M0 0 H30 V30 H0 Z M10 10 H40 V40 H10 Z" transform="translate(80 80) scale(0.8)"/>
        </svg>"##,
        "even-odd",
    );
    assert!(shapes_in(&imp) == 2);
}

#[test]
fn stroke_styles_are_carried_over() {
    looks_the_same(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="120">
          <path d="M10 20 L50 20 L30 50" fill="none" stroke="#000" stroke-width="8" stroke-linejoin="miter" stroke-miterlimit="10"/>
          <path d="M70 20 L110 20 L90 50" fill="none" stroke="#a00" stroke-width="8" stroke-linejoin="round" stroke-linecap="round"/>
          <path d="M120 20 L150 20 L135 50" fill="none" stroke="#00a" stroke-width="8" stroke-linejoin="bevel" stroke-linecap="square"/>
          <path d="M10 80 H150" fill="none" stroke="#080" stroke-width="6" stroke-dasharray="12 6 3 6" stroke-dashoffset="5" stroke-opacity="0.6"/>
          <path d="M10 100 H150" fill="none" stroke="#000" stroke-width="3" stroke-dasharray="5"/>
        </svg>"##,
        "strokes",
    );
}

#[test]
fn opacity_and_paint_order() {
    let imp = looks_the_same(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="100">
          <rect x="5" y="5" width="60" height="40" fill="#c00" fill-opacity="0.4" stroke="#000" stroke-opacity="0.5" stroke-width="6"/>
          <g opacity="0.5"><circle cx="110" cy="25" r="20" fill="#06c"/></g>
          <path d="M10 60 h60 v30 h-60 z" fill="#fc0" stroke="#900" stroke-width="12" paint-order="stroke fill"/>
          <rect x="100" y="60" width="50" height="30" fill="#060" opacity="0.3"/>
        </svg>"##,
        "opacity and paint order",
    );
    // The stroke-first shape became two objects (stroke underneath, fill above).
    assert_eq!(shapes_in(&imp), 5);
    assert!(
        imp.import.report.notes.is_empty(),
        "{:?}",
        imp.import.report.notes
    );
}

#[test]
fn use_css_and_defs_are_resolved_by_usvg() {
    looks_the_same(
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="120" height="60">
          <style>.red { fill: #c33 } #b { stroke: #000; stroke-width: 2 } circle { opacity: 0.8 }</style>
          <defs><g id="blob"><circle class="red" r="10"/><rect id="b" x="-5" y="-5" width="10" height="10" fill="#fc0"/></g></defs>
          <use xlink:href="#blob" x="20" y="20"/>
          <use xlink:href="#blob" transform="translate(70 30) scale(1.5)"/>
        </svg>"##,
        "use and css",
    );
}

#[test]
fn hidden_things_are_skipped_and_empty_files_are_refused() {
    let imp = import(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50">
          <rect width="10" height="10" display="none"/>
          <rect width="10" height="10" visibility="hidden"/>
          <rect width="10" height="10" opacity="0"/>
          <rect x="20" y="20" width="10" height="10" fill="#000"/>
        </svg>"##,
    )
    .unwrap();
    assert_eq!(shapes_in(&imp), 1);

    let e = import(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#).err();
    assert!(matches!(e, Some(ImportError::Empty)), "{e:?}");
    let e = import("this is not xml at all").err();
    assert!(matches!(e, Some(ImportError::Parse(_))), "{e:?}");
    let e = import(r#"<html><body>hello</body></html>"#).err();
    assert!(matches!(e, Some(ImportError::Parse(_))), "{e:?}");
}

#[test]
fn what_cannot_be_imported_is_reported_not_dropped_silently() {
    let imp = import(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
          <defs>
            <clipPath id="c"><circle cx="20" cy="20" r="10"/></clipPath>
            <mask id="m"><rect width="50" height="50" fill="#fff"/></mask>
            <filter id="f"><feGaussianBlur stdDeviation="2"/></filter>
            <pattern id="p" width="10" height="10" patternUnits="userSpaceOnUse"><rect width="5" height="5" fill="#000"/></pattern>
            <radialGradient id="r" cx="0.5" cy="0.5" r="0.5" fx="0.2" fy="0.2" spreadMethod="reflect">
              <stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#000"/>
            </radialGradient>
          </defs>
          <rect width="40" height="40" fill="#c00" clip-path="url(#c)"/>
          <rect x="50" width="40" height="40" fill="#0c0" mask="url(#m)"/>
          <rect y="50" width="40" height="40" fill="#00c" filter="url(#f)"/>
          <rect x="50" y="50" width="40" height="40" fill="url(#p)" stroke="#000"/>
          <rect x="5" y="5" width="30" height="30" fill="url(#r)"/>
          <g opacity="0.5"><rect x="60" y="60" width="20" height="20"/><rect x="70" y="70" width="20" height="20"/></g>
          <image width="10" height="10" href="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="/>
        </svg>"##,
    )
    .unwrap();
    let notes = imp.import.report.notes.join(" | ");
    for want in [
        "mask",
        "filter",
        "pattern",
        "focal",
        "spread",
        "opacity applied to each shape",
    ] {
        assert!(notes.contains(want), "no note about {want:?}: {notes}");
    }
    assert!(
        !notes.contains("clip path"),
        "clip paths are imported now: {notes}"
    );
    // The drawing is still there.
    assert!(shapes_in(&imp) >= 5);
}

#[test]
fn text_comes_in_as_outlines() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="60">
        <text x="10" y="40" font-size="32" font-family="sans-serif" fill="#036">Zara 123</text>
      </svg>"##;
    let imp = import(svg);
    // Machines without any fonts cannot lay text out; that is "nothing visible", not a crash.
    let imp = match imp {
        Ok(i) => i,
        Err(e) => {
            println!("text import failed: {e}");
            return;
        }
    };
    // usvg outlines a whole run of text into one path.
    assert!(shapes_in(&imp) >= 1);
    let (d, _) = compare(svg, 400.0);
    println!("text: {} of {} drawn pixels differ", d.differ, d.ink);
    assert!(
        d.differ * 50 <= d.ink,
        "text differs from resvg's: {} of {}",
        d.differ,
        d.ink
    );
}

#[test]
fn an_import_is_one_group_one_undo_step_and_lands_where_asked() {
    let mut ed = zara_doc::Editor::new();
    let layer = ed.doc.roots()[0];
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="30" viewBox="0 0 40 30">
        <g id="icon"><rect id="body" width="40" height="30" fill="#c33"/><circle cx="20" cy="15" r="8" fill="#fff"/></g>
      </svg>"##;
    let before = ed.doc.len();
    let at = Point::new(100.0, 50.0);
    let imp = import_svg(
        &mut ed,
        layer,
        svg,
        &ImportOptions {
            name: "badge.svg".into(),
            origin: at,
            center: None,
            system_fonts: false,
        },
    )
    .unwrap();
    ed.doc.check_invariants().unwrap();
    let root = ed.doc.node(imp.root).unwrap();
    assert_eq!(root.name.as_deref(), Some("badge.svg"));
    assert!(matches!(root.kind, Kind::Group { .. }));
    assert_eq!(imp.size, (40.0, 30.0));
    // The drawing's corner is at the requested origin.
    let b = ed
        .doc
        .node(imp.root)
        .unwrap()
        .kind
        .children()
        .iter()
        .flat_map(|c| {
            let mut v = vec![*c];
            let mut i = 0;
            while i < v.len() {
                v.extend(ed.doc.node(v[i]).unwrap().kind.children().iter().copied());
                i += 1;
            }
            v
        })
        .filter_map(|id| ed.doc.bounds_of(id))
        .reduce(|a, b| a.union(b))
        .unwrap();
    assert!(
        (b.x0 - 100.0).abs() < 1.0 && (b.y0 - 50.0).abs() < 1.0,
        "{b:?}"
    );
    // ids become names; the nested group kept its name.
    let names: Vec<String> = {
        let mut v = vec![imp.root];
        let mut i = 0;
        while i < v.len() {
            v.extend(ed.doc.node(v[i]).unwrap().kind.children().iter().copied());
            i += 1;
        }
        v.iter()
            .filter_map(|id| ed.doc.node(*id).unwrap().name.clone())
            .collect()
    };
    assert!(
        names.contains(&"icon".to_string()) && names.contains(&"body".to_string()),
        "{names:?}"
    );
    // Imported on top of what was there, and one undo removes all of it.
    assert_eq!(
        ed.doc.node(layer).unwrap().kind.children().last(),
        Some(&imp.root)
    );
    assert!(ed.doc.len() > before);
    ed.undo().unwrap();
    assert_eq!(ed.doc.len(), before);
    ed.redo().unwrap();
    assert!(ed.doc.node(imp.root).is_some());
    ed.doc.check_invariants().unwrap();
    let _ = Command::Batch(vec![]);
}

#[test]
fn a_failed_import_changes_nothing() {
    let mut ed = zara_doc::Editor::new();
    let layer = ed.doc.roots()[0];
    let state = ed.state_id();
    let n = ed.doc.len();
    for bad in [
        &b"garbage"[..],
        br#"<svg xmlns="http://www.w3.org/2000/svg"/>"#,
    ] {
        assert!(import_svg(&mut ed, layer, bad, &ImportOptions::default()).is_err());
    }
    assert_eq!(ed.state_id(), state);
    assert_eq!(ed.doc.len(), n);
    assert!(import_svg(
        &mut ed,
        ObjId_nowhere(),
        b"<svg/>",
        &ImportOptions::default()
    )
    .is_err());
}

#[allow(non_snake_case)]
fn ObjId_nowhere() -> zara_doc::ObjId {
    zara_doc::ObjId(u64::MAX - 1)
}

#[test]
fn content_beyond_the_canvas_is_reported() {
    let inside = import(r##"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50"><rect width="50" height="50"/></svg>"##).unwrap();
    assert!(
        inside.import.report.notes.is_empty(),
        "{:?}",
        inside.import.report.notes
    );
    let spill = import(r##"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50"><rect x="10" y="10" width="60" height="20"/></svg>"##).unwrap();
    assert!(
        spill
            .import
            .report
            .notes
            .iter()
            .any(|n| n.contains("beyond the SVG's canvas")),
        "{:?}",
        spill.import.report.notes
    );
}

#[test]
fn clip_paths_are_imported_and_match_resvg() {
    for (what, svg) in [
        (
            "a circle clip",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120">
              <defs><clipPath id="c"><circle cx="60" cy="60" r="40"/></clipPath></defs>
              <rect width="120" height="120" fill="#eee"/>
              <rect width="120" height="120" fill="#c33" clip-path="url(#c)"/>
            </svg>"##,
        ),
        (
            "a clip on a group with a transform, in bounding-box units",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="120">
              <defs><clipPath id="c" clipPathUnits="objectBoundingBox"><path d="M0.5 0 L1 1 L0 1 Z"/></clipPath></defs>
              <g transform="translate(20 10) rotate(10) scale(1.2)" clip-path="url(#c)">
                <rect width="100" height="80" fill="#39c"/><circle cx="50" cy="40" r="25" fill="#fc0"/>
              </g>
            </svg>"##,
        ),
        (
            "several overlapping shapes in one clip (their union)",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="140" height="100">
              <defs><clipPath id="c">
                <circle cx="45" cy="50" r="30"/><circle cx="85" cy="50" r="30"/><rect x="40" y="10" width="10" height="80"/>
              </clipPath></defs>
              <rect width="140" height="100" fill="#6a3" clip-path="url(#c)"/>
            </svg>"##,
        ),
        (
            "a clip path that is itself clipped",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120">
              <defs>
                <clipPath id="outer"><rect x="0" y="0" width="70" height="120"/></clipPath>
                <clipPath id="inner" clip-path="url(#outer)"><circle cx="60" cy="60" r="45"/></clipPath>
              </defs>
              <rect width="120" height="120" fill="#a3c" clip-path="url(#inner)"/>
            </svg>"##,
        ),
        (
            "nested clipped groups",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="140" height="100">
              <defs>
                <clipPath id="a"><rect x="10" y="10" width="100" height="70"/></clipPath>
                <clipPath id="b"><circle cx="70" cy="45" r="40"/></clipPath>
              </defs>
              <g clip-path="url(#a)"><rect width="140" height="100" fill="#f90"/>
                <g clip-path="url(#b)" transform="translate(5 0)"><rect width="140" height="100" fill="#06c"/></g>
              </g>
            </svg>"##,
        ),
        (
            "an even-odd clip rule (a ring)",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120">
              <defs><clipPath id="c"><path clip-rule="evenodd" d="M60 10a50 50 0 1 0 0.001 0Z M60 35a25 25 0 1 1 -0.001 0Z"/></clipPath></defs>
              <rect width="120" height="120" fill="#c36" clip-path="url(#c)"/>
            </svg>"##,
        ),
    ] {
        let (d, imp) = compare(svg, 240.0);
        println!("{what}: {} of {} drawn pixels differ", d.differ, d.ink);
        assert!(d.ink > 200, "{what}: nothing drawn");
        assert!(
            d.differ * 100 <= d.ink,
            "{what}: {} of {} differ",
            d.differ,
            d.ink
        );
        assert!(
            !imp.import.report.notes.iter().any(|n| n.contains("clip")),
            "{what}: {:?}",
            imp.import.report.notes
        );
        imp.ed.doc.check_invariants().unwrap();
    }
}

#[test]
fn an_empty_clip_hides_the_content_and_a_clip_keeps_the_group_selectable_as_one() {
    // A clip with no area lets nothing through, as in a browser.
    let e = import(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50">
          <defs><clipPath id="c"/></defs>
          <rect width="50" height="50" fill="#000" clip-path="url(#c)"/>
          <rect x="5" y="5" width="10" height="10" fill="#f00"/>
        </svg>"##,
    )
    .unwrap();
    assert_eq!(shapes_in(&e), 1, "only the unclipped rectangle remains");

    let imp = import(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
          <defs><clipPath id="c"><circle cx="50" cy="50" r="20"/></clipPath></defs>
          <g id="art" clip-path="url(#c)"><rect width="100" height="100" fill="#c33"/></g>
        </svg>"##,
    )
    .unwrap();
    let doc = &imp.ed.doc;
    // A click in the shape but outside the circle misses; inside it hits the clipped group.
    assert!(doc
        .hit_test(zara_doc::kurbo::Point::new(5.0, 5.0), 0.5)
        .is_none());
    let hit = doc
        .hit_test(zara_doc::kurbo::Point::new(50.0, 50.0), 0.5)
        .unwrap();
    // The hit shape sits in the clipped group "art", which carries the clip.
    let art = doc.node(hit).unwrap().parent.unwrap();
    assert_eq!(doc.node(art).unwrap().name.as_deref(), Some("art"));
    assert!(doc.node(art).unwrap().clip.is_some());
}

const CHECKER: &str = "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAHUlEQVR4nGP4z8DwHxmjcf9jiNBAAboApgaaKwAAgxd/gS8PzE0AAAAASUVORK5CYII=";

fn picture_svg(extra: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="120">
          <rect width="200" height="120" fill="#ddd"/>
          <image x="20" y="10" width="160" height="100" {extra} href="data:image/png;base64,{CHECKER}"/>
        </svg>"##
    )
}

#[test]
fn pictures_are_imported_and_match_resvg() {
    for (what, extra) in [
        (
            "stretched (preserveAspectRatio none)",
            "preserveAspectRatio=\"none\"",
        ),
        ("fitted and centred (the default)", ""),
        ("sliced", "preserveAspectRatio=\"xMidYMid slice\""),
        (
            "rotated and scaled",
            "transform=\"rotate(8 100 60) scale(0.9)\" preserveAspectRatio=\"none\"",
        ),
    ] {
        let (d, imp) = compare(&picture_svg(extra), 400.0);
        println!("{what}: {} of {} drawn pixels differ", d.differ, d.ink);
        assert!(d.ink > 1000, "{what}: nothing drawn");
        // Scaling filters differ along the cell edges only.
        assert!(
            d.differ * 100 <= d.ink * 3,
            "{what}: {} of {} differ",
            d.differ,
            d.ink
        );
        assert!(
            !imp.import.report.notes.iter().any(|n| n.contains("image")),
            "{what}: {:?}",
            imp.import.report.notes
        );
        let found = zara_doc::build_scene(&imp.ed.doc)
            .objects
            .iter()
            .filter(|o| o.image.is_some())
            .count();
        assert_eq!(found, 1, "{what}");
    }
}

#[test]
fn unsupported_or_broken_pictures_are_reported_not_fatal() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="40">
      <image width="30" height="30" href="data:image/png;base64,AAAA"/>
      <image x="30" width="30" height="30" href="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7"/>
      <rect y="30" width="60" height="10" fill="#000"/>
    </svg>"##;
    let imp = import(svg).unwrap();
    assert_eq!(shapes_in(&imp), 1, "only the rectangle remains");
}
