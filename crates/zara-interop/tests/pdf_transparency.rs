//! Transparency in exported PDFs, read back by poppler (`pdftoppm`) as an independent reader and
//! compared with our own render of the same document. Skipped, with a message, if poppler is
//! not installed.

mod common;

use std::path::PathBuf;
use std::process::Command as Proc;

use common::*;
use zara_doc::kurbo::{Affine, Rect};
use zara_doc::*;
use zara_interop::{export_pdf, PdfOptions};

fn have(tool: &str) -> bool {
    Proc::new(tool).arg("-v").output().is_ok()
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("zara-pdf-fade-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// Page 1 of `pdf` at 96 dpi as RGBA (the page is `w` x `h` pixels).
fn rasterize(pdf: &[u8], tag: &str) -> Option<Vec<u8>> {
    if !have("pdftoppm") {
        println!("pdftoppm is not installed; skipping");
        return None;
    }
    let file = scratch(&format!("{tag}.pdf"));
    std::fs::write(&file, pdf).unwrap();
    let root = scratch(tag);
    let st = Proc::new("pdftoppm")
        .args(["-png", "-singlefile", "-r", "96"])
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
    Some(rgba)
}

fn add(ed: &mut Editor, parent: ObjId, kind: Kind, t: Affine, style: Style) -> ObjId {
    let id = ed.doc.alloc_id();
    let index = ed.doc.node(parent).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(parent),
        index,
        subtree: SubTree::single(Node::new(id, kind).with_transform(t).with_style(style)),
    })
    .unwrap();
    id
}

fn faded(c: [u8; 4], stroke: Option<Stroke>, t: Transparency) -> Style {
    Style {
        fill: Some(Paint::Solid(c)),
        stroke,
        transparency: t,
    }
}

const W: u32 = 240;
const H: u32 = 200;

fn rect(w: f64, h: f64) -> Kind {
    Kind::Rect { w, h, radius: 0.0 }
}

/// A stroked flat shape, a turned linear fade in a scaled group, and a radial fade on a box that
/// is not square, on a solid background so the fades have something to show.
fn scene() -> Editor {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    add(
        &mut ed,
        l,
        rect(f64::from(W), f64::from(H)),
        Affine::IDENTITY,
        Style::fill([235, 235, 250, 255]),
    );
    add(
        &mut ed,
        l,
        rect(70.0, 50.0),
        Affine::translate((15.0, 15.0)),
        faded(
            [220, 40, 40, 255],
            Some(Stroke::solid([10, 10, 10, 255], 12.0)),
            Transparency::Flat { value: 0.5 },
        ),
    );
    let g = ed.doc.alloc_id();
    let index = ed.doc.node(l).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(l),
        index,
        subtree: SubTree::single(
            Node::new(g, Kind::Group { children: vec![] })
                .with_transform(Affine::translate((110.0, 10.0)) * Affine::scale(1.4)),
        ),
    })
    .unwrap();
    add(
        &mut ed,
        g,
        rect(60.0, 30.0),
        Affine::translate((30.0, 5.0)) * Affine::rotate(0.5),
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
    add(
        &mut ed,
        l,
        Kind::Ellipse { rx: 60.0, ry: 25.0 },
        Affine::translate((75.0, 140.0)),
        faded(
            [40, 170, 60, 255],
            Some(Stroke::solid([0, 60, 0, 255], 6.0)),
            Transparency::Radial {
                start: 0.0,
                end: 0.9,
            },
        ),
    );
    ed
}

fn export(ed: &Editor) -> Vec<u8> {
    let opts = PdfOptions {
        area: Some(Rect::new(0.0, 0.0, f64::from(W), f64::from(H))),
        ..PdfOptions::default()
    };
    export_pdf(&ed.doc, &opts).unwrap()
}

#[test]
fn a_pdf_with_transparency_looks_like_the_document() {
    let ed = scene();
    let Some(theirs) = rasterize(&export(&ed), "fade") else {
        return;
    };
    let ours = render_doc(&ed, W, H, 1.0);
    let d = diff(&ours, &theirs, 48);
    println!(
        "pdf transparency: {} of {} drawn pixels differ by more than 48 (worst {})",
        d.differ, d.ink, d.worst
    );
    assert!(
        d.differ * 100 <= d.ink,
        "{} of {} drawn pixels differ",
        d.differ,
        d.ink
    );
}

/// The comparison only means something if it can fail: the same drawing exported without any
/// transparency must not pass for the one that has it.
#[test]
fn the_comparison_notices_when_the_pdf_has_no_transparency() {
    let ed = scene();
    let mut solid = scene();
    let ids: Vec<ObjId> = solid.doc.roots().to_vec();
    let cmd = solid
        .doc
        .restyle_command(&ids, |s| s.transparency = Transparency::None);
    solid.exec(cmd).unwrap();
    let Some(theirs) = rasterize(&export(&solid), "solid") else {
        return;
    };
    let ours = render_doc(&ed, W, H, 1.0);
    let d = diff(&ours, &theirs, 48);
    println!(
        "pdf without transparency: {} of {} drawn pixels differ (worst {})",
        d.differ, d.ink, d.worst
    );
    assert!(
        d.differ * 100 > d.ink * 5,
        "a PDF without the fades should look clearly different: only {} of {} differ",
        d.differ,
        d.ink
    );
}

#[test]
fn only_see_through_objects_get_extra_structure() {
    let mut ed = Editor::new();
    let l = ed.doc.roots()[0];
    add(
        &mut ed,
        l,
        rect(50.0, 50.0),
        Affine::IDENTITY,
        Style::fill([200, 0, 0, 255]),
    );
    let plain = export(&ed);
    let text = |pdf: &[u8]| String::from_utf8_lossy(pdf).into_owned();
    assert!(
        !text(&plain).contains("/SMask"),
        "a solid shape needs no soft mask"
    );
    add(
        &mut ed,
        l,
        rect(50.0, 50.0),
        Affine::translate((60.0, 0.0)),
        faded(
            [0, 0, 200, 255],
            None,
            Transparency::Linear {
                start: 0.0,
                end: 1.0,
                angle: 0.0,
            },
        ),
    );
    let with_fade = export(&ed);
    assert!(text(&with_fade).contains("/SMask"), "a fade is a soft mask");
    assert!(text(&with_fade).contains("/Luminosity"), "a luminosity one");
}
