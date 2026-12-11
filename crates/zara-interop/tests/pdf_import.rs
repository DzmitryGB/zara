//! PDF import checks. poppler's `pdftoppm` is the independent reader: the same page is
//! rendered by poppler and from the imported document, and the pixels compared. If poppler
//! is not installed the tests that need it say so and pass.

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::*;
use zara_doc::kurbo::Point;
use zara_doc::Editor;
use zara_interop::{import_pdf, pdf_info, PdfImportError, PdfImportOptions};

fn have(tool: &str) -> bool {
    Command::new(tool).arg("-v").output().is_ok()
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("zara-pdfimp-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// poppler's render of page `page` (1-based) at 96 dpi: (w, h, RGBA).
fn poppler(pdf: &[u8], page: usize, tag: &str) -> Option<(u32, u32, Vec<u8>)> {
    if !have("pdftoppm") {
        println!("pdftoppm is not installed; skipping");
        return None;
    }
    let file = scratch(&format!("{tag}.pdf"));
    std::fs::write(&file, pdf).unwrap();
    let root = scratch(tag);
    let st = Command::new("pdftoppm")
        .args(["-png", "-singlefile", "-cropbox", "-r", "96", "-f"])
        .arg(page.to_string())
        .arg("-l")
        .arg(page.to_string())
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
    let info = r.next_frame(&mut buf).unwrap();
    let (w, h) = (info.width, info.height);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    match info.color_type {
        png::ColorType::Rgb => buf[..(w * h * 3) as usize]
            .as_chunks::<3>()
            .0
            .iter()
            .for_each(|c| rgba.extend_from_slice(&[c[0], c[1], c[2], 255])),
        png::ColorType::Rgba => rgba.extend_from_slice(&buf[..(w * h * 4) as usize]),
        png::ColorType::Grayscale => buf[..(w * h) as usize]
            .iter()
            .for_each(|g| rgba.extend_from_slice(&[*g, *g, *g, 255])),
        t => panic!("unexpected PNG colour type {t:?}"),
    }
    Some((w, h, rgba))
}

struct Page {
    ed: Editor,
    report: zara_interop::ImportReport,
}

fn import_page(pdf: &[u8], page: usize) -> Result<Page, PdfImportError> {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let opts = PdfImportOptions {
        pages: vec![page],
        ..PdfImportOptions::default()
    };
    let imp = import_pdf(&mut ed, layer, pdf, &opts)?;
    Ok(Page {
        ed,
        report: imp.report,
    })
}

/// Write an RGBA image under `target/` for looking at.
fn save_png(name: &str, w: u32, h: u32, rgba: &[u8]) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pdfimp");
    std::fs::create_dir_all(&dir).unwrap();
    let f = std::fs::File::create(dir.join(name)).unwrap();
    let mut enc = png::Encoder::new(f, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
}

/// The box around everything that is not white: (x0, y0, x1, y1).
fn ink_box(rgba: &[u8], w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if rgba[i..i + 3] != [255, 255, 255] {
                let (x0, y0, x1, y1) = b.unwrap_or((x, y, x, y));
                b = Some((x0.min(x), y0.min(y), x1.max(x), y1.max(y)));
            }
        }
    }
    b
}

/// Import page `page` (0-based) and compare it with poppler's render.
fn compare_page(pdf: &[u8], page: usize, tag: &str) -> Option<(Diff, Page)> {
    let (w, h, theirs) = poppler(pdf, page + 1, tag)?;
    let p = import_page(pdf, page).expect("import");
    let ours = render_doc(&p.ed, w, h, 1.0);
    if std::env::var_os("ZARA_PDF_DUMP").is_some() {
        save_png(&format!("{tag}-ours.png"), w, h, &ours);
        save_png(&format!("{tag}-theirs.png"), w, h, &theirs);
    }
    Some((diff(&ours, &theirs, 48), p))
}

// ---- hand-built PDFs ---------------------------------------------------------------------

/// A PDF from raw object bodies: object `n` is `objs[n - 1]`. Object 1 must be the catalog.
fn build(objs: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut v = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    v.extend_from_slice(data);
    v.extend_from_slice(b"\nendstream");
    v
}

/// What a page needs beyond its content: extra objects (numbered from 6) and page entries.
struct Spec<'a> {
    /// MediaBox, as PDF array text.
    media: &'a str,
    /// Extra page dictionary entries (`/Rotate 90`, `/CropBox [...]`).
    page_extra: &'a str,
    /// Contents of the page's /Resources dictionary.
    resources: &'a str,
    content: &'a str,
    /// Extra objects, numbered 6, 7, ...
    extra: Vec<Vec<u8>>,
}

impl<'a> Default for Spec<'a> {
    fn default() -> Self {
        Spec {
            media: "[0 0 150 150]",
            page_extra: "",
            resources: "",
            content: "",
            extra: vec![],
        }
    }
}

fn one_page(spec: &Spec) -> Vec<u8> {
    let mut objs = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox {} {} /Resources << {} >> /Contents 4 0 R >>",
            spec.media, spec.page_extra, spec.resources
        )
        .into_bytes(),
        stream("", spec.content.as_bytes()),
        b"null".to_vec(),
    ];
    objs.extend(spec.extra.iter().cloned());
    build(&objs)
}

/// Import page 1 of `pdf` and compare it with poppler. `max_pct` is the share of drawn pixels
/// allowed to differ. Returns the page for further checks (None if poppler is missing).
fn check(pdf: &[u8], tag: &str, max_pct: usize) -> Option<Page> {
    let (d, p) = compare_page(pdf, 0, tag)?;
    println!(
        "{tag}: {} of {} drawn pixels differ (worst {})",
        d.differ, d.ink, d.worst
    );
    assert!(d.ink > 500, "{tag}: almost nothing drawn ({})", d.ink);
    assert!(
        d.differ * 100 <= d.ink * max_pct,
        "{tag}: {} of {} drawn pixels differ",
        d.differ,
        d.ink
    );
    p.ed.doc.check_invariants().unwrap();
    Some(p)
}

#[test]
fn fills_even_odd_strokes_dashes_and_caps() {
    let pdf = one_page(&Spec {
        content: "0.8 0.2 0.2 rg 10 10 m 70 10 l 70 70 l 10 70 l h 25 25 m 55 25 l 55 55 l 25 55 l h f*
                  0.2 0.3 0.9 rg 80 80 m 140 80 l 140 140 l 80 140 l h 95 95 m 125 95 l 125 125 l 95 125 l h f
                  4 w 1 J 1 j [10 6] 2 d 0 0.5 0 RG 10 140 m 40 85 l 70 140 l S
                  [] 0 d 10 w 2 J 0 j 0.5 0.4 0 RG 85 20 m 140 20 l S
                  3 w 0 J 2 j 4 M 0.2 0.2 0.2 RG 85 40 m 100 70 l 115 40 l S",
        ..Spec::default()
    });
    let p = check(&pdf, "paths", 3).unwrap();
    assert!(p.report.notes.is_empty(), "{:?}", p.report.notes);
}

#[test]
fn clipping_is_kept_as_group_clips() {
    let pdf = one_page(&Spec {
        content: "q 20 20 100 100 re W n 1 0 0 rg 0 0 150 150 re f Q
                  q 90 90 m 140 90 l 115 140 l h W n 0 0.6 0 rg 0 0 150 150 re f Q",
        ..Spec::default()
    });
    let p = check(&pdf, "clips", 2).unwrap();
    let scene = zara_doc::build_scene(&p.ed.doc);
    assert!(
        scene.objects.iter().all(|o| o.clips.is_some()),
        "every shape sits in a clip"
    );
    assert_eq!(scene.objects.len(), 2);
}

#[test]
fn axial_and_radial_shadings_become_gradients() {
    let axial = "<< /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceRGB \
                 /Coords [10 10 140 10] /Function << /FunctionType 2 /Domain [0 1] \
                 /C0 [1 0 0] /C1 [0 0 1] /N 1 >> /Extend [true true] >> >>";
    let radial = "<< /PatternType 2 /Shading << /ShadingType 3 /ColorSpace /DeviceRGB \
                  /Coords [105 105 0 105 105 40] /Function << /FunctionType 2 /Domain [0 1] \
                  /C0 [1 1 0] /C1 [0 0.5 0] /N 1 >> /Extend [true true] >> >>";
    let pdf = one_page(&Spec {
        resources: "/Pattern << /P1 6 0 R /P2 7 0 R >>",
        content: "/Pattern cs /P1 scn 10 10 130 60 re f
                  /P2 scn 65 75 80 70 re f",
        extra: vec![axial.as_bytes().to_vec(), radial.as_bytes().to_vec()],
        ..Spec::default()
    });
    let p = check(&pdf, "shadings", 4).unwrap();
    assert!(p.report.notes.is_empty(), "{:?}", p.report.notes);
}

#[test]
fn images_and_image_masks_keep_their_orientation_and_colours() {
    let rgb = stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 /Filter /ASCIIHexDecode",
        b"FF0000 00FF00 0000FF FFFF00>",
    );
    // Row 0 is "10", row 1 is "01": a 1 means "not painted" with the default Decode.
    let mask = stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ImageMask true \
         /BitsPerComponent 1 /Filter /ASCIIHexDecode",
        b"8040>",
    );
    let pdf = one_page(&Spec {
        resources: "/XObject << /Im1 6 0 R /Mask1 7 0 R >>",
        content: "q 70 0 0 70 5 75 cm /Im1 Do Q
                  0 0.6 0 rg q 70 0 0 70 75 5 cm /Mask1 Do Q",
        extra: vec![rgb, mask],
        ..Spec::default()
    });
    // poppler shows a 2x2 picture as hard pixels where we interpolate, so compare the colour
    // at the centre of each pixel (the same in both) instead of every pixel.
    let Some((w, _, theirs)) = poppler(&pdf, 1, "images") else {
        return;
    };
    let p = import_page(&pdf, 0).unwrap();
    let ours = render_doc(&p.ed, 200, 200, 1.0);
    let at = |img: &[u8], x: f64, y: f64| {
        let i = ((y as u32 * w + x as u32) * 4) as usize;
        [img[i], img[i + 1], img[i + 2]]
    };
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) < 40);
    // Picture: 93.3 px square at (6.7, 6.7); mask: 93.3 px square at (100, 100).
    let (c0, c1) = (0.25 * 93.33, 0.75 * 93.33);
    let cells = [
        (6.67 + c0, 6.67 + c0, [255, 0, 0]),
        (6.67 + c1, 6.67 + c0, [0, 255, 0]),
        (6.67 + c0, 6.67 + c1, [0, 0, 255]),
        (6.67 + c1, 6.67 + c1, [255, 255, 0]),
        (100.0 + c0, 100.0 + c0, [255, 255, 255]),
        (100.0 + c1, 100.0 + c0, [0, 153, 0]),
        (100.0 + c0, 100.0 + c1, [0, 153, 0]),
        (100.0 + c1, 100.0 + c1, [255, 255, 255]),
    ];
    for (x, y, want) in cells {
        assert!(
            near(at(&theirs, x, y), want),
            "poppler at ({x:.0}, {y:.0}): {:?}",
            at(&theirs, x, y)
        );
        assert!(
            near(at(&ours, x, y), want),
            "ours at ({x:.0}, {y:.0}): {:?}, want {want:?}",
            at(&ours, x, y)
        );
    }
    let imgs = zara_doc::build_scene(&p.ed.doc)
        .objects
        .iter()
        .filter(|o| o.image.is_some())
        .count();
    assert_eq!(imgs, 2);
}

#[test]
fn fill_alpha_and_group_opacity() {
    let form = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 150 150] /Group << /S /Transparency >>",
        b"1 0 0 rg 10 10 70 70 re f 0 0 1 rg 50 50 70 70 re f",
    );
    let pdf = one_page(&Spec {
        resources: "/ExtGState << /Half << /ca 0.5 /CA 0.5 >> >> /XObject << /Fm1 6 0 R >>",
        content: "/Half gs 0 0.6 0 rg 80 10 60 60 re f /Fm1 Do",
        extra: vec![form],
        ..Spec::default()
    });
    // Outside the overlap of the two squares the result is exact; the overlap differs
    // (each square is faded on its own), which is reported.
    let p = check(&pdf, "alpha", 8).unwrap();
    assert!(
        p.report.notes.iter().any(|n| n.contains("opacity")),
        "{:?}",
        p.report.notes
    );
}

#[test]
fn what_cannot_be_imported_is_reported_not_dropped_silently() {
    let smask_form = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 150 150] /Group << /S /Transparency /CS /DeviceGray >>",
        b"0.5 g 0 0 75 150 re f 0.2 g 75 0 75 150 re f",
    );
    let pdf = one_page(&Spec {
        resources: "/ExtGState << /Mul << /BM /Multiply >> \
                    /Mask << /SMask << /Type /Mask /S /Luminosity /G 6 0 R >> >> >>",
        content: "0.9 0.5 0.1 rg 10 10 60 60 re f
                  /Mul gs 0.2 0.5 0.9 rg 40 40 60 60 re f
                  /Mask gs 0.3 0.3 0.3 rg 90 90 50 50 re f",
        extra: vec![smask_form],
        ..Spec::default()
    });
    let p = import_page(&pdf, 0).unwrap();
    let notes = p.report.notes.join(" | ");
    for want in ["blend mode", "soft mask"] {
        assert!(notes.contains(want), "no note about {want:?}: {notes}");
    }
    // The drawing is still there.
    assert!(p.report.shapes >= 3, "{notes}");
}

#[test]
fn rotated_and_cropped_pages_land_on_the_page() {
    let pdf = one_page(&Spec {
        media: "[0 0 300 300]",
        page_extra: "/CropBox [60 40 210 190] /Rotate 90",
        content: "1 0 0 rg 70 50 40 40 re f 0 0 1 rg 150 130 50 50 re f 0 0.7 0 rg 0 0 300 20 re f",
        ..Spec::default()
    });
    // Edges of the rotated squares fall between pixels; poppler snaps, we anti-alias.
    let p = check(&pdf, "rotate", 7).unwrap();
    // The out-of-page strip along the bottom is cut away by the page clip.
    let scene = zara_doc::build_scene(&p.ed.doc);
    assert!(
        scene.objects.iter().all(|o| o.bounds.y0 >= -0.5),
        "nothing sticks out above"
    );
}

#[test]
fn flat_and_gradient_soft_masks_are_folded_into_the_paint() {
    // A luminosity mask that is one flat grey fades the shape; one that is a white-to-black
    // gradient makes the shape fade out along it. Both are exact, and neither is reported.
    let flat = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 150 150] /Group << /S /Transparency /CS /DeviceGray >>",
        b"0.5 g 0 0 150 150 re f",
    );
    let grad = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 150 150] \
         /Group << /S /Transparency /CS /DeviceGray >> \
         /Resources << /Pattern << /P1 8 0 R >> >>",
        b"/Pattern cs /P1 scn 0 0 150 150 re f",
    );
    let shading = "<< /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceGray \
                   /Coords [10 0 140 0] /Function << /FunctionType 2 /Domain [0 1] \
                   /C0 [1] /C1 [0] /N 1 >> /Extend [true true] >> >>";
    let pdf = one_page(&Spec {
        resources: "/ExtGState << /Flat << /SMask << /Type /Mask /S /Luminosity /G 6 0 R >> >> \
                    /Grad << /SMask << /Type /Mask /S /Luminosity /G 7 0 R >> >> >>",
        content: "q /Flat gs 0.8 0.1 0.1 rg 10 80 130 60 re f Q
                  q /Grad gs 0.1 0.2 0.8 rg 10 10 130 60 re f Q",
        extra: vec![flat, grad, shading.as_bytes().to_vec()],
        ..Spec::default()
    });
    let p = check(&pdf, "softmask", 3).unwrap();
    assert!(p.report.notes.is_empty(), "{:?}", p.report.notes);
}

#[test]
fn gradient_transparency_survives_a_round_trip_through_pdf() {
    // Gradient stops with partial opacity become a colour shading plus a soft mask in the PDF.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="120">
      <defs>
        <linearGradient id="a" x1="0" x2="1"><stop offset="0" stop-color="#d00" stop-opacity="1"/><stop offset="1" stop-color="#d00" stop-opacity="0.1"/></linearGradient>
        <radialGradient id="b"><stop offset="0" stop-color="#06c" stop-opacity="0.9"/><stop offset="1" stop-color="#0c6" stop-opacity="0.2"/></radialGradient>
      </defs>
      <rect width="160" height="120" fill="#fff"/>
      <rect x="10" y="10" width="140" height="45" fill="url(#a)"/>
      <circle cx="80" cy="85" r="30" fill="url(#b)"/>
    </svg>"##;
    let imp = import(svg).unwrap();
    let pdf = zara_interop::export_pdf(&imp.ed.doc, &zara_interop::PdfOptions::default()).unwrap();
    let p = check(&pdf, "gradalpha", 4).unwrap();
    assert!(p.report.notes.is_empty(), "{:?}", p.report.notes);
}

// ---- pages, errors, undo -------------------------------------------------------------------

fn multi_page() -> Vec<u8> {
    let sizes = [(150, 100), (100, 150), (150, 150)];
    let contents = [
        "1 0 0 rg 10 10 130 80 re f",
        "0 0.6 0 rg 10 10 80 130 re f",
        "0 0 1 rg 10 10 130 130 re f",
    ];
    let mut objs = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R 7 0 R] /Count 3 >>".to_vec(),
    ];
    for (i, (w, h)) in sizes.iter().enumerate() {
        let content = 4 + 2 * i;
        objs.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents {content} 0 R >>"
            )
            .into_bytes(),
        );
        objs.push(stream("", contents[i].as_bytes()));
    }
    build(&objs)
}

#[test]
fn pages_are_listed_chosen_and_laid_out_side_by_side() {
    let pdf = multi_page();
    let info = pdf_info(&pdf).unwrap();
    assert_eq!(info.pages.len(), 3);
    assert!((info.pages[0].0 - 200.0).abs() < 1e-9 && (info.pages[0].1 - 133.3333).abs() < 1e-3);

    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let opts = PdfImportOptions {
        name: "multi".into(),
        pages: vec![2, 0],
        center: Some(Point::new(500.0, 400.0)),
        ..PdfImportOptions::default()
    };
    let imp = import_pdf(&mut ed, layer, &pdf, &opts).unwrap();
    // Two pages of 200 and 200 px plus the gap, centred on the requested point.
    assert!(
        (imp.size.0 - (200.0 + 48.0 + 200.0)).abs() < 1e-6,
        "{:?}",
        imp.size
    );
    // The pages are clipped, so the content's bounds are inside the page boxes; the shapes'
    // bounds span from the left page's left edge to the right page's right edge.
    let scene = zara_doc::build_scene(&ed.doc);
    let x0 = scene
        .objects
        .iter()
        .map(|o| f64::from(o.bounds.x0))
        .fold(f64::MAX, f64::min);
    let x1 = scene
        .objects
        .iter()
        .map(|o| f64::from(o.bounds.x1))
        .fold(f64::MIN, f64::max);
    assert!(((x0 + x1) / 2.0 - 500.0).abs() < 40.0, "{x0} .. {x1}");
    // The first chosen page is the third (blue), the second chosen the first (red).
    let colours: Vec<_> = scene
        .objects
        .iter()
        .filter_map(|o| match &o.fill {
            Some(zara_render::Paint::Solid(c)) => Some(*c),
            _ => None,
        })
        .collect();
    assert_eq!(colours.len(), 2);
    assert!(colours[0][2] > 200 && colours[0][0] < 50, "{colours:?}");
    assert!(colours[1][0] > 200 && colours[1][2] < 50, "{colours:?}");
    // One undo step removes everything.
    ed.undo().unwrap();
    assert_eq!(ed.doc.len(), 1);
}

#[test]
fn bad_input_and_bad_choices_are_refused_without_changing_the_document() {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let before = ed.doc.len();
    let o = PdfImportOptions::default();
    assert!(matches!(
        import_pdf(&mut ed, layer, b"definitely not a pdf", &o),
        Err(PdfImportError::Parse(_))
    ));
    assert!(matches!(
        import_pdf(&mut ed, layer, b"", &o),
        Err(PdfImportError::Parse(_))
    ));
    let pdf = multi_page();
    let bad = PdfImportOptions {
        pages: vec![3],
        ..PdfImportOptions::default()
    };
    assert!(matches!(
        import_pdf(&mut ed, layer, &pdf, &bad),
        Err(PdfImportError::NoSuchPage(4, 3))
    ));
    // A page that draws nothing.
    let blank = one_page(&Spec::default());
    assert!(matches!(
        import_pdf(&mut ed, layer, &blank, &o),
        Err(PdfImportError::Empty)
    ));
    assert_eq!(ed.doc.len(), before, "failed imports leave nothing behind");
    assert!(!ed.can_undo(), "and no undo entry");
    // A truncated file does not crash (it may import what is readable, or be refused).
    let cut = &pdf[..pdf.len() / 2];
    let _ = import_pdf(&mut ed, layer, cut, &o);
}

// ---- real files ----------------------------------------------------------------------------

#[test]
fn zara_exports_come_back_the_way_they_went_out() {
    // Our own PDF export, read back by our PDF import: shapes, strokes, gradients, clips.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="160">
      <defs>
        <linearGradient id="g" x1="0" x2="1"><stop offset="0" stop-color="#fc0"/><stop offset="1" stop-color="#c06"/></linearGradient>
        <clipPath id="c"><circle cx="150" cy="80" r="55"/></clipPath>
      </defs>
      <rect width="240" height="160" fill="#eef"/>
      <rect x="15" y="15" width="100" height="70" rx="10" fill="url(#g)" stroke="#222" stroke-width="5" stroke-dasharray="9 5"/>
      <g clip-path="url(#c)"><rect x="90" y="20" width="120" height="120" fill="#39c"/><circle cx="170" cy="60" r="30" fill="#fff" fill-opacity="0.6"/></g>
      <path d="M20 140 C60 90 100 150 140 120" fill="none" stroke="#080" stroke-width="6" stroke-linecap="round"/>
    </svg>"##;
    let imp = import(svg).unwrap();
    let pdf = zara_interop::export_pdf(&imp.ed.doc, &zara_interop::PdfOptions::default()).unwrap();
    let p = check(&pdf, "roundtrip", 3).unwrap();
    assert!(p.report.notes.is_empty(), "{:?}", p.report.notes);
}

#[test]
fn a_real_page_with_logos_text_and_halftones() {
    let f = "/usr/share/cups/data/default-testpage.pdf";
    let Ok(data) = std::fs::read(f) else {
        println!("{f} is not installed; skipping");
        return;
    };
    // Text is drawn with hayro's stand-in fonts rather than poppler's, so edges differ.
    let p = check(&data, "testpage", 8).unwrap();
    println!(
        "test page: {} shapes, notes {:?}",
        p.report.shapes, p.report.notes
    );
}

#[test]
fn one_page_of_a_twenty_page_vector_pdf_imports_quickly() {
    // 20 pages of 3,000 small curves each; importing one must stay well under two seconds.
    let mut objs = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()];
    let kids: Vec<String> = (0..20).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    objs.push(format!("<< /Type /Pages /Kids [{}] /Count 20 >>", kids.join(" ")).into_bytes());
    for page in 0..20 {
        let mut c = String::new();
        for i in 0..3000 {
            let (x, y) = ((i % 60) as f32 * 9.0 + 5.0, (i / 60) as f32 * 11.0 + 5.0);
            let g = ((i * 7 + page * 13) % 100) as f32 / 100.0;
            c += &format!(
                "{g} 0.4 0.6 rg {x} {y} m {} {y} {} {} {} {} c h f\n",
                x + 6.0,
                x + 8.0,
                y + 4.0,
                x + 3.0,
                y + 8.0
            );
        }
        objs.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 560 560] /Contents {} 0 R >>",
                4 + 2 * page
            )
            .into_bytes(),
        );
        objs.push(stream("", c.as_bytes()));
    }
    let pdf = build(&objs);
    let t = std::time::Instant::now();
    let p = import_page(&pdf, 9).unwrap();
    let took = t.elapsed();
    println!("page 10 of 20: {} shapes in {took:?}", p.report.shapes);
    assert_eq!(p.report.shapes, 3000);
    assert!(took.as_secs_f64() < 2.0, "took {took:?}");
    // The page list alone is quick too.
    let t = std::time::Instant::now();
    assert_eq!(pdf_info(&pdf).unwrap().pages.len(), 20);
    assert!(t.elapsed().as_secs_f64() < 1.0);
}

// ---- corpus --------------------------------------------------------------------------------

fn collect_ext(dir: &std::path::Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_ext(&p, ext, out);
        } else if p.extension().is_some_and(|e| e == ext) {
            out.push(p);
        }
    }
}

/// Re-write a PDF through another producer (`pdftocairo -pdf` or Ghostscript), so the same page
/// arrives with a different content-stream style.
fn rewrite(data: &[u8], how: &str, tag: &str) -> Option<Vec<u8>> {
    let src = scratch(&format!("{tag}-{how}-in.pdf"));
    let dst = scratch(&format!("{tag}-{how}-out.pdf"));
    std::fs::write(&src, data).unwrap();
    let ok = match how {
        "cairo" if have("pdftocairo") => Command::new("pdftocairo")
            .args(["-pdf"])
            .arg(&src)
            .arg(&dst)
            .status()
            .ok()?
            .success(),
        "gs" if have("gs") => Command::new("gs")
            .args(["-q", "-dNOPAUSE", "-dBATCH", "-sDEVICE=pdfwrite", "-o"])
            .arg(&dst)
            .arg(&src)
            .status()
            .ok()?
            .success(),
        _ => return None,
    };
    ok.then(|| std::fs::read(&dst).ok()).flatten()
}

#[test]
fn real_pdfs_from_several_producers_import_and_look_the_same_as_poppler() {
    if !have("pdftoppm") {
        println!("pdftoppm is not installed; skipping");
        return;
    }
    // Sources: PDFs on this machine (and any in ZARA_PDF_CORPUS, `:`-separated), each also
    // rewritten by cairo and Ghostscript; and Zara's own export of system icons.
    let mut files = Vec::new();
    collect_ext(
        std::path::Path::new("/usr/share/cups/data"),
        "pdf",
        &mut files,
    );
    collect_ext(std::path::Path::new("/usr/share/doc"), "pdf", &mut files);
    for d in std::env::var("ZARA_PDF_CORPUS")
        .unwrap_or_default()
        .split(':')
        .filter(|d| !d.is_empty())
    {
        collect_ext(std::path::Path::new(d), "pdf", &mut files);
    }
    let mut docs: Vec<(String, Vec<u8>)> = Vec::new();
    for f in &files {
        let Ok(data) = std::fs::read(f) else { continue };
        let name = f.file_stem().unwrap().to_string_lossy().to_string();
        for how in ["cairo", "gs"] {
            if let Some(d) = rewrite(&data, how, &name) {
                docs.push((format!("{name} via {how}"), d));
            }
        }
        docs.push((name, data));
    }
    let mut icons = Vec::new();
    collect_ext(std::path::Path::new("/usr/share/icons"), "svg", &mut icons);
    let max: usize = std::env::var("ZARA_PDF_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    let stride = icons.len().checked_div(max).unwrap_or(1).max(1);
    for p in icons.iter().step_by(stride) {
        let Ok(svg) = std::fs::read(p) else { continue };
        let Ok(imp) = import_bytes(&svg) else {
            continue;
        };
        let Ok(pdf) = zara_interop::export_pdf(&imp.ed.doc, &zara_interop::PdfOptions::default())
        else {
            continue;
        };
        docs.push((
            format!("icon {}", p.file_name().unwrap().to_string_lossy()),
            pdf,
        ));
    }
    if docs.is_empty() {
        println!("no PDFs to check");
        return;
    }

    let (mut ok, mut blank, mut failed) = (0usize, 0usize, Vec::new());
    let mut worst: Vec<(f64, String)> = Vec::new();
    let mut misplaced = Vec::new();
    let mut notes: std::collections::BTreeMap<String, usize> = Default::default();
    for (i, (name, data)) in docs.iter().enumerate() {
        let tag = format!("c{i}");
        match import_page(data, 0) {
            Err(PdfImportError::Empty | PdfImportError::NoPages) => {
                blank += 1;
                continue;
            }
            Err(e) => {
                failed.push(format!("{name}: {e}"));
                continue;
            }
            Ok(p) => {
                for n in &p.report.notes {
                    let key = n
                        .split_once(": ")
                        .map_or(n.as_str(), |(_, k)| k)
                        .to_string();
                    *notes.entry(key).or_default() += 1;
                }
                let Some((w, h, theirs)) = poppler(data, 1, &tag) else {
                    continue;
                };
                let ours = render_doc(&p.ed, w, h, 1.0);
                let d = diff(&ours, &theirs, 48);
                let share = d.differ as f64 / d.ink.max(1) as f64;
                if std::env::var_os("ZARA_PDF_DUMP").is_some() {
                    save_png(&format!("{tag}-ours.png"), w, h, &ours);
                    save_png(&format!("{tag}-theirs.png"), w, h, &theirs);
                }
                // Where the drawing sits must agree even when glyph shapes do not.
                match (ink_box(&ours, w, h), ink_box(&theirs, w, h)) {
                    (Some(a), Some(b)) => {
                        let off = [
                            a.0.abs_diff(b.0),
                            a.1.abs_diff(b.1),
                            a.2.abs_diff(b.2),
                            a.3.abs_diff(b.3),
                        ];
                        if off.iter().any(|d| *d > 4) {
                            misplaced.push(format!("{name}: {a:?} vs {b:?}"));
                        }
                    }
                    (None, None) => {}
                    _ => misplaced.push(format!("{name}: one side is blank")),
                }
                worst.push((share, format!("{name} [{tag}] ({} of {})", d.differ, d.ink)));
                ok += 1;
            }
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    let within = |pct: f64| worst.iter().filter(|(s, _)| *s <= pct / 100.0).count();
    println!(
        "{} PDFs: {} imported ({} within 2%, {} within 5%, {} within 10%), {} blank, {} failed",
        docs.len(),
        ok,
        within(2.0),
        within(5.0),
        within(10.0),
        blank,
        failed.len()
    );
    for (s, n) in worst.iter().take(12) {
        println!("  {:5.1}%  {n}", s * 100.0);
    }
    for (n, c) in &notes {
        println!("  note x{c}: {n}");
    }
    assert!(failed.is_empty(), "failed to import: {failed:?}");
    // Text-heavy pages differ in glyph shapes (hayro's stand-in fonts against poppler's), but
    // every page must put its ink in the same place, and the rest must match closely.
    assert!(
        misplaced.is_empty(),
        "drawing in a different place: {misplaced:?}"
    );
    assert!(
        within(10.0) * 10 >= ok * 6,
        "fewer than 60% of pages within 10%"
    );
}
