//! `vello_cpu` backend: records each visible object into a tile-sized
//! `RenderContext` and rasterises it into the tile buffer.

use std::sync::Arc;
use vello_cpu::color::{AlphaColor, Srgb};

use vello_cpu::kurbo::{Affine, BezPath, Rect as KRect, Stroke};
use vello_cpu::peniko::{
    ColorStop, ColorStops, Extend, Gradient, ImageSampler, LinearGradientPosition,
    RadialGradientPosition,
};
use vello_cpu::{Image, ImageSource, Pixmap, RenderContext, Resources};

use crate::{
    Cancelled, Paint, PathObj, Renderer, Scene, Stop, TileBuf, TileRequest, Token, TILE_SIZE,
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

impl VelloCpuRenderer {
    /// Set the context paint; false if the paint draws nothing (e.g. no stops).
    fn set_paint(&mut self, paint: &Paint) -> bool {
        match paint {
            Paint::Solid(c) => {
                self.ctx.reset_paint_transform();
                self.ctx.set_paint(color(*c));
            }
            Paint::Linear { stops: s, .. } | Paint::Radial { stops: s, .. } if s.is_empty() => {
                return false;
            }
            Paint::Linear { stops: s, .. } | Paint::Radial { stops: s, .. } if s.len() == 1 => {
                self.ctx.reset_paint_transform();
                self.ctx.set_paint(color(s[0].color));
            }
            Paint::Linear {
                p0,
                p1,
                transform,
                stops: s,
            } => {
                self.ctx.set_paint_transform(*transform);
                self.ctx.set_paint(Gradient {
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
                self.ctx.set_paint_transform(*transform);
                self.ctx.set_paint(Gradient {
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
