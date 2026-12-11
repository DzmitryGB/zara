//! SVG export: the visible document as clean, readable SVG 1.1.
//!
//! Layers become `<g>` elements Inkscape recognises as layers; groups become `<g>`;
//! rectangles, ellipses and paths keep their own elements. Styles are written as
//! presentation attributes, gradients go in `<defs>` (identical ones are shared), and
//! numbers are trimmed to four decimals. Hidden layers, groups and objects are left out.
//!
//! Transparency is a whole-shape setting, so a flat value is the element's `opacity` (a
//! stroke does not show the fill through it) and a gradient is a `<mask>` holding a white
//! gradient whose `stop-opacity` is the shape's, laid out in the shape's own space.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use kurbo::{Affine, BezPath, PathEl, Rect, Shape};

use crate::{
    resolve_transparency, Cap, Document, GradientStop, Join, Kind, ObjId, Paint, Style,
    Transparency,
};
use zara_render::Alpha;

/// Export the visible part of `doc`. The viewBox is the content's bounds (strokes included)
/// rounded out to whole units, so the file is exactly as big as the drawing; an empty
/// document gives a 100 × 100 canvas.
pub fn to_svg(doc: &Document) -> String {
    let mut w = Writer::default();
    let mut body = String::new();
    for (i, root) in doc.roots().iter().enumerate() {
        w.node(doc, *root, 1, i, &mut body);
    }
    let vb = w.bounds.map_or(Rect::new(0.0, 0.0, 100.0, 100.0), |b| {
        Rect::new(b.x0.floor(), b.y0.floor(), b.x1.ceil(), b.y1.ceil())
    });
    let (vw, vh) = (vb.width().max(1.0), vb.height().max(1.0));

    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" \
         xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" \
         width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\">",
        num(vw),
        num(vh),
        num(vb.x0),
        num(vb.y0),
        num(vw),
        num(vh)
    );
    if !w.defs.is_empty() {
        out.push_str("  <defs>\n");
        out.push_str(&w.defs);
        out.push_str("  </defs>\n");
    }
    out.push_str(&body);
    out.push_str("</svg>\n");
    out
}

#[derive(Default)]
struct Writer {
    defs: String,
    /// Gradient markup (without id) -> id, so equal gradients are written once.
    gradients: HashMap<String, String>,
    /// Clip outline (path data) -> id of its `<clipPath>`, likewise shared.
    clips: HashMap<String, String>,
    /// Mask markup -> id of its `<mask>`, so shapes with the same fade share one.
    masks: HashMap<String, String>,
    ids: HashSet<String>,
    bounds: Option<Rect>,
}

impl Writer {
    fn node(&mut self, doc: &Document, id: ObjId, depth: usize, index: usize, out: &mut String) {
        let Some(n) = doc.node(id) else { return };
        if !n.visible {
            return;
        }
        let pad = "  ".repeat(depth);
        let transform = transform_attr(n.transform);
        match &n.kind {
            Kind::Layer { children } | Kind::Group { children } => {
                let is_layer = matches!(n.kind, Kind::Layer { .. });
                if !is_layer
                    && !children
                        .iter()
                        .any(|c| doc.node(*c).is_some_and(|c| c.visible))
                {
                    return; // an empty group says nothing
                }
                let mut attrs = String::new();
                if is_layer {
                    let label = n
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("Layer {}", index + 1));
                    let _ = write!(
                        attrs,
                        " id=\"{}\" inkscape:groupmode=\"layer\" inkscape:label=\"{}\"",
                        self.unique_id(&label, "layer"),
                        escape(&label)
                    );
                } else if let Some(name) = &n.name {
                    let _ = write!(attrs, " id=\"{}\"", self.unique_id(name, "group"));
                }
                attrs.push_str(&transform);
                if let Some(clip) = &n.clip {
                    let id = self.clip_id(clip);
                    let _ = write!(attrs, " clip-path=\"url(#{id})\"");
                }
                let mut inner = String::new();
                for (i, c) in children.iter().enumerate() {
                    self.node(doc, *c, depth + 1, i, &mut inner);
                }
                if inner.is_empty() {
                    let _ = writeln!(out, "{pad}<g{attrs}/>");
                } else {
                    let _ = writeln!(out, "{pad}<g{attrs}>");
                    out.push_str(&inner);
                    let _ = writeln!(out, "{pad}</g>");
                }
            }
            leaf => {
                if let Some(b) = doc.bounds_of(id) {
                    self.bounds = Some(self.bounds.map_or(b, |a| a.union(b)));
                }
                let mut attrs = String::new();
                if let Some(name) = &n.name {
                    let _ = write!(attrs, " id=\"{}\"", self.unique_id(name, "shape"));
                }
                if let Kind::Text { text, style, width } = leaf {
                    self.text(out, &pad, &attrs, &transform, n, text, style, *width);
                    return;
                }
                if let Kind::Image { w, h, image } = leaf {
                    // `preserveAspectRatio="none"`: the picture fills its rectangle exactly,
                    // as it does on the canvas.
                    let _ = writeln!(
                        out,
                        "{pad}<image{attrs} width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" \
                         href=\"data:image/png;base64,{}\"{transform}/>",
                        num(*w),
                        num(*h),
                        crate::base64::encode(image.png_bytes())
                    );
                    return;
                }
                let (tag, geometry) = match leaf {
                    Kind::Rect { w, h, radius } => {
                        let mut g = format!(" width=\"{}\" height=\"{}\"", num(*w), num(*h));
                        if *radius > 0.0 {
                            let _ = write!(g, " rx=\"{}\"", num(*radius));
                        }
                        ("rect", g)
                    }
                    Kind::Ellipse { rx, ry } if (rx - ry).abs() < 1e-9 => {
                        ("circle", format!(" r=\"{}\"", num(*rx)))
                    }
                    Kind::Ellipse { rx, ry } => (
                        "ellipse",
                        format!(" rx=\"{}\" ry=\"{}\"", num(*rx), num(*ry)),
                    ),
                    Kind::Path(p) => ("path", format!(" d=\"{}\"", path_data(p))),
                    _ => return,
                };
                let style = self.style_attrs(&n.style, local_box(&n.kind));
                let _ = writeln!(out, "{pad}<{tag}{attrs}{geometry}{transform}{style}/>");
            }
        }
    }

    /// Live text: one `<text>` per laid-out line, each at the position the layout gave it, so
    /// line breaks, alignment and wrapping come out the same in any viewer that has the font.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        out: &mut String,
        pad: &str,
        attrs: &str,
        transform: &str,
        n: &crate::Node,
        text: &str,
        style: &zara_text::TextStyle,
        width: Option<f64>,
    ) {
        let laid = zara_text::layout(text, style, width);
        let family = if style.family.is_empty() {
            "sans-serif".to_string()
        } else {
            format!("{}, sans-serif", style.family.replace('"', ""))
        };
        let mut font = format!(
            " font-family=\"{}\" font-size=\"{}\"",
            escape(&family),
            num(style.size)
        );
        if (style.weight - 400.0).abs() > 0.5 {
            let _ = write!(font, " font-weight=\"{}\"", style.weight.round() as i32);
        }
        if style.italic {
            font.push_str(" font-style=\"italic\"");
        }
        if style.letter_spacing != 0.0 {
            let _ = write!(font, " letter-spacing=\"{}\"", num(style.letter_spacing));
        }
        let paint = self.style_attrs(&n.style, local_box(&n.kind));
        let _ = writeln!(
            out,
            "{pad}<g{attrs}{transform}{paint}{font} xml:space=\"preserve\">"
        );
        for line in laid.line_infos() {
            if line.text.trim().is_empty() {
                continue;
            }
            let _ = writeln!(
                out,
                "{pad}  <text x=\"{}\" y=\"{}\">{}</text>",
                num(line.x),
                num(line.baseline),
                escape(&line.text)
            );
        }
        let _ = writeln!(out, "{pad}</g>");
    }

    /// `local` is the shape's own box, which a gradient transparency is laid over.
    fn style_attrs(&mut self, style: &Style, local: Option<Rect>) -> String {
        let mut s = String::new();
        match &style.fill {
            Some(p) => self.paint(&mut s, "fill", p),
            None => s.push_str(" fill=\"none\""),
        }
        if let Some(st) = style.stroke.as_ref().filter(|st| st.width > 0.0) {
            self.paint(&mut s, "stroke", &st.paint);
            let _ = write!(s, " stroke-width=\"{}\"", num(st.width));
            match st.join {
                Join::Miter => {
                    if (st.miter_limit - 4.0).abs() > 1e-9 {
                        let _ = write!(s, " stroke-miterlimit=\"{}\"", num(st.miter_limit));
                    }
                }
                Join::Round => s.push_str(" stroke-linejoin=\"round\""),
                Join::Bevel => s.push_str(" stroke-linejoin=\"bevel\""),
            }
            match st.cap {
                Cap::Butt => {}
                Cap::Round => s.push_str(" stroke-linecap=\"round\""),
                Cap::Square => s.push_str(" stroke-linecap=\"square\""),
            }
            if let Some(d) = st
                .dash
                .as_ref()
                .filter(|d| d.pattern.iter().any(|v| *v > 0.0))
            {
                let list: Vec<String> = d.pattern.iter().map(|v| num(*v)).collect();
                let _ = write!(s, " stroke-dasharray=\"{}\"", list.join(" "));
                if d.offset != 0.0 {
                    let _ = write!(s, " stroke-dashoffset=\"{}\"", num(d.offset));
                }
            }
        }
        if let Some(local) = local {
            let reach = style
                .stroke
                .as_ref()
                .map_or(0.0, |k| k.width * k.miter_limit.max(1.0));
            self.transparency(&mut s, style.transparency, local, reach);
        }
        s
    }

    /// The attribute for `t` on a shape whose own box is `local` and whose ink reaches at most
    /// `reach` beyond it (its stroke).
    fn transparency(&mut self, s: &mut String, t: Transparency, local: Rect, reach: f64) {
        match resolve_transparency(t, local) {
            None => {}
            Some(Alpha::Flat(a)) => {
                let _ = write!(s, " opacity=\"{}\"", num(f64::from(a)));
            }
            Some(gradient) => {
                let id = self.mask_id(&gradient, local.inflate(reach + 2.0, reach + 2.0));
                let _ = write!(s, " mask=\"url(#{id})\"");
            }
        }
    }

    /// The id of a `<mask>` that scales what it is applied to by `alpha`, over `area`, writing it
    /// the first time. A mask is in the user space of the element using it, the same space the
    /// shape's geometry is in, and its extent is set explicitly because the default is only
    /// 10% beyond the shape's box and would cut off a wide stroke.
    fn mask_id(&mut self, alpha: &Alpha, area: Rect) -> String {
        let white = |a: f32| [255, 255, 255, (a.clamp(0.0, 1.0) * 255.0).round() as u8];
        let stops = |a0: f32, a1: f32| {
            vec![
                GradientStop {
                    offset: 0.0,
                    color: white(a0),
                },
                GradientStop {
                    offset: 1.0,
                    color: white(a1),
                },
            ]
        };
        let fill = match *alpha {
            Alpha::Flat(_) => return String::new(),
            Alpha::Linear { p0, p1, a0, a1 } => {
                let head = format!(
                    "linearGradient gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"",
                    num(p0.x),
                    num(p0.y),
                    num(p1.x),
                    num(p1.y)
                );
                self.gradient("linearGradient", &head, &stops(a0, a1))
            }
            Alpha::Radial {
                center,
                rx,
                ry,
                a0,
                a1,
            } => {
                // A circle of radius rx, squashed to the ellipse about its centre.
                let squash = Affine::translate(center.to_vec2())
                    * Affine::scale_non_uniform(1.0, ry / rx)
                    * Affine::translate(-center.to_vec2());
                let head = format!(
                    "radialGradient gradientUnits=\"userSpaceOnUse\" cx=\"{}\" cy=\"{}\" r=\"{}\"{}",
                    num(center.x),
                    num(center.y),
                    num(rx),
                    gradient_transform_attr(squash)
                );
                self.gradient("radialGradient", &head, &stops(a0, a1))
            }
        };
        let rect = format!(
            "x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"",
            num(area.x0),
            num(area.y0),
            num(area.width()),
            num(area.height())
        );
        let key = format!("{rect} {fill}");
        if let Some(id) = self.masks.get(&key) {
            return id.clone();
        }
        let id = self.unique_id("fade", "fade");
        let _ = writeln!(
            self.defs,
            "    <mask id=\"{id}\" maskUnits=\"userSpaceOnUse\" {rect}>\n      <rect {rect} fill=\"url(#{fill})\"/>\n    </mask>"
        );
        self.masks.insert(key, id.clone());
        id
    }

    fn paint(&mut self, s: &mut String, prop: &str, paint: &Paint) {
        match paint {
            Paint::Solid(c) => {
                let _ = write!(s, " {prop}=\"{}\"", hex(*c));
                if c[3] != 255 {
                    let _ = write!(s, " {prop}-opacity=\"{}\"", alpha(c[3]));
                }
            }
            Paint::Linear {
                p0,
                p1,
                transform,
                stops,
            } => {
                let body = format!(
                    "linearGradient gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"{}",
                    num(p0.x),
                    num(p0.y),
                    num(p1.x),
                    num(p1.y),
                    gradient_transform_attr(*transform)
                );
                let id = self.gradient("linearGradient", &body, stops);
                let _ = write!(s, " {prop}=\"url(#{id})\"");
            }
            Paint::Radial {
                center,
                radius,
                transform,
                stops,
            } => {
                let body = format!(
                    "radialGradient gradientUnits=\"userSpaceOnUse\" cx=\"{}\" cy=\"{}\" r=\"{}\"{}",
                    num(center.x),
                    num(center.y),
                    num(*radius),
                    gradient_transform_attr(*transform)
                );
                let id = self.gradient("radialGradient", &body, stops);
                let _ = write!(s, " {prop}=\"url(#{id})\"");
            }
        }
    }

    /// Register a gradient (once per distinct definition) and return its id.
    fn gradient(&mut self, tag: &str, head: &str, stops: &[GradientStop]) -> String {
        let mut stop_markup = String::new();
        for st in stops {
            let _ = write!(
                stop_markup,
                "      <stop offset=\"{}\" stop-color=\"{}\"",
                num(st.offset.clamp(0.0, 1.0) as f64),
                hex(st.color)
            );
            if st.color[3] != 255 {
                let _ = write!(stop_markup, " stop-opacity=\"{}\"", alpha(st.color[3]));
            }
            stop_markup.push_str("/>\n");
        }
        let key = format!("{head}\n{stop_markup}");
        if let Some(id) = self.gradients.get(&key) {
            return id.clone();
        }
        let id = format!("gradient-{}", self.gradients.len() + 1);
        self.ids.insert(id.clone());
        let _ = write!(
            self.defs,
            "    <{head} id=\"{id}\">\n{stop_markup}    </{tag}>\n"
        );
        self.gradients.insert(key, id.clone());
        id
    }

    /// An XML-safe id derived from `name`, unique in the file.
    /// The id of a `<clipPath>` for `path`, writing it to the definitions the first time. The
    /// outline is in the clipped group's own space, which is the user space of the element
    /// that references it (its `transform` included), exactly how Zara defines it.
    fn clip_id(&mut self, path: &BezPath) -> String {
        let d = path_data(path);
        if let Some(id) = self.clips.get(&d) {
            return id.clone();
        }
        let id = self.unique_id("clip", "clip");
        let _ = writeln!(
            self.defs,
            "    <clipPath id=\"{id}\">\n      <path d=\"{d}\"/>\n    </clipPath>"
        );
        self.clips.insert(d, id.clone());
        id
    }

    fn unique_id(&mut self, name: &str, fallback: &str) -> String {
        let mut base = String::new();
        for c in name.chars() {
            if c.is_ascii_alphanumeric() || c == '_' {
                base.push(c);
            } else if !base.ends_with('-') {
                base.push('-'); // a run of other characters becomes one dash
            }
        }
        let base_trim = base.trim_matches('-').to_string();
        base = if base_trim.is_empty() {
            fallback.to_string()
        } else {
            base_trim
        };
        if !base.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            base = format!("{fallback}-{base}");
        }
        let mut id = base.clone();
        let mut k = 2;
        while !self.ids.insert(id.clone()) {
            id = format!("{base}-{k}");
            k += 1;
        }
        id
    }
}

/// The box a shape's own geometry covers, before its transform and without its stroke.
fn local_box(kind: &Kind) -> Option<Rect> {
    kind.local_path().map(|p| p.bounding_box())
}

/// ` transform="…"` for a non-identity transform, using the shortest readable form.
fn transform_attr(t: Affine) -> String {
    let [a, b, c, d, e, f] = t.as_coeffs();
    if t == Affine::IDENTITY {
        String::new()
    } else if (a, b, c, d) == (1.0, 0.0, 0.0, 1.0) {
        format!(" transform=\"translate({} {})\"", num(e), num(f))
    } else if (b, c, e, f) == (0.0, 0.0, 0.0, 0.0) {
        format!(" transform=\"scale({} {})\"", num(a), num(d))
    } else {
        format!(
            " transform=\"matrix({} {} {} {} {} {})\"",
            num(a),
            num(b),
            num(c),
            num(d),
            num(e),
            num(f)
        )
    }
}

/// ` gradientTransform="…"` for a non-identity gradient transform.
fn gradient_transform_attr(t: Affine) -> String {
    transform_attr(t).replace(" transform=", " gradientTransform=")
}

fn path_data(p: &BezPath) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(p.elements().len());
    for el in p.elements() {
        parts.push(match el {
            PathEl::MoveTo(a) => format!("M{} {}", num(a.x), num(a.y)),
            PathEl::LineTo(a) => format!("L{} {}", num(a.x), num(a.y)),
            PathEl::QuadTo(a, b) => {
                format!("Q{} {} {} {}", num(a.x), num(a.y), num(b.x), num(b.y))
            }
            PathEl::CurveTo(a, b, c) => format!(
                "C{} {} {} {} {} {}",
                num(a.x),
                num(a.y),
                num(b.x),
                num(b.y),
                num(c.x),
                num(c.y)
            ),
            PathEl::ClosePath => "Z".to_string(),
        });
    }
    parts.join(" ")
}

/// A number with at most four decimals and no trailing zeros; never `-0`, `NaN` or an exponent.
fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let mut s = format!("{v:.4}");
    if s.contains('.') {
        s.truncate(s.trim_end_matches('0').len());
        s.truncate(s.trim_end_matches('.').len());
    }
    if s == "-0" {
        s = "0".to_string();
    }
    s
}

fn hex(c: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Opacity for an alpha byte, to three decimals.
fn alpha(a: u8) -> String {
    let mut s = format!("{:.3}", f64::from(a) / 255.0);
    s.truncate(s.trim_end_matches('0').len());
    s.truncate(s.trim_end_matches('.').len());
    s
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
