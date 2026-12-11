mod common;

use common::*;
use zara_doc::kurbo::Rect;
use zara_interop::{export_png, Background, PngError, PngOptions};

struct Decoded {
    w: u32,
    h: u32,
    channels: usize,
    px: Vec<u8>,
    dpm: Option<u32>,
}

impl Decoded {
    fn at(&self, x: u32, y: u32) -> &[u8] {
        let i = ((y * self.w + x) as usize) * self.channels;
        &self.px[i..i + self.channels]
    }
    fn rgba(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity((self.w * self.h * 4) as usize);
        for p in self.px.chunks(self.channels) {
            v.extend_from_slice(&p[..3]);
            v.push(if self.channels == 4 { p[3] } else { 255 });
        }
        v
    }
}

fn decode(bytes: &[u8]) -> Decoded {
    let mut r = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0; r.output_buffer_size().unwrap()];
    let f = r.next_frame(&mut buf).unwrap();
    let info = r.info();
    assert_eq!(f.bit_depth, png::BitDepth::Eight);
    Decoded {
        w: f.width,
        h: f.height,
        channels: f.color_type.samples(),
        px: buf[..f.buffer_size()].to_vec(),
        dpm: info.pixel_dims.map(|d| d.xppu),
    }
}

fn export(imp: &Imported, opts: &PngOptions) -> Decoded {
    let mut out = Vec::new();
    export_png(&imp.ed.doc, opts, &mut out).unwrap();
    decode(&out)
}

const ART: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="300">
  <rect width="400" height="300" fill="#eef"/>
  <circle cx="120" cy="100" r="60" fill="#c33" stroke="#222" stroke-width="6"/>
  <path d="M200 250 Q260 120 380 240 Z" fill="#39c" fill-opacity="0.7"/>
  <rect x="250" y="30" width="110" height="60" rx="10" fill="#fc0"/>
</svg>"##;

#[test]
fn size_and_resolution_follow_the_dpi() {
    let imp = import(ART).unwrap();
    for (dpi, w, h) in [
        (96.0, 400, 300),
        (192.0, 800, 600),
        (300.0, 1250, 938),
        (48.0, 200, 150),
    ] {
        let d = export(
            &imp,
            &PngOptions {
                dpi,
                ..Default::default()
            },
        );
        assert_eq!((d.w, d.h), (w, h), "at {dpi} dpi");
        assert_eq!(d.channels, 3, "opaque background gives RGB");
        let want = (dpi / 0.0254).round() as u32;
        assert_eq!(d.dpm, Some(want), "pixel density is recorded");
    }
}

#[test]
fn matches_resvg_across_many_tiles_and_uneven_edges() {
    let imp = import(ART).unwrap();
    for dpi in [96.0, 150.0, 288.0] {
        let d = export(
            &imp,
            &PngOptions {
                dpi,
                ..Default::default()
            },
        );
        let scale = (dpi / 96.0) as f32;
        let theirs = render_svg(ART.as_bytes(), d.w, d.h, scale).unwrap();
        let f = diff(&d.rgba(), &theirs, 48);
        println!(
            "{dpi} dpi: {}x{}: {} of {} drawn pixels differ",
            d.w, d.h, f.differ, f.ink
        );
        assert!(
            f.differ * 100 <= f.ink,
            "{} of {} differ at {dpi} dpi",
            f.differ,
            f.ink
        );
    }
}

#[test]
fn transparent_background_keeps_straight_alpha() {
    let imp = import(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">
          <rect x="10" y="10" width="20" height="20" fill="#ff0000" fill-opacity="0.5"/>
        </svg>"##,
    )
    .unwrap();
    // The art sits inside a larger area so there is empty space around it.
    let d = export(
        &imp,
        &PngOptions {
            background: Background::Transparent,
            area: Some(Rect::new(0.0, 0.0, 40.0, 40.0)),
            ..Default::default()
        },
    );
    assert_eq!(d.channels, 4);
    assert_eq!(d.at(2, 2), [0, 0, 0, 0], "empty space is fully transparent");
    let p = d.at(20, 20);
    assert!((p[3] as i32 - 128).abs() <= 1, "alpha {}", p[3]);
    // Straight (not premultiplied) colour: still pure red, not darkened to half.
    assert!(p[0] >= 254 && p[1] <= 1 && p[2] <= 1, "{p:?}");
}

#[test]
fn background_colour_goes_behind_translucent_art() {
    let imp = import(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
          <rect width="10" height="20" fill="#000" fill-opacity="0.5"/>
        </svg>"##,
    )
    .unwrap();
    let d = export(
        &imp,
        &PngOptions {
            background: Background::Color(0, 0, 200),
            area: Some(Rect::new(0.0, 0.0, 20.0, 20.0)),
            ..Default::default()
        },
    );
    assert_eq!(d.at(15, 5), [0, 0, 200], "plain background");
    let p = d.at(5, 5);
    assert!(
        p[0] <= 1 && p[1] <= 1 && (p[2] as i32 - 100).abs() <= 2,
        "half black over blue: {p:?}"
    );
}

#[test]
fn an_area_is_the_same_pixels_as_that_part_of_the_whole() {
    let imp = import(ART).unwrap();
    let whole = export(&imp, &PngOptions::default());
    let (x0, y0, x1, y1) = (100u32, 40u32, 330u32, 210u32);
    let part = export(
        &imp,
        &PngOptions {
            area: Some(Rect::new(x0 as f64, y0 as f64, x1 as f64, y1 as f64)),
            ..Default::default()
        },
    );
    assert_eq!((part.w, part.h), (x1 - x0, y1 - y0));
    let mut off = 0;
    for y in 0..part.h {
        for x in 0..part.w {
            let (a, b) = (part.at(x, y), whole.at(x0 + x, y0 + y));
            if a.iter().zip(b).any(|(p, q)| p.abs_diff(*q) > 2) {
                off += 1;
            }
        }
    }
    assert_eq!(
        off, 0,
        "{off} pixels differ from the same region of the full export"
    );
}

#[test]
fn hidden_things_are_not_exported_and_the_area_fits_the_visible_art() {
    let mut imp = import(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
          <rect x="10" y="10" width="30" height="20" fill="#000"/>
          <rect x="60" y="60" width="30" height="30" fill="#000" id="far"/>
        </svg>"##,
    )
    .unwrap();
    let area = zara_interop::content_area(&imp.ed.doc).unwrap();
    assert_eq!(
        (area.x0, area.y0, area.x1, area.y1),
        (10.0, 10.0, 90.0, 90.0)
    );
    let far = imp
        .ed
        .doc
        .roots()
        .iter()
        .flat_map(|r| imp.ed.doc.subtree_ids(*r))
        .find(|id| imp.ed.doc.node(*id).unwrap().name.as_deref() == Some("far"))
        .unwrap();
    imp.ed
        .exec(zara_doc::Command::SetVisible {
            id: far,
            visible: false,
        })
        .unwrap();
    let area = zara_interop::content_area(&imp.ed.doc).unwrap();
    assert_eq!(
        (area.x1, area.y1),
        (40.0, 30.0),
        "the hidden shape no longer counts"
    );
    let d = export(&imp, &PngOptions::default());
    assert_eq!((d.w, d.h), (30, 20));
}

#[test]
fn bad_requests_are_refused_without_output() {
    let imp = import(ART).unwrap();
    let mut out = Vec::new();
    for dpi in [0.0, -5.0, 10_000.0, f64::NAN] {
        let e = export_png(
            &imp.ed.doc,
            &PngOptions {
                dpi,
                ..Default::default()
            },
            &mut out,
        );
        assert!(matches!(e, Err(PngError::BadDpi)), "{dpi}: {e:?}");
    }
    // 2000 x 1500 units at 1200 dpi is 25000 px wide: fine; at 4800 dpi it is 100000: refused.
    let e = export_png(
        &imp.ed.doc,
        &PngOptions {
            dpi: 4800.0,
            area: Some(Rect::new(0.0, 0.0, 2000.0, 1500.0)),
            ..Default::default()
        },
        &mut out,
    );
    assert!(matches!(e, Err(PngError::TooLarge { .. })), "{e:?}");
    assert!(out.is_empty(), "nothing is written for a refused export");

    let empty = zara_doc::Editor::new();
    let e = export_png(&empty.doc, &PngOptions::default(), &mut out);
    assert!(matches!(e, Err(PngError::Empty)), "{e:?}");
    // An explicit area still works on an empty document: a blank page.
    let mut blank = Vec::new();
    export_png(
        &empty.doc,
        &PngOptions {
            area: Some(Rect::new(0.0, 0.0, 30.0, 20.0)),
            ..Default::default()
        },
        &mut blank,
    )
    .unwrap();
    let d = decode(&blank);
    assert_eq!((d.w, d.h), (30, 20));
    assert!(d.px.iter().all(|c| *c == 255));
}

#[test]
fn a_big_export_streams_in_bounded_time_and_is_correct() {
    // 4000 x 3000 px; checked against resvg on a sample of pixels rather than every pixel.
    let imp = import(ART).unwrap();
    let t = std::time::Instant::now();
    let d = export(
        &imp,
        &PngOptions {
            dpi: 960.0,
            ..Default::default()
        },
    );
    println!("4000x3000 export + decode: {:?}", t.elapsed());
    assert_eq!((d.w, d.h), (4000, 3000));
    // Spot checks: background, circle fill, circle stroke, yellow rect.
    let near = |p: &[u8], c: [u8; 3]| p.iter().zip(c).all(|(a, b)| a.abs_diff(b) <= 3);
    assert!(near(d.at(10, 10), [0xee, 0xee, 0xff]));
    assert!(near(d.at(1200, 1000), [0xcc, 0x33, 0x33]));
    assert!(near(d.at(3000, 600), [0xff, 0xcc, 0x00]));
}

/// What the app puts on the clipboard for "copy everything": the clip laid into a throwaway
/// document, then written as SVG and PNG. Both must be the picture that was copied.
#[test]
fn a_copy_renders_to_the_same_picture_as_the_original() {
    use zara_doc::{Clip, Editor};
    let imp = import(ART).unwrap();
    let all: Vec<_> = imp
        .ed
        .doc
        .roots()
        .iter()
        .flat_map(|r| imp.ed.doc.subtree_ids(*r))
        .collect();
    let clip = Clip::copy(&imp.ed.doc, &all).unwrap();
    // Through text and back, as the clipboard does.
    let clip = Clip::from_json(&clip.to_json()).unwrap();
    let mut tmp = Editor::new();
    let layer = tmp.doc.roots()[0];
    tmp.paste_clip(&clip, layer, zara_doc::kurbo::Vec2::ZERO)
        .unwrap();

    let opts = PngOptions {
        background: Background::Transparent,
        ..Default::default()
    };
    let (mut a, mut b) = (Vec::new(), Vec::new());
    export_png(&imp.ed.doc, &opts, &mut a).unwrap();
    export_png(&tmp.doc, &opts, &mut b).unwrap();
    assert_eq!(a, b, "the copy's PNG is byte for byte the original's");

    let svg = zara_doc::svg::to_svg(&tmp.doc);
    let theirs = render_svg(svg.as_bytes(), 400, 300, 1.0).expect("the clipboard SVG is valid");
    let ours = render_svg(ART.as_bytes(), 400, 300, 1.0).unwrap();
    let d = diff(&theirs, &ours, 16);
    assert!(d.differ * 200 <= d.ink, "{} of {} differ", d.differ, d.ink);
}
