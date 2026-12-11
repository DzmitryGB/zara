//! Synthetic scenes for benchmarks and the demo window.

use crate::kurbo::{Affine, Ellipse, Shape};
use std::sync::Arc;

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
    Scene::new(objects)
}

/// How `see_through` makes objects see-through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fade {
    Flat,
    Linear,
    Radial,
}

/// Make every object half see-through: the same everywhere, fading left to right, or fading
/// from the middle out along the ellipse that fits its box (laid over the object's own box, as
/// the document does). To measure what transparency costs.
pub fn see_through(mut scene: Scene, fade: Fade) -> Scene {
    use crate::Alpha;
    for o in Arc::make_mut(&mut scene.objects).iter_mut() {
        let o = Arc::make_mut(o);
        // The box in the object's own space.
        let local = match &o.path {
            Some(p) => crate::kurbo::Shape::bounding_box(p.as_ref()),
            None => crate::kurbo::Rect::new(
                o.bounds.x0 as f64,
                o.bounds.y0 as f64,
                o.bounds.x1 as f64,
                o.bounds.y1 as f64,
            ),
        };
        let alpha = match fade {
            Fade::Flat => Alpha::Flat(0.5),
            Fade::Linear => Alpha::Linear {
                p0: crate::kurbo::Point::new(local.x0, local.center().y),
                p1: crate::kurbo::Point::new(local.x1, local.center().y),
                a0: 1.0,
                a1: 0.1,
            },
            Fade::Radial => Alpha::Radial {
                center: local.center(),
                rx: local.width() * 0.5,
                ry: local.height() * 0.5,
                a0: 1.0,
                a1: 0.1,
            },
        };
        o.alpha = Some(alpha);
    }
    scene
}

/// Give every object a two-stop linear gradient fill (`gradient`) and/or a
/// 1.5-unit outline (`outline`), to measure the cost of styling instead of flat colour.
pub fn enrich(mut scene: Scene, gradient: bool, outline: bool) -> Scene {
    use crate::{Paint, Stop, StrokeSpec};
    for o in Arc::make_mut(&mut scene.objects).iter_mut() {
        let o = Arc::make_mut(o);
        let Some(Paint::Solid(c)) = o.fill.clone() else {
            continue;
        };
        let b = o.bounds;
        let dark = [c[0] / 3, c[1] / 3, c[2] / 3, 255];
        if gradient {
            o.fill = Some(Paint::Linear {
                transform: Affine::IDENTITY,
                p0: crate::kurbo::Point::new(b.x0 as f64, b.y0 as f64),
                p1: crate::kurbo::Point::new(b.x1 as f64, b.y1 as f64),
                stops: vec![
                    Stop {
                        offset: 0.0,
                        color: c,
                    },
                    Stop {
                        offset: 1.0,
                        color: dark,
                    },
                ],
            });
        }
        if outline {
            o.stroke = Some(StrokeSpec::solid(dark, 1.5));
            o.bounds = Rect {
                x0: b.x0 - 0.75,
                y0: b.y0 - 0.75,
                x1: b.x1 + 0.75,
                y1: b.y1 + 0.75,
            };
        }
    }
    scene
}
