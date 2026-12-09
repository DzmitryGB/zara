//! Demo window for M0: measures what the benchmark can't — the real UI event
//! loop. Tiles render on the worker pool; this thread only submits jobs,
//! collects finished tiles, blits them into a softbuffer surface and presents.
//!
//! Usage: zara-window [--script [SECS]] [--paths N] [--threads N]
//!                    [--backend vello_cpu|reference]
//!
//! Interactive: drag with the left button to pan, scroll to zoom (4 steps per
//! octave, about the cursor), Esc to quit.
//! `--script` runs a scripted pan (first half) then zoom sweep (second half)
//! for SECS seconds (default 10), prints the report and exits non-zero if the
//! UI-thread budget is missed.
//!
//! Frames are paced at 60 Hz. Reported per redraw: total handler time (the
//! "UI-thread block"), and its parts: submit/drain, compose (tiles -> pixels)
//! and present. Zoom changes also report time until every visible tile is
//! back at full quality. Missing tiles are drawn grey; there is no scaled
//! preview of the old zoom level yet.

use std::collections::HashSet;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};
use zara_render::synth::random_scene;
use zara_render::{
    Generation, ReferenceRenderer, Renderer, TileCache, TileKey, TilePool, TileRequest,
    VelloCpuRenderer, TILE_SIZE,
};

const WORLD_W: f32 = 6000.0;
const WORLD_H: f32 = 4000.0;
const FRAME: Duration = Duration::from_micros(16_667);
const WARMUP_FRAMES: usize = 30;
const UI_BLOCK_BUDGET_MS: f64 = 4.0;
const GREY: u32 = 0x00E0_E0E0;

fn str_arg(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .map(|i| args.get(i + 1).cloned().unwrap_or_default())
}

fn num_arg<T: std::str::FromStr>(name: &str, default: T) -> T {
    str_arg(name)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// World units -> device pixels: 4 zoom levels per octave.
fn level_scale(zi: i32) -> f32 {
    2f32.powf(zi as f32 / 4.0)
}

#[derive(Default)]
struct Metrics {
    redraw_ms: Vec<f64>,
    submit_ms: Vec<f64>,
    buffer_ms: Vec<f64>,
    compose_ms: Vec<f64>,
    present_ms: Vec<f64>,
    interval_ms: Vec<f64>,
    other_handler_max_ms: f64,
    blank_frames: usize,
    frames: usize,
    zoom_to_full_ms: Vec<f64>,
}

fn pct(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    s[((s.len() - 1) as f64 * p) as usize]
}

fn max(v: &[f64]) -> f64 {
    v.iter().cloned().fold(0.0, f64::max)
}

struct State {
    window: Arc<Window>,
    surface: Surface<Arc<Window>, Arc<Window>>,
    pool: TilePool,
    scene: Arc<zara_render::Scene>,
    gen: Generation,
    cache: TileCache,
    inflight: HashSet<TileKey>,
    /// Zoom level; scale = 2^(zi/4).
    zi: i32,
    /// Top-left of the view in device pixels at the current scale.
    pan: (f64, f64),
    dragging: bool,
    cursor: (f64, f64),
    last_cursor: (f64, f64),
    zoom_t0: Option<Instant>,
    started: Instant,
    last_redraw: Option<Instant>,
    next_frame: Instant,
    script_secs: Option<f64>,
    m: Metrics,
}

impl State {
    fn size(&self) -> (u32, u32) {
        let s = self.window.inner_size();
        (s.width.max(1), s.height.max(1))
    }

    fn set_zoom(&mut self, zi: i32, anchor: (f64, f64)) {
        if zi == self.zi {
            return;
        }
        let (old, new) = (level_scale(self.zi) as f64, level_scale(zi) as f64);
        let world = ((self.pan.0 + anchor.0) / old, (self.pan.1 + anchor.1) / old);
        self.pan = (world.0 * new - anchor.0, world.1 * new - anchor.1);
        self.zi = zi;
        // Anything still rendering at the old level is now stale.
        self.gen.bump();
        self.zoom_t0 = Some(Instant::now());
    }

    fn run_script(&mut self, t: f64, total: f64) {
        let (w, h) = self.size();
        let (w, h) = (w as f64, h as f64);
        let half = total / 2.0;
        if t < half {
            // Pan: Lissajous across the world at 1:1.
            let (cx, cy) = (
                WORLD_W as f64 / 2.0 - w / 2.0,
                WORLD_H as f64 / 2.0 - h / 2.0,
            );
            let tau = std::f64::consts::TAU;
            self.pan = (
                cx + 1400.0 * (t * tau / 4.0).sin(),
                cy + 700.0 * (t * tau / 3.0).sin(),
            );
        } else {
            // Zoom: 0.5x..2x about the window centre.
            let zi = (4.0 * ((t - half) * std::f64::consts::TAU / 5.0).sin()).round() as i32;
            self.set_zoom(zi, (w / 2.0, h / 2.0));
        }
    }

    fn redraw(&mut self, el: &ActiveEventLoop) {
        let start = Instant::now();
        if let Some(prev) = self.last_redraw {
            self.m
                .interval_ms
                .push((start - prev).as_secs_f64() * 1000.0);
        }
        self.last_redraw = Some(start);

        if let Some(total) = self.script_secs {
            let t = (start - self.started).as_secs_f64();
            if t >= total {
                el.exit();
                return;
            }
            self.run_script(t, total);
        }

        let (w, h) = self.size();
        self.surface
            .resize(NonZeroU32::new(w).unwrap(), NonZeroU32::new(h).unwrap())
            .unwrap();
        let scale = level_scale(self.zi);
        let (px, py) = (self.pan.0.round() as i64, self.pan.1.round() as i64);
        let ts = TILE_SIZE as i64;
        let (tx0, tx1) = (px.div_euclid(ts), (px + w as i64 - 1).div_euclid(ts));
        let (ty0, ty1) = (py.div_euclid(ts), (py + h as i64 - 1).div_euclid(ts));

        // 1. Collect finished tiles, then queue missing ones.
        while let Some(r) = self.pool.try_recv() {
            self.inflight.remove(&r.req.key);
            if let Ok(buf) = r.tile {
                self.cache.insert(r.req.key, Arc::new(buf));
            }
        }
        let mut missing = 0usize;
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let key = TileKey {
                    zoom_level: self.zi,
                    x: tx as i32,
                    y: ty as i32,
                };
                if self.cache.get(&key).is_none() {
                    missing += 1;
                    if self.inflight.insert(key) {
                        self.pool.submit(
                            self.scene.clone(),
                            TileRequest::new(key, scale),
                            self.gen.token(),
                        );
                    }
                }
            }
        }
        let t_submit = Instant::now();

        // 2. Compose cached tiles into the surface buffer.
        let mut buffer = self.surface.buffer_mut().unwrap();
        let t_buf = Instant::now();
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let key = TileKey {
                    zoom_level: self.zi,
                    x: tx as i32,
                    y: ty as i32,
                };
                let tile = self.cache.get(&key);
                // Tile rectangle in window pixels, clipped to the window.
                let (ox, oy) = (tx * ts - px, ty * ts - py);
                let (x0, x1) = (ox.max(0), (ox + ts).min(w as i64));
                let (y0, y1) = (oy.max(0), (oy + ts).min(h as i64));
                for y in y0..y1 {
                    let dst = &mut buffer[(y as usize * w as usize + x0 as usize)
                        ..(y as usize * w as usize + x1 as usize)];
                    match &tile {
                        Some(t) => {
                            let s = ((y - oy) * ts + (x0 - ox)) as usize * 4;
                            let src = &t.rgba[s..s + dst.len() * 4];
                            for (d, p) in dst.iter_mut().zip(src.as_chunks::<4>().0) {
                                // RGBA bytes -> 0x00RRGGBB: one byte swap.
                                *d = u32::from_le_bytes(*p).swap_bytes() >> 8;
                            }
                        }
                        None => dst.fill(GREY),
                    }
                }
            }
        }
        let t_compose = Instant::now();

        // 3. Present.
        self.window.pre_present_notify();
        buffer.present().unwrap();
        let end = Instant::now();

        if missing == 0 {
            if let Some(t0) = self.zoom_t0.take() {
                self.m
                    .zoom_to_full_ms
                    .push((end - t0).as_secs_f64() * 1000.0);
            }
        }
        self.m.frames += 1;
        if self.m.frames > WARMUP_FRAMES {
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
            self.m.redraw_ms.push(ms(start, end));
            self.m.submit_ms.push(ms(start, t_submit));
            self.m.buffer_ms.push(ms(t_submit, t_buf));
            self.m.compose_ms.push(ms(t_buf, t_compose));
            self.m.present_ms.push(ms(t_compose, end));
            if missing > 0 {
                self.m.blank_frames += 1;
            }
        }
    }

    /// Print the report; returns true if the UI-thread budget was met.
    fn report(&self) -> bool {
        let m = &self.m;
        let (w, h) = self.size();
        println!(
            "window {w}x{h}, {} frames ({} after warm-up)",
            m.frames,
            m.redraw_ms.len()
        );
        let row = |name: &str, v: &[f64]| {
            println!(
                "{name:<22} p50={:>6.2}ms p95={:>6.2}ms p99={:>6.2}ms max={:>6.2}ms",
                pct(v, 0.5),
                pct(v, 0.95),
                pct(v, 0.99),
                max(v)
            );
        };
        row("redraw (UI block)", &m.redraw_ms);
        row("  submit+drain", &m.submit_ms);
        row("  acquire buffer", &m.buffer_ms);
        row("  compose (blit)", &m.compose_ms);
        row("  present", &m.present_ms);
        let iv: Vec<f64> = m.interval_ms.iter().skip(WARMUP_FRAMES).cloned().collect();
        row("frame interval", &iv);
        println!("other handlers: max={:.2}ms", m.other_handler_max_ms);
        println!(
            "frames with missing tiles: {} of {}",
            m.blank_frames,
            m.redraw_ms.len()
        );
        if !m.zoom_to_full_ms.is_empty() {
            row("zoom -> full quality", &m.zoom_to_full_ms);
        }
        let ok = pct(&m.redraw_ms, 0.99) <= UI_BLOCK_BUDGET_MS;
        println!(
            "UI-thread block p99 {:.2}ms vs budget {UI_BLOCK_BUDGET_MS}ms: {}",
            pct(&m.redraw_ms, 0.99),
            if ok { "PASS" } else { "FAIL" }
        );
        ok
    }
}

struct App {
    paths: usize,
    threads: usize,
    backend: String,
    script_secs: Option<f64>,
    state: Option<State>,
    passed: bool,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let window = Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_title("zara — M0 window")
                    .with_inner_size(PhysicalSize::new(1920, 1080)),
            )
            .expect("create window"),
        );
        let ctx = Context::new(window.clone()).expect("softbuffer context");
        let surface = Surface::new(&ctx, window.clone()).expect("softbuffer surface");
        let make: fn() -> Box<dyn Renderer> = match self.backend.as_str() {
            "reference" => || Box::new(ReferenceRenderer),
            _ => || Box::new(VelloCpuRenderer::new()),
        };
        let size = window.inner_size();
        let now = Instant::now();
        self.state = Some(State {
            surface,
            window,
            pool: TilePool::new(self.threads, make),
            scene: Arc::new(random_scene(self.paths, true, WORLD_W, WORLD_H)),
            gen: Generation::new(),
            cache: TileCache::new(256 * 1024 * 1024),
            inflight: HashSet::new(),
            zi: 0,
            pan: (
                WORLD_W as f64 / 2.0 - size.width as f64 / 2.0,
                WORLD_H as f64 / 2.0 - size.height as f64 / 2.0,
            ),
            dragging: false,
            cursor: (0.0, 0.0),
            last_cursor: (0.0, 0.0),
            zoom_t0: None,
            started: now,
            last_redraw: None,
            next_frame: now,
            script_secs: self.script_secs,
            m: Metrics::default(),
        });
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(st) = self.state.as_mut() else {
            return;
        };
        let t0 = Instant::now();
        let is_redraw = matches!(event, WindowEvent::RedrawRequested);
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && event.logical_key == Key::Named(NamedKey::Escape) =>
            {
                el.exit()
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                st.dragging = state == ElementState::Pressed;
            }
            WindowEvent::CursorMoved { position, .. } => {
                st.last_cursor = st.cursor;
                st.cursor = (position.x, position.y);
                if st.dragging && st.script_secs.is_none() {
                    st.pan.0 -= st.cursor.0 - st.last_cursor.0;
                    st.pan.1 -= st.cursor.1 - st.last_cursor.1;
                }
            }
            WindowEvent::MouseWheel { delta, .. } if st.script_secs.is_none() => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / 40.0,
                };
                let step = dy.signum() as i32 * dy.abs().ceil().max(1.0) as i32;
                let cursor = st.cursor;
                st.set_zoom((st.zi + step).clamp(-8, 8), cursor);
            }
            WindowEvent::RedrawRequested => st.redraw(el),
            _ => {}
        }
        if !is_redraw {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            st.m.other_handler_max_ms = st.m.other_handler_max_ms.max(ms);
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(st) = self.state.as_mut() else {
            return;
        };
        let now = Instant::now();
        if now >= st.next_frame {
            st.next_frame += FRAME;
            if st.next_frame < now {
                st.next_frame = now + FRAME; // fell behind; don't burst to catch up
            }
            st.window.request_redraw();
        }
        // Watchdog: a scripted run must end even if the compositor never
        // delivers redraws (seen on the Wayland backend in this environment).
        if let Some(total) = st.script_secs {
            if (now - st.started).as_secs_f64() > total + 3.0 {
                eprintln!("watchdog: no redraw completed the script; exiting");
                el.exit();
            }
        }
        el.set_control_flow(ControlFlow::WaitUntil(st.next_frame));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(st) = &self.state {
            self.passed = st.report();
        }
    }
}

fn main() {
    let mut app = App {
        paths: num_arg("--paths", 10_000),
        threads: num_arg(
            "--threads",
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
        ),
        backend: str_arg("--backend").unwrap_or_else(|| "vello_cpu".into()),
        script_secs: str_arg("--script").map(|v| v.parse().unwrap_or(10.0)),
        state: None,
        passed: true,
    };
    let el = EventLoop::new().expect("event loop");
    el.run_app(&mut app).expect("run");
    if app.script_secs.is_some() && !app.passed {
        std::process::exit(1);
    }
}
