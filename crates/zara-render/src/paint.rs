//! Paints and strokes as the renderer sees them. Gradient coordinates are in
//! the object's local space and follow its transform.

use crate::kurbo::{Affine, Point};
pub use crate::kurbo::{Cap, Join};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub offset: f32,
    pub color: [u8; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Solid([u8; 4]),
    /// `transform` maps gradient space (where `p0`, `p1` are given) to the object's space.
    Linear {
        p0: Point,
        p1: Point,
        transform: Affine,
        stops: Vec<Stop>,
    },
    Radial {
        center: Point,
        radius: f64,
        transform: Affine,
        stops: Vec<Stop>,
    },
}

impl Paint {
    /// A single representative colour (first stop for gradients).
    pub fn primary_color(&self) -> Option<[u8; 4]> {
        match self {
            Paint::Solid(c) => Some(*c),
            Paint::Linear { stops, .. } | Paint::Radial { stops, .. } => {
                stops.first().map(|s| s.color)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StrokeSpec {
    pub paint: Paint,
    /// Width in local units (scales with the object's transform).
    pub width: f64,
    pub join: Join,
    pub cap: Cap,
    pub miter_limit: f64,
    /// `(pattern, offset)`: alternating on/off lengths in local units.
    pub dash: Option<(Vec<f64>, f64)>,
}

impl StrokeSpec {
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
