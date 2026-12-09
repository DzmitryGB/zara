//! Synthetic scenes for benchmarks and the demo window.

use crate::kurbo::{Ellipse, Shape};
use crate::{PathObj, Rect, Scene};

pub struct XorShift(u64);

impl XorShift {
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

pub fn random_scene(n: usize, ellipses: bool, world_w: f32, world_h: f32) -> Scene {
    region_scene(
        n,
        ellipses,
        0x9E37_79B9_7F4A_7C15,
        world_w,
        world_h,
        0.0,
        0.0,
    )
}

/// `n` random shapes inside the `w`x`h` region at (`ox`, `oy`).
pub fn region_scene(
    n: usize,
    ellipses: bool,
    seed: u64,
    w_: f32,
    h_: f32,
    ox: f32,
    oy: f32,
) -> Scene {
    let mut rng = XorShift(seed);
    let objects = (0..n)
        .map(|i| {
            let x = ox + rng.unit() * (w_ - 60.0);
            let y = oy + rng.unit() * (h_ - 60.0);
            let w = 5.0 + rng.unit() * 55.0;
            let h = 5.0 + rng.unit() * 55.0;
            let c = rng.next_u64();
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
