//! SVG import through usvg.
//!
//! usvg does the hard parsing (CSS, units, `use`, inheritance, viewBox) and hands over a
//! simple tree of groups and paths, which is mapped onto the document as one group.
//!
//! The imported subset:
//!
//! * paths with solid, linear-gradient and radial-gradient fills and strokes (width, joins,
//!   caps, miter limit, dashes, opacity); `evenodd` fills are converted to the equivalent
//!   non-zero outline; stroke-before-fill paint order is honoured by splitting the shape;
//! * groups with transforms, nesting and ids (as names); group opacity is applied by fading
//!   each shape, which is exact unless shapes in the group overlap;
//! * text, as outlines (system fonts), and everything usvg turns into paths (rectangles,
//!   circles, `use`, markers, ...).
//!
//! What is not imported is reported, never dropped silently: clip paths, masks, filters,
//! blend modes, pattern paints, spread methods other than pad, radial focal points, images.

use std::collections::BTreeMap;

use usvg::tiny_skia_path::PathSegment;
use usvg::{Node as UNode, Paint as UPaint};
use zara_doc::boolean::{combine, BoolOp};
use zara_doc::fillrule::even_odd_to_non_zero;
use zara_doc::kurbo::{Affine, BezPath, Point, Rect};
use zara_doc::{
    Cap, Command, Dash, DocError, Editor, GradientStop, ImageData, Join, Kind, Node, ObjId, Paint,
    Stroke, Style, SubTree,
};

/// How to place and name the imported drawing.
#[derive(Clone, Debug)]
pub struct ImportOptions {
    /// Name of the group the drawing is imported into (usually the file name).
    pub name: String,
    /// Where the SVG's origin goes in the document.
    pub origin: Point,
    /// If set, place the drawing's centre here instead (`origin` is then ignored).
    pub center: Option<Point>,
    /// Resolve fonts from the system so text becomes outlines. Without it text is skipped.
    pub system_fonts: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            name: "SVG".to_string(),
            origin: Point::ZERO,
            center: None,
            system_fonts: true,
        }
    }
}

/// What was imported and what was not.
#[derive(Clone, Debug, Default)]
pub struct ImportReport {
    /// Paths created.
    pub shapes: usize,
    /// Groups created.
    pub groups: usize,
    /// Things that could not be reproduced exactly, one line each, with counts.
    pub notes: Vec<String>,
}

#[derive(Debug)]
pub enum ImportError {
    /// The file is not a usable SVG.
    Parse(String),
    /// The SVG has nothing visible in it.
    Empty,
    Doc(DocError),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::Parse(e) => write!(f, "Not a valid SVG: {e}"),
            ImportError::Empty => write!(f, "The SVG has nothing visible in it"),
            ImportError::Doc(e) => write!(f, "{e:?}"),
        }
    }
}

impl std::error::Error for ImportError {}

impl From<DocError> for ImportError {
    fn from(e: DocError) -> Self {
        ImportError::Doc(e)
    }
}

/// A finished import.
#[derive(Debug)]
pub struct SvgImport {
    /// The group holding the drawing.
    pub root: ObjId,
    /// The SVG's own size in document units.
    pub size: (f64, f64),
    pub report: ImportReport,
    /// The area that needs repainting.
    pub dirty: Option<Rect>,
}

/// Import `data` as a new group at the top of `parent` (a layer or group), as one undo step.
pub fn import_svg(
    ed: &mut Editor,
    parent: ObjId,
    data: &[u8],
    opts: &ImportOptions,
) -> Result<SvgImport, ImportError> {
    let fonts = font_resolver();
    let none = usvg::Resolvers::default();
    let with_fonts = usvg::Resolvers {
        font: &fonts,
        ..usvg::Resolvers::default()
    };
    let resolvers = if opts.system_fonts {
        &with_fonts
    } else {
        &none
    };
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), resolvers)
        .map_err(|e| ImportError::Parse(e.to_string()))?;

    let mut b = Builder::default();
    let root_id = ed.doc.alloc_id();
    let size = tree.size();
    let origin = opts.center.map_or(opts.origin, |c| {
        Point::new(
            c.x - f64::from(size.width()) * 0.5,
            c.y - f64::from(size.height()) * 0.5,
        )
    });
    let root_transform = Affine::translate((origin.x, origin.y)) * affine(tree.root().transform());
    let mut root =
        Node::new(root_id, Kind::Group { children: vec![] }).with_transform(root_transform);
    root.name = Some(opts.name.clone());
    b.nodes.push(root);
    b.visit(ed, tree.root(), 0, 1.0);
    // SVG viewers crop to the canvas; the document has no such crop, so say when it would show.
    let slack = 0.5;
    if let Some(bb) = tree.root().abs_stroke_bounding_box() {
        if f64::from(bb.left()) < -slack
            || f64::from(bb.top()) < -slack
            || f64::from(bb.right()) > f64::from(size.width()) + slack
            || f64::from(bb.bottom()) > f64::from(size.height()) + slack
        {
            b.note("content extends beyond the SVG's canvas (SVG viewers crop it; here it shows)");
        }
    }

    if b.shapes == 0 {
        return Err(ImportError::Empty);
    }
    let report = b.report();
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
        subtree: SubTree { nodes: b.nodes },
    })?;
    Ok(SvgImport {
        root: root_id,
        size: (f64::from(size.width()), f64::from(size.height())),
        report,
        dirty,
    })
}

#[derive(Default)]
struct Builder {
    /// Pre-order, root first; every node's `parent` is set, and children lists are filled
    /// in as they are created.
    nodes: Vec<Node>,
    shapes: usize,
    groups: usize,
    notes: BTreeMap<&'static str, usize>,
}

impl Builder {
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

    /// Append `node` under `nodes[parent]` and return its index.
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

    fn visit(&mut self, ed: &mut Editor, g: &usvg::Group, parent: usize, opacity: f32) {
        for child in g.children() {
            match child {
                UNode::Group(sub) => {
                    if sub.mask().is_some() {
                        self.note("mask ignored");
                    }
                    if !sub.filters().is_empty() {
                        self.note("filter ignored");
                    }
                    if sub.blend_mode() != usvg::BlendMode::Normal {
                        self.note("blend mode ignored");
                    }
                    let o = opacity * sub.opacity().get();
                    if sub.opacity().get() < 1.0 && count_shapes(sub) > 1 {
                        self.note("group opacity applied to each shape separately (differs where shapes overlap)");
                    }
                    let t = affine(sub.transform());
                    let named = !sub.id().is_empty();
                    if let Some(cp) = sub.clip_path() {
                        // One group per clip outline, outermost first: the first carries the
                        // group's transform and name, the clips live in the space after it.
                        let outlines = self.clip_outlines(cp);
                        if outlines.iter().any(|o| o.elements().is_empty()) {
                            continue; // a clip with no area lets nothing through
                        }
                        let mut at = parent;
                        for (i, outline) in outlines.into_iter().enumerate() {
                            let id = ed.doc.alloc_id();
                            let mut n =
                                Node::new(id, Kind::Group { children: vec![] }).with_clip(outline);
                            if i == 0 {
                                n.transform = t;
                                if named {
                                    n.name = Some(sub.id().to_string());
                                }
                            }
                            at = self.push(at, n);
                            self.groups += 1;
                        }
                        self.visit(ed, sub, at, o);
                    } else if t == Affine::IDENTITY && !named {
                        // Nothing to preserve: flatten into the parent.
                        self.visit(ed, sub, parent, o);
                    } else {
                        let id = ed.doc.alloc_id();
                        let mut n =
                            Node::new(id, Kind::Group { children: vec![] }).with_transform(t);
                        if named {
                            n.name = Some(sub.id().to_string());
                        }
                        let at = self.push(parent, n);
                        self.groups += 1;
                        self.visit(ed, sub, at, o);
                    }
                }
                UNode::Path(p) => self.path(ed, p, parent, opacity),
                UNode::Image(img) => self.image(ed, img, parent),
                UNode::Text(t) => self.visit(ed, t.flattened(), parent, opacity),
            }
        }
    }

    /// The outlines a clip path limits its element to, in the element's own space: the clip's
    /// shapes united into one outline, then the outline of the clip path that clips this one,
    /// and so on (the element must be inside all of them).
    fn clip_outlines(&mut self, cp: &usvg::ClipPath) -> Vec<BezPath> {
        let mut out = Vec::new();
        let mut cur = Some(cp);
        while let Some(c) = cur {
            let mut shapes = Vec::new();
            self.clip_shapes(
                c.root(),
                affine(c.transform()) * affine(c.root().transform()),
                &mut shapes,
            );
            out.push(match shapes.len() {
                0 | 1 => shapes.pop().unwrap_or_default(),
                _ => combine(&shapes, BoolOp::Union, 0.05),
            });
            cur = c.clip_path();
        }
        out
    }

    fn clip_shapes(&mut self, g: &usvg::Group, t: Affine, out: &mut Vec<BezPath>) {
        for child in g.children() {
            match child {
                UNode::Group(sub) => self.clip_shapes(sub, t * affine(sub.transform()), out),
                UNode::Text(text) => {
                    let flat = text.flattened();
                    self.clip_shapes(flat, t * affine(flat.transform()), out);
                }
                UNode::Path(p) if p.is_visible() => {
                    let mut path = t * bez(p.data());
                    if p.fill()
                        .is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd)
                    {
                        path = even_odd_to_non_zero(&path).path;
                    }
                    if !path.elements().is_empty() {
                        out.push(path);
                    }
                }
                _ => {}
            }
        }
    }

    /// A raster picture. usvg has already worked out `preserveAspectRatio` and put the
    /// result in the enclosing group's transform, so the picture sits at the origin at its
    /// own pixel size (plus a clip group for `slice`).
    fn image(&mut self, ed: &mut Editor, img: &usvg::Image, parent: usize) {
        if !img.is_visible() {
            return;
        }
        let data = match img.kind() {
            usvg::ImageKind::PNG(bytes) => ImageData::from_png(bytes.to_vec()),
            usvg::ImageKind::JPEG(bytes) => decode_jpeg(bytes),
            usvg::ImageKind::GIF(_) => return self.note("GIF image skipped"),
            usvg::ImageKind::WEBP(_) => return self.note("WebP image skipped"),
            usvg::ImageKind::SVG(_) => return self.note("image of an SVG file skipped"),
        };
        match data {
            Ok(image) => {
                let id = ed.doc.alloc_id();
                let size = img.size();
                let kind = Kind::Image {
                    w: f64::from(size.width()),
                    h: f64::from(size.height()),
                    image,
                };
                self.push(parent, Node::new(id, kind));
                self.shapes += 1;
            }
            Err(_) => self.note("image skipped (unreadable, unsupported or too large)"),
        }
    }

    fn path(&mut self, ed: &mut Editor, p: &usvg::Path, parent: usize, opacity: f32) {
        if !p.is_visible() {
            return;
        }
        let mut path = bez(p.data());
        if path.elements().is_empty() {
            return;
        }
        let mut fill = p
            .fill()
            .and_then(|f| self.paint(f.paint(), f.opacity().get() * opacity));
        let stroke = p.stroke().and_then(|s| {
            let paint = self.paint(s.paint(), s.opacity().get() * opacity)?;
            self.stroke(s, paint)
        });
        if fill.is_some()
            && p.fill()
                .is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd)
        {
            let c = even_odd_to_non_zero(&path);
            if !c.exact {
                self.note(
                    "even-odd fill with crossing contours was resolved to polygons and refitted",
                );
            }
            path = c.path;
        }
        if fill.is_none() && stroke.is_none() {
            return;
        }
        let name = (!p.id().is_empty()).then(|| p.id().to_string());
        let stroke_first = p.paint_order() == usvg::PaintOrder::StrokeAndFill;
        if stroke_first && fill.is_some() && stroke.is_some() {
            // The document paints fill then stroke; split the shape so the stroke is underneath.
            self.shape(ed, parent, path.clone(), None, stroke, None);
            self.shape(ed, parent, path, fill.take(), None, name);
        } else {
            self.shape(ed, parent, path, fill, stroke, name);
        }
    }

    fn shape(
        &mut self,
        ed: &mut Editor,
        parent: usize,
        path: BezPath,
        fill: Option<Paint>,
        stroke: Option<Stroke>,
        name: Option<String>,
    ) {
        let id = ed.doc.alloc_id();
        let mut n = Node::new(id, Kind::Path(path)).with_style(Style {
            fill,
            stroke,
            ..Default::default()
        });
        n.name = name;
        self.push(parent, n);
        self.shapes += 1;
    }

    fn stroke(&mut self, s: &usvg::Stroke, paint: Paint) -> Option<Stroke> {
        let width = f64::from(s.width().get());
        if width <= 0.0 {
            return None;
        }
        let join = match s.linejoin() {
            usvg::LineJoin::Miter => Join::Miter,
            usvg::LineJoin::MiterClip => {
                self.note("miter-clip join drawn as a plain miter join");
                Join::Miter
            }
            usvg::LineJoin::Round => Join::Round,
            usvg::LineJoin::Bevel => Join::Bevel,
        };
        let cap = match s.linecap() {
            usvg::LineCap::Butt => Cap::Butt,
            usvg::LineCap::Round => Cap::Round,
            usvg::LineCap::Square => Cap::Square,
        };
        let dash = s.dasharray().and_then(|d| {
            let pattern: Vec<f64> = d.iter().map(|v| f64::from(*v)).collect();
            pattern.iter().any(|v| *v > 0.0).then(|| Dash {
                pattern,
                offset: f64::from(s.dashoffset()),
            })
        });
        Some(Stroke {
            paint,
            width,
            join,
            cap,
            miter_limit: f64::from(s.miterlimit().get()),
            dash,
        })
    }

    fn paint(&mut self, p: &UPaint, opacity: f32) -> Option<Paint> {
        let alpha = |a: f32| (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        if alpha(opacity) == 0 {
            return None; // fully transparent: nothing to draw
        }
        match p {
            UPaint::Color(c) => Some(Paint::Solid([c.red, c.green, c.blue, alpha(opacity)])),
            UPaint::LinearGradient(g) => {
                self.gradient_notes(g.spread_method());
                Some(Paint::Linear {
                    p0: Point::new(f64::from(g.x1()), f64::from(g.y1())),
                    p1: Point::new(f64::from(g.x2()), f64::from(g.y2())),
                    transform: affine(g.transform()),
                    stops: stops(g.stops(), opacity),
                })
            }
            UPaint::RadialGradient(g) => {
                self.gradient_notes(g.spread_method());
                let r = f64::from(g.r().get());
                if r <= 0.0 {
                    return None;
                }
                let (dx, dy) = (f64::from(g.fx() - g.cx()), f64::from(g.fy() - g.cy()));
                if dx.hypot(dy) > 1e-4 * r || g.fr().get() > 0.0 {
                    self.note("radial gradient focal point ignored (drawn centred)");
                }
                Some(Paint::Radial {
                    center: Point::new(f64::from(g.cx()), f64::from(g.cy())),
                    radius: r,
                    transform: affine(g.transform()),
                    stops: stops(g.stops(), opacity),
                })
            }
            UPaint::Pattern(_) => {
                self.note("pattern paint dropped");
                None
            }
        }
    }

    fn gradient_notes(&mut self, spread: usvg::SpreadMethod) {
        if spread != usvg::SpreadMethod::Pad {
            self.note("gradient spread (reflect or repeat) drawn as pad");
        }
    }
}

fn stops(stops: &[usvg::Stop], opacity: f32) -> Vec<GradientStop> {
    stops
        .iter()
        .map(|s| GradientStop {
            offset: s.offset().get(),
            color: [
                s.color().red,
                s.color().green,
                s.color().blue,
                ((s.opacity().get() * opacity).clamp(0.0, 1.0) * 255.0).round() as u8,
            ],
        })
        .collect()
}

fn affine(t: usvg::Transform) -> Affine {
    Affine::new([
        f64::from(t.sx),
        f64::from(t.ky),
        f64::from(t.kx),
        f64::from(t.sy),
        f64::from(t.tx),
        f64::from(t.ty),
    ])
}

fn bez(p: &usvg::tiny_skia_path::Path) -> BezPath {
    let pt = |q: usvg::tiny_skia_path::Point| Point::new(f64::from(q.x), f64::from(q.y));
    let mut out = BezPath::new();
    for seg in p.segments() {
        match seg {
            PathSegment::MoveTo(a) => out.move_to(pt(a)),
            PathSegment::LineTo(a) => out.line_to(pt(a)),
            PathSegment::QuadTo(a, b) => out.quad_to(pt(a), pt(b)),
            PathSegment::CubicTo(a, b, c) => out.curve_to(pt(a), pt(b), pt(c)),
            PathSegment::Close => out.close_path(),
        }
    }
    out
}

/// A font resolver over the system fonts whose generic families (`serif`, `sans-serif`,
/// `monospace`, ...) point at fonts that are really installed. The defaults name Windows
/// fonts, so on a typical Linux system `font-family="sans-serif"` would find nothing.
pub fn font_resolver() -> usvg::FontdbResolver {
    usvg::FontdbResolver::new(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        let have = |db: &usvg::fontdb::Database, name: &str| {
            db.faces()
                .any(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)))
        };
        let pick = |db: &usvg::fontdb::Database, names: &[&str]| {
            names.iter().find(|n| have(db, n)).map(|n| n.to_string())
        };
        let sans = pick(
            &db,
            &[
                "Arial",
                "Helvetica",
                "Liberation Sans",
                "DejaVu Sans",
                "Noto Sans",
                "Cantarell",
                "Nimbus Sans",
                "Ubuntu",
            ],
        );
        let serif = pick(
            &db,
            &[
                "Times New Roman",
                "Liberation Serif",
                "DejaVu Serif",
                "Noto Serif",
                "Nimbus Roman",
                "Tinos",
            ],
        );
        let mono = pick(
            &db,
            &[
                "Courier New",
                "Liberation Mono",
                "DejaVu Sans Mono",
                "Noto Sans Mono",
                "Nimbus Mono PS",
                "Cousine",
            ],
        );
        if let Some(f) = &sans {
            db.set_sans_serif_family(f);
        }
        if let Some(f) = serif.as_ref().or(sans.as_ref()) {
            db.set_serif_family(f);
        }
        if let Some(f) = mono.as_ref().or(sans.as_ref()) {
            db.set_monospace_family(f);
        }
        if let Some(f) = &sans {
            db.set_cursive_family(f);
            db.set_fantasy_family(f);
        }
        db
    })
}

/// How many paths are under `g`, to tell whether group opacity can differ from per-shape fading.
/// Decode a JPEG into an image object's PNG form.
fn decode_jpeg(bytes: &[u8]) -> Result<ImageData, String> {
    let mut dec =
        zune_jpeg::JpegDecoder::new(zune_jpeg::zune_core::bytestream::ZCursor::new(bytes));
    let px = dec
        .decode()
        .map_err(|e| format!("unreadable JPEG: {e:?}"))?;
    let info = dec.info().ok_or("unreadable JPEG")?;
    let (w, h) = (usize::from(info.width), usize::from(info.height));
    let rgba: Vec<u8> = match px.len() {
        n if n == w * h * 3 => px
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        n if n == w * h => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        _ => return Err("unsupported JPEG colour format".into()),
    };
    ImageData::from_rgba(w as u32, h as u32, &rgba)
}

fn count_shapes(g: &usvg::Group) -> usize {
    g.children()
        .iter()
        .map(|c| match c {
            UNode::Group(sub) => count_shapes(sub),
            UNode::Path(_) => 1,
            UNode::Text(t) => count_shapes(t.flattened()),
            UNode::Image(_) => 1,
        })
        .sum()
}
