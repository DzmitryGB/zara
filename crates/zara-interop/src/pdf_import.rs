//! PDF import through hayro.
//!
//! hayro parses the file and runs each page's content stream; this module implements its
//! `Device` trait so that what the page draws becomes document objects:
//!
//! * paths with solid, axial-gradient and radial-gradient fills and strokes (width, joins,
//!   caps, miter limit, dashes); even-odd fills become the equivalent non-zero outline;
//! * clipping, as clip outlines on groups (the same data an SVG clip path imports to);
//! * transforms: every object keeps the geometry it was drawn with and carries the page
//!   transform, so stroke widths and gradients stay exact;
//! * text, as one outline object per run of glyphs (embedded and standard fonts, Type 3
//!   fonts through their own drawing operations);
//! * raster images (and image masks painted in their colour) as image objects;
//! * transparency groups, by fading each shape inside (exact unless shapes overlap).
//!
//! What is not imported is reported, never dropped silently: soft masks, blend modes, tiling
//! patterns and mesh shadings.
//!
//! A page becomes one group named "Page N", clipped to its crop box, in pixels (96 per inch).
//! Several pages are laid out side by side.

use std::collections::BTreeMap;

use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::pattern::Pattern;
use hayro_interpret::shading::ShadingType;
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, FillRule, Image, ImageData,
    ImageDrawProps, InterpreterCache, InterpreterSettings, MaskType, Paint as PdfPaint, SoftMask,
};
use hayro_syntax::Pdf;
use zara_doc::fillrule::even_odd_to_non_zero;
use zara_doc::kurbo::{Affine, BezPath, Cap as KCap, Join as KJoin, Point, Rect, Shape};
use zara_doc::{
    Cap, Command, Dash, DocError, Editor, GradientStop, ImageData as DocImage, Join, Kind, Node,
    ObjId, Paint, Stroke, Style, SubTree,
};

use crate::svg_import::ImportReport;

/// PDF points to document pixels.
const PX_PER_PT: f64 = 96.0 / 72.0;
/// Colour stops sampled from a shading's function.
const SHADING_STOPS: usize = 24;
/// Gap between pages laid out side by side, in pixels.
const PAGE_GAP: f64 = 48.0;
/// Most pages one import will take.
pub const MAX_PAGES: usize = 500;

/// How to place and name the imported pages.
#[derive(Clone, Debug)]
pub struct PdfImportOptions {
    /// Name of the group everything is imported into (usually the file name).
    pub name: String,
    /// The pages to import, 0-based, in the order they are laid out. Empty means the first.
    pub pages: Vec<usize>,
    /// Place the imported content's centre here; otherwise its top-left corner is at `origin`.
    pub center: Option<Point>,
    pub origin: Point,
}

impl Default for PdfImportOptions {
    fn default() -> Self {
        Self {
            name: "PDF".to_string(),
            pages: Vec::new(),
            center: None,
            origin: Point::ZERO,
        }
    }
}

#[derive(Debug)]
pub enum PdfImportError {
    /// Not a PDF, damaged beyond repair, or encrypted with a password we do not have.
    Parse(String),
    /// The document has no pages.
    NoPages,
    /// A requested page does not exist (1-based number, page count).
    NoSuchPage(usize, usize),
    /// Too many pages in one go.
    TooManyPages,
    /// The chosen pages draw nothing we can import.
    Empty,
    Doc(DocError),
}

impl std::fmt::Display for PdfImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PdfImportError::Parse(e) => write!(f, "Not a readable PDF: {e}"),
            PdfImportError::NoPages => write!(f, "The PDF has no pages"),
            PdfImportError::NoSuchPage(p, n) => write!(f, "The PDF has {n} pages, not {p}"),
            PdfImportError::TooManyPages => {
                write!(f, "At most {MAX_PAGES} pages can be imported at once")
            }
            PdfImportError::Empty => write!(f, "The chosen pages have nothing to import"),
            PdfImportError::Doc(e) => write!(f, "{e:?}"),
        }
    }
}

impl std::error::Error for PdfImportError {}

impl From<DocError> for PdfImportError {
    fn from(e: DocError) -> Self {
        PdfImportError::Doc(e)
    }
}

/// What a PDF contains, for choosing pages.
#[derive(Clone, Debug)]
pub struct PdfInfo {
    /// Page sizes in document pixels (width, height), in page order.
    pub pages: Vec<(f64, f64)>,
}

fn open(data: &[u8]) -> Result<Pdf, PdfImportError> {
    Pdf::new(data.to_vec()).map_err(|e| PdfImportError::Parse(e.to_string()))
}

/// Read the page count and sizes without importing anything.
pub fn pdf_info(data: &[u8]) -> Result<PdfInfo, PdfImportError> {
    let pdf = open(data)?;
    let pages: Vec<(f64, f64)> = pdf
        .pages()
        .iter()
        .map(|p| {
            let (w, h) = p.render_dimensions();
            (f64::from(w) * PX_PER_PT, f64::from(h) * PX_PER_PT)
        })
        .collect();
    if pages.is_empty() {
        return Err(PdfImportError::NoPages);
    }
    Ok(PdfInfo { pages })
}

/// A finished import.
#[derive(Debug)]
pub struct PdfImport {
    /// The group holding the pages.
    pub root: ObjId,
    /// The imported area's size in document units.
    pub size: (f64, f64),
    pub report: ImportReport,
    /// The area that needs repainting.
    pub dirty: Option<Rect>,
}

/// Import pages of `data` as a new group at the top of `parent`, as one undo step.
pub fn import_pdf(
    ed: &mut Editor,
    parent: ObjId,
    data: &[u8],
    opts: &PdfImportOptions,
) -> Result<PdfImport, PdfImportError> {
    let pdf = open(data)?;
    let pages = pdf.pages();
    if pages.is_empty() {
        return Err(PdfImportError::NoPages);
    }
    let wanted: Vec<usize> = if opts.pages.is_empty() {
        vec![0]
    } else {
        opts.pages.clone()
    };
    if wanted.len() > MAX_PAGES {
        return Err(PdfImportError::TooManyPages);
    }
    if let Some(&bad) = wanted.iter().find(|&&p| p >= pages.len()) {
        return Err(PdfImportError::NoSuchPage(bad + 1, pages.len()));
    }

    let root_id = ed.doc.alloc_id();
    let mut root = Node::new(root_id, Kind::Group { children: vec![] });
    root.name = Some(opts.name.clone());
    let mut imp = Importer {
        ed,
        nodes: vec![root],
        stack: vec![0],
        opacity: vec![1.0],
        opened_at: vec![0],
        shapes: 0,
        groups: 0,
        notes: BTreeMap::new(),
    };

    let cache = InterpreterCache::new();
    let (mut x, mut height) = (0.0_f64, 0.0_f64);
    for &index in &wanted {
        let page = &pages[index];
        let (w, h) = page.render_dimensions();
        let (w, h) = (f64::from(w) * PX_PER_PT, f64::from(h) * PX_PER_PT);
        let initial = Affine::scale(PX_PER_PT) * to_affine(page.initial_transform(true));
        let bbox = Rect::new(0.0, 0.0, w, h);

        // One group per page, moved to its place in the row and cut to the page.
        let gid = imp.ed.doc.alloc_id();
        let mut g = Node::new(gid, Kind::Group { children: vec![] })
            .with_transform(Affine::translate((x, 0.0)))
            .with_clip(bbox.to_path(0.1));
        g.name = Some(format!("Page {}", index + 1));
        let before = imp.shapes;
        let gi = imp.push(0, g);
        imp.groups += 1;
        imp.stack.push(gi);

        let settings = InterpreterSettings {
            warning_sink: std::sync::Arc::new(|_| {}),
            ..InterpreterSettings::default()
        };
        let mut ctx = Context::new(initial, bbox, &cache, pdf.xref(), settings);
        hayro_interpret::interpret_page(page, &mut ctx, &mut imp);
        // Whatever the page left open (unbalanced content streams) is closed here.
        imp.stack.truncate(1);
        imp.opacity.truncate(1);
        imp.opened_at.truncate(1);

        if imp.shapes == before && wanted.len() > 1 {
            imp.note("page with nothing to import left empty");
        }
        x += w + PAGE_GAP;
        height = height.max(h);
    }
    let width = (x - PAGE_GAP).max(0.0);

    if imp.shapes == 0 {
        return Err(PdfImportError::Empty);
    }
    let origin = opts.center.map_or(opts.origin, |c| {
        Point::new(c.x - width * 0.5, c.y - height * 0.5)
    });
    imp.nodes[0].transform = Affine::translate((origin.x, origin.y));

    let report = imp.report();
    let nodes = std::mem::take(&mut imp.nodes);
    let count = ed
        .doc
        .node(parent)
        .ok_or(DocError::NoSuchNode(parent))?
        .kind
        .children()
        .len();
    let dirty = ed.exec(Command::Add {
        parent: Some(parent),
        index: count,
        subtree: SubTree { nodes },
    })?;
    Ok(PdfImport {
        root: root_id,
        size: (width, height),
        report,
        dirty,
    })
}

/// hayro's own transform type to a kurbo one (they share the six coefficients).
fn to_affine(t: hayro_syntax::transform::Transform) -> Affine {
    Affine::new(t.as_coeffs())
}

struct Importer<'e> {
    ed: &'e mut Editor,
    /// Pre-order, root first; every node's `parent` is set, and children lists are filled
    /// in as they are created.
    nodes: Vec<Node>,
    /// Indices of the open groups, innermost last (clips and pages).
    stack: Vec<usize>,
    /// Fade factors of the open transparency groups, innermost last, and how many shapes had
    /// been imported when each opened.
    opacity: Vec<f32>,
    opened_at: Vec<usize>,
    shapes: usize,
    groups: usize,
    notes: BTreeMap<&'static str, usize>,
}

impl Importer<'_> {
    fn note(&mut self, what: &'static str) {
        *self.notes.entry(what).or_insert(0) += 1;
    }

    fn report(&self) -> ImportReport {
        ImportReport {
            shapes: self.shapes,
            groups: self.groups,
            notes: self
                .notes
                .iter()
                .map(|(what, n)| {
                    if *n == 1 {
                        format!("1 time: {what}")
                    } else {
                        format!("{n} times: {what}")
                    }
                })
                .collect(),
        }
    }

    fn push(&mut self, parent: usize, mut node: Node) -> usize {
        let pid = self.nodes[parent].id;
        node.parent = Some(pid);
        let id = node.id;
        let idx = self.nodes.len();
        self.nodes.push(node);
        if let Kind::Group { children } = &mut self.nodes[parent].kind {
            children.push(id);
        }
        idx
    }

    fn fade(&self) -> f32 {
        self.opacity.iter().product()
    }

    fn top(&self) -> usize {
        *self.stack.last().unwrap_or(&0)
    }

    /// Check what a draw call asks for that we cannot do, and say so.
    fn check(&mut self, soft_mask: &Option<SoftMask<'_>>, blend: BlendMode) {
        if soft_mask.is_some() {
            self.note("soft mask ignored");
        }
        if blend != BlendMode::Normal {
            self.note("blend mode ignored (drawn normally)");
        }
    }

    /// A document paint for a PDF paint drawn on a node with transform `t`; `None` when the
    /// paint cannot be reproduced (it is then reported and the shape is not filled with it).
    fn paint(&mut self, p: &PdfPaint<'_>, t: Affine) -> Option<Paint> {
        let fade = self.fade();
        self.paint_faded(p, t, fade)
    }

    fn paint_faded(&mut self, p: &PdfPaint<'_>, t: Affine, fade: f32) -> Option<Paint> {
        match p {
            PdfPaint::Color(c) => Some(Paint::Solid(faded(c.to_rgba().to_rgba8(), fade))),
            PdfPaint::Pattern(pat) => match pat.as_ref() {
                Pattern::Shading(sp) => {
                    let ShadingType::RadialAxial {
                        coords,
                        domain,
                        function,
                        extend,
                        axial,
                    } = sp.shading.shading_type.as_ref()
                    else {
                        self.note("mesh or function shading skipped");
                        return None;
                    };
                    // The pattern matrix maps pattern space to the page; the gradient lives in
                    // the object's own space.
                    if t.determinant().abs() < 1e-12 {
                        return None;
                    }
                    let to_local = t.inverse() * sp.matrix;
                    let n = function.num_outputs().max(1);
                    let mut stops = Vec::with_capacity(SHADING_STOPS);
                    let mut comps = vec![0.0_f32; n];
                    for i in 0..SHADING_STOPS {
                        let f = i as f32 / (SHADING_STOPS - 1) as f32;
                        let tt = domain[0] + (domain[1] - domain[0]) * f;
                        comps.iter_mut().for_each(|c| *c = 0.0);
                        function.eval(&[tt], &mut comps)?;
                        let c = sp.shading.color_space.to_rgba(&comps, sp.opacity * fade);
                        stops.push(GradientStop {
                            offset: f,
                            color: c.to_rgba8(),
                        });
                    }
                    if !(extend[0] && extend[1]) {
                        self.note("shading that does not extend is drawn extended");
                    }
                    let pt = |x: f32, y: f32| Point::new(f64::from(x), f64::from(y));
                    Some(if *axial {
                        Paint::Linear {
                            p0: pt(coords[0], coords[1]),
                            p1: pt(coords[2], coords[3]),
                            transform: to_local,
                            stops,
                        }
                    } else {
                        if coords[2] > 1e-6 || (coords[0], coords[1]) != (coords[3], coords[4]) {
                            self.note(
                                "radial shading with an offset or inner circle drawn centred",
                            );
                        }
                        Paint::Radial {
                            center: pt(coords[3], coords[4]),
                            radius: f64::from(coords[5]),
                            transform: to_local,
                            stops,
                        }
                    })
                }
                Pattern::Tiling(_) => {
                    self.note("tiling pattern skipped");
                    None
                }
            },
        }
    }

    fn style<'a>(&mut self, props: &DrawProps<'a>, mode: &DrawMode, t: Affine) -> Option<Style> {
        let mut style = Style::default();
        let (fill, stroke) = match mode {
            DrawMode::Fill(_) => (true, None),
            DrawMode::Stroke(s) => (false, Some(s)),
            DrawMode::FillAndStroke(_, s) => (true, Some(s)),
            DrawMode::Invisible => return None,
        };
        let mask = props.soft_mask.as_ref().map(|m| self.mask_effect(m, t));
        let mut unmasked = false;
        let mut with_mask = |paint: Paint| match &mask {
            None => Some(paint),
            Some(m) => match m.as_ref().and_then(|m| masked(&paint, m)) {
                Some(p) => Some(p),
                None => {
                    unmasked = true;
                    Some(paint)
                }
            },
        };
        if fill {
            style.fill = self.paint(&props.paint, t).and_then(&mut with_mask);
        }
        if let Some(s) = stroke {
            if let Some(paint) = self.paint(&props.paint, t).and_then(&mut with_mask) {
                style.stroke = Some(Stroke {
                    paint,
                    width: f64::from(s.line_width),
                    join: match s.line_join {
                        KJoin::Bevel => Join::Bevel,
                        KJoin::Round => Join::Round,
                        KJoin::Miter => Join::Miter,
                    },
                    cap: match s.line_cap {
                        KCap::Butt => Cap::Butt,
                        KCap::Round => Cap::Round,
                        KCap::Square => Cap::Square,
                    },
                    miter_limit: f64::from(s.miter_limit),
                    dash: (s.dash_array.iter().any(|d| *d > 0.0)).then(|| Dash {
                        pattern: s.dash_array.iter().map(|d| f64::from(*d)).collect(),
                        offset: f64::from(s.dash_offset),
                    }),
                });
            }
        }
        if unmasked {
            self.note("soft mask ignored");
        }
        (style.fill.is_some() || style.stroke.is_some()).then_some(style)
    }

    /// What a soft mask does to a shape, if that is simple: a single flat colour or a single
    /// gradient (how design tools write gradients with transparency). `None` for anything else.
    fn mask_effect<'a>(&mut self, mask: &SoftMask<'a>, t: Affine) -> Option<MaskEffect> {
        let mut probe = MaskProbe::default();
        mask.interpret(&mut probe);
        if probe.complex || probe.paints.len() != 1 {
            return None;
        }
        let luminosity = mask.mask_type() == MaskType::Luminosity;
        let value = |c: [u8; 4]| -> u8 {
            let a = f32::from(c[3]) / 255.0;
            let v = if luminosity {
                (0.3 * f32::from(c[0]) + 0.59 * f32::from(c[1]) + 0.11 * f32::from(c[2])) / 255.0
            } else {
                1.0
            };
            (v * a * 255.0 + 0.5) as u8
        };
        let as_alpha = |stops: &[GradientStop]| -> Vec<GradientStop> {
            stops
                .iter()
                .map(|s| GradientStop {
                    offset: s.offset,
                    color: [255, 255, 255, value(s.color)],
                })
                .collect()
        };
        Some(match self.paint_faded(&probe.paints[0], t, 1.0)? {
            Paint::Solid(c) => MaskEffect::Uniform(f32::from(value(c)) / 255.0),
            Paint::Linear {
                p0,
                p1,
                transform,
                stops,
            } => MaskEffect::Gradient(Paint::Linear {
                p0,
                p1,
                transform,
                stops: as_alpha(&stops),
            }),
            Paint::Radial {
                center,
                radius,
                transform,
                stops,
            } => MaskEffect::Gradient(Paint::Radial {
                center,
                radius,
                transform,
                stops: as_alpha(&stops),
            }),
        })
    }

    fn add_path(&mut self, path: BezPath, t: Affine, style: Style, name: Option<&str>) {
        let id = self.ed.doc.alloc_id();
        let mut n = Node::new(id, Kind::Path(path))
            .with_transform(t)
            .with_style(style);
        n.name = name.map(str::to_string);
        let top = self.top();
        self.push(top, n);
        self.shapes += 1;
    }

    fn glyph_run<'a>(&mut self, run: &GlyphRun<'_, 'a>, props: &DrawProps<'a>, mode: &DrawMode) {
        let mut combined = BezPath::new();
        for g in run.glyphs() {
            match &**g {
                Glyph::Outline(o) => {
                    let outline = o.outline();
                    if !outline.elements().is_empty() {
                        combined.extend((g.transform() * outline).elements().iter().copied());
                    }
                }
                Glyph::Type3(t3) => {
                    t3.interpret(self, props.transform, g.transform(), &props.paint);
                }
            }
        }
        if combined.elements().is_empty() {
            return;
        }
        self.check(&None, props.blend_mode);
        if let Some(style) = self.style(props, mode, props.transform) {
            self.add_path(combined, props.transform, style, Some("Text"));
        }
    }

    /// Straight-alpha RGBA pixels of an image, with the current fade applied.
    fn rgba_of(&self, image: &hayro_interpret::RasterImage<'_>) -> Option<(u32, u32, Vec<u8>)> {
        let fade = self.fade();
        let mut out = None;
        image.with_rgba(
            |data, alpha| {
                let (w, h) = (data.width() as usize, data.height() as usize);
                let mut rgba = Vec::with_capacity(w * h * 4);
                match &data {
                    ImageData::Rgb(d) => {
                        for px in d.data.as_chunks::<3>().0 {
                            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                        }
                    }
                    ImageData::Luma(d) => {
                        for &g in &d.data {
                            rgba.extend_from_slice(&[g, g, g, 255]);
                        }
                    }
                }
                if rgba.len() != w * h * 4 {
                    return;
                }
                if let Some(a) = alpha {
                    // The alpha channel can have its own resolution; sample it to ours.
                    let (aw, ah) = (a.width as usize, a.height as usize);
                    if aw > 0 && ah > 0 && a.data.len() >= aw * ah {
                        for y in 0..h {
                            for x in 0..w {
                                let v = a.data[(y * ah / h) * aw + x * aw / w];
                                rgba[(y * w + x) * 4 + 3] = v;
                            }
                        }
                    }
                }
                if fade < 1.0 {
                    for px in rgba.as_chunks_mut::<4>().0 {
                        px[3] = (f32::from(px[3]) * fade + 0.5) as u8;
                    }
                }
                out = Some((w as u32, h as u32, rgba));
            },
            None,
        );
        out
    }
}

/// What a soft mask does to the shape it covers.
enum MaskEffect {
    /// The same factor everywhere.
    Uniform(f32),
    /// A gradient whose stops' alpha is the factor along it.
    Gradient(Paint),
}

/// Records what a soft mask's group paints, to see whether it is simple enough to fold.
#[derive(Default)]
struct MaskProbe<'a> {
    paints: Vec<PdfPaint<'a>>,
    /// Text or images: more than a colour or gradient.
    complex: bool,
}

impl<'a> Device<'a> for MaskProbe<'a> {
    fn draw_path(&mut self, _: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        if !matches!(mode, DrawMode::Invisible) {
            self.paints.push(props.paint);
        }
    }
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_glyph_run(&mut self, _: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {
        self.complex = true;
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {
        self.complex = true;
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

fn close(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3
}

fn same_map(a: &Affine, b: &Affine) -> bool {
    a.as_coeffs()
        .iter()
        .zip(b.as_coeffs())
        .all(|(x, y)| (x - y).abs() < 1e-3)
}

/// `paint` with the mask's factor applied to its alpha; `None` if the two gradients do not line
/// up (different geometry), in which case the mask cannot be folded in.
fn masked(paint: &Paint, mask: &MaskEffect) -> Option<Paint> {
    let scale = |c: [u8; 4], f: f32| [c[0], c[1], c[2], (f32::from(c[3]) * f + 0.5) as u8];
    let with_stops = |p: &Paint, f: &dyn Fn(usize, [u8; 4]) -> [u8; 4]| -> Paint {
        let map = |stops: &[GradientStop]| -> Vec<GradientStop> {
            stops
                .iter()
                .enumerate()
                .map(|(i, s)| GradientStop {
                    offset: s.offset,
                    color: f(i, s.color),
                })
                .collect()
        };
        match p {
            Paint::Solid(c) => Paint::Solid(f(0, *c)),
            Paint::Linear {
                p0,
                p1,
                transform,
                stops,
            } => Paint::Linear {
                p0: *p0,
                p1: *p1,
                transform: *transform,
                stops: map(stops),
            },
            Paint::Radial {
                center,
                radius,
                transform,
                stops,
            } => Paint::Radial {
                center: *center,
                radius: *radius,
                transform: *transform,
                stops: map(stops),
            },
        }
    };
    match (paint, mask) {
        (_, MaskEffect::Uniform(u)) => Some(with_stops(paint, &|_, c| scale(c, *u))),
        (Paint::Solid(c), MaskEffect::Gradient(g)) => {
            // A flat colour under a gradient mask is a gradient of that colour's alpha.
            Some(with_stops(g, &|_, m| scale(*c, f32::from(m[3]) / 255.0)))
        }
        (
            Paint::Linear {
                p0,
                p1,
                transform,
                stops,
            },
            MaskEffect::Gradient(Paint::Linear {
                p0: q0,
                p1: q1,
                transform: qt,
                stops: ms,
            }),
        ) if close(*p0, *q0)
            && close(*p1, *q1)
            && same_map(transform, qt)
            && stops.len() == ms.len() =>
        {
            Some(with_stops(paint, &|i, c| {
                scale(c, f32::from(ms[i].color[3]) / 255.0)
            }))
        }
        (
            Paint::Radial {
                center,
                radius,
                transform,
                stops,
            },
            MaskEffect::Gradient(Paint::Radial {
                center: qc,
                radius: qr,
                transform: qt,
                stops: ms,
            }),
        ) if close(*center, *qc)
            && (radius - qr).abs() < 1e-3
            && same_map(transform, qt)
            && stops.len() == ms.len() =>
        {
            Some(with_stops(paint, &|i, c| {
                scale(c, f32::from(ms[i].color[3]) / 255.0)
            }))
        }
        _ => None,
    }
}

/// `color` with its alpha scaled by `fade`.
fn faded(mut color: [u8; 4], fade: f32) -> [u8; 4] {
    if fade < 1.0 {
        color[3] = (f32::from(color[3]) * fade + 0.5) as u8;
    }
    color
}

impl<'a> Device<'a> for Importer<'_> {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        if path.elements().is_empty() {
            return;
        }
        self.check(&None, props.blend_mode);
        let Some(style) = self.style(&props, mode, props.transform) else {
            return;
        };
        let local = match mode {
            DrawMode::Fill(FillRule::EvenOdd) | DrawMode::FillAndStroke(FillRule::EvenOdd, _) => {
                even_odd_to_non_zero(path).path
            }
            _ => path.clone(),
        };
        self.add_path(local, props.transform, style, None);
    }

    fn push_clip_path(&mut self, clip: &ClipPath) {
        // The clip is in page space; the group that holds it sits at the page's origin, so
        // it is also the group's local space.
        let outline = if clip.fill == FillRule::EvenOdd {
            even_odd_to_non_zero(&clip.path).path
        } else {
            clip.path.clone()
        };
        let id = self.ed.doc.alloc_id();
        let n = Node::new(id, Kind::Group { children: vec![] }).with_clip(outline);
        let top = self.top();
        let idx = self.push(top, n);
        self.stack.push(idx);
        self.groups += 1;
    }

    fn pop_clip(&mut self) {
        if self.stack.len() <= 2 {
            // Never close the root or the page group; the stream is unbalanced.
            return;
        }
        let idx = self.stack.pop().unwrap_or(0);
        // A clip that ended up holding nothing is dropped, keeping the tree free of noise.
        // It is the last node created, because its children would have come after it.
        let empty =
            matches!(&self.nodes[idx].kind, Kind::Group { children } if children.is_empty());
        if empty && idx == self.nodes.len() - 1 {
            let id = self.nodes[idx].id;
            self.nodes.pop();
            let parent = self.top();
            if let Kind::Group { children } = &mut self.nodes[parent].kind {
                children.retain(|c| *c != id);
            }
            self.groups -= 1;
        }
    }

    fn push_transparency_group(
        &mut self,
        opacity: f32,
        mask: Option<SoftMask<'a>>,
        blend: BlendMode,
        _isolated: bool,
        _knockout: bool,
    ) {
        self.check(&mask, blend);
        self.opacity.push(opacity.clamp(0.0, 1.0));
        self.opened_at.push(self.shapes);
    }

    fn pop_transparency_group(&mut self) {
        if self.opacity.len() > 1 {
            let faded = self.opacity.pop().unwrap_or(1.0) < 1.0;
            let from = self.opened_at.pop().unwrap_or(0);
            // One shape faded alone is exact; several may overlap.
            if faded && self.shapes > from + 1 {
                self.note(
                    "group opacity applied to each shape separately (differs where shapes overlap)",
                );
            }
        }
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        self.glyph_run(run, &props, mode);
    }

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        self.check(&props.soft_mask, props.blend_mode);
        let decoded = match &image {
            Image::Raster(r) => self.rgba_of(r),
            Image::Stencil(s) => {
                // An image mask: the current fill colour, shaped by the mask.
                let fade = self.fade();
                let mut out = None;
                s.with_stencil(
                    |mask, paint| {
                        let colour = match paint {
                            PdfPaint::Color(c) => faded(c.to_rgba().to_rgba8(), fade),
                            PdfPaint::Pattern(_) => [0, 0, 0, (255.0 * fade) as u8],
                        };
                        let mut rgba = Vec::with_capacity(mask.data.len() * 4);
                        for &m in &mask.data {
                            let a = (u16::from(m) * u16::from(colour[3]) / 255) as u8;
                            rgba.extend_from_slice(&[colour[0], colour[1], colour[2], a]);
                        }
                        out = Some((mask.width, mask.height, rgba));
                    },
                    None,
                );
                out
            }
        };
        let Some((w, h, rgba)) = decoded else {
            self.note("image that could not be decoded skipped");
            return;
        };
        let Ok(data) = DocImage::from_rgba(w, h, &rgba) else {
            self.note("image that is too large skipped");
            return;
        };
        // hayro's image transform already maps image pixels (first row at the top, y down)
        // to the page, which is exactly the space of an image object.
        let id = self.ed.doc.alloc_id();
        let n = Node::new(
            id,
            Kind::Image {
                w: f64::from(w),
                h: f64::from(h),
                image: data,
            },
        )
        .with_transform(props.transform);
        let top = self.top();
        self.push(top, n);
        self.shapes += 1;
    }
}
