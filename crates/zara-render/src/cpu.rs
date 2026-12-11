//! `vello_cpu` backend: records each visible object into a tile-sized
//! `RenderContext` and rasterises it into the tile buffer.

use std::sync::Arc;
use vello_cpu::color::{AlphaColor, Srgb};

use vello_cpu::kurbo::{Affine, BezPath, Rect as KRect, Stroke};
use vello_cpu::peniko::{
    BlendMode, ColorStop, ColorStops, Compose, Extend, Gradient, ImageSampler,
    LinearGradientPosition, Mix, RadialGradientPosition,
};
use vello_cpu::{Image, ImageSource, Pixmap, RenderContext, Resources};

use crate::{
    Alpha, Cancelled, Paint, PathObj, Renderer, Scene, Stop, TileBuf, TileRequest, Token, TILE_SIZE,
};

pub struct VelloCpuRenderer {
    ctx: RenderContext,
    resources: Resources,
    pixmap: Pixmap,
}

impl VelloCpuRenderer {
    pub fn new() -> Self {
        let t = TILE_SIZE as u16;
        Self {
            ctx: RenderContext::new(t, t),
            resources: Resources::new(),
            pixmap: Pixmap::new(t, t),
        }
    }
}

fn color(c: [u8; 4]) -> AlphaColor<Srgb> {
    AlphaColor::<Srgb>::from_rgba8(c[0], c[1], c[2], c[3])
}

fn stops(stops: &[Stop]) -> ColorStops {
    let v: Vec<ColorStop> = stops
        .iter()
        .map(|s| ColorStop::from((s.offset, color(s.color))))
        .collect();
    ColorStops::from(v.as_slice())
}

/// `paint` with its alpha scaled by `a` (0 to 1).
fn scale_alpha(paint: &Paint, a: f32) -> Paint {
    let scale = |c: [u8; 4]| [c[0], c[1], c[2], (f32::from(c[3]) * a).round() as u8];
    let stops = |s: &[Stop]| {
        s.iter()
            .map(|st| Stop {
                offset: st.offset,
                color: scale(st.color),
            })
            .collect::<Vec<_>>()
    };
    match paint {
        Paint::Solid(c) => Paint::Solid(scale(*c)),
        Paint::Linear {
            p0,
            p1,
            transform,
            stops: s,
        } => Paint::Linear {
            p0: *p0,
            p1: *p1,
            transform: *transform,
            stops: stops(s),
        },
        Paint::Radial {
            center,
            radius,
            transform,
            stops: s,
        } => Paint::Radial {
            center: *center,
            radius: *radius,
            transform: *transform,
            stops: stops(s),
        },
    }
}

/// The gradient that is multiplied into an object's alpha: white, with the object's opacity as
/// its alpha. `None` for flat opacity (a layer opacity does that) and for shapes with no extent
/// to spread a gradient over.
fn alpha_paint(alpha: &Alpha) -> Option<Paint> {
    let stop = |offset: f32, a: f32| Stop {
        offset,
        color: [255, 255, 255, (a.clamp(0.0, 1.0) * 255.0).round() as u8],
    };
    match *alpha {
        Alpha::Flat(_) => None,
        Alpha::Linear { p0, p1, a0, a1 } => Some(Paint::Linear {
            p0,
            p1,
            transform: Affine::IDENTITY,
            stops: vec![stop(0.0, a0), stop(1.0, a1)],
        }),
        Alpha::Radial {
            center,
            rx,
            ry,
            a0,
            a1,
        } => {
            if !(rx > 0.0 && ry > 0.0) {
                return None;
            }
            // A circle of radius rx, squashed to the ellipse about its centre.
            let c = center.to_vec2();
            Some(Paint::Radial {
                center,
                radius: rx,
                transform: Affine::translate(c)
                    * Affine::scale_non_uniform(1.0, ry / rx)
                    * Affine::translate(-c),
                stops: vec![stop(0.0, a0), stop(1.0, a1)],
            })
        }
    }
}

/// Set `ctx`'s paint; false if the paint draws nothing (e.g. no stops).
fn apply_paint(ctx: &mut RenderContext, paint: &Paint) -> bool {
    {
        match paint {
            Paint::Solid(c) => {
                ctx.reset_paint_transform();
                ctx.set_paint(color(*c));
            }
            Paint::Linear { stops: s, .. } | Paint::Radial { stops: s, .. } if s.is_empty() => {
                return false;
            }
            Paint::Linear { stops: s, .. } | Paint::Radial { stops: s, .. } if s.len() == 1 => {
                ctx.reset_paint_transform();
                ctx.set_paint(color(s[0].color));
            }
            Paint::Linear {
                p0,
                p1,
                transform,
                stops: s,
            } => {
                ctx.set_paint_transform(*transform);
                ctx.set_paint(Gradient {
                    kind: LinearGradientPosition {
                        start: *p0,
                        end: *p1,
                    }
                    .into(),
                    stops: stops(s),
                    extend: Extend::Pad,
                    ..Default::default()
                });
            }
            Paint::Radial {
                center,
                radius,
                transform,
                stops: s,
            } => {
                ctx.set_paint_transform(*transform);
                ctx.set_paint(Gradient {
                    kind: RadialGradientPosition {
                        start_center: *center,
                        start_radius: 0.0,
                        end_center: *center,
                        end_radius: *radius as f32,
                    }
                    .into(),
                    stops: stops(s),
                    extend: Extend::Pad,
                    ..Default::default()
                });
            }
        }
        true
    }
}

impl VelloCpuRenderer {
    /// Set the main context's paint; false if the paint draws nothing.
    fn set_paint(&mut self, paint: &Paint) -> bool {
        apply_paint(&mut self.ctx, paint)
    }

    fn close_clips(&mut self, open: &mut Option<Arc<Vec<BezPath>>>) {
        if let Some(c) = open.take() {
            for _ in c.iter() {
                self.ctx.pop_clip();
            }
        }
    }

    /// Draw one object. `base` maps world space to tile pixels.
    fn draw(&mut self, obj: &PathObj, base: Affine) {
        // Rectangles without a path are already in world space.
        let (path, transform) = match &obj.path {
            Some(p) => (Some(p), base * obj.transform),
            None => (None, base),
        };
        self.ctx.set_transform(transform);
        let rect = KRect::new(
            obj.bounds.x0 as f64,
            obj.bounds.y0 as f64,
            obj.bounds.x1 as f64,
            obj.bounds.y1 as f64,
        );
        // See-through objects are drawn into a layer of their own, so the whole object (fill,
        // stroke, picture) is one thing: a stroke does not show the fill beneath it. A flat
        // value is the layer's opacity. A gradient is multiplied into the layer's alpha once the
        // object is drawn (see the end of this function), which only touches the object's own
        // area, unlike a tile-sized mask.
        let mut layer = false;
        let mut fade: Option<(Paint, KRect)> = None;
        match obj.alpha {
            None => {}
            Some(Alpha::Flat(a)) => {
                if a <= 0.0 {
                    return;
                }
                if obj.stroke.is_none() && obj.image.is_none() {
                    // One thing to draw, so scaling its paint's alpha is the same as a layer
                    // with that opacity, without the layer.
                    if let Some(fill) = &obj.fill {
                        if self.set_paint(&scale_alpha(fill, a)) {
                            match path {
                                Some(p) => self.ctx.fill_path(p),
                                None => self.ctx.fill_rect(&rect),
                            }
                        }
                    }
                    return;
                }
                self.ctx.push_opacity_layer(a);
                layer = true;
            }
            Some(gradient) => {
                // The object's box in its own space, which is what the gradient is laid over.
                let local = if obj.path.is_some() {
                    if obj.transform.determinant().abs() < 1e-12 || !obj.transform.is_finite() {
                        return;
                    }
                    obj.transform.inverse().transform_rect_bbox(rect)
                } else {
                    rect
                };
                match alpha_paint(&gradient) {
                    Some(paint) => {
                        self.ctx.push_layer(None, None, None, None, None);
                        layer = true;
                        fade = Some((paint, local.inflate(2.0, 2.0)));
                    }
                    // Nothing to spread the gradient over (a degenerate shape): draw nothing.
                    None => return,
                }
            }
        }
        if let (Some(img), Some(p)) = (&obj.image, path) {
            // The picture is stretched over the path's box (a rectangle from the origin).
            if let Some(pixmap) = img.pixmap() {
                let b = vello_cpu::kurbo::Shape::bounding_box(p.as_ref());
                if img.width > 0 && img.height > 0 && b.width() > 0.0 && b.height() > 0.0 {
                    self.ctx.set_paint_transform(
                        Affine::translate((b.x0, b.y0))
                            * Affine::scale_non_uniform(
                                b.width() / f64::from(img.width),
                                b.height() / f64::from(img.height),
                            ),
                    );
                    self.ctx.set_paint(Image {
                        image: ImageSource::Pixmap(pixmap.clone()),
                        sampler: ImageSampler::default(),
                    });
                    self.ctx.fill_path(p);
                    self.ctx.reset_paint_transform();
                }
            }
        }
        if let Some(fill) = &obj.fill {
            if self.set_paint(fill) {
                match path {
                    Some(p) => self.ctx.fill_path(p),
                    None => self.ctx.fill_rect(&rect),
                }
            }
        }
        if let Some(st) = &obj.stroke {
            if st.width > 0.0 && self.set_paint(&st.paint) {
                let mut k = Stroke::new(st.width)
                    .with_join(st.join)
                    .with_caps(st.cap)
                    .with_miter_limit(st.miter_limit);
                if let Some((pattern, offset)) = &st.dash {
                    k = k.with_dashes(*offset, pattern.iter().copied());
                }
                self.ctx.set_stroke(k);
                match path {
                    Some(p) => self.ctx.stroke_path(p),
                    None => self.ctx.stroke_rect(&rect),
                }
            }
        }
        if let Some((paint, area)) = fade {
            // Destination-in keeps what is already in the layer, scaled by the gradient's alpha
            // where the gradient is drawn (and the gradient covers the whole object).
            self.ctx.set_transform(transform);
            self.ctx
                .set_blend_mode(BlendMode::new(Mix::Normal, Compose::DestIn));
            if apply_paint(&mut self.ctx, &paint) {
                self.ctx.fill_rect(&area);
            }
            self.ctx.set_blend_mode(BlendMode::default());
        }
        if layer {
            self.ctx.pop_layer();
        }
    }
}

impl Default for VelloCpuRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer for VelloCpuRenderer {
    fn name(&self) -> &'static str {
        "vello_cpu"
    }

    fn render_tile(
        &mut self,
        scene: &Scene,
        req: &TileRequest,
        token: &Token,
        out: &mut TileBuf,
    ) -> Result<(), Cancelled> {
        let tile = req.world_rect(); // output area, world space
        let query = req.query_rect(); // same area, in untranslated scene space
        let s = req.scale as f64;
        let ts = TILE_SIZE as f64;

        self.ctx.reset();
        // World -> tile pixels: shift to the tile origin, then scale.
        let base = Affine::scale(s)
            * Affine::translate((
                (req.offset.0 - tile.x0) as f64,
                (req.offset.1 - tile.y0) as f64,
            ));
        self.ctx.set_transform(base);

        // Opaque white background (skipped for overlay layers, which start transparent).
        if !req.transparent {
            self.ctx
                .set_paint(AlphaColor::<Srgb>::from_rgba8(255, 255, 255, 255));
            self.ctx.fill_rect(&KRect::new(
                query.x0 as f64,
                query.y0 as f64,
                query.x0 as f64 + ts / s,
                query.y0 as f64 + ts / s,
            ));
        }

        // Clips stay open across consecutive objects that share them (the members of one
        // clipped group), so a group of thousands of shapes sets its clip up once.
        let mut open: Option<Arc<Vec<BezPath>>> = None;
        for (i, obj) in scene.objects.iter().enumerate() {
            if i % 256 == 0 && token.is_cancelled() {
                return Err(Cancelled);
            }
            if scene.is_hidden(obj.id) || !obj.bounds.intersects(&query) {
                continue;
            }
            let same = match (&open, &obj.clips) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            };
            if !same {
                self.close_clips(&mut open);
                if let Some(c) = &obj.clips {
                    self.ctx.set_transform(base);
                    for path in c.iter() {
                        self.ctx.push_clip_path(path);
                    }
                    open = Some(c.clone());
                }
            }
            self.draw(obj, base);
        }
        self.close_clips(&mut open);

        // Rasterisation is the expensive step; skip it if already stale.
        if token.is_cancelled() {
            return Err(Cancelled);
        }
        self.ctx.flush();
        self.ctx.render(&mut self.pixmap, &mut self.resources);
        out.rgba.copy_from_slice(self.pixmap.data_as_u8_slice());
        Ok(())
    }
}
