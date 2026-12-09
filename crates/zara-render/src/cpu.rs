//! `vello_cpu` backend: records each visible object into a tile-sized
//! `RenderContext` and rasterises it into the tile buffer.

use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::kurbo::{Affine, Rect as KRect};
use vello_cpu::{Pixmap, RenderContext, Resources};

use crate::{Cancelled, Renderer, Scene, TileBuf, TileRequest, Token, TILE_SIZE};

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
        self.ctx.set_transform(
            Affine::scale(s)
                * Affine::translate((
                    (req.offset.0 - tile.x0) as f64,
                    (req.offset.1 - tile.y0) as f64,
                )),
        );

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

        for (i, obj) in scene.objects.iter().enumerate() {
            if i % 256 == 0 && token.is_cancelled() {
                return Err(Cancelled);
            }
            if !obj.bounds.intersects(&query) {
                continue;
            }
            let [r, g, b, a] = obj.color;
            self.ctx
                .set_paint(AlphaColor::<Srgb>::from_rgba8(r, g, b, a));
            match &obj.path {
                Some(p) => self.ctx.fill_path(p),
                None => self.ctx.fill_rect(&KRect::new(
                    obj.bounds.x0 as f64,
                    obj.bounds.y0 as f64,
                    obj.bounds.x1 as f64,
                    obj.bounds.y1 as f64,
                )),
            }
        }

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
