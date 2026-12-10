//! Shared helpers: render an imported document and the original SVG the same way and compare.
#![allow(dead_code)]

use resvg::{tiny_skia, usvg};
use zara_doc::{build_scene, Editor, ObjId};
use zara_interop::{import_svg, ImportOptions, SvgImport};
use zara_render::{
    Generation, Renderer, TileBuf, TileKey, TileRequest, VelloCpuRenderer, TILE_SIZE,
};

pub struct Imported {
    pub ed: Editor,
    pub layer: ObjId,
    pub import: SvgImport,
}

pub fn import(svg: &str) -> Result<Imported, zara_interop::ImportError> {
    import_bytes(svg.as_bytes())
}

pub fn import_bytes(data: &[u8]) -> Result<Imported, zara_interop::ImportError> {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let import = import_svg(&mut ed, layer, data, &ImportOptions::default())?;
    Ok(Imported { ed, layer, import })
}

/// Our render of the document: `w` x `h` pixels at `scale`, RGBA over white.
pub fn render_doc(ed: &Editor, w: u32, h: u32, scale: f32) -> Vec<u8> {
    let scene = build_scene(&ed.doc);
    let mut r = VelloCpuRenderer::new();
    let g = Generation::new();
    let mut out = vec![255u8; (w * h * 4) as usize];
    let mut buf = TileBuf::new();
    for ty in 0..h.div_ceil(TILE_SIZE) {
        for tx in 0..w.div_ceil(TILE_SIZE) {
            let req = TileRequest::new(
                TileKey {
                    zoom_level: 0,
                    x: tx as i32,
                    y: ty as i32,
                },
                scale,
            );
            r.render_tile(&scene, &req, &g.token(), &mut buf).unwrap();
            for y in 0..TILE_SIZE {
                let py = ty * TILE_SIZE + y;
                if py >= h {
                    break;
                }
                for x in 0..TILE_SIZE {
                    let px = tx * TILE_SIZE + x;
                    if px >= w {
                        break;
                    }
                    let s = ((y * TILE_SIZE + x) * 4) as usize;
                    let d = ((py * w + px) * 4) as usize;
                    out[d..d + 4].copy_from_slice(&buf.rgba[s..s + 4]);
                }
            }
        }
    }
    out
}

/// resvg's render of the original SVG, same size and scale, over white.
pub fn render_svg(data: &[u8], w: u32, h: u32, scale: f32) -> Option<Vec<u8>> {
    let opt = usvg::Options::default();
    let fonts = zara_interop::svg_import::font_resolver();
    let resolvers = usvg::Resolvers {
        font: &fonts,
        ..usvg::Resolvers::default()
    };
    let tree = usvg::Tree::from_data(data, &opt, &resolvers).ok()?;
    let mut pix = tiny_skia::Pixmap::new(w, h)?;
    pix.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pix.as_mut(),
    );
    Some(pix.data().to_vec())
}

pub struct Diff {
    /// Pixels where either side has ink.
    pub ink: usize,
    /// Of those, pixels that differ by more than the threshold in some channel.
    pub differ: usize,
    pub worst: u8,
}

pub fn diff(a: &[u8], b: &[u8], threshold: u8) -> Diff {
    let (mut ink, mut differ, mut worst) = (0, 0, 0u8);
    for (p, q) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        let d = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap();
        worst = worst.max(d);
        if p[..3] != [255, 255, 255] || q[..3] != [255, 255, 255] {
            ink += 1;
        }
        if d > threshold {
            differ += 1;
        }
    }
    Diff { ink, differ, worst }
}

/// Scale so the picture is about `target` pixels wide, and the pixel size at that scale.
pub fn fit(size: (f64, f64), target: f64) -> (f32, u32, u32) {
    let scale = (target / size.0.max(size.1)).clamp(0.25, 64.0) as f32;
    (
        scale,
        (size.0 * f64::from(scale)).ceil() as u32,
        (size.1 * f64::from(scale)).ceil() as u32,
    )
}

/// Import `svg` and compare our render to resvg's.
pub fn compare(svg: &str, target: f64) -> (Diff, Imported) {
    let imp = import(svg).unwrap_or_else(|e| panic!("import failed: {e}\n{svg}"));
    let (scale, w, h) = fit(imp.import.size, target);
    let ours = render_doc(&imp.ed, w, h, scale);
    let theirs = render_svg(svg.as_bytes(), w, h, scale).expect("resvg renders it");
    (diff(&ours, &theirs, 48), imp)
}
