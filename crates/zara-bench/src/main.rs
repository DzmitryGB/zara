//! Benchmark harness: random scene, scripted pan, frame-time report.
//!
//! Usage: zara-bench [--paths N] [--frames N] [--budget-ms F] [--threads N]
//!                   [--backend vello_cpu|reference] [--shape ellipse|rect]
//!                   [--mode cold|pan|zoom|drag] [--drag-count N]
//!
//! `cold` renders the whole viewport from an empty cache every frame (worst
//! case, like a zoom change). `pan` keeps the cache and only renders newly
//! exposed tiles. Frame time = submit + wait for every tile; submit time is
//! what the UI thread would actually block for.
//!
//! `zoom` sweeps the scale 0.5x..2x..0.5x around the world centre, so every
//! frame is a full viewport of new tiles (zoom previews from scaled cached
//! tiles are not modelled; this is the full-quality cost). `drag` moves a
//! selection of N objects as a transparent overlay layer over a cached
//! background: only the layer tiles are re-rendered each frame, and the
//! background scene is never touched. Compositing layer over background is
//! not measured here.
//! Exits non-zero if p95 frame time exceeds the budget.

use std::sync::Arc;
use std::time::Instant;

use zara_render::kurbo::{Ellipse, Shape};
use zara_render::{
    Generation, PathObj, Rect, ReferenceRenderer, Renderer, Scene, TileCache, TileKey, TilePool,
    TileRequest, VelloCpuRenderer, TILE_SIZE,
};

const VIEW_W: f32 = 1920.0;
const VIEW_H: f32 = 1080.0;
const WORLD_W: f32 = 6000.0;
const WORLD_H: f32 = 4000.0;

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn random_scene(n: usize, ellipses: bool) -> Scene {
    region_scene(
        n,
        ellipses,
        0x9E37_79B9_7F4A_7C15,
        WORLD_W,
        WORLD_H,
        0.0,
        0.0,
    )
}

/// `n` random shapes inside the `w`x`h` region at (`ox`, `oy`).
fn region_scene(n: usize, ellipses: bool, seed: u64, w_: f32, h_: f32, ox: f32, oy: f32) -> Scene {
    let mut rng = XorShift(seed);
    let objects = (0..n)
        .map(|i| {
            let x = ox + rng.unit() * (w_ - 60.0);
            let y = oy + rng.unit() * (h_ - 60.0);
            let w = 5.0 + rng.unit() * 55.0;
            let h = 5.0 + rng.unit() * 55.0;
            let c = rng.next();
            let color = [c as u8, (c >> 8) as u8, (c >> 16) as u8, 255];
            if ellipses {
                let e = Ellipse::new(
                    ((x + w / 2.0) as f64, (y + h / 2.0) as f64),
                    ((w / 2.0) as f64, (h / 2.0) as f64),
                    0.0,
                );
                PathObj::from_path(i as u64, e.to_path(0.1), color)
            } else {
                PathObj::rect(
                    i as u64,
                    Rect {
                        x0: x,
                        y0: y,
                        x1: x + w,
                        y1: y + h,
                    },
                    color,
                )
            }
        })
        .collect();
    Scene { objects }
}

fn arg<T: std::str::FromStr>(name: &str, default: T) -> T {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn str_arg(name: &str, default: &str) -> String {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
        .unwrap_or_else(|| default.to_string())
}

fn pct(v: &[f64], p: f64) -> f64 {
    v[((v.len() - 1) as f64 * p) as usize]
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Cold,
    Pan,
    Zoom,
    Drag,
}

/// Tile range (inclusive) covering a world-space rect at `scale`.
fn tile_range(r: Rect, scale: f32) -> (i32, i32, i32, i32) {
    let t = TILE_SIZE as f32 / scale;
    (
        (r.x0 / t).floor() as i32,
        (r.x1 / t).floor() as i32,
        (r.y0 / t).floor() as i32,
        (r.y1 / t).floor() as i32,
    )
}

fn main() {
    let paths: usize = arg("--paths", 10_000);
    let frames: usize = arg("--frames", 300);
    let budget_ms: f64 = arg("--budget-ms", 16.0);
    let drag_count: usize = arg("--drag-count", 1000);
    let threads: usize = arg(
        "--threads",
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
    );
    let backend = str_arg("--backend", "vello_cpu");
    let mode_name = str_arg("--mode", "cold");
    let mode = match mode_name.as_str() {
        "cold" => Mode::Cold,
        "pan" => Mode::Pan,
        "zoom" => Mode::Zoom,
        "drag" => Mode::Drag,
        other => {
            eprintln!("unknown mode {other:?} (use cold, pan, zoom or drag)");
            std::process::exit(2);
        }
    };
    let make: fn() -> Box<dyn Renderer> = match backend.as_str() {
        "reference" => || Box::new(ReferenceRenderer),
        "vello_cpu" => || Box::new(VelloCpuRenderer::new()),
        other => {
            eprintln!("unknown backend {other:?} (use vello_cpu or reference)");
            std::process::exit(2);
        }
    };

    let ellipses = str_arg("--shape", "ellipse") == "ellipse";
    let scene = Arc::new(random_scene(paths, ellipses));
    // Drag selection: N shapes inside the initial viewport (world origin).
    let selection = Arc::new(region_scene(
        drag_count,
        ellipses,
        0xD1CE_F00D_1234_5678,
        VIEW_W,
        VIEW_H,
        0.0,
        0.0,
    ));
    let sel_bounds = {
        let mut b = Rect {
            x0: f32::MAX,
            y0: f32::MAX,
            x1: f32::MIN,
            y1: f32::MIN,
        };
        for o in &selection.objects {
            b = Rect {
                x0: b.x0.min(o.bounds.x0),
                y0: b.y0.min(o.bounds.y0),
                x1: b.x1.max(o.bounds.x1),
                y1: b.y1.max(o.bounds.y1),
            };
        }
        b
    };
    let pool = TilePool::new(threads, make);
    let gen = Generation::new();
    let mut cache = TileCache::new(256 * 1024 * 1024);

    let mut frame_ms = Vec::with_capacity(frames);
    let mut submit_ms = Vec::with_capacity(frames);
    let mut tiles_total = 0usize;
    for f in 0..frames {
        // Per-frame script: which scene, which tiles, at what scale/offset.
        let t = f as f32 / frames as f32;
        let (scale, view_x, view_y, offset) = match mode {
            // Diagonal drift across the world at 1:1.
            Mode::Cold | Mode::Pan => (1.0, f as f32 * 8.0, f as f32 * 4.0, (0.0, 0.0)),
            // 0.5x -> 2x -> 0.5x about the world centre (log sweep).
            Mode::Zoom => {
                let k = (t * std::f32::consts::TAU).cos() * -0.5 + 0.5; // 0..1..0
                let sc = 0.5 * 4.0_f32.powf(k);
                (
                    sc,
                    WORLD_W / 2.0 - VIEW_W / 2.0 / sc,
                    WORLD_H / 2.0 - VIEW_H / 2.0 / sc,
                    (0.0, 0.0),
                )
            }
            // Selection oscillates +-400 px horizontally, +-200 px vertically.
            Mode::Drag => (
                1.0,
                0.0,
                0.0,
                (
                    400.0 * (t * 6.0 * std::f32::consts::TAU).sin(),
                    200.0 * (t * 4.0 * std::f32::consts::TAU).sin(),
                ),
            ),
        };
        let view = Rect {
            x0: view_x,
            y0: view_y,
            x1: view_x + VIEW_W / scale,
            y1: view_y + VIEW_H / scale,
        };

        let start = Instant::now();
        if matches!(mode, Mode::Cold | Mode::Zoom) {
            cache = TileCache::new(256 * 1024 * 1024);
        }
        gen.bump();
        let mut pending = 0usize;
        if mode == Mode::Drag {
            // Only layer tiles that overlap both the moved selection and the viewport.
            let moved = Rect {
                x0: sel_bounds.x0 + offset.0,
                y0: sel_bounds.y0 + offset.1,
                x1: sel_bounds.x1 + offset.0,
                y1: sel_bounds.y1 + offset.1,
            };
            let (tx0, tx1, ty0, ty1) = tile_range(moved, scale);
            let (vx0, vx1, vy0, vy1) = tile_range(view, scale);
            for ty in ty0.max(vy0)..=ty1.min(vy1) {
                for tx in tx0.max(vx0)..=tx1.min(vx1) {
                    let key = TileKey {
                        zoom_level: 0,
                        x: tx,
                        y: ty,
                    };
                    let req = TileRequest::new(key, scale)
                        .with_offset(offset.0, offset.1)
                        .as_layer();
                    pool.submit(selection.clone(), req, gen.token());
                    pending += 1;
                }
            }
        } else {
            let (tx0, tx1, ty0, ty1) = tile_range(view, scale);
            // Zoom frames all have distinct scales, so give each its own zoom level.
            let zoom_level = if mode == Mode::Zoom { f as i32 } else { 0 };
            for ty in ty0..=ty1 {
                for tx in tx0..=tx1 {
                    let key = TileKey {
                        zoom_level,
                        x: tx,
                        y: ty,
                    };
                    if cache.get(&key).is_none() {
                        pool.submit(scene.clone(), TileRequest::new(key, scale), gen.token());
                        pending += 1;
                    }
                }
            }
        }
        submit_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        for _ in 0..pending {
            let r = pool.recv().expect("pool died");
            if let Ok(buf) = r.tile {
                if mode != Mode::Drag {
                    cache.insert(r.req.key, Arc::new(buf));
                }
            }
        }
        tiles_total += pending;
        frame_ms.push(start.elapsed().as_secs_f64() * 1000.0);
    }

    let first_ms = frame_ms[0];
    frame_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    submit_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let detail = if mode == Mode::Drag {
        format!(" drag-objects={drag_count}")
    } else {
        String::new()
    };
    println!(
        "backend={} mode={} threads={} paths={}{} frames={} tiles/frame={:.1}",
        backend,
        mode_name,
        threads,
        paths,
        detail,
        frames,
        tiles_total as f64 / frames as f64
    );
    println!(
        "frame: first={:.2}ms p50={:.2}ms p95={:.2}ms max={:.2}ms (budget {:.1}ms)",
        first_ms,
        pct(&frame_ms, 0.5),
        pct(&frame_ms, 0.95),
        frame_ms.last().unwrap(),
        budget_ms
    );
    println!(
        "ui-thread submit: p95={:.3}ms max={:.3}ms (budget 4ms)",
        pct(&submit_ms, 0.95),
        submit_ms.last().unwrap()
    );
    let p95 = pct(&frame_ms, 0.95);
    if p95 > budget_ms {
        eprintln!("FAIL: p95 {:.2}ms exceeds budget", p95);
        std::process::exit(1);
    }
}
