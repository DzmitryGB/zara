use std::collections::HashMap;
use std::sync::Arc;

use kurbo::BezPath;

use kurbo::{Point, Shape, Vec2};
use zara_render::{Alpha, Cap, Join, Paint as RPaint, PathObj, Scene, Stop, StrokeSpec};

use crate::{Cap as DCap, Document, Join as DJoin, Kind, ObjId, Paint, Stroke, Transparency};

/// A shape's transparency laid over `local`, its own box, as the renderer wants it (opacity, in
/// local space). `None` if it would look the same as solid.
///
/// A linear gradient runs through the middle of the box at `angle` and is sized so its ends
/// touch the box's far corners, so the full start and end values show at the corners. A radial
/// one is the ellipse that fits the box.
pub fn resolve_transparency(t: Transparency, local: kurbo::Rect) -> Option<Alpha> {
    let t = t.sanitized();
    if t.is_solid() {
        return None;
    }
    let opacity = |v: f64| (1.0 - v) as f32;
    let centre = local.center();
    match t {
        Transparency::None => None,
        Transparency::Flat { value } => Some(Alpha::Flat(opacity(value))),
        Transparency::Linear { start, end, angle } => {
            let a = angle.to_radians();
            let dir = Vec2::new(a.cos(), a.sin());
            let half = 0.5 * (local.width() * dir.x.abs() + local.height() * dir.y.abs());
            // A box with no extent along the line has nothing to spread a gradient over; use
            // the average so it still looks plausible.
            if half <= 1e-9 {
                return Some(Alpha::Flat(opacity((start + end) * 0.5)));
            }
            Some(Alpha::Linear {
                p0: centre - dir * half,
                p1: centre + dir * half,
                a0: opacity(start),
                a1: opacity(end),
            })
        }
        Transparency::Radial { start, end } => {
            let (rx, ry) = (local.width() * 0.5, local.height() * 0.5);
            if rx <= 1e-9 || ry <= 1e-9 {
                return Some(Alpha::Flat(opacity((start + end) * 0.5)));
            }
            Some(Alpha::Radial {
                center: Point::new(centre.x, centre.y),
                rx,
                ry,
                a0: opacity(start),
                a1: opacity(end),
            })
        }
    }
}

fn paint(p: &Paint) -> RPaint {
    let stops = |s: &[crate::GradientStop]| -> Vec<Stop> {
        s.iter()
            .map(|s| Stop {
                offset: s.offset,
                color: s.color,
            })
            .collect()
    };
    match p {
        Paint::Solid(c) => RPaint::Solid(*c),
        Paint::Linear {
            p0,
            p1,
            transform,
            stops: s,
        } => RPaint::Linear {
            p0: *p0,
            p1: *p1,
            transform: *transform,
            stops: stops(s),
        },
        Paint::Radial {
            center,
            radius,
            transform,
            stops: s,
        } => RPaint::Radial {
            center: *center,
            radius: *radius,
            transform: *transform,
            stops: stops(s),
        },
    }
}

fn stroke(s: &Stroke) -> StrokeSpec {
    StrokeSpec {
        paint: paint(&s.paint),
        width: s.width,
        join: match s.join {
            DJoin::Miter => Join::Miter,
            DJoin::Round => Join::Round,
            DJoin::Bevel => Join::Bevel,
        },
        cap: match s.cap {
            DCap::Butt => Cap::Butt,
            DCap::Round => Cap::Round,
            DCap::Square => Cap::Square,
        },
        miter_limit: s.miter_limit,
        dash: s.dash.as_ref().map(|d| (d.pattern.clone(), d.offset)),
    }
}

/// The world-space clip paths that apply to the children of `container`, outermost first
/// (`None` if nothing clips them). Siblings get the same `Arc`, which is how the renderer
/// recognises a run of objects that share their clips.
type ClipCache = HashMap<ObjId, Option<Arc<Vec<BezPath>>>>;

fn clips_for(doc: &Document, container: ObjId, cache: &mut ClipCache) -> Option<Arc<Vec<BezPath>>> {
    if let Some(c) = cache.get(&container) {
        return c.clone();
    }
    let node = doc.node(container)?;
    let inherited = node.parent.and_then(|p| clips_for(doc, p, cache));
    let result = match &node.clip {
        None => inherited,
        Some(path) => {
            let world = doc
                .world_transform(container)
                .unwrap_or(kurbo::Affine::IDENTITY);
            let mut list = inherited.map(|a| a.as_ref().clone()).unwrap_or_default();
            list.push(world * path.clone());
            Some(Arc::new(list))
        }
    };
    cache.insert(container, result.clone());
    result
}

/// The render object for one shape, or `None` if `id` is not a visible, painted shape.
///
/// Shapes keep their local-space geometry and carry their world transform, so
/// gradients and stroke widths scale with the object.
pub fn scene_object(doc: &Document, id: ObjId) -> Option<PathObj> {
    scene_object_cached(doc, id, &mut ClipCache::new())
}

fn scene_object_cached(doc: &Document, id: ObjId, cache: &mut ClipCache) -> Option<PathObj> {
    let n = doc.node(id)?;
    if n.kind.is_container() || !doc.is_visible(id) {
        return None;
    }
    let image = match &n.kind {
        Kind::Image { image, .. } => Some(image.render_image()),
        _ => None,
    };
    if n.style.fill.is_none() && n.style.stroke.is_none() && image.is_none() {
        return None;
    }
    let clips = n.parent.and_then(|p| clips_for(doc, p, cache));
    let local = n.kind.local_path()?;
    // The box the gradients are laid over is the shape's own, without its stroke.
    let alpha = resolve_transparency(n.style.transparency, local.bounding_box());
    Some(
        PathObj::styled(
            id.0,
            doc.bounds_of(id)?,
            Arc::new(local),
            doc.world_transform(id)?,
            n.style.fill.as_ref().map(paint),
            n.style.stroke.as_ref().map(stroke),
        )
        .with_clips(clips)
        .with_image(image)
        .with_alpha(alpha),
    )
}

/// Flatten the visible document into a renderer scene, in paint order.
pub fn build_scene(doc: &Document) -> Scene {
    let mut objects = Vec::new();
    let mut cache = ClipCache::new();
    // Depth-first, children in order; hidden subtrees are skipped.
    let mut stack: Vec<ObjId> = doc.roots().iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(n) = doc.node(id) else { continue };
        if !n.visible {
            continue;
        }
        match &n.kind {
            Kind::Layer { children } | Kind::Group { children } => {
                stack.extend(children.iter().rev().copied());
            }
            _ => objects.extend(scene_object_cached(doc, id, &mut cache)),
        }
    }
    Scene::new(objects)
}
