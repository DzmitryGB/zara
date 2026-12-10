//! The Qt-facing backend: owns the document, the tile pool and the tile
//! bookkeeping; hands finished tiles to the C++ `TileCanvas`.

use core::ffi::c_void;
use core::pin::Pin;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use cxx_qt::{CxxQtThread, CxxQtType, Threading};
use zara_doc::kurbo::Affine;
use zara_doc::{build_scene, Command, Editor, Kind, Node, Paint, Stroke, Style, SubTree};
use zara_render::{
    Cancelled, Generation, Renderer, Scene, TileBuf, TileCache, TileKey, TilePool, TileRequest,
    Token, VelloCpuRenderer, TILE_SIZE,
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    unsafe extern "C++" {
        include!("tilecanvas.h");
        fn zara_register_types();
        unsafe fn zara_canvas_set_tile(
            canvas: *mut QObject,
            zoom: i32,
            x: i32,
            y: i32,
            rgba: *const u8,
            owner: *mut u8,
        );
        unsafe fn zara_canvas_clear(canvas: *mut QObject);
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(bool, busy)]
        #[qproperty(i32, object_count, cxx_name = "objectCount")]
        type Backend = super::BackendRust;

        #[qinvokable]
        #[cxx_name = "attachCanvas"]
        unsafe fn attach_canvas(self: Pin<&mut Backend>, canvas: *mut QObject);

        #[qinvokable]
        #[cxx_name = "loadDemo"]
        fn load_demo(self: Pin<&mut Backend>, objects: i32);

        #[qinvokable]
        #[cxx_name = "updateView"]
        fn update_view(
            self: Pin<&mut Backend>,
            width: f64,
            height: f64,
            pan_x: f64,
            pan_y: f64,
            zoom_index: i32,
            dpr: f64,
        );

        #[qinvokable]
        fn pump(self: Pin<&mut Backend>);

        #[qinvokable]
        #[cxx_name = "screenshotPath"]
        fn screenshot_path(self: &Backend) -> QString;

        #[qinvokable]
        #[cxx_name = "selfTest"]
        fn self_test(self: &Backend) -> bool;

        #[qinvokable]
        fn stats(self: &Backend) -> QString;

        #[qinvokable]
        #[cxx_name = "screenshotZoom"]
        fn screenshot_zoom(self: &Backend) -> i32;
    }

    impl cxx_qt::Threading for Backend {}
}

use cxx_qt_lib::QString;
use qobject::QObject;

/// Longest time the backend held the GUI thread, in nanoseconds (for the self-test).
static MAX_UPDATE_VIEW_NS: AtomicU64 = AtomicU64::new(0);
static MAX_PUMP_NS: AtomicU64 = AtomicU64::new(0);
static MAX_TILES_PER_PUMP: AtomicU64 = AtomicU64::new(0);

const WORLD_W: f64 = 6000.0;
const WORLD_H: f64 = 4000.0;

/// Hand a tile to the canvas without copying: the canvas keeps a reference to the
/// pixels and releases it through [`zara_release_tile`].
///
/// # Safety
/// `canvas` must be a live `TileCanvas` (or null-checked by the caller).
unsafe fn give_tile(canvas: *mut QObject, key: TileKey, tile: &Arc<TileBuf>) {
    let owner = Arc::into_raw(tile.clone());
    unsafe {
        qobject::zara_canvas_set_tile(
            canvas,
            key.zoom_level,
            key.x,
            key.y,
            (*owner).rgba.as_ptr(),
            owner as *mut u8,
        )
    };
}

/// Called by the canvas when it is done with a tile's pixels.
///
/// # Safety
/// `owner` must come from the `Arc::into_raw` in [`give_tile`], released exactly once.
#[no_mangle]
pub unsafe extern "C" fn zara_release_tile(owner: *mut c_void) {
    drop(unsafe { Arc::from_raw(owner as *const TileBuf) });
}

/// Test-only renderer that sleeps before each tile (`ZARA_DELAY_MS`).
struct SlowRenderer(VelloCpuRenderer, std::time::Duration);

impl Renderer for SlowRenderer {
    fn name(&self) -> &'static str {
        "vello_cpu (slowed)"
    }

    fn render_tile(
        &mut self,
        scene: &Scene,
        req: &TileRequest,
        token: &Token,
        out: &mut TileBuf,
    ) -> Result<(), Cancelled> {
        std::thread::sleep(self.1);
        self.0.render_tile(scene, req, token, out)
    }
}

/// World units -> device pixels, 4 zoom levels per octave.
fn level_scale(zi: i32) -> f32 {
    2f32.powf(zi as f32 / 4.0)
}

pub struct BackendRust {
    busy: bool,
    object_count: i32,
    canvas: *mut QObject,
    scene: Option<Arc<Scene>>,
    pool: Option<TilePool>,
    gen: Generation,
    cache: TileCache,
    /// Tiles the canvas currently holds (for the current view).
    delivered: HashSet<TileKey>,
    inflight: HashSet<TileKey>,
    zoom_key: i32,
    view: View,
}

#[derive(Default, Clone, Copy)]
struct View {
    width: f64,
    height: f64,
    pan_x: f64,
    pan_y: f64,
    zoom_index: i32,
    dpr: f64,
}

impl Default for BackendRust {
    fn default() -> Self {
        Self {
            busy: false,
            object_count: 0,
            canvas: std::ptr::null_mut(),
            scene: None,
            pool: None,
            gen: Generation::new(),
            cache: TileCache::new(256 * 1024 * 1024),
            delivered: HashSet::new(),
            inflight: HashSet::new(),
            zoom_key: 0,
            view: View::default(),
        }
    }
}

// The raw canvas pointer is only ever touched on the Qt GUI thread.
unsafe impl Send for BackendRust {}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self) -> f64 {
        (self.next() >> 40) as f64 / (1u64 << 24) as f64
    }
}

/// A random demo document: coloured rectangles and ellipses, some with gradients and outlines.
fn demo_document(n: usize) -> Editor {
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let mut rng = Rng(0x2A5A_0001_BEEF_CAFE);
    let mut cmds = Vec::with_capacity(n);
    for i in 0..n {
        let id = ed.doc.alloc_id();
        let kind = if i % 2 == 0 {
            Kind::Rect {
                w: 8.0 + rng.f() * 70.0,
                h: 8.0 + rng.f() * 70.0,
                radius: rng.f() * 8.0,
            }
        } else {
            Kind::Ellipse {
                rx: 5.0 + rng.f() * 40.0,
                ry: 5.0 + rng.f() * 40.0,
            }
        };
        let c = [
            (rng.next() % 200) as u8 + 30,
            (rng.next() % 200) as u8 + 30,
            (rng.next() % 200) as u8 + 30,
            255,
        ];
        let fill = if i % 3 == 0 {
            Paint::Linear {
                p0: zara_doc::kurbo::Point::new(-20.0, -20.0),
                p1: zara_doc::kurbo::Point::new(60.0, 60.0),
                stops: vec![
                    zara_doc::GradientStop {
                        offset: 0.0,
                        color: c,
                    },
                    zara_doc::GradientStop {
                        offset: 1.0,
                        color: [c[2], c[0], c[1], 255],
                    },
                ],
            }
        } else {
            Paint::Solid(c)
        };
        let stroke = (i % 4 == 0).then(|| Stroke::solid([30, 30, 30, 255], 1.5));
        let node = Node::new(id, kind)
            .with_transform(
                Affine::translate((rng.f() * WORLD_W, rng.f() * WORLD_H))
                    * Affine::rotate(rng.f() * std::f64::consts::TAU),
            )
            .with_style(Style {
                fill: Some(fill),
                stroke,
            });
        cmds.push(Command::Add {
            parent: Some(layer),
            index: i,
            subtree: SubTree::single(node),
        });
    }
    ed.exec(Command::Batch(cmds)).expect("build demo document");
    ed
}

impl qobject::Backend {
    /// # Safety
    /// `canvas` must be a live `TileCanvas` (or null) that outlives this backend's use of it.
    pub unsafe fn attach_canvas(mut self: Pin<&mut Self>, canvas: *mut QObject) {
        self.as_mut().rust_mut().canvas = canvas;
        if self.pool.is_some() {
            return;
        }
        // Wake the GUI thread when a worker finishes a tile (coalesced).
        let qt: CxxQtThread<qobject::Backend> = self.qt_thread();
        let pending = Arc::new(AtomicBool::new(false));
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if !pending.swap(true, Ordering::AcqRel) {
                let pending = pending.clone();
                let _ = qt.queue(move |backend| {
                    pending.store(false, Ordering::Release);
                    backend.pump();
                });
            }
        });
        // Leave headroom for the GUI thread: workers that saturate every core starve it.
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        let threads = std::env::var("ZARA_THREADS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| cores.saturating_sub(1).max(1));
        // Debug knob: slow every tile down to make the zoom preview easy to see.
        let delay = std::env::var("ZARA_DELAY_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .map(std::time::Duration::from_millis);
        let make = move || -> Box<dyn Renderer> {
            match delay {
                Some(d) => Box::new(SlowRenderer(VelloCpuRenderer::new(), d)),
                None => Box::new(VelloCpuRenderer::new()),
            }
        };
        let pool = TilePool::with_notifier(threads, make, notify);
        self.as_mut().rust_mut().pool = Some(pool);
    }

    pub fn load_demo(mut self: Pin<&mut Self>, objects: i32) {
        let ed = demo_document(objects.max(0) as usize);
        let scene = Arc::new(build_scene(&ed.doc));
        let count = scene.objects.len() as i32;
        {
            let this = self.as_mut().rust_mut().get_mut();
            this.gen.bump(); // abandon anything rendering for the old scene
            this.scene = Some(scene);
            this.cache = TileCache::new(256 * 1024 * 1024);
            this.delivered.clear();
            this.inflight.clear();
            if !this.canvas.is_null() {
                unsafe { qobject::zara_canvas_clear(this.canvas) };
            }
        }
        self.as_mut().set_object_count(count);
        let view = self.view;
        self.update_view(
            view.width,
            view.height,
            view.pan_x,
            view.pan_y,
            view.zoom_index,
            view.dpr,
        );
    }

    pub fn update_view(
        mut self: Pin<&mut Self>,
        width: f64,
        height: f64,
        pan_x: f64,
        pan_y: f64,
        zoom_index: i32,
        dpr: f64,
    ) {
        let t0 = Instant::now();
        let (zoom_key, busy) = {
            let this = self.as_mut().rust_mut().get_mut();
            this.view = View {
                width,
                height,
                pan_x,
                pan_y,
                zoom_index,
                dpr,
            };
            let (Some(scene), Some(pool)) = (this.scene.clone(), this.pool.as_ref()) else {
                return;
            };
            if width < 1.0 || height < 1.0 || this.canvas.is_null() {
                return;
            }
            let zoom_key = zoom_index * 1000 + (dpr * 100.0).round() as i32;
            if zoom_key != this.zoom_key {
                // New zoom or DPR: everything in flight is stale, and the canvas dropped its tiles.
                this.gen.bump();
                this.zoom_key = zoom_key;
                this.delivered.clear();
                this.inflight.clear();
            }
            let scale = level_scale(zoom_index) * dpr as f32;
            let ts = TILE_SIZE as f64;
            let tx0 = (pan_x / ts).floor() as i32;
            let tx1 = ((pan_x + width) / ts).floor() as i32;
            let ty0 = (pan_y / ts).floor() as i32;
            let ty1 = ((pan_y + height) / ts).floor() as i32;
            // Forget bookkeeping for tiles the canvas pruned (outside the view +-2 tiles).
            this.delivered
                .retain(|k| k.x >= tx0 - 2 && k.x <= tx1 + 2 && k.y >= ty0 - 2 && k.y <= ty1 + 2);
            for ty in ty0..=ty1 {
                for tx in tx0..=tx1 {
                    let key = TileKey {
                        zoom_level: zoom_key,
                        x: tx,
                        y: ty,
                    };
                    if this.delivered.contains(&key) || this.inflight.contains(&key) {
                        continue;
                    }
                    if let Some(tile) = this.cache.get(&key) {
                        unsafe { give_tile(this.canvas, key, &tile) };
                        this.delivered.insert(key);
                    } else {
                        pool.submit(
                            scene.clone(),
                            TileRequest::new(key, scale),
                            this.gen.token(),
                        );
                        this.inflight.insert(key);
                    }
                }
            }
            (zoom_key, !this.inflight.is_empty())
        };
        let _ = zoom_key;
        self.as_mut().set_busy(busy);
        MAX_UPDATE_VIEW_NS.fetch_max(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }

    pub fn pump(mut self: Pin<&mut Self>) {
        let t0 = Instant::now();
        let busy = {
            let this = self.as_mut().rust_mut().get_mut();
            let Some(pool) = this.pool.as_ref() else {
                return;
            };
            let mut n = 0u64;
            while let Some(r) = pool.try_recv() {
                n += 1;
                let key = r.req.key;
                this.inflight.remove(&key);
                let Ok(buf) = r.tile else { continue };
                let buf = Arc::new(buf);
                this.cache.insert(key, buf.clone());
                if key.zoom_level == this.zoom_key && !this.canvas.is_null() {
                    unsafe { give_tile(this.canvas, key, &buf) };
                    this.delivered.insert(key);
                }
            }
            MAX_TILES_PER_PUMP.fetch_max(n, Ordering::Relaxed);
            !this.inflight.is_empty()
        };
        self.as_mut().set_busy(busy);
        MAX_PUMP_NS.fetch_max(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }

    pub fn screenshot_path(&self) -> QString {
        QString::from(
            std::env::var("ZARA_SCREENSHOT")
                .unwrap_or_default()
                .as_str(),
        )
    }

    pub fn screenshot_zoom(&self) -> i32 {
        std::env::var("ZARA_SHOT_ZOOM")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    pub fn self_test(&self) -> bool {
        std::env::var_os("ZARA_SELFTEST").is_some()
    }

    pub fn stats(&self) -> QString {
        let ms = |a: &AtomicU64| a.load(Ordering::Relaxed) as f64 / 1e6;
        QString::from(
            format!(
                "backend GUI-thread max: updateView {:.2} ms, pump {:.2} ms ({} tiles/pump)",
                ms(&MAX_UPDATE_VIEW_NS),
                ms(&MAX_PUMP_NS),
                MAX_TILES_PER_PUMP.load(Ordering::Relaxed)
            )
            .as_str(),
        )
    }
}
