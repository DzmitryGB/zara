use std::sync::Arc;

use zara_render::{Cap, Join, Paint as RPaint, PathObj, Scene, Stop, StrokeSpec};

use crate::{Cap as DCap, Document, Join as DJoin, Kind, ObjId, Paint, Stroke};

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

/// The render object for one shape, or `None` if `id` is not a visible, painted shape.
///
/// Shapes keep their local-space geometry and carry their world transform, so
/// gradients and stroke widths scale with the object.
pub fn scene_object(doc: &Document, id: ObjId) -> Option<PathObj> {
    let n = doc.node(id)?;
    if n.kind.is_container() || !doc.is_visible(id) {
        return None;
    }
    if n.style.fill.is_none() && n.style.stroke.is_none() {
        return None;
    }
    Some(PathObj::styled(
        id.0,
        doc.bounds_of(id)?,
        Arc::new(n.kind.local_path()?),
        doc.world_transform(id)?,
        n.style.fill.as_ref().map(paint),
        n.style.stroke.as_ref().map(stroke),
    ))
}

/// Flatten the visible document into a renderer scene, in paint order.
pub fn build_scene(doc: &Document) -> Scene {
    let mut objects = Vec::new();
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
            _ => objects.extend(scene_object(doc, id)),
        }
    }
    Scene::new(objects)
}
