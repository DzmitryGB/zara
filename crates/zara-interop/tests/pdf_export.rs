//! PDF export checks. Rasterising uses poppler's `pdftoppm` / `pdfinfo` as an independent
//! reader; if they are not installed the tests that need them say so and pass.

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::*;
use zara_doc::kurbo::Rect;
use zara_interop::{export_pdf, PdfError, PdfOptions};

fn have(tool: &str) -> bool {
    Command::new(tool).arg("-v").output().is_ok()
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("zara-pdf-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// Rasterise page 1 of a PDF at `dpi`: (w, h, RGBA).
fn rasterize(pdf: &[u8], dpi: u32, tag: &str) -> Option<(u32, u32, Vec<u8>)> {
    if !have("pdftoppm") {
        println!("pdftoppm is not installed; skipping");
        return None;
    }
    let file = scratch(&format!("{tag}.pdf"));
    std::fs::write(&file, pdf).unwrap();
    let root = scratch(tag);
    let st = Command::new("pdftoppm")
        .args(["-png", "-singlefile", "-r", &dpi.to_string()])
        .arg(&file)
        .arg(&root)
        .status()
        .unwrap();
    assert!(st.success(), "pdftoppm rejected the file");
    let png = std::fs::read(root.with_extension("png")).unwrap();
    let mut r = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut buf = vec![0; r.output_buffer_size().unwrap()];
    let f = r.next_frame(&mut buf).unwrap();
    let ch = f.color_type.samples();
    let mut rgba = Vec::new();
    for p in buf[..f.buffer_size()].chunks(ch) {
        rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    Some((f.width, f.height, rgba))
}

fn info(pdf: &[u8], tag: &str) -> Option<String> {
    if !have("pdfinfo") {
        return None;
    }
    let file = scratch(&format!("{tag}.pdf"));
    std::fs::write(&file, pdf).unwrap();
    let out = Command::new("pdfinfo").arg(&file).output().unwrap();
    assert!(
        out.status.success(),
        "pdfinfo: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    // poppler pads the columns; make "Key:   value" a single-spaced "Key: value".
    let text = String::from_utf8_lossy(&out.stdout);
    Some(
        text.lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

const ART: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="300">
  <rect width="400" height="300" fill="#eef"/>
  <circle cx="120" cy="100" r="60" fill="#c33" stroke="#222" stroke-width="6"/>
  <path d="M200 250 Q260 120 380 240 Z" fill="#39c" fill-opacity="0.7"/>
  <rect x="250" y="30" width="110" height="60" rx="10" fill="#fc0"/>
</svg>"##;

const FANCY: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="240">
  <defs>
    <linearGradient id="a" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#f00"/><stop offset="0.5" stop-color="#ff0" stop-opacity="0.6"/><stop offset="1" stop-color="#00f"/></linearGradient>
    <radialGradient id="b" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#306"/></radialGradient>
  </defs>
  <rect width="320" height="240" fill="#fff"/>
  <rect x="10" y="10" width="140" height="90" fill="url(#a)" stroke="#000" stroke-width="4" stroke-linejoin="round"/>
  <ellipse cx="240" cy="60" rx="65" ry="40" fill="url(#b)" transform="rotate(15 240 60)"/>
  <path d="M20 150 H300" stroke="#080" stroke-width="8" stroke-dasharray="20 10 5 10" stroke-dashoffset="4" stroke-linecap="round"/>
  <path d="M30 220 L80 170 L130 220" fill="none" stroke="#a00" stroke-width="10" stroke-linejoin="miter" stroke-miterlimit="10"/>
  <path d="M170 220 L220 170 L270 220" fill="none" stroke="#00a" stroke-width="10" stroke-linejoin="bevel" stroke-opacity="0.5"/>
  <g transform="translate(40 0) skewX(10)"><circle cx="160" cy="195" r="20" fill="#f80" fill-opacity="0.5"/></g>
</svg>"##;

fn export(svg: &str, opts: &PdfOptions) -> Vec<u8> {
    let imp = import(svg).unwrap();
    export_pdf(&imp.ed.doc, opts).unwrap()
}

#[test]
fn it_is_a_valid_one_page_pdf_with_the_right_size() {
    let pdf = export(
        ART,
        &PdfOptions {
            title: Some("Zara test".into()),
            ..Default::default()
        },
    );
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pdf.windows(5).any(|w| w == b"%%EOF"));
    let Some(i) = info(&pdf, "valid") else { return };
    println!("{i}");
    assert!(i.contains("Pages: 1"), "{i}");
    // 400 x 300 units = 300 x 225 pt (1 unit = 1/96 inch).
    assert!(i.contains("Page size: 300 x 225 pts"), "{i}");
    assert!(i.contains("Zara test"), "title is stored: {i}");
    assert!(i.contains("Creator: Zara"), "{i}");
}

#[test]
fn pages_are_scaled_in_points_and_margin_grows_the_page() {
    let imp = import(ART).unwrap();
    let a = export_pdf(
        &imp.ed.doc,
        &PdfOptions {
            margin: 20.0,
            ..Default::default()
        },
    )
    .unwrap();
    let b = export_pdf(
        &imp.ed.doc,
        &PdfOptions {
            area: Some(Rect::new(100.0, 40.0, 340.0, 200.0)),
            ..Default::default()
        },
    )
    .unwrap();
    if let (Some(a), Some(b)) = (info(&a, "margin"), info(&b, "area")) {
        // (400 + 40) x (300 + 40) units.
        assert!(a.contains("Page size: 330 x 255 pts"), "{a}");
        assert!(b.contains("Page size: 180 x 120 pts"), "{b}");
    }
    assert_eq!(
        zara_interop::page_size(Rect::new(0.0, 0.0, 96.0, 48.0), 0.0),
        (72.0, 36.0)
    );
}

#[test]
fn it_looks_like_the_original_when_rasterised() {
    for (name, svg, w, h) in [("art", ART, 400u32, 300u32), ("fancy", FANCY, 320, 240)] {
        let pdf = export(svg, &PdfOptions::default());
        let Some((pw, ph, ours)) = rasterize(&pdf, 96, name) else {
            return;
        };
        assert_eq!((pw, ph), (w, h), "{name}: page raster size");
        let theirs = render_svg(svg.as_bytes(), w, h, 1.0).unwrap();
        let d = diff(&ours, &theirs, 64);
        println!(
            "{name}: {} of {} drawn pixels differ (worst {})",
            d.differ, d.ink, d.worst
        );
        assert!(
            d.differ * 100 <= d.ink * 2,
            "{name}: {} of {} differ",
            d.differ,
            d.ink
        );
    }
}

#[test]
fn it_is_vector_so_it_stays_sharp_at_any_zoom() {
    let pdf = export(FANCY, &PdfOptions::default());
    let Some((w, h, ours)) = rasterize(&pdf, 384, "zoom") else {
        return;
    };
    assert_eq!((w, h), (1280, 960)); // 4x
    let theirs = render_svg(FANCY.as_bytes(), w, h, 4.0).unwrap();
    let d = diff(&ours, &theirs, 64);
    println!("4x: {} of {} drawn pixels differ", d.differ, d.ink);
    assert!(
        d.differ * 100 <= d.ink * 2,
        "{} of {} differ at 4x",
        d.differ,
        d.ink
    );
}

#[test]
fn only_visible_things_are_exported_and_refusals_are_clear() {
    let mut imp = import(ART).unwrap();
    let area = zara_interop::content_area(&imp.ed.doc).unwrap();
    assert_eq!(
        (area.x0, area.y0, area.x1, area.y1),
        (0.0, 0.0, 400.0, 300.0)
    );
    // Hide the backdrop: the page shrinks to the remaining art.
    let backdrop = imp
        .ed
        .doc
        .roots()
        .iter()
        .flat_map(|r| imp.ed.doc.subtree_ids(*r))
        .find(|id| {
            imp.ed
                .doc
                .bounds_of(*id)
                .is_some_and(|b| b.width() == 400.0 && b.height() == 300.0)
                && matches!(imp.ed.doc.node(*id).unwrap().kind, zara_doc::Kind::Path(_))
        })
        .unwrap();
    imp.ed
        .exec(zara_doc::Command::SetVisible {
            id: backdrop,
            visible: false,
        })
        .unwrap();
    let small = zara_interop::content_area(&imp.ed.doc).unwrap();
    assert!(small.width() < 400.0 && small.height() < 300.0, "{small:?}");
    export_pdf(&imp.ed.doc, &PdfOptions::default()).unwrap();

    let empty = zara_doc::Editor::new();
    assert!(matches!(
        export_pdf(&empty.doc, &PdfOptions::default()),
        Err(PdfError::Empty)
    ));
    let huge = PdfOptions {
        area: Some(Rect::new(0.0, 0.0, 30_000.0, 100.0)),
        ..Default::default()
    };
    let e = export_pdf(&empty.doc, &huge).unwrap_err();
    assert!(matches!(e, PdfError::TooLarge { .. }), "{e}");
    assert!(e.to_string().contains("200 inches"));
}

#[test]
fn a_large_document_exports_quickly() {
    // 20k simple shapes in a grid.
    let mut svg =
        String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="2000" height="1000">"#);
    for i in 0..20_000u32 {
        let (x, y) = ((i % 200) * 10, (i / 200) * 10);
        svg.push_str(&format!(
            r##"<rect x="{x}" y="{y}" width="8" height="8" fill="#{:06x}" stroke="#000" stroke-width="0.5"/>"##,
            i.wrapping_mul(2654435761u32) & 0xffffff
        ));
    }
    svg.push_str("</svg>");
    let imp = import(&svg).unwrap();
    let t = std::time::Instant::now();
    let pdf = export_pdf(&imp.ed.doc, &PdfOptions::default()).unwrap();
    println!("20k shapes: {:?}, {} KB", t.elapsed(), pdf.len() / 1024);
    assert!(t.elapsed().as_secs_f64() < 5.0);
}

const CLIPPED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="160">
  <defs>
    <clipPath id="a"><circle cx="70" cy="80" r="55"/></clipPath>
    <clipPath id="b"><rect x="60" y="20" width="150" height="70" rx="12"/></clipPath>
  </defs>
  <rect width="240" height="160" fill="#eef"/>
  <g clip-path="url(#a)">
    <rect width="240" height="160" fill="#c33"/>
    <circle cx="100" cy="60" r="40" fill="#fc0" stroke="#222" stroke-width="6"/>
  </g>
  <g clip-path="url(#b)" transform="translate(0 50)"><rect width="240" height="160" fill="#39c" fill-opacity="0.8"/></g>
  <rect x="200" y="130" width="30" height="20" fill="#000"/>
</svg>"##;

#[test]
fn clipped_groups_are_clipped_in_the_pdf() {
    let pdf = export(CLIPPED, &PdfOptions::default());
    let Some((w, h, ours)) = rasterize(&pdf, 96, "clipped") else {
        return;
    };
    assert_eq!((w, h), (240, 160));
    let theirs = render_svg(CLIPPED.as_bytes(), w, h, 1.0).unwrap();
    let d = diff(&ours, &theirs, 64);
    println!("clipped pdf: {} of {} drawn pixels differ", d.differ, d.ink);
    assert!(
        d.differ * 100 <= d.ink * 2,
        "{} of {} differ",
        d.differ,
        d.ink
    );
}

#[test]
fn clipped_groups_are_clipped_in_the_svg_export_too() {
    let imp = import(CLIPPED).unwrap();
    let svg = zara_doc::svg::to_svg(&imp.ed.doc);
    assert!(svg.contains("<clipPath") && svg.contains("clip-path=\"url(#"));
    // The export's canvas is the visible content, which here is the whole 240 x 160 page.
    let ours = render_svg(svg.as_bytes(), 240, 160, 1.0).expect("the exported SVG is valid");
    let theirs = render_svg(CLIPPED.as_bytes(), 240, 160, 1.0).unwrap();
    let d = diff(&ours, &theirs, 32);
    println!("clipped svg round trip: {} of {} differ", d.differ, d.ink);
    assert!(d.differ * 200 <= d.ink, "{} of {} differ", d.differ, d.ink);
}

const PICTURE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="120">
  <rect width="200" height="120" fill="#ddd"/>
  <image x="20" y="10" width="160" height="100" preserveAspectRatio="none" href="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAHUlEQVR4nGP4z8DwHxmjcf9jiNBAAboApgaaKwAAgxd/gS8PzE0AAAAASUVORK5CYII="/>
</svg>"##;

#[test]
fn pictures_are_drawn_in_the_pdf() {
    let pdf = export(PICTURE, &PdfOptions::default());
    let Some((w, h, px)) = rasterize(&pdf, 96, "picture") else {
        return;
    };
    assert_eq!((w, h), (200, 120));
    let at = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2]]
    };
    // The 8x8 picture has 4x4-pixel red / blue blocks: red top-left and bottom-right.
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) < 24);
    assert!(near(at(40, 25), [255, 0, 0]), "top left {:?}", at(40, 25));
    assert!(
        near(at(160, 25), [0, 0, 255]),
        "top right {:?}",
        at(160, 25)
    );
    assert!(
        near(at(40, 95), [0, 0, 255]),
        "bottom left {:?}",
        at(40, 95)
    );
    assert!(
        near(at(160, 95), [255, 0, 0]),
        "bottom right {:?}",
        at(160, 95)
    );
    assert!(
        near(at(5, 5), [221, 221, 221]),
        "outside the picture {:?}",
        at(5, 5)
    );
}
