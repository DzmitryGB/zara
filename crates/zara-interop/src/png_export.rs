//! PNG export: renders the document with the same tile renderer the canvas uses, at any DPI.
//!
//! Document units are CSS pixels (96 per inch), as in the SVG export, so `dpi / 96` is the scale.
//! The image is produced one strip of tiles at a time and streamed into the encoder, so the
//! memory needed is a strip (width x 256 pixels), not the whole image, and the tiles of a
//! strip are rendered on all cores.

use std::fmt;
use std::io::Write;

use zara_doc::build_scene;
use zara_doc::kurbo::Rect;
use zara_doc::Document;
use zara_render::{
    Generation, Renderer, Scene, TileBuf, TileKey, TileRequest, VelloCpuRenderer, TILE_SIZE,
};

/// What goes behind the artwork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    White,
    /// Keep the alpha channel.
    Transparent,
    Color(u8, u8, u8),
}

#[derive(Clone, Debug)]
pub struct PngOptions {
    /// Dots per inch; 96 gives one pixel per document unit.
    pub dpi: f64,
    pub background: Background,
    /// The part of the document to export, in document units. `None` = everything visible,
    /// strokes included.
    pub area: Option<Rect>,
}

impl Default for PngOptions {
    fn default() -> Self {
        Self {
            dpi: 96.0,
            background: Background::White,
            area: None,
        }
    }
}

#[derive(Debug)]
pub enum PngError {
    /// Nothing visible to export (and no area given).
    Empty,
    /// DPI is not a usable number.
    BadDpi,
    /// Larger than [`MAX_SIDE`] pixels on a side.
    TooLarge {
        width: u64,
        height: u64,
    },
    Encode(String),
}

impl fmt::Display for PngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PngError::Empty => write!(f, "There is nothing visible to export"),
            PngError::BadDpi => write!(f, "The resolution must be between 1 and 4800 dpi"),
            PngError::TooLarge { width, height } => write!(
                f,
                "A {width} x {height} pixel image is too large (the limit is {MAX_SIDE} pixels on a side); lower the resolution"
            ),
            PngError::Encode(e) => write!(f, "Could not write the image: {e}"),
        }
    }
}

impl std::error::Error for PngError {}

/// Longest side we will render, in pixels.
pub const MAX_SIDE: u64 = 32_768;

/// Everything visible, with strokes, rounded out to whole document units; `None` if empty.
pub fn content_area(doc: &Document) -> Option<Rect> {
    area_of(&build_scene(doc))
}

fn area_of(scene: &Scene) -> Option<Rect> {
    scene
        .objects
        .iter()
        .map(|o| {
            Rect::new(
                o.bounds.x0 as f64,
                o.bounds.y0 as f64,
                o.bounds.x1 as f64,
                o.bounds.y1 as f64,
            )
        })
        .reduce(|a, b| a.union(b))
        .map(|b| Rect::new(b.x0.floor(), b.y0.floor(), b.x1.ceil(), b.y1.ceil()))
}

/// The pixel size an export would have.
pub fn pixel_size(area: Rect, dpi: f64) -> Result<(u32, u32), PngError> {
    if !(1.0..=4800.0).contains(&dpi) || !dpi.is_finite() {
        return Err(PngError::BadDpi);
    }
    let k = dpi / 96.0;
    let w = (area.width() * k).ceil().max(1.0) as u64;
    let h = (area.height() * k).ceil().max(1.0) as u64;
    if w > MAX_SIDE || h > MAX_SIDE {
        return Err(PngError::TooLarge {
            width: w,
            height: h,
        });
    }
    Ok((w as u32, h as u32))
}

/// Render `doc` as a PNG into `out`; returns the image size in pixels.
pub fn export_png<W: Write>(
    doc: &Document,
    opts: &PngOptions,
    out: W,
) -> Result<(u32, u32), PngError> {
    let scene = build_scene(doc);
    let area = match opts.area {
        Some(a) => a,
        None => area_of(&scene).ok_or(PngError::Empty)?,
    };
    let (w, h) = pixel_size(area, opts.dpi)?;
    let scale = (opts.dpi / 96.0) as f32;
    let alpha = opts.background == Background::Transparent;

    let mut info = png::Info::with_size(w, h);
    info.color_type = if alpha {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    };
    info.bit_depth = png::BitDepth::Eight;
    let per_metre = (opts.dpi / 0.0254).round() as u32;
    info.pixel_dims = Some(png::PixelDimensions {
        xppu: per_metre,
        yppu: per_metre,
        unit: png::Unit::Meter,
    });
    let enc = png::Encoder::with_info(out, info).map_err(|e| PngError::Encode(e.to_string()))?;
    let mut writer = enc
        .write_header()
        .map_err(|e| PngError::Encode(e.to_string()))?;
    let mut stream = writer
        .stream_writer()
        .map_err(|e| PngError::Encode(e.to_string()))?;

    let (tiles_x, tiles_y) = (w.div_ceil(TILE_SIZE), h.div_ceil(TILE_SIZE));
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(tiles_x as usize)
        .max(1);
    let gen = Generation::new();
    let offset = (-(area.x0 as f32), -(area.y0 as f32));
    let bg = match opts.background {
        Background::Color(r, g, b) => (r as u32, g as u32, b as u32),
        _ => (255, 255, 255),
    };
    let bpp = if alpha { 4 } else { 3 };

    for ty in 0..tiles_y {
        // Render this strip's tiles, spread over the threads.
        let mut tiles: Vec<Option<Vec<u8>>> = vec![None; tiles_x as usize];
        std::thread::scope(|s| {
            let mut handles = Vec::new();
            for chunk in tiles
                .chunks_mut((tiles_x as usize).div_ceil(threads))
                .enumerate()
            {
                let (ci, slots) = chunk;
                let first = ci * (tiles_x as usize).div_ceil(threads);
                let (scene, token) = (&scene, gen.token());
                handles.push(s.spawn(move || {
                    let mut r = VelloCpuRenderer::new();
                    let mut buf = TileBuf::new();
                    for (k, slot) in slots.iter_mut().enumerate() {
                        let key = TileKey {
                            zoom_level: 0,
                            x: (first + k) as i32,
                            y: ty as i32,
                        };
                        let req = TileRequest::new(key, scale)
                            .with_offset(offset.0, offset.1)
                            .as_layer();
                        if r.render_tile(scene, &req, &token, &mut buf).is_ok() {
                            *slot = Some(buf.rgba.clone());
                        }
                    }
                }));
            }
            for h in handles {
                let _ = h.join();
            }
        });

        let rows = (h - ty * TILE_SIZE).min(TILE_SIZE);
        let mut strip = vec![0u8; (rows * w) as usize * bpp];
        for (tx, tile) in tiles.iter().enumerate() {
            let tile = tile
                .as_ref()
                .ok_or_else(|| PngError::Encode("rendering failed".into()))?;
            let x0 = tx as u32 * TILE_SIZE;
            let cols = (w - x0).min(TILE_SIZE);
            for y in 0..rows {
                for x in 0..cols {
                    let s = ((y * TILE_SIZE + x) * 4) as usize;
                    let d = ((y * w + x0 + x) as usize) * bpp;
                    let (r, g, b, a) = (
                        tile[s] as u32,
                        tile[s + 1] as u32,
                        tile[s + 2] as u32,
                        tile[s + 3] as u32,
                    );
                    if alpha {
                        // The renderer's pixels are premultiplied; PNG wants straight alpha.
                        let un =
                            |c: u32| ((c * 255 + a / 2).checked_div(a).unwrap_or(0)).min(255) as u8;
                        strip[d..d + 4].copy_from_slice(&[un(r), un(g), un(b), a as u8]);
                    } else {
                        // Premultiplied colour over the background.
                        let over =
                            |c: u32, back: u32| (c + (back * (255 - a) + 127) / 255).min(255) as u8;
                        strip[d..d + 3].copy_from_slice(&[
                            over(r, bg.0),
                            over(g, bg.1),
                            over(b, bg.2),
                        ]);
                    }
                }
            }
        }
        stream
            .write_all(&strip)
            .map_err(|e| PngError::Encode(e.to_string()))?;
    }
    stream
        .finish()
        .map_err(|e| PngError::Encode(e.to_string()))?;
    Ok((w, h))
}
