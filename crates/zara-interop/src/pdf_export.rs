//! PDF export: one page, true vector.
//!
//! The page is built from the same flattened scene the canvas and the PNG export draw (paint
//! order, transforms, gradients, strokes with joins, caps and dashes), so the PDF matches what
//! is on screen. Document units are CSS pixels; the page is in points (1 px = 0.75 pt), so a
//! 96-px square is exactly 1 inch. Text is already outlines, so no fonts are embedded.
//!
//! A see-through shape is drawn as one thing: a flat value is a transparency group with that
//! opacity, a gradient is a luminosity soft mask (grey level = opacity) in the shape's own space.

use std::fmt;
use std::sync::Arc;

use krilla::color::rgb;
use krilla::geom::{PathBuilder, Transform};
use krilla::mask::{Mask, MaskType};
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{
    Fill, FillRule, LineCap, LineJoin, LinearGradient, Paint as PdfPaint, RadialGradient,
    SpreadMethod, Stop, Stroke, StrokeDash,
};
use krilla::Document;
use zara_doc::kurbo::Shape;
use zara_doc::kurbo::{Affine, BezPath, PathEl, Rect};
use zara_doc::{build_scene, Document as Doc};
use zara_render::{Alpha, Cap, Join};
use zara_render::{Paint, PathObj};

use crate::png_export::content_area;

#[derive(Clone, Debug)]
pub struct PdfOptions {
    /// The part of the document to put on the page, in document units. `None` = everything
    /// visible, strokes included.
    pub area: Option<Rect>,
    /// Empty space added around the area, in document units.
    pub margin: f64,
    pub title: Option<String>,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self {
            area: None,
            margin: 0.0,
            title: None,
        }
    }
}

#[derive(Debug)]
pub enum PdfError {
    Empty,
    /// PDF pages are limited to 14400 pt (200 inches) on a side.
    TooLarge {
        width_pt: f64,
        height_pt: f64,
    },
    Write(String),
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PdfError::Empty => write!(f, "There is nothing visible to export"),
            PdfError::TooLarge {
                width_pt,
                height_pt,
            } => write!(
                f,
                "A {:.0} x {:.0} inch page is too large (the PDF limit is 200 inches on a side)",
                width_pt / 72.0,
                height_pt / 72.0
            ),
            PdfError::Write(e) => write!(f, "Could not create the PDF: {e}"),
        }
    }
}

impl std::error::Error for PdfError {}

/// Points per document unit.
pub const PT_PER_UNIT: f64 = 0.75;
const MAX_PT: f64 = 14_400.0;

/// The page size (in points) an export of `area` plus `margin` would have.
pub fn page_size(area: Rect, margin: f64) -> (f64, f64) {
    (
        (area.width() + 2.0 * margin) * PT_PER_UNIT,
        (area.height() + 2.0 * margin) * PT_PER_UNIT,
    )
}

pub fn export_pdf(doc: &Doc, opts: &PdfOptions) -> Result<Vec<u8>, PdfError> {
    let scene = build_scene(doc);
    let area = match opts.area {
        Some(a) => a,
        None => content_area(doc).ok_or(PdfError::Empty)?,
    };
    let margin = opts.margin.max(0.0);
    let (wpt, hpt) = page_size(area, margin);
    if wpt > MAX_PT || hpt > MAX_PT {
        return Err(PdfError::TooLarge {
            width_pt: wpt,
            height_pt: hpt,
        });
    }
    let settings = PageSettings::from_wh(wpt.max(1.0) as f32, hpt.max(1.0) as f32)
        .ok_or_else(|| PdfError::Write("bad page size".into()))?;

    let mut pdf = Document::new();
    let mut meta = Metadata::new().creator("Zara".to_string());
    if let Some(t) = &opts.title {
        meta = meta.title(t.clone());
    }
    pdf.set_metadata(meta);
    let mut page = pdf.start_page_with(settings);
    {
        let mut surface = page.surface();
        // Document units -> points, with the area's corner (less the margin) at the page origin.
        let base =
            Affine::scale(PT_PER_UNIT) * Affine::translate((margin - area.x0, margin - area.y0));
        // Clips stay open across consecutive objects that share them (one clipped group).
        let mut open: Option<Arc<Vec<BezPath>>> = None;
        let mut depth = 0;
        let mut visible = true;
        for obj in scene.objects.iter() {
            if scene.hidden.contains(&obj.id) {
                continue;
            }
            let same = match (&open, &obj.clips) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            };
            if !same {
                for _ in 0..depth {
                    surface.pop();
                }
                depth = 0;
                visible = true;
                open = obj.clips.clone();
                for clip in obj.clips.iter().flat_map(|c| c.iter()) {
                    match path(&(base * clip.clone())) {
                        Some(p) => {
                            surface.push_clip_path(&p, &FillRule::NonZero);
                            depth += 1;
                        }
                        // A clip with no area lets nothing through.
                        None => visible = false,
                    }
                }
            }
            if visible {
                draw_object(&mut surface, obj, base);
            }
        }
        for _ in 0..depth {
            surface.pop();
        }
        surface.finish();
    }
    page.finish();
    pdf.finish().map_err(|e| PdfError::Write(format!("{e:?}")))
}

fn transform(a: Affine) -> Transform {
    let c = a.as_coeffs();
    Transform::from_row(
        c[0] as f32,
        c[1] as f32,
        c[2] as f32,
        c[3] as f32,
        c[4] as f32,
        c[5] as f32,
    )
}

fn path(p: &BezPath) -> Option<krilla::geom::Path> {
    let mut b = PathBuilder::new();
    for el in p.elements() {
        match *el {
            PathEl::MoveTo(q) => b.move_to(q.x as f32, q.y as f32),
            PathEl::LineTo(q) => b.line_to(q.x as f32, q.y as f32),
            PathEl::QuadTo(c, q) => b.quad_to(c.x as f32, c.y as f32, q.x as f32, q.y as f32),
            PathEl::CurveTo(c1, c2, q) => b.cubic_to(
                c1.x as f32,
                c1.y as f32,
                c2.x as f32,
                c2.y as f32,
                q.x as f32,
                q.y as f32,
            ),
            PathEl::ClosePath => b.close(),
        }
    }
    b.finish()
}

fn norm(v: f32) -> NormalizedF32 {
    NormalizedF32::new(v.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE)
}

fn stops(stops: &[zara_render::Stop]) -> Vec<Stop> {
    stops
        .iter()
        .map(|s| Stop {
            offset: norm(s.offset),
            color: rgb::Color::new(s.color[0], s.color[1], s.color[2]).into(),
            opacity: norm(f32::from(s.color[3]) / 255.0),
        })
        .collect()
}

/// A paint as the PDF wants it, plus the extra opacity a solid colour's alpha becomes.
fn paint(p: &Paint) -> Option<(PdfPaint, NormalizedF32)> {
    match p {
        Paint::Solid(c) => {
            if c[3] == 0 {
                return None;
            }
            Some((
                rgb::Color::new(c[0], c[1], c[2]).into(),
                norm(f32::from(c[3]) / 255.0),
            ))
        }
        Paint::Linear {
            p0,
            p1,
            transform: t,
            stops: s,
        } => {
            if s.is_empty() {
                return None;
            }
            Some((
                LinearGradient {
                    x1: p0.x as f32,
                    y1: p0.y as f32,
                    x2: p1.x as f32,
                    y2: p1.y as f32,
                    transform: transform(*t),
                    spread_method: SpreadMethod::Pad,
                    stops: stops(s),
                    anti_alias: false,
                }
                .into(),
                NormalizedF32::ONE,
            ))
        }
        Paint::Radial {
            center,
            radius,
            transform: t,
            stops: s,
        } => {
            if s.is_empty() {
                return None;
            }
            Some((
                RadialGradient {
                    fx: center.x as f32,
                    fy: center.y as f32,
                    fr: 0.0,
                    cx: center.x as f32,
                    cy: center.y as f32,
                    cr: *radius as f32,
                    transform: transform(*t),
                    spread_method: SpreadMethod::Pad,
                    stops: stops(s),
                    anti_alias: false,
                }
                .into(),
                NormalizedF32::ONE,
            ))
        }
    }
}

/// A luminosity mask for `alpha` over `area` (the object's own space): a grey gradient, brighter
/// the more opaque. `None` if there is nothing to spread a gradient over.
fn fade_mask(
    surface: &mut krilla::surface::Surface<'_>,
    alpha: &Alpha,
    area: Rect,
) -> Option<Mask> {
    let (grey, _) = paint(&alpha.paint(true)?)?;
    let rect = path(&area.to_path(0.1))?;
    let mut builder = surface.stream_builder();
    {
        let mut s = builder.surface();
        s.set_fill(Some(Fill {
            paint: grey,
            opacity: NormalizedF32::ONE,
            rule: FillRule::NonZero,
        }));
        s.set_stroke(None);
        s.draw_path(&rect);
        s.finish();
    }
    Some(Mask::new(builder.finish(), MaskType::Luminosity))
}

fn draw_object(surface: &mut krilla::surface::Surface<'_>, obj: &PathObj, base: Affine) {
    let local;
    let geometry = match &obj.path {
        Some(p) => p.as_ref(),
        None => {
            // A rectangle stored as just its box (world space, so no object transform).
            let b = obj.bounds;
            let mut r = BezPath::new();
            r.move_to((b.x0 as f64, b.y0 as f64));
            r.line_to((b.x1 as f64, b.y0 as f64));
            r.line_to((b.x1 as f64, b.y1 as f64));
            r.line_to((b.x0 as f64, b.y1 as f64));
            r.close_path();
            local = r;
            &local
        }
    };
    let Some(p) = path(geometry) else { return };
    let t = if obj.path.is_some() {
        base * obj.transform
    } else {
        base
    };
    surface.push_transform(&transform(t));
    // See-through: the whole object (picture, fill and stroke) goes through one layer.
    let mut layers = 0;
    match obj.alpha {
        None => {}
        Some(Alpha::Flat(a)) => {
            if a <= 0.0 {
                surface.pop();
                return;
            }
            surface.push_opacity(norm(a));
            layers += 1;
        }
        Some(gradient) => {
            // The object's box in its own space, strokes included, and a little more.
            let world = Rect::new(
                f64::from(obj.bounds.x0),
                f64::from(obj.bounds.y0),
                f64::from(obj.bounds.x1),
                f64::from(obj.bounds.y1),
            );
            let area = if obj.path.is_some() {
                if obj.transform.determinant().abs() < 1e-12 || !obj.transform.is_finite() {
                    surface.pop();
                    return;
                }
                obj.transform.inverse().transform_rect_bbox(world)
            } else {
                world
            }
            .inflate(2.0, 2.0);
            match fade_mask(surface, &gradient, area) {
                Some(mask) => {
                    surface.push_mask(mask);
                    layers += 1;
                }
                // Nothing to spread the gradient over: the object is not visible.
                None => {
                    surface.pop();
                    return;
                }
            }
        }
    }
    if let Some(img) = &obj.image {
        // The picture fills the geometry's box; PDF images are drawn into a w x h box at the
        // origin, so move to the box's corner first.
        let b = geometry.control_box();
        if let (Some(size), Ok(image)) = (
            krilla::geom::Size::from_wh(b.width() as f32, b.height() as f32),
            krilla::image::Image::from_png(img.png.clone().into(), true),
        ) {
            surface.push_transform(&transform(Affine::translate((b.x0, b.y0))));
            surface.draw_image(image, size);
            surface.pop();
        }
    }
    if let Some((pt, opacity)) = obj.fill.as_ref().and_then(paint) {
        surface.set_fill(Some(Fill {
            paint: pt,
            opacity,
            rule: FillRule::NonZero,
        }));
        surface.set_stroke(None);
        surface.draw_path(&p);
    }
    if let Some(s) = &obj.stroke {
        if let Some((pt, opacity)) = paint(&s.paint) {
            if s.width > 0.0 {
                surface.set_fill(None);
                surface.set_stroke(Some(Stroke {
                    paint: pt,
                    width: s.width as f32,
                    miter_limit: s.miter_limit as f32,
                    line_cap: match s.cap {
                        Cap::Butt => LineCap::Butt,
                        Cap::Round => LineCap::Round,
                        Cap::Square => LineCap::Square,
                    },
                    line_join: match s.join {
                        Join::Bevel => LineJoin::Bevel,
                        Join::Round => LineJoin::Round,
                        Join::Miter => LineJoin::Miter,
                    },
                    opacity,
                    dash: s.dash.as_ref().and_then(|(a, o)| {
                        let array: Vec<f32> = a.iter().map(|v| *v as f32).collect();
                        (array.iter().any(|v| *v > 0.0)).then_some(StrokeDash {
                            array,
                            offset: *o as f32,
                        })
                    }),
                }));
                surface.draw_path(&p);
            }
        }
    }
    for _ in 0..layers {
        surface.pop();
    }
    surface.pop();
}
