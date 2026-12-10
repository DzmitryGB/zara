//! Transform handles: eight scale handles around the selection's bounding box plus a
//! rotation handle above it, and the maths that turns a drag into a world-space affine.

use kurbo::{Affine, Point, Rect};

/// One grab point on the selection box. The numbering is shared with the UI:
/// 0 NW, 1 N, 2 NE, 3 E, 4 SE, 5 S, 6 SW, 7 W, 8 rotate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Handle {
    Scale(u8),
    Rotate,
}

/// Where each scale handle sits as a fraction of the box (x, y), in handle order.
const FRAC: [(f64, f64); 8] = [
    (0.0, 0.0),
    (0.5, 0.0),
    (1.0, 0.0),
    (1.0, 0.5),
    (1.0, 1.0),
    (0.5, 1.0),
    (0.0, 1.0),
    (0.0, 0.5),
];

impl Handle {
    pub const ROTATE_INDEX: i32 = 8;

    pub fn from_index(i: i32) -> Option<Handle> {
        match i {
            0..=7 => Some(Handle::Scale(i as u8)),
            8 => Some(Handle::Rotate),
            _ => None,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            Handle::Scale(i) => i as i32,
            Handle::Rotate => Self::ROTATE_INDEX,
        }
    }
}

fn frac_point(b: Rect, (fx, fy): (f64, f64)) -> Point {
    Point::new(b.x0 + b.width() * fx, b.y0 + b.height() * fy)
}

/// World position of a handle. `rotate_gap` is the distance of the rotation handle
/// above the top edge, in world units.
pub fn handle_point(b: Rect, h: Handle, rotate_gap: f64) -> Point {
    match h {
        Handle::Scale(i) => frac_point(b, FRAC[i as usize % 8]),
        Handle::Rotate => Point::new((b.x0 + b.x1) * 0.5, b.y0 - rotate_gap),
    }
}

/// The handle under `p`, if any. `tol` is the grab radius in world units. Corners win
/// over edges and the rotation handle wins over both, so small boxes stay usable.
pub fn hit_handle(b: Rect, p: Point, tol: f64, rotate_gap: f64) -> Option<Handle> {
    let near = |q: Point| (p.x - q.x).abs() <= tol && (p.y - q.y).abs() <= tol;
    if near(handle_point(b, Handle::Rotate, rotate_gap)) {
        return Some(Handle::Rotate);
    }
    // Corners first (0, 2, 4, 6), then edges.
    [0u8, 2, 4, 6, 1, 3, 5, 7]
        .into_iter()
        .find(|i| near(handle_point(b, Handle::Scale(*i), rotate_gap)))
        .map(Handle::Scale)
}

/// Options held during a handle drag.
#[derive(Clone, Copy, Default, Debug)]
pub struct DragOpts {
    /// Scale: keep the aspect ratio. Rotate: snap to 15 degree steps.
    pub constrain: bool,
    /// Scale: grow from the centre instead of the opposite handle.
    pub from_center: bool,
}

/// The world-space affine for dragging `h` of box `b` from `from` to `to`.
pub fn drag_transform(b: Rect, h: Handle, from: Point, to: Point, o: DragOpts) -> Affine {
    match h {
        Handle::Scale(i) => scale_transform(b, i as usize % 8, from, to, o),
        Handle::Rotate => rotate_transform(b, from, to, o.constrain),
    }
}

/// Smallest scale factor magnitude; stops a drag collapsing the selection to nothing.
const MIN_FACTOR: f64 = 1e-3;

fn clamp_factor(f: f64) -> f64 {
    if f.abs() >= MIN_FACTOR {
        f
    } else if f < 0.0 {
        -MIN_FACTOR
    } else {
        MIN_FACTOR
    }
}

fn scale_transform(b: Rect, i: usize, from: Point, to: Point, o: DragOpts) -> Affine {
    let (fx, fy) = FRAC[i];
    let moves_x = fx != 0.5;
    let moves_y = fy != 0.5;
    let handle = frac_point(b, (fx, fy));
    let center = b.center();
    // The point that stays put: the opposite handle, or the centre.
    let anchor = if o.from_center {
        center
    } else {
        frac_point(b, (1.0 - fx, 1.0 - fy))
    };
    // Where the handle is now, relative to the anchor, against where it started.
    let start = handle - anchor;
    let delta = to - from;
    let now = start + delta;
    let axis = |moves: bool, s: f64, n: f64| -> f64 {
        if !moves || s.abs() < 1e-9 {
            1.0
        } else {
            clamp_factor(n / s)
        }
    };
    let mut sx = axis(moves_x, start.x, now.x);
    let mut sy = axis(moves_y, start.y, now.y);
    if o.constrain {
        let corner = moves_x && moves_y;
        if corner {
            // Follow whichever axis changed more; keep the sign of each.
            let f = if (sx.abs() - 1.0).abs() >= (sy.abs() - 1.0).abs() {
                sx.abs()
            } else {
                sy.abs()
            };
            sx = f.copysign(sx);
            sy = f.copysign(sy);
        } else if moves_x {
            sy = sx.abs().copysign(sy);
        } else {
            sx = sy.abs().copysign(sx);
        }
    }
    Affine::translate(anchor.to_vec2())
        * Affine::scale_non_uniform(sx, sy)
        * Affine::translate(-anchor.to_vec2())
}

fn rotate_transform(b: Rect, from: Point, to: Point, snap: bool) -> Affine {
    let c = b.center();
    let a0 = (from - c).atan2();
    let a1 = (to - c).atan2();
    let mut angle = a1 - a0;
    if (from - c).hypot2() < 1e-12 || (to - c).hypot2() < 1e-12 {
        angle = 0.0;
    }
    if snap {
        let step = 15.0_f64.to_radians();
        angle = (angle / step).round() * step;
    }
    Affine::rotate_about(angle, c)
}

/// The box `b` after `xf`: handy for drawing the preview outline.
pub fn transformed_corners(b: Rect, xf: Affine) -> [Point; 4] {
    [
        Point::new(b.x0, b.y0),
        Point::new(b.x1, b.y0),
        Point::new(b.x1, b.y1),
        Point::new(b.x0, b.y1),
    ]
    .map(|p| xf * p)
}
