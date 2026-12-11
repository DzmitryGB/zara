//! Renderer interface, generation-based cancellation and tile cache (M0).
//!
//! Backends (vello_cpu, vello GPU, tiny-skia) implement [`Renderer`]. The
//! [`ReferenceRenderer`] here is a trivial bounding-box filler used to exercise
//! the pipeline and the benchmark harness before a real backend is wired in.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use vello_cpu::kurbo::{Affine, BezPath, Shape};

mod cpu;
mod paint;
mod pool;
pub mod synth;
pub use cpu::VelloCpuRenderer;
pub use paint::{Cap, Join, Paint, Stop, StrokeSpec};
pub use pool::{TilePool, TileResult};
pub use vello_cpu::kurbo;

pub const TILE_SIZE: u32 = 256;
const TILE_BYTES: usize = (TILE_SIZE * TILE_SIZE * 4) as usize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }
}

/// A raster image to draw: PNG bytes plus the decoded pixels, which are made the first time a
/// renderer needs them and kept for every later tile.
pub struct RenderImage {
    pub width: u32,
    pub height: u32,
    /// The encoded PNG, for writers (PDF) that embed it as it is.
    pub png: Arc<Vec<u8>>,
    pixmap: std::sync::OnceLock<Option<Arc<vello_cpu::Pixmap>>>,
}

impl RenderImage {
    pub fn new(width: u32, height: u32, png: Arc<Vec<u8>>) -> Self {
        Self {
            width,
            height,
            png,
            pixmap: std::sync::OnceLock::new(),
        }
    }

    /// The decoded pixels (premultiplied), or `None` if the PNG cannot be decoded.
    pub(crate) fn pixmap(&self) -> Option<&Arc<vello_cpu::Pixmap>> {
        self.pixmap
            .get_or_init(|| {
                vello_cpu::Pixmap::from_png(std::io::Cursor::new(self.png.as_slice()))
                    .ok()
                    .map(Arc::new)
            })
            .as_ref()
    }
}

impl fmt::Debug for RenderImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "RenderImage({}x{}, {} bytes)",
            self.width,
            self.height,
            self.png.len()
        )
    }
}

/// How see-through an object is, fill and stroke together, in the object's local space. Values
/// are opacity (1 is solid, 0 is invisible).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alpha {
    /// The same everywhere.
    Flat(f32),
    /// `a0` at `p0` to `a1` at `p1`, held beyond both ends.
    Linear {
        p0: kurbo::Point,
        p1: kurbo::Point,
        a0: f32,
        a1: f32,
    },
    /// `a0` at `center` to `a1` on the ellipse with radii `rx` and `ry` (axis-aligned in local
    /// space), held beyond it.
    Radial {
        center: kurbo::Point,
        rx: f64,
        ry: f64,
        a0: f32,
        a1: f32,
    },
}

impl Alpha {
    /// The gradient that stands for this fade: `None` for a flat value (which is just a number)
    /// and for a shape with no extent to spread one over. With `luminance` false the stops are
    /// white with the opacity as their alpha (what gets multiplied into an object's alpha);
    /// with it true they are opaque greys, brighter the more opaque (what a PDF luminosity
    /// mask reads).
    pub fn paint(&self, luminance: bool) -> Option<Paint> {
        let stop = |offset: f32, a: f32| {
            let a = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
            Stop {
                offset,
                color: if luminance {
                    [a, a, a, 255]
                } else {
                    [255, 255, 255, a]
                },
            }
        };
        match *self {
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

    /// True if drawing with it looks the same as without.
    pub fn is_solid(&self) -> bool {
        match *self {
            Alpha::Flat(a) => a >= 1.0,
            Alpha::Linear { a0, a1, .. } | Alpha::Radial { a0, a1, .. } => a0 >= 1.0 && a1 >= 1.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PathObj {
    pub id: u64,
    /// World-space bounding box including any stroke; used for culling.
    pub bounds: Rect,
    /// Geometry in local space. `None` means "just the bounding box" (rectangle).
    pub path: Option<Arc<BezPath>>,
    /// Local space -> world space.
    pub transform: Affine,
    pub fill: Option<Paint>,
    pub stroke: Option<StrokeSpec>,
    /// World-space clip paths (non-zero fill), outermost first. The object is only visible
    /// where all of them cover. Objects of one clipped group share the same list, which is
    /// how the renderer knows it can keep the clips open between them.
    pub clips: Option<Arc<Vec<BezPath>>>,
    /// A picture filling the object's path (a rectangle from the local origin); its pixels are
    /// stretched to the path's bounding box. Fill and stroke are still drawn as well.
    pub image: Option<Arc<RenderImage>>,
    /// Makes the whole object (fill, stroke and picture) see-through, in local space. `None`
    /// is solid.
    pub alpha: Option<Alpha>,
}

fn rect_from(b: kurbo::Rect) -> Rect {
    Rect {
        x0: b.x0 as f32,
        y0: b.y0 as f32,
        x1: b.x1 as f32,
        y1: b.y1 as f32,
    }
}

impl PathObj {
    /// A solid-filled path already in world space; bounds come from the path.
    pub fn from_path(id: u64, path: BezPath, color: [u8; 4]) -> Self {
        Self {
            id,
            bounds: rect_from(path.bounding_box()),
            path: Some(Arc::new(path)),
            transform: Affine::IDENTITY,
            fill: Some(Paint::Solid(color)),
            stroke: None,
            clips: None,
            image: None,
            alpha: None,
        }
    }

    /// A solid-filled axis-aligned rectangle.
    pub fn rect(id: u64, bounds: Rect, color: [u8; 4]) -> Self {
        Self {
            id,
            bounds,
            path: None,
            transform: Affine::IDENTITY,
            fill: Some(Paint::Solid(color)),
            stroke: None,
            clips: None,
            image: None,
            alpha: None,
        }
    }

    /// A fully styled object: local-space path, transform, fill and stroke.
    /// `bounds` is the world-space box including the stroke.
    pub fn styled(
        id: u64,
        bounds: kurbo::Rect,
        path: Arc<BezPath>,
        transform: Affine,
        fill: Option<Paint>,
        stroke: Option<StrokeSpec>,
    ) -> Self {
        Self {
            id,
            bounds: rect_from(bounds),
            path: Some(path),
            transform,
            fill,
            stroke,
            clips: None,
            image: None,
            alpha: None,
        }
    }

    /// Restrict the object to the inside of `clips` (world space, outermost first).
    pub fn with_clips(mut self, clips: Option<Arc<Vec<BezPath>>>) -> Self {
        self.clips = clips;
        self
    }

    pub fn with_image(mut self, image: Option<Arc<RenderImage>>) -> Self {
        self.image = image;
        self
    }

    /// Make the whole object see-through (`None`, or a solid value, leaves it as it is).
    pub fn with_alpha(mut self, alpha: Option<Alpha>) -> Self {
        self.alpha = alpha.filter(|a| !a.is_solid());
        self
    }

    /// One colour standing in for the object's look (used by the bbox reference renderer).
    pub fn primary_color(&self) -> Option<[u8; 4]> {
        self.fill
            .as_ref()
            .and_then(Paint::primary_color)
            .or_else(|| self.stroke.as_ref().and_then(|s| s.paint.primary_color()))
    }
}

/// What to draw. Objects are shared by reference, so cloning a scene or patching a
/// few objects copies pointers, never geometry.
#[derive(Default, Clone)]
pub struct Scene {
    pub objects: Arc<Vec<Arc<PathObj>>>,
    /// Ids of objects to skip (e.g. the selection while it is dragged as an overlay).
    pub hidden: Arc<std::collections::HashSet<u64>>,
}

impl Scene {
    pub fn new(objects: Vec<PathObj>) -> Self {
        Self {
            objects: Arc::new(objects.into_iter().map(Arc::new).collect()),
            hidden: Arc::default(),
        }
    }

    /// The same objects with `ids` hidden: O(1) in the number of objects.
    pub fn with_hidden(&self, ids: std::collections::HashSet<u64>) -> Self {
        Self {
            objects: self.objects.clone(),
            hidden: Arc::new(ids),
        }
    }

    pub fn is_hidden(&self, id: u64) -> bool {
        !self.hidden.is_empty() && self.hidden.contains(&id)
    }
}

/// Tile address: integer tile coordinates at a given zoom level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub zoom_level: i32,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct TileRequest {
    pub key: TileKey,
    /// Device pixels per world unit.
    pub scale: f32,
    /// World-space translation applied to the scene while rendering. Lets a
    /// drag layer move without rebuilding or re-culling its geometry.
    pub offset: (f32, f32),
    /// Transparent background (for overlay layers) instead of opaque white.
    pub transparent: bool,
}

impl TileRequest {
    pub fn new(key: TileKey, scale: f32) -> Self {
        Self {
            key,
            scale,
            offset: (0.0, 0.0),
            transparent: false,
        }
    }

    pub fn with_offset(mut self, dx: f32, dy: f32) -> Self {
        self.offset = (dx, dy);
        self
    }

    pub fn as_layer(mut self) -> Self {
        self.transparent = true;
        self
    }

    /// The part of the (untranslated) scene that lands in this tile; use it for culling.
    pub fn query_rect(&self) -> Rect {
        let r = self.world_rect();
        Rect {
            x0: r.x0 - self.offset.0,
            y0: r.y0 - self.offset.1,
            x1: r.x1 - self.offset.0,
            y1: r.y1 - self.offset.1,
        }
    }

    pub fn world_rect(&self) -> Rect {
        let t = TILE_SIZE as f32 / self.scale;
        Rect {
            x0: self.key.x as f32 * t,
            y0: self.key.y as f32 * t,
            x1: (self.key.x + 1) as f32 * t,
            y1: (self.key.y + 1) as f32 * t,
        }
    }
}

pub struct TileBuf {
    pub rgba: Vec<u8>,
}

impl TileBuf {
    pub fn new() -> Self {
        Self {
            rgba: vec![255; TILE_BYTES],
        }
    }
}

impl Default for TileBuf {
    fn default() -> Self {
        Self::new()
    }
}

/// Shared counter; bumping it abandons every in-flight render holding an older token.
#[derive(Clone, Default)]
pub struct Generation(Arc<AtomicU64>);

impl Generation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bump(&self) -> u64 {
        self.0.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn current(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    pub fn token(&self) -> Token {
        Token {
            gen: self.clone(),
            at: self.current(),
        }
    }
}

#[derive(Clone)]
pub struct Token {
    gen: Generation,
    at: u64,
}

impl Token {
    pub fn is_cancelled(&self) -> bool {
        self.gen.current() != self.at
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Cancelled;

pub trait Renderer: Send {
    fn name(&self) -> &'static str;

    /// Render one tile. Implementations should poll `token` regularly and
    /// return `Err(Cancelled)` as soon as it is stale.
    fn render_tile(
        &mut self,
        scene: &Scene,
        req: &TileRequest,
        token: &Token,
        out: &mut TileBuf,
    ) -> Result<(), Cancelled>;
}

/// Fills each object's pixel bounding box. Not a real rasteriser.
pub struct ReferenceRenderer;

impl Renderer for ReferenceRenderer {
    fn name(&self) -> &'static str {
        "reference-bbox"
    }

    fn render_tile(
        &mut self,
        scene: &Scene,
        req: &TileRequest,
        token: &Token,
        out: &mut TileBuf,
    ) -> Result<(), Cancelled> {
        out.rgba.fill(if req.transparent { 0 } else { 255 });
        let tile = req.query_rect();
        let ts = TILE_SIZE as i32;
        for (i, obj) in scene.objects.iter().enumerate() {
            if i % 256 == 0 && token.is_cancelled() {
                return Err(Cancelled);
            }
            if scene.is_hidden(obj.id) {
                continue;
            }
            let Some(color) = obj.primary_color() else {
                continue;
            };
            if !obj.bounds.intersects(&tile) {
                continue;
            }
            let px = |v: f32, origin: f32| ((v - origin) * req.scale) as i32;
            let x0 = px(obj.bounds.x0, tile.x0).clamp(0, ts);
            let x1 = px(obj.bounds.x1, tile.x0).clamp(0, ts);
            let y0 = px(obj.bounds.y0, tile.y0).clamp(0, ts);
            let y1 = px(obj.bounds.y1, tile.y0).clamp(0, ts);
            for y in y0..y1 {
                let row = (y * ts) as usize * 4;
                for x in x0..x1 {
                    let o = row + x as usize * 4;
                    out.rgba[o..o + 4].copy_from_slice(&color);
                }
            }
        }
        Ok(())
    }
}

/// Byte-capped tile cache with oldest-first eviction.
pub struct TileCache {
    cap_bytes: usize,
    map: HashMap<TileKey, Arc<TileBuf>>,
    order: VecDeque<TileKey>,
}

impl TileCache {
    pub fn new(cap_bytes: usize) -> Self {
        Self {
            cap_bytes,
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn get(&self, key: &TileKey) -> Option<Arc<TileBuf>> {
        self.map.get(key).cloned()
    }

    pub fn insert(&mut self, key: TileKey, tile: Arc<TileBuf>) {
        if self.map.insert(key, tile).is_none() {
            self.order.push_back(key);
        }
        while self.map.len() * TILE_BYTES > self.cap_bytes {
            match self.order.pop_front() {
                Some(old) => {
                    self.map.remove(&old);
                }
                None => break,
            }
        }
    }

    /// Keep only the tiles for which `keep` returns true.
    pub fn retain(&mut self, mut keep: impl FnMut(&TileKey) -> bool) {
        self.map.retain(|k, _| keep(k));
        let map = &self.map;
        self.order.retain(|k| map.contains_key(k));
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req() -> TileRequest {
        TileRequest::new(
            TileKey {
                zoom_level: 0,
                x: 0,
                y: 0,
            },
            1.0,
        )
    }

    #[test]
    fn generation_bump_cancels_token() {
        let g = Generation::new();
        let t = g.token();
        assert!(!t.is_cancelled());
        g.bump();
        assert!(t.is_cancelled());
    }

    #[test]
    fn cancelled_render_returns_err() {
        let g = Generation::new();
        let t = g.token();
        g.bump();
        let scene = Scene::new(vec![PathObj::rect(
            1,
            Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 10.0,
                y1: 10.0,
            },
            [0, 0, 0, 255],
        )]);
        let r = ReferenceRenderer.render_tile(&scene, &req(), &t, &mut TileBuf::new());
        assert_eq!(r, Err(Cancelled));
    }

    #[test]
    fn fills_bounds() {
        let g = Generation::new();
        let scene = Scene::new(vec![PathObj::rect(
            1,
            Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 2.0,
                y1: 2.0,
            },
            [1, 2, 3, 255],
        )]);
        let mut buf = TileBuf::new();
        ReferenceRenderer
            .render_tile(&scene, &req(), &g.token(), &mut buf)
            .unwrap();
        assert_eq!(&buf.rgba[0..4], &[1, 2, 3, 255]);
        assert_eq!(&buf.rgba[8..12], &[255, 255, 255, 255]);
    }

    #[test]
    fn cache_retain_drops_tiles_and_keeps_eviction_order_consistent() {
        let mut c = TileCache::new(TILE_BYTES * 3);
        for x in 0..3 {
            c.insert(
                TileKey {
                    zoom_level: 0,
                    x,
                    y: 0,
                },
                Arc::new(TileBuf::new()),
            );
        }
        c.retain(|k| k.x != 1);
        assert_eq!(c.len(), 2);
        assert!(c
            .get(&TileKey {
                zoom_level: 0,
                x: 1,
                y: 0
            })
            .is_none());
        // Filling past capacity must evict the oldest survivor, not choke on the removed key.
        c.insert(
            TileKey {
                zoom_level: 0,
                x: 3,
                y: 0,
            },
            Arc::new(TileBuf::new()),
        );
        c.insert(
            TileKey {
                zoom_level: 0,
                x: 4,
                y: 0,
            },
            Arc::new(TileBuf::new()),
        );
        assert_eq!(c.len(), 3);
        assert!(c
            .get(&TileKey {
                zoom_level: 0,
                x: 0,
                y: 0
            })
            .is_none());
    }

    #[test]
    fn cache_evicts_oldest() {
        let mut c = TileCache::new(TILE_BYTES * 2);
        for x in 0..3 {
            c.insert(
                TileKey {
                    zoom_level: 0,
                    x,
                    y: 0,
                },
                Arc::new(TileBuf::new()),
            );
        }
        assert_eq!(c.len(), 2);
        assert!(c
            .get(&TileKey {
                zoom_level: 0,
                x: 0,
                y: 0
            })
            .is_none());
    }

    #[test]
    fn vello_cpu_draws_circle_not_bbox() {
        use crate::kurbo::Circle;
        let g = Generation::new();
        let obj = PathObj::from_path(
            1,
            Circle::new((50.0, 50.0), 40.0).to_path(0.1),
            [255, 0, 0, 255],
        );
        let scene = Scene::new(vec![obj]);
        let mut buf = TileBuf::new();
        VelloCpuRenderer::new()
            .render_tile(&scene, &req(), &g.token(), &mut buf)
            .unwrap();
        let px = |x: usize, y: usize| &buf.rgba[(y * TILE_SIZE as usize + x) * 4..][..4];
        assert_eq!(px(50, 50), &[255, 0, 0, 255]); // centre filled
        assert_eq!(px(11, 11), &[255, 255, 255, 255]); // bbox corner stays white
        assert_eq!(px(200, 200), &[255, 255, 255, 255]); // background
    }

    #[test]
    fn vello_cpu_honours_cancellation() {
        let g = Generation::new();
        let t = g.token();
        g.bump();
        let scene = Scene::new(vec![PathObj::rect(
            1,
            Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 10.0,
                y1: 10.0,
            },
            [0, 0, 0, 255],
        )]);
        let r = VelloCpuRenderer::new().render_tile(&scene, &req(), &t, &mut TileBuf::new());
        assert_eq!(r, Err(Cancelled));
    }

    #[test]
    fn pool_renders_all_tiles() {
        let g = Generation::new();
        let scene = Arc::new(Scene::new(vec![PathObj::rect(
            1,
            Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 2.0,
                y1: 2.0,
            },
            [1, 2, 3, 255],
        )]));
        let pool = TilePool::new(3, || Box::new(ReferenceRenderer));
        for x in 0..8 {
            let r = TileRequest::new(
                TileKey {
                    zoom_level: 0,
                    x,
                    y: 0,
                },
                1.0,
            );
            pool.submit(scene.clone(), r, g.token());
        }
        for _ in 0..8 {
            let r = pool.recv().unwrap();
            let buf = r.tile.unwrap();
            let expect: &[u8] = if r.req.key.x == 0 {
                &[1, 2, 3, 255]
            } else {
                &[255; 4]
            };
            assert_eq!(&buf.rgba[0..4], expect);
        }
    }

    #[test]
    fn pool_drops_stale_jobs() {
        let g = Generation::new();
        let scene = Arc::new(Scene::default());
        let pool = TilePool::new(2, || Box::new(ReferenceRenderer));
        let stale = g.token();
        g.bump();
        pool.submit(scene, req(), stale);
        assert!(pool.recv().unwrap().tile.is_err());
    }

    /// Both backends must agree on offset + transparent-layer semantics.
    #[test]
    fn offset_layer_matches_across_backends() {
        let g = Generation::new();
        let scene = Scene::new(vec![PathObj::rect(
            1,
            Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 10.0,
                y1: 10.0,
            },
            [9, 8, 7, 255],
        )]);
        let r = req().with_offset(20.0, 30.0).as_layer();
        let mut backends: Vec<Box<dyn Renderer>> = vec![
            Box::new(ReferenceRenderer),
            Box::new(VelloCpuRenderer::new()),
        ];
        for b in backends.iter_mut() {
            let mut buf = TileBuf::new();
            b.render_tile(&scene, &r, &g.token(), &mut buf).unwrap();
            let px =
                |x: usize, y: usize| buf.rgba[(y * TILE_SIZE as usize + x) * 4..][..4].to_vec();
            assert_eq!(
                px(25, 35),
                [9, 8, 7, 255],
                "{}: inside moved rect",
                b.name()
            );
            assert_eq!(
                px(5, 5),
                [0, 0, 0, 0],
                "{}: old position is transparent",
                b.name()
            );
            assert_eq!(
                px(100, 100),
                [0, 0, 0, 0],
                "{}: background transparent",
                b.name()
            );
        }
    }

    fn render(obj: PathObj, r: TileRequest) -> TileBuf {
        let g = Generation::new();
        let scene = Scene::new(vec![obj]);
        let mut buf = TileBuf::new();
        VelloCpuRenderer::new()
            .render_tile(&scene, &r, &g.token(), &mut buf)
            .unwrap();
        buf
    }

    fn px(buf: &TileBuf, x: usize, y: usize) -> [u8; 4] {
        let i = (y * TILE_SIZE as usize + x) * 4;
        buf.rgba[i..i + 4].try_into().unwrap()
    }

    fn near(a: [u8; 4], b: [u8; 4], tol: i32) -> bool {
        a.iter()
            .zip(b)
            .all(|(x, y)| (*x as i32 - y as i32).abs() <= tol)
    }

    fn square(size: f64) -> Arc<BezPath> {
        use crate::kurbo::Rect as KRect;
        Arc::new(KRect::new(0.0, 0.0, size, size).to_path(0.1))
    }

    fn styled(fill: Option<Paint>, stroke: Option<StrokeSpec>, t: Affine, size: f64) -> PathObj {
        let b = square(size).bounding_box().inflate(20.0, 20.0);
        let world = t.transform_rect_bbox(b);
        PathObj::styled(1, world, square(size), t, fill, stroke)
    }

    #[test]
    fn linear_gradient_runs_left_to_right_and_follows_the_transform() {
        let grad = Paint::Linear {
            transform: Affine::IDENTITY,
            p0: crate::kurbo::Point::new(0.0, 0.0),
            p1: crate::kurbo::Point::new(100.0, 0.0),
            stops: vec![
                Stop {
                    offset: 0.0,
                    color: [255, 0, 0, 255],
                },
                Stop {
                    offset: 1.0,
                    color: [0, 0, 255, 255],
                },
            ],
        };
        // Square placed at (50, 20): local gradient x=0 maps to pixel x=50.
        let t = Affine::translate((50.0, 20.0));
        let buf = render(styled(Some(grad), None, t, 100.0), req());
        assert!(
            near(px(&buf, 52, 60), [250, 0, 5, 255], 12),
            "left {:?}",
            px(&buf, 52, 60)
        );
        assert!(
            near(px(&buf, 100, 60), [127, 0, 128, 255], 14),
            "middle {:?}",
            px(&buf, 100, 60)
        );
        assert!(
            near(px(&buf, 148, 60), [5, 0, 250, 255], 12),
            "right {:?}",
            px(&buf, 148, 60)
        );
        assert_eq!(
            px(&buf, 20, 60),
            [255, 255, 255, 255],
            "outside is background"
        );
    }

    #[test]
    fn radial_gradient_starts_at_the_centre_colour() {
        let grad = Paint::Radial {
            transform: Affine::IDENTITY,
            center: crate::kurbo::Point::new(50.0, 50.0),
            radius: 50.0,
            stops: vec![
                Stop {
                    offset: 0.0,
                    color: [0, 200, 0, 255],
                },
                Stop {
                    offset: 1.0,
                    color: [0, 0, 0, 255],
                },
            ],
        };
        let buf = render(styled(Some(grad), None, Affine::IDENTITY, 100.0), req());
        assert!(near(px(&buf, 50, 50), [0, 200, 0, 255], 10));
        let edge = px(&buf, 95, 50);
        assert!(edge[1] < 40, "darkens towards the edge: {edge:?}");
    }

    #[test]
    fn stroke_draws_the_outline_and_scales_with_the_object() {
        let stroke = StrokeSpec::solid([0, 0, 0, 255], 10.0);
        // 1:1: a 10px line centred on x=50 covers 45..55.
        let t = Affine::translate((50.0, 50.0));
        let buf = render(styled(None, Some(stroke.clone()), t, 100.0), req());
        assert_eq!(px(&buf, 50, 100), [0, 0, 0, 255], "on the left edge");
        assert_eq!(px(&buf, 100, 100), [255, 255, 255, 255], "hollow inside");
        assert_eq!(
            px(&buf, 44, 100),
            [255, 255, 255, 255],
            "just outside the stroke"
        );
        // Scaled 2x about the origin: width doubles to 20px, covering 90..110 horizontally.
        let t = Affine::scale(2.0);
        let buf = render(styled(None, Some(stroke), t, 50.0), req());
        assert_eq!(px(&buf, 91, 50), [0, 0, 0, 255]);
        assert_eq!(px(&buf, 109, 50), [0, 0, 0, 255]);
        assert_eq!(px(&buf, 112, 50), [255, 255, 255, 255]);
    }

    #[test]
    fn dashes_leave_gaps() {
        let mut stroke = StrokeSpec::solid([0, 0, 0, 255], 6.0);
        stroke.dash = Some((vec![10.0, 10.0], 0.0));
        let buf = render(
            styled(None, Some(stroke), Affine::translate((20.0, 20.0)), 200.0),
            req(),
        );
        // Along the top edge (y=20): dash 20..30 painted, gap 30..40 empty.
        assert_eq!(px(&buf, 25, 20), [0, 0, 0, 255]);
        assert_eq!(px(&buf, 35, 20), [255, 255, 255, 255]);
        assert_eq!(px(&buf, 45, 20), [0, 0, 0, 255]);
    }

    #[test]
    fn fill_and_stroke_together_and_empty_gradient_is_skipped() {
        let fill = Paint::Solid([200, 0, 0, 255]);
        let stroke = StrokeSpec::solid([0, 0, 200, 255], 8.0);
        let buf = render(
            styled(
                Some(fill),
                Some(stroke),
                Affine::translate((50.0, 50.0)),
                100.0,
            ),
            req(),
        );
        assert_eq!(px(&buf, 100, 100), [200, 0, 0, 255]);
        assert_eq!(px(&buf, 50, 100), [0, 0, 200, 255]);

        let empty = Paint::Linear {
            transform: Affine::IDENTITY,
            p0: crate::kurbo::Point::new(0.0, 0.0),
            p1: crate::kurbo::Point::new(1.0, 0.0),
            stops: vec![],
        };
        let buf = render(styled(Some(empty), None, Affine::IDENTITY, 100.0), req());
        assert_eq!(px(&buf, 50, 50), [255, 255, 255, 255]);
    }

    fn circle(cx: f64, cy: f64, r: f64) -> BezPath {
        crate::kurbo::Circle::new((cx, cy), r).to_path(0.1)
    }

    fn render_scene(objs: Vec<PathObj>) -> TileBuf {
        let g = Generation::new();
        let scene = Scene::new(objs);
        let mut buf = TileBuf::new();
        VelloCpuRenderer::new()
            .render_tile(&scene, &req(), &g.token(), &mut buf)
            .unwrap();
        buf
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];

    #[test]
    fn a_clip_limits_where_an_object_shows() {
        // A 100x100 red square clipped to a circle of radius 30 at its centre.
        let clip = Arc::new(vec![circle(50.0, 50.0, 30.0)]);
        let obj =
            styled(Some(Paint::Solid(RED)), None, Affine::IDENTITY, 100.0).with_clips(Some(clip));
        let buf = render_scene(vec![obj]);
        assert!(near(px(&buf, 50, 50), RED, 2), "centre is inside the clip");
        assert_eq!(
            px(&buf, 5, 5),
            WHITE,
            "the square's corner is outside the clip"
        );
        assert_eq!(px(&buf, 50, 90), WHITE, "below the circle");
        assert!(
            near(px(&buf, 50, 25), RED, 2),
            "just inside the circle's top"
        );
    }

    #[test]
    fn nested_clips_intersect() {
        let clips = Arc::new(vec![circle(40.0, 50.0, 30.0), circle(60.0, 50.0, 30.0)]);
        let obj =
            styled(Some(Paint::Solid(RED)), None, Affine::IDENTITY, 100.0).with_clips(Some(clips));
        let buf = render_scene(vec![obj]);
        assert!(
            near(px(&buf, 50, 50), RED, 2),
            "the lens where both circles overlap"
        );
        assert_eq!(px(&buf, 15, 50), WHITE, "only inside the left circle");
        assert_eq!(px(&buf, 85, 50), WHITE, "only inside the right circle");
    }

    #[test]
    fn clips_are_in_world_space_whatever_the_objects_transform() {
        let clip = Arc::new(vec![circle(100.0, 100.0, 20.0)]);
        // The square is scaled and moved; the clip must not follow it.
        let t = Affine::translate((60.0, 60.0)) * Affine::scale(2.0);
        let obj = styled(Some(Paint::Solid(RED)), None, t, 50.0).with_clips(Some(clip));
        let buf = render_scene(vec![obj]);
        assert!(near(px(&buf, 100, 100), RED, 2));
        assert_eq!(
            px(&buf, 70, 70),
            WHITE,
            "square covers it but the clip does not"
        );
        assert_eq!(px(&buf, 150, 150), WHITE);
    }

    #[test]
    fn clips_shared_by_neighbours_and_changed_between_objects() {
        let shared = Arc::new(vec![circle(30.0, 30.0, 20.0)]);
        let other = Arc::new(vec![circle(120.0, 30.0, 20.0)]);
        let sq = |id: u64, x: f64, clips: Option<Arc<Vec<BezPath>>>| {
            let mut o = styled(
                Some(Paint::Solid(RED)),
                None,
                Affine::translate((x, 0.0)),
                60.0,
            );
            o.id = id;
            o.with_clips(clips)
        };
        let buf = render_scene(vec![
            sq(1, 0.0, Some(shared.clone())), // clipped to the first circle
            sq(2, 10.0, Some(shared)),        // same clip, kept open between the two
            sq(3, 90.0, Some(other)),         // a different clip: the first must be closed
            sq(4, 150.0, None),               // no clip at all: drawn in full
        ]);
        assert!(near(px(&buf, 30, 30), RED, 2));
        assert_eq!(px(&buf, 55, 5), WHITE, "outside the first circle");
        assert!(near(px(&buf, 120, 30), RED, 2));
        assert_eq!(px(&buf, 100, 5), WHITE, "outside the second circle");
        assert!(
            near(px(&buf, 155, 5), RED, 2),
            "an unclipped object after clipped ones"
        );
        assert!(near(px(&buf, 205, 55), RED, 2));
    }

    #[test]
    fn a_clip_does_not_leak_to_objects_drawn_after_it() {
        let clip = Arc::new(vec![circle(30.0, 30.0, 10.0)]);
        let a =
            styled(Some(Paint::Solid(RED)), None, Affine::IDENTITY, 60.0).with_clips(Some(clip));
        let mut b = styled(
            Some(Paint::Solid([0, 0, 255, 255])),
            None,
            Affine::translate((100.0, 0.0)),
            60.0,
        );
        b.id = 2;
        let buf = render_scene(vec![a, b]);
        assert!(near(px(&buf, 130, 5), [0, 0, 255, 255], 2));
    }

    /// A 2x2 PNG: red and green on top, blue and (half-transparent) white below.
    fn tiny_png() -> Arc<Vec<u8>> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 2, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[
            255, 0, 0, 255, 0, 255, 0, 255, //
            0, 0, 255, 255, 255, 255, 255, 128,
        ])
        .unwrap();
        drop(w);
        Arc::new(out)
    }

    fn picture(t: Affine) -> PathObj {
        let img = Arc::new(RenderImage::new(2, 2, tiny_png()));
        PathObj::styled(
            1,
            t.transform_rect_bbox(crate::kurbo::Rect::new(0.0, 0.0, 100.0, 100.0)),
            square(100.0),
            t,
            None,
            None,
        )
        .with_image(Some(img))
    }

    #[test]
    fn an_image_is_stretched_over_its_rectangle() {
        // 2x2 pixels over 100x100 units: each pixel covers a 50x50 quadrant.
        let buf = render_scene(vec![picture(Affine::translate((20.0, 10.0)))]);
        assert!(
            near(px(&buf, 30, 20), [255, 0, 0, 255], 40),
            "top left {:?}",
            px(&buf, 30, 20)
        );
        assert!(
            near(px(&buf, 110, 20), [0, 255, 0, 255], 40),
            "top right {:?}",
            px(&buf, 110, 20)
        );
        assert!(
            near(px(&buf, 30, 100), [0, 0, 255, 255], 40),
            "bottom left {:?}",
            px(&buf, 30, 100)
        );
        // The half-transparent white pixel blends with the white page: still near white.
        assert!(near(px(&buf, 110, 100), WHITE, 3));
        assert_eq!(px(&buf, 10, 5), WHITE, "outside the picture is untouched");
        assert_eq!(px(&buf, 130, 20), WHITE, "right of the picture");
    }

    #[test]
    fn an_image_follows_its_transform_and_is_clipped_like_anything_else() {
        // Scaled 2x and moved: the quadrants are now 100x100 pixels.
        let t = Affine::translate((10.0, 10.0)) * Affine::scale(2.0);
        let clip = Arc::new(vec![circle(110.0, 110.0, 90.0)]);
        let buf = render_scene(vec![picture(t).with_clips(Some(clip))]);
        // Pixel centres of the picture sit at (60, 60), (160, 60), ...
        assert!(
            near(px(&buf, 60, 60), [255, 0, 0, 255], 12),
            "{:?}",
            px(&buf, 60, 60)
        );
        assert!(
            near(px(&buf, 160, 60), [0, 255, 0, 255], 12),
            "{:?}",
            px(&buf, 160, 60)
        );
        assert_eq!(
            px(&buf, 14, 14),
            WHITE,
            "the picture's corner is outside the circular clip"
        );
    }

    #[test]
    fn a_broken_image_draws_nothing_instead_of_failing() {
        let img = Arc::new(RenderImage::new(2, 2, Arc::new(b"not a png".to_vec())));
        let t = Affine::IDENTITY;
        let obj = PathObj::styled(
            1,
            crate::kurbo::Rect::new(0.0, 0.0, 100.0, 100.0),
            square(100.0),
            t,
            None,
            None,
        )
        .with_image(Some(img));
        let buf = render_scene(vec![obj]);
        assert_eq!(px(&buf, 50, 50), WHITE);
    }

    // ---- transparency ----

    fn solid_square(size: f64, t: Affine, alpha: Option<Alpha>) -> PathObj {
        styled(Some(Paint::Solid(RED)), None, t, size).with_alpha(alpha)
    }

    /// Red at opacity `a` over white: what a pixel should be.
    fn red_at(a: f32) -> [u8; 4] {
        let g = (255.0 * (1.0 - a)).round() as u8;
        [255, g, g, 255]
    }

    fn point(x: f64, y: f64) -> crate::kurbo::Point {
        crate::kurbo::Point::new(x, y)
    }

    #[test]
    fn flat_transparency_blends_with_what_is_behind_and_leaves_the_outside_alone() {
        let buf = render(
            solid_square(100.0, Affine::IDENTITY, Some(Alpha::Flat(0.5))),
            req(),
        );
        assert!(
            near(px(&buf, 50, 50), red_at(0.5), 2),
            "{:?}",
            px(&buf, 50, 50)
        );
        assert_eq!(px(&buf, 150, 150), WHITE);
        // 0.25 opaque is lighter than 0.75 opaque.
        let a = render(
            solid_square(100.0, Affine::IDENTITY, Some(Alpha::Flat(0.25))),
            req(),
        );
        let b = render(
            solid_square(100.0, Affine::IDENTITY, Some(Alpha::Flat(0.75))),
            req(),
        );
        assert!(px(&a, 50, 50)[1] > px(&b, 50, 50)[1]);
    }

    #[test]
    fn fully_transparent_draws_nothing_and_solid_is_unchanged() {
        let gone = render(
            solid_square(100.0, Affine::IDENTITY, Some(Alpha::Flat(0.0))),
            req(),
        );
        assert_eq!(px(&gone, 50, 50), WHITE);
        // with_alpha drops a value that is solid, so the object is the same as an untouched one.
        let o = solid_square(100.0, Affine::IDENTITY, Some(Alpha::Flat(1.0)));
        assert!(o.alpha.is_none());
        let plain = render(solid_square(100.0, Affine::IDENTITY, None), req());
        let same = render(o, req());
        assert_eq!(plain.rgba, same.rgba);
    }

    #[test]
    fn the_stroke_does_not_show_the_fill_through_it() {
        // A black stroke centred on the fill's edge, both at half opacity. If fill and stroke
        // were blended one by one, the inner half of the stroke would be a mix of black over
        // red; as one see-through object it is plain black at half opacity.
        let stroke = StrokeSpec {
            paint: Paint::Solid([0, 0, 0, 255]),
            width: 20.0,
            join: Join::Miter,
            cap: Cap::Butt,
            miter_limit: 4.0,
            dash: None,
        };
        let obj = styled(
            Some(Paint::Solid(RED)),
            Some(stroke),
            Affine::translate((50.0, 50.0)),
            100.0,
        )
        .with_alpha(Some(Alpha::Flat(0.5)));
        let buf = render(obj, req());
        // x = 55 is inside the shape, 5 units in from its left edge at 50: under the stroke.
        assert!(
            near(px(&buf, 55, 100), [128, 128, 128, 255], 3),
            "{:?}",
            px(&buf, 55, 100)
        );
        // Well inside: just the fill.
        assert!(near(px(&buf, 100, 100), red_at(0.5), 2));
    }

    #[test]
    fn a_linear_gradient_goes_from_one_value_to_the_other_across_the_shape() {
        let a = Alpha::Linear {
            p0: point(0.0, 0.0),
            p1: point(100.0, 0.0),
            a0: 1.0,
            a1: 0.0,
        };
        let buf = render(solid_square(100.0, Affine::IDENTITY, Some(a)), req());
        assert!(
            near(px(&buf, 2, 50), red_at(0.98), 6),
            "{:?}",
            px(&buf, 2, 50)
        );
        assert!(
            near(px(&buf, 50, 50), red_at(0.5), 4),
            "{:?}",
            px(&buf, 50, 50)
        );
        assert!(
            near(px(&buf, 97, 50), red_at(0.03), 6),
            "{:?}",
            px(&buf, 97, 50)
        );
        // Constant down a column.
        assert!(near(px(&buf, 50, 5), px(&buf, 50, 95), 2));
        // Swapped ends mirror it.
        let b = Alpha::Linear {
            p0: point(0.0, 0.0),
            p1: point(100.0, 0.0),
            a0: 0.0,
            a1: 1.0,
        };
        let mirrored = render(solid_square(100.0, Affine::IDENTITY, Some(b)), req());
        assert!(near(px(&mirrored, 2, 50), px(&buf, 97, 50), 8));
        assert!(near(px(&mirrored, 97, 50), px(&buf, 2, 50), 8));
    }

    #[test]
    fn a_gradient_is_laid_out_in_the_objects_own_space_so_it_turns_and_scales_with_it() {
        let a = Alpha::Linear {
            p0: point(0.0, 0.0),
            p1: point(100.0, 0.0),
            a0: 1.0,
            a1: 0.0,
        };
        // Turned a quarter turn about the middle of the box at (100..200, 100..200): the
        // solid end is now at the top and the clear end at the bottom.
        let t = Affine::translate((150.0, 150.0))
            * Affine::rotate(std::f64::consts::FRAC_PI_2)
            * Affine::translate((-50.0, -50.0));
        let buf = render(solid_square(100.0, t, Some(a)), req());
        assert!(
            px(&buf, 150, 105)[1] < px(&buf, 150, 195)[1],
            "top is more solid than bottom"
        );
        assert!(
            near(px(&buf, 150, 150), red_at(0.5), 6),
            "{:?}",
            px(&buf, 150, 150)
        );
        // Scaled 2x about the origin and shifted: the middle is still half way.
        let t = Affine::scale(2.0);
        let buf = render(solid_square(100.0, t, Some(a)), req());
        assert!(
            near(px(&buf, 100, 100), red_at(0.5), 6),
            "{:?}",
            px(&buf, 100, 100)
        );
        assert!(
            near(px(&buf, 10, 100), red_at(0.95), 8),
            "{:?}",
            px(&buf, 10, 100)
        );
    }

    #[test]
    fn a_radial_gradient_follows_the_ellipse_that_fits_the_box() {
        // A box twice as wide as it is tall: the gradient reaches its end value at the left and
        // right edges and also at the top and bottom, so the contours are ellipses.
        let wide = Arc::new(crate::kurbo::Rect::new(0.0, 0.0, 200.0, 100.0).to_path(0.1));
        let a = Alpha::Radial {
            center: point(100.0, 50.0),
            rx: 100.0,
            ry: 50.0,
            a0: 1.0,
            a1: 0.0,
        };
        let obj = PathObj::styled(
            1,
            crate::kurbo::Rect::new(-5.0, -5.0, 205.0, 105.0),
            wide,
            Affine::IDENTITY,
            Some(Paint::Solid(RED)),
            None,
        )
        .with_alpha(Some(a));
        let buf = render(obj, req());
        assert!(
            near(px(&buf, 100, 50), red_at(1.0), 4),
            "centre: {:?}",
            px(&buf, 100, 50)
        );
        // Half way out along x and half way out along y are the same opacity.
        let along_x = px(&buf, 150, 50);
        let along_y = px(&buf, 100, 75);
        assert!(near(along_x, along_y, 6), "{along_x:?} vs {along_y:?}");
        assert!(near(along_x, red_at(0.5), 8), "{along_x:?}");
        // Near the edges it is almost clear.
        assert!(px(&buf, 197, 50)[1] > 235, "{:?}", px(&buf, 197, 50));
        assert!(px(&buf, 100, 97)[1] > 235, "{:?}", px(&buf, 100, 97));
    }

    #[test]
    fn a_degenerate_radial_draws_nothing_instead_of_failing() {
        let a = Alpha::Radial {
            center: point(50.0, 50.0),
            rx: 0.0,
            ry: 10.0,
            a0: 1.0,
            a1: 0.0,
        };
        let buf = render(solid_square(100.0, Affine::IDENTITY, Some(a)), req());
        assert_eq!(px(&buf, 50, 50), WHITE);
    }

    #[test]
    fn transparency_works_on_a_layer_and_at_a_tile_offset() {
        // On a transparent layer the result keeps its alpha instead of blending with white.
        let a = Alpha::Flat(0.5);
        let buf = render(
            solid_square(100.0, Affine::IDENTITY, Some(a)),
            req().as_layer(),
        );
        let p = px(&buf, 50, 50);
        assert!(p[3] > 120 && p[3] < 136, "{p:?}");
        // A gradient is placed by world position, not by tile: render the tile to the right of
        // the origin one and compare a point that lies in both coordinate systems.
        let g = Alpha::Linear {
            p0: point(0.0, 0.0),
            p1: point(400.0, 0.0),
            a0: 1.0,
            a1: 0.0,
        };
        let obj = || solid_square(400.0, Affine::IDENTITY, Some(g));
        let second = TileRequest::new(
            TileKey {
                zoom_level: 0,
                x: 1,
                y: 0,
            },
            1.0,
        );
        let buf = render(obj(), second);
        // World x = 300 is local x 44 of the second tile: three quarters of the way across.
        assert!(
            near(px(&buf, 44, 50), red_at(0.25), 8),
            "{:?}",
            px(&buf, 44, 50)
        );
    }
}
