use kurbo::{Affine, BezPath, Ellipse, Point, Rect, RoundedRect, Shape};
use serde::{Deserialize, Serialize};

/// Stable object identity: never reused within a document, survives undo/redo
/// and save/load.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjId(pub u64);

fn identity() -> Affine {
    Affine::IDENTITY
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub offset: f32,
    pub color: [u8; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Paint {
    Solid([u8; 4]),
    /// `transform` maps gradient space (where `p0` and `p1` are given) into the object's
    /// local space. Gradients made in the editor leave it at the identity; imported SVG
    /// gradients (bounding-box units, `gradientTransform`) use it to stay exact.
    Linear {
        p0: Point,
        p1: Point,
        #[serde(default = "identity")]
        transform: Affine,
        stops: Vec<GradientStop>,
    },
    Radial {
        center: Point,
        radius: f64,
        #[serde(default = "identity")]
        transform: Affine,
        stops: Vec<GradientStop>,
    },
}

impl Paint {
    /// One colour standing for the paint: the colour itself, or a gradient's first stop.
    pub fn primary_color(&self) -> Option<[u8; 4]> {
        match self {
            Paint::Solid(c) => Some(*c),
            Paint::Linear { stops, .. } | Paint::Radial { stops, .. } => {
                stops.first().map(|s| s.color)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dash {
    pub pattern: Vec<f64>,
    pub offset: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub paint: Paint,
    pub width: f64,
    pub join: Join,
    pub cap: Cap,
    pub miter_limit: f64,
    pub dash: Option<Dash>,
}

impl Stroke {
    pub fn solid(color: [u8; 4], width: f64) -> Self {
        Self {
            paint: Paint::Solid(color),
            width,
            join: Join::Miter,
            cap: Cap::Butt,
            miter_limit: 4.0,
            dash: None,
        }
    }
}

/// How see-through a shape is, fill and stroke together (a whole-shape setting, so the stroke
/// does not show the fill through it where they overlap).
///
/// Values are transparency, not opacity: 0 is fully solid, 1 is invisible (the panel shows them
/// as percentages). The gradients are laid out over the shape's own box, so they move, scale
/// and rotate with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Transparency {
    /// Fully solid.
    #[default]
    None,
    /// The same everywhere.
    Flat { value: f64 },
    /// From `start` to `end` along a line through the middle of the box. `angle` is in degrees:
    /// 0 runs left to right, 90 top to bottom.
    Linear { start: f64, end: f64, angle: f64 },
    /// From `start` in the middle to `end` at the edge of the ellipse that fits the box, so it
    /// follows the shape's proportions.
    Radial { start: f64, end: f64 },
}

/// Which kind of transparency a shape has (what the panel's mode buttons show).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransparencyMode {
    None,
    Flat,
    Linear,
    Radial,
}

impl Transparency {
    pub fn mode(&self) -> TransparencyMode {
        match self {
            Transparency::None => TransparencyMode::None,
            Transparency::Flat { .. } => TransparencyMode::Flat,
            Transparency::Linear { .. } => TransparencyMode::Linear,
            Transparency::Radial { .. } => TransparencyMode::Radial,
        }
    }

    /// The first value: a flat shape's only one, a gradient's start (0 if there is none).
    pub fn start(&self) -> f64 {
        match *self {
            Transparency::None => 0.0,
            Transparency::Flat { value } => value,
            Transparency::Linear { start, .. } | Transparency::Radial { start, .. } => start,
        }
    }

    /// A gradient's end value (a flat shape's only value, 0 if there is none).
    pub fn end(&self) -> f64 {
        match *self {
            Transparency::None => 0.0,
            Transparency::Flat { value } => value,
            Transparency::Linear { end, .. } | Transparency::Radial { end, .. } => end,
        }
    }

    /// A linear gradient's angle in degrees (0 for the others).
    pub fn angle(&self) -> f64 {
        match *self {
            Transparency::Linear { angle, .. } => angle,
            _ => 0.0,
        }
    }

    /// The same shape's transparency as another kind, keeping what carries over: flat to a
    /// gradient starts at the flat value and fades towards the far side (so the change is
    /// visible), a gradient to flat keeps its start, and linear and radial swap freely. From
    /// none, flat is half see-through and a gradient fades from solid to invisible.
    pub fn to_mode(self, mode: TransparencyMode) -> Self {
        if self.mode() == mode {
            return self;
        }
        let (start, end) = match self {
            Transparency::None => (0.0, 1.0),
            Transparency::Flat { value } => (value, if value < 0.5 { 1.0 } else { 0.0 }),
            Transparency::Linear { start, end, .. } | Transparency::Radial { start, end } => {
                (start, end)
            }
        };
        match mode {
            TransparencyMode::None => Transparency::None,
            TransparencyMode::Flat => Transparency::Flat {
                value: if self.is_none() { 0.5 } else { start },
            },
            TransparencyMode::Linear => Transparency::Linear {
                start,
                end,
                angle: 0.0,
            },
            TransparencyMode::Radial => Transparency::Radial { start, end },
        }
    }

    /// With the first value set to `v` (forced into range); unchanged if there is none.
    pub fn with_start(self, v: f64) -> Self {
        let v = if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self {
            Transparency::None => Transparency::None,
            Transparency::Flat { .. } => Transparency::Flat { value: v },
            Transparency::Linear { end, angle, .. } => Transparency::Linear {
                start: v,
                end,
                angle,
            },
            Transparency::Radial { end, .. } => Transparency::Radial { start: v, end },
        }
    }

    /// With a gradient's end value set to `v` (forced into range); unchanged for the others.
    pub fn with_end(self, v: f64) -> Self {
        let v = if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self {
            Transparency::Linear { start, angle, .. } => Transparency::Linear {
                start,
                end: v,
                angle,
            },
            Transparency::Radial { start, .. } => Transparency::Radial { start, end: v },
            other => other,
        }
    }

    /// With a linear gradient's angle set (in degrees, wrapped to 0 up to 360); unchanged for
    /// the others.
    pub fn with_angle(self, degrees: f64) -> Self {
        match self {
            Transparency::Linear { start, end, .. } if degrees.is_finite() => {
                Transparency::Linear {
                    start,
                    end,
                    angle: degrees.rem_euclid(360.0),
                }
            }
            other => other,
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self, Transparency::None)
    }

    /// True if drawing with it would look the same as without: unset, or nothing see-through.
    pub fn is_solid(&self) -> bool {
        match *self {
            Transparency::None => true,
            Transparency::Flat { value } => value <= 0.0,
            Transparency::Linear { start, end, .. } | Transparency::Radial { start, end } => {
                start <= 0.0 && end <= 0.0
            }
        }
    }

    /// The same with every value forced into range (0 to 1, any angle) and anything not a
    /// number treated as solid, so a damaged file cannot produce nonsense.
    pub fn sanitized(self) -> Self {
        let t = |v: f64| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        match self {
            Transparency::None => Transparency::None,
            Transparency::Flat { value } => Transparency::Flat { value: t(value) },
            Transparency::Linear { start, end, angle } => Transparency::Linear {
                start: t(start),
                end: t(end),
                angle: if angle.is_finite() { angle } else { 0.0 },
            },
            Transparency::Radial { start, end } => Transparency::Radial {
                start: t(start),
                end: t(end),
            },
        }
    }

    /// Start and end exchanged (a flat value or none is unchanged).
    pub fn swapped(self) -> Self {
        match self {
            Transparency::Linear { start, end, angle } => Transparency::Linear {
                start: end,
                end: start,
                angle,
            },
            Transparency::Radial { start, end } => Transparency::Radial {
                start: end,
                end: start,
            },
            other => other,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub fill: Option<Paint>,
    pub stroke: Option<Stroke>,
    /// Older files have none, and files without any do not write it.
    #[serde(default, skip_serializing_if = "Transparency::is_none")]
    pub transparency: Transparency,
}

impl Style {
    pub fn fill(color: [u8; 4]) -> Self {
        Self {
            fill: Some(Paint::Solid(color)),
            stroke: None,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    /// Top-level container; the document's roots are layers.
    Layer {
        children: Vec<ObjId>,
    },
    Group {
        children: Vec<ObjId>,
    },
    Path(BezPath),
    /// Parametric rectangle at the local origin; `radius` rounds the corners.
    Rect {
        w: f64,
        h: f64,
        radius: f64,
    },
    /// Parametric ellipse centred on the local origin.
    Ellipse {
        rx: f64,
        ry: f64,
    },
    /// Text, laid out with zara-text and drawn as glyph outlines filled with the node's fill.
    /// With `width` it wraps at that width (area text); without, it breaks only at newlines
    /// (point text). The local origin is the top-left of the first line's box.
    Text {
        text: String,
        style: zara_text::TextStyle,
        width: Option<f64>,
    },
    /// A raster picture stretched over the rectangle from the local origin to `(w, h)`.
    Image {
        w: f64,
        h: f64,
        image: crate::ImageData,
    },
}

impl Kind {
    pub fn children(&self) -> &[ObjId] {
        match self {
            Kind::Layer { children } | Kind::Group { children } => children,
            _ => &[],
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<ObjId>> {
        match self {
            Kind::Layer { children } | Kind::Group { children } => Some(children),
            _ => None,
        }
    }

    pub fn is_container(&self) -> bool {
        matches!(self, Kind::Layer { .. } | Kind::Group { .. })
    }

    /// Geometry in local space; `None` for containers.
    pub fn local_path(&self) -> Option<BezPath> {
        match self {
            Kind::Path(p) => Some(p.clone()),
            Kind::Rect { w, h, radius } => Some(if *radius > 0.0 {
                RoundedRect::new(0.0, 0.0, *w, *h, *radius).to_path(0.1)
            } else {
                Rect::new(0.0, 0.0, *w, *h).to_path(0.1)
            }),
            Kind::Ellipse { rx, ry } => {
                Some(Ellipse::new((0.0, 0.0), (*rx, *ry), 0.0).to_path(0.1))
            }
            Kind::Image { w, h, .. } => Some(Rect::new(0.0, 0.0, *w, *h).to_path(0.1)),
            Kind::Text { text, style, width } => {
                Some(zara_text::layout(text, style, *width).outline.clone())
            }
            _ => None,
        }
    }

    /// Bounding box in local space (fill only); `None` for containers.
    pub fn local_bounds(&self) -> Option<Rect> {
        match self {
            Kind::Path(p) => Some(p.control_box()),
            Kind::Rect { w, h, .. } | Kind::Image { w, h, .. } => Some(Rect::new(0.0, 0.0, *w, *h)),
            Kind::Ellipse { rx, ry } => Some(Rect::new(-rx, -ry, *rx, *ry)),
            Kind::Text { text, style, width } => {
                let l = zara_text::layout(text, style, *width);
                Some(Rect::new(0.0, 0.0, width.unwrap_or(l.width), l.height))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: ObjId,
    /// `None` for top-level layers.
    pub parent: Option<ObjId>,
    pub kind: Kind,
    /// Local transform, relative to the parent.
    pub transform: Affine,
    pub style: Style,
    pub visible: bool,
    pub name: Option<String>,
    /// Limits everything inside a layer or group to this outline (non-zero fill), given in the
    /// node's own coordinate space, so it moves and scales with the node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<kurbo::BezPath>,
}

impl Node {
    pub fn new(id: ObjId, kind: Kind) -> Self {
        Self {
            id,
            parent: None,
            kind,
            transform: Affine::IDENTITY,
            style: Style::default(),
            visible: true,
            name: None,
            clip: None,
        }
    }

    pub fn with_clip(mut self, clip: kurbo::BezPath) -> Self {
        self.clip = Some(clip);
        self
    }

    pub fn with_style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    pub fn with_transform(mut self, t: Affine) -> Self {
        self.transform = t;
        self
    }
}

/// Bounding box of a rect after an affine transform (conservative for curves).
pub(crate) fn transform_rect(t: Affine, r: Rect) -> Rect {
    let pts = [
        t * Point::new(r.x0, r.y0),
        t * Point::new(r.x1, r.y0),
        t * Point::new(r.x1, r.y1),
        t * Point::new(r.x0, r.y1),
    ];
    let mut out = Rect::new(pts[0].x, pts[0].y, pts[0].x, pts[0].y);
    for p in &pts[1..] {
        out = out.union_pt(*p);
    }
    out
}

/// Uniform-scale estimate of an affine (geometric mean of its axis scales).
pub(crate) fn mean_scale(t: Affine) -> f64 {
    t.determinant().abs().sqrt()
}
