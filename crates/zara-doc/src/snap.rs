//! Snapping to a grid and to the edges and centres of other objects.
//!
//! Each axis snaps independently, so a point can lock to a grid line horizontally and
//! to an object's edge vertically. Everything here works in world units.

use std::collections::HashSet;

use kurbo::{Point, Rect};

use crate::{Document, ObjId};

/// What to snap to.
#[derive(Clone, Copy, Debug)]
pub struct SnapConfig {
    /// Grid spacing, or `None` for no grid snapping.
    pub grid: Option<f64>,
    /// Snap to the edges and centres of other objects.
    pub objects: bool,
    /// How close (world units) something must be to attract.
    pub tol: f64,
    /// Only objects inside this world rectangle attract (the visible part of the page).
    /// Unseen objects can't be aimed at, and searching the whole document on every
    /// mouse move would be slow on big files. `None` searches everywhere.
    pub region: Option<Rect>,
}

impl SnapConfig {
    pub const OFF: SnapConfig = SnapConfig {
        grid: None,
        objects: false,
        tol: 0.0,
        region: None,
    };

    pub fn is_off(&self) -> bool {
        self.grid.is_none() && !self.objects
    }
}

/// The adjustment that makes a point or box snap, and the lines it snapped to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Snapped {
    /// Add this to the input to snap it (zero on an axis that did not snap).
    pub dx: f64,
    pub dy: f64,
    /// World x of the vertical line it snapped to, if it snapped horizontally.
    pub guide_x: Option<f64>,
    /// World y of the horizontal line it snapped to, if it snapped vertically.
    pub guide_y: Option<f64>,
}

/// The grid spacing to use at a zoom level: `size`, doubled until grid lines are at
/// least `min_px` apart on screen, so zooming out never makes the grid unusable.
pub fn effective_grid(size: f64, px_per_unit: f64, min_px: f64) -> f64 {
    let mut g = size.max(1e-9);
    if px_per_unit <= 0.0 {
        return g;
    }
    while g * px_per_unit < min_px {
        g *= 2.0;
    }
    g
}

/// Snap a single point.
pub fn snap_point(doc: &Document, p: Point, cfg: &SnapConfig, exclude: &HashSet<ObjId>) -> Snapped {
    snap_values(doc, &[p.x], &[p.y], cfg, exclude)
}

/// Snap a box by its left, centre and right edges and its top, middle and bottom
/// edges, whichever is closest to something.
pub fn snap_box(doc: &Document, b: Rect, cfg: &SnapConfig, exclude: &HashSet<ObjId>) -> Snapped {
    snap_values(
        doc,
        &[b.x0, (b.x0 + b.x1) * 0.5, b.x1],
        &[b.y0, (b.y0 + b.y1) * 0.5, b.y1],
        cfg,
        exclude,
    )
}

fn snap_values(
    doc: &Document,
    xs: &[f64],
    ys: &[f64],
    cfg: &SnapConfig,
    exclude: &HashSet<ObjId>,
) -> Snapped {
    if cfg.is_off() {
        return Snapped::default();
    }
    let (dx, gx) = best(xs, cfg, |v| axis_targets(doc, v, cfg, exclude, Axis::X));
    let (dy, gy) = best(ys, cfg, |v| axis_targets(doc, v, cfg, exclude, Axis::Y));
    Snapped {
        dx,
        dy,
        guide_x: gx,
        guide_y: gy,
    }
}

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

/// The smallest adjustment, and the line it lands on, over all test values.
fn best(
    values: &[f64],
    cfg: &SnapConfig,
    mut targets: impl FnMut(f64) -> Vec<f64>,
) -> (f64, Option<f64>) {
    let mut out: Option<(f64, f64)> = None; // (delta, target)
    for &v in values {
        for t in targets(v) {
            let d = t - v;
            if d.abs() <= cfg.tol && out.is_none_or(|(od, _)| d.abs() < od.abs()) {
                out = Some((d, t));
            }
        }
    }
    out.map_or((0.0, None), |(d, t)| (d, Some(t)))
}

/// Lines near `v` on one axis that something could snap to.
fn axis_targets(
    doc: &Document,
    v: f64,
    cfg: &SnapConfig,
    exclude: &HashSet<ObjId>,
    axis: Axis,
) -> Vec<f64> {
    let mut out = Vec::new();
    if let Some(g) = cfg.grid {
        out.push((v / g).round() * g);
    }
    if cfg.objects {
        // A thin slab across the whole document at `v`: every object that has an edge
        // or centre near `v` crosses it.
        const FAR: f64 = 1e12;
        let (lo, hi) = cfg.region.map_or((-FAR, FAR), |r| match axis {
            Axis::X => (r.y0, r.y1),
            Axis::Y => (r.x0, r.x1),
        });
        let slab = match axis {
            Axis::X => Rect::new(v - cfg.tol, lo, v + cfg.tol, hi),
            Axis::Y => Rect::new(lo, v - cfg.tol, hi, v + cfg.tol),
        };
        // `v` outside the region on this axis: nothing visible to snap to.
        if let Some(r) = cfg.region {
            let (a, b) = match axis {
                Axis::X => (r.x0, r.x1),
                Axis::Y => (r.y0, r.y1),
            };
            if v < a - cfg.tol || v > b + cfg.tol {
                return out;
            }
        }
        for id in doc.query_rect(slab) {
            if exclude.contains(&id) || !doc.is_visible(id) {
                continue;
            }
            let Some(b) = doc.bounds_of(id) else { continue };
            let (lo, hi) = match axis {
                Axis::X => (b.x0, b.x1),
                Axis::Y => (b.y0, b.y1),
            };
            for t in [lo, (lo + hi) * 0.5, hi] {
                if (t - v).abs() <= cfg.tol {
                    out.push(t);
                }
            }
        }
    }
    out
}
